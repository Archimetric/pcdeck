"""R2b AC-50 실앱 검증 - 타이머가 재시작을 넘어 벽시계 기준으로 이어지고, 끝나면 막대 알림이 한 번만 뜬다 (F-10.1).

흐름 (시험 홈 = 새 %TEMP% 폴더, --fake-data=normal 로 막대 값 고정 - 다시 그리기 수를 타이머만 바꾸게):
  A. 패널 [25분] 을 누른다(시험 제어 `click panel 25분` - WM_LBUTTONUP 게시, 사람이 누를 때와 같은 창 프로시저 길)
     -> 막대 "남은 25분", DB running 1행 -> quit
  B. "12분 뒤 재시작" 재현: 꺼진 동안 DB 의 started_at_ms·ends_at_ms 를 12분 앞당김 -> 재시작 -> 막대 "남은 13분", 만료 0
     + 분 경계 다시 그리기: 다음 표시 변화 시각까지 기다려 막대 다시 그리기 횟수가 정확히 1 늘었는지(1초마다 그리지 않음) -> quit
  C. 꺼진 동안 ends_at_ms 를 지난 값으로 -> 재시작 -> timer-expired 1회 + 말풍선(rule=timer_done) + 막대 "타이머 끝", DB done
     -> 말풍선 [닫기] -> 막대 끝남 표시 사라짐 -> quit
  D. 다시 재시작 -> timer-expired 0회, 막대 타이머 없음 -> quit
  E. 발표 모드(F-01.15): 새 25분 타이머 -> quit -> 지난 값으로 + presentation_mode=on -> 재시작 -> timer-expired 1회,
     말풍선 없음(bubble-skipped why=presentation_mode_color_only), 막대 "●"(주의 색 점) -> quit
  F. 띄운 pcdeck 남은 것 0

사용 (저장소 루트에서): python -I -X utf8 tests/r2b/ac50_timer.py [--exe <pcdeck.exe>] [--skip-redraw]
    준비: cargo build --release -p pcdeck
"""

import json
import pathlib
import re
import sys
import time

REPO = pathlib.Path(__file__).resolve().parents[2]
if str(REPO) not in sys.path:
    sys.path.insert(0, str(REPO))
from tests.r2 import common  # noqa: E402
from tests.r2b import r2b_app as h  # noqa: E402

HOME = common.TEMP / f"pcdeck-r2b-ac50-home-{common.stamp()}"
REDRAWS_RE = re.compile(r" redraws=(\d+)")


def bar_text(app):
    return h.wintext_of(app.dump(), "dump bar ")


def bar_redraws(lines):
    l = h.line_with(lines, "dump bar ")
    m = REDRAWS_RE.search(l or "")
    return int(m.group(1)) if m else None


def widgets_line(lines):
    return h.line_with(lines, "dump widgets ") or ""


def shift_running(app, delta_ms, what):
    """꺼진 동안: 진행 중 행의 시작·종료 시각을 delta 만큼 옮긴다."""
    con = app.db()
    try:
        n = con.execute(
            "UPDATE widget_timers SET started_at_ms = started_at_ms + ?, ends_at_ms = ends_at_ms + ? WHERE state = 'running'",
            (delta_ms, delta_ms)).rowcount
        con.commit()
        row = con.execute("SELECT id, state, duration_ms, started_at_ms, ends_at_ms FROM widget_timers ORDER BY id DESC LIMIT 1").fetchone()
    finally:
        con.close()
    h.check(n == 1, f"{what}: DB running 행 1개 시각 이동({delta_ms} ms)", n)
    print("  DB:", row, flush=True)
    return row


def set_ends_past(app, what):
    con = app.db()
    try:
        past = h.now_ms() - 2 * h.MINUTE_MS
        n = con.execute(
            "UPDATE widget_timers SET ends_at_ms = ?, started_at_ms = ? - duration_ms WHERE state = 'running'", (past, past)).rowcount
        con.commit()
    finally:
        con.close()
    h.check(n == 1, f"{what}: DB 종료 시각을 2분 전으로", n)


def db_rows(app):
    con = app.db()
    try:
        return con.execute("SELECT id, state, remaining_ms FROM widget_timers ORDER BY id").fetchall()
    finally:
        con.close()


def count(lines, needle):
    return sum(1 for l in lines if needle in l)


def main():
    if not h.check(h.EXE.exists(), f"실행 파일 있음 {h.EXE}"):
        return 1
    app = h.App(HOME, ["--fake-data=normal"])
    pids = []
    try:
        print("== A. 패널 [25분] -> 막대 '남은 25분'", flush=True)
        app.start("A")
        pids.append(app.proc.pid)
        app.cmd("panel open", 1.2)
        app.mark()
        app.cmd("click panel 25분", 1.0)
        line = app.wait("timer-command cmd=widgets.timer.start origin=panel", 8)
        h.check(line is not None and '"running"' in line and str(25 * h.MINUTE_MS) in line, "A: 패널 [25분] -> 25분 타이머 running", line)
        app.cmd("panel close", 0.8)
        t = bar_text(app)
        print("  막대:", t, flush=True)
        h.check(t is not None and "남은 25분" in t, "A: 막대 창 텍스트 '남은 25분'", t)
        h.check(app.quit() == 0, "A: quit -> 종료 코드 0")
        rows = db_rows(app)
        h.check(len(rows) == 1 and rows[0][1] == "running", "A: DB widget_timers = running 1행", rows)

        print("== B. 12분 뒤 재시작(시각을 12분 앞당김) -> '남은 13분'", flush=True)
        shift_running(app, -12 * h.MINUTE_MS, "B")
        app.start("B")
        pids.append(app.proc.pid)
        lines = app.dump()
        t = h.wintext_of(lines, "dump bar ")
        w = widgets_line(lines)
        print("  막대:", t, flush=True)
        print("  위젯:", w[w.find("dump widgets"):], flush=True)
        h.check(t is not None and "남은 13분" in t, "B: 막대 '남은 13분'(시각 기준으로 이어짐)", t)
        h.check("display_min=Some(13)" in w, "B: 표시 분 13", w)
        h.check(count(app.run_lines(), "timer-expired") == 0, "B: 끝나지 않았으니 만료 알림 0")
        if "--skip-redraw" not in h.ARGS:
            # 분 경계 다시 그리기: 다음 표시 변화까지 기다려 다시 그리기 수가 +1 인지 (1초 타이머가 아님)
            m = re.search(r"next_wake_ms=Some\((\d+)\)", w)
            wake = int(m.group(1)) if m else None
            r0 = bar_redraws(lines)
            h.check(wake is not None and 0 < wake <= h.MINUTE_MS, "B: 다음 깨우기 <= 1분", wake)
            if wake is not None and r0 is not None:
                # 표시 변화 직전까지(경계 -3초) 다시 그리기 0, 경계 +3초 뒤 정확히 +1
                before = max(0.0, wake / 1000 - 3.0)
                print(f"  다음 표시 변화까지 {wake} ms - 경계 전 {before:.1f}초 기다림", flush=True)
                time.sleep(before)
                r1 = bar_redraws(app.dump())
                time.sleep(max(0.0, wake / 1000 - before) + 3.0)
                lines2 = app.dump()
                r2 = bar_redraws(lines2)
                t2 = h.wintext_of(lines2, "dump bar ")
                print(f"  다시 그리기 {r0} -> 경계 전 {r1} -> 경계 뒤 {r2}, 막대 {t2}", flush=True)
                h.check(r1 == r0, "B: 분 경계 전에는 다시 그리지 않는다(1초마다 그리지 않음)", (r0, r1))
                h.check(r2 == r0 + 1, "B: 분 경계에서 정확히 한 번 다시 그림", (r0, r2))
                h.check(t2 is not None and "남은 12분" in t2, "B: 경계 뒤 '남은 12분'", t2)
        h.check(app.quit() == 0, "B: quit -> 종료 코드 0")

        print("== C. 종료 시각이 지난 뒤 재시작 -> 만료 알림 한 번", flush=True)
        set_ends_past(app, "C")
        app.start("C")
        pids.append(app.proc.pid)
        run = app.run_lines()
        exp = [l for l in run if "timer-expired" in l]
        print("  ", exp, flush=True)
        h.check(len(exp) == 1 and "reason=startup" in exp[0] and "minutes=25" in exp[0], "C: timer-expired 1회 (시작 때)", exp)
        shown = [l for l in run if "bubble-shown" in l and "rule=timer_done" in l]
        h.check(len(shown) == 1, "C: 막대 알림 말풍선 1회 (rule=timer_done)", [l for l in run if "bubble" in l])
        lines = app.dump()
        t = h.wintext_of(lines, "dump bar ")
        bub = h.wintext_of(lines, "dump bubble id=")
        print("  막대:", t, "\n  말풍선:", bub, flush=True)
        h.check(t is not None and "타이머 끝" in t, "C: 막대 '타이머 끝'", t)
        h.check(bub is not None and "타이머 끝 | 25분 타이머가 끝났습니다 | 닫기" in bub and "1시간 뒤에" not in bub,
                "C: 말풍선 문구 + [닫기]만", bub)
        app.mark()
        app.cmd("click alert 닫기", 1.0)
        h.check(app.wait("timer-done-ack reason=bubble_close", 5) is not None, "C: [닫기] -> 끝남 표시 지움")
        t = bar_text(app)
        h.check(t is not None and "타이머" not in t and "남은" not in t, "C: 막대 ⑤ 자리 사라짐", t)
        h.check(app.quit() == 0, "C: quit -> 종료 코드 0")
        rows = db_rows(app)
        h.check(rows and rows[-1][1] == "done" and rows[-1][2] == 0, "C: DB 행 = done (remaining 0)", rows)

        print("== D. 두 번째 재시작 -> 만료 알림 0", flush=True)
        app.start("D")
        pids.append(app.proc.pid)
        time.sleep(1.5)
        run = app.run_lines()
        h.check(count(run, "timer-expired") == 0, "D: timer-expired 0회", [l for l in run if "timer" in l])
        h.check(not any("bubble-shown" in l for l in run), "D: 말풍선 0회")
        t = bar_text(app)
        h.check(t is not None and "남은" not in t and "타이머" not in t, "D: 막대 타이머 없음", t)

        print("== E. 발표 모드에서 끝나면 말풍선 없이 막대 색 점만 (F-01.15)", flush=True)
        r = app.wreq(51, "widgets.timer.start", {"minutes": 25})
        h.check(r is not None and '"state":"running"' in r, "E: 새 25분 타이머(시험 제어 = 패널과 같은 입구)", r)
        app.cmd("set presentation_mode=on", 1.0)
        h.check(app.quit() == 0, "E: quit -> 종료 코드 0")
        set_ends_past(app, "E")
        app.start("E")
        pids.append(app.proc.pid)
        run = app.run_lines()
        h.check(count(run, "timer-expired") == 1, "E: timer-expired 1회", [l for l in run if "timer" in l])
        h.check(any("bubble-skipped" in l and "rule=timer_done" in l and "presentation_mode_color_only" in l for l in run),
                "E: 말풍선 띄우지 않음(발표 모드 - 색 변화만)", [l for l in run if "bubble" in l])
        lines = app.dump()
        bl = h.line_with(lines, "dump bar ") or ""
        h.check('timer=Some(BarTimer { text: "●", short: None, done: true })' in bl, "E: 막대 ⑤ = 주의 색 점(글자 없음)", bl[bl.find("timer="):][:120])
        h.check(h.line_with(lines, "dump bubble none") is not None, "E: 말풍선 창 없음")
        app.cmd("set presentation_mode=off", 0.8)
        h.check(app.quit() == 0, "E: quit -> 종료 코드 0")
    finally:
        app.ensure_stopped()
    time.sleep(1.0)
    h.check(all(not h.pid_alive(p) for p in pids), f"F: 띄운 pcdeck({pids}) 남은 것 0")
    return h.finish("AC-50")


if __name__ == "__main__":
    sys.exit(main())
