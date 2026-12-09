"""R7-S1 실측 — C안 덱(타일 격자) · 음악 타일(가짜 공급자) · 오늘 일정·예약 알림(주입 시계) · 막대 칩 · 실제 클릭 · 초점 · 유휴 CPU ·
상주 메모리 · 배율 96/120/144 캡처 · 좁은 화면 폭 맞춤.

  python -I -X utf8 tests/r7/s1_deck.py [--real-mouse] [--only capture,bar,clicks,mouse,cpu,cpu_start,mem,narrow,schedule] [--exe <pcdeck.exe>]
                                        [--min-idle <초> [--max-wait <초>]]

  `--min-idle N` (R-023): 창을 띄우는 시험 전체(마우스 단계 포함)를 사용자가 N초 이상 입력이 없을 때만 시작한다(최대 `--max-wait` 초 기다림 —
  기본 1800). 못 기다리면 아무것도 띄우지 않고 종료 코드 2(미실행). 주지 않으면 예전처럼 마우스 단계만 20초·최대 3분.

안전 장치 (05-roadmap RG5, docs/dev/BUILD-TEST-HYGIENE.md):
- 앱은 **시험 모드**로만 띄운다(`tests/r1/winlib.App` — %TEMP%\\pcdeck-r1t6\\r7s1-*\\, 끝나면 정리 R-018). 사용자의 실제 pcdeck 데이터·
  ~/.claude·격리 보관함을 읽지도 쓰지 않는다. Claude 홈은 시험 홈 안의 빈 가짜 폴더를 `--claude-home=` 으로만 준다.
- C: 여유 20 GiB 미만이면 시작을 거부한다(hygiene). 끝내기는 그 홈의 quit 명령으로만(강제 종료 없음).
- **음악**: 시험 모드 앱은 실제 Windows 미디어 세션을 읽지도 누르지도 않는다(가짜 공급자 — `crates/pcdeck/src/media_ui.rs`). 이 시험은
  음악을 틀지 않고 브라우저도 열지 않는다([YouTube Music 열기]는 시험 모드에서 기록만 남긴다).
- **시각**: 예약·오늘 일정은 시험 명령 `clock set|advance` 로 주입한 시각만 쓴다(시험 모드 전용 — 사용자 스위치 아님).
- 증거(PNG·결과 JSON)는 %TEMP%\\pcdeck-r7s1-evidence-<시각>\\ (저장소 밖 — 화면 일부가 들어 있다). 덱 둥근 모서리 밖은 검게 칠한다.
  증거 폴더는 지우지 않는다(확인 뒤 사람이 정리).
- `--real-mouse` 일 때만 실제 마우스가 움직인다: 사용자가 20초 넘게 입력이 없을 때만(최대 3분 기다림), 누를 지점의 맨 위 창이 이
  시험의 덱인지 먼저 확인하고, 끝나면 커서를 원위치로. [대시보드 열기]·[설정]·[+] 는 대시보드 창(WebView2)을 연다 — 바로 닫는다.
"""

import argparse
import ctypes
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
from tests.r2 import hygiene  # noqa: E402
from tests.r2.common import ModeReq  # noqa: E402
from tests.r7 import s0_panel as s0  # noqa: E402

winlib.setup_utf8()
winlib.set_dpi_aware()

# C안 색 (crates/pcdeck/src/theme.rs deck)
GROUND = (0x0c, 0x0e, 0x16)
TILE = (0x16, 0x19, 0x22)
ACCENT = (0xa9, 0xd6, 0xff)
CAUTION_STRONG = (0xff, 0xb8, 0x6b)
FAKE = ["--fake-data=normal", "--no-hotkeys", "--test-harness"]
DECK_W_DIP, DECK_H_DIP = 760, 438
# deck::BUTTON = blend(white, TILE, 18/255) (crates/pcdeck/src/theme.rs) — 단추 바탕 픽셀 확인용
BUTTON = (38, 41, 50)
CALENDAR_OPEN_LOG = "google-calendar-open origin=deck url=https://calendar.google.com skipped=test_mode"
# 마우스 단계가 기다리는 사용자 유휴(초)·최대 대기(초) — main() 이 --min-idle/--max-wait 로 바꾼다
MIN_IDLE_S, MAX_WAIT_S = 20, 180
BROWSER_EXES = {"chrome.exe", "msedge.exe", "firefox.exe", "brave.exe", "opera.exe", "vivaldi.exe", "iexplore.exe", "whale.exe"}

RESULTS = {"checks": [], "notes": []}


def check(ok, name, detail=""):
    RESULTS["checks"].append({"name": name, "ok": bool(ok), "detail": str(detail)[:700]})
    print(("PASS " if ok else "FAIL ") + name + ((" :: " + str(detail)[:400]) if detail else ""), flush=True)
    return bool(ok)


def note(text):
    RESULTS["notes"].append(text)
    print("NOTE " + text, flush=True)


px = s0.px
line_with = s0.line_with
_user32 = ctypes.WinDLL("user32", use_last_error=True)
_user32.GetWindowTextLengthW.argtypes = [ctypes.c_void_p]
_user32.GetWindowTextW.argtypes = [ctypes.c_void_p, ctypes.c_wchar_p, ctypes.c_int]


def full_text(win):
    """창 텍스트 전체(= 접근성 이름). winlib 의 창 정보는 512자에서 자른다 — 덱 이름은 그보다 길다."""
    if not win:
        return ""
    n = _user32.GetWindowTextLengthW(win["hwnd"])
    buf = ctypes.create_unicode_buffer(n + 2)
    _user32.GetWindowTextW(win["hwnd"], buf, n + 2)
    return buf.value


def start(name, claude=True, extra=()):
    app = App(EXE, name, [*FAKE, *extra])
    if claude:
        ch = app.home / "claude-home-fake"
        ch.mkdir()
        app.args.append(f"--claude-home={ch}")
    app.start()
    s0.winlib_wait_bar(app)
    return app


def events_after(app, n, needle, timeout=8.0):
    return app.wait_event(needle, timeout=timeout, since=n)


def open_deck(app):
    """덱 열기 + 고정 + 움직임 끝 줄까지. 반환 (창 정보, 새 줄들)."""
    return s0.open_panel_done(app)


def close_deck(app):
    s0.close_panel(app)


def deck_dump(app):
    d = app.dump()
    return d.get("deck") or "", d.get("panel") or "", d


def parse_buttons(deck_line):
    """`dump deck buttons=[Name@x,y …]` → {이름: (x, y)} (같은 이름이면 처음 것)."""
    m = re.search(r"buttons=\[(.*?)\] tiles=", deck_line or "")
    out = {}
    if not m:
        return out
    for tok in m.group(1).split(" "):
        if "@" not in tok:
            continue
        name, at = tok.rsplit("@", 1)
        x, y = at.split(",")
        out.setdefault(name, (int(x), int(y)))
    return out


def parse_tiles(deck_line):
    """`tiles=[sys=(l,t)-(r,b) WxH …]` → {이름: (l, t, r, b)} (덱 창 좌표)."""
    m = re.search(r"tiles=\[(.*?)\]", deck_line or "")
    return {k: tuple(int(v) for v in vals) for k, *vals in re.findall(r"(\w+)=" + s0.RECT_RX, m.group(1) if m else "")}


def agenda_open_rect(app, lines=None):
    """덱 배치 기록 `panel-deck-layout … agenda_open=(l,t)-(r,b)` (R-023 [Google 캘린더 열기] 단추 — 덱 창 좌표). 가장 마지막 줄."""
    src = app.events_lines() + (list(lines) if lines is not None else [])
    hits = [ln for ln in src if "panel-deck-layout" in ln and "agenda_open=" in ln]
    return s0.rect_field(hits[-1], "agenda_open") if hits else None


def browser_pids():
    """지금 떠 있는 브라우저 프로세스 PID 집합(tasklist — 이름만 본다, 명령줄·경로는 읽지 않는다)."""
    r = subprocess.run(["tasklist", "/FO", "CSV", "/NH"], capture_output=True, timeout=30)
    pids = set()
    for ln in r.stdout.decode("cp949", errors="replace").splitlines():
        parts = [p.strip('"') for p in ln.split('","')]
        if len(parts) >= 2 and parts[0].lower() in BROWSER_EXES and parts[1].isdigit():
            pids.add(int(parts[1]))
    return pids


def new_browser_launches(before):
    """`before` 이후 새로 뜬 브라우저 PID 중 브라우저 스스로 만든 자식(`--type=`)이 아닌 것의 수(= 누가 브라우저를 새로 띄웠나)."""
    new = browser_pids() - before
    n = 0
    for pid in new:
        cmd = subprocess.run(["powershell", "-NoProfile", "-Command",
                              f"(Get-CimInstance Win32_Process -Filter 'ProcessId={pid}').CommandLine"],
                             capture_output=True, timeout=30).stdout.decode("utf-8", errors="replace")
        if "--type=" not in cmd:
            n += 1
    return n


def seed(app, clock="2026-11-19 09:18:00"):
    """오늘 일정·예약 자료: 주입 시각(목요일) + 예약 3개를 가진 사용자 모드 하나. 반환 = 저장 응답."""
    n = len(app.events_lines())
    app.command(f"clock set {clock}", settle=0.5)
    events_after(app, n, "clock set ok=true")
    req = ModeReq(app)
    reply = req("modes.save", {"preset": {
        "name": "시험 예약", "kind": "custom", "auto_apply": False,
        "triggers": [{"type": "schedule", "param": "days=4;at=10:00;before=10"},
                     {"type": "schedule", "param": "days=4;at=08:30"},
                     {"type": "schedule", "param": "days=4;at=14:00;before=5"}]}})
    return reply


# ------------------------------------------------------------------ 캡처·배치

def phase_capture(evid):
    out = {}
    app = start("r7s1-cap")
    try:
        # 기본 설정(캡처 제외 켬): 덱 창에 캡처 제외가 걸린다 · 열어도 전경 창 그대로
        win, lines = open_deck(app)
        created = line_with(app.events_lines(), "panel-created")
        out["panel_created_default"] = created
        check(created and "readback=0x11" in created, "기본 설정에서 덱 캡처 제외 걸림(readback 0x11)", created)
        check(created and "foreground_changed=false" in created, "덱을 열어도 전경 창 그대로(MA_NOACTIVATE)", created)
        img = s0.grab_panel(app, win)
        check(s0.count_near(img, TILE, 0) < 50, "캡처 제외 켬 → 화면 복사에 덱 없음(타일 색 픽셀 거의 0)", s0.count_near(img, TILE, 0))
        close_deck(app)
        n = len(app.events_lines())
        app.command("set capture_exclude=0", settle=1.0)
        app.wait_event("settings-applied", timeout=8, since=n)
        reply = seed(app)
        out["seed_reply"] = reply
        check(reply is not None and reply.get("ok") is not False and "error" not in json.dumps(reply), "예약 3개 모드 저장(IF-09 modes.save)", reply)
        app.command("media fake playing", settle=1.0)
        # 타이머를 돌려 링·mm:ss 가 보이게 (덱 [25분] — 사람이 누르는 것과 같은 창 프로시저 길)
        open_deck(app)
        n = len(app.events_lines())
        app.command("click panel 25분", settle=1.0)
        check(events_after(app, n, "timer-command cmd=widgets.timer.start origin=panel"), "[25분] → 타이머 시작")
        close_deck(app)
        for dpi in (None, 96, 120, 144):
            if dpi:
                n = len(app.events_lines())
                app.command(f"dpi {dpi}", settle=1.0)
                events_after(app, n, "bar-verify stage=settle", timeout=6)
            win, lines = open_deck(app)
            lay = line_with(lines, "panel-sys-layout")
            d = s0.num_field(lay, "dpi")
            tag = f"dpi{d}"
            time.sleep(0.4)
            img = s0.grab_panel(app, win)
            png = evid / f"deck-{tag}.png"
            s0.write_png(png, *s0.mask_outside_round(img, px(d, 16)))
            deck_line, panel_line, _ = deck_dump(app)
            bar = app.window("pcdeck-bar")
            bar_title = full_text(bar)
            res = {"png": str(png), "window": win["rect"], "layout": lay, "deck": deck_line, "bar_title": bar_title}
            w, h = win["rect"][2] - win["rect"][0], win["rect"][3] - win["rect"][1]
            res["size_px"] = (w, h)
            check(abs(w - px(d, DECK_W_DIP)) <= 1 and abs(h - px(d, DECK_H_DIP)) <= 3,
                  f"{tag}: 덱 크기 {w}×{h} = {DECK_W_DIP}×{DECK_H_DIP} DIP (±반올림)", res["size_px"])
            res["ground_px"], res["tile_px"] = s0.count_near(img, GROUND, 0), s0.count_near(img, TILE, 0)
            check(res["ground_px"] > 1000 and res["tile_px"] > 10000, f"{tag}: C안 바탕(#0C0E16)·타일(#161922) 색이 그려짐",
                  (res["ground_px"], res["tile_px"]))
            tiles = parse_tiles(deck_line)
            res["tiles"] = tiles
            check(set(tiles) >= {"sys", "agenda", "music", "timer", "claude", "modes", "programs", "memo", "footer"},
                  f"{tag}: 타일 9개(시스템·오늘 일정·음악·타이머·Claude·작업 모드·프로그램·메모·아래 줄)", sorted(tiles))
            # R-023: 오늘 일정 제목 줄 오른쪽 [Google 캘린더 열기] — 그려졌고(단추 바탕 픽셀), 일정 타일 안에 있고, 접근성 이름이 있다
            ao = agenda_open_rect(app, lines)
            res["agenda_open"] = ao
            at = tiles.get("agenda")
            if check(ao is not None and at is not None, f"{tag}: 덱 배치 기록에 [Google 캘린더 열기] 자리(agenda_open)", ao):
                inside = ao[0] >= at[0] and ao[2] <= at[2] and ao[1] >= at[1] and ao[3] <= at[3]
                check(inside and ao[2] - ao[0] >= px(d, 100), f"{tag}: [Google 캘린더 열기] 가 오늘 일정 타일 안, 폭 100 DIP 이상", (ao, at))
                area = (ao[2] - ao[0]) * (ao[3] - ao[1])
                hits = sum(1 for yy in range(ao[1], ao[3]) for xx in range(ao[0], ao[2]) if s0.near(s0.pixel(img, xx, yy), BUTTON, 1))
                res["agenda_open_button_px"] = (hits, area)
                check(hits >= area * 0.5, f"{tag}: [Google 캘린더 열기] 단추 바탕(#262932)이 그려짐 {hits}/{area}px", (hits, area))
            title = full_text(win)
            res["title_len"] = len(title)
            for needle in ("PC 상태 | 시스템 | 메모리 62% 정상", "커밋 차지 21.5 / 34.7 GB (62%) · 정상", "여유 메모리 최근 5분 최소 0.7 GB",
                           "C: 여유 170 GB", "가장 많이 쓰는 프로그램", "읽을 수 없음 47개", "작업 모드", "타이머 · 남은",
                           "비밀번호나 키는 적지 마세요", "오늘 일정 | Google 캘린더 열기", "▶ 10:00 시험 예약 · 42분 뒤", "08:30 시험 예약 · 끝",
                           "음악", "재생 중", "이전 곡 · 일시정지 · 다음 곡", "Claude Code | Claude 0", "대시보드 열기 · 끊김 표시 · 설정"):
                if not check(needle in title, f"{tag}: 접근성 이름에 '{needle}'", title[-300:]):
                    break
            check("다음 일정 42분" in bar_title and "♪ 시험 곡 제목" in bar_title, f"{tag}: 막대에 '다음 일정 42분'·곡 제목 칩", bar_title)
            # 타이머 링: 강한 주의색이 링 자리에 있다(진행 중 25분 — 거의 꽉 참)
            tt = tiles.get("timer")
            if tt:
                bb = s0.bbox_of(img, tt, CAUTION_STRONG, 8)
                check(bb is not None, f"{tag}: 타이머 링(#FFB86B) 그려짐", bb)
            # 음악 [재생/일시정지] 강조 원(#A9D6FF)
            mt = tiles.get("music")
            if mt:
                check(s0.bbox_of(img, mt, ACCENT, 6) is not None, f"{tag}: 음악 타일 강조색(재생 버튼·이퀄라이저)")
            out[tag] = res
            close_deck(app)
        # 덱이 넓어져도 미리보기 카드가 덱과 겹치지 않음 (카드 자리를 위해 덱을 왼쪽으로 민다 — layout::panel_rect)
        open_deck(app)
        app.command("optimize open", settle=2.0)
        panel, card = app.window("pcdeck-panel"), app.window("pcdeck-mode-card")
        wk = s0.work_area()
        out["card_check"] = {"panel": panel and panel["rect"], "card": card and card["rect"], "work": wk}
        if panel and card and card["visible"]:
            cl, ct, cr, cb = card["rect"]
            pl, pt, pr, pb = panel["rect"]
            inside = cl >= wk[0] and ct >= wk[1] and cr <= wk[2] and cb <= wk[3]
            overlap = cl < pr and pl < cr and ct < pb and pt < cb
            check(inside and not overlap, "미리보기 카드가 작업 영역 안·덱과 안 겹침 (지금 배율 144)", out["card_check"])
        else:
            note(f"미리보기 카드 위치 미확인(카드가 안 보임) {out['card_check']}")
        return out
    finally:
        out["exit"] = app.quit()
        app.cleanup()


# ------------------------------------------------------------------ 막대 칩 (그려졌는가 — 접근성 이름이 아니라 배치 결과)

def phase_bar(evid):
    """막대 R7 칩: 일정만 / 음악만 / 모두(+ 타이머·Claude) — `dump bar … extras_drawn=(일정, 곡)` 과 막대 PNG."""
    out = {}
    app = start("r7s1-bar")
    try:
        app.command("set capture_exclude=0", settle=1.0)
        seed(app)  # 09:18 → "다음 일정 42분"

        def state(tag):
            time.sleep(0.8)
            b = app.dump().get("bar") or ""
            m = re.search(r"extras_drawn=\((true|false), (true|false)\)", b)
            drawn = (m.group(1) == "true", m.group(2) == "true") if m else None
            bar = app.window("pcdeck-bar")
            png = evid / f"bar-{tag}.png"
            s0.write_png(png, *s0.grab_panel(app, bar))
            out[tag] = {"drawn": drawn, "png": str(png), "title": full_text(bar)}
            return drawn

        d = state("agenda-only")
        check(d == (True, False), "막대: 일정 칩만 있을 때 '다음 일정 42분' 이 그려짐", d)
        app.command("clock set 2026-11-19 06:00:00", settle=0.5)  # 다음 일정(08:30)이 60분 밖 → 일정 칩 없음
        app.command("media fake playing", settle=1.2)
        d = state("music-only")
        check(d == (False, True), "막대: 음악 칩만 있을 때 '♪ 곡' 이 그려짐", d)
        app.command("clock set 2026-11-19 09:18:00", settle=0.5)
        open_deck(app)
        app.command("click panel 25분", settle=1.0)
        close_deck(app)
        d = state("all")
        out["all_note"] = f"메모리 + Claude + 타이머 + 일정 + 곡 → 그려진 R7 칩 (일정, 곡) = {d}"
        note(out["all_note"])
        check(d is not None and not (d[1] and not d[0]), "막대: 자리가 모자라면 곡 칩이 일정 칩보다 먼저 빠짐", d)
        return out
    finally:
        out["exit"] = app.quit()
        app.cleanup()


# ------------------------------------------------------------------ 버튼 (게시 클릭 — 모든 종류)

def phase_clicks_posted():
    """`click panel|deck …` = 그 버튼 가운데에 WM_LBUTTONUP 을 게시(사람이 누를 때와 같은 창 프로시저 길). 모든 버튼 종류 한 번씩."""
    out = {}
    app = start("r7s1-click")
    try:
        seed(app)
        app.command("media fake playing", settle=1.0)
        open_deck(app)

        def click(target, label, expect, timeout=6):
            n = len(app.events_lines())
            app.command(f"click {target} {label}", settle=0.6)
            ln = events_after(app, n, expect, timeout)
            check(ln is not None, f"게시 클릭 {target} {label} → {expect}", ln)
            return ln

        click("panel", "25분", "timer-command cmd=widgets.timer.start origin=panel")
        click("panel", "일시정지", "timer-command cmd=widgets.timer.pause origin=panel")
        click("panel", "재개", "timer-command cmd=widgets.timer.resume origin=panel")
        click("panel", "취소", "timer-command cmd=widgets.timer.cancel origin=panel")
        click("panel", "저장", "panel-click button=NoteSave")
        click("deck", "prev", "media-control action=prev origin=deck")
        click("deck", "toggle", "media-control action=toggle origin=deck")
        events_after(app, 0, "media-control-result", 5)
        click("deck", "next", "media-control action=next origin=deck")
        # 재생 중 전체 dump·IF-09 목록: 곡 제목은 기록에 남지 않는다(가림 표시만). 위 [재생/일시정지] 로 멈췄으니 다시 재생으로
        n = len(app.events_lines())
        app.command("media fake playing", settle=0.5)
        events_after(app, n, "media-snapshot available=true present=true status=playing")
        d = app.dump()
        check("(곡 정보 — 기록 안 함)" in (d.get("bar") or ""), "재생 중 dump: 막대 창 텍스트의 곡 칩이 가림 표시로", (d.get("bar") or "")[-300:])
        n = len(app.events_lines())
        app.command('widget req {"v":1,"id":77,"cmd":"widgets.media.list","args":{}}', settle=0.5)
        rep = events_after(app, n, "widget-reply id=77 cmd=widgets.media.list")
        check(rep and "원문 기록 안 함" in rep and "present: true" in rep, "IF-09 widgets.media.list(덱과 같은 입구) — 기록에는 상태만", rep)
        n = len(app.events_lines())
        app.command('widget req {"v":1,"id":78,"cmd":"widgets.media.control","args":{"action":"toggle"}}', settle=0.5)
        rep = events_after(app, n, "widget-reply id=78 cmd=widgets.media.control")
        check(rep and '"queued":' in rep, "IF-09 widgets.media.control → queued", rep)
        app.command("media fake playing", settle=1.2)
        # 발표 모드: 덱 제목·아티스트 "●●●", 막대 곡 칩 없음 (AC-64)
        n = len(app.events_lines())
        app.command("presentation toggle", settle=1.5)
        deck_t = full_text(app.window("pcdeck-panel"))
        bar_t = full_text(app.window("pcdeck-bar"))
        check("시험 곡 제목" not in deck_t and "시험 아티스트" not in deck_t and "음악 | ●●●" in deck_t,
              "발표 모드: 덱 음악 타일 제목·아티스트 가림", deck_t[-400:])
        check("♪" not in bar_t and "발표 모드" in bar_t, "발표 모드: 막대 곡 제목 칩 없음", bar_t)
        app.command("presentation toggle", settle=1.5)
        check("♪ 시험 곡 제목" in full_text(app.window("pcdeck-bar")), "발표 모드를 끄면 곡 칩이 돌아옴")
        n = len(app.events_lines())
        app.command("media fake none", settle=1.0)
        events_after(app, n, "media-snapshot available=true present=false")
        click("deck", "youtube", "youtube-music-open origin=deck url=https://music.youtube.com skipped=test_mode")
        # R-023: [Google 캘린더 열기] — 시험 모드에서는 브라우저를 열지 않고 기록 한 줄만. 주소는 정확히 첫 화면(경로·쿼리 없음).
        before = browser_pids()
        n_cal = len(app.events_lines())
        click("deck", "calendar", CALENDAR_OPEN_LOG)
        time.sleep(3)
        cal_lines = [ln for ln in app.events_lines()[n_cal:] if "google-calendar-open" in ln]
        check(len(cal_lines) == 1 and "ok=" not in cal_lines[0], "[Google 캘린더 열기] 한 번 → 기록 1줄(실제 열기 기록 ok= 없음)", cal_lines)
        launched = new_browser_launches(before)
        out["calendar_new_browser_launches"] = launched
        check(launched == 0, "[Google 캘린더 열기] 시험 모드: 새 브라우저 프로세스 0(자식 --type= 제외)", launched)
        click("deck", "claude", "claude-card-open reason=deck_tile")
        click("deck", "claude", "claude-card-destroyed reason=deck_tile")
        click("panel", "끊김 표시", "action Glitch")
        click("panel", "고정", "panel-pin pinned=false")
        click("panel", "고정", "panel-pin pinned=true")
        click("panel", "수업", "panel-click button=Mode(Builtin(Class))")
        app.command("optimize dump", settle=0.3)
        click("panel", "일괄 최적화", "panel-click button=Optimize")
        click("panel", "대시보드 열기", "dashboard-open-requested tab=home", timeout=10)
        app.command("dashboard close", settle=1.5)
        click("panel", "설정", "dashboard-open-requested tab=settings", timeout=10)
        app.command("dashboard close", settle=1.5)
        click("panel", "+", "dashboard-open-requested tab=modes", timeout=10)
        app.command("dashboard close", settle=1.5)
        # 곡 제목·아티스트가 기록에 없다 (가짜 공급자의 시험 글자도 기록 0 — F-10.3 ⑤)
        log = app.events_text()
        check("시험 곡 제목" not in log and "시험 아티스트" not in log, "events.log 에 곡 제목·아티스트 0건(dump·IF-09 응답 가림 포함)",
              (log.count("시험 곡 제목"), log.count("시험 아티스트")))
        return out
    finally:
        out["exit"] = app.quit()
        app.cleanup()


# ------------------------------------------------------------------ 실제 마우스

def phase_mouse():
    from tests.harness import winmouse
    out = {}
    ok_idle, waited, idle = winlib.wait_user_idle(MIN_IDLE_S, MAX_WAIT_S, poll_s=5)
    if not ok_idle:
        note(f"실제 마우스 미실행 — 사용자가 PC 를 쓰는 중({MAX_WAIT_S:.0f}초 동안 {MIN_IDLE_S:.0f}초 조용한 때 없음, 마지막 유휴 {idle:.0f}초)")
        return {"skipped": True}
    app = start("r7s1-mouse")
    vs = winmouse.virtual_screen()
    original = winmouse.cursor_pos()
    try:
        seed(app)
        app.command("media fake playing", settle=1.0)
        win, _ = open_deck(app)
        hwnd = win["hwnd"]
        fg_before = winlib.foreground_hwnd()
        print("!! 마우스가 움직입니다 - 3초 뒤 시작 (PC 를 만지지 마세요)", flush=True)
        time.sleep(3)

        def real_click(name, expect, focus_ok=True, timeout=5):
            deck_line, _, _ = deck_dump(app)
            btns = parse_buttons(deck_line)
            tiles = parse_tiles(deck_line)
            wr = app.window("pcdeck-panel")["rect"]
            if name == "OpenGoogleCalendar":
                # 덱 dump 의 버튼 표(앱 시험 제어 쪽)에는 없다 — 덱 배치 기록의 단추 자리(덱 창 좌표)로 화면 좌표를 만든다
                ao = agenda_open_rect(app)
                if ao:
                    btns[name] = (wr[0] + (ao[0] + ao[2]) // 2, wr[1] + (ao[1] + ao[3]) // 2)
            if name.startswith("tile:"):
                t = tiles.get(name[5:])
                if not t:
                    note(f"{name} 미실행 — 타일 없음")
                    return
                x, y = wr[0] + (t[0] + t[2]) // 2, wr[1] + t[1] + (t[3] - t[1]) * 3 // 4
            else:
                if name not in btns:
                    note(f"{name} 미실행 — 지금 그 버튼이 없음 ({sorted(btns)})")
                    return
                x, y = btns[name]
            top = winlib.window_at(x, y)
            if not top or top["hwnd"] != hwnd:
                note(f"{name} 미실행 — 그 지점 맨 위 창이 덱이 아님({top and top['cls']})")
                return
            n = len(app.events_lines())
            winmouse.move_exact(x, y, vs)
            time.sleep(0.12)
            winmouse.click_left()
            time.sleep(0.7)
            fg = winlib.foreground_hwnd()
            got = events_after(app, n, expect, timeout) if expect else True
            check(got, f"실제 클릭 {name} → {expect or '동작 없음'}", got)
            check(fg != hwnd, f"실제 클릭 {name}: 덱이 입력 초점을 가져가지 않음", (fg, hwnd))
            if focus_ok:
                check(fg == fg_before, f"실제 클릭 {name}: 전경 창 그대로", (fg, fg_before))

        real_click("tile:sys", None)
        real_click("tile:agenda", None)
        real_click("tile:programs", None)
        real_click("TimerStart(25)", "timer-command cmd=widgets.timer.start origin=panel")
        real_click("TimerPause", "timer-command cmd=widgets.timer.pause origin=panel")
        real_click("TimerResume", "timer-command cmd=widgets.timer.resume origin=panel")
        real_click("TimerCancel", "timer-command cmd=widgets.timer.cancel origin=panel")
        real_click("NoteSave", "panel-click button=NoteSave")
        real_click("Media(Prev)", "media-control action=prev origin=deck")
        real_click("Media(Toggle)", "media-control action=toggle origin=deck")
        real_click("Media(Next)", "media-control action=next origin=deck")
        app.command("media fake none", settle=1.2)
        real_click("OpenYouTubeMusic", "youtube-music-open origin=deck")
        # R-023: 오늘 일정 [Google 캘린더 열기] — 실제 마우스로. 시험 모드라 기록 1줄뿐, 새 브라우저 프로세스 없음
        before = browser_pids()
        n_cal = len(app.events_lines())
        real_click("OpenGoogleCalendar", CALENDAR_OPEN_LOG)
        time.sleep(3)
        cal_lines = [ln for ln in app.events_lines()[n_cal:] if "google-calendar-open" in ln]
        check(len(cal_lines) == 1 and "ok=" not in cal_lines[0], "실제 클릭 [Google 캘린더 열기] → 기록 정확히 1줄(skipped=test_mode)", cal_lines)
        launched = new_browser_launches(before)
        out["calendar_new_browser_launches"] = launched
        check(launched == 0, "실제 클릭 [Google 캘린더 열기]: 새 브라우저 프로세스 0(자식 --type= 제외)", launched)
        real_click("ClaudeTile", "claude-card-open reason=deck_tile")
        real_click("ClaudeTile", "claude-card-destroyed reason=deck_tile")
        real_click("Glitch", "action Glitch")
        real_click("Pin", "panel-pin pinned=false")
        real_click("Pin", "panel-pin pinned=true")
        real_click("Mode(Builtin(Class))", "panel-click button=Mode(Builtin(Class))")
        real_click("Optimize", "panel-click button=Optimize")
        # 대시보드를 여는 버튼 셋: 대시보드 창이 앞에 오는 것은 정상(덱이 초점을 가져가지 않는지만 본다) — 바로 닫는다
        for name, tab in (("Dashboard", "home"), ("Settings", "settings"), ("ModeAdd", "modes")):
            real_click(name, f"dashboard-open-requested tab={tab}", focus_ok=False, timeout=10)
            app.command("dashboard close", settle=2.0)
        # 덱 바깥 1~3 px 실제 클릭이 아래 창으로 + 투명 창 대조군 (정식 하네스)
        winmouse.restore_cursor(*original, vs)
        rect = app.window("pcdeck-panel")["rect"]
        env = dict(os.environ, PCDECK_HOME=str(app.home))
        rc = subprocess.run([sys.executable, "-I", "-X", "utf8", str(REPO / "tests" / "harness" / "clicktest.py"),
                             "--target-rect", ",".join(str(v) for v in rect), "--label", "r7s1-deck", "--countdown", "3"],
                            env=env).returncode
        out["clicktest_rc"] = rc
        check(rc == 0, f"clicktest(덱 바깥 1~3px 실제 클릭 + 투명 창 대조군) 종료 코드 {rc}")
        return out
    finally:
        winmouse.restore_cursor(*original, vs)
        out["exit"] = app.quit()
        app.cleanup()


# ------------------------------------------------------------------ 유휴 CPU

def phase_cpu():
    out = {}
    app = start("r7s1-cpu")
    try:
        time.sleep(3)
        # S0 과 같은 순서: 막대만 10초(시작 직후의 일 — 저장공간 점검 등 — 이 끝나게) → 덱 열기
        out["bar_only_idle_10s"] = s0.cpu_window(app.pid, 10)
        win, lines = open_deck(app)
        out["anim_done"] = line_with(lines, "panel-anim-done")
        time.sleep(1.0)
        # 판정은 30초 창 4개의 중앙값으로 한다(CTO 2026-11-19 실측: 한 창은 0.10~0.62% 로 흔들리고 덱을 닫아도 0.0~0.31% 로
        # 같은 때 튄다 — 앱 전체의 주기 작업과 15.6 ms 해상도 잡음. 창 하나로 0.5% 를 자르면 세 번에 한 번 실패했다).
        # 덱 비용 = 덱 열림 평균 약 0.27% − 닫힘 평균 약 0.10%. 타이머가 계속 도는 결함(T8b F-6 유형)은 가장 큰 창 < 1.5% 로 잡는다.
        windows = [s0.cpu_window(app.pid, 30) for _ in range(4)]
        out["deck_open_idle_30s"] = windows[0]
        out["deck_open_idle_30s_again"] = windows[1]
        out["deck_open_idle_windows_pct"] = [w["one_core_pct"] for w in windows]
        pcts = sorted(out["deck_open_idle_windows_pct"])
        median = round((pcts[1] + pcts[2]) / 2, 3)
        out["deck_open_idle_median_pct"] = median
        check(median < 0.5, f"덱 열고 고정, 진행 중인 것 없음 — 30초 창 4개 유휴 CPU 중앙값 {median}% (한 코어) < 0.5%", out["deck_open_idle_windows_pct"])
        check(pcts[-1] < 1.5, f"덱 열고 고정 — 가장 큰 30초 창 {pcts[-1]}% < 1.5% (계속 도는 타이머 없음)", out["deck_open_idle_windows_pct"])
        live = [ln for ln in app.events_lines() if "panel-live" in ln]
        check(not any("tick=true" in ln or "eq=true" in ln for ln in live), "진행 중인 것이 없으면 1초·이퀄라이저 타이머 없음", live)
        app.command("media fake playing", settle=1.5)
        out["music_playing_10s"] = s0.cpu_window(app.pid, 10)
        note(f"재생 중(이퀄라이저 100 ms + 진행 1초): 10초 CPU {out['music_playing_10s']}")
        app.command("media fake paused", settle=1.5)
        app.command("click panel 25분", settle=1.0)
        out["timer_running_10s"] = s0.cpu_window(app.pid, 10)
        note(f"타이머 진행 중(1초 틱): 10초 CPU {out['timer_running_10s']}")
        app.command("click panel 취소", settle=1.0)
        n = len(app.events_lines())
        time.sleep(1.5)
        live = [ln for ln in app.events_lines() if "panel-live" in ln]
        out["live_lines"] = live
        check(live and "tick=false eq=false" in live[-1], "멈춤·취소 뒤 1초·이퀄라이저 타이머가 멈춤", live[-3:])
        close_deck(app)
        out["paint_stats"] = line_with(app.events_lines(), "panel-paint-stats")
        return out
    finally:
        out["exit"] = app.quit()
        app.cleanup()


def phase_cpu_start():
    """첫 실측의 1.09%(덱 열고 시작 직후 5초부터 30초) 가 시작 직후 일인지 덱 탓인지 가른다: 덱을 열지 않고 시작 2초 뒤부터 30초."""
    out = {}
    app = start("r7s1-cpu0")
    try:
        time.sleep(2)
        out["closed_from_2s_30s"] = s0.cpu_window(app.pid, 30)
        out["closed_next_30s"] = s0.cpu_window(app.pid, 30)
        note(f"덱 닫힘·예열 없음: 시작 2초 뒤 30초 {out['closed_from_2s_30s']} / 그다음 30초 {out['closed_next_30s']}")
        return out
    finally:
        out["exit"] = app.quit()
        app.cleanup()


# ------------------------------------------------------------------ 상주 메모리

def phase_mem(evid):
    out = {}
    for label, open_close in (("never-opened", False), ("after-open-close", True)):
        app = start(f"r7s1-mem-{label}")
        try:
            if open_close:
                seed(app)
                app.command("media fake playing", settle=1.0)
                open_deck(app)
                time.sleep(2)
                close_deck(app)
            time.sleep(3)
            out[label] = s0.memmeter(app, f"r7s1-{label}", 30, evid) or {}
        finally:
            out[label]["exit"] = app.quit()
            app.cleanup()
    for label, r in out.items():
        mib = r.get("private_ws_mib")
        check(mib is not None and mib < 70, f"덱 닫힘 상주 메모리({label}) Private WS {mib} MiB < 70 MiB(합격선) · 상한 100", r)
    return out


# ------------------------------------------------------------------ 좁은 화면

def phase_narrow(evid):
    """배율 주입(`dpi`)으로 작업 영역을 DIP 로 좁힌다: 250% = 4칸 폭 줄임, 400% = 2칸. 덱 좌우가 작업 영역 안인지."""
    out = {}
    app = start("r7s1-narrow")
    try:
        app.command("set capture_exclude=0", settle=1.0)
        wk = s0.work_area()
        for dpi in (240, 384):
            n = len(app.events_lines())
            app.command(f"dpi {dpi}", settle=1.0)
            events_after(app, n, "bar-verify stage=settle", timeout=6)
            win, lines = open_deck(app)
            created = line_with(app.events_lines()[n:], "panel-created")
            m = re.search(r"deck_w=(\d+) deck_h=(\d+) cols=(\d+)", created or "")
            res = {"created": created, "window": win and win["rect"], "work": wk}
            if m and win:
                w, h, cols = (int(v) for v in m.groups())
                ww_dip = (wk[2] - wk[0]) * 96 / dpi
                res.update({"deck_w": w, "deck_h": h, "cols": cols, "work_w_dip": round(ww_dip)})
                want_cols = 4 if ww_dip - 16 >= 640 else 2
                check(cols == want_cols, f"{dpi} DPI: 작업 영역 {ww_dip:.0f} DIP → {want_cols}칸", res)
                l, t, r, b = win["rect"]
                check(l >= wk[0] and r <= wk[2], f"{dpi} DPI: 덱 좌우가 작업 영역 안", (win["rect"], wk))
                if b > wk[3]:
                    note(f"{dpi} DPI: 덱 아래가 작업 영역을 {b - wk[3]} px 넘음(높이 {h} px — 2칸·높은 배율의 한계, 보고서)")
                img = s0.grab_panel(app, {"rect": (l, t, r, min(b, wk[3]))})
                png = evid / f"deck-narrow-dpi{dpi}.png"
                s0.write_png(png, *img)
                res["png"] = str(png)
            out[f"dpi{dpi}"] = res
            close_deck(app)
        return out
    finally:
        out["exit"] = app.quit()
        app.cleanup()


# ------------------------------------------------------------------ 예약 알림 (주입 시계)

def phase_schedule(evid):
    out = {}
    app = start("r7s1-sched")
    try:
        app.command("set capture_exclude=0", settle=1.0)
        reply = seed(app, clock="2026-11-19 09:49:40")
        out["seed_reply"] = reply
        time.sleep(2.5)  # 판정 2초 틱 — 알림 시각(09:50) 전이라 아무것도 안 난다
        check(not any("mode-trigger-schedule" in ln for ln in app.events_lines()), "알림 시각 전에는 예약 알림 없음")
        n = len(app.events_lines())
        app.command("clock advance 30", settle=0.3)  # 09:50:10 — 10:00 의 10분 전을 지남
        fired = events_after(app, n, "mode-trigger-schedule", 8)
        out["fired"] = fired
        check(fired and "at=10:00 before=10" in fired, "주입 시계로 예약 알림 시각을 넘기면 판정이 낸다(기존 2초 틱)", fired)
        shown = events_after(app, n, "mode-bubble-shown kind=trigger", 8)
        check(shown is not None, "기존 트리거 길 → 모드 말풍선 카드(알림만, auto_apply=0)", shown)
        d = app.dump()
        card = d.get("mode-card") or ""
        out["card"] = card
        check("시험 예약 — 예약 시각 10분 전" in card, "카드 제목 = '시험 예약 — 예약 시각 10분 전'(코어 Fired::card_title)", card[:400])
        bar_title = full_text(app.window("pcdeck-bar"))
        check("다음 일정 10분" in bar_title, "막대 칩 '다음 일정 10분'", bar_title)
        # 같은 예약은 한 번만 (시계를 더 옮겨도 다시 안 남)
        n2 = len(app.events_lines())
        app.command("clock advance 60", settle=2.5)
        check(not any("mode-trigger-schedule" in ln for ln in app.events_lines()[n2:]), "같은 (모드, 날짜, 시각) 은 한 번만")
        # [켜기] → 미리보기 (기존 길)
        n3 = len(app.events_lines())
        app.command("click bubble 시험 예약 모드 켜기", settle=1.0)
        out["preview"] = events_after(app, n3, "mode-preview-open", 8)
        check(out["preview"] is not None, "[켜기] → 미리보기 카드", out["preview"])
        # 덱의 오늘 일정 캡처 (다음 일정 강조 줄)
        win, _ = open_deck(app)
        img = s0.grab_panel(app, win)
        png = evid / "deck-schedule.png"
        s0.write_png(png, *s0.mask_outside_round(img, px(s0.num_field(line_with(app.events_lines(), "panel-sys-layout"), "dpi") or 96, 16)))
        out["png"] = str(png)
        title = full_text(app.window("pcdeck-panel"))
        check("▶ 10:00 시험 예약 · 9분 뒤" in title, "덱 오늘 일정: 다음 줄 '▶ 10:00 시험 예약 · 9분 뒤'", title[:400])
        close_deck(app)
        return out
    finally:
        out["exit"] = app.quit()
        app.cleanup()


def main():
    global EXE
    ap = argparse.ArgumentParser()
    ap.add_argument("--exe", default=os.environ.get("PCDECK_EXE") or str(REPO / "target" / "release" / "pcdeck.exe"))
    ap.add_argument("--real-mouse", action="store_true")
    ap.add_argument("--only", default=None, help="capture,bar,clicks,mouse,cpu,cpu_start,mem,narrow,schedule 중 쉼표로")
    ap.add_argument("--min-idle", type=float, default=None, help="창을 띄우는 시험 전체를 사용자 유휴 N초 이상일 때만(미충족이면 종료 코드 2)")
    ap.add_argument("--max-wait", type=float, default=1800, help="--min-idle 을 기다리는 최대 초(기본 1800)")
    a = ap.parse_args()
    global MIN_IDLE_S, MAX_WAIT_S
    if a.min_idle is not None:
        MIN_IDLE_S, MAX_WAIT_S = a.min_idle, a.max_wait
        ok_idle, waited, idle = winlib.wait_user_idle(MIN_IDLE_S, MAX_WAIT_S, poll_s=5)
        if not ok_idle:
            print(f"미실행 — 사용자 유휴 {MIN_IDLE_S:.0f}초가 {MAX_WAIT_S:.0f}초 안에 오지 않음(마지막 유휴 {idle:.0f}초). 창을 띄우지 않았다.", flush=True)
            return 2
    EXE = pathlib.Path(a.exe)
    hygiene.require_free_disk(what="R7-S1 실측")
    stamp = datetime.datetime.now().strftime("%Y%m%d-%H%M%S")
    evid = pathlib.Path(os.environ.get("TEMP", ".")).resolve() / f"pcdeck-r7s1-evidence-{stamp}"
    evid.mkdir(parents=True)
    only = set(a.only.split(",")) if a.only else None
    want = lambda k: only is None or k in only  # noqa: E731
    RESULTS["exe"] = {"name": EXE.name, "size": EXE.stat().st_size,
                      "mtime": datetime.datetime.fromtimestamp(EXE.stat().st_mtime).isoformat(timespec="seconds")}
    RESULTS["evidence_dir"] = str(evid)
    print("증거 폴더:", evid, flush=True)
    try:
        for key, fn in (("capture", lambda: phase_capture(evid)), ("bar", lambda: phase_bar(evid)), ("clicks", phase_clicks_posted), ("schedule", lambda: phase_schedule(evid)),
                        ("narrow", lambda: phase_narrow(evid)), ("cpu", phase_cpu), ("cpu_start", phase_cpu_start), ("mem", lambda: phase_mem(evid))):
            if want(key):
                RESULTS[key] = fn()
        if want("mouse") and a.real_mouse:
            RESULTS["mouse"] = phase_mouse()
        elif want("mouse"):
            note("실제 마우스 단계 미실행(--real-mouse 없음)")
    finally:
        (evid / "result.json").write_text(json.dumps(RESULTS, ensure_ascii=False, indent=1, default=str), encoding="utf-8")
        fails = [c["name"] for c in RESULTS["checks"] if not c["ok"]]
        print(f"== R7-S1: {len(RESULTS['checks']) - len(fails)} PASS / {len(fails)} FAIL · 증거 {evid}", flush=True)
        for f in fails:
            print("  - " + f, flush=True)
    return 1 if any(not c["ok"] for c in RESULTS["checks"]) else 0


EXE = None

if __name__ == "__main__":
    sys.exit(main())
