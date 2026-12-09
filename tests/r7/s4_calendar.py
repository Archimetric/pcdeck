"""R7 S4 앱 연결 실측 — 구글 캘린더(가짜 가져오기만, **실제 네트워크 요청 0**) · 설정 탭 "일정" 칸 · 덱 오늘 일정 · 카나리 · 예약 기록 출처.

  python -I -X utf8 tests/r7/s4_calendar.py [--release <release pcdeck.exe>] [--feature-exe <test-calendar 기능 빌드>] [--only a,b,d]

  (a) release(기능 끔) 새 홈: 설정 탭 "꺼짐" · 주소 칸 저장 → 가려짐·비워짐·"저장됨" · 잘못된 주소 6종 거부 문구 · 앱 프로세스 TCP·UDP 소켓 0(60초,
      `GetExtendedTcpTable`·`GetExtendedUdpTable` 읽기 전용 — tests/r5/t8_app.py 와 같은 방식) · 캘린더 요청 수 0.
  (b) 기능 빌드(`cargo build -j 2 -p pcdeck --features test-calendar` → target/debug/pcdeck.exe): 시험 명령 `calendar inject <파일>` 로 가짜
      일정 파일을 주입(가짜 가져오기 — 네트워크 0) → 켬 → 상태 줄 "연결됨 … 오늘 일정 N개" → 덱 캡처(종일·구글·pcdeck 예약이 섞인 화면) →
      발표 모드 = 제목 가림 → [지우기] → 일정 사라짐·요청 수 그대로.
  (c) 카나리: 주소 글자·일정 제목이 events.log·DB(본체·WAL)·`event_log`·IF-09 응답에 0 (UTF-8·UTF-16).
  (d) 예약 자동 적용·취소 기록 출처 = `schedule`(막대 카운트다운 → `handle_with_auto_source`).

안전: 시험 모드 + %TEMP% 시험 홈(끝나면 정리 — R-018), 주소는 진짜처럼 보이지 않는 가짜(`example%40example.invalid`), 일정 파일은 이 시험이
홈 안에 만든 합성 파일. 실제 구글 주소·사용자의 프로필·~/.claude 를 쓰지 않는다. 증거(PNG·결과)는 %TEMP%\\pcdeck-r7s4-evidence-<시각>\\.
"""

import argparse
import ctypes
import datetime
import json
import os
import pathlib
import re
import sqlite3
import sys
import time

REPO = pathlib.Path(__file__).resolve().parents[2]
if str(REPO) not in sys.path:
    sys.path.insert(0, str(REPO))
from tests.r1 import winlib  # noqa: E402
from tests.r1.winlib import App  # noqa: E402
from tests.r2 import hygiene  # noqa: E402
from tests.r2.common import Dash, ModeReq  # noqa: E402
from tests.r5 import t8_app as t8  # noqa: E402
from tests.r7 import s0_panel as s0  # noqa: E402
from tests.r7.s1_deck import full_text  # noqa: E402

winlib.setup_utf8()
winlib.set_dpi_aware()

FAKE = "https://calendar.google.com/calendar/ical/example%40example.invalid/private-0000/basic.ics"
REJECT_KO = "구글 캘린더의 iCal 비공개 주소만 넣을 수 있습니다"
BAD = {
    "http": "http://calendar.google.com/calendar/ical/example%40example.invalid/private-0000/basic.ics",
    "다른 호스트": "https://calendar.google.com.evil.invalid/calendar/ical/x/basic.ics",
    "쿼리": FAKE + "?x=1",
    "조각": FAKE + "#a",
    "사용자 정보": "https://u@calendar.google.com/calendar/ical/x/basic.ics",
    "IP": "https://142.250.0.1/calendar/ical/x/basic.ics",
}
# 카나리 일정 제목(합성) — 어디에도 남으면 안 된다
T_ALL = "카나리종일일정7Q"
T_MEET = "카나리회의7Q"
T_EVE = "카나리저녁7Q"
CANARIES = [T_ALL, T_MEET, T_EVE, "example%40example.invalid", "private-0000", "example@example.invalid"]
DAY = "2026-11-19"   # 목요일 — 시험 시계로 고정
ARGS = ["--fake-data=normal", "--no-hotkeys", "--test-harness"]

RESULTS = {"checks": [], "notes": []}


def check(ok, name, detail=""):
    RESULTS["checks"].append({"name": name, "ok": bool(ok), "detail": str(detail)[:600]})
    print(("PASS " if ok else "FAIL ") + name + ((" :: " + str(detail)[:300]) if detail and not ok else ""), flush=True)
    return bool(ok)


def note(t):
    RESULTS["notes"].append(t)
    print("NOTE " + t, flush=True)


def ics_text():
    """오늘(2026-11-19) 종일 1 · 09:30~10:00 · 매주 목 19:00 반복(지난주 시작) — 떠 있는 시각(시험 시간대와 무관)."""
    lines = [
        "BEGIN:VCALENDAR", "VERSION:2.0", "PRODID:-//pcdeck test//s4//KO",
        "BEGIN:VEVENT", "UID:s4-allday@example.invalid", "SUMMARY:" + T_ALL, "DTSTART;VALUE=DATE:20261119", "DTEND;VALUE=DATE:20261120", "END:VEVENT",
        "BEGIN:VEVENT", "UID:s4-meet@example.invalid", "SUMMARY:" + T_MEET, "DTSTART:20261119T093000", "DTEND:20261119T100000", "END:VEVENT",
        "BEGIN:VEVENT", "UID:s4-eve@example.invalid", "SUMMARY:" + T_EVE, "DTSTART:20261112T190000", "DTEND:20261112T200000",
        "RRULE:FREQ=WEEKLY;BYDAY=TH;COUNT=10", "END:VEVENT",
        "END:VCALENDAR",
    ]
    return "\r\n".join(lines) + "\r\n"


def start(exe, name, extra=()):
    app = App(exe, name, [*ARGS, *extra])
    app.start()
    s0.winlib_wait_bar(app)
    return app


def open_settings(app):
    d = Dash(app)
    n = len(app.events_lines())
    app.command("dashboard open settings", settle=0.5)
    ok = app.wait_event("dashboard-page-loaded", timeout=30, since=n) is not None
    ok2, last = d.wait_js("(document.getElementById('cal-status')||{}).textContent", None, timeout=1)
    ok3, last = d.wait_js("document.getElementById('cal-status').textContent.indexOf('상태: ')===0", True, timeout=20)
    return d, ok and ok3


def dump_line(app, kind):
    return app.dump().get(kind) or ""


def field(line, key):
    m = re.search(r"\b" + key + r"=(\S+)", line or "")
    return m.group(1) if m else None


def paste_address(d, addr):
    """페이지 입력 칸에 붙여 넣고 [저장] — 사람이 하는 길(시험 명령 원문은 앱이 기록하지 않는다 — `loggable`)."""
    return d.ev("var e=document.getElementById('cal-address');e.value=%s;document.getElementById('cal-save').click();"
                "JSON.stringify({type:e.type,left:e.value.length})" % json.dumps(addr))


# ------------------------------------------------------------------ (a) release

def phase_a(exe):
    out = {}
    app = start(exe, "r7s4-a")
    try:
        d, ok = open_settings(app)
        check(ok, "(a) 설정 탭 열림 + 일정 칸 상태 줄")
        st = d.ev("document.getElementById('cal-status').textContent")
        check(st == "상태: 꺼짐", "(a) 새 홈: 상태 줄 '상태: 꺼짐'", st)
        r = paste_address(d, FAKE)
        check(isinstance(r, dict) and r.get("type") == "password" and r.get("left") == 0, "(a) 저장 누른 즉시 칸 비움 · 가려진 칸", r)
        ok, v = d.wait_js("document.getElementById('cal-saved').textContent", "저장된 주소: 저장됨", timeout=10)
        check(ok, "(a) '저장된 주소: 저장됨'", v)
        check(d.ev("document.getElementById('cal-result').textContent") == "저장됨", "(a) 저장 결과 '저장됨'")
        for kind, bad in BAD.items():
            res = d.call("calendar.set_address", {"address": bad})
            msg = (res.get("err") or {}).get("message_ko")
            check(msg == REJECT_KO, "(a) 잘못된 주소 거부(%s) → 거부 문구" % kind, res)
        status = d.call("calendar.status")
        ok_v = status.get("ok") or {}
        text = json.dumps(status, ensure_ascii=False)
        check(ok_v.get("state") == "off" and ok_v.get("has_address") is True and all(c not in text for c in CANARIES),
              "(a) calendar.status = off·has_address, 주소 없음", ok_v)
        app.command("dashboard close", settle=2.0)
        # 꺼짐 60초: 앱 프로세스 TCP·UDP 소켓 0
        socks_seen = []
        t0 = time.monotonic()
        while time.monotonic() - t0 < 60:
            socks_seen.extend(t8.sockets({app.pid}))
            time.sleep(5)
        out["sockets"] = socks_seen
        check(not socks_seen, "(a) 꺼짐 60초 — 앱 프로세스 TCP·UDP 소켓 0(13회 표본)", socks_seen[:5])
        line = dump_line(app, "calendar")
        out["dump"] = line
        check(field(line, "requests") == "0" and field(line, "state") == "off", "(a) 캘린더 요청 수 0", line)
        return out
    finally:
        out["exit"] = app.quit()
        out["events"] = app.events_text()
        canary_scan(app, "a")
        app.cleanup()


# ------------------------------------------------------------------ (b)(c) 기능 빌드

def canary_scan(app, tag):
    """(c) events.log · DB 본체·WAL · event_log 에 주소·제목 0 (UTF-8·UTF-16LE). 앱이 끝난 뒤 부른다."""
    files = [app.home / "events.log"] + [p for p in app.home.glob("*.db*")] + [p for p in app.home.glob("**/*.log")]
    hits = []
    for f in set(files):
        if not f.is_file():
            continue
        data = f.read_bytes()
        for c in CANARIES:
            if c.encode("utf-8") in data or c.encode("utf-16-le") in data:
                hits.append((f.name, c))
    check(not hits, "(c %s) 카나리(주소·일정 제목) — events.log·DB 본체·WAL 0건" % tag, hits)
    dbs = [p for p in app.home.glob("*.db") if p.is_file()]
    for db in dbs:
        try:
            con = sqlite3.connect("file:%s?mode=ro" % db, uri=True)
            rows = con.execute("select coalesce(detail_json,'') from event_log").fetchall()
            con.close()
            bad = [r for r in rows if any(c in r[0] for c in CANARIES)]
            check(not bad, "(c %s) event_log 카나리 0 (%d행)" % (tag, len(rows)), bad[:3])
        except sqlite3.Error as e:
            note("event_log 읽기 실패 %s: %s" % (db.name, e))


def phase_b(exe, evid):
    out = {}
    app = start(exe, "r7s4-b")
    try:
        ics = app.home / "s4-fixture.ics"
        ics.write_bytes(ics_text().encode("utf-8"))
        app.command("set capture_exclude=0", settle=1.0)
        n = len(app.events_lines())
        app.command("clock set %s 09:00:00" % DAY, settle=0.5)
        check(app.wait_event("clock set ok=true", timeout=8, since=n) is not None, "(b) 시험 시계 09:00")
        req = ModeReq(app)
        rep = req("modes.save", {"preset": {"name": "시험 수업", "kind": "custom", "triggers": [{"type": "schedule", "param": "days=4;at=10:00;before=0"}]}})
        check(rep is not None and "ok" in rep, "(b) pcdeck 예약 모드 저장(10:00)", rep)
        n = len(app.events_lines())
        app.command("calendar inject %s" % ics, settle=0.5)   # 명령 원문은 앱이 기록하지 않는다
        check(app.wait_event("calendar-inject bytes=Some(", timeout=8, since=n) is not None, "(b) 가짜 일정 파일 주입(기능 빌드 시험 명령)")
        d, ok = open_settings(app)
        check(ok, "(b) 설정 탭 열림")
        paste_address(d, FAKE)
        d.wait_js("document.getElementById('cal-saved').textContent", "저장된 주소: 저장됨", timeout=10)
        # 켬 — 페이지의 켬/끔 상자(config.set → 본체 반영 → ack)
        d.ev("var c=document.getElementById('in-calendar_google_enabled');c.checked=true;c.dispatchEvent(new Event('change'));1")
        ok, v = d.wait_js("document.getElementById('st-calendar_google_enabled').textContent.indexOf('적용됨')===0", True, timeout=15)
        check(ok, "(b) 켬 저장 → '적용됨'(ack, 소비 모듈 calendar_reader)", v)
        ok, v = d.wait_js("document.getElementById('cal-status').textContent", "상태: 연결됨 · 마지막 확인 0분 전 · 오늘 일정 3개", timeout=30)
        check(ok, "(b) 상태 줄 '연결됨 · 마지막 확인 0분 전 · 오늘 일정 3개'", v)
        app.command("dashboard close", settle=2.0)
        # 덱: 종일 · 구글 · pcdeck 예약이 섞인 오늘 일정
        win, _ = s0.open_panel_done(app)
        time.sleep(0.6)
        title = full_text(win)
        out["deck_text_has_titles"] = all(t in title for t in (T_ALL, T_MEET))
        check("종일 " + T_ALL + " · 구글" in title, "(b) 덱: 종일 일정 = '종일' + 출처 '구글'", title[-500:])
        check("▶ 09:30 " + T_MEET + " · 30분 뒤 · 구글" in title, "(b) 덱: 다음 일정(구글) '▶ 09:30 … · 30분 뒤 · 구글'", title[-500:])
        check("10:00 시험 수업 · pcdeck" in title, "(b) 덱: pcdeck 예약 '10:00 시험 수업 · pcdeck' — 시각 순으로 섞임", title[-500:])
        # R-023: 구글 캘린더가 연결된 상태에서도 [Google 캘린더 열기] 가 있고, 눌러도 캘린더 요청 수가 늘지 않는다(앱은 아무것도 보내지 않음).
        check("오늘 일정 | Google 캘린더 열기" in title, "(b) 덱: 연결된 상태에서도 [Google 캘린더 열기] 단추(접근성 이름)", title[:300])
        req_open = field(dump_line(app, "calendar"), "requests")
        n_open = len(app.events_lines())
        app.command("click deck calendar", settle=1.0)
        got = app.wait_event("google-calendar-open origin=deck url=https://calendar.google.com skipped=test_mode", timeout=6, since=n_open)
        check(got is not None, "(b) [Google 캘린더 열기] → 시험 모드 기록(브라우저 안 엶)", got)
        time.sleep(2)
        check(field(dump_line(app, "calendar"), "requests") == req_open, "(b) [Google 캘린더 열기] 를 눌러도 캘린더 요청 수 그대로", req_open)
        img = s0.grab_panel(app, win)
        png = evid / "deck-calendar.png"
        s0.write_png(png, *s0.mask_outside_round(img, s0.px(s0.num_field(s0.line_with(app.events_lines(), "panel-sys-layout"), "dpi") or 96, 16)))
        out["png"] = str(png)
        bar = full_text(app.window("pcdeck-bar"))
        check("다음 일정 30분" in bar and T_MEET not in bar, "(b) 막대 칩 '다음 일정 30분'(제목 없음)", bar)
        # 발표 모드: 구글 제목 가림(타일·접근성 이름), 모드 이름은 그대로
        app.command("presentation toggle", settle=1.5)
        t2 = full_text(app.window("pcdeck-panel"))
        check(all(t not in t2 for t in (T_ALL, T_MEET, T_EVE)) and "●●● · 구글" in t2 and "시험 수업" in t2,
              "(b) 발표 모드: 구글 일정 제목 '●●●', pcdeck 예약 이름은 그대로", t2[-400:])
        app.command("presentation toggle", settle=1.5)
        req_before = field(dump_line(app, "calendar"), "requests")
        # [지우기] → 일정 사라짐, 요청 수 그대로
        s0.close_panel(app)
        d, ok = open_settings(app)
        d.ev("document.getElementById('cal-clear').click();1")
        ok, v = d.wait_js("document.getElementById('cal-result').textContent", "주소를 지웠습니다", timeout=10)
        check(ok, "(b) [지우기] → '주소를 지웠습니다'", v)
        ok, v = d.wait_js("document.getElementById('cal-status').textContent", "상태: 주소가 없습니다", timeout=10)
        check(ok, "(b) 지운 뒤 상태 '주소가 없습니다'", v)
        status = d.call("calendar.status")
        check(all(c not in json.dumps(status, ensure_ascii=False) for c in CANARIES), "(c b) IF-09 calendar.status 응답에 주소·제목 0", status)
        app.command("dashboard close", settle=1.5)
        time.sleep(4)
        line = dump_line(app, "calendar")
        check(field(line, "requests") == req_before and field(line, "today") == "0", "(b) 지운 뒤 요청 수 그대로·오늘 일정 0", (req_before, line))
        win, _ = s0.open_panel_done(app)
        t3 = full_text(win)
        check(T_ALL not in t3 and T_MEET not in t3 and re.search(r"10:00 시험 수업 · (60분 뒤 · )?pcdeck", t3) is not None, "(b) 지운 뒤 덱: 구글 일정 사라지고 예약만", t3[-300:])
        check("오늘 일정 | Google 캘린더 열기" in t3, "(b) 주소를 지운 뒤(연결 안 됨)에도 덱에 [Google 캘린더 열기] 가 보임", t3[:300])
        s0.close_panel(app)
        return out
    finally:
        out["exit"] = app.quit()
        canary_scan(app, "b")
        app.cleanup()


# ------------------------------------------------------------------ (d) 예약 자동 적용 기록 출처

def phase_d(exe):
    out = {}
    app = start(exe, "r7s4-d")
    try:
        n = len(app.events_lines())
        app.command("clock set %s 09:59:30" % DAY, settle=0.5)
        app.wait_event("clock set ok=true", timeout=8, since=n)
        req = ModeReq(app)
        rep = req("modes.save", {"preset": {
            "name": "시험 자동", "kind": "custom", "auto_apply": True, "countdown_sec": 5,
            "triggers": [{"type": "schedule", "param": "days=4;at=10:00;before=0"}],
            "items": [{"item_type": "close_app", "exe_name": "pcdeck-s4-not-running.exe", "restore_policy": "none"}]}})
        check(rep is not None and "ok" in rep, "(d) 자동 적용 예약 모드 저장", rep)
        n = len(app.events_lines())
        app.command("clock advance 40", settle=0.3)  # 10:00:10 — 예약 시각
        check(app.wait_event("mode-trigger-schedule", timeout=10, since=n) is not None, "(d) 예약 알림")
        done = app.wait_event("mode-countdown-done", timeout=20, since=n)
        check(done is not None and "schedule=true" in done, "(d) 카운트다운 끝(예약)", done)
        started = app.wait_event("mode-apply-start", timeout=10, since=n)
        check(started is not None and "source=schedule" in started, "(d) 자동 적용 = 출처 schedule 로 작업 줄에", started)
        time.sleep(4)
        runs = req("modes.runs", {"limit": 5})
        rows = ((runs or {}).get("ok") or {}).get("runs") or []
        srcs = [r.get("trigger_source") for r in rows]
        out["runs"] = srcs
        check(rows and rows[0].get("trigger_source") == "schedule", "(d) mode_runs.trigger_source = schedule", srcs)
        return out
    finally:
        out["exit"] = app.quit()
        app.cleanup()


def main():
    ap = argparse.ArgumentParser()
    ap.add_argument("--release", default=str(REPO / "target" / "release" / "pcdeck.exe"))
    ap.add_argument("--feature-exe", default=str(REPO / "target" / "debug" / "pcdeck.exe"))
    ap.add_argument("--only", default=None)
    a = ap.parse_args()
    hygiene.require_free_disk(what="R7 S4 앱 연결 실측")
    stamp = datetime.datetime.now().strftime("%Y%m%d-%H%M%S")
    evid = pathlib.Path(os.environ.get("TEMP", ".")).resolve() / f"pcdeck-r7s4-evidence-{stamp}"
    evid.mkdir(parents=True)
    only = set(a.only.split(",")) if a.only else None
    want = lambda k: only is None or k in only  # noqa: E731
    print("증거 폴더:", evid, flush=True)
    try:
        if want("a"):
            RESULTS["a"] = phase_a(pathlib.Path(a.release))
        if want("b"):
            RESULTS["b"] = phase_b(pathlib.Path(a.feature_exe), evid)
        if want("d"):
            RESULTS["d"] = phase_d(pathlib.Path(a.release))
    finally:
        for k in ("a",):
            if k in RESULTS:
                RESULTS[k].pop("events", None)
        (evid / "result.json").write_text(json.dumps(RESULTS, ensure_ascii=False, indent=1, default=str), encoding="utf-8")
        fails = [c["name"] for c in RESULTS["checks"] if not c["ok"]]
        print(f"== R7-S4: {len(RESULTS['checks']) - len(fails)} PASS / {len(fails)} FAIL · 증거 {evid}", flush=True)
        for f in fails:
            print("  - " + f, flush=True)
    return 1 if fails else 0


if __name__ == "__main__":
    sys.exit(main())
