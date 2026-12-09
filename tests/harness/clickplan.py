"""클릭 시험의 순수 계산부 (Win32·tkinter 없음 - 단위 시험 가능).

좌표 규칙: Rect 의 right/bottom 은 배타적이다(GetWindowRect 규약, 공식 문서).
  y = rect.bottom 이 창 '바로 바깥 첫 픽셀'이다. 바깥 k 픽셀(k=1,2,3)은 y = rect.bottom + k - 1.
"""

import math
from typing import NamedTuple

NORM_MAX = 65535  # SendInput 절대 좌표 범위 0..65535 (공식 문서)


class Rect(NamedTuple):
    left: int
    top: int
    right: int
    bottom: int

    @property
    def width(self):
        return self.right - self.left

    @property
    def height(self):
        return self.bottom - self.top

    def contains(self, x, y):
        return self.left <= x < self.right and self.top <= y < self.bottom


class Pt(NamedTuple):
    x: int
    y: int
    k: int  # 창 바깥 몇 번째 픽셀인가 (1 = 바로 바깥)


class CursorMismatch(Exception):
    pass


def click_points(rect, n=10, offsets=(1, 2, 3), margin=0.1):
    """대상 창 폭의 안쪽 80% 구간에 n 개 x 를 고르게 놓고, y 는 바깥 k 픽셀을 돌려 가며 쓴다."""
    pts = []
    for i in range(n):
        frac = margin + (1 - 2 * margin) * (i + 0.5) / n
        x = min(rect.right - 1, rect.left + int(frac * rect.width))
        pts.append(Pt(x, rect.bottom + offsets[i % len(offsets)] - 1, offsets[i % len(offsets)]))
    return pts


def intersect(a, b):
    """두 사각형의 겹친 부분. 겹치지 않으면 빈 사각형(width/height <= 0)."""
    l, tp, r, bt = max(a.left, b.left), max(a.top, b.top), min(a.right, b.right), min(a.bottom, b.bottom)
    return Rect(l, tp, max(l, r), max(tp, bt))


def clamp_to(rect, vscreen):
    """rect 를 vscreen 안으로 자른다 (vscreen 이 None 이면 그대로)."""
    if vscreen is None:
        return rect
    return Rect(max(rect.left, vscreen.left), max(rect.top, vscreen.top),
                min(rect.right, vscreen.right), min(rect.bottom, vscreen.bottom))


def test_window_rect(rect, pad=40, height=60, vscreen=None):
    """대상 바로 아래에 붙는 시험 창. 위쪽 가장자리 = 대상의 바깥 첫 픽셀 행.
    좌우로 pad 만큼 넓히되, vscreen 을 주면 화면 밖으로 나가지 않게 자른다 - 대상이 화면 폭 전체(띠/AppBar)인 경우
    pad 때문에 시험 창이 화면을 벗어나던 R0 결함(R2-T0)의 수정. 자른 창도 대상의 보이는 폭을 전부 덮는다."""
    return clamp_to(Rect(rect.left - pad, rect.bottom, rect.right + pad, rect.bottom + height), vscreen)


def overlay_rect(test_rect, pad=20, vscreen=None):
    """대조군: 시험 창 전체를 덮는 넓은 투명 창 (대상 막대 자체는 덮지 않는다). vscreen 을 주면 화면 안으로 자른다."""
    return clamp_to(Rect(test_rect.left - pad, test_rect.top, test_rect.right + pad, test_rect.bottom + pad), vscreen)


def visible_part(rect, vscreen):
    """대상 사각형 중 가상 화면 안에 보이는 부분 - 클릭 지점은 여기서 고른다 (화면 밖 픽셀은 누를 수 없다)."""
    return intersect(rect, vscreen)


def validate_plan(rect, pts, vscreen, win_height=60):
    """계획이 시험 가능한지. 문제 문자열 리스트(비어 있으면 OK)."""
    problems = []
    if rect.width <= 0 or rect.height <= 0:
        problems.append("대상 창 사각형이 비어 있음")
    if any(rect.contains(p.x, p.y) for p in pts):
        problems.append("클릭 지점이 대상 창 안쪽에 있음 (계산 오류)")
    if rect.bottom + win_height > vscreen.bottom:
        problems.append("대상 아래 공간이 화면 아래 끝을 넘음 - 시험 창을 놓을 수 없다")
    if rect.right <= vscreen.left or rect.left >= vscreen.right:
        problems.append("대상 창이 가상 화면 밖에 있음")
    if any(not vscreen.contains(p.x, p.y) for p in pts):
        problems.append("클릭 지점이 가상 화면 밖에 있음")
    return problems


# ---- SendInput 절대 좌표 정규화 -------------------------------------------------
# 공식 문서는 0..65535 가 화면 좌상단..우하단이라고만 쓰고 반올림 규칙은 쓰지 않는다.
# 그래서 첫 추정 -> 커서 되읽기 -> 보정으로 수렴시킨다 (winmouse.move_exact).

def norm_guess(rel, size):
    """화면 안 상대 픽셀 rel(0..size-1) -> 정규화 값. 'floor(n*size/65536)=rel' 모형의 최소 n."""
    return max(0, min(NORM_MAX, math.ceil(rel * 65536 / size)))


def norm_adjust(n, target, current, size):
    """되읽은 픽셀(current)이 목표(target)와 다를 때 n 을 '픽셀 차이 - 0.5' 픽셀만큼 이동.
    0.5 를 빼는 이유: 픽셀 하나의 n 구간 폭이 약 65536/size 라서, 한 픽셀 어긋났을 때 꼭 한 픽셀만큼
    움직이면 목표 픽셀 구간을 통째로 건너뛸 수 있다."""
    err = target - current
    step = max(1, round((abs(err) - 0.5) * 65536 / size))
    return max(0, min(NORM_MAX, n + (step if err > 0 else -step)))


def _next_n(n, target, cur, size, lo, hi):
    """한 축의 다음 정규화 값. lo/hi = 목표보다 작은/큰 픽셀을 낸 가장 가까운 n (없으면 None).
    둘 다 알면 이분 탐색(매핑이 단조 증가이므로 반드시 수렴), 아니면 norm_adjust."""
    if lo is not None and hi is not None:
        return (lo + hi) // 2 if hi - lo > 1 else n
    return norm_adjust(n, target, cur, size)


def converge_xy(target, vscreen, read_fn, max_attempts=14):
    """read_fn(nx, ny) -> (cx, cy): 그 정규화 값을 보내고 실제 커서 픽셀을 되읽어 온다.
    반환: (시도 횟수, nx, ny). 수렴 못 하면 CursorMismatch."""
    x, y = target
    n = [norm_guess(x - vscreen.left, vscreen.width), norm_guess(y - vscreen.top, vscreen.height)]
    size, goal = (vscreen.width, vscreen.height), (x, y)
    lo, hi = [None, None], [None, None]
    cur = (None, None)
    for attempt in range(1, max_attempts + 1):
        cur = read_fn(n[0], n[1])
        if cur == goal:
            return attempt, n[0], n[1]
        for ax in (0, 1):
            if cur[ax] < goal[ax]:
                lo[ax] = n[ax]
            elif cur[ax] > goal[ax]:
                hi[ax] = n[ax]
            if cur[ax] != goal[ax]:
                n[ax] = _next_n(n[ax], goal[ax], cur[ax], size[ax], lo[ax], hi[ax])
    raise CursorMismatch(f"커서가 목표 좌표로 가지 않음: 목표={target} 실제={cur} "
                         "- 시험 중 사용자가 마우스를 움직였을 수 있음")


# ---- 판정 ------------------------------------------------------------------------

def match_clicks(expected, received, tol=1):
    """기대 지점마다 아직 안 쓴 수신 클릭을 ±tol 픽셀로 짝짓는다. 반환: (짝 수, 남은 수신 수)."""
    unused = list(received)
    matched = 0
    for p in expected:
        for r in unused:
            if abs(r[0] - p.x) <= tol and abs(r[1] - p.y) <= tol:
                unused.remove(r)
                matched += 1
                break
    return matched, len(unused)


def judge_normal(n, test_matched, test_extra, bar_received, allow_no_target_log=False):
    """RG3 정상 시험: 시험 창 n/n 수신 + 막대 0. bar_received None = 막대 로그 없음."""
    reasons = []
    if test_matched < n:
        reasons.append(f"시험 창 수신 {test_matched}/{n}")
    if bar_received:
        reasons.append(f"막대 창이 클릭 {bar_received}건을 받음 (0 이어야 함)")
    if reasons:
        return {"result": "FAIL", "reasons": reasons}
    if test_extra:
        reasons.append(f"계획 밖 클릭 {test_extra}건이 시험 창에 들어옴 (사용자 클릭일 수 있음)")
    if bar_received is None and not allow_no_target_log:
        reasons.append("막대 클릭 로그(clicks.log)가 없어 '막대 0건'을 확인하지 못함")
        return {"result": "INCONCLUSIVE", "reasons": reasons}
    return {"result": "PASS", "reasons": reasons}


def judge_control(n, test_matched, overlay_matched, bar_received):
    """대조군: 넓은 투명 창 아래에서 같은 판정기가 FAIL 을 내야(=흡수를 검출) 통과."""
    verdict = judge_normal(n, test_matched, 0, bar_received, allow_no_target_log=True)
    detected = verdict["result"] == "FAIL" and test_matched < n
    reasons = []
    if not detected:
        reasons.append("판정기가 클릭 흡수를 검출하지 못함 - 시험이 무력하다")
    if overlay_matched != n:
        reasons.append(f"투명 창이 클릭을 {overlay_matched}/{n} 만 받음 - 대조군 구성이 설계대로가 아님")
    return {"result": "PASS" if not reasons else "FAIL", "detected": detected, "reasons": reasons}


# ---- 시험 창 가림 점검 (R2-T0) ------------------------------------------------------
# 다른 창(최대화 브라우저 등)이 시험 창을 덮으면 클릭이 시험 창에 닿지 않아 '막대가 클릭을 막았다'(FAIL)와 구별되지 않는다.
# 입력을 보내기 전에 WindowFromPoint 로 지점마다 클릭이 갈 최상위 창을 묻고, 제3의 창이면 시험하지 않는다(INCONCLUSIVE).

def classify_cover(hits, expected, target=None):
    """hits: 클릭 지점별 최상위 창 핸들(없으면 None). expected: 기대 창(정상=시험 창, 대조군=투명 창). target: 대상(막대) 창.
    반환: ok(기대 창이 받는 지점 수), at_target(대상이 받는 지점 수 - 막대가 바깥 클릭을 흡수하는 진짜 FAIL 후보라
    시험을 계속한다), covered(제3의 창이 받는 지점 [(인덱스, 핸들)])."""
    ok = at_target = 0
    covered = []
    for i, h in enumerate(hits):
        if h is not None and h == expected:
            ok += 1
        elif h is not None and target is not None and h == target:
            at_target += 1
        else:
            covered.append((i, h))
    return {"ok": ok, "at_target": at_target, "covered": covered}


def cover_verdict(cover, n, classes=()):
    """가림이 있으면 INCONCLUSIVE 판정 dict, 없으면 None. classes = 가린 창 클래스 이름(보고용, 제목은 남기지 않는다)."""
    if not cover["covered"]:
        return None
    named = ", ".join(sorted({str(c) for c in classes})) or "알 수 없음"
    return {"result": "INCONCLUSIVE",
            "reasons": [f"시험 창이 {len(cover['covered'])}/{n} 지점에서 다른 창({named})에 가려짐 - 입력을 보내지 않음. "
                        "최대화 브라우저 등을 최소화하거나 시험 중 다른 창을 두지 말 것"]}


def demote_if_covered(verdict, covered_n):
    """시험 도중(클릭 시점) 제3의 창이 가린 지점이 있었는데 판정이 FAIL 이면 INCONCLUSIVE 로 낮춘다 - 가짜 FAIL 금지.
    PASS 는 그대로(10/10 이 닿았다는 뜻이므로 가림이 결과에 영향이 없었다)."""
    if covered_n and verdict["result"] == "FAIL":
        return {"result": "INCONCLUSIVE",
                "reasons": verdict["reasons"] + [f"시험 도중 {covered_n}개 지점에서 다른 창이 가림 - FAIL 로 단정할 수 없음"]}
    return verdict
