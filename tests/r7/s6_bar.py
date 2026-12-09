"""R7 S6 실측 — 막대 배치: 알약 기본 그대로 · 띠(AppBar) 등록과 작업 영역 · 자기 검사 · 덱 자리 · 배율 · 모니터 고르기(없는 모니터 →
주 모니터, 두 번째 모니터가 실제로 있으면 그쪽) · 전체 화면 양보(띠) · 비정상 종료 뒤 작업 영역 · 유휴 CPU · 실제 마우스(띠 클릭·띠 아래 1~3 px).

  python -I -X utf8 tests/r7/s6_bar.py [--real-mouse] [--exe <pcdeck.exe>] [--only pill,strip,dpi,monitor,fullscreen,cpu,pillfs,mem,dash,crash,mouse]

안전 장치 (RG5, docs/dev/BUILD-TEST-HYGIENE.md):
- 앱은 **시험 모드**로만(tests/r1/winlib.App — %TEMP%\\pcdeck-r1t6\\r7s6-*, 끝나면 정리). 사용자의 실제 데이터·~/.claude 를 건드리지 않는다.
- 띠는 이 PC 의 작업 영역을 실제로 바꾼다. **시작 때 모든 모니터의 작업 영역을 적어 두고**, 단계마다 finally 에서 알약으로 되돌리고
  정상 종료한 뒤 작업 영역이 처음과 같은지 확인한다(5초 기다림). 다르면 BLOCKER 로 적고, 마지막 등록 창 핸들로 ABM_REMOVE 를 다른
  프로세스에서 한 번 보낸다(같은 PC 실측: 다른 프로세스의 ABM_REMOVE 가 자리를 돌려준다). 표시 설정(해상도·배율·작업 표시줄)은 바꾸지 않는다 —
  배율은 시험 명령 `dpi` 주입, 모니터 변화는 `display` 주입만.
- 전체 화면 창(tk)·실제 마우스는 사용자가 20초 넘게 입력이 없을 때만. 끝내기는 quit 명령으로만(강제 종료 없음).
- 증거(PNG·결과 JSON)는 %TEMP%\\pcdeck-r7s6-evidence-<시각>\\ (저장소 밖). 지우지 않는다(확인 뒤 사람이 정리).
"""

import argparse
import ctypes
import ctypes.wintypes as wt
import datetime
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
from tests.r1 import winlib  # noqa: E402
from tests.r1.winlib import App  # noqa: E402
from tests.r7 import s0_panel as s0  # noqa: E402

winlib.setup_utf8()
winlib.set_dpi_aware()
u32 = ctypes.windll.user32

FAKE = ["--fake-data=normal", "--no-hotkeys", "--test-harness"]
RESULTS = {"checks": [], "notes": []}
EVID = None
ORIG = None
LAST_HWND = {"v": None}


def check(ok, name, detail=""):
    RESULTS["checks"].append({"name": name, "ok": bool(ok), "detail": str(detail)[:700]})
    print(("PASS " if ok else "FAIL ") + name + ((" :: " + str(detail)[:400]) if detail else ""), flush=True)
    return bool(ok)


def note(text):
    RESULTS["notes"].append(text)
    print("NOTE " + text, flush=True)


# ------------------------------------------------------------------ 모니터 (읽기만)

class MONITORINFOEXW(ctypes.Structure):
    _fields_ = [("cbSize", wt.DWORD), ("rcMonitor", wt.RECT), ("rcWork", wt.RECT), ("dwFlags", wt.DWORD), ("szDevice", wt.WCHAR * 32)]


def monitors():
    out = []
    proc_t = ctypes.WINFUNCTYPE(wt.BOOL, wt.HMONITOR, wt.HDC, ctypes.POINTER(wt.RECT), wt.LPARAM)

    def cb(h, hdc, rc, lp):
        mi = MONITORINFOEXW()
        mi.cbSize = ctypes.sizeof(mi)
        u32.GetMonitorInfoW(h, ctypes.byref(mi))
        dx, dy = ctypes.c_uint(), ctypes.c_uint()
        ctypes.windll.shcore.GetDpiForMonitor(h, 0, ctypes.byref(dx), ctypes.byref(dy))
        r, w = mi.rcMonitor, mi.rcWork
        out.append({"device": mi.szDevice, "rect": (r.left, r.top, r.right, r.bottom), "work": (w.left, w.top, w.right, w.bottom),
                    "primary": bool(mi.dwFlags & 1), "dpi": dx.value or 96})
        return True
    u32.EnumDisplayMonitors(None, None, proc_t(cb), 0)
    return out


def works():
    return {m["device"]: m["work"] for m in monitors()}


def primary():
    return next(m for m in monitors() if m["primary"])


def px(dpi, dip):
    return int(dip * dpi / 96 + 0.5)


class APPBARDATA(ctypes.Structure):
    _fields_ = [("cbSize", wt.DWORD), ("hWnd", wt.HWND), ("uCallbackMessage", wt.UINT), ("uEdge", wt.UINT), ("rc", wt.RECT), ("lParam", wt.LPARAM)]


def emergency_remove(hwnd):
    """복구 수단(BLOCKER 일 때만): 다른 프로세스에서 그 창 핸들로 ABM_REMOVE."""
    d = APPBARDATA()
    d.cbSize = ctypes.sizeof(d)
    d.hWnd = wt.HWND(hwnd)
    ctypes.windll.shell32.SHAppBarMessage.argtypes = [wt.DWORD, ctypes.POINTER(APPBARDATA)]
    return ctypes.windll.shell32.SHAppBarMessage(1, ctypes.byref(d))


def restore_check(tag, timeout=5.0):
    t0 = time.monotonic()
    while time.monotonic() - t0 < timeout:
        if works() == ORIG:
            break
        time.sleep(0.25)
    now = works()
    ok = check(now == ORIG, f"[{tag}] 끝난 뒤 작업 영역 = 시작 때와 같음", {"now": now, "orig": ORIG})
    if not ok:
        note(f"BLOCKER [{tag}] 작업 영역이 돌아오지 않음 — 마지막 등록 창 {LAST_HWND['v']} 로 ABM_REMOVE 시도")
        if LAST_HWND["v"]:
            emergency_remove(LAST_HWND["v"])
            time.sleep(1.5)
            check(works() == ORIG, f"[{tag}] 복구(ABM_REMOVE) 뒤 작업 영역 = 시작 때", works())
    return ok


# ------------------------------------------------------------------ 앱

def start(name, extra=()):
    app = App(EXE, name, [*FAKE, *extra]).start()
    winlib_wait = time.monotonic()
    while time.monotonic() - winlib_wait < 10 and "bar-verify" not in app.events_text():
        time.sleep(0.2)
    return app


RECT_RE = r"\((-?\d+),(-?\d+)\)-\((-?\d+),(-?\d+)\)"


def bar_line(app):
    return app.dump().get("bar", "")


def rect_of(line, key):
    m = re.search(re.escape(key) + "=" + RECT_RE, line or "")
    return tuple(int(v) for v in m.groups()) if m else None


def field(line, key):
    m = re.search(r"(?:^| )" + re.escape(key) + r"=(\S+)", line or "")
    return m.group(1) if m else None


def placement_hwnd(app):
    for ln in reversed(app.events_lines()):
        m = re.search(r"bar-placement .*hwnd=(\d+)", ln)
        if m:
            return int(m.group(1))
    return None


def set_and_wait(app, key, value, expect_outcome="Applied", timeout=8):
    n = len(app.events_lines())
    app.command(f"set {key}={value}", settle=0.5)
    ln = app.wait_event(f"setting-ack key={key} ", timeout=timeout, since=n)
    if key == "bar_shape" and value == "strip":
        LAST_HWND["v"] = placement_hwnd(app)
    ok = ln is not None and f"outcome={expect_outcome}" in ln
    return ok, ln


def wait_check(app, n, needle, timeout=6):
    return app.wait_event(needle, timeout=timeout, since=n)


def evid_png(name, rect, round_px=0):
    """우리 창 하나의 사각형만 복사한다(다른 창·바탕 화면이 섞이지 않게). 덱은 둥근 모서리 밖을 검게."""
    l, t, r, b = rect
    img = winlib.capture_rect(l, t, r, b)
    if img is None:
        return None
    if round_px:
        img = s0.mask_outside_round(img, round_px)
    w, h, data = img
    p = EVID / name
    s0.write_png(p, w, h, data)
    return str(p)


def ensure_pinned(app):
    if field(app.dump().get("panel", ""), "pinned") == "false":
        app.command("panel pin", settle=0.6)


def safe_quit(app, tag):
    try:
        app.command("set bar_shape=pill", settle=1.0)
        app.command("set bar_monitor=primary", settle=1.0)
    except Exception as e:  # noqa: BLE001
        note(f"[{tag}] 알약으로 되돌리기 명령 실패: {e}")
    return quiet_quit(app, tag)


def quiet_quit(app, tag):
    """정상 종료 + 홈 정리 — 예외를 밖으로 내지 않는다(뒤따르는 작업 영역 확인·복구가 반드시 돌게)."""
    code = None
    try:
        code = app.quit()
    except Exception as e:  # noqa: BLE001
        note(f"[{tag}] 정상 종료 실패(강제 종료 안 함): {e}")
    try:
        app.cleanup()
    except Exception as e:  # noqa: BLE001
        note(f"[{tag}] 시험 홈 정리 실패: {e}")
    return code


# ------------------------------------------------------------------ 단계

def phase_pill():
    """알약 기본: 사각형 = 지금 주 모니터 가운데 360×28 DIP, 둥근 영역, 작업 영역 그대로, AppBar 아님."""
    app = start("r7s6-pill")
    try:
        p = primary()
        d = bar_line(app)
        l, t, r, b = p["rect"]
        dpi = int(field(d, "dpi_state") or p["dpi"])
        w, h = px(dpi, 360), px(dpi, 28)
        exp = (l + ((r - l) - w) // 2, t, l + ((r - l) - w) // 2 + w, t + h)
        check(rect_of(d, "rect") == exp and rect_of(d, "expected") == exp, f"알약 기본 사각형 = 주 모니터 가운데 {w}×{h}", (rect_of(d, "rect"), exp))
        check(field(d, "shape") == "pill" and field(d, "appbar_registered") == "false" and field(d, "rgn_type") == "3",
              "알약: shape=pill · AppBar 아님 · 둥근 영역", d[:300])
        check(works() == ORIG, "알약: 작업 영역 그대로(공간 예약 없음)", works())
        check(rect_of(d, "anchor") == exp, "알약: 덱 기준 자리 = 알약", rect_of(d, "anchor"))
    finally:
        RESULTS["pill_exit"] = safe_quit(app, "pill")
        restore_check("pill")


def strip_expect(p, dpi):
    h = px(dpi, 28)
    l, t, r, _ = p["rect"]
    top = p["work"][1] if ORIG[p["device"]][1] > t else t  # 작업 표시줄이 위에 있으면 시스템이 띠를 그 아래로 내린다
    return (l, top, r, top + h), h


def phase_strip_dpi_fullscreen(do_dpi, do_fs):
    app = start("r7s6-strip")
    try:
        app.command("set capture_exclude=0", settle=0.8)  # 증거 캡처용(시험 홈만)
        p = primary()
        dpi = p["dpi"]
        n = len(app.events_lines())
        ok, ln = set_and_wait(app, "bar_shape", "strip")
        check(ok, "띠 저장 → ack bar_shape=strip outcome=Applied", ln)
        d = bar_line(app)
        exp, h = strip_expect(p, dpi)
        check(field(d, "shape") == "strip" and field(d, "appbar_registered") == "true", "띠: shape=strip · AppBar 등록", d[:400])
        check(rect_of(d, "rect") == exp, f"띠 사각형 = 주 모니터 맨 위 전체 폭 × {h}", (rect_of(d, "rect"), exp))
        check(field(d, "rgn_type") == "0", "띠: 창 영역 없음(창 = 보이는 띠 전체)", field(d, "rgn_type"))
        wk = works()
        pw = wk[p["device"]]
        ow = ORIG[p["device"]]
        check(pw == (ow[0], exp[3], ow[2], ow[3]), f"띠 등록 뒤 주 모니터 작업 영역 위쪽 = 띠 아래({exp[3]})", (pw, ow))
        check(all(wk[k] == v for k, v in ORIG.items() if k != p["device"]), "다른 모니터 작업 영역 그대로", wk)
        sc = wait_check(app, n, "self-check reason=after_layout", timeout=6)
        check(sc is not None and "verdict=Pass" in sc, "모양 바뀐 직후 자기 검사 통과", sc)
        n = len(app.events_lines())
        app.command("selfcheck", settle=0.8)
        sc = wait_check(app, n, "self-check reason=command")
        check(sc is not None and "verdict=Pass" in sc and "corner" not in sc, "띠 자기 검사(띠 아래·옆·위 1 px) 통과", sc)
        anchor = rect_of(d, "anchor")
        check(anchor is not None and anchor[2] - anchor[0] == px(dpi, 360) and (anchor[0] + anchor[2]) // 2 == (exp[0] + exp[2]) // 2,
              "띠: 덱 기준 자리 = 띠 가운데 360 DIP", anchor)
        RESULTS["png_strip"] = evid_png(f"strip-dpi{dpi}.png", exp)
        # 덱: 띠 바로 아래(4 DIP), 띠와 안 겹침, 작업 영역 안
        n = len(app.events_lines())
        app.command("panel open", settle=0.8)
        ensure_pinned(app)  # 포인터가 밖이어도 닫히지 않게(캡처용)
        pc = wait_check(app, n, "panel-created")
        pr = rect_of(pc or "", "rect")
        check(pr is not None and pr[1] == exp[3] + px(dpi, 4) and pr[1] >= exp[3], "덱 = 띠 바로 아래(4 DIP 간격) · 띠와 안 겹침", (pr, exp))
        wk = works()[p["device"]]
        check(pr is not None and pr[0] >= wk[0] and pr[2] <= wk[2], "덱 좌우 = 작업 영역 안", (pr, wk))
        time.sleep(1.6)  # 열림 움직임 끝
        if pr and app.window("pcdeck-panel"):
            RESULTS["png_deck_under_strip"] = evid_png(f"deck-under-strip-dpi{dpi}.png", pr, round_px=px(dpi, 16))
        # 세 묶음: 타이머(오른쪽)·다음 일정(오른쪽)·곡 제목(가운데)을 채운다 — 시험 시계·가짜 음악·덱 [25분]
        from tests.r2.common import ModeReq
        app.command("clock set 2026-11-19 09:52:00", settle=0.6)
        ModeReq(app)("modes.save", {"preset": {"name": "시험 예약", "kind": "custom", "auto_apply": False,
                                               "triggers": [{"type": "schedule", "param": "days=4;at=10:00;before=10"}]}})
        app.command("media fake playing", settle=1.0)
        app.command("click panel 25분", settle=1.0)
        app.command("panel close", settle=1.2)
        d = bar_line(app)
        spans = re.findall(r"([LCR])\d+:(-?\d+)-(-?\d+)", field(d, "spans") or "")
        groups = {g for g, _, _ in spans}
        pad = px(dpi, 12)
        rights = [int(b_) for g, _, b_ in spans if g == "R"]
        cents = [(int(a_), int(b_)) for g, a_, b_ in spans if g == "C"]
        lefts = [int(a_) for g, a_, _ in spans if g == "L"]
        check(groups == {"L", "C", "R"} and min(lefts) == exp[0] + pad and max(rights) == exp[2] - pad,
              "띠 세 묶음: 왼쪽은 왼쪽 여백에서, 오른쪽은 오른쪽 여백까지", spans)
        if cents:
            c0, c1 = cents[0][0], cents[-1][1]
            check(abs((c0 + c1) // 2 - (exp[0] + exp[2]) // 2) <= 2, "곡 제목 칩은 띠 가운데", (c0, c1))
        check("extras_drawn=(true, true)" in d, "곡·일정 칩이 띠에 그려짐(알약이면 자리가 모자라 빠지는 조합)", re.search(r"extras_drawn=\([^)]*\)", d))
        RESULTS["png_strip_chips"] = evid_png(f"strip-chips-dpi{dpi}.png", exp)
        app.command("media fake none", settle=0.5)
        # ABN_POSCHANGED 고리 없음: 등록 뒤 ABN 처리 줄 수(같은 자리면 "unchanged" 로 끝)
        pos_lines = [x for x in app.events_lines() if "ABN_POSCHANGED" in x]
        moved = [x for x in pos_lines if "moved" in x]
        RESULTS["abn_poschanged_lines"] = len(pos_lines)
        check(len(pos_lines) < 20 and len(moved) <= 2, f"ABN_POSCHANGED 주고받기 고리 없음(줄 {len(pos_lines)}, 옮김 {len(moved)})", pos_lines[-3:])

        if do_dpi:
            for fake in (120, 144):
                n = len(app.events_lines())
                app.command(f"dpi {fake}", settle=1.5)
                wait_check(app, n, "bar-verify stage=settle", timeout=4)
                dd = bar_line(app)
                e2, h2 = strip_expect(p, fake)
                ok_rect = rect_of(dd, "rect") == e2
                ok_work = works()[p["device"]][1] == e2[3]
                check(ok_rect and ok_work, f"배율 {fake} 주입: 띠 높이 {h2} · 작업 영역 위쪽 {e2[3]}", (rect_of(dd, "rect"), works()[p["device"]]))
                if fake == 144:
                    RESULTS["png_strip_144"] = evid_png("strip-dpi144.png", e2)
            n = len(app.events_lines())
            app.command(f"dpi {dpi}", settle=1.5)
            wait_check(app, n, "bar-verify stage=settle", timeout=4)
            check(rect_of(bar_line(app), "rect") == exp and works()[p["device"]][1] == exp[3], f"배율 {dpi} 로 돌아오면 처음과 같음",
                  works()[p["device"]])
            n = len(app.events_lines())
            app.command("display", settle=1.5)
            check(rect_of(bar_line(app), "rect") == exp, "모니터 변경(WM_DISPLAYCHANGE 주입) 뒤 띠 그대로", rect_of(bar_line(app), "rect"))

        if do_fs:
            fullscreen_strip(app, p, exp)
        # 사용자가 막대를 숨기면(트레이·단축키와 같은 길) 등록을 풀어 빈 띠 자리를 남기지 않고, 다시 보이면 다시 예약
        app.command("bar hide", settle=1.2)
        hid = works()
        app.command("bar show", settle=1.5)
        shown = works()
        check(hid == ORIG and shown[p["device"]][1] == exp[3] and field(bar_line(app), "appbar_registered") == "true",
              "띠: 숨기면 등록 풀림(작업 영역 원래대로) → 보이면 다시 예약", (hid, shown))
        # 알약으로: 등록 풀림 + 작업 영역 원래대로(종료 전)
        ok, ln = set_and_wait(app, "bar_shape", "pill")
        d = bar_line(app)
        check(ok and field(d, "shape") == "pill" and field(d, "appbar_registered") == "false", "알약으로 되돌림 → 등록 풀림", ln)
        t0 = time.monotonic()
        while time.monotonic() - t0 < 3 and works() != ORIG:
            time.sleep(0.2)
        check(works() == ORIG, "알약으로 되돌린 직후(종료 전) 작업 영역 = 처음", works())
        # 다시 띠로 한 뒤 종료 경로(quit)도 푸는지
        set_and_wait(app, "bar_shape", "strip")
        check(works()[p["device"]][1] == exp[3], "다시 띠 → 다시 예약", works())
    finally:
        RESULTS["strip_exit"] = quiet_quit(app, "strip")  # 띠인 채 종료 — quit 경로의 ABM_REMOVE 를 본다
        restore_check("strip quit 경로")


def fullscreen_strip(app, p, exp):
    import tkinter as tk
    def state():
        d = app.dump()
        w = app.window("pcdeck-bar")
        return {"visible": bool(w and w["visible"]), "hide": field(d.get("state", ""), "hide"), "abn": field(d.get("bar", ""), "abn_fullscreen")}

    root = tk.Tk()
    root.withdraw()  # 보이지 않는 보통 창(초점을 가져가지 않음) — 전경 대신 보게 할 "전체 화면이 아닌 같은 모니터 창"
    root.geometry("300x200+100+100")
    root.update()
    plain = u32.GetAncestor(root.winfo_id(), 2)
    try:
        app.command(f"fgoverride {plain}", settle=1.5)
        base = state()
        check(base["visible"], "전경 = 같은 모니터의 보통 창 → 띠 보임", base)
        # (a) 셸 알림 처리 길(주입): 열림 → 숨김, 3초 이어지면 래치 풀림(탈출구)
        n = len(app.events_lines())
        app.command("appbar fullscreen on", settle=0.9)
        s1 = state()
        check(not s1["visible"] and s1["abn"] == "true", "[주입] ABN_FULLSCREENAPP 열림 → 띠 숨김", s1)
        cleared = wait_check(app, n, "appbar-fullscreen-cleared reason=not_fullscreen_foreground", timeout=7)
        time.sleep(1.2)
        s2 = state()
        check(cleared is not None and s2["visible"], "[주입] 끝남 알림이 없어도 보통 창이 3초 이어지면 풀림(래치 탈출구)", (cleared, s2))
        # (b) 열림 → 닫힘 알림 → 바로 보임
        app.command("appbar fullscreen on", settle=0.9)
        s3 = state()
        app.command("appbar fullscreen off", settle=1.0)
        s4 = state()
        check(not s3["visible"] and s4["visible"] and s4["abn"] == "false", "[주입] 열림 → 숨김, 닫힘 → 바로 보임", (s3, s4))
        # (c) 트레이 "막대 보이기" 가 알림 상태를 버린다
        app.command("appbar fullscreen on", settle=0.9)
        app.command("bar show", settle=1.2)
        s5 = state()
        check(s5["visible"] and s5["abn"] == "false", "[주입] 트레이 '막대 보이기' → 알림 상태 버림·보임", s5)
        app.command("fgoverride off", settle=0.5)
    finally:
        root.destroy()
    # (d) 진짜 전체 화면 창(전경) — 사용자가 PC 를 쓰지 않을 때만
    ok_idle, _, idle = winlib.wait_user_idle(20, 60, poll_s=5)
    if not ok_idle:
        note(f"전체 화면 실제 창 단계 미실행 — 사용자 입력 중(유휴 {idle:.0f}초)")
        return
    prev = winlib.foreground_hwnd()
    l, t, r, b = p["rect"]
    root = tk.Tk()
    root.overrideredirect(True)
    root.geometry(f"{r - l}x{b - t}+{l}+{t}")
    root.configure(bg="#102030")
    root.update()
    hw = u32.GetAncestor(root.winfo_id(), 2)
    n = len(app.events_lines())
    try:
        got = False
        for attempt in ("plain", "alt"):
            if attempt == "alt":
                u32.keybd_event(0x12, 0, 0, 0)
                u32.keybd_event(0x12, 0, 2, 0)
            u32.SetForegroundWindow(hw)
            root.update()
            time.sleep(0.4)
            if winlib.foreground_hwnd() == hw:
                got = True
                break
        for _ in range(6):
            root.update()
            time.sleep(0.5)
        s = state()
        real_abn = [x for x in app.events_lines()[n:] if "appbar ABN_FULLSCREENAPP opening=true" in x and "inject" not in x]
        RESULTS["real_abn_open_seen"] = bool(real_abn)
        check(got and not s["visible"], "[실제] 전체 화면 창이 전경 → 띠 숨김", (got, s))
        note(f"[실제] 셸의 ABN_FULLSCREENAPP 열림 수신 = {bool(real_abn)} (숨김 근거: {field(app.dump().get('state', ''), 'fullscreen_last')})")
    finally:
        root.destroy()
        if prev:
            u32.SetForegroundWindow(prev)
    time.sleep(3.5)
    s = state()
    real_close = [x for x in app.events_lines()[n:] if "appbar ABN_FULLSCREENAPP opening=false" in x]
    RESULTS["real_abn_close_seen"] = bool(real_close)
    check(s["visible"], "[실제] 전체 화면 창을 닫으면 띠 다시 보임", s)
    check(works()[p["device"]][1] == exp[3], "[실제] 양보하는 동안·뒤에도 띠 등록 유지(작업 영역 예약 그대로)", works())


def phase_monitor():
    app = start("r7s6-monitor")
    try:
        app.command("set capture_exclude=0", settle=0.8)
        p = primary()
        # 없는 모니터 → 주 모니터, 값은 그대로(ack 불일치 = 적용 대기)
        ok, ln = set_and_wait(app, "bar_monitor", r"\\.\DISPLAY9", expect_outcome="Mismatch")
        d = bar_line(app)
        check(ok and field(d, "monitor") == p["device"] and field(d, "fell_back") == "true", "없는 모니터(DISPLAY9) → 주 모니터에 놓음, ack = 불일치(적용 대기)", (ln, d[:300]))
        check(field(d, "monitor_wanted") == r"\\.\DISPLAY9", "설정 값은 그대로(돌아오면 그리로)", field(d, "monitor_wanted"))
        ok, ln = set_and_wait(app, "bar_shape", "strip")
        d = bar_line(app)
        exp, _ = strip_expect(p, p["dpi"])
        check(ok and rect_of(d, "rect") == exp, "없는 모니터 + 띠 → 주 모니터 맨 위 띠", rect_of(d, "rect"))
        n = len(app.events_lines())
        app.command("display", settle=1.5)
        check(field(bar_line(app), "fell_back") == "true", "모니터 변경 주입 뒤에도 주 모니터(여전히 없음)", "")
        others = [m for m in monitors() if not m["primary"]]
        if others:
            m2 = others[0]
            ok, ln = set_and_wait(app, "bar_monitor", m2["device"])
            d = bar_line(app)
            e2, _ = strip_expect(m2, m2["dpi"])
            check(ok and rect_of(d, "rect") == e2 and field(d, "fell_back") == "false", f"두 번째 모니터({m2['device']})에 띠", (ln, rect_of(d, "rect"), e2))
            wk = works()
            check(wk[m2["device"]][1] == e2[3] and wk[p["device"]] == ORIG[p["device"]], "두 번째 모니터만 예약, 주 모니터 작업 영역 원래대로", wk)
            n = len(app.events_lines())
            app.command("panel open", settle=0.8)
            ensure_pinned(app)
            pr = rect_of(wait_check(app, n, "panel-created") or "", "rect")
            check(pr is not None and m2["rect"][0] <= pr[0] and pr[2] <= m2["rect"][2] and pr[1] == e2[3] + px(m2["dpi"], 4),
                  "덱 = 두 번째 모니터의 띠 아래·그 모니터 작업 영역 안", (pr, m2))
            time.sleep(1.6)
            RESULTS["png_strip_monitor2"] = evid_png("strip-monitor2.png", e2)
            app.command("panel close", settle=0.8)
            set_and_wait(app, "bar_shape", "pill")
            d = bar_line(app)
            l, t, r, _ = m2["rect"]
            w = px(m2["dpi"], 360)
            check(rect_of(d, "rect") is not None and rect_of(d, "rect")[0] == l + ((r - l) - w) // 2 and works() == ORIG,
                  "두 번째 모니터에 알약(가운데) · 예약 없음", rect_of(d, "rect"))
        else:
            note("두 번째 모니터가 지금 연결되어 있지 않아 '다른 모니터에 놓기' 실기는 미실행 — 없는 모니터 → 주 모니터 대체만 확인")
        ok, ln = set_and_wait(app, "bar_monitor", "primary")
        check(ok and field(bar_line(app), "fell_back") == "false", "primary 로 되돌림 → ack 적용", ln)
        app.command("monitors", settle=0.6)
        RESULTS["monitors_line"] = next((x for x in reversed(app.events_lines()) if "monitors list=" in x), "")
    finally:
        RESULTS["monitor_exit"] = safe_quit(app, "monitor")
        restore_check("monitor")


def phase_cpu():
    """유휴 CPU: 같은 실행에서 알약 20초, 띠 20초 (폴링 없음 — 띠는 메시지로만 움직인다)."""
    app = start("r7s6-cpu")
    try:
        time.sleep(8)
        pill = s0.cpu_window(app.pid, 20)
        set_and_wait(app, "bar_shape", "strip")
        time.sleep(5)
        strip = s0.cpu_window(app.pid, 20)
        RESULTS["cpu"] = {"pill": pill, "strip": strip}
        check(strip["one_core_pct"] <= max(0.5, pill["one_core_pct"] * 2 + 0.2), "유휴 CPU 띠 ≈ 알약(늘지 않음)", RESULTS["cpu"])
        pos = sum(1 for x in app.events_lines() if "ABN_POSCHANGED" in x)
        check(pos < 10, f"띠 유휴 중 ABN_POSCHANGED 처리 줄 {pos}개(고리 없음)", pos)
    finally:
        RESULTS["cpu_exit"] = safe_quit(app, "cpu")
        restore_check("cpu")


def phase_pillfs():
    """알약 전체 화면 양보(바뀐 check_fullscreen — 막대 모니터 기준·abn_step 통과)를 초점 없이 확인: 보이지 않는 모니터 크기 창(만들기만,
    보이지 않음 — 초점을 가져가지 않는다)을 `fgoverride` 로 전경 대신 보게 한다(ac_ui fullscreen (a) 와 같은 길). 진짜 전경 길은 ac_ui."""
    app = start("r7s6-pillfs")
    u32.CreateWindowExW.restype = wt.HWND
    u32.CreateWindowExW.argtypes = [wt.DWORD, wt.LPCWSTR, wt.LPCWSTR, wt.DWORD, ctypes.c_int, ctypes.c_int, ctypes.c_int, ctypes.c_int,
                                    wt.HWND, wt.HMENU, wt.HINSTANCE, wt.LPVOID]
    p = primary()
    l, t, r, b = p["rect"]
    big = u32.CreateWindowExW(0, "STATIC", "s6-fs", 0x80000000, l, t, r - l, b - t, None, None, None, None)  # WS_POPUP, 보이지 않음
    small = u32.CreateWindowExW(0, "STATIC", "s6-small", 0x80000000, l + 100, t + 100, 400, 300, None, None, None, None)
    try:
        def vis():
            w = app.window("pcdeck-bar")
            return bool(w and w["visible"])
        app.command(f"fgoverride {int(small)}", settle=2.0)
        a = vis()
        app.command(f"fgoverride {int(big)}", settle=2.5)
        b_ = vis()
        last = field(app.dump().get("state", ""), "fullscreen_last")
        app.command(f"fgoverride {int(small)}", settle=2.5)
        c = vis()
        check(a and not b_ and c, "알약: 막대 모니터를 덮는 창 → 숨김, 보통 창 → 다시 보임(fgoverride 길)", (a, b_, c, last))
        app.command("fgoverride off", settle=0.5)
    finally:
        u32.DestroyWindow(big)
        u32.DestroyWindow(small)
        RESULTS["pillfs_exit"] = safe_quit(app, "pillfs")
        restore_check("pillfs")


def phase_mem():
    """상주 메모리(memmeter 30초, Private WS) — 같은 실행에서 알약 → 띠."""
    app = start("r7s6-mem")
    try:
        time.sleep(5)
        pill = s0.memmeter(app, "s6-pill", 30, EVID)
        set_and_wait(app, "bar_shape", "strip")
        time.sleep(3)
        strip = s0.memmeter(app, "s6-strip", 30, EVID)
        RESULTS["mem"] = {"pill": pill, "strip": strip}
        ok = bool(pill and strip and pill["private_ws_mib"] is not None and strip["private_ws_mib"] is not None
                  and strip["private_ws_mib"] <= pill["private_ws_mib"] + 1.0 and strip["private_ws_mib"] < 100)
        check(ok, "상주 메모리 띠 ≈ 알약(+1 MiB 이내, 상한 100 MiB)", RESULTS["mem"])
    finally:
        RESULTS["mem_exit"] = safe_quit(app, "mem")
        restore_check("mem")


def phase_dash():
    """실제 대시보드 설정 탭: [띠] 라디오 → "적용됨" + 작업 영역 예약, [알약] → 원래대로. 모니터 목록 명령(bar.monitors)은 본체에 아직 없어
    "목록을 읽지 못했습니다" 가 보이고, 5초 갱신마다 다시 묻지 않는다. 대시보드는 열 때 초점을 가져가므로 사용자가 쉬고 있을 때만."""
    from tests.r1.ac_ui import dash_eval
    ok_idle, _, idle = winlib.wait_user_idle(20, 120, poll_s=5)
    if not ok_idle:
        note(f"대시보드 단계 미실행 — 사용자 입력 중(유휴 {idle:.0f}초)")
        return
    app = start("r7s6-dash")
    p = primary()
    exp, _ = strip_expect(p, p["dpi"])
    try:
        n = len(app.events_lines())
        app.command("dashboard open settings", settle=0.5)
        app.wait_event("dashboard-open generation", timeout=20, since=n)
        time.sleep(3)
        js_state = ("JSON.stringify({st: document.getElementById('st-bar_shape').textContent, pill: document.getElementById('in-bar_shape-pill').checked, "
                    "strip: document.getElementById('in-bar_shape-strip').checked, note: document.getElementById('bar-monitor-note').textContent, "
                    "opts: Array.from(document.getElementById('in-bar_monitor').options).map(function(o){return o.textContent;})})")
        s0_ = dash_eval(app, js_state)
        # bar.monitors 가 다리 전용 명령으로 연결된 뒤(CTO 2026-11-19): 목록 = "주 모니터" + 실제 디스플레이 항목, 실패 안내 없음
        opts = (s0_ or {}).get("opts") or [] if isinstance(s0_, dict) else []
        check(isinstance(s0_, dict) and s0_.get("pill") and not s0_.get("strip") and len(opts) >= 2 and "주 모니터" in opts[0]
              and any(o.startswith("디스플레이 ") for o in opts) and not s0_.get("note", "").startswith("모니터 목록을 읽지 못했습니다"),
              "[대시보드] 처음: 알약 골라짐 · 모니터 목록 = 주 모니터 + 디스플레이 항목(bar.monitors), 실패 안내 없음", s0_)
        dash_eval(app, "document.getElementById('in-bar_shape-strip').click() || 'clicked'")
        t0 = time.monotonic()
        st = {}
        while time.monotonic() - t0 < 8:
            st = dash_eval(app, js_state) or {}
            if isinstance(st, dict) and str(st.get("st", "")).startswith("적용됨"):
                break
            time.sleep(0.5)
        check(isinstance(st, dict) and str(st.get("st", "")).startswith("적용됨") and works()[p["device"]][1] == exp[3],
              "[대시보드] [띠] 클릭 → '적용됨' + 작업 영역 예약", (st, works()))
        time.sleep(6)  # 5초 갱신 한 번 이상
        asked = sum(1 for x in app.events_lines() if "bar.monitors" in x)
        RESULTS["dash_bar_monitors_lines"] = asked
        dash_eval(app, "document.getElementById('in-bar_shape-pill').click() || 'clicked'")
        t0 = time.monotonic()
        while time.monotonic() - t0 < 8 and works() != ORIG:
            time.sleep(0.5)
        st = dash_eval(app, js_state) or {}
        check(works() == ORIG and isinstance(st, dict) and st.get("pill"), "[대시보드] [알약] 클릭 → 등록 풀림·작업 영역 원래대로", (st, works()))
        app.command("dashboard close", settle=1.5)
    finally:
        RESULTS["dash_exit"] = safe_quit(app, "dash")
        restore_check("dash")


def phase_crash():
    """띠인 채 비정상 종료(`--test-crash` = ABM_REMOVE 없이 process::exit) 뒤 작업 영역이 돌아오는가 — 문서에 없는 동작의 실측."""
    app0 = App(EXE, "r7s6-crash", FAKE).start()
    home, env = app0.home, app0.env
    try:
        ok, _ = set_and_wait(app0, "bar_shape", "strip")
        check(ok, "비정상 종료 시험 준비: 띠 저장", "")
    finally:
        try:
            app0.quit()
        except Exception as e:  # noqa: BLE001
            note(f"[crash 준비] 정상 종료 실패: {e}")
    restore_check("crash 준비 정상 종료")
    p = primary()
    exp, _ = strip_expect(p, p["dpi"])
    proc = subprocess.Popen([EXE, "--test-mode", *FAKE, "--test-crash"], env=env, cwd=str(home), stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL)
    seen_reserved = False
    t0 = time.monotonic()
    while proc.poll() is None and time.monotonic() - t0 < 20:
        if works()[p["device"]][1] == exp[3]:
            seen_reserved = True
        time.sleep(0.05)
    code = proc.poll()
    LAST_HWND["v"] = placement_hwnd(app0) or LAST_HWND["v"]
    t_exit = time.monotonic()
    while time.monotonic() - t_exit < 10 and works() != ORIG:
        time.sleep(0.1)
    back = round(time.monotonic() - t_exit, 2)
    RESULTS["crash"] = {"exit_code": code, "reserved_before_exit": seen_reserved, "restored_after_s": back}
    check(code == 86 and seen_reserved, "띠로 시작해 예약한 뒤 ABM_REMOVE 없이 끝남(종료 코드 86)", RESULTS["crash"])
    restore_check("비정상 종료 뒤(탐색기가 치우는가)", timeout=1.0)
    note(f"비정상 종료 뒤 작업 영역 복구까지 {back}초 (Windows 동작 실측 — 문서에 없음)")
    app0.cleanup()


def phase_mouse():
    from tests.harness import winmouse
    ok_idle, _, idle = winlib.wait_user_idle(20, 180, poll_s=5)
    if not ok_idle:
        note(f"실제 마우스 미실행 — 사용자 입력 중(유휴 {idle:.0f}초)")
        return
    others = [w for w in winmouse.find_windows("pcdeck 막대")]
    if others:
        note(f"다른 pcdeck 막대 창 {len(others)}개가 화면에 있음 — 실제 마우스 미실행(겹침 방지)")
        return
    app = start("r7s6-mouse")
    vs = winmouse.virtual_screen()
    original = winmouse.cursor_pos()
    try:
        set_and_wait(app, "bar_shape", "strip")
        d = bar_line(app)
        bar = app.window("pcdeck-bar")
        rect = rect_of(d, "rect")
        spans = re.findall(r"([LCR])\d+:(-?\d+)-(-?\d+)", field(d, "spans") or "")
        cy = (rect[1] + rect[3]) // 2
        pts = []
        lefts = [s for s in spans if s[0] == "L"]
        rights = [s for s in spans if s[0] == "R"]
        if lefts:
            pts.append(("왼쪽 묶음 첫 조각(메모리)", (int(lefts[0][1]) + int(lefts[0][2])) // 2))
        pts.append(("띠 가운데(빈 곳·곡 자리)", (rect[0] + rect[2]) // 2))
        pts.append(("띠 오른쪽 끝 빈 곳", rect[2] - 6) if not rights else ("오른쪽 묶음 마지막 조각", (int(rights[-1][1]) + int(rights[-1][2])) // 2))
        pts.append(("띠 왼쪽 끝 빈 곳", rect[0] + 3))
        fg_before = winlib.foreground_hwnd()
        print("!! 마우스가 움직입니다 - 3초 뒤 시작 (PC 를 만지지 마세요)", flush=True)
        time.sleep(3)
        clicks = app.home / "clicks.log"
        for name, x in pts:
            top = winlib.window_at(x, cy)
            if not top or top["hwnd"] != bar["hwnd"]:
                note(f"{name} 미실행 — 맨 위 창이 띠가 아님({top and top['cls']})")
                continue
            before = len(clicks.read_text(encoding="utf-8").splitlines()) if clicks.exists() else 0
            n = len(app.events_lines())
            winmouse.move_exact(x, cy, vs)
            time.sleep(0.12)
            winmouse.click_left()
            time.sleep(0.9)
            after = len(clicks.read_text(encoding="utf-8").splitlines()) if clicks.exists() else 0
            opened = app.wait_event("panel-created", timeout=3, since=n) or app.wait_event("panel-destroyed", timeout=1, since=n)
            check(after == before + 1 and opened is not None, f"실제 클릭 {name} → 띠가 받음(clicks.log +1) · 덱 열기/닫기", (before, after, opened and opened[-80:]))
            check(winlib.foreground_hwnd() == fg_before, f"실제 클릭 {name}: 전경 창 그대로(초점 안 뺏음)", "")
        if app.window("pcdeck-panel"):
            app.command("panel close", settle=0.8)
        winmouse.restore_cursor(*original, vs)
        envh = dict(os.environ, PCDECK_HOME=str(app.home))
        rc = subprocess.run([sys.executable, "-I", "-X", "utf8", str(REPO / "tests" / "harness" / "clicktest.py"),
                             "--target-hwnd", hex(bar["hwnd"]), "--label", "r7s6-strip", "--countdown", "3"], env=envh).returncode
        RESULTS["clicktest_rc"] = rc
        check(rc == 0, f"clicktest(띠 아래 1~3 px 실제 클릭이 아래 창으로 + 투명 창 대조군) 종료 코드 {rc}")
    finally:
        winmouse.restore_cursor(*original, vs)
        RESULTS["mouse_exit"] = safe_quit(app, "mouse")
        restore_check("mouse")


def main():
    global EXE, EVID, ORIG
    ap = argparse.ArgumentParser()
    ap.add_argument("--exe", default=str(REPO / "target" / "release" / "pcdeck.exe"))
    ap.add_argument("--real-mouse", action="store_true")
    ap.add_argument("--only", default="")
    a = ap.parse_args()
    EXE = str(pathlib.Path(a.exe).resolve())
    only = set(filter(None, a.only.split(",")))
    want = lambda k: not only or k in only  # noqa: E731
    stamp = datetime.datetime.now().strftime("%Y%m%d-%H%M%S")
    EVID = pathlib.Path(os.environ.get("TEMP", ".")).resolve() / f"pcdeck-r7s6-evidence-{stamp}"
    EVID.mkdir(parents=True, exist_ok=True)
    ORIG = works()
    RESULTS.update({"exe": EXE, "evidence_dir": str(EVID), "monitors_at_start": monitors()})
    print(f"작업 영역(시작): {ORIG}", flush=True)
    try:
        if want("pill"):
            phase_pill()
        if want("strip") or want("dpi") or want("fullscreen"):
            phase_strip_dpi_fullscreen(want("dpi"), want("fullscreen"))
        if want("monitor"):
            phase_monitor()
        if want("cpu"):
            phase_cpu()
        if want("pillfs"):
            phase_pillfs()
        if want("mem"):
            phase_mem()
        if want("dash"):
            phase_dash()
        if want("crash"):
            phase_crash()
        if want("mouse") and a.real_mouse:
            phase_mouse()
    finally:
        RESULTS["work_area_end"] = works()
        check(works() == ORIG, "전체 끝: 모든 모니터 작업 영역 = 시작 때", {"end": works(), "orig": ORIG})
        (EVID / "result.json").write_text(json.dumps(RESULTS, ensure_ascii=False, indent=1, default=str), encoding="utf-8")
        npass = sum(1 for c in RESULTS["checks"] if c["ok"])
        nfail = len(RESULTS["checks"]) - npass
        print(f"== s6_bar: {npass} PASS / {nfail} FAIL · 증거 {EVID}", flush=True)
    sys.exit(0 if nfail == 0 else 1)


if __name__ == "__main__":
    main()
