"""R2b 상주 메모리 1회 - 실제 수집기로 띄우고, 타이머를 돌리고, 패널(메모 입력 칸 포함)을 열었다 닫은 뒤 대시보드 닫힌 상태로
memmeter(tests/harness/memmeter.py)를 60초 돌린다. 상한 = 100 MiB(F-D2). 시험 홈은 %TEMP%, 종료는 quit 명령으로만.

사용 (저장소 루트에서): python -I -X utf8 tests/r2b/mem_r2b.py [--exe <pcdeck.exe>] [--idle-seconds 60]
"""

import os
import pathlib
import subprocess
import sys
import time

REPO = pathlib.Path(__file__).resolve().parents[2]
if str(REPO) not in sys.path:
    sys.path.insert(0, str(REPO))
from tests.r2 import common  # noqa: E402
from tests.r2b import r2b_app as h  # noqa: E402

HOME = common.TEMP / f"pcdeck-r2b-mem-home-{common.stamp()}"


def main():
    if not h.check(h.EXE.exists(), f"실행 파일 있음 {h.EXE}"):
        return 1
    idle = h.arg_value("--idle-seconds") or "60"
    app = h.App(HOME, [])
    pid = None
    try:
        app.start("M")
        pid = app.proc.pid
        r = app.wreq(1, "widgets.timer.start", {"minutes": 25})
        h.check(r is not None and '"state":"running"' in r, "M: 25분 타이머 실행 중", r)
        app.cmd("panel open", 1.5)
        app.cmd("panel close", 1.5)
        lines = app.dump()
        h.check(h.line_with(lines, "dump note-edit none") is not None, "M: 패널·입력 칸 닫힘")
        env = dict(os.environ, PCDECK_HOME=str(HOME))
        out = subprocess.run([sys.executable, "-I", "-X", "utf8", str(REPO / "tests" / "harness" / "memmeter.py"),
                              "--pid", str(pid), "--label", "r2b-mem", "--idle-seconds", idle, "--interval", "5",
                              "--dashboard", "none", "--wait-start", "0"], env=env, capture_output=True)
        txt = out.stdout.decode("utf-8", errors="replace")
        print(txt[-1500:], flush=True)
        h.check(out.returncode == 0, f"M: memmeter 종료 코드 {out.returncode}", out.stderr.decode("utf-8", errors="replace")[-400:])
        h.check(app.quit() == 0, "M: quit -> 종료 코드 0")
    finally:
        app.ensure_stopped()
    time.sleep(1.0)
    if pid is not None:
        h.check(not h.pid_alive(pid), f"M: 띄운 pcdeck(pid {pid}) 남은 것 0")
    return h.finish("R2b 상주 메모리")


if __name__ == "__main__":
    sys.exit(main())
