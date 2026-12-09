"""창을 잠깐 띄워 보는 시험 (--windows 로만 실행). 마우스 입력은 보내지 않는다.

화면 구석에 시험 창(+ 대조군 투명 창)을 약 1초 띄우고
  - tk 창의 실제 사각형이 요청한 물리 픽셀 좌표와 같은지 (DPI 좌표계 일치)
  - WindowFromPoint(= 클릭이 갈 창을 묻는 조회, 입력 없음) 가
    정상 구성에서는 시험 창을, 대조군에서는 투명 창을 가리키는지
를 확인한다. 대조군 투명 창이 정말로 클릭을 흡수하는 구조인지에 대한 입력 없는 증거다.
창이 뜨는 동안(약 1초) 그 구석을 클릭하면 안 된다.
"""

from tests.harness import clickplan
from tests.harness import winmouse
from tests.harness.clickplan import Rect


def test_windows_hit_only(chk):
    from tests.harness.clickwin import Scene
    vs = winmouse.virtual_screen()
    bar = Rect(vs.left + 100, vs.bottom - 200, vs.left + 500, vs.bottom - 172)  # 화면 왼쪽 아래 구석 근처
    test_rect = clickplan.test_window_rect(bar)
    pts = clickplan.click_points(bar)
    for control in (False, True):
        scene = Scene(test_rect, clickplan.overlay_rect(test_rect) if control else None)
        try:
            actual = scene.test.actual_rect()
            chk(f"창 사각형 일치(물리 픽셀): 요청 {tuple(test_rect)} 실제 {tuple(actual)}", actual == test_rect)
            hits = [winmouse.root_hwnd_at(p.x, p.y) for p in pts]
            want = scene.overlay.hwnd() if control else scene.test.hwnd()
            label = "대조군(투명 창이 위)" if control else "정상(시험 창이 위)"
            n_ok = sum(1 for h in hits if h == want)
            chk(f"WindowFromPoint {label}: 클릭 지점 10곳 중 {n_ok}곳이 기대한 창을 가리킴", n_ok == len(pts),
                str([winmouse.window_class(h) if h else None for h in hits[:3]]))
            above = winmouse.root_hwnd_at(pts[0].x, bar.bottom - 1)  # 막대 사각형 안쪽 마지막 행 (아무 창도 없어야 함)
            chk("막대 사각형 안쪽 행은 시험 창·투명 창이 아님(겹치지 않음)",
                above not in (scene.test.hwnd(), scene.overlay.hwnd() if control else None))
        finally:
            scene.destroy()
