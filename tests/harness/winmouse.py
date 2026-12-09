"""마우스·창 조작용 Win32 래퍼 (ctypes). 실제 입력을 보내는 함수는 send_* / move_exact 뿐이다.

SendInput 은 UIPI 의 적용을 받는다: 같거나 낮은 무결성 수준의 창에만 입력을 보낼 수 있다
(공식 문서). 시험 대상이 관리자 권한으로 뜨면 입력이 조용히 무시될 수 있다.
"""

import ctypes
import time
from ctypes import wintypes as wt

from tests.harness import clickplan

user32 = ctypes.WinDLL("user32", use_last_error=True)

INPUT_MOUSE = 0
MOUSEEVENTF_MOVE, MOUSEEVENTF_LEFTDOWN, MOUSEEVENTF_LEFTUP = 0x0001, 0x0002, 0x0004
MOUSEEVENTF_ABSOLUTE, MOUSEEVENTF_VIRTUALDESK = 0x8000, 0x4000
SM_XVIRTUALSCREEN, SM_YVIRTUALSCREEN, SM_CXVIRTUALSCREEN, SM_CYVIRTUALSCREEN = 76, 77, 78, 79
GA_ROOT = 2
HWND_TOPMOST, HWND_NOTOPMOST = -1, -2
SWP_NOSIZE, SWP_NOMOVE, SWP_NOACTIVATE = 0x0001, 0x0002, 0x0010


class MOUSEINPUT(ctypes.Structure):
    _fields_ = [("dx", wt.LONG), ("dy", wt.LONG), ("mouseData", wt.DWORD), ("dwFlags", wt.DWORD),
                ("time", wt.DWORD), ("dwExtraInfo", ctypes.c_size_t)]


class KEYBDINPUT(ctypes.Structure):
    _fields_ = [("wVk", wt.WORD), ("wScan", wt.WORD), ("dwFlags", wt.DWORD), ("time", wt.DWORD),
                ("dwExtraInfo", ctypes.c_size_t)]


class HARDWAREINPUT(ctypes.Structure):
    _fields_ = [("uMsg", wt.DWORD), ("wParamL", wt.WORD), ("wParamH", wt.WORD)]


class _INPUTUNION(ctypes.Union):
    _fields_ = [("mi", MOUSEINPUT), ("ki", KEYBDINPUT), ("hi", HARDWAREINPUT)]


class INPUT(ctypes.Structure):
    _fields_ = [("type", wt.DWORD), ("u", _INPUTUNION)]


user32.SendInput.argtypes = [wt.UINT, ctypes.POINTER(INPUT), ctypes.c_int]
user32.SendInput.restype = wt.UINT
user32.GetCursorPos.argtypes = [ctypes.POINTER(wt.POINT)]
user32.GetWindowRect.argtypes = [wt.HWND, ctypes.POINTER(wt.RECT)]
user32.WindowFromPoint.argtypes = [wt.POINT]
user32.WindowFromPoint.restype = wt.HWND
user32.GetAncestor.argtypes = [wt.HWND, wt.UINT]
user32.GetAncestor.restype = wt.HWND
user32.GetClassNameW.argtypes = [wt.HWND, wt.LPWSTR, ctypes.c_int]
user32.GetWindowTextW.argtypes = [wt.HWND, wt.LPWSTR, ctypes.c_int]
user32.IsWindowVisible.argtypes = [wt.HWND]
user32.FindWindowW.argtypes = [wt.LPCWSTR, wt.LPCWSTR]
user32.FindWindowW.restype = wt.HWND
user32.SetCursorPos.argtypes = [ctypes.c_int, ctypes.c_int]
user32.SetWindowPos.argtypes = [wt.HWND, ctypes.c_void_p, ctypes.c_int, ctypes.c_int, ctypes.c_int, ctypes.c_int, wt.UINT]
user32.SetWindowPos.restype = wt.BOOL
_ENUMPROC = ctypes.WINFUNCTYPE(wt.BOOL, wt.HWND, wt.LPARAM)
user32.EnumWindows.argtypes = [_ENUMPROC, wt.LPARAM]


def set_dpi_aware():
    """GetWindowRect 는 DPI 가상화된다(공식 문서) -> 물리 픽셀을 얻으려면 Per-Monitor V2 로 선언.
    Tk 창을 만들기 전에 호출해야 한다. 이미 설정돼 있으면(ACCESS_DENIED) 그대로 둔다."""
    user32.SetProcessDpiAwarenessContext.argtypes = [ctypes.c_void_p]
    ok = user32.SetProcessDpiAwarenessContext(ctypes.c_void_p(-4))  # PER_MONITOR_AWARE_V2
    return "per-monitor-v2" if ok else f"unchanged(err={ctypes.get_last_error()})"


def virtual_screen():
    g = user32.GetSystemMetrics
    return clickplan.Rect(g(SM_XVIRTUALSCREEN), g(SM_YVIRTUALSCREEN),
                          g(SM_XVIRTUALSCREEN) + g(SM_CXVIRTUALSCREEN),
                          g(SM_YVIRTUALSCREEN) + g(SM_CYVIRTUALSCREEN))


def cursor_pos():
    pt = wt.POINT()
    user32.GetCursorPos(ctypes.byref(pt))
    return pt.x, pt.y


def window_rect(hwnd):
    r = wt.RECT()
    if not user32.GetWindowRect(hwnd, ctypes.byref(r)):
        return None
    return clickplan.Rect(r.left, r.top, r.right, r.bottom)


def window_class(hwnd):
    buf = ctypes.create_unicode_buffer(256)
    user32.GetClassNameW(hwnd, buf, 256)
    return buf.value


def find_class(class_name):
    return user32.FindWindowW(class_name, None)


def find_windows(title_part):
    """보이는 최상위 창 중 제목에 title_part 가 들어간 것 -> [(hwnd, 제목, Rect)]."""
    found = []

    def visit(hwnd, _lparam):
        if user32.IsWindowVisible(hwnd):
            buf = ctypes.create_unicode_buffer(512)
            user32.GetWindowTextW(hwnd, buf, 512)
            if title_part.lower() in buf.value.lower():
                found.append((hwnd, buf.value, window_rect(hwnd)))
        return True

    user32.EnumWindows(_ENUMPROC(visit), 0)
    return found


def raise_window(hwnd, keep_topmost=False):
    """창을 z 순서 맨 위로 올린다 (포커스는 뺏지 않는다 - SWP_NOACTIVATE).
    일반 창: TOPMOST 로 올렸다가 NOTOPMOST 로 되돌리면 '일반 창들의 맨 위'에 놓인다 - 최대화 브라우저 위로 오되
    항상-위 창(막대)의 아래라는 일반 z 순서 구조는 그대로다. keep_topmost=True 면 TOPMOST 로 둔다(대조군 투명 창)."""
    flags = SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE
    ok = bool(user32.SetWindowPos(hwnd, HWND_TOPMOST, 0, 0, 0, 0, flags))
    if not keep_topmost:
        ok = bool(user32.SetWindowPos(hwnd, HWND_NOTOPMOST, 0, 0, 0, 0, flags)) and ok
    return ok


def root_hwnd_at(x, y):
    """(x, y) 에서 마우스 클릭을 받을 최상위 창 핸들 (WindowFromPoint 는 입력을 보내지 않는다)."""
    hwnd = user32.WindowFromPoint(wt.POINT(x, y))
    return user32.GetAncestor(hwnd, GA_ROOT) if hwnd else None


def _send(flags, dx=0, dy=0):
    inp = INPUT(type=INPUT_MOUSE)
    inp.u.mi = MOUSEINPUT(dx, dy, 0, flags, 0, 0)
    if user32.SendInput(1, ctypes.byref(inp), ctypes.sizeof(INPUT)) != 1:
        raise OSError(ctypes.get_last_error(), "SendInput 실패 (UIPI 차단 가능)")


def move_exact(x, y, vscreen, settle=0.02):
    """(x, y) 픽셀로 커서를 옮긴다. SendInput 절대 좌표의 반올림 규칙은 문서에 없으므로
    보낸 뒤 GetCursorPos 로 되읽어 일치할 때까지 보정한다. 반환: 시도 횟수."""
    def read_fn(nx, ny):
        _send(MOUSEEVENTF_MOVE | MOUSEEVENTF_ABSOLUTE | MOUSEEVENTF_VIRTUALDESK, nx, ny)
        time.sleep(settle)
        return cursor_pos()

    return clickplan.converge_xy((x, y), vscreen, read_fn)[0]


def click_left(hold=0.04):
    _send(MOUSEEVENTF_LEFTDOWN)
    time.sleep(hold)
    _send(MOUSEEVENTF_LEFTUP)


def restore_cursor(x, y, vscreen):
    """시험 뒤 커서를 원위치로. 실패해도 예외를 내지 않는다."""
    try:
        move_exact(x, y, vscreen)
    except (clickplan.CursorMismatch, OSError):
        user32.SetCursorPos(x, y)
