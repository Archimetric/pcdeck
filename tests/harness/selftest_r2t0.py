"""R2-T0 회귀 시험 - 하네스 결함 5가지의 수정이 풀려 있지 않은지 확인한다 (selftest.py 가 호출).

  1. `python -I` 직접 실행에서 형제 import 가 깨지던 것 (R1 결함 4)
  2. memmeter 닫기 직후 종료 중 프로세스 표본 1건이 측정 전체를 usable=false 로 만들던 것 (R1 결함 5)
  3. clicktest 시험 창이 다른 창에 가려 가짜 FAIL 이 나던 것 (R0 이상값 1)
  4. 대상이 화면 폭 전체일 때 시험 창이 화면을 벗어나던 것 (R0 이상값 1)
  5. 시험 제어 명령 두 개가 한 틱에 겹쳐 앞의 것이 사라지던 것 (R1 관찰 6)

각 함수는 chk(이름, 조건, 상세) 로 보고한다. 실제 마우스 입력은 어디서도 보내지 않는다.
창을 띄우는 시험(test_windows_regressions)은 selftest.py --windows 일 때만 돈다.
"""

import json
import os
import pathlib
import subprocess
import sys
import time
import types

from tests.harness import appctl, clicktest, clickplan, memmeter, memsample, memsummary, winproc
from tests.harness.clickplan import Rect
from tests.harness.proctree import TreeTracker

HERE = pathlib.Path(__file__).resolve().parent
REPO = HERE.parents[1]
MIB = 1024 * 1024
NO_WINDOW = 0x08000000  # CREATE_NO_WINDOW
FAKE_PID = 3_900_000    # 실제로 쓰이지 않는 PID (OpenProcess 가 실패한다)


# ---- 1. python -I ----------------------------------------------------------------------

def test_isolated_mode(chk, work):
    print("\n[R2-T0-1] python -I 직접 실행")
    work.mkdir(parents=True, exist_ok=True)
    (work / "sibling_mod.py").write_text("VALUE = 1\n", encoding="utf-8")
    (work / "uses_sibling.py").write_text("import sibling_mod\nprint(sibling_mod.VALUE)\n", encoding="utf-8")
    r = subprocess.run([sys.executable, "-I", str(work / "uses_sibling.py")], capture_output=True,
                       encoding="utf-8", errors="replace", cwd=str(work))
    chk("음성 대조군: -I 로 실행한 스크립트는 같은 폴더의 형제 모듈을 못 찾는다 (이 시험이 옛 결함을 잡을 수 있다는 증거)",
        r.returncode != 0 and "ModuleNotFoundError" in r.stderr, f"rc={r.returncode}")
    for name in ("memmeter", "clicktest", "isolation_check"):
        r = subprocess.run([sys.executable, "-I", str(HERE / f"{name}.py"), "--help"], capture_output=True,
                           encoding="utf-8", errors="replace", cwd=str(work))  # cwd 는 저장소 밖 - cwd 에 기대지 않음
        chk(f"python -I tests/harness/{name}.py --help (cwd 가 저장소 밖) -> 코드 0 + 사용법", r.returncode == 0
            and "usage" in r.stdout.lower(), f"rc={r.returncode} {r.stderr[-160:]!r}")
    r = subprocess.run([sys.executable, "-m", "tests.harness.memmeter", "--help"], capture_output=True,
                       encoding="utf-8", errors="replace", cwd=str(REPO))
    chk("python -m tests.harness.memmeter --help (저장소 루트에서, -I 없이) -> 코드 0", r.returncode == 0, r.stderr[-160:])
    stdlib = set(sys.stdlib_module_names)
    shadow = sorted(e.name for e in REPO.iterdir() if e.name.split(".")[0] in stdlib)
    chk("sys.path 맨 앞에 넣는 저장소 루트의 최상위 이름이 표준 라이브러리 모듈과 겹치지 않음", not shadow, str(shadow))


# ---- 2. 종료 중 표본 -------------------------------------------------------------------

def _row(pid, status, ws=None):
    return {"ts": "t", "phase": "p", "pid": pid, "ppid": 0, "exe": "x.exe", "private_ws": ws,
            "private_bytes": ws, "ws": ws, "status": status}


def _smp(t_s, phase, rows):
    return memsample.Sample("ts", t_s, phase, rows)


def _mem_of(table):
    def fn(pid):
        status, ws = table[pid]
        if status == "denied":
            return {"private_ws": None, "private_bytes": None, "ws": None, "status": "denied"}
        return {"private_ws": ws * MIB, "private_bytes": ws * MIB, "ws": ws * MIB, "status": "ok"}
    return fn


def test_exiting_process_samples(chk):
    print("\n[R2-T0-2] 종료 중인 프로세스 표본 - usable 유지")
    root, a, b = FAKE_PID + 1, FAKE_PID + 2, FAKE_PID + 3
    procs = [winproc.ProcInfo(root, 0, "app.exe"), winproc.ProcInfo(a, root, "web.exe"), winproc.ProcInfo(b, root, "web.exe")]
    table = {root: ("ok", 40), a: ("ok", 30), b: ("denied", 0)}  # b = 닫는 중이라 못 읽는 웹뷰
    calls = []

    def exited(pids):
        calls.append(sorted(pids))
        return {b} & set(pids)

    s = memsample.take_sample(TreeTracker(pid=root), "idle", time.monotonic(), lambda: procs, _mem_of(table), exited)
    chk("종료가 확인된 프로세스는 exited: 합계에서 빼고, incomplete 가 아니라 부분 표본(complete=0)",
        s.exited == 1 and s.incomplete == 0 and s.proc_count == 2 and s.private_ws == 70 * MIB and not s.complete
        and s.partial_exit == 1 and s.main_row()["exited"] == 1 and s.main_row()["complete"] == 0,
        f"exited={s.exited} incomplete={s.incomplete} n={s.proc_count} ws={s.private_ws / MIB}")
    chk("종료 확인은 읽기에 실패한 PID 만 대상으로 표본당 1번", calls == [[b]], str(calls))
    st = {r["pid"]: r["status"] for r in s.rows}
    chk("프로세스별 기록의 상태가 exited", st[b] == "exited" and st[root] == "ok")

    s2 = memsample.take_sample(TreeTracker(pid=root), "idle", time.monotonic(), lambda: procs, _mem_of(table),
                               lambda pids: set())
    chk("음성 대조군: 종료가 확인되지 않은(살아 있는데 못 읽는) 프로세스는 여전히 incomplete -> 판정 불가",
        s2.incomplete == 1 and s2.exited == 0 and not s2.complete)
    n_calls = []
    all_ok = {root: ("ok", 40), a: ("ok", 30), b: ("ok", 5)}
    s3 = memsample.take_sample(TreeTracker(pid=root), "idle", time.monotonic(), lambda: procs, _mem_of(all_ok),
                               lambda pids: n_calls.append(pids) or set())
    chk("읽기 실패가 없으면 종료 확인을 하지 않음(비용 0)과 완전한 표본", not n_calls and s3.complete)

    ok = [_smp(i * 5, "idle", [_row(1, "ok", 50 * MIB)]) for i in range(11)]
    part = _smp(60, "idle", [_row(1, "ok", 30 * MIB), _row(2, "exited")])
    after_ok = [_smp(100 + i * 5, "after_close", [_row(1, "ok", 55 * MIB)]) for i in range(3)]
    after_part = _smp(115, "after_close", [_row(1, "ok", 25 * MIB), _row(2, "exited")])
    samples = ok + [part] + after_ok + [after_part]
    idle_mark, sub1 = memsummary.pick_mark(samples, "idle", part)
    after_mark, sub2 = memsummary.pick_mark(samples, "after_close", after_part)
    params = {"limit_mib": 100, "commit_limit_mib": 200}
    summ = memsummary.summarize(samples, {"idle_final": idle_mark, "after_close_final": after_mark}, params, [])
    chk("단계 마지막 표본이 부분 표본이면 같은 단계의 직전 완전 표본으로 대신함 (유휴 50 MiB, 재측정 55 MiB)",
        sub1 and sub2 and idle_mark is ok[-1] and after_mark is after_ok[-1]
        and summ["m_idle"]["private_ws"]["mib"] == 50 and summ["m_after_close"]["private_ws"]["mib"] == 55,
        f"{summ['m_idle']['private_ws']['mib']} {summ['m_after_close']['private_ws']['mib']}")
    chk("R1 재현: 닫기 직후 종료 중 표본이 있어도 verdict.usable 유지 + 판정(pass)과 부분 표본 수 기록",
        summ["verdict"]["usable"] is True and summ["verdict"]["private_ws"] == "pass" and summ["partial_exit_samples"] == 2
        and summ["exited_total"] == 2, str(summ["verdict"]))
    chk("마지막 60초 통계는 완전한 표본만 씀 (부분 표본의 작은 합계가 중앙값·최댓값을 끌어내리지 않음)",
        summ["idle_last_60s"]["max"]["mib"] == 50 and summ["idle_last_60s"]["median"]["mib"] == 50)
    json.dumps(summ)

    bad = [_smp(i * 5, "idle", [_row(1, "denied")]) for i in range(12)]
    m, sub = memsummary.pick_mark(bad, "idle", bad[-1])
    s_bad = memsummary.summarize(bad, {"idle_final": m}, params, [])
    chk("음성 대조군: 완전한 표본이 단계에 하나도 없으면(계속 못 읽음) usable=false", not sub and s_bad["verdict"]["usable"] is False)

    mid_bad = ok[:5] + [_smp(25, "idle", [_row(1, "denied")])] + ok[5:]
    s_mid = memsummary.summarize(mid_bad, {"idle_final": ok[-1]}, params, [])
    chk("중간의 incomplete 표본 1건은 판정 표본이 완전하면 usable 에 영향 없음(기록은 incomplete_any 로 남음)",
        s_mid["verdict"]["usable"] is True and s_mid["incomplete_any"] is True)

    meter = memmeter.Meter(None, None, 1.0)
    meter.samples = samples
    got = meter.mark("idle", part)
    chk("Meter.mark: 대체 사실이 이벤트·substituted 에 남음", got is ok[-1] and meter.substituted == ["idle"]
        and any("부분 표본" in e["event"] for e in meter.events))


def test_exit_detection(chk):
    print("\n[R2-T0-2b] 종료 판정(has_exited / exited_pids) - 실제 프로세스와 모의 시계")
    child = subprocess.Popen([sys.executable, "-I", "-c", "import time; time.sleep(1.5)"], creationflags=NO_WINDOW)
    running = winproc.has_exited(child.pid)
    child.wait()
    chk("has_exited: 실행 중 False, 끝난 뒤 True (자식이 스스로 종료)", running is False and winproc.has_exited(child.pid) is True,
        f"running={running}")
    zombie = [winproc.ProcInfo(child.pid, 0, "python.exe")]  # 끝났지만 Popen 이 핸들을 쥐고 있어 OpenProcess 는 되는 상태
    raw = memsample.take_sample(TreeTracker(pid=child.pid), "idle", time.monotonic(), lambda: zombie,
                                exited_fn=lambda pids: set())
    fixed = memsample.take_sample(TreeTracker(pid=child.pid), "idle", time.monotonic(), lambda: zombie)
    chk("실제 OS 호출로 R1 재현: 끝난 프로세스는 Private WS 읽기가 partial 로 실패하고(종료 확인이 없으면 incomplete = usable=false 의 원인), "
        "새 분류에서는 exited 부분 표본", raw.incomplete == 1 and not raw.complete
        and fixed.exited == 1 and fixed.incomplete == 0 and fixed.proc_count == 0 and not fixed.complete,
        f"raw.incomplete={raw.incomplete} fixed.exited={fixed.exited} fixed.incomplete={fixed.incomplete}")
    chk("has_exited: 존재하지 않는 PID 는 True", winproc.has_exited(FAKE_PID) is True)
    chk("has_exited: 열 수 없는 시스템 프로세스(PID 4)를 종료로 오판하지 않음", winproc.has_exited(4) is not True)

    class Clock:
        def __init__(self):
            self.t = 0.0

        def now(self):
            return self.t

        def sleep(self, s):
            self.t += s

    clk = Clock()
    seq = {1: [False, False, True], 2: [False] * 99, 3: [None]}  # 1 = 곧 종료, 2 = 계속 실행, 3 = 열 수 없음

    def check(pid):
        return seq[pid].pop(0) if len(seq[pid]) > 1 else seq[pid][0]

    done = winproc.exited_pids([1, 2, 3], grace_s=0.3, step_s=0.05, check=check, sleep=clk.sleep, clock=clk.now)
    chk("exited_pids: 곧 끝나는 PID 는 유예 안에 포함, 계속 실행/열 수 없는 PID 는 제외, 유예(0.3s)를 넘기지 않음",
        done == {1} and clk.t <= 0.35, f"{done} t={clk.t:.2f}")

    print("  -- 실제 경합: 메모 80 MiB 자식이 끝나는 순간을 표본으로 계속 잰다")
    code = "x = bytearray(80 * 1024 * 1024)\nimport time\ntime.sleep(1.2)\n"
    child = subprocess.Popen([sys.executable, "-I", "-c", code], creationflags=NO_WINDOW)
    tracker, t0, samples, extra = TreeTracker(pid=child.pid), time.monotonic(), [], 0
    while extra < 4:
        samples.append(memsample.take_sample(tracker, "idle", t0))
        extra += child.poll() is not None
        time.sleep(0.005)
    bad = [s for s in samples if s.incomplete]
    trans = [s for s in samples if s.exited or s.gone]
    chk(f"종료 경합 실표본 {len(samples)}개: incomplete(판정 불가) 0건 - 종료 중 표본은 exited/gone 부분 표본으로 분류 "
        f"(부분 표본 {len(trans)}건 관측)", not bad and any(s.proc_count == 0 for s in samples),
        f"incomplete={len(bad)}")


# ---- 3·4. clicktest 계획 ---------------------------------------------------------------

def _inside(inner, outer):
    return outer.left <= inner.left and inner.right <= outer.right and outer.top <= inner.top and inner.bottom <= outer.bottom


def test_click_plan_fullwidth(chk):
    print("\n[R2-T0-4] 전체 폭 대상 - 시험 창을 화면 안으로")
    args = types.SimpleNamespace(clicks=10)
    for vs, bar in ((Rect(0, 0, 1920, 1080), Rect(0, 0, 1920, 28)),
                    (Rect(-1920, 0, 1920, 1080), Rect(-1920, 0, 1920, 28)),          # 두 모니터, 원점이 음수
                    (Rect(0, 0, 3840, 1080), Rect(0, 900, 3840, 928)),    # 화면 중간 높이의 띠
                    (Rect(0, 0, 1920, 1080), Rect(-100, 0, 2100, 28))):               # 화면보다 더 넓은 띠
        old = clickplan.test_window_rect(bar)
        plan = clicktest.build_plan(args, bar, vs)
        tr, ov = plan["test_rect"], plan["overlay_rect"]
        pts_in_test = all(tr.contains(p.x, p.y) for p in plan["pts"])
        chk(f"전체 폭 {tuple(bar)} / 화면 {tuple(vs)}: 시험 창·투명 창이 화면 안, 클릭 지점 10개가 모두 화면 안·시험 창 안·막대 바깥, 문제 0",
            _inside(tr, vs) and _inside(ov, vs) and pts_in_test and len(plan["pts"]) == 10 and not plan["problems"]
            and all(vs.contains(p.x, p.y) and not bar.contains(p.x, p.y) for p in plan["pts"]),
            f"test={tuple(tr)} overlay={tuple(ov)} problems={plan['problems']}")
        chk(f"  음성 대조군: 예전 방식(자르지 않음)은 같은 입력에서 시험 창이 화면을 벗어났다 {tuple(old)}", not _inside(old, vs))
    wide = Rect(-2000, 0, 4000, 28)  # 화면(0..1920)보다 훨씬 넓은 띠: 안쪽 80% 구간도 화면 밖으로 나간다
    old_pts = clickplan.click_points(wide, 10)
    chk("음성 대조군: 보이는 부분이 아니라 대상 전체에서 지점을 고르면 화면 밖 지점이 생기고 validate_plan 이 잡는다",
        any(not Rect(0, 0, 1920, 1080).contains(p.x, p.y) for p in old_pts)
        and any("화면 밖" in m for m in clickplan.validate_plan(wide, old_pts, Rect(0, 0, 1920, 1080))))
    chk("보이는 부분 계산: 화면 밖으로 나간 대상의 가시 부분", clickplan.visible_part(wide, Rect(0, 0, 1920, 1080)) == Rect(0, 0, 1920, 28))
    plan = clicktest.build_plan(args, wide, Rect(0, 0, 1920, 1080))
    chk("화면보다 훨씬 넓은 띠도 보이는 부분에서 지점을 골라 문제 0, 지점 10개 모두 화면 안",
        not plan["problems"] and len(plan["pts"]) == 10 and all(Rect(0, 0, 1920, 1080).contains(p.x, p.y) for p in plan["pts"]),
        str(plan["problems"]))


def test_cover_judgement(chk):
    print("\n[R2-T0-3] 시험 창 가림 판정 (순수 계산)")
    n, test_h, bar_h, other = 10, 100, 200, 300
    clean = clickplan.classify_cover([test_h] * n, test_h, bar_h)
    chk("가림 없음: 10곳 모두 시험 창 -> 가림 판정 없음", clean["ok"] == 10 and clickplan.cover_verdict(clean, n) is None)
    cov = clickplan.classify_cover([test_h] * 6 + [other] * 3 + [None], test_h, bar_h)
    v = clickplan.cover_verdict(cov, n, ["Chrome_WidgetWin_1"] * 3 + ["(없음)"])
    chk("제3의 창이 4곳을 가림 -> INCONCLUSIVE (가짜 FAIL 금지) + 가린 창 클래스를 사유에 남김",
        v["result"] == "INCONCLUSIVE" and "4/10" in v["reasons"][0] and "Chrome_WidgetWin_1" in v["reasons"][0], str(v))
    at_bar = clickplan.classify_cover([test_h] * 7 + [bar_h] * 3, test_h, bar_h)
    chk("막대 자신이 바깥 클릭을 받는 지점은 '가림'이 아니라 진짜 결함 후보 -> 시험을 계속(INCONCLUSIVE 로 덮지 않음)",
        at_bar["at_target"] == 3 and clickplan.cover_verdict(at_bar, n) is None)
    no_target = clickplan.classify_cover([bar_h] * n, test_h, None)
    chk("대상 HWND 를 모르면(--target-rect) 시험 창이 아닌 모든 창은 가림", len(no_target["covered"]) == n)
    fail = {"result": "FAIL", "reasons": ["시험 창 수신 6/10"]}
    chk("시험 도중 가림이 있었는데 FAIL -> INCONCLUSIVE 로 낮춤",
        clickplan.demote_if_covered(fail, 4)["result"] == "INCONCLUSIVE")
    chk("가림이 없으면 FAIL 은 FAIL 그대로, PASS 는 가림이 있어도 PASS 그대로 (10/10 이 닿았다는 뜻)",
        clickplan.demote_if_covered(fail, 0)["result"] == "FAIL"
        and clickplan.demote_if_covered({"result": "PASS", "reasons": []}, 4)["result"] == "PASS")


# ---- 5. 명령 간격 ----------------------------------------------------------------------

def test_command_pacing(chk, work):
    print("\n[R2-T0-5] 시험 제어 명령 간격 (앱 틱 500 ms)")
    t = {"now": 0.0}
    slept = []

    def sleep(s):
        slept.append(round(s, 3))
        t["now"] += s

    pacer = appctl.CommandPacer(clock=lambda: t["now"], sleep=sleep)
    log = []

    def write(home, text):
        log.append((round(t["now"], 3), text))

    writer = appctl.CommandWriter("home", pacer=pacer, write=write, sleep=sleep)
    writer.send("first", settle=0.1)
    writer.send("second", settle=0.0)
    gap_between = log[1][0] - log[0][0]
    chk(f"두 명령을 바로 이어 보내도 쓰기 간격이 {appctl.MIN_COMMAND_GAP_S}초 이상 ({gap_between:.2f}초) - 한 틱({appctl.APP_TICK_S}초)에 겹치지 않음",
        gap_between >= appctl.MIN_COMMAND_GAP_S and gap_between > appctl.APP_TICK_S, str(log))
    t["now"] += 5
    before = len(slept)
    writer.send("third", settle=0.0)
    chk("충분히 지난 뒤의 명령은 추가 대기 없음", [s for s in slept[before:] if s > 0] == [] and log[2][0] - log[1][0] >= 5)
    t["now"] = 100.0
    log.clear()
    raw = appctl.CommandWriter("home", pacer=appctl.CommandPacer(gap=0.0, clock=lambda: t["now"], sleep=sleep),
                               write=write, sleep=lambda s: t.__setitem__("now", t["now"] + s))
    raw.send("a", settle=0.1)
    raw.send("b", settle=0.1)
    chk(f"음성 대조군: 간격을 두지 않으면(예전 방식) 두 명령이 {log[1][0] - log[0][0]:.1f}초 간격 = 한 틱({appctl.APP_TICK_S}초) 안에 겹친다",
        log[1][0] - log[0][0] < appctl.APP_TICK_S)
    home = work / "ctl"
    home.mkdir(parents=True, exist_ok=True)
    appctl.write_command_file(home, "dump")
    chk("명령 파일은 원자적으로(임시 파일 없이) control/command.txt 에 한 줄",
        (home / "control" / "command.txt").read_text(encoding="utf-8") == "dump\n"
        and not (home / "control" / "command.txt.tmp").exists())


# ---- 3·4. 창을 띄우는 시험 (--windows) ---------------------------------------------------

def test_windows_regressions(chk):
    """화면 아래쪽에 시험 창·가림 창을 잠깐(각 약 1초) 띄운다. 마우스 입력은 보내지 않는다(보내려 하면 시험이 실패)."""
    import tkinter as tk
    import unittest.mock
    from tests.harness import winmouse
    from tests.harness.clickwin import ClickWindow, Scene
    print("\n[R2-T0-3/4w] 창 시험 - 가림 -> INCONCLUSIVE(입력 없음), 맨 앞으로 올리기, 전체 폭")
    vs = winmouse.virtual_screen()
    args = types.SimpleNamespace(clicks=10, allow_no_target_log=False)
    bar = clicktest.BarLog(pathlib.Path(os.environ.get("TEMP", ".")) / "pcdeck-selftest-no-such-clicks.log")
    small = Rect(vs.left + 100, vs.bottom - 200, vs.left + 500, vs.bottom - 172)
    plan = clicktest.build_plan(args, small, vs)

    def cover_in(scene, topmost, lift):
        r = plan["test_rect"]
        win = tk.Toplevel(scene.root)
        scene.cover = ClickWindow(win, Rect(r.left - 10, r.top - 10, r.right + 10, r.bottom + 10), "#ff0000", topmost=topmost)
        if lift:
            win.lift()
        scene.pump(0.2)

    # (a) 일반(비최상위) 창이 시험 창 위로 올라온 경우 -> 시험 창을 맨 앞으로 올려 해소
    scene = Scene(plan["test_rect"])
    try:
        cover_in(scene, topmost=False, lift=True)
        hits = [winmouse.root_hwnd_at(p.x, p.y) for p in plan["pts"]]
        before = len(clickplan.classify_cover(hits, scene.test.hwnd(), None)["covered"])
        cover, _classes = clicktest.preflight(scene, plan, "normal", None)
        chk(f"일반 창이 시험 창을 가림(재현: {before}/10 지점) -> 맨 앞으로 올린 뒤 사전 점검 통과(가림 0)",
            before > 0 and not cover["covered"] and cover["ok"] == 10, f"before={before} after={len(cover['covered'])}")
    finally:
        scene.destroy()

    # (b) 최상위 창이 가리는 경우 -> 올려도 못 이김 -> INCONCLUSIVE, 입력 0
    def hook(scene_):
        cover_in(scene_, topmost=True, lift=False)

    with unittest.mock.patch.object(winmouse, "move_exact", side_effect=AssertionError("입력 시도 move_exact")), \
         unittest.mock.patch.object(winmouse, "click_left", side_effect=AssertionError("입력 시도 click_left")):
        try:
            res = clicktest.run_mode("normal", plan, vs, bar, args, None, setup=hook)
            err = ""
        except AssertionError as exc:
            res, err = None, str(exc)
    chk("최상위 창이 시험 창을 가림 -> run_mode 가 입력 없이 INCONCLUSIVE (가짜 PASS/FAIL 아님)",
        res is not None and res["verdict"]["result"] == "INCONCLUSIVE" and res["input_sent"] is False
        and res["preflight"]["covered"] == 10 and not res["records"], err or str(res and res["verdict"]))

    # (c) 가림이 없으면 사전 점검 통과 (run_mode 의 입력 단계는 돌리지 않는다)
    scene = Scene(plan["test_rect"])
    try:
        cover, _classes = clicktest.preflight(scene, plan, "normal", None)
        chk("가림이 없는 정상 구성: 사전 점검 10/10 통과", cover["ok"] == 10 and not cover["covered"])
    finally:
        scene.destroy()

    # (d) 화면 폭 전체(가상 화면 전체) 띠
    full = Rect(vs.left, vs.bottom - 200, vs.right, vs.bottom - 172)
    fplan = clicktest.build_plan(args, full, vs)
    scene = Scene(fplan["test_rect"])
    try:
        actual = scene.test.actual_rect()
        hits = [winmouse.root_hwnd_at(p.x, p.y) for p in fplan["pts"]]
        n_ok = sum(1 for h in hits if h == scene.test.hwnd())
        chk(f"전체 폭 띠: 시험 창이 요청과 같은 위치·화면 안 {tuple(actual)} 이고 클릭 지점 {n_ok}/10 이 시험 창을 가리킴",
            actual == fplan["test_rect"] and _inside(actual, vs) and n_ok == 10 and not fplan["problems"],
            f"actual={tuple(actual)} vs={tuple(vs)}")
    finally:
        scene.destroy()
