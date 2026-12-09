"""R4-T4a 상주 메모리 1회 - 실제 수집기로 띄워(가짜 공급원 아님) Claude 기능 꺼짐/켜짐을 같은 절차로 재고 차이를 본다.

절차(각각 새 시험 홈): 시작 -> (켜짐이면 가짜 Claude 홈 + 중계기로 세션 3개·세션 파일 1개) -> 패널 열기·고정 -> (켜짐이면 칩 클릭
-> 카드) -> 패널 닫기(카드도) -> 대시보드 닫힌 상태로 memmeter(tests/harness/memmeter.py) 60초. 상한 = 100 MiB(F-D2).
꺼짐 = --claude-home 없음(F-04.1 부재 - 수신기·폴링 없음, R2c 와 같은 구성). 시험 홈·가짜 Claude 홈은 %TEMP%, 종료는 quit 만.

사용 (저장소 루트에서): python -I -X utf8 tests/r4/bar_mem.py [--idle-seconds 60]
"""

import json
import os
import pathlib
import re
import subprocess
import sys
import time

REPO = pathlib.Path(__file__).resolve().parents[2]
if str(REPO) not in sys.path:
    sys.path.insert(0, str(REPO))
from tests.r4 import bar_common as c  # noqa: E402

ARGS = sys.argv[1:]
IDLE = ARGS[ARGS.index("--idle-seconds") + 1] if "--idle-seconds" in ARGS else "60"


def measure(tag, claude_on):
    ch = None
    if claude_on:
        ch = c.BASE / f"claude-home-mem-{tag}"
        (ch / "sessions").mkdir(parents=True)
    app = c.App(c.BASE / f"home-mem-{tag}", claude_home=ch, fake_data=False)
    result = None
    try:
        app.start(f"M-{tag}")
        pid = app.pid
        if claude_on:
            for i, ev in enumerate(("SessionStart", "UserPromptSubmit", "Notification")):
                for s in ("m1", "m2", "m3"):
                    kw = {"notification_type": "permission_prompt"} if ev == "Notification" else {}
                    app.hook(ev, s, cwd=rf"C:\fake\work\{s}", **kw)
            sf = ch / "sessions" / f"{os.getpid()}.json"
            sf.write_text(json.dumps({"pid": os.getpid(), "sessionId": "m4", "cwd": r"C:\fake\work\m4", "status": "busy",
                                      "statusUpdatedAt": c.now_ms()}), encoding="utf-8")
            time.sleep(6)
        app.cmd("panel open", 1.2)
        app.cmd("panel pin", 0.8)
        if claude_on:
            app.mark()
            app.cmd("claude chipclick", 1.5)
            c.check(app.wait("claude-card-open", 4) is not None, f"M-{tag}: 카드 열림")
            text = c.wintext_of(app.dump(), "dump bar ")
            c.check(text is not None and "Claude 4" in text, f"M-{tag}: 칩 'Claude 4'", text)
        app.cmd("panel close", 1.0)
        env = dict(os.environ, PCDECK_HOME=str(app.home))
        out = subprocess.run([sys.executable, "-I", "-X", "utf8", str(REPO / "tests" / "harness" / "memmeter.py"),
                              "--pid", str(pid), "--label", f"r4-t4a-{tag}", "--idle-seconds", IDLE, "--interval", "5",
                              "--dashboard", "none", "--wait-start", "0"], env=env, capture_output=True)
        txt = out.stdout.decode("utf-8", errors="replace")
        print(txt[-900:], flush=True)
        c.check(out.returncode == 0, f"M-{tag}: memmeter 종료 코드 {out.returncode}")
        m = re.search(r"(\S+-summary\.json)", txt)
        if m and pathlib.Path(m.group(1)).exists():
            s = json.loads(pathlib.Path(m.group(1)).read_text(encoding="utf-8"))
            result = s
        c.check(app.quit() == 0, f"M-{tag}: 정상 종료")
    finally:
        app.ensure_stopped()
    return result


def main():
    c.common.hygiene.own_container(c.BASE)  # R-018: 비어 있으면 끝에 이 폴더를 치운다(홈은 App 이 등록)
    c.BASE.mkdir(parents=True, exist_ok=True)
    off = measure("off", False)
    on = measure("on", True)
    for tag, s in (("off", off), ("on", on)):
        print(f"== {tag}: {json.dumps(s, ensure_ascii=False)[:900] if s else None}", flush=True)
    return c.finish("R4-T4a bar_mem")


if __name__ == "__main__":
    sys.exit(main())
