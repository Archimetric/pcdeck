"""R3-T7b 앱 수준 시험 공통 도구 - 파이썬 표준 라이브러리(ctypes)만.

- 시험 트리: %TEMP%\\pcdeck-r3\\t7b-<이름>-<실행ID>\\ (R-018: 이 실행이 만든 것이라 끝나면 정리된다 - tests/r2/hygiene.py)
- 앱: tests/r1/winlib.App(시험 모드 + PCDECK_HOME=%TEMP%\\pcdeck-r1t6\\...) + 대시보드 다리(tests/r2/common.Dash)로 IF-09 를 부른다
- 강제 종료 없음: 끝낼 때는 quit.txt(정상 종료)만. 안 끝나면 예외로 알린다.
- 결과 JSON 에는 경로 대신 자리표시(%TEMP%\\pcdeck-r3\\...)만 쓴다.
"""
import ctypes
import ctypes.wintypes as wt
import hashlib
import json
import os
import pathlib
import sys
import time

REPO = pathlib.Path(__file__).resolve().parents[2]
if str(REPO) not in sys.path:
    sys.path.insert(0, str(REPO))

from tests.r1.winlib import App, setup_utf8, user_idle_seconds, windows_of  # noqa: E402,F401
from tests.r2.common import Checks, Dash  # noqa: E402,F401
from tests.r2 import hygiene  # noqa: E402  R-018
from tests.harness import winproc  # noqa: E402

TEMP = pathlib.Path(os.environ.get("TEMP", ".")).resolve()
R3_ROOT = TEMP / "pcdeck-r3"
DEFAULT_EXE = pathlib.Path(os.environ.get("PCDECK_T7B_EXE", str(REPO / "target" / "release" / "pcdeck.exe")))
OUT_DIR = R3_ROOT / "t7b-results"
MIB = 1024 * 1024


def stamp():
    return time.strftime("%Y%m%d-%H%M%S")


def new_tree(name, own=True):
    """시험 트리(%TEMP%\\pcdeck-r3\\t7b-<이름>-<시각>). R-018: 이 실행이 만든 것이므로 앱이 끝난 뒤 프로세스 끝(atexit)에 정리된다 —
    시작 전 C: 여유 20 GiB 하한 확인. 다른 실행에 넘길 트리만 `own=False`. `PCDECK_KEEP_TEST_DIRS=1` 이면 남기고 최근 5개만 둔다."""
    hygiene.require_free_disk(what="T7b 시험 트리")
    t = R3_ROOT / ("t7b-%s-%s" % (name, stamp()))
    if own:
        hygiene.own(t)
    t.mkdir(parents=True, exist_ok=False)
    return t


def mask(p):
    """경로 자리표시 - %TEMP% 를 글자로 바꾼다(결과 파일에 사용자 경로를 남기지 않는다)."""
    s = str(p)
    t = str(TEMP)
    return s.replace(t, "%TEMP%") if s.lower().startswith(t.lower()) else "<경로>"


def write_file(p, nbytes, seed=b"", old_days=None):
    p = pathlib.Path(p)
    p.parent.mkdir(parents=True, exist_ok=True)
    chunk = hashlib.sha256(seed + str(p).encode("utf-8")).digest() * 2048  # 64 KiB 반복 패턴(파일마다 다름)
    with open(p, "wb") as f:
        left = nbytes
        while left > 0:
            n = min(left, len(chunk))
            f.write(chunk[:n])
            left -= n
    if old_days is not None:
        t = time.time() - old_days * 86400
        os.utime(p, (t, t))


def set_old(paths, days):
    t = time.time() - days * 86400
    for p in paths:
        os.utime(p, (t, t))


def folder_digest(root):
    """폴더(또는 파일)의 상대경로 + 내용 SHA-256 목록 해시, 파일 수, 바이트. 없으면 None."""
    root = pathlib.Path(root)
    if not root.exists():
        return None
    h = hashlib.sha256()
    n = 0
    total = 0
    items = [root] if root.is_file() else sorted(p for p in root.rglob("*") if p.is_file())
    for p in items:
        rel = "." if p == root else str(p.relative_to(root))
        fh = hashlib.sha256()
        with open(p, "rb") as f:
            for b in iter(lambda: f.read(1 << 20), b""):
                fh.update(b)
                total += len(b)
        h.update(rel.encode("utf-8") + b"\0" + fh.digest())
        n += 1
    return {"hash": h.hexdigest(), "files": n, "bytes": total}


def start_app(name, extra_args, harness=True):
    args = ["--fake-data=normal", "--no-hotkeys"] + (["--test-harness"] if harness else []) + list(extra_args)
    return App(str(DEFAULT_EXE), name, args).start(wait_s=30)


def open_dash(app, tab="storage", timeout=25):
    app.command("dashboard open " + tab, settle=0.5)
    ok1 = app.wait_event("dashboard-page-loaded", timeout=timeout) is not None
    d = Dash(app)
    ok2, _ = d.wait_js("document.getElementById('panel-%s')&&document.getElementById('panel-%s').hidden" % (tab, tab), False, timeout=timeout)
    return d, (ok1 and ok2)


def call(d, cmd, args=None, timeout=60):
    """IF-09 호출 -> ("ok", 값) 또는 ("err", {code, message_ko})."""
    r = d.call(cmd, args, timeout=timeout + 5, timeout_ms=int(timeout * 1000))
    if "ok" in r:
        return "ok", r["ok"]
    e = r.get("err")
    return "err", e


def wait_job_idle(d, timeout=600, poll=1.0):
    """storage.status 의 job 이 null 이 될 때까지. (끝났는가, 마지막 상태, 걸린 초)"""
    t0 = time.monotonic()
    last = None
    while time.monotonic() - t0 < timeout:
        k, v = call(d, "storage.status", None, timeout=20)
        last = v
        if k == "ok" and isinstance(v, dict) and v.get("job") in (None, ""):
            return True, v, time.monotonic() - t0
        time.sleep(poll)
    return False, last, time.monotonic() - t0


def mem(pid):
    m = winproc.memory_of(pid)
    return {k: m.get(k) for k in ("ws", "private_ws", "private_bytes", "peak_ws") if k in m}


def mem_mib(m):
    return {k: (round(v / MIB, 1) if isinstance(v, (int, float)) else v) for k, v in m.items()}


def save(name, obj):
    OUT_DIR.mkdir(parents=True, exist_ok=True)
    p = OUT_DIR / ("%s-%s.json" % (name, stamp()))
    p.write_text(json.dumps(obj, ensure_ascii=False, indent=1), encoding="utf-8")
    return p


def quit_app(app, timeout=40):
    try:
        return app.quit(timeout=timeout)
    except Exception as e:  # noqa: BLE001 - 정상 종료가 안 되면 알리기만(강제 종료 안 함)
        return "quit-error: %s" % e


user32 = ctypes.WinDLL("user32", use_last_error=True)
user32.GetDpiForWindow.argtypes = [ctypes.c_void_p]
user32.GetDpiForWindow.restype = ctypes.c_uint
user32.ClientToScreen.argtypes = [ctypes.c_void_p, ctypes.POINTER(wt.POINT)]


def client_origin(hwnd):
    pt = wt.POINT(0, 0)
    user32.ClientToScreen(ctypes.c_void_p(hwnd), ctypes.byref(pt))
    return pt.x, pt.y


def dpi_of(hwnd):
    return user32.GetDpiForWindow(ctypes.c_void_p(hwnd)) or 96
