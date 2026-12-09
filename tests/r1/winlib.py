"""R1-T6 시험 공통 도구 - Python 표준 라이브러리(ctypes)만 쓴다. 64비트 Windows 전용.

- 실앱 실행·제어(시험 모드 PCDECK_HOME, control\\command.txt, events.log)
- 창 열거(프로세스 PID 별)·창 텍스트·사각형·WindowFromPoint
- 화면 복사(GetDC(NULL) + BitBlt + GetDIBits) - AC-44
- 사용자 유휴 시간(GetLastInputInfo) - 사용자가 PC 를 쓰는 동안은 포커스를 뺏는 시험을 하지 않는다

이 파일은 실제 마우스를 움직이지 않는다 (SendInput 없음). 시험 폴더는 항상 %TEMP%\\pcdeck-r1t6\\ 아래.
"""
import ctypes
import ctypes.wintypes as wt
import datetime
import json
import os
import pathlib
import subprocess
import sys
import time

REPO = pathlib.Path(__file__).resolve().parents[2]
# 정식 하네스(tests/harness)는 패키지다 - `python -I` 는 cwd·스크립트 폴더를 sys.path 에 넣지 않으므로, 이 파일 위치에서 계산한
# 저장소 루트를 명시 추가한다 (R2-T0: 예전 spikes/harness 폴더를 직접 경로에 넣던 우회를 대체).
if str(REPO) not in sys.path:
    sys.path.insert(0, str(REPO))
from tests.harness.appctl import CommandWriter  # noqa: E402
from tests.r2 import hygiene  # noqa: E402  R-018: 시험 홈 정리 + 디스크 여유 하한
TEST_ROOT = pathlib.Path(os.environ.get("TEMP", ".")) / "pcdeck-r1t6"

user32 = ctypes.WinDLL("user32", use_last_error=True)
kernel32 = ctypes.WinDLL("kernel32", use_last_error=True)
gdi32 = ctypes.WinDLL("gdi32", use_last_error=True)

HWND_T = ctypes.c_void_p
user32.GetWindowTextW.argtypes = [HWND_T, wt.LPWSTR, ctypes.c_int]
user32.GetClassNameW.argtypes = [HWND_T, wt.LPWSTR, ctypes.c_int]
user32.GetWindowRect.argtypes = [HWND_T, ctypes.POINTER(wt.RECT)]
user32.IsWindowVisible.argtypes = [HWND_T]
user32.GetWindowThreadProcessId.argtypes = [HWND_T, ctypes.POINTER(wt.DWORD)]
user32.WindowFromPoint.argtypes = [wt.POINT]
user32.WindowFromPoint.restype = HWND_T
user32.GetAncestor.argtypes = [HWND_T, ctypes.c_uint]
user32.GetAncestor.restype = HWND_T
user32.GetForegroundWindow.restype = HWND_T
user32.GetDC.argtypes = [HWND_T]
user32.GetDC.restype = HWND_T
user32.ReleaseDC.argtypes = [HWND_T, HWND_T]
user32.GetWindowLongW.argtypes = [HWND_T, ctypes.c_int]
user32.GetWindowDisplayAffinity.argtypes = [HWND_T, ctypes.POINTER(wt.DWORD)]
gdi32.CreateCompatibleDC.argtypes = [HWND_T]
gdi32.CreateCompatibleDC.restype = HWND_T
gdi32.CreateCompatibleBitmap.argtypes = [HWND_T, ctypes.c_int, ctypes.c_int]
gdi32.CreateCompatibleBitmap.restype = HWND_T
gdi32.SelectObject.argtypes = [HWND_T, HWND_T]
gdi32.SelectObject.restype = HWND_T
gdi32.BitBlt.argtypes = [HWND_T, ctypes.c_int, ctypes.c_int, ctypes.c_int, ctypes.c_int, HWND_T,
                         ctypes.c_int, ctypes.c_int, wt.DWORD]
gdi32.DeleteObject.argtypes = [HWND_T]
gdi32.DeleteDC.argtypes = [HWND_T]
kernel32.GetTickCount64.restype = ctypes.c_ulonglong

SRCCOPY, CAPTUREBLT = 0x00CC0020, 0x40000000
GA_ROOT = 2


def setup_utf8():
    sys.stdout.reconfigure(encoding="utf-8", errors="replace")
    sys.stderr.reconfigure(encoding="utf-8", errors="replace")


def set_dpi_aware():
    """물리 픽셀 좌표를 쓴다 (GetWindowRect 가 DPI 가상화되지 않게). 이미 설정돼 있으면 무시."""
    user32.SetProcessDpiAwarenessContext.argtypes = [ctypes.c_void_p]
    user32.SetProcessDpiAwarenessContext(ctypes.c_void_p(-4))


def stamp():
    return datetime.datetime.now().strftime("%Y%m%d-%H%M%S")


# --------------------------------------------------------------------------------------------
# 사용자 유휴·시스템 상태
# --------------------------------------------------------------------------------------------
class LASTINPUTINFO(ctypes.Structure):
    _fields_ = [("cbSize", wt.UINT), ("dwTime", wt.DWORD)]


def user_idle_seconds():
    """마지막 키보드·마우스 입력 이후 초. (시험이 보낸 입력도 센다 - 이 모듈은 입력을 보내지 않는다)"""
    info = LASTINPUTINFO()
    info.cbSize = ctypes.sizeof(info)
    user32.GetLastInputInfo(ctypes.byref(info))
    tick = kernel32.GetTickCount64() & 0xFFFFFFFF
    return ((tick - info.dwTime) & 0xFFFFFFFF) / 1000.0


def wait_user_idle(min_idle_s, max_wait_s, poll_s=2.0):
    """사용자가 min_idle_s 이상 쉬는 것을 최대 max_wait_s 기다린다. (idle_ok, 기다린 초, 마지막 유휴 초)"""
    t0 = time.monotonic()
    while True:
        idle = user_idle_seconds()
        if idle >= min_idle_s:
            return True, time.monotonic() - t0, idle
        if time.monotonic() - t0 >= max_wait_s:
            return False, time.monotonic() - t0, idle
        time.sleep(poll_s)


class MEMSTATUSEX(ctypes.Structure):
    _fields_ = [("dwLength", wt.DWORD), ("dwMemoryLoad", wt.DWORD), ("ullTotalPhys", ctypes.c_ulonglong),
                ("ullAvailPhys", ctypes.c_ulonglong), ("ullTotalPageFile", ctypes.c_ulonglong),
                ("ullAvailPageFile", ctypes.c_ulonglong), ("ullTotalVirtual", ctypes.c_ulonglong),
                ("ullAvailVirtual", ctypes.c_ulonglong), ("ullAvailExtendedVirtual", ctypes.c_ulonglong)]


class SYSTEM_POWER_STATUS(ctypes.Structure):
    _fields_ = [("ACLineStatus", ctypes.c_ubyte), ("BatteryFlag", ctypes.c_ubyte), ("BatteryLifePercent", ctypes.c_ubyte),
                ("SystemStatusFlag", ctypes.c_ubyte), ("BatteryLifeTime", wt.DWORD), ("BatteryFullLifeTime", wt.DWORD)]


def background_conditions(top_n=5):
    """측정 시작 직전 배경 조건. 호스트 이름·사용자 경로는 넣지 않는다."""
    from tests.harness import winproc
    ms = MEMSTATUSEX()
    ms.dwLength = ctypes.sizeof(ms)
    kernel32.GlobalMemoryStatusEx(ctypes.byref(ms))
    ps = SYSTEM_POWER_STATUS()
    kernel32.GetSystemPowerStatus(ctypes.byref(ps))
    rows = []
    for p in winproc.list_processes():
        m = winproc.memory_of(p.pid)
        if m.get("ws"):
            rows.append((m["ws"], p.exe))
    rows.sort(reverse=True)
    agg = {}
    for ws, exe in rows:
        agg[exe] = agg.get(exe, 0) + ws
    top = sorted(agg.items(), key=lambda kv: -kv[1])[:top_n]
    mib = 1024 * 1024
    return {
        "time": datetime.datetime.now().isoformat(timespec="seconds"),
        "ac_power": {0: "battery", 1: "ac"}.get(ps.ACLineStatus, "unknown"),
        "uptime_h": round(kernel32.GetTickCount64() / 3_600_000, 1),
        "phys_total_mib": round(ms.ullTotalPhys / mib), "phys_avail_mib": round(ms.ullAvailPhys / mib),
        "memory_load_percent": ms.dwMemoryLoad,
        "commit_used_mib": round((ms.ullTotalPageFile - ms.ullAvailPageFile) / mib),
        "commit_limit_mib": round(ms.ullTotalPageFile / mib),
        "top_working_set": [{"exe": e, "ws_mib": round(w / mib)} for e, w in top],
        "msedgewebview2_count_before": sum(1 for _, e in rows if e.lower() == "msedgewebview2.exe"),
        "user_idle_s": round(user_idle_seconds()),
    }


# --------------------------------------------------------------------------------------------
# 창
# --------------------------------------------------------------------------------------------
def _text(fn, hwnd):
    buf = ctypes.create_unicode_buffer(512)
    fn(hwnd, buf, 512)
    return buf.value


def window_info(hwnd):
    r = wt.RECT()
    user32.GetWindowRect(hwnd, ctypes.byref(r))
    pid = wt.DWORD()
    user32.GetWindowThreadProcessId(hwnd, ctypes.byref(pid))
    aff = wt.DWORD()
    ok = user32.GetWindowDisplayAffinity(hwnd, ctypes.byref(aff))
    return {
        "hwnd": hwnd, "cls": _text(user32.GetClassNameW, hwnd), "title": _text(user32.GetWindowTextW, hwnd),
        "rect": (r.left, r.top, r.right, r.bottom), "visible": bool(user32.IsWindowVisible(hwnd)),
        "pid": pid.value, "ex": user32.GetWindowLongW(hwnd, -20) & 0xFFFFFFFF,
        "affinity": aff.value if ok else None,
    }


def windows_of(pids):
    """주어진 PID 들의 최상위 창(보이지 않는 창 포함)."""
    pids = set(pids)
    out = []
    PROC = ctypes.WINFUNCTYPE(ctypes.c_bool, HWND_T, ctypes.c_void_p)

    def cb(hwnd, _):
        pid = wt.DWORD()
        user32.GetWindowThreadProcessId(hwnd, ctypes.byref(pid))
        if pid.value in pids:
            out.append(window_info(hwnd))
        return True

    user32.EnumWindows(PROC(cb), None)
    return out


def find_window(pids, cls):
    for w in windows_of(pids):
        if w["cls"] == cls:
            return w
    return None


def window_at(x, y):
    """(x, y) 물리 픽셀 위의 최상위 창 (WindowFromPoint -> GetAncestor(ROOT))."""
    h = user32.WindowFromPoint(wt.POINT(x, y))
    if not h:
        return None
    root = user32.GetAncestor(h, GA_ROOT) or h
    return window_info(root)


def foreground_hwnd():
    return user32.GetForegroundWindow()


# --------------------------------------------------------------------------------------------
# 화면 복사 (AC-44) - 표준 라이브러리만
# --------------------------------------------------------------------------------------------
class BITMAPINFOHEADER(ctypes.Structure):
    _fields_ = [("biSize", wt.DWORD), ("biWidth", wt.LONG), ("biHeight", wt.LONG), ("biPlanes", wt.WORD),
                ("biBitCount", wt.WORD), ("biCompression", wt.DWORD), ("biSizeImage", wt.DWORD),
                ("biXPelsPerMeter", wt.LONG), ("biYPelsPerMeter", wt.LONG), ("biClrUsed", wt.DWORD),
                ("biClrImportant", wt.DWORD)]


def capture_rect(left, top, right, bottom):
    """화면의 사각형을 복사해 (너비, 높이, bytes BGRA) 로 돌려준다. 캡처 API = GetDC(NULL)+BitBlt(SRCCOPY|CAPTUREBLT)."""
    w, h = right - left, bottom - top
    sdc = user32.GetDC(None)
    mdc = gdi32.CreateCompatibleDC(sdc)
    bmp = gdi32.CreateCompatibleBitmap(sdc, w, h)
    old = gdi32.SelectObject(mdc, bmp)
    ok = gdi32.BitBlt(mdc, 0, 0, w, h, sdc, left, top, SRCCOPY | CAPTUREBLT)
    bih = BITMAPINFOHEADER()
    bih.biSize, bih.biWidth, bih.biHeight, bih.biPlanes, bih.biBitCount = ctypes.sizeof(bih), w, -h, 1, 32
    buf = (ctypes.c_ubyte * (w * h * 4))()
    gdi32.GetDIBits.argtypes = [HWND_T, HWND_T, wt.UINT, wt.UINT, ctypes.c_void_p, ctypes.c_void_p, wt.UINT]
    got = gdi32.GetDIBits(mdc, bmp, 0, h, buf, ctypes.byref(bih), 0)
    gdi32.SelectObject(mdc, old)
    gdi32.DeleteObject(bmp)
    gdi32.DeleteDC(mdc)
    user32.ReleaseDC(None, sdc)
    if not ok or got != h:
        raise RuntimeError(f"화면 복사 실패 BitBlt={ok} GetDIBits={got}/{h}")
    return w, h, bytes(buf)


def count_color(img, rgb, tol=0):
    """BGRA bytes 에서 (r,g,b) 와 각 채널 차이 <= tol 인 픽셀 수."""
    _, _, data = img
    r, g, b = rgb
    n = 0
    for i in range(0, len(data), 4):
        if abs(data[i] - b) <= tol and abs(data[i + 1] - g) <= tol and abs(data[i + 2] - r) <= tol:
            n += 1
    return n


def diff_pixels(a, b, tol=0):
    """두 같은 크기 복사본에서 다른 픽셀 수."""
    assert a[0] == b[0] and a[1] == b[1]
    da, db = a[2], b[2]
    n = 0
    for i in range(0, len(da), 4):
        if (abs(da[i] - db[i]) > tol or abs(da[i + 1] - db[i + 1]) > tol or abs(da[i + 2] - db[i + 2]) > tol):
            n += 1
    return n


# --------------------------------------------------------------------------------------------
# 실앱 제어 (시험 모드)
# --------------------------------------------------------------------------------------------
class App:
    """pcdeck 하나를 시험 모드로 띄운다. 이 시험이 띄운 PID 만 정상 종료(quit.txt)한다.

    R-018: 시험 홈은 이 시험이 만든 것이므로 끝나면 정리한다 — pcdeck 프로세스가 끝난 뒤에만(`cleanup()`, 안 부르면 프로세스 끝의
    atexit). 도는 중이면 지우지 않고 경고만(강제 종료 없음). `PCDECK_KEEP_TEST_DIRS=1` 이면 남기고 같은 접두어 최근 5개만 둔다.
    홈을 다른 실행에 넘겨 줘야 하는 흐름(재시작 인계)만 `own_home=False`."""

    def __init__(self, exe, name, args=(), env_extra=None, own_home=True):
        self.exe = str(exe)
        hygiene.require_free_disk(what="실앱 시험 홈")
        self.home = TEST_ROOT / f"{name}-{stamp()}"
        if self.home.exists():
            raise RuntimeError(f"시험 폴더가 이미 있음: {self.home}")
        if own_home:
            hygiene.own(self.home, alive=lambda: getattr(self, "proc", None) is not None and self.proc.poll() is None)
        self.home.mkdir(parents=True)
        self.args = ["--test-mode", *args]
        self.env = dict(os.environ, PCDECK_HOME=str(self.home))
        if env_extra:
            self.env.update(env_extra)
        self.proc = None
        self._commands = CommandWriter(self.home)  # 명령 사이 간격(앱 틱 500 ms)은 하네스가 지킨다 - tests/harness/appctl.py

    @property
    def pid(self):
        return self.proc.pid

    def start(self, wait_s=20, ready="bar"):
        self.proc = subprocess.Popen([self.exe, *self.args], env=self.env, cwd=str(self.home),
                                     stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL)
        t0 = time.monotonic()
        while time.monotonic() - t0 < wait_s:
            if self.proc.poll() is not None:
                raise RuntimeError(f"pcdeck 가 바로 끝남 code={self.proc.returncode}\n{self.events_text()[-2000:]}")
            if self.window("pcdeck-bar") or ready is None:
                return self
            time.sleep(0.2)
        raise RuntimeError("막대 창이 안 뜸\n" + self.events_text()[-2000:])

    def window(self, cls):
        return find_window([self.proc.pid], cls)

    def events_text(self):
        p = self.home / "events.log"
        return p.read_text(encoding="utf-8", errors="replace") if p.exists() else ""

    def events_lines(self):
        return self.events_text().splitlines()

    def command(self, text, settle=0.8):
        """control\\command.txt 에 한 줄. 앱은 500 ms 틱마다 한 번 읽으므로 직전 명령과 0.7초 미만이면 하네스(CommandWriter)가
        남은 시간만큼 먼저 기다린다 - 틱 사이에 두 번 쓰면 앞 명령이 덮여 사라지기 때문 (R1 관찰 6)."""
        if getattr(self, "_commands", None) is None:  # ac_ui 가 App.__new__ 로 만든 객체는 __init__ 을 거치지 않는다
            self._commands = CommandWriter(self.home)
        self._commands.send(text, settle)

    def wait_event(self, needle, timeout=15, since=0):
        t0 = time.monotonic()
        while time.monotonic() - t0 < timeout:
            lines = self.events_lines()
            for ln in lines[since:]:
                if needle in ln:
                    return ln
            time.sleep(0.25)
        return None

    def dump(self, timeout=8):
        """dump 명령 후 새 dump 줄들을 {종류: 줄} 로."""
        since = len(self.events_lines())
        self.command("dump", settle=0.3)
        t0 = time.monotonic()
        while time.monotonic() - t0 < timeout:
            new = self.events_lines()[since:]
            if any(" dump source " in ln for ln in new):  # dump 의 마지막 줄
                out = {}
                for ln in new:
                    if " dump " in ln:
                        kind = ln.split(" dump ", 1)[1].split(" ", 1)[0]
                        out.setdefault(kind, ln)
                return out
            time.sleep(0.2)
        return {}

    def cleanup(self):
        """pcdeck 가 끝난 뒤 이 시험 홈을 지운다(R-018, `try/finally` 의 finally). 아직 도는 중이거나 남김 표시면 지우지 않는다."""
        return hygiene.release(self.home)

    def quit(self, timeout=20):
        """정상 종료 (quit.txt). 끝나지 않으면 알린다 - 강제 종료는 하지 않는다."""
        if self.proc is None or self.proc.poll() is not None:
            return self.proc.returncode if self.proc else None
        ctrl = self.home / "control"
        ctrl.mkdir(exist_ok=True)
        (ctrl / "quit.txt").write_text("quit", encoding="utf-8")
        try:
            return self.proc.wait(timeout=timeout)
        except subprocess.TimeoutExpired:
            raise RuntimeError(f"정상 종료 안 됨(pid {self.proc.pid}) - 강제 종료하지 않음, 사람이 확인")


def field(line, key):
    """dump 줄에서 'key=값' 의 값 한 토큰 (공백 전까지). 값 안에 공백이 있는 항목에는 쓰지 않는다."""
    for tok in line.split(" "):
        if tok.startswith(key + "="):
            return tok[len(key) + 1:]
    return None


def write_json(path, obj):
    pathlib.Path(path).parent.mkdir(parents=True, exist_ok=True)
    with open(path, "w", encoding="utf-8") as fh:
        json.dump(obj, fh, ensure_ascii=False, indent=2)
