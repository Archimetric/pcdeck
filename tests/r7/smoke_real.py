"""R7 운영 경로 연기 시험 — release `pcdeck.exe` 를 **실제 공급자**(음악 `MediaHandle::start_system`·캘린더 `CalendarHandle::start_system`
(꺼짐 기본값 — 요청 0)·실제 자원 수집기)로, 그러나 **시험 모드 + 새 가짜 홈**(%TEMP%)에서 띄운다. 사용자의 운영 프로필(%LOCALAPPDATA%)은
읽지도 쓰지 않는다(RG5).

  python -I -X utf8 tests/r7/smoke_real.py [--exe <release pcdeck.exe>] [--seconds 60]

순서: 막대 뜸 → 덱 열기·고정 → N초 유지(프로세스 살아 있음·events.log 오류/패닉 0·앱 프로세스 소켓 표에 외부 연결 0) → 덱 캡처(저장소 밖 —
실제 프로그램 이름이 찍힌다) → 대시보드 열고 닫기 → 정상 종료(종료 코드 0, 남은 프로세스 0) → 가짜 홈 정리.

음악: 실제 세션이 마침 있으면 "있음/없음" 만 기록하고 **조작하지 않는다**. 곡 제목은 출력·저장하지 않는다(앱도 기록하지 않는다 — dump 의
스냅숏은 글자 수만). 브라우저를 열지 않는다([YouTube Music 열기]를 누르지 않는다). 강제 종료 없음.
"""

import argparse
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
from tests.r5 import t8_app as t8  # noqa: E402
from tests.r7 import s0_panel as s0  # noqa: E402

winlib.setup_utf8()
winlib.set_dpi_aware()

RESULTS = {"checks": [], "notes": []}
# events.log 에 나오면 실패로 보는 표시(패닉·공급자 시작 실패·작업 스레드 오류)
BAD = re.compile(r"panic|panicked|media-start-failed|calendar-start-failed|STATUS_ACCESS_VIOLATION|command-error|dashboard-open-failed|"
                 r"register-class-failed|main-window-create-failed|bar-create-failed")


def check(ok, name, detail=""):
    RESULTS["checks"].append({"name": name, "ok": bool(ok), "detail": str(detail)[:500]})
    print(("PASS " if ok else "FAIL ") + name + ((" :: " + str(detail)[:300]) if detail and not ok else ""), flush=True)
    return bool(ok)


def note(t):
    RESULTS["notes"].append(t)
    print("NOTE " + t, flush=True)


def alive(pid):
    r = subprocess.run(["tasklist", "/FO", "CSV", "/NH", "/FI", f"PID eq {pid}"], capture_output=True)
    return f'"{pid}"' in r.stdout.decode("utf-8", errors="replace")


def bad_lines(app):
    return [ln for ln in app.events_lines() if BAD.search(ln)]


def main():
    ap = argparse.ArgumentParser()
    ap.add_argument("--exe", default=str(REPO / "target" / "release" / "pcdeck.exe"))
    ap.add_argument("--seconds", type=int, default=60)
    a = ap.parse_args()
    hygiene.require_free_disk(what="R7 운영 경로 연기 시험")
    stamp = datetime.datetime.now().strftime("%Y%m%d-%H%M%S")
    evid = pathlib.Path(os.environ.get("TEMP", ".")).resolve() / f"pcdeck-r7smoke-evidence-{stamp}"
    evid.mkdir(parents=True)
    print("증거 폴더:", evid, flush=True)
    app = App(pathlib.Path(a.exe), "r7-smoke-real", ["--test-harness", "--no-hotkeys", "--test-real-providers"])
    kids_seen = set()
    try:
        app.start(wait_s=30)
        bar = s0.winlib_wait_bar(app, 30)
        check(bar is not None and bar["visible"], "막대 뜸(실제 수집기)", bar and bar["rect"])
        check(app.wait_event("media-started provider=system", timeout=10) is not None, "음악 = 운영 생성자(start_system)")
        cal = app.wait_event("calendar-started provider=system", timeout=10)
        check(cal is not None and "enabled=false" in cal and "state=off" in cal, "캘린더 = 운영 생성자, 꺼짐 기본값", cal)
        app.command("set capture_exclude=0", settle=1.0)
        win, _ = s0.open_panel_done(app)
        check(win is not None and win["visible"], "덱 열림·고정")
        t0 = time.monotonic()
        samples = outside = 0
        while time.monotonic() - t0 < a.seconds:
            samples += 1
            if not alive(app.pid):
                break
            socks = t8.sockets({app.pid})
            out = t8.outside(socks)
            outside += len(out)
            for k in t8.descendants(app.pid):
                kids_seen.add(k)
            time.sleep(5)
        check(alive(app.pid), f"{a.seconds}초 유지 — 프로세스 살아 있음")
        check(outside == 0, f"앱 프로세스 소켓 표 외부 연결 0 ({samples}회 표본)", outside)
        bl = bad_lines(app)
        check(not bl, "events.log 오류·패닉 0", bl[:5])
        d = app.dump()
        media = d.get("media") or ""
        present = "present: true" in media
        RESULTS["media_session_present"] = present
        note("실제 음악 세션: " + ("있음" if present else "없음") + " (조작하지 않음, 제목 기록 안 함)")
        calendar = d.get("calendar") or ""
        check("requests=0" in calendar and "state=off" in calendar, "캘린더 꺼짐 — 요청 0", calendar)
        # 긴 유지(--seconds 1800 등) 동안 덱이 설계대로 닫힐 수 있다 — 전체 화면 양보·막대 숨김·화면 배치 변경(F-01.7, R1 동작).
        # 닫힌 이유를 기록하고 다시 열어 캡처한다(2026-11-19 CTO: 30분 실행에서 사람 없는 사이 닫혀 캡처가 None 으로 죽음).
        if app.window("pcdeck-panel") is None:
            closed = [ln for ln in app.events_lines() if "panel-destroyed reason=" in ln]
            reason = closed[-1].split("reason=", 1)[1].split()[0] if closed else "?"
            RESULTS["deck_closed_during_hold"] = reason
            note(f"유지 중 덱이 닫혀 있었음 — 마지막 닫힌 이유: {reason} (설계 동작이면 정상) → 다시 연다")
            s0.open_panel_done(app)
            app.command("panel pin", settle=0.8)
        img = s0.grab_panel(app, app.window("pcdeck-panel"))
        png = evid / "deck-real.png"
        s0.write_png(png, *s0.mask_outside_round(img, s0.px(s0.num_field(s0.line_with(app.events_lines(), "panel-sys-layout"), "dpi") or 96, 16)))
        RESULTS["png"] = str(png)
        check(png.stat().st_size > 10_000, "덱 캡처(저장소 밖)", png)
        s0.close_panel(app)
        n = len(app.events_lines())
        app.command("dashboard open", settle=0.5)
        check(app.wait_event("dashboard-page-loaded", timeout=40, since=n) is not None, "대시보드 열림")
        time.sleep(2)
        app.command("dashboard close", settle=3.0)
        check(app.window("pcdeck-dashboard") is None or not app.window("pcdeck-dashboard")["visible"], "대시보드 닫힘")
        check(not bad_lines(app), "끝까지 events.log 오류·패닉 0", bad_lines(app)[:5])
    finally:
        pid = app.proc.pid if app.proc else None
        code = app.quit(timeout=30)
        RESULTS["exit_code"] = code
        check(code == 0, "정상 종료 코드 0", code)
        time.sleep(2)
        left = [p for p in ([pid] if pid else []) + sorted(kids_seen) if alive(p)]
        check(not left, "남은 프로세스 0(앱·자식)", left)
        app.cleanup()
        (evid / "result.json").write_text(json.dumps(RESULTS, ensure_ascii=False, indent=1, default=str), encoding="utf-8")
        fails = [c["name"] for c in RESULTS["checks"] if not c["ok"]]
        print(f"== R7 smoke_real: {len(RESULTS['checks']) - len(fails)} PASS / {len(fails)} FAIL · 증거 {evid}", flush=True)
        for f in fails:
            print("  - " + f, flush=True)
    return 1 if fails else 0


if __name__ == "__main__":
    sys.exit(main())
