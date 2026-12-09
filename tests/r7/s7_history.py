"""R7 S7 앱 실측 — 대시보드 홈 "나의 기록"(F-11.1 추이 그래프 · F-11.2 CSV 내보내기, 03 `[R7 S7]`).

  python -I -X utf8 tests/r7/s7_history.py [--exe <pcdeck.exe>] [--no-dialog]

  (a) 시험 홈에 합성 기록을 넣는다(시험이 만든 DB 에 sqlite 로 — tests/r2c/t3b_dash.py 와 같은 방식): 30일 · 2분 간격 표본(가운데 2시간 비움,
      CPU 일부 NULL), 모드 실행 2(카나리 이름 하나), 끊김 표시 2 + 규칙 밖 행 1(카나리 경로), 메모 카나리.
  (b) 대시보드 홈 → 카드: 24시간 점 수·첫 칸 평균이 DB 에서 직접 셈한 값과 같다, 기록 없음 칸에서 선이 끊긴다, 항목(메모리·디스크·CPU)·기간
      (24시간·7일·30일) 단추, 모드 목록·발표 모드 가림, 카드 캡처(PNG).
  (c) CSV: 시험 명령 `dashboard history-save-path <파일>`(시험 모드 전용 — 대화상자 대신) → BOM·머리 줄·행 수(앱 기록과 같음)·CRLF·카나리 0·
      임시 파일 없음, 데이터 폴더 안 거부, 기록(events.log)에 저장 경로 없음.
  (d) 실제 저장 대화상자(--no-dialog 가 아니면): 대시보드 창이 주인인 "기록 CSV 저장" 창이 뜬다 · 그동안 두 번째 내보내기는 BUSY · 대화상자
      캡처 · 취소(창 메시지 IDCANCEL — 시험이 띄운 앱의 대화상자만) → "저장을 취소했습니다".

안전: 시험 모드 + %TEMP% 시험 홈(끝나면 정리 — R-018), 저장 폴더도 %TEMP%\\pcdeck-r7s7-out-<시각>(이 시험이 만들고 정리). 사용자의 실제 DB·
프로필을 쓰지 않는다. 증거(PNG·결과 JSON)는 %TEMP%\\pcdeck-r7s7-evidence-<시각>\\ (남긴다).
"""

import argparse
import ctypes
import ctypes.wintypes as wt
import json
import os
import pathlib
import sqlite3
import sys
import time

REPO = pathlib.Path(__file__).resolve().parents[2]
if str(REPO) not in sys.path:
    sys.path.insert(0, str(REPO))
from tests.r1 import winlib  # noqa: E402
from tests.r1.winlib import App  # noqa: E402
from tests.r2 import hygiene  # noqa: E402
from tests.r2.common import Dash  # noqa: E402
from tests.r7 import s0_panel as s0  # noqa: E402

winlib.setup_utf8()
winlib.set_dpi_aware()

ARGS = ["--fake-data=normal", "--no-hotkeys", "--test-harness"]
MIN = 60_000
COLUMNS = ("record,ts_ms,time_utc,time_local,commit_used_bytes,commit_limit_bytes,commit_ratio,avail_phys_bytes,total_phys_bytes,"
           "pagefile_used_bytes,cpu_percent,disk_free_bytes,disk_total_bytes,on_battery,page_input_per_sec,disk_queue_length,"
           "gpu_util_percent,net_recv_bytes_per_sec,net_sent_bytes_per_sec,active_run_id,event_kind,event_level,event_actor,event_detail_json")
CANARY_MODE = "S7카나리모드"
CANARY_MEMO = "S7-CANARY-MEMO"
CANARY_PATH = "S7-CANARY-PATH"
CANARY_SUBJECT = "S7-CANARY-SUBJECT"
CANARIES = [CANARY_MODE, CANARY_MEMO, CANARY_PATH, CANARY_SUBJECT]

RESULTS = {"checks": [], "notes": []}
user32 = ctypes.WinDLL("user32", use_last_error=True)
user32.ClientToScreen.argtypes = [wt.HWND, ctypes.POINTER(wt.POINT)]
user32.GetWindow.argtypes = [wt.HWND, ctypes.c_uint]
user32.GetWindow.restype = wt.HWND
user32.PostMessageW.argtypes = [wt.HWND, ctypes.c_uint, wt.WPARAM, wt.LPARAM]
user32.GetWindowRect.argtypes = [wt.HWND, ctypes.POINTER(wt.RECT)]
user32.GetDC.argtypes = [wt.HWND]
user32.GetDC.restype = wt.HDC
user32.ReleaseDC.argtypes = [wt.HWND, wt.HDC]
user32.PrintWindow.argtypes = [wt.HWND, wt.HDC, ctypes.c_uint]
gdi32 = ctypes.WinDLL("gdi32", use_last_error=True)
gdi32.CreateCompatibleDC.argtypes = [wt.HDC]
gdi32.CreateCompatibleDC.restype = wt.HDC
gdi32.CreateCompatibleBitmap.argtypes = [wt.HDC, ctypes.c_int, ctypes.c_int]
gdi32.CreateCompatibleBitmap.restype = wt.HBITMAP
gdi32.SelectObject.argtypes = [wt.HDC, wt.HGDIOBJ]
gdi32.SelectObject.restype = wt.HGDIOBJ
gdi32.GetDIBits.argtypes = [wt.HDC, wt.HBITMAP, ctypes.c_uint, ctypes.c_uint, ctypes.c_void_p, ctypes.c_void_p, ctypes.c_uint]
gdi32.DeleteObject.argtypes = [wt.HGDIOBJ]
gdi32.DeleteDC.argtypes = [wt.HDC]


def check(ok, name, detail=""):
    RESULTS["checks"].append({"name": name, "ok": bool(ok), "detail": str(detail)[:600]})
    print(("PASS " if ok else "FAIL ") + name + ((" :: " + str(detail)[:300]) if detail and not ok else ""), flush=True)
    return bool(ok)


def note(t):
    RESULTS["notes"].append(t)
    print("NOTE " + t, flush=True)


# ------------------------------------------------------------------ (a) 합성 기록

def seed(db_path, now):
    """반환: 넣은 표본 시각 목록(오름차순)과 커밋 비율 함수."""
    hole = (now - 10 * 60 * MIN, now - 8 * 60 * MIN)
    rows = []
    ts = now - 30 * 24 * 60 * MIN + MIN
    i = 0
    while ts <= now - 30_000:
        if not (hole[0] <= ts < hole[1]):
            used = 12_000_000_000 + (i % 37) * 100_000_000
            cpu = None if i % 11 == 0 else float(5 + (i % 50))
            rows.append((ts, used, 24_000_000_000, 6_000_000_000 - (i % 13) * 50_000_000, 16_000_000_000, cpu,
                         200_000_000_000 - (i % 97) * 10_000_000, 500_000_000_000))
        ts += 2 * MIN
        i += 1
    con = sqlite3.connect(str(db_path), timeout=10)
    try:
        con.executemany("insert into resource_samples(ts_ms,commit_used_bytes,commit_limit_bytes,avail_phys_bytes,total_phys_bytes,"
                        "cpu_percent,disk_free_bytes,disk_total_bytes) values(?,?,?,?,?,?,?,?)", rows)
        con.execute("insert into mode_runs(preset_name,trigger_source,state,started_at_ms,applied_at_ms,reverted_at_ms) values(?,?,?,?,?,?)",
                    (CANARY_MODE, "manual", "reverted", now - 180 * MIN, now - 179 * MIN, now - 120 * MIN))
        con.execute("insert into mode_runs(preset_name,trigger_source,state,started_at_ms,applied_at_ms) values(?,?,?,?,?)",
                    ("시험 수업", "manual", "active", now - 20 * MIN, now - 19 * MIN))
        for ago in (300, 60):
            con.execute("insert into event_log(ts_ms,level,kind,actor,detail_json) values(?,?,?,?,?)",
                        (now - ago * MIN, "info", "glitch_marker", "user", '{"source":"button","symptom":"audio"}'))
        # 규칙 밖 행(시험이 손으로 넣음): 경로 값·표에 없는 키·subject 카나리 — CSV 에는 허용 키만 남아야 한다
        con.execute("insert into event_log(ts_ms,level,kind,actor,subject,detail_json) values(?,?,?,?,?,?)",
                    (now - 30 * MIN, "warn", "glitch_marker", "user", CANARY_SUBJECT,
                     json.dumps({"symptom": "C:\\Users\\" + CANARY_PATH + "\\x.txt", "memo": CANARY_MEMO, "source": "hotkey"})))
        con.execute("insert into widget_notes(body,created_at_ms,updated_at_ms) values(?,?,?)", (CANARY_MEMO + " 메모", now, now))
        con.commit()
    finally:
        con.close()
    return [r[0] for r in rows], {r[0]: r[1] / r[2] for r in rows}


# ------------------------------------------------------------------ 화면 도우미

def page_state(d):
    return d.ev("(function(){var s=document.getElementById('hist-svg');var D=PC.history.state.data;return JSON.stringify({"
                "points:+s.getAttribute('data-points'),segs:+s.getAttribute('data-segments'),axis:document.getElementById('hist-axis').textContent,"
                "title:(s.querySelector('title')||{}).textContent,summary:document.getElementById('hist-summary').textContent,"
                "runs:document.getElementById('hist-runs').textContent,status:document.getElementById('hist-status').textContent,"
                "pres:!document.getElementById('hist-presentation').hidden,empty:!document.getElementById('hist-empty').hidden,"
                "range:D&&D.range,from:D&&D.from_ms,to:D&&D.to_ms,now:D&&D.now_ms,bucket:D&&D.bucket_ms,"
                "first:D&&D.series.commit.points[0]||null,gaps:D&&D.gaps.length,glitches:D&&D.glitches.length})})()")


def wait_range(d, rng, timeout=20):
    t0 = time.monotonic()
    st = None
    while time.monotonic() - t0 < timeout:
        st = page_state(d)
        if isinstance(st, dict) and st.get("range") == rng and st.get("points", 0) > 0:
            return st
        time.sleep(0.4)
    return st


def dash_hwnd(app):
    w = winlib.find_window([app.pid], "pcdeck-dashboard")
    return w["hwnd"] if w else None


def grab_card(app, d, evid, name):
    r = d.ev("(function(){var e=document.getElementById('card-history');e.scrollIntoView({block:'start'});var b=e.getBoundingClientRect();"
             "return JSON.stringify({x:b.left,y:b.top,w:b.width,h:Math.min(b.height,window.innerHeight-b.top),dpr:window.devicePixelRatio})})()")
    time.sleep(1.0)
    hwnd = dash_hwnd(app)
    if not isinstance(r, dict) or not hwnd:
        return None
    # 화면 영역 복사(BitBlt)는 위에 떠 있는 다른 앱 창(다른 사람 이름이 보이는 회의 창 등)까지 찍는다 — 이 시험은 우리 창만 그리게 한다
    win_img, (wl, wt_) = print_window(hwnd)
    pt = wt.POINT(0, 0)
    user32.ClientToScreen(hwnd, ctypes.byref(pt))
    s = r["dpr"]
    x0, y0 = pt.x - wl + int(r["x"] * s), pt.y - wt_ + int(max(r["y"], 0) * s)
    img = crop(win_img, x0, y0, int(r["w"] * s), int(r["h"] * s))
    png = evid / name
    s0.write_png(png, *img)
    return str(png)


class _BIH(ctypes.Structure):
    _fields_ = [("biSize", wt.DWORD), ("biWidth", wt.LONG), ("biHeight", wt.LONG), ("biPlanes", wt.WORD), ("biBitCount", wt.WORD),
                ("biCompression", wt.DWORD), ("biSizeImage", wt.DWORD), ("biXPelsPerMeter", wt.LONG), ("biYPelsPerMeter", wt.LONG),
                ("biClrUsed", wt.DWORD), ("biClrImportant", wt.DWORD)]


def print_window(hwnd):
    """그 창 하나만 비트맵에 그리게 한다(`PrintWindow` + PW_RENDERFULLCONTENT — WebView2 같은 합성 내용 포함). 반환: ((w, h, BGRA), 창 왼쪽 위)."""
    r = wt.RECT()
    user32.GetWindowRect(hwnd, ctypes.byref(r))
    w, h = r.right - r.left, r.bottom - r.top
    sdc = user32.GetDC(None)
    mdc = gdi32.CreateCompatibleDC(sdc)
    bmp = gdi32.CreateCompatibleBitmap(sdc, w, h)
    old = gdi32.SelectObject(mdc, bmp)
    ok = user32.PrintWindow(hwnd, mdc, 2)  # PW_RENDERFULLCONTENT
    bih = _BIH()
    bih.biSize, bih.biWidth, bih.biHeight, bih.biPlanes, bih.biBitCount = ctypes.sizeof(bih), w, -h, 1, 32
    buf = (ctypes.c_ubyte * (w * h * 4))()
    got = gdi32.GetDIBits(mdc, bmp, 0, h, buf, ctypes.byref(bih), 0)
    gdi32.SelectObject(mdc, old)
    gdi32.DeleteObject(bmp)
    gdi32.DeleteDC(mdc)
    user32.ReleaseDC(None, sdc)
    if not ok or got != h:
        raise RuntimeError("PrintWindow 실패 ok=%s rows=%s" % (ok, got))
    return (w, h, bytes(buf)), (r.left, r.top)


def crop(img, x, y, cw, ch):
    w, h, data = img
    x, y = max(0, x), max(0, y)
    cw, ch = max(1, min(cw, w - x)), max(1, min(ch, h - y))
    rows = [data[((y + j) * w + x) * 4:((y + j) * w + x + cw) * 4] for j in range(ch)]
    return cw, ch, b"".join(rows)


def find_dialog(pid, title, timeout=10):
    t0 = time.monotonic()
    while time.monotonic() - t0 < timeout:
        for w in winlib.windows_of([pid]):
            if w["cls"] == "#32770" and w["title"] == title and w["visible"]:
                return w
        time.sleep(0.3)
    return None


# ------------------------------------------------------------------ 본 시험

def run(exe, evid, outdir, do_dialog):
    app = App(exe, "r7s7", ARGS)
    try:
        app.start()
        s0.winlib_wait_bar(app)
        app.command("set capture_exclude=0", settle=1.0)
        db = app.home / "pcdeck.db"
        t0 = time.monotonic()
        while not db.exists() and time.monotonic() - t0 < 10:
            time.sleep(0.2)
        now = int(time.time() * 1000)
        stamps, ratio = seed(db, now)
        note("합성 표본 %d행(2분 간격, 30일, 2시간 비움)" % len(stamps))

        d = Dash(app)
        n = len(app.events_lines())
        app.command("dashboard open home", settle=0.5)
        check(app.wait_event("dashboard-page-loaded", timeout=30, since=n) is not None, "(b) 대시보드 홈 열림")
        st = wait_range(d, "24h")
        ok = isinstance(st, dict) and st.get("points", 0) > 0
        check(ok, "(b) 24시간 그래프에 점이 있다", st)
        if not ok:
            return
        # DB 에서 직접 센 값과 대조(같은 창 — 응답의 from·to·now)
        frm, to, nw, bk = st["from"], st["to"], st["now"], st["bucket"]
        buckets = {}
        for t in stamps:
            if frm <= t < to:
                buckets.setdefault((t - frm) // bk, []).append(ratio[t])
        check(st["points"] == len(buckets), "(b) 24시간 점 수 = DB 의 표본 있는 5분 칸 수 (%d)" % len(buckets), st["points"])
        first = buckets[min(buckets)]
        want_avg = sum(first) / len(first)
        check(st["first"] and abs(st["first"]["avg"] - want_avg) < 1e-4 and st["first"]["n"] == len(first),
              "(b) 첫 칸 평균·표본 수 = DB 직접 계산", (st["first"], want_avg, len(first)))
        check(st["segs"] >= 2 and st["gaps"] >= 1, "(b) 2시간 빈 곳에서 선이 끊긴다(조각 ≥2, 기록 없음 구간 ≥1)", st)
        check(st["glitches"] == 3, "(b) 끊김 표시 3건(규칙 밖 행 포함 — 시각만 쓴다)", st)
        check("기록 없음 구간" in st["summary"] and "끊김 표시 3건" in st["summary"], "(b) 요약 글자", st["summary"])
        check(CANARY_MODE in st["runs"] and "진행 중" in st["runs"], "(b) 모드 목록 = 이름 · 진행 중", st["runs"])
        check(st["title"] == "나의 기록 — 메모리 · 24시간", "(b) 그래프 이름", st["title"])
        RESULTS["png_24h_memory"] = grab_card(app, d, evid, "s7-card-24h-memory.png")

        # 항목 단추
        for mid, axis in (("disk_free", "디스크 여유(GB)"), ("cpu", "CPU 사용률(%)"), ("commit", "커밋 차지 비율(%)")):
            d.ev("document.getElementById('hist-metric-%s').click();1" % mid)
            time.sleep(0.6)
            s = page_state(d)
            check(isinstance(s, dict) and s["axis"] == axis and s["points"] > 0, "(b) 항목 [%s] → 축 '%s', 점 있음" % (mid, axis), s)
            if mid == "disk_free":
                RESULTS["png_24h_disk"] = grab_card(app, d, evid, "s7-card-24h-disk.png")
        # 기간 단추
        for rng, bucket in (("7d", 3_600_000), ("30d", 21_600_000)):
            d.ev("document.getElementById('hist-range-%s').click();1" % rng)
            s = wait_range(d, rng)
            okr = isinstance(s, dict) and s["bucket"] == bucket and s["points"] > 0
            if okr:
                cnt = len({(t - s["from"]) // bucket for t in stamps if s["from"] <= t < s["to"]})
                okr = s["points"] == cnt
            check(okr, "(b) 기간 [%s] → 칸 %d ms, 점 수 = DB 의 표본 있는 칸 수" % (rng, bucket), s)
        RESULTS["png_30d_memory"] = grab_card(app, d, evid, "s7-card-30d-memory.png")
        pressed = d.ev("JSON.stringify(['hist-range-24h','hist-range-7d','hist-range-30d'].map(function(i){return document.getElementById(i).getAttribute('aria-pressed')}))")
        check(pressed == ["false", "false", "true"], "(b) 눌린 단추 표시(aria-pressed)", pressed)

        # 발표 모드 → 모드 이름 가림
        app.command("set presentation_mode=on", settle=1.5)
        d.ev("document.getElementById('hist-range-7d').click();1")
        time.sleep(0.3)
        d.ev("document.getElementById('hist-range-24h').click();1")
        s = wait_range(d, "24h")
        check(isinstance(s, dict) and s["pres"] and CANARY_MODE not in s["runs"] and " · 모드" in s["runs"],
              "(b) 발표 모드: 모드 이름 '모드' + 안내 보임", s and s.get("runs"))
        RESULTS["png_24h_presentation"] = grab_card(app, d, evid, "s7-card-24h-presentation.png")
        app.command("set presentation_mode=off", settle=1.0)

        # (c) CSV — 시험 전용 저장 경로
        target = outdir / "s7-export.csv"
        n = len(app.events_lines())
        app.command("dashboard history-save-path " + str(target), settle=0.5)
        check(app.wait_event("dashboard-history test-save-path set=true", timeout=8, since=n) is not None, "(c) 시험 저장 경로 받음")
        n = len(app.events_lines())
        t_click = int(time.time() * 1000)
        d.ev("document.getElementById('hist-export').click();1")
        ok, v = d.wait_js("document.getElementById('hist-export-status').textContent", "저장했습니다: s7-export.csv", timeout=30)
        t_done = int(time.time() * 1000)
        check(ok, "(c) 결과 줄 '저장했습니다: s7-export.csv'(파일 이름만)", v)
        line = app.wait_event("dashboard-history export ok", timeout=10, since=n) or ""
        check(app.wait_event("save-dialog skipped (test path)", timeout=3, since=n) is not None, "(c) 시험 모드: 대화상자 대신 시험 경로")
        samples = int(winlib.field(line, "samples") or -1)
        events = int(winlib.field(line, "events") or -1)
        data = target.read_bytes() if target.exists() else b""
        check(data[:3] == b"\xef\xbb\xbf", "(c) UTF-8 BOM")
        text = data[3:].decode("utf-8", errors="replace")
        lines = [x for x in text.split("\r\n") if x]
        check(lines and lines[0] == COLUMNS, "(c) 머리 줄 = 03 열 순서", lines[:1])
        check("\n" not in text.replace("\r\n", ""), "(c) 줄 끝 CRLF")
        n_s = sum(1 for x in lines if x.startswith("sample,"))
        n_e = sum(1 for x in lines if x.startswith("event,"))
        check(n_s == samples and n_e == events and samples > 600 and events >= 3, "(c) 행 수 = 앱 기록(표본 %d · 이벤트 %d)" % (samples, events), (n_s, n_e))
        check(sum(1 for x in lines if ",glitch_marker," in x) == 3, "(c) 끊김 표시 이벤트 3행(앱이 쓴 다른 어휘 kind 행도 같이 실린다)")
        # 창 = [to - 24h, to), to = 내보낸 순간이 든 5분 칸의 끝(코어 `Window::ending_at`). 내보낸 순간은 클릭~결과 사이 — 두 끝으로 셈
        def in_window(at):
            to = (at // (5 * MIN) + 1) * (5 * MIN)
            return sum(1 for t in stamps if to - 24 * 60 * MIN <= t < to)
        want = {in_window(t_click), in_window(t_done)}
        check(n_s in want, "(c) 표본 행 = DB 의 같은 창(24시간, 5분 칸 경계) 표본 수 %s" % sorted(want), n_s)
        hits = [c for c in CANARIES if c.encode("utf-8") in data]
        check(not hits, "(c) 카나리(모드 이름·메모·경로·subject) 0", hits)
        check(any(x.startswith("event,") and ",glitch_marker,warn,user," in x and '""source"":""hotkey""' in x and "symptom" not in x
                  for x in lines), "(c) 규칙 밖 행 = 허용 키·값만(source) 남음")
        check(not any(p.name.endswith(".pcdeck-tmp") for p in outdir.iterdir()), "(c) 임시 파일 없음(이름 바꾸기 완료)")
        check(str(outdir) not in app.events_text(), "(c) events.log 에 저장 경로 없음")
        # 데이터 폴더 안 거부
        inside = app.home / "s7-inside.csv"
        app.command("dashboard history-save-path " + str(inside), settle=0.5)
        d.ev("document.getElementById('hist-export').click();1")
        ok, v = d.wait_js("document.getElementById('hist-export-status').textContent", "pcdeck 데이터 폴더 안에는 저장할 수 없습니다", timeout=20)
        check(ok and not inside.exists(), "(c) 데이터 폴더 안 → 거부 문구, 파일 없음", v)
        app.command("dashboard history-save-path ", settle=0.5)

        # (d) 실제 저장 대화상자
        if do_dialog:
            n = len(app.events_lines())
            d.ev("document.getElementById('hist-export').click();1")
            dlg = find_dialog(app.pid, "기록 CSV 저장", timeout=15)
            check(dlg is not None, "(d) 표준 저장 대화상자 '기록 CSV 저장' 이 뜬다")
            if dlg:
                owner = user32.GetWindow(dlg["hwnd"], 4)  # GW_OWNER
                check(owner == dash_hwnd(app), "(d) 대화상자 주인 = 대시보드 창", (owner, dash_hwnd(app)))
                busy = d.call("history.export_csv", {"range": "24h"}, timeout=10)
                check((busy.get("err") or {}).get("code") == "BUSY" and (busy.get("err") or {}).get("message_ko") == "이미 저장 위치를 고르는 중입니다",
                      "(d) 대화상자가 열린 동안 두 번째 내보내기 = BUSY", busy)
                # 대화상자는 캡처하지 않는다 — 셸 대화상자는 이 PC 사용자의 폴더·파일 이름을 보여 준다(증거에 남기지 않음). 창 이름·주인만 본다
                time.sleep(0.8)
                user32.PostMessageW(dlg["hwnd"], 0x0111, 2, 0)  # WM_COMMAND IDCANCEL — 이 시험이 띄운 앱의 대화상자만
                ok, v = d.wait_js("document.getElementById('hist-export-status').textContent", "저장을 취소했습니다", timeout=15)
                if not ok and find_dialog(app.pid, "기록 CSV 저장", timeout=1):
                    user32.PostMessageW(dlg["hwnd"], 0x0010, 0, 0)  # WM_CLOSE
                    ok, v = d.wait_js("document.getElementById('hist-export-status').textContent", "저장을 취소했습니다", timeout=10)
                check(ok, "(d) 취소 → '저장을 취소했습니다'", v)
                check(app.wait_event("save-dialog canceled", timeout=5, since=n) is not None, "(d) 앱 기록: 대화상자 취소")
        app.command("dashboard close", settle=1.0)
    finally:
        RESULTS["exit"] = app.quit()
        RESULTS["events_tail"] = app.events_text()[-3000:]
        app.cleanup()


def main():
    ap = argparse.ArgumentParser()
    ap.add_argument("--exe", default=str(REPO / "target" / "release" / "pcdeck.exe"))
    ap.add_argument("--no-dialog", action="store_true")
    a = ap.parse_args()
    hygiene.require_free_disk(what="R7 S7 나의 기록")
    stamp = winlib.stamp()
    temp = pathlib.Path(os.environ["TEMP"]).resolve()
    evid = temp / ("pcdeck-r7s7-evidence-" + stamp)
    evid.mkdir(parents=True)
    outdir = temp / ("pcdeck-r7s7-out-" + stamp)
    hygiene.own(outdir)
    outdir.mkdir(parents=True)
    try:
        run(pathlib.Path(a.exe), evid, outdir, not a.no_dialog)
    finally:
        hygiene.release(outdir)
        fails = [c for c in RESULTS["checks"] if not c["ok"]]
        (evid / "s7-result.json").write_text(json.dumps(RESULTS, ensure_ascii=False, indent=1), encoding="utf-8")
        print("evidence: %s" % evid)
        print("== s7_history: %d PASS / %d FAIL" % (len(RESULTS["checks"]) - len(fails), len(fails)))
    sys.exit(0 if not fails else 1)


if __name__ == "__main__":
    main()
