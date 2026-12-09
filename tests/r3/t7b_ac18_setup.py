"""R3-D7 AC-18 준비 (제품 결정 T-2 "허락") - 개발자의 실제 OneDrive(개인) 루트 아래 **새 시험 폴더 1개**만 만들고 임의 데이터
약 50 MiB 를 쓴 뒤 업로드(동기화 완료)를 기다린다.

  python -I -X utf8 tests/r3/t7b_ac18_setup.py            새 폴더 만들기 + 쓰기 + 업로드 대기(최대 30분)
  python -I -X utf8 tests/r3/t7b_ac18_setup.py --wait     이미 만든 폴더(상태 파일)의 업로드만 다시 기다림

지키는 것:
- OneDrive 루트는 환경 변수 `OneDrive`(없으면 `OneDriveConsumer`)로만 찾는다. **루트를 열거하지 않는다** - 시험 폴더 이름 하나만
  만들고(이미 있으면 거부 - 덮어쓰지 않음), 그 폴더 안만 읽는다.
- 파일 10개 x 5 MiB(os.urandom). 그중 1개는 "항상 이 장치에 유지"(PINNED) - attrib.exe +P 로 그 파일 하나에만(시험 데이터 준비 -
  제품 경로가 아니다. 이 하네스의 유일한 속성 쓰기이고 대상은 방금 만든 시험 파일 1개).
- 지우지 않는다. 끝나도 폴더는 그대로 둔다(처리 = 개발자 결정).
- 결과 파일에는 경로 대신 `<OneDrive>\\pcdeck-ac18-test-...` 자리표시만 쓴다. 계정·사용자 값 없음.
업로드 완료 판정: 노출 모드(프로세스 단위)로 각 파일의 디렉터리 항목 속성·재분석 태그를 읽어 CfGetPlaceholderStateFromAttributeTag 가
IN_SYNC 를 돌려주면 그 파일은 동기화 완료. 10개 전부 IN_SYNC 가 될 때까지 15초마다(최대 30분).
"""
import json
import os
import pathlib
import subprocess
import sys
import time

REPO = pathlib.Path(__file__).resolve().parents[2]
sys.path.insert(0, str(REPO))
sys.path.insert(0, str(REPO / "spikes" / "s3-onedrive"))
import s3_lib  # noqa: E402
from tests.r3.t7b_common import OUT_DIR, R3_ROOT, save, setup_utf8, stamp  # noqa: E402

FILES = 10
FILE_MIB = 5
PINNED_INDEX = 0
WAIT_LIMIT_S = 30 * 60
STATE = R3_ROOT / "t7b-results" / "ac18-state.json"


def od_root():
    r = os.environ.get("OneDrive") or os.environ.get("OneDriveConsumer")
    if not r:
        raise SystemExit("OneDrive 환경 변수가 없습니다 - 미실행")
    p = pathlib.Path(r)
    if not p.is_dir():
        raise SystemExit("OneDrive 루트 폴더가 없습니다 - 미실행")
    return p


def masked(name):
    return "<OneDrive>\\" + name


def file_names():
    return ["ac18-%02d%s.bin" % (i, "-pinned" if i == PINNED_INDEX else "") for i in range(FILES)]


def states(folder):
    out = {}
    for n in file_names():
        p = folder / n
        a, tag = s3_lib.entry_info(p)
        st = s3_lib.placeholder_state(p)
        alloc, eof = s3_lib.allocation_size(p)
        out[n] = {"attrs": s3_lib.describe_attrs(a), "tag": "0x%X" % tag if tag else "0", "state": s3_lib.describe_state(st),
                  "in_sync": bool(st is not None and st != s3_lib.CF_PLACEHOLDER_STATE_INVALID and st & s3_lib.CF_PLACEHOLDER_STATE_IN_SYNC),
                  "alloc": alloc, "eof": eof}
    return out


def create():
    root = od_root()
    name = "pcdeck-ac18-test-" + stamp()
    folder = root / name
    folder.mkdir(exist_ok=False)  # 이미 있으면 예외 - 덮어쓰지 않는다
    for i, n in enumerate(file_names()):
        with open(folder / n, "wb") as f:
            for _ in range(FILE_MIB):
                f.write(os.urandom(1 << 20))
    pinned = folder / file_names()[PINNED_INDEX]
    cp = subprocess.run(["attrib.exe", "+P", str(pinned)], capture_output=True)
    attrib = {"returncode": cp.returncode, "stdout": cp.stdout.decode("oem", errors="replace").replace(str(root), "<OneDrive>")[:200]}
    STATE.parent.mkdir(parents=True, exist_ok=True)
    STATE.write_text(json.dumps({"folder_name": name, "created": stamp(), "files": FILES, "file_mib": FILE_MIB,
                                 "pinned": file_names()[PINNED_INDEX]}, ensure_ascii=False), encoding="utf-8")
    return folder, name, attrib


def main():
    setup_utf8()
    prev = s3_lib.expose_placeholders()
    rep = {"expose_prev_mode": prev}
    if "--wait" in sys.argv:
        st = json.loads(STATE.read_text(encoding="utf-8"))
        name = st["folder_name"]
        folder = od_root() / name
        rep["mode"] = "wait-only"
    else:
        folder, name, attrib = create()
        rep["mode"] = "create"
        rep["attrib_pinned"] = attrib
    rep["folder"] = masked(name)
    rep["bytes_total"] = FILES * FILE_MIB * (1 << 20)
    print("시험 폴더:", masked(name), "파일", FILES, "x", FILE_MIB, "MiB")
    t0 = time.monotonic()
    polls = []
    done = False
    while time.monotonic() - t0 < WAIT_LIMIT_S:
        s = states(folder)
        n_sync = sum(1 for v in s.values() if v["in_sync"])
        polls.append({"t": round(time.monotonic() - t0, 1), "in_sync": n_sync})
        print("  %6.0f초  IN_SYNC %d/%d" % (time.monotonic() - t0, n_sync, FILES), flush=True)
        if n_sync == FILES:
            done = True
            break
        time.sleep(15)
    rep["upload_done"] = done
    rep["wait_s"] = round(time.monotonic() - t0, 1)
    rep["polls_tail"] = polls[-10:]
    rep["final_states"] = states(folder)
    out = save("ac18setup", rep)
    print("업로드 완료:", done, "(%.0f초)" % rep["wait_s"], "->", str(out).replace(str(R3_ROOT), "%TEMP%\\pcdeck-r3"))
    return 0 if done else 3


if __name__ == "__main__":
    sys.exit(main())
