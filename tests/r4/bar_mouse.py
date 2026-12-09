"""R4-T4a 실제 마우스 시험 (bar_claude.py --real-mouse 에서 부른다) - 오버레이 클릭 흡수 플레이북의 실측 부분.

!! 실제 커서가 움직이고 클릭한다. 누르기 전에 모든 지점을 WindowFromPoint 로 확인해 **이 시험의 pcdeck(PID)·이 시험이 만든 시험 창**
이 아닌 창(다른 앱·다른 pcdeck 인스턴스)이 받을 지점이면 누르지 않는다(INCONCLUSIVE). 사용자가 최근 20초 안에 입력했으면 최대
3분 기다리고, 그래도 쓰는 중이면 실행하지 않는다. 끝나면 커서를 원위치로.

  F1 막대 ③ 칩을 실제로 클릭 -> 카드 열림, clicks.log +1
  F2 카드를 닫은 뒤(시험 제어 [닫기]) 카드가 있던 자리에 시험 창(tkinter, 일반 z 순서)을 놓고 9지점 실제 클릭 -> 시험 창 9/9,
     pcdeck clicks.log 증가 0 (닫힌 카드가 클릭을 삼키지 않음)
  F3 하네스 clicktest.py --target-rect <막대> (막대 바깥 1~3px 10회 + 투명 창 대조군)
"""

import os
import pathlib
import re
import subprocess
import sys
import time

REPO = pathlib.Path(__file__).resolve().parents[2]
if str(REPO) not in sys.path:
    sys.path.insert(0, str(REPO))
from tests.harness import clickplan, winmouse  # noqa: E402
from tests.r4 import bar_common as c  # noqa: E402


def clicks(app):
    p = app.home / "clicks.log"
    return sum(1 for l in p.read_bytes().splitlines() if l.strip()) if p.exists() else None


def wait_idle(min_idle=20, max_wait=180):
    t0 = time.time()
    while time.time() - t0 < max_wait:
        idle = c.user_idle_seconds()
        if idle >= min_idle:
            return True
        print(f"  사용자 입력 {idle:.0f}초 전 - {min_idle}초 조용할 때까지 기다림", flush=True)
        time.sleep(10)
    return False


def bar_state(app):
    lines = app.dump()
    bl = c.line_with(lines, "dump bar ") or ""
    rect = c.rect_of(bl)
    m = re.search(r"claude_span=Some\(\((-?\d+), (-?\d+)\)\)", bl)
    h = re.search(r"dump bar hwnd=0x([0-9a-f]+)", bl)
    return rect, (int(m.group(1)), int(m.group(2))) if m else None, int(h.group(1), 16) if h else 0


def run(app):
    print("== F. 실제 마우스", flush=True)
    if not wait_idle():
        c.note("F 미실행 - 사용자가 PC 를 쓰는 중(3분 동안 20초 조용한 때 없음)")
        return
    vs = winmouse.virtual_screen()
    original = winmouse.cursor_pos()
    print("!! 마우스가 움직입니다 - 3초 뒤 시작 (PC 를 만지지 마세요)", flush=True)
    time.sleep(3)
    try:
        # F1 칩 실제 클릭
        rect, span, bar_hwnd = bar_state(app)
        if not (rect and span):
            c.check(False, "F1: 막대·칩 범위 읽음", (rect, span))
            return
        x, y = rect[0] + (span[0] + span[1]) // 2, (rect[1] + rect[3]) // 2
        owner, opid = c.owner_at(x, y)
        if opid != app.pid or owner != bar_hwnd:
            c.note(f"F1 미실행 - 칩 자리의 맨 위 창이 이 pcdeck 막대가 아님(pid {opid})")
            return
        before = clicks(app)
        app.mark()
        winmouse.move_exact(x, y, vs)
        time.sleep(0.1)
        winmouse.click_left()
        c.check(app.wait("action ClaudeChip", 4) is not None, "F1: 칩 실제 클릭 -> ClaudeChip")
        c.check(app.wait("claude-card-open reason=chip", 4) is not None, "F1: 카드 열림")
        time.sleep(0.4)
        after = clicks(app)
        c.check(before is not None and after is not None and after - before >= 1, f"F1: clicks.log +{(after or 0) - (before or 0)}")
        # 카드 자리
        lines = app.dump()
        cl = c.line_with(lines, "dump claude-card ") or ""
        card_rect = c.rect_of(cl)
        hm = re.search(r"hwnd_dec=(\d+)", cl)
        card_hwnd = int(hm.group(1)) if hm else 0
        if not card_rect:
            c.check(False, "F2: 카드 사각형 읽음", cl[:200])
            return
        app.mark()
        app.cmd("click claude 닫기", 1.0)
        c.check(app.wait("claude-card-destroyed", 4) is not None, "F2: 카드 닫힘")
        # F2 카드가 있던 자리에 시험 창 -> 실제 클릭 9회
        from tests.harness.clickwin import Scene
        l, t, r, b = card_rect
        test_rect = clickplan.Rect(l, t, r, b)
        pts = [clickplan.Pt(l + (r - l) * i // 4, t + (b - t) * j // 4, 0) for i in (1, 2, 3) for j in (1, 2, 3)]
        scene = Scene(test_rect)
        try:
            scene.pump(0.3)
            hits = [c.owner_at(p.x, p.y) for p in pts]
            mine = [h for h in hits if h[1] == app.pid or h[0] == card_hwnd]
            others = [h for h in hits if h[0] != scene.test.hwnd() and h[1] != app.pid]
            c.check(not mine, "F2 사전 점검: 닫은 카드 자리에 이 pcdeck 창 0", mine)
            if others:
                c.note(f"F2 미실행 - 시험 창을 다른 창이 가림 {[winmouse.window_class(h[0]) for h in others]}")
                return
            before = clicks(app)
            for p in pts:
                winmouse.move_exact(p.x, p.y, vs)
                scene.pump(0.06)
                winmouse.click_left()
                scene.pump(0.15)
            scene.pump(0.4)
            matched, extra = clickplan.match_clicks(pts, scene.test.received)
            after = clicks(app)
            print(f"  F2: 시험 창 {matched}/{len(pts)} (기타 {extra}), pcdeck clicks.log +{(after or 0) - (before or 0)}", flush=True)
            c.check(matched == len(pts), f"F2: 닫은 카드 자리 실제 클릭이 아래 시험 창으로 {matched}/{len(pts)}")
            c.check(before is not None and after == before, "F2: pcdeck 이 받은 클릭 0")
        finally:
            scene.destroy()
        # F3 막대 바깥 clicktest (하네스 그대로, 대상 = 이 pcdeck 막대 사각형)
        rect, _, _ = bar_state(app)
        env = dict(os.environ, PCDECK_HOME=str(app.home))
        rc = subprocess.run([sys.executable, "-I", "-X", "utf8", str(REPO / "tests" / "harness" / "clicktest.py"),
                             "--target-rect", ",".join(str(v) for v in rect), "--label", "r4-t4a", "--countdown", "3"],
                            env=env).returncode
        c.check(rc == 0, f"F3: clicktest(막대 바깥 1~3px + 대조군) 종료 코드 {rc}")
    finally:
        winmouse.restore_cursor(*original, vs)
