"""R-018 ②③④ 시험 임시 폴더 정리 + 디스크 여유 하한 (docs/dev/BUILD-TEST-HYGIENE.md §2·§3·§4). Python 표준 라이브러리만.

실앱 하네스(tests/r1·r2·r2b·r2c·r3·r4)가 실행마다 만드는 시험 홈·시험 트리·시험 창 프로그램 사본을 이 파일 하나로 정리한다.

규칙 (근거: quarantine-doctrine §1 면제 "시험이 자기 세션에서 만든 임시 픽스처" — 시험 코드 안의 정리):
- **자기가 만든 것만** 지운다. 만들기 전에 `own()` 으로 등록하고, 등록된 경로만 지운다. %TEMP% 밖·%TEMP% 바로 아래 첫 조각이
  `pcdeck` 로 시작하지 않는 경로·%TEMP% 자신은 등록 자체를 거부한다. 사용자의 실제 폴더·DB·격리 보관함·~/.claude 는 등록될 길이 없다.
- **pcdeck 프로세스가 끝난 뒤에만** 지운다. 등록할 때 `alive` 함수(그 폴더를 쓰는 프로세스가 아직 도는가)를 같이 주면 도는 동안은
  지우지 않고 경고 한 줄만 남긴다. 이 파일은 프로세스를 끝내지 않는다(강제 종료 없음).
- 정리는 프로세스가 끝날 때(`atexit` — 정상 종료·`SystemExit`·처리된 예외) 한 번 돈다. 하네스가 `try/finally` 에서 먼저
  `release()` 를 불러도 된다(같은 일, 두 번 해도 안전).
- `PCDECK_KEEP_TEST_DIRS=1` 이면 지우지 않고 표식 파일(`.pcdeck-test-kept`)을 넣어 둔 뒤, **표식이 있는** 같은 접두어 폴더
  (이름의 시각 조각 앞부분이 같은 것) 중 최근 5개만 남기고 오래된 것부터 정리한다. 표식이 없는 폴더(이번 하네스가 남기지 않은 것 —
  예전 실행이 남긴 것 포함)는 어떤 경우에도 건드리지 않는다.
- 정리 실패(파일 잠김 등)는 시험을 실패시키지 않는다 — 경고 한 줄.
- C: 여유가 20 GiB 미만이면 `require_free_disk()` 가 이유를 출력하고 시작을 거부한다(종료 코드 2).
- **시작 때 낡은 폴더 청소**(`sweep_stale`, 같은 부모·같은 접두어마다 프로세스당 한 번 — 첫 `own()` 에서): 시간 초과·강제 종료로 끝 청소가
  못 돈 실행이 남긴 폴더를 다음 실행이 치운다. 낡은 폴더 = 같은 부모 아래 **같은 접두어 + 시각 조각**(`<접두어>-YYYYMMDD-HHMMSS…`) 이름이고,
  남김 표식이 없고, 이 프로세스가 등록한 것이 아니고, 마지막 활동(폴더·그 안 일부 항목의 수정 시각, 이름의 시각 중 가장 늦은 것)이
  30분보다 오래된 것. 이 하네스의 폴더는 이름에 pid 가 없어(Rust 쪽 `test_dir.rs` 와 달리) 살아 있는 프로세스를 이름으로 못 가려내므로
  "활동이 30분 넘게 없음" 이 그 대신이다. 시각 조각이 없는 이름(`t7b-results` 같은 결과 폴더)·재분석 지점(정션)은 건드리지 않는다.
  `PCDECK_KEEP_TEST_DIRS=1` 이면 시작 청소는 하지 않는다(남김 표식 폴더는 최근 5개 규칙이 따로 정리).
"""
import atexit
import os
import pathlib
import re
import shutil
import stat
import sys
import time

KEEP_ENV = "PCDECK_KEEP_TEST_DIRS"
MIN_FREE_GIB = 20
KEEP_RECENT = 5
MARKER = ".pcdeck-test-kept"
TEMP = pathlib.Path(os.environ.get("TEMP", ".")).resolve()

# 이름의 시각 조각: <접두어>-<YYYYMMDD-HHMMSS><뒤>  (tests/r2/common.stamp() 와 같은 모양)
_STAMP_RX = re.compile(r"^(?P<prefix>.+?)-(?P<stamp>\d{8}-\d{6})(?P<rest>.*)$")

STALE_MIN_AGE_S = 30 * 60
_REPARSE_POINT = 0x400
_PEEK_LIMIT = 500  # 폴더 하나의 마지막 활동을 볼 때 훑는 최대 항목 수
_STAMP_FMT = "%Y%m%d-%H%M%S"

_owned = {}  # 소문자 경로 문자열 -> (경로, alive 함수 또는 None)
_new_tops = []  # 이 프로세스가 `own` 한 경로가 든 %TEMP% 바로 아래 컨테이너 폴더 — 끝에 비어 있으면 치운다
_swept = set()  # 시작 청소를 이미 한 (부모, 접두어)
_hooked = False


def keep():
    return os.environ.get(KEEP_ENV) == "1"


def _warn(msg):
    try:
        print("pcdeck 시험 정리 " + msg, file=sys.stderr, flush=True)
    except Exception:  # noqa: BLE001 - 종료 중 stderr 가 닫혀 있어도 정리는 계속
        pass


def free_gib(path=None):
    """`path`(기본 %TEMP%)가 있는 드라이브의 여유 GiB."""
    return shutil.disk_usage(str(path or TEMP)).free / float(1 << 30)


def require_free_disk(extra_gib=0.0, what="시험"):
    """여유가 20 GiB + `extra_gib` 미만이면 이유를 출력하고 거부한다(SystemExit 2). 시작 전, 아무것도 만들기 전에 부른다."""
    free = free_gib()
    need = MIN_FREE_GIB + float(extra_gib)
    if free < need:
        msg = ("디스크 여유 부족으로 시작을 거부합니다(%s): 여유 %.1f GiB < 필요 %.1f GiB(하한 %d GiB + 예상 %.1f GiB). 먼저 공간을 확보하세요."
               % (what, free, need, MIN_FREE_GIB, float(extra_gib)))
        print(msg, file=sys.stderr, flush=True)
        raise SystemExit(2)
    return free


def is_removable_shape(path, temp=None):
    """지워도 되는 모양인가: %TEMP% 아래, %TEMP% 바로 아래 첫 조각이 `pcdeck` 로 시작, %TEMP% 자신이 아님."""
    temp = pathlib.Path(temp) if temp is not None else TEMP
    try:
        p = pathlib.Path(path).resolve()
        rel = p.relative_to(temp)
    except (ValueError, OSError):
        return False
    return len(rel.parts) >= 1 and rel.parts[0].lower().startswith("pcdeck-")


def is_reparse(path):
    """재분석 지점(정션·심볼릭 링크)인가 — 따라가지 않고 건드리지도 않는 대상."""
    try:
        return bool(os.lstat(path).st_file_attributes & _REPARSE_POINT) or os.path.islink(path)
    except OSError:
        return False


def _stamp_epoch(name):
    m = _STAMP_RX.match(name)
    if not m:
        return None
    try:
        return time.mktime(time.strptime(m.group("stamp"), _STAMP_FMT))
    except (ValueError, OverflowError):
        return None


def last_activity(folder):
    """폴더의 마지막 활동 시각(epoch 초): 폴더 자신·그 안 항목(깊이 3, 최대 500개)의 수정 시각과 이름의 시각 조각 중 가장 늦은 것.
    재분석 지점은 따라가지 않는다."""
    latest = 0.0
    stamp = _stamp_epoch(folder.name)
    if stamp is not None:
        latest = stamp
    seen = 0
    stack = [(folder, 0)]
    while stack and seen < _PEEK_LIMIT:
        d, depth = stack.pop()
        try:
            latest = max(latest, os.lstat(d).st_mtime)
            with os.scandir(d) as it:
                for e in it:
                    seen += 1
                    if seen >= _PEEK_LIMIT:
                        break
                    try:
                        st = e.stat(follow_symlinks=False)
                    except OSError:
                        continue
                    latest = max(latest, st.st_mtime)
                    if depth < 3 and e.is_dir(follow_symlinks=False) and not (st.st_file_attributes & _REPARSE_POINT):
                        stack.append((pathlib.Path(e.path), depth + 1))
        except OSError:
            continue
    return latest


def sweep_stale(parent, prefix, now=None, min_age=STALE_MIN_AGE_S):
    """`parent`(%TEMP% 또는 %TEMP%\\pcdeck-… 묶음 폴더) 아래에서 같은 `prefix` + 시각 조각 이름의 낡은 폴더를 지운다. 반환 = 지운 경로 목록.
    규칙은 모듈 머리말. 이 프로세스가 등록한 폴더·남김 표식 폴더·재분석 지점·모양이 틀린 폴더는 건드리지 않는다."""
    removed = []
    parent = pathlib.Path(parent)
    try:
        real_parent = parent.resolve()
    except OSError:
        return removed
    if is_reparse(parent) or not (real_parent == TEMP or is_removable_shape(real_parent)):
        return removed
    now = time.time() if now is None else now
    try:
        children = sorted(parent.iterdir())
    except OSError:
        return removed
    for c in children:
        if _prefix_of(c.name) != prefix or _stamp_epoch(c.name) is None:
            continue
        try:
            if not c.is_dir() or is_reparse(c) or (c / MARKER).exists():
                continue
        except OSError:
            continue
        if str(c.resolve()).lower() in _owned or not is_removable_shape(c):
            continue
        if now - last_activity(c) < min_age:
            continue
        if _remove_tree(c):
            removed.append(c)
    return removed


def _startup_sweep_once(p):
    """`own(p)` 의 첫 호출마다(부모·접두어당 한 번) 같은 접두어의 낡은 폴더를 치운다. 남김 모드에서는 하지 않는다."""
    prefix = _prefix_of(p.name)
    if prefix is None or keep():
        return
    key = (str(p.parent).lower(), prefix)
    if key in _swept:
        return
    _swept.add(key)
    sweep_stale(p.parent, prefix)


def own(path, alive=None):
    """이 경로를 이 프로세스가 지울 목록에 올린다. **폴더를 만들기 전에** 부른다(컨테이너 폴더가 원래 있었는지 보려고).
    `alive`: 인자 없는 함수 — 그 폴더를 쓰는 프로세스가 아직 돌면 True. 모양이 틀린 경로는 거부(False).
    같은 부모·접두어의 첫 호출은 낡은 폴더 청소도 한다(`sweep_stale`)."""
    global _hooked
    p = pathlib.Path(path).resolve()
    if not is_removable_shape(p):
        _warn("등록 거부(경로 모양): %s" % p)
        return False
    _startup_sweep_once(p)
    top = TEMP / p.relative_to(TEMP).parts[0]
    if top not in _new_tops:  # 원래 있던 빈 묶음 폴더도 끝에 비어 있으면 치운다(비어 있지 않으면 rmdir 이 실패해 그대로 남는다)
        _new_tops.append(top)
    _owned[str(p).lower()] = (p, alive)
    if not _hooked:
        atexit.register(sweep)
        _hooked = True
    return True


def own_container(path):
    """이 실행 전용 컨테이너 폴더(안에 증거 파일이 남을 수 있음) — 지우지는 않고 **비어 있으면** 프로세스 끝에 치운다.
    만들기 전에 부른다. 모양이 틀리면 거부(False)."""
    global _hooked
    p = pathlib.Path(path).resolve()
    if not is_removable_shape(p):
        _warn("등록 거부(경로 모양): %s" % p)
        return False
    if p not in _new_tops:
        _new_tops.append(p)
    if not _hooked:
        atexit.register(sweep)
        _hooked = True
    return True


def own_if_new(path, alive=None):
    """이미 있는 폴더는 등록하지 않는다(이 실행이 만든 것이 아니므로). 없을 때만 `own`."""
    if pathlib.Path(path).exists():
        return False
    return own(path, alive)


def _onexc(func, p, exc):
    """읽기 전용 파일은 쓰기 가능으로 바꾼 뒤 한 번 더. 그래도 안 되면 위로 올려 재시도 루프가 본다."""
    if isinstance(exc, PermissionError) and os.path.lexists(p):
        try:
            os.chmod(p, stat.S_IWRITE)
            func(p)
            return
        except OSError:
            pass
    raise exc


def _remove_tree(p):
    """rmtree 를 잠깐 기다리며 세 번까지. 정션·심볼릭 링크는 따라가지 않고 링크만 지워진다(3.12+)."""
    last = None
    for attempt in range(3):
        try:
            shutil.rmtree(p, onexc=_onexc)
            return True
        except FileNotFoundError:
            return True
        except OSError as e:
            last = e
            time.sleep(0.5 * (attempt + 1))
    _warn("실패(무시): %s — %s" % (p, last))
    return False


def release(path, force_keep=None):
    """등록된 경로를 지금 지운다(프로세스가 끝난 뒤에 부른다). 등록 안 됐거나 프로세스가 아직 돌면 아무것도 안 한다.
    반환: 지웠거나(이미 없음 포함) 남김 표시로 그대로 둠 = True / 못 지움 = False."""
    key = str(pathlib.Path(path).resolve()).lower()
    entry = _owned.get(key)
    if entry is None:
        return False
    p, alive = entry
    if (keep() if force_keep is None else force_keep):
        _mark_kept(p)
        _owned.pop(key, None)
        return True
    if alive is not None:
        try:
            running = bool(alive())
        except Exception:  # noqa: BLE001 - 판정이 안 되면 지우지 않는 쪽이 안전
            running = True
        if running:
            _warn("건너뜀(그 폴더를 쓰는 프로세스가 아직 돎 — 강제 종료하지 않음): %s" % p)
            return False
    if not is_removable_shape(p):
        _warn("거부(경로 모양): %s" % p)
        return False
    if not p.exists() or _remove_tree(p):
        _owned.pop(key, None)
        return True
    return False


def _mark_kept(p):
    try:
        if p.is_dir():
            (p / MARKER).write_text(str(int(time.time())), encoding="utf-8")
    except OSError:
        pass


def _prefix_of(name):
    m = _STAMP_RX.match(name)
    return m.group("prefix") if m else None


def prune_kept(folder, keep_n=KEEP_RECENT):
    """`folder` 와 같은 부모에서 같은 접두어 + **남김 표식이 있는** 폴더를 최근 `keep_n` 개만 남기고 오래된 것부터 지운다."""
    parent = folder.parent
    prefix = _prefix_of(folder.name)
    if prefix is None:
        return
    mates = []
    try:
        for c in parent.iterdir():
            if c.is_dir() and _prefix_of(c.name) == prefix and (c / MARKER).is_file() and is_removable_shape(c):
                mates.append(c)
    except OSError:
        return
    mates.sort(key=lambda c: ((c / MARKER).stat().st_mtime, c.name), reverse=True)
    for old in mates[keep_n:]:
        if is_removable_shape(old):
            _remove_tree(old)


def sweep():
    """프로세스 끝 청소: 남은 등록 경로를 지우고(또는 남김 표시), 이 프로세스가 새로 만든 컨테이너가 비었으면 치운다."""
    entries = list(_owned.values())
    if keep():
        for p, _alive in entries:
            _mark_kept(p)
        for p, _alive in entries:
            prune_kept(p)
        _owned.clear()
        return
    for p, _alive in entries:
        release(p, force_keep=False)
    for top in sorted(_new_tops, key=lambda t: len(t.parts), reverse=True):  # 깊은 컨테이너부터(안쪽이 비어야 바깥이 빈다)
        if is_removable_shape(top):
            try:
                top.rmdir()  # 비어 있을 때만 지워진다(다른 실행의 폴더가 들어 있으면 그대로 둔다)
            except OSError:
                pass
    _new_tops.clear()
