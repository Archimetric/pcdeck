"""R-043 C 공개 README 화면 이미지 — 창 단위 캡처(PrintWindow) · 실데이터 칸 숨김 · 유휴·잠금 안전 장치.

  python -I -X utf8 tests/pub/readme_shots.py [--only home,deck,...] [--langs en,ko] [--exe target/debug/pcdeck.exe]

만드는 파일(저장소 `assets/screenshots/`, 덮어씀):
  {bar,deck,home,modes,optimize,storage,devices,tools,winset,settings}-{en,ko}.png  — 어두운 테마(기본)
  theme-light-{en,ko}.png  — 밝은 테마의 대시보드 홈
  hero-{en,ko}.png         — 어두운 테마 대시보드 홈 위에 막대·덱을 얹은 합성(이 스크립트가 같은 실행에서 찍은 세 장으로)
`--only` 이름: bar deck home modes optimize storage devices tools winset settings theme-light hero.

왜 새 스크립트인가 (tests/r13 의 b2·b3·tc·s22 하네스로 찍은 공개용 사진의 문제 네 가지):
  ① 화면 영역 캡처라 창의 보이지 않는 테두리·둥근 모서리 밖에 뒤 창·바탕화면·작업 표시줄이 찍혔다
     → 창 단위 캡처: 각 창의 HWND 를 `PrintWindow(hwnd, hdc, PW_RENDERFULLCONTENT)` 로 메모리 비트맵에 그린다(화면을 복사하지 않으므로 뒤 창이
       섞일 수 없다). 대시보드는 `DwmGetWindowAttribute(DWMWA_EXTENDED_FRAME_BOUNDS)` 로 보이지 않는 테두리를 잘라 내고 Windows 11 둥근 모서리
       밖을 투명으로, 막대·덱은 그 창의 영역(`GetWindowRgn` — 앱이 `CreateRoundRectRgn` 으로 정한 알약·둥근 사각형) 밖을 투명으로(RGBA PNG).
       대시보드는 캡처 전에 작업 영역(`SPI_GETWORKAREA`, 작업 표시줄 제외) 안에 가로 최대 1400 px 로 옮긴다.
  ② 15분 입력이 없으면 화면이 잠겨 잠금 화면이 찍혔다
     → 앱을 띄우기 전·매 캡처 직전 `wait_ready`: 사용자 유휴 ≥ 60초 **그리고** ≤ 12분(넘으면 곧 잠기므로 새 캡처를 시작하지 않고 사용자 입력이 다시
       생길 때까지 기다린다는 안내 출력) **그리고** 세션이 잠기지 않음(`OpenInputDesktop` 실패 또는 입력 데스크톱 이름이 Default 아님, 또는
       `WTSQuerySessionInformation(WTSSessionInfoEx)` 의 SessionFlags = WTS_SESSIONSTATE_LOCK) **그리고** 화면 보호기 안 돎. 한 번에 40분 넘게 조건이
       안 맞으면 거기까지 만든 것만 남기고 끝낸다(종료 코드 3). 사용자가 돌아오면 대시보드를 최소화해(활성화 없이) 사용자 화면을 비켜 준다.
     → 캡처 결과 검사: 크기가 창 크기와 다름·검은 화면(밝기 표준편차 < 3)·캡처 직후 세션이 잠김이면 저장하지 않고 다시 시도.
  ③ 홈의 Claude Code 세션 표(`#sess-root`)는 가짜 데이터 모드에서도 실제 프로세스를 읽는다 → 숨김
  ④ 저장공간 격리 보관함 위치 줄에 실제 사용자 폴더 경로 → 숨김

숨기는 요소 (캡처 직전 JS 로 `display:none` + `data-pubshot-hidden` 표식 — 화면을 꾸며 넣는 가짜 DOM 은 만들지 않는다. 숨기기만):
  - 고정(`STATIC_HIDE`): `#sess-root`(홈 — Claude Code 세션 카드 전체, 실제 프로세스·PID) · `#q-root`(저장공간 — 격리 보관함 위치 줄, 실제 경로) ·
    `#stor-folder-row`(저장공간 — 폴더 스캔 경로 입력칸: 시험 트리의 %TEMP% 경로. 제품 기본 상태처럼 접어 둔다) ·
    `#opt-rows`·`#opt-hidden`·`#opt-now`·`#opt-load`(일괄 최적화 — "실행 중인 앱" 목록·숨긴 개수·지금 메모리 줄: 가짜 데이터 모드에서도 이 PC 의
    실제 프로세스·메모리를 읽는다)
  - 동적(모든 장): 보이는 글자·입력값에 사용자 이름·사용자 폴더 경로·기기 이름·`\\Users\\`·`AppData` 가 든 가장 작은 요소. 숨긴 목록은 실행 출력에
    `[pub] 숨김 …` 줄로 남는다. 숨긴 뒤에도 보이는 글자에 남아 있으면 그 장은 저장하지 않는다(실패로 보고).
  - 보고만: 보이는 글자의 `*.exe` 이름 목록(`[pub] exe …`) — 실제 프로세스 이름이 찍히는지 사람이 판정한다.

안전 장치 (05-roadmap RG5, docs/dev/BUILD-TEST-HYGIENE.md):
  - 앱은 시험 모드로만(`tests/r1/winlib.App` — 데이터 홈 %TEMP%\\pcdeck-r1t6\\pubshots-*\\, 끝나면 정리). 운영 앱·사용자의 DB·~/.claude 무접촉,
    창은 이 시험이 띄운 PID 로만 찾는다(운영 pcdeck 이 떠 있어도 건드리지 않음). 끝내기는 quit 파일로만(강제 종료 없음).
  - 실행 파일에 시험 표식 `PCDECK_TEST_WINSET_BUILD` 가 없으면 띄우지 않는다(Windows 설정·시작 프로그램이 가짜 뒷단이어야 한다 — 실제 레지스트리 무접촉).
  - Windows 테마·고대비는 바꾸지 않는다 — 시험 명령 `theme os hc=0 light=0` + `set ui_theme=…` 만.
  - 저장공간 시험 트리·가짜 Claude 홈은 %TEMP%\\pcdeck-pubshots-<시각>\\ (이 실행이 만든 것만, 성공·실패 관계없이 끝에 정리). C: 여유 20 GiB 미만이면 시작 거부.
  - 이 스크립트는 마우스·키보드 입력을 보내지 않는다(유휴 시간을 오염시키지 않음).
"""

import argparse
import ctypes
import ctypes.wintypes as wt
import json
import os
import pathlib
import re
import struct
import sys
import time
import zlib

REPO = pathlib.Path(__file__).resolve().parents[2]
if str(REPO) not in sys.path:
    sys.path.insert(0, str(REPO))
from tests.r1 import winlib  # noqa: E402
from tests.r1.winlib import App  # noqa: E402
from tests.r2 import hygiene  # noqa: E402
from tests.r2.common import Dash  # noqa: E402
from tests.r3 import dash_storage as DS  # noqa: E402
from tests.r7.s0_panel import close_panel, open_panel_done  # noqa: E402

winlib.setup_utf8()
winlib.set_dpi_aware()

OUT = REPO / "assets" / "screenshots"
BASE_ARGS = ["--fake-data=normal", "--no-hotkeys", "--test-harness"]
TEST_MARKER = b"PCDECK_TEST_WINSET_BUILD"
DARK = ["theme os hc=0 light=0", "set ui_theme=dark"]
LIGHT = ["theme os hc=0 light=0", "set ui_theme=light"]
DASH_CLASS, BAR_CLASS, DECK_CLASS = "pcdeck-dashboard", "pcdeck-bar", "pcdeck-panel"
TABS = ["home", "modes", "optimize", "storage", "devices", "tools", "winset", "settings"]
ALL = ["bar", "deck"] + TABS + ["theme-light", "hero"]
MAX_W = 1400
IDLE_MIN_S = 60
IDLE_MAX_S = 12 * 60
WAIT_LIMIT_S = 40 * 60
STATIC_HIDE = {
    "home": ["#sess-root"],
    "storage": ["#q-root", "#stor-folder-row"],
    # 일괄 최적화의 "실행 중인 앱" 목록·숨긴 개수·지금 메모리 줄은 가짜 데이터 모드에서도 이 PC 의 실제 프로세스·메모리를 읽는다
    "optimize": ["#opt-rows", "#opt-hidden", "#opt-now", "#opt-load"],
}

user32 = ctypes.WinDLL("user32", use_last_error=True)
gdi32 = ctypes.WinDLL("gdi32", use_last_error=True)
dwmapi = ctypes.WinDLL("dwmapi")
wtsapi32 = ctypes.WinDLL("wtsapi32")
H = ctypes.c_void_p

user32.PrintWindow.argtypes = [H, H, wt.UINT]
user32.GetWindowRect.argtypes = [H, ctypes.POINTER(wt.RECT)]
user32.GetDC.argtypes = [H]
user32.GetDC.restype = H
user32.ReleaseDC.argtypes = [H, H]
user32.SetWindowPos.argtypes = [H, H, ctypes.c_int, ctypes.c_int, ctypes.c_int, ctypes.c_int, wt.UINT]
user32.ShowWindow.argtypes = [H, ctypes.c_int]
user32.IsIconic.argtypes = [H]
user32.IsZoomed.argtypes = [H]
user32.GetWindowRgn.argtypes = [H, H]
user32.GetDpiForWindow.argtypes = [H]
user32.GetDpiForWindow.restype = wt.UINT
user32.OpenInputDesktop.argtypes = [wt.DWORD, wt.BOOL, wt.DWORD]
user32.OpenInputDesktop.restype = H
user32.CloseDesktop.argtypes = [H]
user32.GetUserObjectInformationW.argtypes = [H, ctypes.c_int, ctypes.c_void_p, wt.DWORD, ctypes.POINTER(wt.DWORD)]
user32.SystemParametersInfoW.argtypes = [wt.UINT, wt.UINT, ctypes.c_void_p, wt.UINT]
gdi32.CreateCompatibleDC.argtypes = [H]
gdi32.CreateCompatibleDC.restype = H
gdi32.CreateDIBSection.argtypes = [H, ctypes.c_void_p, wt.UINT, ctypes.POINTER(ctypes.c_void_p), H, wt.DWORD]
gdi32.CreateDIBSection.restype = H
gdi32.SelectObject.argtypes = [H, H]
gdi32.SelectObject.restype = H
gdi32.DeleteObject.argtypes = [H]
gdi32.DeleteDC.argtypes = [H]
gdi32.GdiFlush.argtypes = []
gdi32.CreateRectRgn.argtypes = [ctypes.c_int] * 4
gdi32.CreateRectRgn.restype = H
gdi32.GetRegionData.argtypes = [H, wt.DWORD, ctypes.c_void_p]
gdi32.GetRegionData.restype = wt.DWORD
dwmapi.DwmGetWindowAttribute.argtypes = [H, wt.DWORD, ctypes.c_void_p, wt.DWORD]
dwmapi.DwmGetWindowAttribute.restype = ctypes.c_long
wtsapi32.WTSQuerySessionInformationW.argtypes = [H, wt.DWORD, ctypes.c_int, ctypes.POINTER(ctypes.c_void_p), ctypes.POINTER(wt.DWORD)]
wtsapi32.WTSFreeMemory.argtypes = [ctypes.c_void_p]

PW_RENDERFULLCONTENT = 0x00000002
DWMWA_EXTENDED_FRAME_BOUNDS = 9
SPI_GETWORKAREA = 0x0030
SPI_GETSCREENSAVERRUNNING = 0x0072
SWP_NOZORDER, SWP_NOACTIVATE = 0x0004, 0x0010
SW_SHOWNOACTIVATE, SW_SHOWMINNOACTIVE, SW_RESTORE = 4, 7, 9
DESKTOP_READOBJECTS = 0x0001
UOI_NAME = 2
WTS_SESSION_INFO_EX = 25
WTS_CURRENT_SESSION = 0xFFFFFFFF
WTS_SESSIONSTATE_LOCK = 0

LOG = {"saved": [], "failed": [], "hidden": {}, "exe": {}}


class Abort(Exception):
    """사용자를 너무 오래 기다렸다 — 만든 것까지만 남기고 끝낸다."""


def say(msg):
    print("[pub] " + msg, flush=True)


# --------------------------------------------------------------------------------------------
# 유휴·잠금
# --------------------------------------------------------------------------------------------
def session_locked():
    """잠김(또는 판정 불가) = True. ① 입력 데스크톱을 못 열거나 이름이 Default 가 아님(잠금 화면·UAC = Winlogon) ② WTS SessionFlags = LOCK."""
    h = user32.OpenInputDesktop(0, False, DESKTOP_READOBJECTS)
    if not h:
        return True
    try:
        buf = ctypes.create_unicode_buffer(64)
        need = wt.DWORD()
        if not user32.GetUserObjectInformationW(h, UOI_NAME, buf, ctypes.sizeof(buf), ctypes.byref(need)):
            return True
        if buf.value.lower() != "default":
            return True
    finally:
        user32.CloseDesktop(h)
    p = ctypes.c_void_p()
    n = wt.DWORD()
    if wtsapi32.WTSQuerySessionInformationW(None, WTS_CURRENT_SESSION, WTS_SESSION_INFO_EX, ctypes.byref(p), ctypes.byref(n)):
        try:
            # WTSINFOEXW = Level(DWORD) + 공용체 WTSINFOEX_LEVEL1_W{ SessionId(ULONG), SessionState(int), SessionFlags(LONG), …, LARGE_INTEGER… }
            # — 공용체 안에 LARGE_INTEGER 가 있어 8바이트 정렬: 공용체는 오프셋 8, SessionFlags 는 오프셋 16 (실측: 풀린 세션 = 1 UNLOCK)
            if n.value >= 20 and ctypes.c_int32.from_address(p.value).value == 1:
                if ctypes.c_int32.from_address(p.value + 16).value == WTS_SESSIONSTATE_LOCK:
                    return True
        finally:
            wtsapi32.WTSFreeMemory(p)
    return False


def screensaver_running():
    v = wt.BOOL()
    user32.SystemParametersInfoW(SPI_GETSCREENSAVERRUNNING, 0, ctypes.byref(v), 0)
    return bool(v.value)


def ready_state():
    """('ok'|'busy'|'too_idle'|'locked', 유휴 초)."""
    idle = winlib.user_idle_seconds()
    if session_locked() or screensaver_running():
        return "locked", idle
    if idle > IDLE_MAX_S:
        return "too_idle", idle
    if idle < IDLE_MIN_S:
        return "busy", idle
    return "ok", idle


class Gate:
    """캡처 직전 관문. 사용자가 쓰는 중이면 대시보드를 최소화(활성화 없이)해 비켜 주고 기다린다."""

    def __init__(self):
        self.app = None
        self.waited_total = 0.0

    def wait(self, what):
        t0 = time.monotonic()
        last = None
        hid = False
        while True:
            st, idle = ready_state()
            if st == "ok":
                if hid:
                    say(f"{what}: 사용자 유휴 {int(idle)}초 — 다시 진행")
                self.waited_total += time.monotonic() - t0
                return idle
            if not hid and self.app is not None and st == "busy":
                w = self.app.window(DASH_CLASS)
                if w and w["visible"] and not user32.IsIconic(w["hwnd"]):
                    user32.ShowWindow(w["hwnd"], SW_SHOWMINNOACTIVE)
                    hid = True
            if st != last:
                if st == "busy":
                    say(f"{what}: 사용자가 PC 를 쓰는 중(마지막 입력 {int(idle)}초 전) — 입력이 {IDLE_MIN_S}초 이상 없을 때까지 기다림")
                elif st == "too_idle":
                    say(f"{what}: 유휴 {int(idle // 60)}분 — 곧 화면이 잠기므로 새 캡처를 시작하지 않는다. 사용자 입력이 다시 생긴 뒤 "
                        f"{IDLE_MIN_S}초 쉬면 이어서 찍는다")
                else:
                    say(f"{what}: 세션이 잠겨 있음(또는 화면 보호기) — 캡처하지 않고 풀릴 때까지 기다림")
                last = st
            if time.monotonic() - t0 > WAIT_LIMIT_S:
                raise Abort(f"{what}: {WAIT_LIMIT_S // 60}분 넘게 조건이 맞지 않음(마지막 상태 {st}, 유휴 {int(idle)}초)")
            time.sleep(2.0)


GATE = Gate()


# --------------------------------------------------------------------------------------------
# 창 단위 캡처
# --------------------------------------------------------------------------------------------
class BITMAPINFOHEADER(ctypes.Structure):
    _fields_ = [("biSize", wt.DWORD), ("biWidth", wt.LONG), ("biHeight", wt.LONG), ("biPlanes", wt.WORD),
                ("biBitCount", wt.WORD), ("biCompression", wt.DWORD), ("biSizeImage", wt.DWORD),
                ("biXPelsPerMeter", wt.LONG), ("biYPelsPerMeter", wt.LONG), ("biClrUsed", wt.DWORD),
                ("biClrImportant", wt.DWORD)]


def window_rect(hwnd):
    r = wt.RECT()
    user32.GetWindowRect(hwnd, ctypes.byref(r))
    return r.left, r.top, r.right, r.bottom


def frame_rect(hwnd):
    r = wt.RECT()
    hr = dwmapi.DwmGetWindowAttribute(hwnd, DWMWA_EXTENDED_FRAME_BOUNDS, ctypes.byref(r), ctypes.sizeof(r))
    if hr != 0:
        return window_rect(hwnd)
    return r.left, r.top, r.right, r.bottom


def work_area():
    r = wt.RECT()
    user32.SystemParametersInfoW(SPI_GETWORKAREA, 0, ctypes.byref(r), 0)
    return r.left, r.top, r.right, r.bottom


def print_window(hwnd):
    """창 하나를 메모리 비트맵에 그린다(화면 복사 아님). 반환 (w, h, bytearray BGRA, 창 사각형)."""
    rect = window_rect(hwnd)
    w, h = rect[2] - rect[0], rect[3] - rect[1]
    if w <= 0 or h <= 0:
        raise RuntimeError(f"창 크기 이상 {w}x{h}")
    sdc = user32.GetDC(None)
    mdc = gdi32.CreateCompatibleDC(sdc)
    bih = BITMAPINFOHEADER()
    bih.biSize, bih.biWidth, bih.biHeight, bih.biPlanes, bih.biBitCount = ctypes.sizeof(bih), w, -h, 1, 32
    bits = ctypes.c_void_p()
    bmp = gdi32.CreateDIBSection(mdc, ctypes.byref(bih), 0, ctypes.byref(bits), None, 0)
    if not bmp:
        gdi32.DeleteDC(mdc)
        user32.ReleaseDC(None, sdc)
        raise RuntimeError("CreateDIBSection 실패")
    old = gdi32.SelectObject(mdc, bmp)
    try:
        ok = user32.PrintWindow(hwnd, mdc, PW_RENDERFULLCONTENT)
        gdi32.GdiFlush()
        data = bytearray(ctypes.string_at(bits, w * h * 4))
    finally:
        gdi32.SelectObject(mdc, old)
        gdi32.DeleteObject(bmp)
        gdi32.DeleteDC(mdc)
        user32.ReleaseDC(None, sdc)
    if not ok:
        raise RuntimeError("PrintWindow 실패")
    return w, h, data, rect


def crop(img, x0, y0, x1, y1):
    w, h, data = img[0], img[1], img[2]
    out = bytearray()
    for y in range(y0, y1):
        out += data[(y * w + x0) * 4:(y * w + x1) * 4]
    return x1 - x0, y1 - y0, out


def set_alpha(img, value=255):
    w, h, data = img
    data[3::4] = bytes([value]) * (w * h)
    return img


def round_corners(img, r):
    """네 모서리 밖을 투명으로(가장자리 1픽셀 부드럽게). r = 반지름 px."""
    w, h, data = img
    for cy, ys in ((r, range(0, r)), (h - 1 - r, range(h - r, h))):
        for cx, xs in ((r, range(0, r)), (w - 1 - r, range(w - r, w))):
            for y in ys:
                for x in xs:
                    d = ((x - cx) ** 2 + (y - cy) ** 2) ** 0.5
                    a = max(0.0, min(1.0, r + 0.5 - d))
                    i = (y * w + x) * 4 + 3
                    data[i] = int(data[i] * a)
    return img


def region_alpha(img, hwnd):
    """창 영역(GetWindowRgn) 안 = 불투명, 밖 = 투명. 영역이 없으면 False(호출한 쪽이 반지름 마스크)."""
    w, h, data = img
    rgn = gdi32.CreateRectRgn(0, 0, 0, 0)
    try:
        kind = user32.GetWindowRgn(hwnd, rgn)
        if kind not in (2, 3):  # SIMPLEREGION · COMPLEXREGION
            return False
        size = gdi32.GetRegionData(rgn, 0, None)
        buf = ctypes.create_string_buffer(size)
        if not gdi32.GetRegionData(rgn, size, buf):
            return False
        _dw, _typ, count, _sz = struct.unpack_from("<IIII", buf.raw, 0)
        data[3::4] = bytes(w * h)
        for k in range(count):
            l, t, r, b = struct.unpack_from("<iiii", buf.raw, 32 + 16 * k)
            l, t, r, b = max(0, l), max(0, t), min(w, r), min(h, b)
            if r <= l:
                continue
            for y in range(t, b):
                s = (y * w + l) * 4 + 3
                data[s:(y * w + r) * 4:4] = b"\xff" * (r - l)
        return True
    finally:
        gdi32.DeleteObject(rgn)


def brightness_std(img, step=7):
    w, h, data = img
    vals = []
    for i in range(0, w * h * 4, 4 * step):
        if data[i + 3] == 0:
            continue
        vals.append((data[i] + data[i + 1] * 2 + data[i + 2]) / 4.0)
    if len(vals) < 10:
        return 0.0
    m = sum(vals) / len(vals)
    return (sum((v - m) ** 2 for v in vals) / len(vals)) ** 0.5


def validate(img, expect_wh, what):
    """저장해도 되는가. 실패면 이유 문자열."""
    w, h = img[0], img[1]
    if abs(w - expect_wh[0]) > 2 or abs(h - expect_wh[1]) > 2 or w < 40 or h < 20:
        return f"크기 이상 {w}x{h} (기대 {expect_wh[0]}x{expect_wh[1]})"
    if w > MAX_W:
        return f"가로 {w} > {MAX_W}"
    sd = brightness_std(img)
    if sd < 3.0:
        return f"검은 화면/단색(밝기 표준편차 {sd:.2f})"
    if session_locked():
        return "캡처 직후 세션이 잠김"
    return None


def write_png_rgba(path, img):
    w, h, data = img
    raw = bytearray()
    for y in range(h):
        raw.append(0)
        row = data[y * w * 4:(y + 1) * w * 4]
        rgba = bytearray(len(row))
        rgba[0::4] = row[2::4]
        rgba[1::4] = row[1::4]
        rgba[2::4] = row[0::4]
        rgba[3::4] = row[3::4]
        raw += rgba

    def chunk(tag, payload):
        c = struct.pack(">I", len(payload)) + tag + payload
        return c + struct.pack(">I", zlib.crc32(tag + payload) & 0xFFFFFFFF)

    png = (b"\x89PNG\r\n\x1a\n" + chunk(b"IHDR", struct.pack(">IIBBBBB", w, h, 8, 6, 0, 0, 0))
           + chunk(b"IDAT", zlib.compress(bytes(raw), 9)) + chunk(b"IEND", b""))
    tmp = path.with_suffix(".png.part")
    tmp.write_bytes(png)
    os.replace(tmp, path)


def save(name, img):
    path = OUT / f"{name}.png"
    write_png_rgba(path, img)
    LOG["saved"].append(f"{name}.png {img[0]}x{img[1]}")
    say(f"저장 {path.relative_to(REPO)} ({img[0]}x{img[1]})")


# --------------------------------------------------------------------------------------------
# 대시보드
# --------------------------------------------------------------------------------------------
def place_dashboard(app):
    """작업 영역 안, 가로 ≤ 1400 px 로 옮긴다. 반환 = 창 정보."""
    w = app.window(DASH_CLASS)
    if not w:
        return None
    hwnd = w["hwnd"]
    if user32.IsIconic(hwnd) or user32.IsZoomed(hwnd):
        user32.ShowWindow(hwnd, SW_RESTORE if user32.IsZoomed(hwnd) else SW_SHOWNOACTIVATE)
        time.sleep(0.6)
    wl, wt_, wr, wb = work_area()
    margin = 16
    fw = min(MAX_W, wr - wl - 2 * margin)
    fh = min(round(fw * 0.66), wb - wt_ - 2 * margin)
    x = wl + (wr - wl - fw) // 2
    y = wt_ + (wb - wt_ - fh) // 2
    for _ in range(3):
        rl, rt, rr, rb = window_rect(hwnd)
        fl, ft, fr, fb = frame_rect(hwnd)
        if (fl, ft, fr - fl, fb - ft) == (x, y, fw, fh):
            break
        ml, mt, mr, mb = fl - rl, ft - rt, rr - fr, rb - fb
        user32.SetWindowPos(hwnd, None, x - ml, y - mt, fw + ml + mr, fh + mt + mb, SWP_NOZORDER | SWP_NOACTIVATE)
        time.sleep(0.5)
    return app.window(DASH_CLASS)


def capture_dashboard(app):
    w = place_dashboard(app)
    if not w:
        raise RuntimeError("대시보드 창 없음")
    hwnd = w["hwnd"]
    full = print_window(hwnd)
    rl, rt = full[3][0], full[3][1]
    fl, ft, fr, fb = frame_rect(hwnd)
    img = crop(full, fl - rl, ft - rt, fr - rl, fb - rt)
    set_alpha(img)
    dpi = user32.GetDpiForWindow(hwnd) or 96
    round_corners(img, round(8 * dpi / 96))  # Windows 11 기본 창 모서리 8 DIP
    return img, (fr - fl, fb - ft)


def leak_tokens():
    toks = {"\\users\\", "appdata"}
    for k in ("USERNAME", "COMPUTERNAME", "USERPROFILE", "USERDOMAIN"):
        v = os.environ.get(k, "").strip().lower()
        if len(v) >= 3:
            toks.add(v)
    return sorted(toks)


JS_HIDE = (
    "(function(sel,toks){var out={hidden:[],left:[],exe:[]};"
    "function bad(s){s=(s||'').toLowerCase();for(var i=0;i<toks.length;i++){if(s.indexOf(toks[i])>=0)return true;}return false;}"
    "function lab(e){var c=(typeof e.className==='string'&&e.className.trim())?'.'+e.className.trim().split(/\\s+/).join('.'):'';"
    "var p=e.parentElement;var pid='';while(p&&!pid){if(p.id){pid=p.id;}p=p.parentElement;}"
    "return e.tagName.toLowerCase()+(e.id?'#'+e.id:'')+c+(pid&&!e.id?' (in #'+pid+')':'');}"
    "function hide(e,why){if(!e||e.getAttribute('data-pubshot-hidden'))return;e.style.setProperty('display','none','important');"
    "e.setAttribute('data-pubshot-hidden',why);out.hidden.push(lab(e)+' ['+why+']');}"
    "sel.forEach(function(s){document.querySelectorAll(s).forEach(function(e){hide(e,'fixed');});});"
    "var tw=document.createTreeWalker(document.body,NodeFilter.SHOW_TEXT);var n;var els=[];"
    "while((n=tw.nextNode())){if(bad(n.nodeValue)&&n.parentElement&&els.indexOf(n.parentElement)<0){els.push(n.parentElement);}}"
    "document.querySelectorAll('input,textarea').forEach(function(i){if(bad(i.value)||bad(i.placeholder)){els.push(i.closest('.row')||i);}});"
    "els.forEach(function(e){if(e.getClientRects().length>0){hide(e,'leak');}});"
    "var txt=document.body.innerText;if(bad(txt)){toks.forEach(function(t){if(txt.toLowerCase().indexOf(t)>=0)out.left.push(t.length>4?t.slice(0,2)+'…':t);});}"
    "document.querySelectorAll('input,textarea').forEach(function(i){if(i.getClientRects().length>0&&bad(i.value))out.left.push('input');});"
    "var m=txt.match(/[A-Za-z0-9_.-]+\\.exe/gi)||[];m.forEach(function(x){if(out.exe.indexOf(x)<0)out.exe.push(x);});"
    "return JSON.stringify(out);})(%s,%s)"
)


def hide_sensitive(dash, tab):
    # 고정 목록은 탭과 관계없이 전부 — 다른 탭이 잘못 열려 찍혀도 실데이터 칸은 숨어 있게
    sels = sorted({s for v in STATIC_HIDE.values() for s in v})
    res = dash.ev(JS_HIDE % (json.dumps(sels), json.dumps(leak_tokens())), timeout=20)
    if not isinstance(res, dict):
        return False, f"숨김 JS 결과 없음: {res!r}"
    for h in res.get("hidden", []):
        LOG["hidden"].setdefault(tab, [])
        if h not in LOG["hidden"][tab]:
            LOG["hidden"][tab].append(h)
            say(f"숨김 {tab}: {h}")
    if res.get("exe"):
        LOG["exe"][tab] = res["exe"]
        say(f"exe {tab}: {', '.join(res['exe'][:20])}")
    if res.get("left"):
        return False, f"숨긴 뒤에도 보이는 글자에 남음: {res['left']}"
    return True, ""


def refresh_lang(dash):
    dash.ev("PC.t.load().then(function(){window.__lang=PC.t.lang()});1")
    time.sleep(1.2)


OPEN_BY_COMMAND = {"home", "modes", "optimize", "tools", "storage", "devices", "settings"}  # dashboard/mod.rs test_command 이 아는 탭


def open_tab(app, dash, tab):
    """창을 띄우고(시험 명령이 모르는 탭 = winset 은 홈으로 열린다) 화면 코드 `PC.main.show` 로 그 탭을 고른다."""
    app.command("dashboard open " + (tab if tab in OPEN_BY_COMMAND else "home"), settle=1.2)
    time.sleep(1.5)
    place_dashboard(app)
    dash.ev("PC.main.show('%s');1" % tab)
    time.sleep(1.0)
    refresh_lang(dash)
    if tab == "modes":
        dash.ev("(function(){var b=document.getElementById('ed-cancel-top');var v=document.getElementById('modes-edit-view');"
                "if(b&&v&&!v.hidden){b.click();}return 1;})()")
        time.sleep(0.6)
    elif tab == "tools":
        # 시작 프로그램 표 = 시험 빌드의 가짜 항목(실제 설치 앱 목록 대신)
        dash.ev("(function(){var b=document.getElementById('tools-sub-startup');if(b){b.click();}return 1;})()")
        time.sleep(2.5)
    elif tab == "winset":
        time.sleep(1.5)


# 탭이 다 그려졌는가(읽기 실패·읽는 중이 아닌가). 실패 표시 = 화면 코드의 읽기 실패 문구(class "status failed", 예: 보호 목록 "모드 요청이 밀려 있습니다").
READY_JS = {
    "optimize": "!!document.getElementById('opt-prot-builtin')",
    "storage": "document.getElementById('stor-result-card').hidden===false",
    "tools": "document.querySelectorAll('#tools-pane-startup tr').length>1",
}
RETRY_JS = {"optimize": "(function(){var b=document.getElementById('opt-reload');if(b&&!b.disabled){b.click();}return 1;})()"}
FAILED_JS = ("(function(p){var e=Array.prototype.filter.call(document.querySelectorAll('#panel-'+p+' .status.failed'),function(x){"
             "return x.getClientRects().length>0&&x.textContent.trim()!=='';});return e.length?'failed: '+e[0].textContent.slice(0,100):'';})('%s')")


def tab_ready(dash, tab, timeout=25):
    """다 그려질 때까지 기다리고, 읽기 실패가 보이면 제품 단추(다시 읽기) 또는 탭 다시 보이기로 다시 읽힌다. 반환 '' = 준비됨, 아니면 이유."""
    t0 = time.monotonic()
    last = ""
    retried = 0.0
    while time.monotonic() - t0 < timeout:
        failed = dash.ev(FAILED_JS % tab)
        ok = dash.ev(READY_JS.get(tab, "true"))
        if not failed and ok is True:
            return ""
        last = failed or "아직 그리는 중"
        if failed and time.monotonic() - retried > 4.0:
            dash.ev(RETRY_JS.get(tab, "PC.main.show('%s');1" % tab))
            retried = time.monotonic()
        time.sleep(1.0)
    return last


def scroll_for(dash, tab):
    """숨김을 적용한 **뒤에** 스크롤한다(숨김이 위쪽 요소를 빼면 내용이 밀리므로)."""
    if tab == "storage":
        dash.ev("(function(){var c=document.getElementById('stor-result-card');if(c&&!c.hidden){c.scrollIntoView(true);window.scrollBy(0,-12);}"
                "else{window.scrollTo(0,0);}return 1;})()")
    else:
        dash.ev("window.scrollTo(0,0);1")
    time.sleep(0.8)


def dash_shot(app, dash, tab, lang, theme, name):
    expect = f"{'dark' if theme == 'dark' else 'light'}|{lang}"
    for attempt in range(1, 5):
        GATE.wait(f"{name} 캡처 직전")
        open_tab(app, dash, tab)
        if attempt == 1 and tab == "home":
            time.sleep(1.5)
        got = dash.ev("document.documentElement.getAttribute('data-theme')+'|'+document.documentElement.getAttribute('lang')")
        sel = dash.ev("(function(){var b=document.getElementById('tab-%s');var p=document.getElementById('panel-%s');"
                      "return (b&&b.getAttribute('aria-selected')==='true'&&p&&!p.hidden)?'yes':'no';})()" % (tab, tab))
        if sel != "yes":
            say(f"{name}: {tab} 탭이 열리지 않음({sel!r}) — 다시 시도 {attempt}/4")
            continue
        if got != expect:
            say(f"{name}: 테마|언어 {got!r} ≠ {expect} — 다시 시도 {attempt}/4")
            refresh_lang(dash)
            continue
        why = tab_ready(dash, tab)
        if why:
            say(f"{name}: 탭이 다 그려지지 않음({why}) — 다시 시도 {attempt}/4")
            continue
        ok, why = hide_sensitive(dash, tab)
        if not ok:
            say(f"{name}: {why} — 저장하지 않음")
            LOG["failed"].append(f"{name}: {why}")
            return None
        scroll_for(dash, tab)
        ok, why = hide_sensitive(dash, tab)  # 스크롤 사이 새로 그려진 칸까지 한 번 더
        if not ok:
            say(f"{name}: {why} — 저장하지 않음")
            LOG["failed"].append(f"{name}: {why}")
            return None
        time.sleep(0.5)
        if ready_state()[0] != "ok":
            say(f"{name}: 준비 중 사용자 입력·잠금 — 다시 시도 {attempt}/4")
            continue
        try:
            img, wh = capture_dashboard(app)
        except RuntimeError as e:
            say(f"{name}: 캡처 실패 {e} — 다시 시도 {attempt}/4")
            continue
        bad = validate(img, wh, name)
        if bad:
            say(f"{name}: {bad} — 저장하지 않고 다시 시도 {attempt}/4")
            continue
        return img
    LOG["failed"].append(f"{name}: 4번 시도 실패")
    return None


# --------------------------------------------------------------------------------------------
# 막대·덱
# --------------------------------------------------------------------------------------------
def native_shot(app, cls, name, radius_dip):
    w = app.window(cls)
    if not w:
        raise RuntimeError(f"{cls} 창 없음")
    hwnd = w["hwnd"]
    w0, h0, data, _rect = print_window(hwnd)
    img = (w0, h0, data)
    set_alpha(img)
    if not region_alpha(img, hwnd):
        dpi = user32.GetDpiForWindow(hwnd) or 96
        round_corners(img, round(radius_dip * dpi / 96) if radius_dip else h0 // 2)
    return img, (w0, h0)


def bar_shot(app, name):
    for attempt in range(1, 5):
        GATE.wait(f"{name} 캡처 직전")
        time.sleep(0.8)
        try:
            img, wh = native_shot(app, BAR_CLASS, name, None)
        except RuntimeError as e:
            say(f"{name}: {e} — 다시 시도 {attempt}/4")
            time.sleep(1.0)
            continue
        bad = validate(img, wh, name)
        if bad is None:
            return img
        say(f"{name}: {bad} — 다시 시도 {attempt}/4")
    LOG["failed"].append(f"{name}: 4번 시도 실패")
    return None


def deck_shot(app, name):
    for attempt in range(1, 5):
        GATE.wait(f"{name} 캡처 직전")
        win, _ = open_panel_done(app)  # 열고 고정(움직임 끝까지 기다리려고)
        pinned = True
        try:
            if not win:
                say(f"{name}: 덱이 안 열림 — 다시 시도 {attempt}/4")
                continue
            # 고정 단추가 눌린 모습은 시험이 만든 상태라, 고정을 풀어도 덱이 그대로 열려 있으면 풀린 모습으로 찍는다
            app.command("panel pin", settle=0.6)
            pinned = False
            if not (app.window(DECK_CLASS) or {}).get("visible"):
                win, _ = open_panel_done(app)
                pinned = True
            time.sleep(0.8)
            img, wh = native_shot(app, DECK_CLASS, name, 16)
            bad = validate(img, wh, name)
            if bad is None:
                return img
            say(f"{name}: {bad} — 다시 시도 {attempt}/4")
        except RuntimeError as e:
            say(f"{name}: {e} — 다시 시도 {attempt}/4")
        finally:
            if (app.window(DECK_CLASS) or {}).get("visible"):
                if pinned:
                    close_panel(app)  # 고정 풀기 + 닫기
                else:
                    app.command("panel close", settle=0.6)
    LOG["failed"].append(f"{name}: 4번 시도 실패")
    return None


# --------------------------------------------------------------------------------------------
# 대표 이미지 합성
# --------------------------------------------------------------------------------------------
def blend(dst, src, ox, oy):
    """src(BGRA, 곧은 알파)를 dst 위 (ox, oy) 에 얹는다."""
    dw, dh, dd = dst
    sw, sh, sd = src
    for y in range(sh):
        ty = oy + y
        if ty < 0 or ty >= dh:
            continue
        for x in range(sw):
            tx = ox + x
            if tx < 0 or tx >= dw:
                continue
            si = (y * sw + x) * 4
            a = sd[si + 3]
            if a == 0:
                continue
            di = (ty * dw + tx) * 4
            if a == 255:
                dd[di:di + 3] = sd[si:si + 3]
            else:
                for c in range(3):
                    dd[di + c] = (sd[si + c] * a + dd[di + c] * (255 - a)) // 255


def shadow(dst, src, ox, oy, spread, strength):
    """src 의 불투명 영역 둘레에 부드러운 그림자(사각형 근사 + 모서리 둥글게)."""
    dw, dh, dd = dst
    sw, sh = src[0], src[1]
    r = min(sw, sh) // 2 if sh < 80 else spread
    for ty in range(max(0, oy - spread), min(dh, oy + sh + spread + spread // 2)):
        for tx in range(max(0, ox - spread), min(dw, ox + sw + spread)):
            # 그림자는 조금 아래로
            y = ty - spread // 3
            dx = max(ox + r - tx, 0, tx - (ox + sw - 1 - r))
            dy = max(oy + r - y, 0, y - (oy + sh - 1 - r))
            d = (dx * dx + dy * dy) ** 0.5 - r
            if d >= spread:
                continue
            k = strength * (1.0 - max(0.0, d) / spread) ** 2
            di = (ty * dw + tx) * 4
            for c in range(3):
                dd[di + c] = int(dd[di + c] * (1.0 - k))


def compose_hero(home, bar, deck):
    w, h, data = home
    out = (w, h, bytearray(data))
    # 막대 = 위 가운데(실제 화면 맨 위 자리), 덱 = 오른쪽 아래 — 대시보드의 탭 줄·첫 카드가 가려지지 않게
    bx = (w - bar[0]) // 2
    by = max(12, h // 60)
    margin = max(24, w // 40)
    dx = w - deck[0] - margin
    dy = max(by + bar[1] + margin, h - deck[1] - margin)
    shadow(out, deck, dx, dy, 32, 0.7)
    blend(out, deck, dx, dy)
    shadow(out, bar, bx, by, 14, 0.5)
    blend(out, bar, bx, by)
    return out


# --------------------------------------------------------------------------------------------
# 저장공간 시험 트리
# --------------------------------------------------------------------------------------------
def sized(path, n):
    """n 바이트 파일(끝을 늘려 만든다 — 빠르고, 끝에 정리된다)."""
    path.parent.mkdir(parents=True, exist_ok=True)
    with open(path, "wb") as fh:
        fh.write(b"pcdeck readme demo\n")
        fh.truncate(n)


def make_tree(inj):
    """폴더 스캔이 여러 분류를 보여 주게: 개발 산출물(매니페스트 옆)·오래된 작업 폴더·큰 파일."""
    work = inj / "profile" / "demo"
    hygiene.own(work)
    mib = 1 << 20
    sized(work / "web-app" / "package.json", 2048)
    sized(work / "web-app" / "node_modules" / "react-dom" / "cjs" / "react-dom.development.js", 186 * mib)
    sized(work / "web-app" / ".next" / "cache" / "webpack" / "client.pack", 74 * mib)
    sized(work / "rust-tool" / "Cargo.toml", 512)
    sized(work / "rust-tool" / "target" / "debug" / "rust-tool.exe", 212 * mib)
    sized(work / "scripts" / "pyproject.toml", 400)
    sized(work / "scripts" / "__pycache__" / "main.cpython-312.pyc", 3 * mib)
    sized(work / "old-site" / ".git" / "HEAD", 24)
    sized(work / "old-site" / "index.html", 48 * 1024)
    sized(work / "videos" / "screen-recording.mp4", 1300 * mib)  # "큰 파일(기타)" = 1 GiB 이상·30일 넘게 안 바뀜
    old = time.time() - 120 * 86400
    for p in sorted(work.rglob("*"), key=lambda x: len(x.parts), reverse=True):
        os.utime(p, (old, old))
    return work, inj / "vault"


def storage_flow(app, dash, work, vault):
    app.command("dashboard open storage", settle=1.2)
    time.sleep(3.0)
    res = dash.call("config.set", {"key": "quarantine_root", "value": str(vault)}, timeout=30)
    if "ok" not in res:
        say(f"보관함 위치 설정 실패: {res}")
    dash.ev("PC.quarantine.reload();1")
    sid = DS._scan_folder(dash, work)
    say(f"저장공간 폴더 스캔: {'완료' if sid else '실패'}")
    # 경로 입력칸은 제품 기본 상태처럼 다시 접는다(값에 시험 트리 경로)
    dash.ev("(function(){var r=document.getElementById('stor-folder-row');if(r){r.hidden=true;}return 1;})()")
    return sid is not None


# --------------------------------------------------------------------------------------------
def apply_theme(app, cmds):
    for c in cmds:
        app.command(c, settle=0.8)
    time.sleep(0.8)


def main():
    global OUT
    ap = argparse.ArgumentParser()
    ap.add_argument("--exe", default=str(REPO / "target" / "debug" / "pcdeck.exe"))
    ap.add_argument("--only", default=",".join(ALL))
    ap.add_argument("--langs", default="en,ko")
    ap.add_argument("--out", default=None, help="결과 폴더(저장소 안). 기본 assets/screenshots")
    args = ap.parse_args()
    only = [x.strip() for x in args.only.split(",") if x.strip()]
    unknown = [x for x in only if x not in ALL]
    if unknown:
        print(f"[pub] 모르는 이름: {unknown} (가능: {', '.join(ALL)})")
        return 2
    langs = [x.strip() for x in args.langs.split(",") if x.strip() in ("en", "ko")]
    if not langs:
        print("[pub] --langs 는 en·ko")
        return 2
    if args.out:
        o = (REPO / args.out).resolve()
        if not o.is_relative_to(REPO):
            print("[pub] --out 은 저장소 안이어야 한다")
            return 2
        OUT = o
    exe = pathlib.Path(args.exe)
    if not exe.is_file() or TEST_MARKER not in exe.read_bytes():
        print(f"[pub] 중단: {exe} 가 없거나 시험 표식 {TEST_MARKER.decode()} 가 없다 — "
              "`cargo build -j 1 -p pcdeck --features test-winset` 로 만든 실행 파일이 필요하다(가짜 Windows 설정 뒷단)")
        return 2
    OUT.mkdir(parents=True, exist_ok=True)
    need_home = any(x in only for x in ("home", "hero"))
    need_bar = any(x in only for x in ("bar", "hero"))
    need_deck = any(x in only for x in ("deck", "hero"))
    plan = [f"{n}-{lg}" for lg in langs for n in only]
    say(f"만들 것 {len(plan)}장: {', '.join(plan)}")
    say(f"숨김 토큰 {len(leak_tokens())}개(사용자 이름·기기 이름·사용자 폴더·\\Users\\·AppData)")

    code = 0
    app = None
    try:
        GATE.wait("앱을 띄우기 전")
        hygiene.require_free_disk(extra_gib=2.0, what="README 화면 캡처")
        run = time.strftime("%Y%m%d-%H%M%S")
        tmp = pathlib.Path(os.environ.get("TEMP", ".")) / ("pcdeck-pubshots-" + run)
        hygiene.own(tmp)
        inj = tmp / "tree"
        claude_home = tmp / "cfg-home"
        claude_home.mkdir(parents=True)
        (claude_home / "settings.json").write_text("{}\n", encoding="utf-8")
        work, vault = make_tree(inj)
        app = App(exe, "pubshots", BASE_ARGS + [f"--storage-test-tree={inj}", f"--claude-home={claude_home}"]).start()
        GATE.app = app
        app.command("set capture_exclude=0", settle=1.0)
        dash = Dash(app)
        apply_theme(app, DARK)
        if "storage" in only:
            GATE.wait("저장공간 스캔 준비")
            storage_flow(app, dash, work, vault)
        for lang in langs:
            app.command(f"set ui_language={lang}", settle=1.2)
            apply_theme(app, DARK)
            bar = deck = home = None
            if need_bar:
                bar = bar_shot(app, f"bar-{lang}")
                if bar and "bar" in only:
                    save(f"bar-{lang}", bar)
            if need_deck:
                deck = deck_shot(app, f"deck-{lang}")
                if deck and "deck" in only:
                    save(f"deck-{lang}", deck)
            for tab in TABS:
                if tab not in only and not (tab == "home" and need_home):
                    continue
                img = dash_shot(app, dash, tab, lang, "dark", f"{tab}-{lang}")
                if img is None:
                    continue
                if tab == "home":
                    home = img
                if tab in only:
                    save(f"{tab}-{lang}", img)
            if "hero" in only:
                if home and bar and deck:
                    save(f"hero-{lang}", compose_hero(home, bar, deck))
                else:
                    LOG["failed"].append(f"hero-{lang}: 재료 없음(home={bool(home)} bar={bool(bar)} deck={bool(deck)})")
            if "theme-light" in only:
                apply_theme(app, LIGHT)
                img = dash_shot(app, dash, "home", lang, "light", f"theme-light-{lang}")
                if img:
                    save(f"theme-light-{lang}", img)
                apply_theme(app, DARK)
    except Abort as e:
        say(f"중단: {e}")
        code = 3
    finally:
        if app is not None and app.proc is not None:
            try:
                app.command("theme os real", settle=0.5)
            except Exception:  # noqa: BLE001 - 끝내기 전 복원 시도, 실패해도 종료는 계속
                pass
            try:
                app.quit()
            except RuntimeError as e:
                say(str(e))
            app.cleanup()
    done = {s.split(" ")[0][:-4] for s in LOG["saved"]}
    missing = [p for p in plan if p not in done]
    say(f"저장 {len(LOG['saved'])}장: " + "; ".join(LOG["saved"]))
    if LOG["failed"]:
        say("실패: " + "; ".join(LOG["failed"]))
    if missing:
        say(f"못 만든 것 {len(missing)}장: {', '.join(missing)}")
    say("숨긴 요소: " + json.dumps(LOG["hidden"], ensure_ascii=False))
    if code == 0 and (missing or LOG["failed"]):
        code = 1
    return code


if __name__ == "__main__":
    sys.exit(main())
