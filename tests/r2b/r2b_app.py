"""R2b 실앱 시험 공통 - 시험 홈(%TEMP%)에 release pcdeck 를 띄우고, 제어 파일로 명령을 보내고, events.log 를 읽는다.

안전 장치(05-roadmap RG5, 03 §8.2): 홈은 %TEMP% 아래 새 폴더만. 운영 폴더·사용자의 DB·~/.claude 를 쓰지 않는다. 띄운 pcdeck 은
그 홈의 `quit` 명령으로만 끝낸다(강제 종료 없음). 시험 홈의 DB 를 직접 고치는 것은 pcdeck 이 꺼져 있을 때만.

실행 파일: `--exe <경로>` 인자 > PCDECK_EXE 환경 변수 > 저장소 target/release/pcdeck.exe.
"""

import ctypes
import json
import os
import pathlib
import re
import sqlite3
import subprocess
import sys
import time
from ctypes import wintypes as wt

REPO = pathlib.Path(__file__).resolve().parents[2]
if str(REPO) not in sys.path:
    sys.path.insert(0, str(REPO))
from tests.r2 import common  # noqa: E402

common.setup_utf8()

ARGS = sys.argv[1:]
FAILS = []


def arg_value(name):
    if name in ARGS:
        i = ARGS.index(name)
        if i + 1 < len(ARGS):
            return ARGS[i + 1]
    return None


def pick_exe():
    v = arg_value("--exe") or os.environ.get("PCDECK_EXE")
    return pathlib.Path(v) if v else common.release_exe()


EXE = pick_exe()
MINUTE_MS = 60_000


def check(cond, what, detail=""):
    print(("PASS " if cond else "FAIL ") + what + ((" :: " + str(detail)[:600]) if detail and not cond else ""), flush=True)
    if not cond:
        FAILS.append(what)
    return cond


def note(text):
    print("NOTE " + text, flush=True)


def pid_alive(pid):
    r = subprocess.run(["tasklist", "/FO", "CSV", "/NH", "/FI", f"PID eq {pid}"], capture_output=True)
    return f'"{pid}"' in r.stdout.decode("utf-8", errors="replace")


def now_ms():
    return int(time.time() * 1000)


user32 = ctypes.WinDLL("user32", use_last_error=True)
user32.PostMessageW.argtypes = [wt.HWND, wt.UINT, wt.WPARAM, wt.LPARAM]
user32.PostMessageW.restype = wt.BOOL
user32.IsWindow.argtypes = [wt.HWND]
user32.IsWindow.restype = wt.BOOL
user32.WindowFromPoint.argtypes = [wt.POINT]
user32.WindowFromPoint.restype = wt.HWND
user32.GetAncestor.argtypes = [wt.HWND, wt.UINT]
user32.GetAncestor.restype = wt.HWND
user32.GetWindowThreadProcessId.argtypes = [wt.HWND, ctypes.POINTER(wt.DWORD)]
user32.GetWindowThreadProcessId.restype = wt.DWORD
WM_CHAR = 0x0102
GA_ROOT = 2
RECT_RE = re.compile(r"rect=\((-?\d+),(-?\d+)\)-\((-?\d+),(-?\d+)\)")


def owner_at(x, y):
    """(그 지점 창의 최상위 창 번호, 그 창의 프로세스 번호)."""
    h = user32.WindowFromPoint(wt.POINT(x, y))
    if not h:
        return 0, 0
    root = user32.GetAncestor(h, GA_ROOT) or h
    pid = wt.DWORD(0)
    user32.GetWindowThreadProcessId(root, ctypes.byref(pid))
    return int(root or 0), pid.value


def post_text(hwnd, text):
    """창에 글자를 WM_CHAR 로 하나씩 게시한다(UTF-16 단위). 명령 파일·로그를 거치지 않는다 - 카나리가 시험 홈 파일에 남지 않게."""
    units = text.encode("utf-16-le")
    for i in range(0, len(units), 2):
        cu = int.from_bytes(units[i:i + 2], "little")
        if not user32.PostMessageW(hwnd, WM_CHAR, cu, 1):
            return False
        time.sleep(0.005)
    return True


class App:
    def __init__(self, home, extra_args=()):
        assert common.under_temp(home), "시험 홈은 %TEMP% 아래여야 한다"
        self.home = pathlib.Path(home)
        self.extra = list(extra_args)
        self.proc = None
        self.pos = 0
        self.run_start = 0
        self.last_cmd = 0.0
        # R-018: 이 실행이 만든 시험 홈은 pcdeck 가 끝난 뒤 프로세스 끝(atexit)에 정리된다(도는 중이면 경고만 — 강제 종료 없음)
        common.hygiene.require_free_disk(what="R2b 실앱 시험 홈")
        common.hygiene.own(self.home, alive=lambda: self.proc is not None and self.proc.poll() is None)

    @property
    def log_path(self):
        return self.home / "events.log"

    @property
    def db_path(self):
        return self.home / "pcdeck.db"

    def start(self, label=""):
        self.home.mkdir(parents=True, exist_ok=True)
        env = dict(os.environ, PCDECK_HOME=str(self.home))
        self.pos = self.log_path.stat().st_size if self.log_path.exists() else 0
        self.run_start = self.pos
        self.proc = subprocess.Popen([str(EXE), "--test-mode", "--test-harness", "--no-hotkeys"] + self.extra, env=env,
                                     stdin=subprocess.DEVNULL, stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL)
        print(f"pcdeck pid {self.proc.pid} {label} exe {EXE} home {self.home} args {self.extra}", flush=True)
        ok = check(self.wait("ready pid=", 25) is not None, f"{label} pcdeck 시작(ready)")
        check(self.wait("widgets-init", 15) is not None, f"{label} 위젯 읽기(widgets-init)")
        time.sleep(1.0)
        return ok

    def all_lines(self):
        if not self.log_path.exists():
            return []
        return self.log_path.read_bytes().decode("utf-8", errors="replace").splitlines()

    def _read_from(self, pos):
        if not self.log_path.exists():
            return []
        with open(self.log_path, "rb") as f:
            f.seek(pos)
            data = f.read()
        return data.decode("utf-8", errors="replace").splitlines()

    def lines(self):
        return self._read_from(self.pos)

    def run_lines(self):
        """이번 실행(start 이후)의 모든 줄."""
        return self._read_from(self.run_start)

    def mark(self):
        self.pos = self.log_path.stat().st_size if self.log_path.exists() else 0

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

    def wreq(self, rid, cmd, args=None):
        """위젯 명령 - 응답 줄 (`widget-reply id=… …`)."""
        self.mark()
        body = {"v": 1, "id": rid, "cmd": cmd}
        if args is not None:
            body["args"] = args
        self.cmd("widget req " + json.dumps(body, ensure_ascii=False))
        return self.wait(f"widget-reply id={rid} ", 15)

    def dump(self):
        self.mark()
        self.cmd("dump", 1.2)
        return self.lines()

    def quit(self):
        self.cmd("quit", 0.2)
        try:
            return self.proc.wait(30)
        except subprocess.TimeoutExpired:
            return None

    def ensure_stopped(self):
        if self.proc and self.proc.poll() is None:
            print("pcdeck 가 아직 실행 중 - quit 명령을 다시 보냄", flush=True)
            self.cmd("quit", 0.2)
            try:
                self.proc.wait(20)
            except subprocess.TimeoutExpired:
                print("pcdeck 가 끝나지 않음 pid", self.proc.pid, flush=True)

    def db(self):
        """pcdeck 이 꺼져 있을 때만 부른다(시험 홈 DB)."""
        assert self.proc is None or self.proc.poll() is not None, "pcdeck 실행 중에는 DB 를 고치지 않는다"
        return sqlite3.connect(str(self.db_path))


def wintext_of(lines, prefix):
    for line in lines:
        if prefix in line and "wintext=" in line:
            return line.split("wintext=", 1)[1]
    return None


def line_with(lines, prefix):
    for line in lines:
        if prefix in line:
            return line
    return None


def finish(name):
    print(f"== {name}: {'FAIL ' + str(len(FAILS)) if FAILS else 'PASS'}", flush=True)
    for f in FAILS:
        print("  - " + f, flush=True)
    return 1 if FAILS else 0
