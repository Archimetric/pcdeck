"""R2c-T0 (UX-1) 실앱 검증 - 패널에서 비어 있는 [수업] 을 누르면 뜨는 카드가 상태를 먼저 말하는가.

흐름 (시험 모드 PCDECK_HOME = 새 %TEMP% 폴더, 실제 마우스 없음 - 시험 제어 `click` 이 버튼 가운데로 WM_LBUTTONUP 을 게시한다.
창 프로시저의 적중 판정·동작은 사람이 누를 때와 같은 길):
  A. 모드가 아직 저장되지 않은 홈 -> 패널 [수업] -> 카드 문구 -> [닫기] -> 카드 사라짐
  B. 항목 없는 [수업] 을 저장(modes.save) -> 패널 [수업] -> 카드 문구 -> [고르러 가기] -> 대시보드 열기 요청(tab=modes)
  C. 정상 종료(quit 명령) -> 프로세스 번호로 남은 것 0 확인
안전 장치: 운영 폴더·사용자의 DB·~/.claude 를 쓰지 않는다(홈은 %TEMP% 아래만). 프로세스를 강제로 끝내지 않는다.

사용 (저장소 루트에서): python -I -X utf8 tests/r2c/ux1_card.py
    준비: `cargo build -p pcdeck` (target/debug/pcdeck.exe) 또는 release. PCDECK_EXE 환경 변수로 지정할 수도 있다.
"""

import json
import os
import pathlib
import subprocess
import sys
import time

REPO = pathlib.Path(__file__).resolve().parents[2]
if str(REPO) not in sys.path:
    sys.path.insert(0, str(REPO))
from tests.r2 import common  # noqa: E402

common.setup_utf8()

STAMP = common.stamp()
HOME = common.TEMP / f"pcdeck-r2c-ux1-home-{STAMP}"
HEAD = "[수업] 모드에 닫을 프로그램이 아직 없습니다"
TAIL = "대시보드에서 고르세요"
FAILS = []


def pick_exe():
    env = os.environ.get("PCDECK_EXE")
    if env:
        return pathlib.Path(env)
    for sub in ("debug", "release"):
        p = REPO / "target" / sub / "pcdeck.exe"
        if p.exists():
            return p
    return REPO / "target" / "debug" / "pcdeck.exe"


EXE = pick_exe()


def check(cond, what, detail=""):
    print(("PASS " if cond else "FAIL ") + what + ((" :: " + str(detail)) if detail and not cond else ""), flush=True)
    if not cond:
        FAILS.append(what)
    return cond


def pid_alive(pid):
    r = subprocess.run(["tasklist", "/FO", "CSV", "/NH", "/FI", f"PID eq {pid}"], capture_output=True)
    return f'"{pid}"' in r.stdout.decode("utf-8", errors="replace")


class App:
    def __init__(self):
        self.proc = None
        self.pos = 0
        self.last_cmd = 0.0

    @property
    def log_path(self):
        return HOME / "events.log"

    def start(self):
        assert common.under_temp(HOME), "시험 홈은 %TEMP% 아래여야 한다"
        # R-018: 이 실행이 만든 시험 홈 — pcdeck 가 끝난 뒤 프로세스 끝(atexit)에 정리(도는 중이면 경고만)
        common.hygiene.require_free_disk(what="R2c UX1 실앱 시험 홈")
        common.hygiene.own(HOME, alive=lambda: self.proc is not None and self.proc.poll() is None)
        HOME.mkdir(parents=True, exist_ok=True)
        env = dict(os.environ, PCDECK_HOME=str(HOME))
        self.pos = self.log_path.stat().st_size if self.log_path.exists() else 0
        self.proc = subprocess.Popen([str(EXE), "--test-mode", "--test-harness", "--no-hotkeys"], env=env,
                                     stdin=subprocess.DEVNULL, stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL)
        print("pcdeck pid", self.proc.pid, "exe", EXE, "home", HOME, flush=True)
        self.wait("ready pid=", 25)
        self.wait("mode-engine started", 15)
        time.sleep(1.0)

    def lines(self):
        if not self.log_path.exists():
            return []
        with open(self.log_path, "rb") as f:
            f.seek(self.pos)
            data = f.read()
        return data.decode("utf-8", errors="replace").splitlines()

    def mark(self):
        self.pos = self.log_path.stat().st_size

    def wait(self, needle, timeout):
        deadline = time.time() + timeout
        while time.time() < deadline:
            for l in self.lines():
                if needle in l:
                    return l
            if self.proc and self.proc.poll() is not None:
                break
            time.sleep(0.2)
        return None

    def cmd(self, text, settle=0.8):
        gap = 0.7 - (time.time() - self.last_cmd)
        if gap > 0:
            time.sleep(gap)
        ctrl = HOME / "control"
        ctrl.mkdir(exist_ok=True)
        tmp = ctrl / "command.txt.tmp"
        tmp.write_text(text + "\n", encoding="utf-8")
        os.replace(tmp, ctrl / "command.txt")
        self.last_cmd = time.time()
        time.sleep(settle)

    def req(self, rid, cmd, args):
        self.mark()
        self.cmd("mode req " + json.dumps({"v": 1, "id": rid, "cmd": cmd, "args": args}, ensure_ascii=False))
        line = self.wait(f"mode-reply id={rid} ", 20)
        return json.loads(line.split(" json=", 1)[1]) if line else None

    def card_text(self):
        """지금 미리보기 카드의 창 텍스트(접근성 이름 = 그린 글자)."""
        self.mark()
        self.cmd("dump", 1.0)
        for l in self.lines():
            if "dump mode-card kind=Preview" in l and "wintext=" in l:
                return l.split("wintext=", 1)[1]
        return None

    def quit(self):
        self.cmd("quit", 0.2)
        try:
            return self.proc.wait(30)
        except subprocess.TimeoutExpired:
            return None


def open_empty_card(app, tag):
    app.mark()
    app.cmd("panel open", 1.2)
    app.cmd("click panel 수업", 0.5)
    check(app.wait("mode-preview-open", 15) is not None, f"{tag}: 패널 [수업] 클릭 -> 미리보기 열림 기록")
    line = app.wait("mode-preview-empty", 5)
    check(line is not None and "empty" in line, f"{tag}: 빈 모드 경로(mode-preview-empty)", line)
    if line:
        print("  기록:", line[line.index("mode-preview-empty"):], flush=True)
    text = app.card_text()
    print("  카드 창 텍스트:", text, flush=True)
    check(text is not None and HEAD in text, f"{tag}: 제목 = {HEAD!r}", text)
    check(text is not None and f"{HEAD} | {TAIL}" in text, f"{tag}: 첫 줄 = {TAIL!r}", text)
    check(text is not None and "고르러 가기" in text and "닫기" in text, f"{tag}: 버튼 [고르러 가기] [닫기]", text)
    check(text is not None and "편집" not in text, f"{tag}: '편집' 문구 없음", text)
    return text


def main():
    check(EXE.exists(), f"실행 파일 있음 {EXE}")
    if not EXE.exists():
        return 1
    app = App()
    pid = None
    try:
        app.start()
        pid = app.proc.pid

        print("== A. 저장된 모드 없음 -> [수업] -> 카드 -> [닫기]", flush=True)
        open_empty_card(app, "A")
        app.mark()
        app.cmd("click preview 닫기", 0.8)
        check(app.wait("mode-card-action kind=Preview button=2", 8) is not None, "A: [닫기] 가 카드에 전달됨")
        app.mark()
        app.cmd("dump", 1.0)
        check(not any("dump mode-card kind=Preview" in l for l in app.lines()), "A: [닫기] 뒤 카드 사라짐")

        print("== B. 항목 없는 [수업] 저장 -> [수업] -> 카드 -> [고르러 가기]", flush=True)
        r = app.req(701, "modes.save", {"preset": {"name": "수업", "kind": "class", "items": []}})
        print("  modes.save ->", json.dumps(r, ensure_ascii=False)[:200], flush=True)
        check(r is not None and "ok" in r, "B: 빈 [수업] 저장", r)
        time.sleep(1.5)
        open_empty_card(app, "B")
        app.mark()
        app.cmd("click preview 고르러 가기", 0.8)
        check(app.wait("mode-card-action kind=Preview button=3", 8) is not None, "B: [고르러 가기] 가 카드에 전달됨(button=3)")
        line = app.wait("dashboard-open-requested tab=modes", 8)
        check(line is not None, "B: 대시보드 작업 모드 탭 열기 요청 기록 (dashboard-open-requested tab=modes)")
        if line:
            print("  기록:", line, flush=True)
        app.mark()
        app.cmd("dump", 1.0)
        check(not any("dump mode-card kind=Preview" in l for l in app.lines()), "B: [고르러 가기] 뒤 카드 사라짐")
        app.cmd("dashboard close", 1.0)

        print("== C. 정상 종료", flush=True)
        code = app.quit()
        check(code == 0, "C: quit 명령 -> 종료 코드 0", code)
    finally:
        if app.proc and app.proc.poll() is None:
            print("pcdeck 가 아직 실행 중 - quit 명령을 다시 보냄", flush=True)
            app.cmd("quit", 0.2)
            try:
                app.proc.wait(20)
            except subprocess.TimeoutExpired:
                print("pcdeck 가 끝나지 않음 pid", app.proc.pid, flush=True)
    if pid is not None:
        time.sleep(1.0)
        check(not pid_alive(pid), f"C: 띄운 pcdeck(pid {pid}) 남은 것 0")
    print(f"home {HOME}")
    print("결과:", "전부 통과" if not FAILS else f"실패 {len(FAILS)}건: {FAILS}")
    return 1 if FAILS else 0


if __name__ == "__main__":
    sys.exit(main())
