"""R4-T4a 막대·카드 실앱 시험 공통 - 시험 홈(%TEMP%)에 release pcdeck 를 띄우고, 제어 파일로 명령을 보내고, events.log 를 읽는다.

안전 장치(05-roadmap RG5, MASTERPLAN-R4 §0):
- 데이터 홈·가짜 Claude 홈은 %TEMP%\\pcdeck-r4-t4a-<실행ID>\\ 아래 새 폴더만. 운영 폴더·사용자의 DB·실제 ~/.claude 를 읽지도 쓰지 않는다.
  가짜 Claude 홈은 **`--claude-home=<폴더>` 인자로만** 준다(코어 `claude::hookcfg::home` 규칙 — 시험 모드는 인자로만, 실제 ~/.claude 와
  겹치면 거부). 띄우는 pcdeck 의 환경에서 CLAUDE_CONFIG_DIR 은 빼고(사용자 전역 값을 물려주지 않음), 시험이 일부러 넣을 때만 넣는다.
- 이 시험이 띄운 pcdeck 은 **그 PID 하나**만 다룬다(창 찾기·UIA 덤프·메모리 측정 모두 PID 기준). 다른 작업자(R3-T7b)가 다른
  홈으로 pcdeck 시험 인스턴스를 띄워도 섞이지 않는다. 끝내기는 그 홈의 `quit` 명령으로만(강제 종료 없음).
- 중계기(pcdeck-hook.exe)는 시험 코드가 자식으로 띄우고 끝날 때까지 기다린다(MASTERPLAN-R4 §0 강제 종료 행). 훅 입력은 가짜 값만.
- 실제 Claude Code 를 실행하지 않는다.
"""

import ctypes
import json
import os
import pathlib
import re
import struct
import subprocess
import sys
import time
from ctypes import wintypes as wt

REPO = pathlib.Path(__file__).resolve().parents[2]
if str(REPO) not in sys.path:
    sys.path.insert(0, str(REPO))
from tests.r2 import common  # noqa: E402

common.setup_utf8()
common.hygiene.require_free_disk(what="막대·카드 실앱 시험")  # R-018: C: 여유 20 GiB 미만이면 이유를 출력하고 시작을 거부한다

TARGET = REPO / "target" / "r4-t4a" / "release"
EXE = pathlib.Path(os.environ.get("PCDECK_EXE") or (TARGET / "pcdeck.exe"))
HOOK_EXE = pathlib.Path(os.environ.get("PCDECK_HOOK_EXE") or (TARGET / "pcdeck-hook.exe"))
RUN_ID = f"{common.stamp()}-{os.getpid()}"
BASE = common.TEMP / f"pcdeck-r4-t4a-{RUN_ID}"
FAILS = []
NOTES = []

# MASTERPLAN-R4 D-7 칩 색 (crates/pcdeck/src/claude_ui/model.rs tone_rgb · theme.rs level_rgb). R7-S1: 상태 색이 C안 값으로 바뀜
# (주의 #FFC83D → #FFCF8F, 알 수 없음 #9AA0AE → #8F9BB3). 작업 중 파랑은 그대로.
TONE_RGB = {"Waiting": (0xff, 0xcf, 0x8f), "Working": (0x4d, 0xa3, 0xff), "Quiet": (0x8f, 0x9b, 0xb3)}
FLASH_RGB = (0xff, 0xff, 0xff)


def check(cond, what, detail=""):
    print(("PASS " if cond else "FAIL ") + what + ((" :: " + str(detail)[:700]) if detail and not cond else ""), flush=True)
    if not cond:
        FAILS.append(what)
    return cond


def note(text):
    print("NOTE " + text, flush=True)
    NOTES.append(text)


def finish(name):
    print(f"== {name}: {'FAIL ' + str(len(FAILS)) if FAILS else 'PASS'}", flush=True)
    for f in FAILS:
        print("  - " + f, flush=True)
    return 1 if FAILS else 0


def now_ms():
    return int(time.time() * 1000)


def pid_alive(pid):
    r = subprocess.run(["tasklist", "/FO", "CSV", "/NH", "/FI", f"PID eq {pid}"], capture_output=True)
    return f'"{pid}"' in r.stdout.decode("utf-8", errors="replace")


# ------------------------------------------------------------------ Win32 (읽기 전용 + 화면 캡처)

user32 = ctypes.WinDLL("user32", use_last_error=True)
gdi32 = ctypes.WinDLL("gdi32", use_last_error=True)
user32.SetProcessDpiAwarenessContext.argtypes = [ctypes.c_void_p]
user32.SetProcessDpiAwarenessContext.restype = wt.BOOL
# pcdeck 은 모니터별 DPI 인식(물리 px) - 이 시험도 같게(안 하면 125% 화면에서 좌표가 1.25배 어긋난다)
DPI_AWARE = bool(user32.SetProcessDpiAwarenessContext(ctypes.c_void_p(-4)))

_ENUMPROC = ctypes.WINFUNCTYPE(wt.BOOL, wt.HWND, wt.LPARAM)
user32.EnumWindows.argtypes = [_ENUMPROC, wt.LPARAM]
user32.GetWindowThreadProcessId.argtypes = [wt.HWND, ctypes.POINTER(wt.DWORD)]
user32.GetWindowThreadProcessId.restype = wt.DWORD
user32.GetClassNameW.argtypes = [wt.HWND, wt.LPWSTR, ctypes.c_int]
user32.GetWindowTextW.argtypes = [wt.HWND, wt.LPWSTR, ctypes.c_int]
user32.IsWindowVisible.argtypes = [wt.HWND]
user32.IsWindow.argtypes = [wt.HWND]
user32.IsWindow.restype = wt.BOOL
user32.WindowFromPoint.argtypes = [wt.POINT]
user32.WindowFromPoint.restype = wt.HWND
user32.GetAncestor.argtypes = [wt.HWND, wt.UINT]
user32.GetAncestor.restype = wt.HWND
user32.GetDC.argtypes = [wt.HWND]
user32.GetDC.restype = wt.HDC
user32.ReleaseDC.argtypes = [wt.HWND, wt.HDC]
user32.GetLastInputInfo.argtypes = [ctypes.c_void_p]
gdi32.CreateCompatibleDC.argtypes = [wt.HDC]
gdi32.CreateCompatibleDC.restype = wt.HDC
gdi32.CreateCompatibleBitmap.argtypes = [wt.HDC, ctypes.c_int, ctypes.c_int]
gdi32.CreateCompatibleBitmap.restype = wt.HBITMAP
gdi32.SelectObject.argtypes = [wt.HDC, wt.HGDIOBJ]
gdi32.SelectObject.restype = wt.HGDIOBJ
gdi32.BitBlt.argtypes = [wt.HDC, ctypes.c_int, ctypes.c_int, ctypes.c_int, ctypes.c_int, wt.HDC, ctypes.c_int, ctypes.c_int, wt.DWORD]
gdi32.GetDIBits.argtypes = [wt.HDC, wt.HBITMAP, wt.UINT, wt.UINT, ctypes.c_void_p, ctypes.c_void_p, wt.UINT]
gdi32.DeleteObject.argtypes = [wt.HGDIOBJ]
gdi32.DeleteDC.argtypes = [wt.HDC]
GA_ROOT = 2
SRCCOPY = 0x00CC0020
RECT_RE = re.compile(r"rect=\((-?\d+),(-?\d+)\)-\((-?\d+),(-?\d+)\)")


def windows_of(pid):
    """그 프로세스의 최상위 창 [(hwnd, 클래스, 제목, 보임)]."""
    out = []

    def visit(hwnd, _l):
        p = wt.DWORD(0)
        user32.GetWindowThreadProcessId(hwnd, ctypes.byref(p))
        if p.value == pid:
            cb = ctypes.create_unicode_buffer(256)
            tb = ctypes.create_unicode_buffer(1024)
            user32.GetClassNameW(hwnd, cb, 256)
            user32.GetWindowTextW(hwnd, tb, 1024)
            out.append((int(hwnd), cb.value, tb.value, bool(user32.IsWindowVisible(hwnd))))
        return True

    user32.EnumWindows(_ENUMPROC(visit), 0)
    return out


def owner_at(x, y):
    """(그 지점 창의 최상위 창 번호, 그 창의 프로세스 번호)."""
    h = user32.WindowFromPoint(wt.POINT(x, y))
    if not h:
        return 0, 0
    root = user32.GetAncestor(h, GA_ROOT) or h
    pid = wt.DWORD(0)
    user32.GetWindowThreadProcessId(root, ctypes.byref(pid))
    return int(root or 0), pid.value


class LASTINPUTINFO(ctypes.Structure):
    _fields_ = [("cbSize", wt.UINT), ("dwTime", wt.DWORD)]


def user_idle_seconds():
    li = LASTINPUTINFO(cbSize=ctypes.sizeof(LASTINPUTINFO))
    user32.GetLastInputInfo(ctypes.byref(li))
    return (ctypes.windll.kernel32.GetTickCount() - li.dwTime) / 1000.0


class BITMAPINFOHEADER(ctypes.Structure):
    _fields_ = [("biSize", wt.DWORD), ("biWidth", wt.LONG), ("biHeight", wt.LONG), ("biPlanes", wt.WORD),
                ("biBitCount", wt.WORD), ("biCompression", wt.DWORD), ("biSizeImage", wt.DWORD),
                ("biXPelsPerMeter", wt.LONG), ("biYPelsPerMeter", wt.LONG), ("biClrUsed", wt.DWORD), ("biClrImportant", wt.DWORD)]


def grab(rect):
    """화면 사각형(물리 px) -> (w, h, BGRA 바이트 - 위에서 아래). 화면에 보이는 그대로(캡처 제외 창은 빠진다)."""
    l, t, r, b = rect
    w, h = r - l, b - t
    sdc = user32.GetDC(None)
    mdc = gdi32.CreateCompatibleDC(sdc)
    bmp = gdi32.CreateCompatibleBitmap(sdc, w, h)
    old = gdi32.SelectObject(mdc, bmp)
    gdi32.BitBlt(mdc, 0, 0, w, h, sdc, l, t, SRCCOPY)
    bi = BITMAPINFOHEADER(biSize=ctypes.sizeof(BITMAPINFOHEADER), biWidth=w, biHeight=-h, biPlanes=1, biBitCount=32, biCompression=0)
    buf = ctypes.create_string_buffer(w * h * 4)
    gdi32.GetDIBits(mdc, bmp, 0, h, buf, ctypes.byref(bi), 0)
    gdi32.SelectObject(mdc, old)
    gdi32.DeleteObject(bmp)
    gdi32.DeleteDC(mdc)
    user32.ReleaseDC(None, sdc)
    return w, h, buf.raw


def save_bmp(path, w, h, bgra):
    """32비트 BMP(위에서 아래) 저장 - 표준 라이브러리만."""
    row = w * 4
    header = struct.pack("<2sIHHI", b"BM", 54 + row * h, 0, 0, 54)
    info = struct.pack("<IiiHHIIiiII", 40, w, -h, 1, 32, 0, row * h, 2835, 2835, 0, 0)
    pathlib.Path(path).parent.mkdir(parents=True, exist_ok=True)
    with open(path, "wb") as f:
        f.write(header + info + bgra)


def count_color(w, h, bgra, box, rgb):
    """box(캡처 기준 l,t,r,b) 안에서 정확히 rgb 인 픽셀 수."""
    l, t, r, b = box
    n = 0
    want = bytes((rgb[2], rgb[1], rgb[0]))
    for y in range(max(0, t), min(h, b)):
        base = y * w * 4
        for x in range(max(0, l), min(w, r)):
            i = base + x * 4
            if bgra[i:i + 3] == want:
                n += 1
    return n


# ------------------------------------------------------------------ 앱

class App:
    def __init__(self, home, claude_home=None, extra_args=(), fake_data=True, extra_env=None):
        self.extra_env = dict(extra_env or {})
        assert common.under_temp(home), "시험 홈은 %TEMP% 아래여야 한다"
        if claude_home is not None:
            assert common.under_temp(claude_home), "가짜 Claude 홈은 %TEMP% 아래여야 한다"
        self.home = pathlib.Path(home)
        self.claude_home = claude_home
        self.extra = list(extra_args)
        self.fake_data = fake_data
        self.proc = None
        # R-018: 이 실행이 만든 시험 홈·가짜 Claude 홈은 pcdeck 가 끝난 뒤 프로세스 끝(atexit)에 정리된다(도는 중이면 경고만 — 강제 종료
        # 없음). 화면 캡처·UIA 덤프(`BASE\shots`·`uia-*.txt`)는 증거라 따로 둔다 — BASE 폴더 전체는 지우지 않는다.
        common.hygiene.own(self.home, alive=lambda: self.proc is not None and self.proc.poll() is None)  # BASE 는 실행ID 가 든 이 실행 전용 폴더
        if claude_home is not None:
            common.hygiene.own(claude_home)
        self.pos = 0
        self.run_start = 0
        self.last_cmd = 0.0

    @property
    def pid(self):
        return self.proc.pid if self.proc else None

    @property
    def log_path(self):
        return self.home / "events.log"

    def env(self):
        env = {k: v for k, v in os.environ.items() if k.upper() not in ("CLAUDE_CONFIG_DIR", "PCDECK_HOME", "PCDECK_TEST_MODE")}
        env["PCDECK_HOME"] = str(self.home)
        env.update(self.extra_env)
        return env

    def start(self, label="", wait_extra=None):
        self.home.mkdir(parents=True, exist_ok=True)
        self.pos = self.log_path.stat().st_size if self.log_path.exists() else 0
        self.run_start = self.pos
        args = [str(EXE), "--test-mode", "--test-harness", "--no-hotkeys"] + (["--fake-data=normal"] if self.fake_data else []) + self.extra
        if self.claude_home is not None:
            args.append(f"--claude-home={self.claude_home}")  # 시험 모드의 가짜 Claude 홈은 이 인자로만(MASTERPLAN-R4 §0)
        self.started_at = time.time()
        self.proc = subprocess.Popen(args, env=self.env(), stdin=subprocess.DEVNULL, stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL)
        print(f"pcdeck pid {self.proc.pid} {label} home {self.home} claude_home {self.claude_home}", flush=True)
        ok = check(self.wait("ready pid=", 25) is not None, f"{label} pcdeck 시작(ready)")
        if wait_extra:
            self.wait(wait_extra, 10)
        time.sleep(1.0)
        return ok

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
            time.sleep(0.15)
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

    def dump(self):
        self.mark()
        self.cmd("dump", 1.3)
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

    # --- 중계기(실제 pcdeck-hook.exe, 자식으로 띄우고 끝날 때까지 기다림)
    def hook(self, event, session_id, **fields):
        body = {"hook_event_name": event, "session_id": session_id, "cwd": fields.pop("cwd", r"C:\fake\work\proj-a")}
        body.update(fields)
        env = {k: v for k, v in os.environ.items() if k.upper() not in ("CLAUDE_CONFIG_DIR", "PCDECK_HOME")}
        env.update({"PCDECK_TEST_MODE": "1", "PCDECK_HOME": str(self.home)})
        r = subprocess.run([str(HOOK_EXE), "--event", event], input=json.dumps(body).encode("utf-8"), env=env,
                           capture_output=True, timeout=10)
        return r.returncode, len(r.stdout) + len(r.stderr)


def line_with(lines, prefix):
    for line in lines:
        if prefix in line:
            return line
    return None


def wintext_of(lines, prefix):
    l = line_with(lines, prefix)
    if l and "wintext=" in l:
        return l.split("wintext=", 1)[1]
    return None


def rect_of(line):
    m = RECT_RE.search(line or "")
    return tuple(int(v) for v in m.groups()) if m else None


def uia_dump(pids, out_path):
    """UI Automation 트리 덤프 (R1 의 tests/r1/uia_dump.ps1 - PowerShell 5.1 + UIAutomationClient, 읽기 전용, PID 기준)."""
    ps1 = REPO / "tests" / "r1" / "uia_dump.ps1"
    cmd = ["powershell.exe", "-NoProfile", "-NonInteractive", "-ExecutionPolicy", "Bypass", "-File", str(ps1),
           "-ProcessIds", ",".join(str(p) for p in pids), "-Out", str(out_path)]
    r = subprocess.run(cmd, capture_output=True, text=True, encoding="utf-8", errors="replace", timeout=180)
    text = pathlib.Path(out_path).read_text(encoding="utf-8") if pathlib.Path(out_path).exists() else ""
    return text, r.returncode
