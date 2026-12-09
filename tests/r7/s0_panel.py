"""R7-S0 실측 — 덱 시스템 타일(GDI+ 링 3개 + 추이 선) · 열림 움직임 · 캡처 · 유휴 CPU · 배율 · 초점 · 상주 메모리.

R7-S1 에서 패널이 C안 덱(760×438 DIP 타일 격자)이 되어 이 시험의 배치 상수를 새 배치에 맞췄다: 바탕 #0C0E16, 링 반지름 16·굵기 4.5 DIP
(바깥 지름 36.5 DIP), 덱 모서리 16 DIP, [고정] 자리는 `dump deck` 의 화면 좌표. 덱 전체 시험은 `tests/r7/s1_deck.py`.

  python -I -X utf8 tests/r7/s0_panel.py [--real-mouse] [--baseline <예전 pcdeck.exe>] [--skip-mem] [--skip-real]

안전 장치 (05-roadmap RG5, docs/dev/BUILD-TEST-HYGIENE.md):
- 앱은 **시험 모드**로만 띄운다: 데이터 홈은 `tests/r1/winlib.App` 이 만드는 %TEMP%\\pcdeck-r1t6\\r7s0-*\\ (끝나면 정리, R-018).
  사용자의 실제 pcdeck 데이터·~/.claude·격리 보관함을 읽지도 쓰지 않는다. 끝내기는 그 홈의 quit 명령으로만(강제 종료 없음).
- C: 여유 20 GiB 미만이면 시작을 거부한다(hygiene).
- 증거(PNG·결과 JSON)는 %TEMP%\\pcdeck-r7s0-evidence-<시각>\\ 에 둔다(저장소 밖 — 화면 일부가 들어 있다). 패널 둥근 모서리 밖은
  검게 칠해 아래 화면이 남지 않게 한다. 이 폴더는 비어 있을 때만 끝에 치운다(증거는 남김 — 확인 뒤 사람이 정리).
- 캡처: 패널은 기본으로 캡처에서 빠진다(설정 `capture_exclude`=1, F-01.14). 먼저 그대로 복사해 빠지는지 보고, 시험 홈의 설정만
  `set capture_exclude=0` 으로 바꿔 복사한다(R1 AC-44 대조군·tests/r1/snap.py 와 같은 방법 — 새 스위치 없음).
- `--real-mouse` 일 때만 실제 마우스가 움직인다: 사용자가 20초 넘게 입력이 없을 때만(최대 3분 기다림), 누를 지점의 맨 위 창이
  이 시험의 pcdeck 패널인지 먼저 확인하고, 끝나면 커서를 원위치로.
"""

import argparse
import ctypes
import datetime
import json
import math
import os
import pathlib
import re
import struct
import subprocess
import sys
import time
import zlib
from ctypes import wintypes as wt

REPO = pathlib.Path(__file__).resolve().parents[2]
if str(REPO) not in sys.path:
    sys.path.insert(0, str(REPO))
from tests.r1 import winlib  # noqa: E402
from tests.r1.winlib import App  # noqa: E402
from tests.r2 import hygiene  # noqa: E402

winlib.setup_utf8()
winlib.set_dpi_aware()

kernel32 = ctypes.WinDLL("kernel32", use_last_error=True)
kernel32.OpenProcess.restype = wt.HANDLE
kernel32.OpenProcess.argtypes = [wt.DWORD, wt.BOOL, wt.DWORD]
kernel32.GetProcessTimes.argtypes = [wt.HANDLE] + [ctypes.POINTER(wt.FILETIME)] * 4
kernel32.CloseHandle.argtypes = [wt.HANDLE]
PROCESS_QUERY_LIMITED_INFORMATION = 0x1000

# C안 색 (crates/pcdeck/src/theme.rs deck)
TILE = (0x16, 0x19, 0x22)
NORMAL = (0x7e, 0xe0, 0xb5)
CAUTION = (0xff, 0xcf, 0x8f)
DANGER = (0xff, 0x9b, 0x8f)
ACCENT = (0xa9, 0xd6, 0xff)
PANEL_BG = (0x0c, 0x0e, 0x16)  # theme::BG — R7-S1 C안 덱 바탕 (S0 때는 #1F2430)
RING_R_DIP, RING_STROKE_DIP, DECK_RADIUS_DIP = 16, 4.5, 16  # crates/pcdeck/src/panel/layout.rs
FAKE = ["--fake-data=normal", "--no-hotkeys", "--test-harness"]

RESULTS = {"checks": [], "notes": []}


def check(ok, name, detail=""):
    RESULTS["checks"].append({"name": name, "ok": bool(ok), "detail": str(detail)[:600]})
    print(("PASS " if ok else "FAIL ") + name + ((" :: " + str(detail)[:300]) if detail else ""), flush=True)
    return bool(ok)


def note(text):
    RESULTS["notes"].append(text)
    print("NOTE " + text, flush=True)


def px(dpi, dip):
    return round(dip * dpi / 96)


# ------------------------------------------------------------------ 프로세스 CPU 시간

def cpu_seconds(pid):
    """그 프로세스의 사용자+커널 CPU 시간(초)."""
    h = kernel32.OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, False, pid)
    if not h:
        return None
    try:
        c, e, k, u = wt.FILETIME(), wt.FILETIME(), wt.FILETIME(), wt.FILETIME()
        if not kernel32.GetProcessTimes(h, ctypes.byref(c), ctypes.byref(e), ctypes.byref(k), ctypes.byref(u)):
            return None
        val = lambda ft: (ft.dwHighDateTime << 32 | ft.dwLowDateTime) / 1e7  # noqa: E731
        return val(k) + val(u)
    finally:
        kernel32.CloseHandle(h)


def cpu_window(pid, seconds):
    """`seconds` 동안의 CPU 사용률 (한 코어 = 100%, 전체 코어 기준 % 도 함께)."""
    c0, t0 = cpu_seconds(pid), time.perf_counter()
    time.sleep(seconds)
    c1, t1 = cpu_seconds(pid), time.perf_counter()
    used = c1 - c0
    ncpu = os.cpu_count() or 1
    return {"seconds": round(t1 - t0, 2), "cpu_ms": round(used * 1000, 1),
            "one_core_pct": round(100 * used / (t1 - t0), 3), "all_cores_pct": round(100 * used / (t1 - t0) / ncpu, 4)}


# ------------------------------------------------------------------ PNG

def write_png(path, w, h, bgra):
    raw = bytearray()
    for y in range(h):
        raw.append(0)
        row = bgra[y * w * 4:(y + 1) * w * 4]
        for x in range(w):
            raw += bytes((row[x * 4 + 2], row[x * 4 + 1], row[x * 4]))

    def chunk(tag, data):
        c = struct.pack(">I", len(data)) + tag + data
        return c + struct.pack(">I", zlib.crc32(tag + data) & 0xFFFFFFFF)

    png = (b"\x89PNG\r\n\x1a\n" + chunk(b"IHDR", struct.pack(">IIBBBBB", w, h, 8, 2, 0, 0, 0))
           + chunk(b"IDAT", zlib.compress(bytes(raw), 6)) + chunk(b"IEND", b""))
    pathlib.Path(path).write_bytes(png)


def mask_outside_round(img, radius):
    """둥근 창 영역 밖(네 모서리)을 검게 — 아래 화면 조각이 증거에 남지 않게."""
    w, h, data = img
    buf = bytearray(data)
    r = radius
    for y in range(h):
        for x in range(w):
            cx = r if x < r else (w - 1 - r if x > w - 1 - r else None)
            cy = r if y < r else (h - 1 - r if y > h - 1 - r else None)
            if cx is not None and cy is not None and (x - cx) ** 2 + (y - cy) ** 2 > r * r:
                i = (y * w + x) * 4
                buf[i:i + 3] = b"\x00\x00\x00"
    return w, h, bytes(buf)


def near(px_bgr, rgb, tol):
    b, g, r = px_bgr
    return abs(r - rgb[0]) <= tol and abs(g - rgb[1]) <= tol and abs(b - rgb[2]) <= tol


def pixel(img, x, y):
    w, _h, data = img
    i = (y * w + x) * 4
    return data[i], data[i + 1], data[i + 2]


def bbox_of(img, box, rgb, tol):
    l, t, r, b = box
    xs, ys = [], []
    for y in range(max(0, t), min(img[1], b)):
        for x in range(max(0, l), min(img[0], r)):
            if near(pixel(img, x, y), rgb, tol):
                xs.append(x)
                ys.append(y)
    if not xs:
        return None
    return min(xs), min(ys), max(xs) + 1, max(ys) + 1


def count_near(img, rgb, tol=0):
    w, h, data = img
    n = 0
    for i in range(0, w * h * 4, 4):
        if abs(data[i + 2] - rgb[0]) <= tol and abs(data[i + 1] - rgb[1]) <= tol and abs(data[i] - rgb[2]) <= tol:
            n += 1
    return n


# ------------------------------------------------------------------ 앱 제어

def ev_since(app, n):
    return app.events_lines()[n:]


def open_panel_done(app, timeout=10):
    """패널 열기 + 고정, 움직임 끝(또는 움직임 없음) 줄까지. 반환 (패널 창 정보, 새 events 줄들)."""
    n = len(app.events_lines())
    app.command("panel open", settle=0.3)
    app.command("panel pin", settle=0.3)
    t0 = time.monotonic()
    while time.monotonic() - t0 < timeout:
        new = ev_since(app, n)
        if any("panel-anim-done" in ln for ln in new) or any("panel-anim-start motion=false" in ln for ln in new):
            time.sleep(0.4)
            return app.window("pcdeck-panel"), ev_since(app, n)
        time.sleep(0.1)
    return app.window("pcdeck-panel"), ev_since(app, n)


def close_panel(app):
    app.command("panel pin", settle=0.3)
    app.command("panel close", settle=0.6)


def line_with(lines, needle):
    for ln in lines:
        if needle in ln:
            return ln
    return None


RECT_RX = r"\((-?\d+),(-?\d+)\)-\((-?\d+),(-?\d+)\)"


def rect_field(line, key):
    m = re.search(key + "=" + RECT_RX, line or "")
    return tuple(int(v) for v in m.groups()) if m else None


def num_field(line, key):
    m = re.search(r"\b" + key + r"=(\d+)", line or "")
    return int(m.group(1)) if m else None


def grab_panel(app, win):
    l, t, r, b = win["rect"]
    return winlib.capture_rect(l, t, r, b)


# ------------------------------------------------------------------ 단계

def phase_capture_and_dpi(exe, evid):
    """② 캡처 제외 · ① 그리기 결과 PNG · ④ 배율 100/150% · ③ 움직임 기록."""
    app = App(exe, "r7s0-cap", FAKE).start()
    out = {}
    try:
        winlib_wait_bar(app)
        # ② 기본(캡처 제외 켬): 화면 복사에 패널이 안 나와야 한다
        win, lines = open_panel_done(app)
        check(win is not None, "패널 창 열림")
        created = line_with(app.events_lines(), "panel-created")
        out["panel_created"] = created
        check(created and "readback=0x11" in created, "② 기본 설정에서 패널 캡처 제외 걸림(readback 0x11)", created)
        check(created and "foreground_changed=false" in created, "④ 패널을 열어도 전경 창 그대로", created)
        anim_start = line_with(lines, "panel-anim-start")
        done = line_with(lines, "panel-anim-done")
        out["anim_start"], out["anim_done"] = anim_start, done
        out["gdiplus_start"] = [ln for ln in app.events_lines() if "panel-gdiplus" in ln]
        print("INFO " + " / ".join(out["gdiplus_start"]), flush=True)
        if anim_start and "motion=true" in anim_start:
            check(done is not None and "timer_stopped=true" in done, "③ 움직임 끝 → 타이머 멈춤 기록", done)
            check(done and "exstyle=" in done and not layered_in(done), "③ 끝나면 계층 창 표시가 지워짐(보통 창으로)", done)
            check(done and "affinity_readback=Some(17)" in done, "② 계층 창 표시를 지운 뒤에도 캡처 제외 그대로(0x11=17)", done)
        else:
            note("Windows 애니메이션 효과가 꺼져 있어 움직임 없이 끝 상태로 그림(이번 실행은 꺼짐 갈래)")
        img = grab_panel(app, win)
        tile_px = count_near(img, TILE, 0)
        bg_px = count_near(img, PANEL_BG, 0)
        out["excluded_capture"] = {"tile_pixels": tile_px, "panel_bg_pixels": bg_px, "area": img[0] * img[1]}
        check(tile_px < 50 and bg_px < 50, "② 캡처 제외 켬 → 화면 복사에 패널 없음(타일·바탕 색 픽셀 거의 0)", out["excluded_capture"])
        close_panel(app)
        # 시험 홈 설정만 끈다 → 복사에 잡힘
        n = len(app.events_lines())
        app.command("set capture_exclude=0", settle=1.0)
        app.wait_event("settings-applied", timeout=8, since=n)
        for dpi in (None, 96, 144):
            if dpi:
                n = len(app.events_lines())
                app.command(f"dpi {dpi}", settle=1.0)
            win, lines = open_panel_done(app)
            lay = line_with(lines, "panel-sys-layout")
            d = num_field(lay, "dpi")
            tag = f"dpi{d}"
            img = grab_panel(app, win)
            radius = px(d, DECK_RADIUS_DIP)
            masked = mask_outside_round(img, radius)
            png = evid / f"panel-{tag}.png"
            write_png(png, *masked)
            res = {"png": str(png), "window": win["rect"], "layout": lay, "anim_done": line_with(lines, "panel-anim-done")}
            res["tile_pixels"] = count_near(img, TILE, 0)
            check(res["tile_pixels"] > 1000, f"② {tag}: 캡처 제외 끔 → 타일이 복사됨", res["tile_pixels"])
            # ④ 링 크기: 바깥 지름 = 2 × (16 + 4.5/2) = 36.5 DIP. 메모리 링(62%)은 12시~6시를 지나므로 세로 범위 = 지름
            r0 = rect_field(lay, "ring0")
            if r0:
                l, t, r, b = r0
                pad = 1  # R7-S1: 링 상자(42 DIP)가 바깥 지름(36.5)보다 커서 1 px 이면 충분 — 4 DIP 면 96 DPI 에서 아래 "● 정상" 점까지 잡힌다
                bb = bbox_of(img, (l - pad, t - pad, r + pad, b + pad), NORMAL, 10)
                res["ring0_box"], res["ring0_green_bbox"] = r0, bb
                outer = 2 * RING_R_DIP + RING_STROKE_DIP
                want = outer * d / 96
                ok = bb is not None and abs((bb[3] - bb[1]) - want) <= 2.5
                check(ok, f"④ {tag}: 메모리 링 바깥 지름 ≈ {outer} DIP = {want:.1f}px (DPI 한 번만 곱함)", bb)
                # ① 방향: 12시에서 시계 방향 62% → 3시·6시는 채움, 9시는 비움(바탕 흰색 8%)
                cx, cy = (l + r) / 2, (t + b) / 2
                rr = RING_R_DIP * d / 96

                def at(ang):
                    return pixel(img, int(cx + rr * math.sin(ang)), int(cy - rr * math.cos(ang)))

                p3, p6, p9 = at(math.pi / 2), at(math.pi), at(3 * math.pi / 2)
                res["ring0_3_6_9_bgr"] = [p3, p6, p9]
                check(near(p3, NORMAL, 12) and near(p6, NORMAL, 12) and not near(p9, NORMAL, 60),
                      f"① {tag}: 링이 12시에서 시계 방향으로 62% (3시·6시 채움, 9시 비움)", [p3, p6, p9])
                # ① 안티에일리어싱: 링 가장자리에 바탕과 링 색 사이의 중간 색 픽셀이 있다
                mids = 0
                for y in range(t, b):
                    for x in range(l, r):
                        pb = pixel(img, x, y)
                        if not near(pb, NORMAL, 10) and not near(pb, TILE, 3) and pb[1] > TILE[1] + 20 and pb[1] < NORMAL[1] - 20:
                            mids += 1
                res["ring0_aa_midtone_pixels"] = mids
                check(mids > 20, f"① {tag}: 링 가장자리 중간 색 픽셀(안티에일리어싱) {mids}개", mids)
            out[tag] = res
            close_panel(app)
        # 패널이 길어져도(지금 150%) 미리보기 카드가 화면 안에 — 아래로 넘치면 패널 옆으로(modes_ui::card::stack_rects)
        open_panel_done(app)
        app.command("optimize open", settle=2.0)
        panel, card = app.window("pcdeck-panel"), app.window("pcdeck-mode-card")
        wk = work_area()
        out["card_check"] = {"panel": panel and panel["rect"], "card": card and card["rect"], "work": wk}
        if panel and card and card["visible"]:
            cl, ct, cr, cb = card["rect"]
            pl, pt, pr, pb = panel["rect"]
            inside = cl >= wk[0] and ct >= wk[1] and cr <= wk[2] and cb <= wk[3]
            overlap = cl < pr and pl < cr and ct < pb and pt < cb
            check(inside and not overlap, "150% 에서 미리보기 카드가 작업 영역 안·패널과 안 겹침", out["card_check"])
        else:
            note(f"미리보기 카드 위치 미확인(카드가 안 보임) {out['card_check']}")
        out["gdiplus_all"] = [ln for ln in app.events_lines() if "panel-gdiplus" in ln or "panel-paint-stats" in ln]
        for ln in out["gdiplus_all"]:
            print("INFO " + ln, flush=True)
        return out
    finally:
        out["exit"] = app.quit()
        app.cleanup()


def work_area():
    r = wt.RECT()
    ctypes.windll.user32.SystemParametersInfoW(0x0030, 0, ctypes.byref(r), 0)  # SPI_GETWORKAREA (주 모니터)
    return r.left, r.top, r.right, r.bottom


def layered_in(line):
    m = re.search(r"exstyle=0x([0-9a-f]+)", line or "")
    return bool(m) and (int(m.group(1), 16) & 0x80000) != 0


def winlib_wait_bar(app, timeout=15):
    t0 = time.monotonic()
    while time.monotonic() - t0 < timeout:
        w = app.window("pcdeck-bar")
        if w and "%" in (w.get("title") or ""):
            return w
        time.sleep(0.2)
    return app.window("pcdeck-bar")


def phase_cpu(exe, label, seconds=30):
    """③ 유휴 CPU (패널 열고 고정, 움직임 끝 뒤 30초) + 열림 순간 CPU."""
    app = App(exe, f"r7s0-cpu-{label}", FAKE).start()
    out = {}
    try:
        winlib_wait_bar(app)
        time.sleep(3)
        out["bar_only_idle"] = cpu_window(app.pid, 10)
        c0 = cpu_seconds(app.pid)
        t0 = time.perf_counter()
        win, lines = open_panel_done(app)
        c1 = cpu_seconds(app.pid)
        t1 = time.perf_counter()
        out["open_window"] = {"seconds": round(t1 - t0, 2), "cpu_ms": round((c1 - c0) * 1000, 1),
                              "note": "명령 쓰기~움직임 끝 줄 확인까지(앱 명령 틱 500 ms·고정 명령 포함)"}
        out["anim_done"] = line_with(lines, "panel-anim-done")
        out["panel_open_idle"] = cpu_window(app.pid, seconds)
        close_panel(app)
        out["paint_stats"] = line_with(app.events_lines(), "panel-paint-stats")
        return out
    finally:
        out["exit"] = app.quit()
        app.cleanup()


def phase_real(exe, evid):
    """실제 수집기(가짜 값 아님)로 CPU 링·추이 선 — 시험 홈 DB 에만 쓴다. 표본 간격 10초로 줄여 CPU 표본이 생기게."""
    app = App(exe, "r7s0-real", ["--no-hotkeys", "--test-harness"]).start()
    out = {}
    try:
        winlib_wait_bar(app, 30)
        app.command("set sample_interval_sec=10", settle=0.8)
        app.command("set capture_exclude=0", settle=0.8)
        time.sleep(40)  # 첫 표본(CPU 없음) + 둘째·셋째 표본(CPU 있음), 추이 선 5초 틱 8개쯤
        win, lines = open_panel_done(app)
        out["panel_sys"] = [ln for ln in app.events_lines() if "panel-sys cpu=" in ln][-1:]
        img = grab_panel(app, win)
        lay = line_with(lines, "panel-sys-layout")
        d = num_field(lay, "dpi") or 120
        png = evid / f"panel-real-dpi{d}.png"
        write_png(png, *mask_outside_round(img, px(d, DECK_RADIUS_DIP)))
        out["png"] = str(png)
        cpu_line = out["panel_sys"][0] if out["panel_sys"] else ""
        check("cpu=Some(" in cpu_line, "CPU 링 값 있음(수집기 표본)", cpu_line)
        r1 = rect_field(lay, "ring1")
        if r1:
            l, t, r, b = r1
            out["cpu_ring_accent_bbox"] = bbox_of(img, (l - 4, t - 4, r + 4, b + 4), ACCENT, 10)
        sp = rect_field(lay, "spark")
        if sp:
            # 선 색 = 메모리 커밋 상태 색(정상·주의·위험 중 하나 — 실제 PC 값에 따라 다르다)
            boxes = {name: bbox_of(img, sp, rgb, 12) for name, rgb in (("normal", NORMAL), ("caution", CAUTION), ("danger", DANGER))}
            out["spark_level_bbox"] = boxes
            check(any(boxes.values()), "추이 선이 그려짐(실제 값, 상태 색)", boxes)
        close_panel(app)
        return out
    finally:
        out["exit"] = app.quit()
        app.cleanup()


def phase_mouse(exe, evid):
    """④ 실제 마우스: 패널 타일·[고정] 을 눌러도 전경 창 그대로, 패널 아래 바깥 클릭은 통과(clicktest 하네스)."""
    from tests.harness import winmouse
    out = {}
    ok_idle, waited, idle = winlib.wait_user_idle(20, 180, poll_s=5)
    if not ok_idle:
        note(f"실제 마우스 미실행 — 사용자가 PC 를 쓰는 중(3분 동안 20초 조용한 때 없음, 마지막 유휴 {idle:.0f}초)")
        return {"skipped": True}
    app = App(exe, "r7s0-mouse", FAKE).start()
    vs = winmouse.virtual_screen()
    original = winmouse.cursor_pos()
    try:
        winlib_wait_bar(app)
        win, lines = open_panel_done(app)
        lay = line_with(lines, "panel-sys-layout")
        d = num_field(lay, "dpi") or 96
        wl, wtp, wr, wb = win["rect"]
        hwnd = win["hwnd"]
        fg_before = winlib.foreground_hwnd()
        out["fg_before_is_panel"] = fg_before == hwnd
        print("!! 마우스가 움직입니다 - 3초 뒤 시작 (PC 를 만지지 마세요)", flush=True)
        time.sleep(3)
        r1 = rect_field(lay, "ring1")
        # [고정] 가운데 — R7-S1 덱은 아래 줄 오른쪽 끝. 화면 좌표는 `dump deck buttons=[… Pin@x,y …]`
        deck = app.dump().get("deck") or ""
        m = re.search(r"Pin@(-?\d+),(-?\d+)", deck)
        pin = (int(m.group(1)), int(m.group(2))) if m else (wl + (wr - wl) // 2, wb - px(d, 24))
        targets = [("타일 링(누르는 곳 아님)", (wl + (r1[0] + r1[2]) // 2, wtp + (r1[1] + r1[3]) // 2)),
                   ("[고정]", pin), ("[고정] 다시", pin)]
        for name, (x, y) in targets:
            top = winlib.window_at(x, y)
            if not top or top["hwnd"] != hwnd:
                note(f"{name} 미실행 — 그 지점 맨 위 창이 이 패널이 아님({top and top['cls']})")
                continue
            n = len(app.events_lines())
            winmouse.move_exact(x, y, vs)
            time.sleep(0.1)
            winmouse.click_left()
            time.sleep(0.6)
            fg = winlib.foreground_hwnd()
            new = ev_since(app, n)
            check(fg == fg_before and fg != hwnd, f"④ 실제 클릭 {name}: 전경 창 그대로(패널이 초점 안 가져감)", (fg, fg_before))
            if "고정" in name:
                check(any("panel-click button=Pin" in ln for ln in new), f"④ 실제 클릭 {name}: 버튼 동작", new[-3:])
        # 패널 아래 바깥 1~3px 클릭 통과 + 투명 창 대조군 (하네스 그대로)
        winmouse.restore_cursor(*original, vs)
        env = dict(os.environ, PCDECK_HOME=str(app.home))
        rc = subprocess.run([sys.executable, "-I", "-X", "utf8", str(REPO / "tests" / "harness" / "clicktest.py"),
                             "--target-rect", ",".join(str(v) for v in win["rect"]), "--label", "r7s0-panel", "--countdown", "3"],
                            env=env).returncode
        out["clicktest_rc"] = rc
        check(rc == 0, f"④ clicktest(패널 바깥 1~3px 실제 클릭 + 투명 창 대조군) 종료 코드 {rc}")
        close_panel(app)
        return out
    finally:
        winmouse.restore_cursor(*original, vs)
        out["exit"] = app.quit()
        app.cleanup()


def module_loaded(pid, name):
    r = subprocess.run(["tasklist", "/M", name, "/FI", f"PID eq {pid}", "/FO", "CSV", "/NH"], capture_output=True)
    return f'"{pid}"' in r.stdout.decode("utf-8", errors="replace")


def memmeter(app, label, seconds, evid):
    env = dict(os.environ, PCDECK_HOME=str(app.home))
    out_dir = app.home / "measurements"
    subprocess.run([sys.executable, "-I", "-X", "utf8", str(REPO / "tests" / "harness" / "memmeter.py"), "--pid", str(app.pid),
                    "--label", label, "--idle-seconds", str(seconds), "--interval", "2", "--dashboard", "none",
                    "--wait-start", "0", "--out-dir", str(out_dir)], env=env, check=False)
    found = sorted(out_dir.glob(f"memmeter-{label}-*-summary.json"))
    if not found:
        return None
    s = json.loads(found[-1].read_text(encoding="utf-8"))
    (evid / found[-1].name).write_text(json.dumps(s, ensure_ascii=False, indent=1), encoding="utf-8")
    m = s.get("m_idle") or {}
    return {"private_ws_mib": (m.get("private_ws") or {}).get("mib"), "private_bytes_mib": (m.get("private_bytes") or {}).get("mib"),
            "ws_mib": (m.get("ws") or {}).get("mib"), "verdict": s.get("verdict", {}).get("private_ws"), "usable": s.get("verdict", {}).get("usable")}


def phase_mem(exe, baseline, evid, seconds=30):
    """⑤ 상주 메모리 — 패널 닫힘. 예전 실행 파일(있으면) / 새 실행 파일 패널 안 연 채 / 새 실행 파일 패널 한 번 열고 닫은 뒤."""
    out = {}
    runs = []
    if baseline:
        runs += [("baseline-never-opened", baseline, False), ("baseline-after-open-close", baseline, True)]
    runs += [("new-never-opened", exe, False), ("new-after-open-close", exe, True)]
    for label, path, open_close in runs:
        app = App(path, f"r7s0-mem-{label}", FAKE).start()
        try:
            winlib_wait_bar(app)
            if open_close:
                open_panel_done(app)
                close_panel(app)
            time.sleep(3)
            out[label] = memmeter(app, label, seconds, evid) or {}
            out[label]["gdiplus_dll_loaded"] = module_loaded(app.pid, "gdiplus.dll")
        finally:
            out[label]["exit"] = app.quit()
            app.cleanup()
    for label, r in out.items():
        mib = r.get("private_ws_mib")
        check(mib is not None and mib < 70, f"⑤ {label}: 패널 닫힘 상주 메모리(Private WS) {mib} MiB < 70 MiB(합격선)", r)
    return out


def main():
    ap = argparse.ArgumentParser()
    ap.add_argument("--exe", default=os.environ.get("PCDECK_EXE") or str(REPO / "target" / "release" / "pcdeck.exe"))
    ap.add_argument("--baseline", default=None, help="비교용 예전 pcdeck.exe (메모리·유휴 CPU A/B)")
    ap.add_argument("--real-mouse", action="store_true")
    ap.add_argument("--skip-mem", action="store_true")
    ap.add_argument("--skip-real", action="store_true")
    ap.add_argument("--only", default=None, help="capture,cpu,real,mouse,mem 중 쉼표로")
    a = ap.parse_args()
    hygiene.require_free_disk(what="R7-S0 실측")
    stamp = datetime.datetime.now().strftime("%Y%m%d-%H%M%S")
    evid = pathlib.Path(os.environ.get("TEMP", ".")).resolve() / f"pcdeck-r7s0-evidence-{stamp}"
    hygiene.own_container(evid)
    evid.mkdir(parents=True)
    only = set(a.only.split(",")) if a.only else None
    want = lambda k: only is None or k in only  # noqa: E731
    exe = pathlib.Path(a.exe)
    RESULTS["exe"] = {"path_name": exe.name, "size": exe.stat().st_size,
                      "mtime": datetime.datetime.fromtimestamp(exe.stat().st_mtime).isoformat(timespec="seconds")}
    RESULTS["evidence_dir"] = str(evid)
    print("증거 폴더:", evid, flush=True)
    try:
        if want("capture"):
            RESULTS["capture_dpi"] = phase_capture_and_dpi(exe, evid)
        if want("cpu"):
            RESULTS["cpu"] = {"new": phase_cpu(exe, "new")}
            if a.baseline:
                RESULTS["cpu"]["baseline"] = phase_cpu(pathlib.Path(a.baseline), "base")
            idle = RESULTS["cpu"]["new"]["panel_open_idle"]
            check(idle["one_core_pct"] < 0.5, f"③ 패널 열고 30초 유휴 CPU {idle['one_core_pct']}% (한 코어 기준) < 0.5%", idle)
        if want("real") and not a.skip_real:
            RESULTS["real"] = phase_real(exe, evid)
        if want("mouse") and a.real_mouse:
            RESULTS["mouse"] = phase_mouse(exe, evid)
        elif want("mouse"):
            note("실제 마우스 단계 미실행(--real-mouse 없음)")
        if want("mem") and not a.skip_mem:
            RESULTS["mem"] = phase_mem(exe, a.baseline, evid)
    finally:
        (evid / "result.json").write_text(json.dumps(RESULTS, ensure_ascii=False, indent=1, default=str), encoding="utf-8")
        fails = [c["name"] for c in RESULTS["checks"] if not c["ok"]]
        print(f"== R7-S0: {len(RESULTS['checks']) - len(fails)} PASS / {len(fails)} FAIL · 증거 {evid}", flush=True)
        for f in fails:
            print("  - " + f, flush=True)
    return 1 if any(not c["ok"] for c in RESULTS["checks"]) else 0


if __name__ == "__main__":
    sys.exit(main())
