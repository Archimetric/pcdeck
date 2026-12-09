"""selftest 의 단위 시험 묶음 - Win32 입력·창 생성 없이 돌아가는 것만 (클릭 계산, 트리 추적, 격리 검사).

각 함수는 chk(이름, 조건, 상세) 콜백으로 결과를 보고한다.
"""

import builtins
import os
import pathlib
import time
import unittest.mock

from tests.harness import clickplan
from tests.harness import isolation_check
from tests.harness.clickplan import Rect
from tests.harness.proctree import TreeTracker


class P:  # ProcInfo 대역
    def __init__(self, pid, ppid, exe):
        self.pid, self.ppid, self.exe = pid, ppid, exe


def test_click_geometry(chk):
    for rect in (Rect(100, 0, 500, 28), Rect(0, 0, 1920, 28), Rect(-1920, 0, -1500, 40)):
        pts = clickplan.click_points(rect)
        ok = (len(pts) == 10 and all(not rect.contains(p.x, p.y) for p in pts)
              and min(p.y for p in pts) == rect.bottom and max(p.y for p in pts) == rect.bottom + 2
              and {p.k for p in pts} == {1, 2, 3} and all(rect.left <= p.x < rect.right for p in pts)
              and len({p.x for p in pts}) == 10)
        chk(f"클릭 좌표: 10개·전부 창 바깥·바깥 1~3px·x 중복 없음 {tuple(rect)}", ok, str(pts[:3]))
    vs = Rect(0, 0, 1920, 1080)
    chk("계획 검증: 정상 막대", clickplan.validate_plan(Rect(100, 0, 500, 28), [], vs) == [])
    chk("계획 검증: 화면 맨 아래 대상은 거부", bool(clickplan.validate_plan(Rect(0, 1040, 1920, 1080), [], vs)))
    chk("계획 검증: 빈 사각형은 거부", bool(clickplan.validate_plan(Rect(5, 5, 5, 5), [], vs)))


def sim_cursor(model, vs):
    """커서 되읽기 모의: 반올림 모형 3종 (문서에 규칙이 없어 모두 견뎌야 한다)."""
    def px(n, size):
        if model == "floor":
            return n * size // 65536
        if model == "span":
            return round(n * (size - 1) / 65535)
        return int(n * size / 65536 + 0.5) if n * size / 65536 + 0.5 < size else size - 1
    return lambda nx, ny: (vs.left + px(nx, vs.width), vs.top + px(ny, vs.height))


def test_norm_convergence(chk):
    worst, count = 0, 0
    for width, height in ((1366, 768), (1920, 1080), (2560, 1440), (3840, 2160), (5760, 1440), (7680, 2160)):
        for origin in (0, -width // 2):
            vs = Rect(origin, 0, origin + width, height)
            for model in ("floor", "span", "round"):
                read = sim_cursor(model, vs)
                for x in range(vs.left, vs.right):
                    att, _, _ = clickplan.converge_xy((x, 7), vs, read)
                    worst, count = max(worst, att), count + 1
                for y in range(0, height, 3):
                    att, _, _ = clickplan.converge_xy((vs.left + 5, y), vs, read)
                    worst, count = max(worst, att), count + 1
    chk(f"정규화 수렴: 모형 3종 x 해상도 6종 x 모든 x 픽셀 ({count}건), 최대 시도 {worst} (<=6)", worst <= 6)
    vs = Rect(0, 0, 1920, 1080)
    try:
        clickplan.converge_xy((500, 500), vs, lambda nx, ny: (900, 900))  # 사용자가 마우스를 붙잡은 상황
        chk("커서 불일치(사용자 개입) 시 중단", False)
    except clickplan.CursorMismatch:
        chk("커서 불일치(사용자 개입) 시 중단", True)


def test_judges(chk):
    n = 10
    cases = [  # (설명, 판정 결과, 기대)
        ("정상 10/10·막대 0", clickplan.judge_normal(n, 10, 0, 0), "PASS"),
        ("주입 결함: 시험 창 9/10", clickplan.judge_normal(n, 9, 0, 0), "FAIL"),
        ("주입 결함: 막대가 1건 받음", clickplan.judge_normal(n, 10, 0, 1), "FAIL"),
        ("주입 결함: 시험 창 0/10(흡수)", clickplan.judge_normal(n, 0, 0, 0), "FAIL"),
        ("막대 로그 없음 -> 판정 불가", clickplan.judge_normal(n, 10, 0, None), "INCONCLUSIVE"),
        ("막대 로그 없음 + 허용 -> 통과", clickplan.judge_normal(n, 10, 0, None, True), "PASS"),
        ("대조군: 흡수 검출 + 투명 창 10/10", clickplan.judge_control(n, 0, 10, None), "PASS"),
        ("대조군 결함: 시험이 흡수를 못 봄(10/10 수신)", clickplan.judge_control(n, 10, 0, None), "FAIL"),
        ("대조군 결함: 투명 창이 클릭을 못 받음", clickplan.judge_control(n, 0, 3, None), "FAIL"),
    ]
    for desc, verdict, expected in cases:
        chk(f"판정기: {desc} -> {expected}", verdict["result"] == expected, str(verdict))
    pts = clickplan.click_points(Rect(100, 0, 500, 28))
    got = [(p.x + 1, p.y) for p in pts[:9]] + [(5, 5)]  # 9개는 ±1 오차, 1개는 엉뚱한 곳
    chk("클릭 짝짓기: ±1px 허용, 엉뚱한 클릭은 extra", clickplan.match_clicks(pts, got) == (9, 1))


def test_tree_tracker(chk):
    ct = {1: 100, 2: 110, 3: 120, 4: 130, 9: 50, 10: 5}.get
    procs = [P(1, 0, "App.exe"), P(2, 1, "web.exe"), P(3, 2, "gpu.exe"), P(4, 99, "other.exe"),
             P(9, 1, "reused.exe"), P(10, 0, "bystander.exe")]
    # 9 번은 부모(1)보다 먼저 생성됨 -> PID 재사용으로 거짓 부모 관계
    t = TreeTracker(exe_name="app")
    chk("트리: 이름 매칭(대소문자·.exe 생략) + 자식·손자 포함, 재사용 PID·무관 프로세스 제외",
        [p.pid for p in t.update(procs, ct)] == [1, 2, 3])
    orphan = [p for p in procs if p.pid != 1]
    chk("트리: 루트가 죽어도 이전 구성원(고아) 유지", [p.pid for p in t.update(orphan, ct)] == [2, 3])
    t2 = TreeTracker(pid=1)
    t2.update(procs, ct)
    reborn = [P(1, 0, "Unrelated.exe")] + procs[1:]
    chk("트리: 루트 PID 를 다른 프로세스가 재사용하면 루트로 안 침(고아 2·3 만 유지)",
        [p.pid for p in t2.update(reborn, {1: 999, 2: 110, 3: 120}.get)] == [2, 3])
    t3 = TreeTracker(exe_name="app.exe", exclude_pids=[2])
    chk("트리: exclude_pids 와 그 자손 제외", [p.pid for p in t3.update(procs, ct)] == [1])


def test_isolation_negative_control(chk, work):
    """가짜 ~/.claude 와 가짜 운영 폴더로 위반 주입 -> 검출, 무변경/참고용 변화 -> 통과."""
    claude, ops = work / "fake-claude", work / f"fake-ops-{time.time_ns()}"  # ops 는 매번 새 이름(없던 폴더가 생기는 상황)
    for rel, text in (("settings.json", "{}"), ("CLAUDE.md", "x"), ("hooks/a.py", "print(1)"),
                      ("projects/volatile.txt", "v"), ("skills/synced/u0/manifest.json", "{}")):
        path = claude / rel
        path.parent.mkdir(parents=True, exist_ok=True)
        path.write_text(text, encoding="utf-8")
    targets = [{"name": "claude-home", "path": str(claude), "mode": "claude"},
               {"name": "ops-1", "path": str(ops), "mode": "strict"}]
    base = isolation_check.snapshot(targets)
    chk("격리 대조군: 무변경 -> 통과", isolation_check.compare(base, isolation_check.snapshot(targets))["ok"])

    (claude / "history.jsonl").write_text("new top-level file", encoding="utf-8")  # 비엄격 최상위 항목 추가
    (claude / "skills" / "synced" / "u1").mkdir(parents=True, exist_ok=True)       # 앱이 갱신하는 제외 경로
    (claude / "skills" / "synced" / "u1" / "manifest.json").write_text("{}", encoding="utf-8")
    r = isolation_check.compare(base, isolation_check.snapshot(targets))
    chk("격리 대조군: 비엄격 항목(최상위 신규 파일·skills/synced)만 변함 -> 통과(참고용으로만 집계)",
        r["ok"] and r["targets"]["claude-home"]["volatile_changes"] >= 1, str(r["targets"]["claude-home"]))

    settings = claude / "settings.json"
    settings.write_text('{"x": 1}', encoding="utf-8")
    r = isolation_check.compare(base, isolation_check.snapshot(targets))
    chk("격리 대조군: settings.json 수정 주입 -> 위반 검출",
        not r["ok"] and "settings.json" in r["targets"]["claude-home"]["strict_changes"]["modified"])
    settings.write_text("{}", encoding="utf-8")
    os.utime(settings, ns=(base["targets"]["claude-home"]["strict"]["settings.json"][2],) * 2)  # mtime 복구

    (claude / "hooks" / "b.py").write_text("print(2)", encoding="utf-8")
    r = isolation_check.compare(base, isolation_check.snapshot(targets))
    chk("격리 대조군: hooks/ 에 파일 추가 주입 -> 위반 검출",
        not r["ok"] and "hooks/b.py" in r["targets"]["claude-home"]["strict_changes"]["added"])
    os.replace(claude / "hooks" / "b.py", claude / "hooks" / "c.py")
    os.replace(claude / "hooks" / "a.py", claude / "hooks" / "a2.py")
    r = isolation_check.compare(base, isolation_check.snapshot(targets))
    chk("격리 대조군: 파일 이름 바꿈(제거+추가) 주입 -> 위반 검출",
        "hooks/a.py" in r["targets"]["claude-home"]["strict_changes"]["removed"])

    ops.mkdir(exist_ok=True)
    r = isolation_check.compare(base, isolation_check.snapshot(targets))
    chk("격리 대조군: 운영 폴더가 새로 생김 -> 위반 검출", r["targets"]["ops-1"]["violated"])


def test_metadata_only(chk):
    """실제 ~/.claude 스냅샷 중 파일 내용을 여는 호출이 없음을 증명: builtins.open 을 막고 실행."""
    with unittest.mock.patch.object(builtins, "open", side_effect=AssertionError("open() 호출됨")), \
         unittest.mock.patch.object(pathlib.Path, "open", side_effect=AssertionError("Path.open() 호출됨")):
        try:
            snap = isolation_check.snapshot(isolation_check.default_targets())
            ok = True
        except AssertionError as exc:
            snap, ok = None, False
            chk("격리 검사는 메타데이터만 읽음", False, str(exc))
    if ok:
        claude = snap["targets"]["claude-home"]
        chk(f"격리 검사는 메타데이터만 읽음 (open 차단 상태로 ~/.claude 스냅샷 성공: 엄격 {len(claude['strict'])}건, "
            f"참고 {len(claude['volatile'])}건)", claude["exists"] and len(claude["strict"]) > 0)
