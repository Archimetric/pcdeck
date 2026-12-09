"""막대 클릭 통과 시험 (S-2, RG3) - 실제 마우스 입력(SendInput)으로 판정한다. 스크린샷 판정 금지.

  1. 대상 창(막대)의 사각형을 읽는다 (제목·HWND·직접 지정 중 하나).
  2. 막대 바로 아래에 시험 창(tkinter)을 놓고, 막대 바깥 1~3 픽셀 아래 지점을 10회 클릭한다.
  3. 판정: 시험 창 수신 10/10, 막대가 받은 클릭 0 (막대 스켈레톤이 PCDECK_HOME/clicks.log 에 한 줄씩 기록).
  4. 대조군: 시험 스스로 넓은 투명 창을 시험 창 위에 겹쳐 같은 시험을 한 번 더 한다.
     판정기가 '시험 창이 클릭을 못 받음'을 검출해야 통과한다.
  5. 사전 점검(R2-T0): 시험 창을 일반 창들의 맨 위로 올린 뒤, 입력을 보내기 전에 WindowFromPoint 로 모든 클릭 지점의 창을
     확인한다. 제3의 창(최대화 브라우저 등)이 가리면 입력 없이 INCONCLUSIVE 로 끝낸다 - 가짜 PASS/FAIL 금지.
     (가린 창이 대상 막대 자신이면 막대가 바깥 클릭을 흡수하는 진짜 결함 후보이므로 시험을 계속한다.)
  6. 대상이 화면 폭 전체(띠/AppBar)여도 시험 창·투명 창은 가상 화면 안으로 잘리고, 클릭 지점은 보이는 부분에서 고른다.

막대 스켈레톤 규약: 시작할 때 $PCDECK_HOME/clicks.log 를 만들고, 마우스 버튼을 받을 때마다 한 줄 추가.

!! 실행하면 실제로 마우스 커서가 움직이고 클릭한다. 사용자가 PC 를 쓰지 않을 때만 실행할 것.
--dry-run 은 창도 입력도 만들지 않고 계획(좌표)만 출력한다.

종료 코드: 0 통과, 1 실패, 2 PCDECK_HOME 거부/인자 오류, 3 판정 불가, 4 격리 위반, 5 중단/설정 오류
"""

import argparse
import datetime
import json
import os
import pathlib
import sys
import time

if __package__ in (None, ""):  # `python -I tests/harness/<이름>.py` 직접 실행 - README "실행 방법" 참고
    # -I 는 cwd·스크립트 폴더를 sys.path 에 넣지 않는다. cwd 가 아니라 '이 파일 위치에서 계산한' 저장소 루트만 명시 추가.
    sys.path.insert(0, os.path.dirname(os.path.dirname(os.path.dirname(os.path.abspath(__file__)))))

from tests.harness import clickplan
from tests.harness import winmouse
from tests.harness.isolation_check import IsolationGuard
from tests.harness.pcdeck_env import require_pcdeck_home, setup_utf8

EXIT = {"PASS": 0, "FAIL": 1, "INCONCLUSIVE": 3}
EXIT_USAGE, EXIT_ISOLATION, EXIT_ABORT = 2, 4, 5


class BarLog:
    """막대 스켈레톤의 클릭 로그. 줄 수만 센다 (내용은 보지 않는다)."""

    def __init__(self, path):
        self.path = pathlib.Path(path)

    def count(self):
        if not self.path.is_file():
            return None
        with open(self.path, "rb") as fh:
            return sum(1 for line in fh if line.strip())


def parse_args(argv):
    ap = argparse.ArgumentParser(description="막대 클릭 통과 시험 (실제 마우스 입력)")
    tgt = ap.add_mutually_exclusive_group(required=True)
    tgt.add_argument("--target-title", help="대상 창 제목의 일부 (보이는 최상위 창이 정확히 1개여야 함)")
    tgt.add_argument("--target-hwnd", help="대상 창 핸들 (예: 0x1A2B3C)")
    tgt.add_argument("--target-rect", help="L,T,R,B 직접 지정 (dry-run 용; right/bottom 은 배타적)")
    ap.add_argument("--mode", choices=("normal", "control", "both"), default="both")
    ap.add_argument("--clicks", type=int, default=10)
    ap.add_argument("--countdown", type=int, default=5, help="시작 전 경고 초 (최소 3)")
    ap.add_argument("--dry-run", action="store_true", help="입력·창 없이 계획만 출력")
    ap.add_argument("--target-log", default=None, help="기본: $PCDECK_HOME/clicks.log")
    ap.add_argument("--allow-no-target-log", action="store_true")
    ap.add_argument("--probe-inside", action="store_true",
                    help="막대 안쪽을 1회 클릭해 clicks.log 가 살아 있는지 확인 (막대 동작이 실행될 수 있음)")
    ap.add_argument("--label", default="run")
    ap.add_argument("--out-dir", default=None, help="기본: $PCDECK_HOME/measurements")
    return ap.parse_args(argv)


def resolve_target(args):
    """(Rect, 대상 설명 dict, 대상 HWND 또는 None). 제목에 한글이 있어도 결과 파일에는 제목을 남기지 않는다."""
    if args.target_rect:
        l, t, r, b = (int(v) for v in args.target_rect.split(","))
        return clickplan.Rect(l, t, r, b), {"kind": "rect"}, None
    if args.target_hwnd:
        hwnd = int(args.target_hwnd, 0)
        rect = winmouse.window_rect(hwnd)
        if rect is None:
            raise ValueError(f"창 핸들 {args.target_hwnd} 의 사각형을 읽지 못함")
        return rect, {"kind": "hwnd", "class": winmouse.window_class(hwnd)}, hwnd
    found = winmouse.find_windows(args.target_title)
    if len(found) != 1:
        for hwnd, title, _ in found:
            print(f"  후보 hwnd={hwnd:#x} 제목={title!r}", file=sys.stderr)
        raise ValueError(f"제목에 {args.target_title!r} 가 들어간 보이는 창이 {len(found)}개 - 정확히 1개여야 함")
    hwnd, _title, rect = found[0]
    return rect, {"kind": "title", "class": winmouse.window_class(hwnd)}, hwnd


def build_plan(args, rect, vs):
    """클릭 지점은 대상의 '보이는 부분'(가상 화면 안)에서 고르고, 시험 창·투명 창은 화면 안으로 자른다."""
    pts = clickplan.click_points(clickplan.visible_part(rect, vs), args.clicks)
    test_rect = clickplan.test_window_rect(rect, vscreen=vs)
    return {"pts": pts, "test_rect": test_rect,
            "overlay_rect": clickplan.overlay_rect(test_rect, vscreen=vs),
            "problems": clickplan.validate_plan(rect, pts, vs)}


def preflight(scene, plan, mode, target_hwnd):
    """입력을 보내기 전 점검: 모든 클릭 지점에서 클릭이 갈 최상위 창을 묻는다 (WindowFromPoint - 입력 없음).
    가림이 있으면 시험 창을 한 번 더 맨 위로 올리고 다시 본다. 반환: (cover dict, 가린 창 클래스 목록)."""
    expected = (scene.overlay if mode == "control" else scene.test).hwnd()
    for attempt in (1, 2):
        hits = [winmouse.root_hwnd_at(p.x, p.y) for p in plan["pts"]]
        cover = clickplan.classify_cover(hits, expected, target_hwnd)
        if not cover["covered"] or attempt == 2:
            break
        scene.raise_all()
        scene.pump(0.2)
    classes = [winmouse.window_class(h) if h else "(없음)" for _, h in cover["covered"]]
    return cover, classes


def run_mode(mode, plan, vs, bar, args, target_hwnd=None, setup=None):
    """시험 1회(normal 또는 control). 반환: 결과 dict. setup(scene) 은 시험용 훅(창이 만들어진 직후 호출)."""
    from tests.harness.clickwin import Scene
    scene = Scene(plan["test_rect"], plan["overlay_rect"] if mode == "control" else None)
    records = []
    try:
        if setup:
            setup(scene)
        actual = scene.test.actual_rect()
        if actual != plan["test_rect"]:
            raise RuntimeError(f"시험 창 위치가 요청과 다름 {actual} != {plan['test_rect']} (DPI 좌표계 불일치)")
        n = len(plan["pts"])
        cover, classes = preflight(scene, plan, mode, target_hwnd)
        blocked = clickplan.cover_verdict(cover, n, classes)
        if blocked:  # 가려져 있다 - 입력을 보내지 않는다 (가짜 PASS/FAIL 금지)
            return {"mode": mode, "clicks": n, "input_sent": False, "test_received": 0, "test_extra": 0,
                    "overlay_received": 0, "bar_received": None, "records": [],
                    "preflight": {"ok": cover["ok"], "at_target": cover["at_target"], "covered": len(cover["covered"]),
                                  "covering_classes": sorted(set(classes))},
                    "verdict": blocked}
        expected = (scene.overlay if mode == "control" else scene.test).hwnd()
        bar_before = bar.count()
        for p in plan["pts"]:
            attempts = winmouse.move_exact(p.x, p.y, vs)
            scene.pump(0.06)
            hit = winmouse.root_hwnd_at(p.x, p.y)
            winmouse.click_left()
            scene.pump(0.15)
            records.append({"x": p.x, "y": p.y, "k": p.k, "move_attempts": attempts,
                            "hit_class": winmouse.window_class(hit) if hit else None,
                            "hit_is_test": hit == scene.test.hwnd(),
                            "hit_is_overlay": bool(scene.overlay) and hit == scene.overlay.hwnd(),
                            "covered": hit not in (expected, target_hwnd)})
        scene.pump(0.4)
        bar_after = bar.count()
        test_m, test_x = clickplan.match_clicks(plan["pts"], scene.test.received)
        over_m = clickplan.match_clicks(plan["pts"], scene.overlay.received)[0] if scene.overlay else 0
        bar_n = None if bar_before is None or bar_after is None else bar_after - bar_before
        out = {"mode": mode, "clicks": n, "input_sent": True, "test_received": test_m, "test_extra": test_x,
               "overlay_received": over_m, "bar_received": bar_n, "records": records}
        verdict = (clickplan.judge_normal(n, test_m, test_x, bar_n, args.allow_no_target_log)
                   if mode == "normal" else clickplan.judge_control(n, test_m, over_m, bar_n))
        out["verdict"] = clickplan.demote_if_covered(verdict, sum(1 for r in records if r["covered"]))
        return out
    finally:
        scene.destroy()


def countdown(seconds):
    print("\n!! 마우스가 움직입니다 - 지금부터 PC 를 만지지 마세요 (Ctrl+C 로 중단) !!")
    for left in range(seconds, 0, -1):
        print(f"   {left}초 뒤 시작", flush=True)
        time.sleep(1)


def probe_inside(rect, vs, bar):
    cx, cy = (rect.left + rect.right) // 2, (rect.top + rect.bottom) // 2
    before = bar.count()
    winmouse.move_exact(cx, cy, vs)
    winmouse.click_left()
    time.sleep(0.4)
    after = bar.count()
    return None if before is None or after is None else after - before >= 1


def main(argv=None):
    setup_utf8()
    args = parse_args(argv)
    home = require_pcdeck_home()
    dpi = winmouse.set_dpi_aware()  # 창 API 를 쓰기 전에 (GetWindowRect 는 DPI 가상화됨)
    try:
        rect, desc, target_hwnd = resolve_target(args)
    except ValueError as exc:
        print(f"[인자 오류] {exc}", file=sys.stderr)
        return EXIT_USAGE
    vs = winmouse.virtual_screen()
    plan = build_plan(args, rect, vs)
    summary = {"dpi": dpi, "target": desc, "target_rect": rect, "virtual_screen": vs,
               "test_window": plan["test_rect"], "overlay_window": plan["overlay_rect"],
               "points": [list(p) for p in plan["pts"]], "problems": plan["problems"]}
    bar = BarLog(args.target_log or home / "clicks.log")
    summary["bar_log_present"] = bar.count() is not None
    if args.dry_run:
        print("DRY-RUN: 마우스 이동·클릭·창 생성 없음")
        print(json.dumps(summary, ensure_ascii=False, indent=2, default=list))
        return EXIT_USAGE if plan["problems"] else 0
    if plan["problems"]:
        print("[시험 불가] " + "; ".join(plan["problems"]), file=sys.stderr)
        return EXIT_USAGE

    out_dir = pathlib.Path(args.out_dir or home / "measurements")
    out_dir.mkdir(parents=True, exist_ok=True)
    guard = IsolationGuard(report_dir=out_dir)
    guard.begin()
    original, results, code = winmouse.cursor_pos(), [], EXIT_ABORT
    try:
        countdown(max(3, args.countdown))
        if args.probe_inside:
            summary["bar_log_alive"] = probe_inside(rect, vs, bar)
        for mode in (["normal", "control"] if args.mode == "both" else [args.mode]):
            res = run_mode(mode, plan, vs, bar, args, target_hwnd)
            results.append(res)
            print(f"[{mode}] 시험 창 {res['test_received']}/{res['clicks']}, 막대 {res['bar_received']}, "
                  f"투명 창 {res['overlay_received']} -> {res['verdict']['result']} {res['verdict']['reasons']}")
            if not res["input_sent"]:  # 가려져 있어 입력을 보내지 않았다 - 대조군을 이어 해도 의미가 없다
                break
        worst = ["PASS", "INCONCLUSIVE", "FAIL"]
        code = EXIT[max((r["verdict"]["result"] for r in results), key=worst.index)]
    except (clickplan.CursorMismatch, RuntimeError, OSError) as exc:
        print(f"[중단] {exc}", file=sys.stderr)
    except KeyboardInterrupt:
        print("[중단] 사용자가 Ctrl+C", file=sys.stderr)
    finally:
        winmouse.restore_cursor(*original, vs)
    summary["results"] = results
    stamp = datetime.datetime.now().strftime("%Y%m%d-%H%M%S")
    path = out_dir / f"clicktest-{args.label}-{stamp}.json"
    path.write_text(json.dumps(summary, ensure_ascii=False, indent=2, default=list), encoding="utf-8")
    print(f"결과: {path}")
    return EXIT_ISOLATION if not guard.end() else code


if __name__ == "__main__":
    sys.exit(main())
