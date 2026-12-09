"""R2c-T3a 실앱 검증 - 패널 [일괄 최적화] -> 미리보기 카드 -> ② 실행 -> 막대 [되돌리기] -> 되돌리기, 압박 알림 링크, 카드 닫은 뒤 클릭 통과.

흐름 (시험 모드 PCDECK_HOME = 새 %TEMP% 폴더, 실제 마우스 없음 - 시험 제어 `click` 이 버튼 가운데로 WM_LBUTTONUP 을 게시한다.
창 프로시저의 적중 판정·동작은 사람이 누를 때와 같은 길):
  A. 패널 [일괄 최적화] -> 카드: F-18.4 원문·①②·지금 메모리, 빈 ② 비활성 + "닫을 앱을 먼저 고르세요" + [고르러 가기],
     비활성 [② 실행] 을 눌러도 아무 일 없음, 긴 문구 줄바꿈(wrapped_lines), [고르러 가기] -> 대시보드 #optimize 열기 요청
  B. 시험 창 프로그램 2개를 띄우고 optimize.heavy_save 로 그 둘만 저장 -> 카드 -> **안전 게이트**(② 의 닫을 줄이 전부 이 시험이 띄운
     시험 창이고 번호도 이 시험의 것) -> [② 실행] -> 두 시험 창 정상 종료, state=active, 결과 카드 GB 줄, 막대 "일괄 최적화 ②",
     패널 [되돌리기] -> 되돌리기 -> reverted + 시험 창 다시 실행됨
  C. ① : **실행하지 않는다** - core·앱에 ① 대상을 시험 더미로 한정하는 길(시험 제어 대상 필터)이 없어서, 누르면 개발자 PC 의 실제
     프로세스 작업 집합을 줄이게 된다. 미리보기 값·버튼 상태만 본다. 미리보기가 회의·녹화 경고(meeting_warning)를 내면 [① 실행] 이
     실행 대신 확인 카드로 가는지 보고 [돌아가기] (확인 카드는 실행하지 않는다 - 그 경우에만 누른다).
  D. 카드를 닫은 뒤 클릭 통과 - WindowFromPoint(시스템 적중 판정)로 카드가 있던 자리가 더 이상 pcdeck 창이 아님(양성 대조: 열려
     있을 때는 카드 창). 실제 마우스(clicktest)는 `--real-mouse` 일 때만(사용자가 PC 를 쓰지 않을 때).
  E. 상주 메모리 한 번(memmeter, 대시보드 닫은 상태) - `--mem` 일 때
  F. 정상 종료(quit) -> 띄운 pcdeck·시험 창 남은 것 0
  G. 압박 알림 링크(--fake-data=danger, 새 홈): 60초 뒤 압박 알림 말풍선 -> [일괄 최적화 열기] -> 패널 + 미리보기 카드, 실행 0
     (events.log 에 optimize.apply 0, DB mode_run_actions 의 trim_working_set 0) - `--skip-alert` 로 건너뜀
안전 장치: 운영 폴더·사용자의 DB·~/.claude 를 쓰지 않는다(홈은 %TEMP% 아래만). 프로세스를 강제로 끝내지 않는다(시험 창은 정지 파일,
pcdeck 는 quit 명령). 사용자의 실제 앱을 ①·② 대상으로 삼지 않는다(② 안전 게이트, ① 미실행).

사용 (저장소 루트에서): python -I -X utf8 tests/r2c/t3a_optimize.py [--mem] [--real-mouse] [--skip-alert]
    준비: `cargo build --release -p pcdeck` + `cargo test -p pcdeck-core --no-run`(시험 창 프로그램 원본 modes_real-*.exe)
"""

import ctypes
import ctypes.wintypes as wt
import json
import os
import pathlib
import re
import sqlite3
import subprocess
import sys
import time

REPO = pathlib.Path(__file__).resolve().parents[2]
if str(REPO) not in sys.path:
    sys.path.insert(0, str(REPO))
from tests.r2 import common  # noqa: E402
from tests.r2.common import PREFIX, pids_of  # noqa: E402

common.setup_utf8()

STAMP = common.stamp()
HOME = common.TEMP / f"pcdeck-r2c-t3a-home-{STAMP}"
HOME_ALERT = common.TEMP / f"pcdeck-r2c-t3a-alert-home-{STAMP}"
EXE = pathlib.Path(os.environ.get("PCDECK_EXE") or common.release_exe())
ARGS = set(sys.argv[1:])

# 03 F-18.4·F-18.8·F-18.10 원문 (core modes/optimize/text.rs 와 같은 글자 - core 시험이 03 과 대조한다)
TRIM_NOTICE = ("프로그램은 닫지 않고, 지금 안 쓰는 메모리를 디스크로 내보냅니다. '사용 중 메모리' 숫자는 바로 줄지만 가상 메모리 부족의 "
               "원인인 커밋 차지는 거의 줄지 않습니다. 그 프로그램을 다시 쓰면 잠깐 느려질 수 있습니다. 커밋 차지를 줄이려면 ② (프로그램 닫기)를 쓰세요.")
EMPTY_LIST = "닫을 앱을 먼저 고르세요"
MEETING_WARNING = "회의·녹화 중에는 ① 을 권하지 않습니다"
GB_LINE = re.compile(r"커밋 차지 [\d.]+ → [\d.]+ GB · 사용 중 메모리 [\d.]+ → [\d.]+ GB")

FAILS = []
NOTES = []


def check(cond, what, detail=""):
    print(("PASS " if cond else "FAIL ") + what + ((" :: " + str(detail)[:400]) if detail and not cond else ""), flush=True)
    if not cond:
        FAILS.append(what)
    return cond


def note(text):
    print("NOTE " + text, flush=True)
    NOTES.append(text)


def pid_alive(pid):
    r = subprocess.run(["tasklist", "/FO", "CSV", "/NH", "/FI", f"PID eq {pid}"], capture_output=True)
    return f'"{pid}"' in r.stdout.decode("utf-8", errors="replace")


# ------------------------------------------------------------------ WindowFromPoint (마우스를 움직이지 않는 적중 판정)

user32 = ctypes.WinDLL("user32", use_last_error=True)
# pcdeck 은 모니터별 DPI 인식(물리 px)이다. 이 시험도 같게 맞춘다 - 안 하면 WindowFromPoint·작업 영역이 논리 좌표로 바뀌어
# 125% 화면에서 카드 사각형(물리 px)과 1.25배 어긋난다(첫 실행에서 양성 대조가 이것을 잡았다).
user32.SetProcessDpiAwarenessContext.argtypes = [ctypes.c_void_p]
user32.SetProcessDpiAwarenessContext.restype = wt.BOOL
DPI_AWARE = bool(user32.SetProcessDpiAwarenessContext(ctypes.c_void_p(-4)))  # PER_MONITOR_AWARE_V2


class MONITORINFO(ctypes.Structure):
    _fields_ = [("cbSize", wt.DWORD), ("rcMonitor", wt.RECT), ("rcWork", wt.RECT), ("dwFlags", wt.DWORD)]


user32.MonitorFromPoint.argtypes = [wt.POINT, wt.DWORD]
user32.MonitorFromPoint.restype = wt.HMONITOR
user32.GetMonitorInfoW.argtypes = [wt.HMONITOR, ctypes.POINTER(MONITORINFO)]
user32.GetMonitorInfoW.restype = wt.BOOL


def primary_work_area():
    mi = MONITORINFO(cbSize=ctypes.sizeof(MONITORINFO))
    if not user32.GetMonitorInfoW(user32.MonitorFromPoint(wt.POINT(0, 0), 1), ctypes.byref(mi)):
        return None
    w = mi.rcWork
    return (w.left, w.top, w.right, w.bottom)


def exe_of(pid):
    r = subprocess.run(["tasklist", "/FO", "CSV", "/NH", "/FI", f"PID eq {pid}"], capture_output=True)
    row = r.stdout.decode("utf-8", errors="replace").strip().split(",")
    return row[0].strip('"') if row and row[0] else "?"


user32.WindowFromPoint.argtypes = [wt.POINT]
user32.WindowFromPoint.restype = wt.HWND
user32.GetAncestor.argtypes = [wt.HWND, wt.UINT]
user32.GetAncestor.restype = wt.HWND
user32.GetWindowThreadProcessId.argtypes = [wt.HWND, ctypes.POINTER(wt.DWORD)]
user32.GetWindowThreadProcessId.restype = wt.DWORD
user32.IsWindow.argtypes = [wt.HWND]
user32.IsWindow.restype = wt.BOOL
GA_ROOT = 2


def owner_at(x, y):
    """(그 지점 창의 최상위 창 번호, 그 창의 프로세스 번호)."""
    h = user32.WindowFromPoint(wt.POINT(x, y))
    if not h:
        return 0, 0
    root = user32.GetAncestor(h, GA_ROOT) or h
    pid = wt.DWORD(0)
    user32.GetWindowThreadProcessId(root, ctypes.byref(pid))
    return int(root or 0), pid.value


RECT_RE = re.compile(r"rect=\((-?\d+),(-?\d+)\)-\((-?\d+),(-?\d+)\)")


# ------------------------------------------------------------------ 앱

class App:
    def __init__(self, home, extra_args=()):
        self.home = home
        self.extra = list(extra_args)
        self.proc = None
        self.pos = 0
        self.last_cmd = 0.0
        # R-018: 이 실행이 만든 시험 홈은 pcdeck 가 끝난 뒤 프로세스 끝(atexit)에 정리된다(도는 중이면 경고만 — 강제 종료 없음)
        common.hygiene.require_free_disk(what="R2c 실앱 시험 홈")
        common.hygiene.own(self.home, alive=lambda: self.proc is not None and self.proc.poll() is None)

    @property
    def log_path(self):
        return self.home / "events.log"

    def start(self):
        assert common.under_temp(self.home), "시험 홈은 %TEMP% 아래여야 한다"
        self.home.mkdir(parents=True, exist_ok=True)
        env = dict(os.environ, PCDECK_HOME=str(self.home))
        self.pos = self.log_path.stat().st_size if self.log_path.exists() else 0
        self.proc = subprocess.Popen([str(EXE), "--test-mode", "--test-harness", "--no-hotkeys"] + self.extra, env=env,
                                     stdin=subprocess.DEVNULL, stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL)
        print("pcdeck pid", self.proc.pid, "exe", EXE, "home", self.home, "args", self.extra, flush=True)
        check(self.wait("ready pid=", 25) is not None, "pcdeck 시작(ready)")
        check(self.wait("mode-engine started", 15) is not None, "모드 엔진 시작")
        time.sleep(1.0)

    def all_lines(self):
        if not self.log_path.exists():
            return []
        return self.log_path.read_bytes().decode("utf-8", errors="replace").splitlines()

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
        ctrl = self.home / "control"
        ctrl.mkdir(exist_ok=True)
        tmp = ctrl / "command.txt.tmp"
        tmp.write_text(text + "\n", encoding="utf-8")
        os.replace(tmp, ctrl / "command.txt")
        self.last_cmd = time.time()
        time.sleep(settle)

    def oreq(self, rid, cmd, args):
        self.mark()
        self.cmd("optimize req " + json.dumps({"v": 1, "id": rid, "cmd": cmd, "args": args}, ensure_ascii=False))
        line = self.wait(f"optimize-reply id={rid} ", 30)
        return json.loads(line.split(" json=", 1)[1]) if line else None

    def dump_lines(self):
        self.mark()
        self.cmd("dump", 1.2)
        return self.lines()

    def card(self):
        """(창 텍스트, 사각형(l,t,r,b), hwnd) - 미리보기 카드 자리."""
        for l in self.dump_lines():
            if "dump mode-card kind=Preview" in l and "wintext=" in l:
                m = RECT_RE.search(l)
                h = re.search(r"hwnd=0x([0-9a-f]+)", l)
                return (l.split("wintext=", 1)[1], tuple(int(x) for x in m.groups()) if m else None, int(h.group(1), 16) if h else 0)
        return (None, None, 0)

    def quit(self):
        self.cmd("quit", 0.2)
        try:
            return self.proc.wait(30)
        except subprocess.TimeoutExpired:
            return None


def open_card(app, tag, via_panel=True):
    app.mark()
    if via_panel:
        app.cmd("panel open", 0.3)
        app.cmd("click panel 일괄 최적화", 0.3)
        ok = app.wait("optimize-open source=panel", 10)
    else:
        app.cmd("optimize open", 0.3)
        ok = app.wait("optimize-open source=action", 10)
    check(ok is not None, f"{tag}: [일괄 최적화] -> 카드 열림 기록 ({'패널 버튼' if via_panel else '열기 동작'})")
    t = app.wait("optimize-preview-ready step=trim", 30)
    c = app.wait("optimize-preview-ready step=close", 30)
    check(t is not None and c is not None, f"{tag}: ①·② 미리보기 둘 다 받음")
    time.sleep(0.8)
    return t, c


def parse_close_lines(line):
    m = re.search(r"lines=\[(.*?)\] freed=", line or "")
    if not m:
        return []
    out = []
    for raw in re.findall(r'"([^"]*)"', m.group(1)):
        parts = raw.split(":")
        out.append((parts[0], parts[1] == "true"))
    return out


def no_apply_since(app, what):
    bad = [l for l in app.lines() if "optimize-apply-start" in l or "cmd=optimize.apply" in l]
    check(not bad, what, bad[:2])


# ------------------------------------------------------------------ 본 흐름

def main_flow(fx):
    app = App(HOME)
    pid = None
    try:
        app.start()
        pid = app.proc.pid

        print("== A. 빈 상태 카드", flush=True)
        app.mark()
        trim_line, close_line = open_card(app, "A")
        text, rect, _ = app.card()
        print("  카드 창 텍스트:", text, flush=True)
        check(text is not None and "일괄 최적화 미리보기" in text, "A: 카드 제목", text)
        check(text is not None and TRIM_NOTICE in text, "A: F-18.4 문구 원문 그대로(카드 안)", text)
        check(text is not None and "① 앱은 그대로, 안 쓰는 메모리 내보내기" in text and "② 미리 고른 무거운 앱 닫기" in text, "A: ①·② 제목", text)
        check(text is not None and re.search(r"지금 커밋 차지 [\d.]+ GB · 사용 중 메모리 [\d.]+ GB", text) is not None, "A: 지금 커밋 차지·사용 중 메모리", text)
        check(text is not None and re.search(r"대상 \d+개 · 작업 집합 [\d.]+ GB|지금 줄일 수 있는 프로그램이 없습니다", text) is not None,
              "A: ① 대상 수·작업 집합 합", text)
        check(text is not None and EMPTY_LIST in text, "A: 빈 ② -> '닫을 앱을 먼저 고르세요'", text)
        check(text is not None and "② 실행(누를 수 없음)" in text, "A: 빈 ② -> [② 실행] 비활성", text)
        check(text is not None and "고르러 가기" in text, "A: 빈 ② -> [고르러 가기]", text)
        shown = [l for l in app.all_lines() if "mode-card-shown kind=Preview" in l]
        wrapped = int(re.search(r"wrapped_lines=(\d+)", shown[-1]).group(1)) if shown else 0
        check(wrapped >= 1, f"A: 긴 문구는 카드 안에서 줄바꿈 (wrapped_lines={wrapped})", shown[-1:] if shown else "")
        print("  ① 미리보기:", trim_line[trim_line.index("step=trim"):] if trim_line else None, flush=True)
        app.mark()
        app.cmd("click preview ② 실행", 1.5)
        check(not any("mode-card-action kind=Preview button=12" in l for l in app.lines()), "A: 비활성 [② 실행] 은 눌리지 않음")
        no_apply_since(app, "A: 실행 요청 0 (비활성 버튼)")
        app.mark()
        app.cmd("click preview 고르러 가기", 0.8)
        check(app.wait("dashboard-open-requested tab=optimize", 8) is not None, "A: [고르러 가기] -> 대시보드 #optimize 열기 요청")
        app.cmd("dashboard close", 1.5)
        app.mark()
        app.cmd("dump", 1.0)
        check(not any("dump mode-card kind=Preview" in l for l in app.lines()), "A: [고르러 가기] 뒤 카드 사라짐")

        print("== B. 시험 창 2개 -> heavy_save -> ② 실행 -> 되돌리기", flush=True)
        names = [fx.new_name("obey", 1), fx.new_name("obey", 2)]
        pids = []
        for n in names:
            pids += fx.launch(n)
        print("  시험 창:", names, pids, flush=True)
        r = app.oreq(801, "optimize.heavy_save", {"items": [common.close_item(n) for n in names]})
        print("  heavy_save ->", json.dumps(r, ensure_ascii=False)[:200], flush=True)
        check(r is not None and "ok" in r, "B: optimize.heavy_save (시험 창 2개만)", r)
        time.sleep(1.0)
        app.mark()
        _, close_line = open_card(app, "B")
        lines = parse_close_lines(close_line)
        print("  ② 미리보기 줄:", lines, flush=True)
        closing = [n for n, will in lines if will]
        gate = (sorted(closing) == sorted(names)
                and all(n.lower().startswith(PREFIX) for n in closing)
                and all(set(pids_of(n)) <= set(pids) and pids_of(n) for n in closing))
        if not check(gate, "B: 안전 게이트 - ② 의 닫을 줄 = 이 시험이 띄운 시험 창 2개뿐(번호 포함)", lines):
            app.cmd("click preview 닫기", 0.8)
            raise SystemExit("안전 게이트 실패 - ② 를 누르지 않고 멈춤")
        text, _, _ = app.card()
        check(text is not None and "② 실행(누를 수 없음)" not in text and "② 실행" in text, "B: [② 실행] 활성", text)
        check(text is not None and "예상 확보 커밋" in text and "닫으면 저장하지 않은 작업이 사라질 수 있습니다" in text, "B: 예상 확보·저장 안내", text)
        app.mark()
        app.cmd("click preview ② 실행", 0.3)
        check(app.wait("optimize-apply-start step=close", 8) is not None, "B: [② 실행] -> 실행 시작(카드 버튼)")
        busy = [l for l in app.dump_lines() if "dump modes bar=" in l]
        print("  실행 중 막대:", busy[:1], flush=True)
        applied = app.wait("optimize-applied step=close", 60)
        check(applied is not None and "state=active" in applied, "B: ② 결과 state=active", applied)
        print("  ", applied[applied.index("optimize-applied"):] if applied else None, flush=True)
        deadline = time.time() + 15
        while any(pids_of(n) for n in names) and time.time() < deadline:
            time.sleep(0.3)
        check(not any(pids_of(n) for n in names), "B: 두 시험 창 정상 종료(WM_CLOSE)")
        time.sleep(1.0)
        text, _, _ = app.card()
        print("  결과 카드:", text, flush=True)
        check(text is not None and "일괄 최적화 ② 결과" in text, "B: 결과 카드 제목", text)
        check(text is not None and GB_LINE.search(text) is not None, "B: '커밋 차지 A → B GB · 사용 중 메모리 X → Y GB'", text)
        check(text is not None and "성공 2" in text, "B: 요약 성공 2", text)
        dl = app.dump_lines()
        bar = [l for l in dl if "dump modes bar=" in l]
        opt = [l for l in dl if "dump optimize preset=" in l]
        print("  ", bar[:1], opt[:1], flush=True)
        check(bool(bar) and "일괄 최적화 ② " in bar[0] and "revert_label: Some(\"되돌리기\")" in bar[0], "B: 막대 '일괄 최적화 ② N분' + 패널 [되돌리기]", bar[:1])
        check(bool(opt) and "current_is_optimize=true" in opt[0], "B: 지금 실행 = 일괄 최적화 ②", opt[:1])
        tray = [l for l in dl if "dump tray-menu" in l]
        check(bool(tray) and "모드 되돌리기" in tray[0], "B: 트레이 '모드 되돌리기'", tray[:1])
        app.cmd("click preview 닫기", 0.8)
        app.mark()
        app.cmd("panel open", 0.3)
        app.cmd("click panel 되돌리기", 0.3)
        rv = app.wait("mode-reverted run=", 60)
        check(rv is not None and "state=reverted" in rv, "B: 패널 [되돌리기] -> reverted (R2 경로)", rv)
        deadline = time.time() + 20
        while not all(pids_of(n) for n in names) and time.time() < deadline:
            time.sleep(0.3)
        check(all(pids_of(n) for n in names), "B: 되돌리기 -> 두 시험 창 다시 실행됨", [(n, pids_of(n)) for n in names])

        print("== C0. 패널이 열린 채 카드 -> 작업 영역 안(패널 옆), 패널과 겹치지 않음", flush=True)
        fx.stop_all()  # 시험 창은 여기서 끝낸다(아래 적중 판정에 끼지 않게)
        app.cmd("click preview 닫기", 0.5)
        # 되돌리기 결과 말풍선(작업 모드 카드, 30초 뒤 저절로 닫힘)도 닫는다 - 떠 있는 동안은 그 자리 클릭을 받는 게 맞으므로
        # 아래 D 의 "닫은 카드 자리" 판정에 끼지 않게
        app.cmd("click bubble 닫기", 0.8)
        app.cmd("panel open", 0.3)
        app.cmd("panel pin", 0.5)
        open_card(app, "C0", via_panel=False)
        _, crect, _ = app.card()
        prect = None
        for l in app.dump_lines():
            if "dump panel hwnd=" in l:
                m = RECT_RE.search(l)
                prect = tuple(int(x) for x in m.groups()) if m else None
        work = primary_work_area()
        print("  카드", crect, "패널", prect, "작업 영역", work, "DPI 인식", DPI_AWARE, flush=True)
        check(crect is not None and work is not None and crect[3] <= work[3] and crect[1] >= work[1]
              and crect[0] >= work[0] and crect[2] <= work[2], "C0: 카드가 작업 영역 안(버튼이 화면 밖으로 나가지 않음)", (crect, work))
        overlap = crect and prect and not (crect[2] <= prect[0] or prect[2] <= crect[0] or crect[3] <= prect[1] or prect[3] <= crect[1])
        check(crect is not None and prect is not None and not overlap, "C0: 카드와 패널이 겹치지 않음", (crect, prect))
        app.cmd("panel pin", 0.3)
        app.cmd("panel close", 0.5)
        app.cmd("click preview 닫기", 0.5)

        print("== C. ① (실행하지 않음 - 미리보기·버튼만)", flush=True)
        app.mark()
        trim_line, _ = open_card(app, "C")
        app.cmd("panel close", 1.0)  # 패널이 닫히면 카드는 막대 바로 아래로 옮겨진다
        warn = trim_line is not None and "meeting_warning=true" in trim_line
        blocked = trim_line is not None and "blocked=Some" in trim_line
        print("  ①:", trim_line[trim_line.index("targets="):] if trim_line else None, flush=True)
        text, rect, card_hwnd = app.card()
        check(text is not None and TRIM_NOTICE in text, "C: ① 문구 원문", text)
        if warn:
            check(MEETING_WARNING in (text or ""), "C: meeting_warning -> ① 에 경고 문구", text)
            app.mark()
            app.cmd("click preview ① 실행", 1.0)
            check(app.wait("optimize-trim-confirm-required", 5) is not None, "C: meeting_warning 이면 [① 실행] = 확인 카드(실행 아님)")
            ctext, _, _ = app.card()
            check(ctext is not None and "그래도 ① 실행" in ctext and MEETING_WARNING in ctext, "C: 확인 카드 문구·버튼", ctext)
            no_apply_since(app, "C: 확인 카드까지 실행 요청 0")
            app.cmd("click preview 돌아가기", 1.0)
            text, rect, card_hwnd = app.card()
        else:
            note("① 실행 단계 미실행 - core·앱에 ① 대상을 시험 더미로 한정하는 시험 제어 필터가 없음(누르면 개발자 PC 의 실제 "
                 "프로세스 작업 집합을 줄인다). 이 PC 의 미리보기는 meeting_warning=false 라 확인 카드 경로도 누르지 않음."
                 f" blocked={blocked}")
        if warn:
            note("① 실행 단계 미실행 - core·앱에 ① 대상을 시험 더미로 한정하는 시험 제어 필터가 없음(누르면 개발자 PC 의 실제 프로세스 "
                 "작업 집합을 줄인다). meeting_warning=true 라 [① 실행] -> 확인 카드 -> [돌아가기] 까지만 했다(확인 카드는 실행하지 않음)")
        note("① 결과 카드·5분 뒤 덧붙임은 이 실앱 시험에서 미실행(같은 이유) - 단위 시험 optimize_model::tests 로 대체, T4 AC-57 몫")

        print("== D. 카드 닫은 뒤 클릭 통과 (WindowFromPoint)", flush=True)
        check(rect is not None and card_hwnd != 0, "D: 카드 사각형 읽음", rect)
        if rect:
            l, t, r_, b = rect
            pts = [(l + (r_ - l) * i // 4, t + (b - t) * j // 4) for i in (1, 2, 3) for j in (1, 2, 3)]
            before = [owner_at(x, y) for x, y in pts]
            check(all(o[1] == pid for o in before), "D: 양성 대조 - 카드가 있을 때 그 자리는 pcdeck 창",
                  [(o, exe_of(o[1])) for o in before if o[1] != pid])
            app.cmd("click preview 닫기", 1.0)
            check(not user32.IsWindow(card_hwnd), "D: 닫은 카드 창은 파괴됨(IsWindow=false - 숨긴 채 남지 않음)")
            after = [owner_at(x, y) for x, y in pts]
            check(all(o[0] != card_hwnd for o in after), "D: 닫은 카드 창이 어느 지점도 받지 않음", after)
            check(all(o[1] != pid for o in after), "D: 카드 자리 9지점 모두 pcdeck 창이 아님 -> 클릭은 아래 창으로 간다", after)
            print("  닫은 뒤 그 자리의 창:", sorted({exe_of(o[1]) for o in after}), flush=True)
        no_apply_since(app, "C·D: 실행 요청 0")
        if "--real-mouse" in ARGS:
            env = dict(os.environ, PCDECK_HOME=str(HOME))
            rc = subprocess.run([sys.executable, "-I", "-X", "utf8", str(REPO / "tests" / "harness" / "clicktest.py"),
                                 "--target-title", "pcdeck", "--label", "r2c-t3a"], env=env).returncode
            check(rc == 0, f"D: 실제 마우스 clicktest 종료 코드 {rc}")
        else:
            note("실제 마우스 clicktest 는 돌리지 않음(--real-mouse 없음 - 사용자가 PC 를 쓰는 중일 수 있음)")

        if "--mem" in ARGS:
            print("== E. 상주 메모리 (대시보드 닫은 상태, 60초)", flush=True)
            env = dict(os.environ, PCDECK_HOME=str(HOME))
            out = subprocess.run([sys.executable, "-I", "-X", "utf8", str(REPO / "tests" / "harness" / "memmeter.py"),
                                  "--pid", str(pid), "--label", "r2c-t3a", "--idle-seconds", "60", "--interval", "5",
                                  "--dashboard", "none", "--wait-start", "0"], env=env, capture_output=True)
            txt = out.stdout.decode("utf-8", errors="replace")
            print(txt[-1200:], flush=True)
            check(out.returncode == 0, f"E: memmeter 종료 코드 {out.returncode}")

        print("== F. 정상 종료", flush=True)
        code = app.quit()
        check(code == 0, "F: quit 명령 -> 종료 코드 0", code)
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
        check(not pid_alive(pid), f"F: 띄운 pcdeck(pid {pid}) 남은 것 0")
    all_log = app.all_lines()
    check(not any("cmd=optimize.apply" in l and "step=trim" in l for l in all_log)
          and not any("optimize-apply-start step=trim" in l for l in all_log), "F: ① 실행 요청 0 (개발자 PC 프로세스를 줄이지 않음)")


def alert_flow():
    print("== G. 압박 알림 [일괄 최적화 열기] (--fake-data=danger, 새 홈)", flush=True)
    app = App(HOME_ALERT, ["--fake-data=danger"])
    pid = None
    try:
        app.start()
        pid = app.proc.pid
        shown = app.wait("bubble-shown id=", 90)
        check(shown is not None and "rule=pressure_commit" in shown, "G: 60초 뒤 압박 알림 말풍선", shown)
        wt_ = [l for l in app.dump_lines() if l.startswith("dump bubble") or " dump bubble " in l or "dump bubble id=" in l]
        print("  말풍선:", wt_[:1], flush=True)
        check(bool(wt_) and "일괄 최적화 열기" in wt_[0], "G: 말풍선에 [일괄 최적화 열기]", wt_[:1])
        app.mark()
        app.cmd("click alert 일괄 최적화 열기", 0.3)
        check(app.wait("bubble-action act=open_optimize", 8) is not None, "G: 링크 클릭 -> 말풍선 동작(실행 없음)")
        check(app.wait("panel-created", 8) is not None, "G: 패널 열림")
        check(app.wait("optimize-open source=action", 8) is not None, "G: 미리보기 카드 열림")
        check(app.wait("optimize-preview-ready step=close", 30) is not None, "G: 미리보기 받음")
        text, _, _ = app.card()
        check(text is not None and TRIM_NOTICE in text, "G: 카드 = 일괄 최적화 미리보기", text)
        time.sleep(3.0)
        no_apply_since(app, "G: 링크 뒤 실행 요청 0 (F-18.9)")
        al = [l for l in app.dump_lines() if "dump alert rule=pressure_commit" in l]
        check(bool(al) and "open=Some" in al[0], "G: 알림 행은 열린 채(말풍선만 닫힘)", al[:1])
        app.cmd("click preview 닫기", 0.8)
        code = app.quit()
        check(code == 0, "G: quit -> 종료 코드 0", code)
    finally:
        if app.proc and app.proc.poll() is None:
            app.cmd("quit", 0.2)
            try:
                app.proc.wait(20)
            except subprocess.TimeoutExpired:
                print("pcdeck 가 끝나지 않음 pid", app.proc.pid, flush=True)
    if pid is not None:
        time.sleep(1.0)
        check(not pid_alive(pid), f"G: 띄운 pcdeck(pid {pid}) 남은 것 0")
    dbs = list(HOME_ALERT.glob("*.db")) + list(HOME_ALERT.glob("**/*.sqlite"))
    if dbs:
        con = sqlite3.connect(f"file:{dbs[0]}?mode=ro", uri=True)
        try:
            n = con.execute("SELECT count(*) FROM mode_run_actions WHERE action_type='trim_working_set'").fetchone()[0]
        finally:
            con.close()
        check(n == 0, f"G: DB mode_run_actions trim_working_set 행 {n} (AC-59 의 앱 쪽)")
    else:
        check(False, "G: 시험 DB 를 찾지 못함", list(HOME_ALERT.iterdir()))


def main():
    check(EXE.exists(), f"실행 파일 있음 {EXE}")
    if not EXE.exists():
        return 1
    fx = common.Fixtures("r2c-t3a-" + STAMP)
    try:
        main_flow(fx)
    except SystemExit as e:
        check(False, f"중단: {e}")
    finally:
        fx.stop_all()
        left = [(n, pids_of(n)) for n in fx.names if pids_of(n)]
        check(not left, "시험 창 남은 것 0", left)
    if "--skip-alert" not in ARGS:
        alert_flow()
    else:
        note("G(압박 알림 링크) 건너뜀 --skip-alert")
    print(f"home {HOME}  alert-home {HOME_ALERT}")
    for n in NOTES:
        print("NOTE", n)
    print("결과:", "전부 통과" if not FAILS else f"실패 {len(FAILS)}건: {FAILS}")
    return 1 if FAILS else 0


if __name__ == "__main__":
    sys.exit(main())
