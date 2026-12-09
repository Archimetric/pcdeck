"""하네스 자기 시험.  python -I tests/harness/selftest.py [--windows]   (0 = 전부 통과)

R2-T0: spikes/harness 에서 tests/harness 로 옮기며 CLI 를 `python -I` 로 실행해 시험하고, 고친 결함 5가지의
회귀 시험(selftest_r2t0.py)을 [10] 에 더했다. 창을 띄우는 회귀 시험은 --windows 에서만 돈다.

- 실제 마우스는 쓰지 않는다. clicktest 는 --dry-run 과 좌표 계산 단위 시험만 돌린다
  (실제 클릭 시험은 R0-T6 에서 사용자가 PC 를 쓰지 않는 시간에).
- memmeter 는 가짜 대상(python 프로세스 트리, 자식·손자)으로 합산 정확도를 검증한다.
- --windows: 화면 구석에 시험 창·투명 창을 약 1초 띄워 WindowFromPoint 로 대조군 구조를 확인한다(입력 없음).
- 시험 홈은 %TEMP%\\pcdeck-selftest-home (같은 이름을 덮어쓴다, 파일을 지우지 않는다).
"""

import json
import os
import pathlib
import subprocess
import sys
import tempfile
import time

if __package__ in (None, ""):  # `python -I tests/harness/<이름>.py` 직접 실행 - README "실행 방법" 참고
    # -I 는 cwd·스크립트 폴더를 sys.path 에 넣지 않는다. cwd 가 아니라 '이 파일 위치에서 계산한' 저장소 루트만 명시 추가.
    sys.path.insert(0, os.path.dirname(os.path.dirname(os.path.dirname(os.path.abspath(__file__)))))

from tests.harness import selftest_units as units
from tests.harness import winproc
from tests.harness.fake_target import gui_python
from tests.harness.isolation_check import IsolationGuard
from tests.harness.memsample import MIB, take_sample
from tests.harness.pcdeck_env import setup_utf8
from tests.harness.proctree import TreeTracker

HERE = pathlib.Path(__file__).resolve().parent
HOME = pathlib.Path(tempfile.gettempdir()) / "pcdeck-selftest-home"
CTRL, STOP = HOME / "control", HOME / "stop.txt"
RESULTS = []


def chk(name, cond, detail=""):
    RESULTS.append((bool(cond), name, detail))
    print(f"  [{'OK ' if cond else 'FAIL'}] {name}" + ("" if cond or not detail else f"  <- {detail}"))


def env_without_home(**extra):
    env = {k: v for k, v in os.environ.items() if k != "PCDECK_HOME"}
    env["PYTHONUTF8"] = "1"
    env.update(extra)
    return env


def run_cli(script, args, env):
    # -I: 사용자 사이트·cwd·PYTHON* 환경 변수를 무시하는 격리 모드 - 하네스 CLI 가 이 모드에서 돌아야 한다 (R2-T0)
    return subprocess.run([sys.executable, "-I", str(HERE / script), *args], capture_output=True,
                          encoding="utf-8", errors="replace", env=env)


def test_gate():
    print("\n[1] PCDECK_HOME 게이트 (시작 거부 + 해제 안내)")
    ops = pathlib.Path(os.environ.get("LOCALAPPDATA", "")) / "pcdeck"
    existed = ops.exists()
    for script, args in (("memmeter.py", ["--pid", "4"]), ("clicktest.py", ["--target-rect", "0,0,10,10", "--dry-run"])):
        r = run_cli(script, args, env_without_home())
        chk(f"{script}: PCDECK_HOME 없으면 거부(코드 2) + 해제 방법 출력",
            r.returncode == 2 and "PCDECK_HOME" in r.stderr and "해제 방법" in r.stderr and "$env:PCDECK_HOME" in r.stderr,
            f"rc={r.returncode} {r.stderr[:80]!r}")
    for label, bad in (("운영 데이터 폴더", ops), ("~/.claude 하위", pathlib.Path.home() / ".claude" / "x")):
        r = run_cli("memmeter.py", ["--pid", "4"], env_without_home(PCDECK_HOME=str(bad)))
        chk(f"보호 경로({label})를 PCDECK_HOME 으로 쓰면 거부", r.returncode == 2 and "보호 대상" in r.stderr,
            f"rc={r.returncode}")
    chk("거부가 보호 폴더를 만들지 않음", ops.exists() == existed)


def test_win32_basics():
    print("\n[2] Win32 구조체 크기·기본 호출·합계 보정 (자기 프로세스)")
    from tests.harness.winmouse import INPUT
    import ctypes
    chk("sizeof(INPUT) == 40 (64비트, SendInput cbSize 일치)", ctypes.sizeof(INPUT) == 40, str(ctypes.sizeof(INPUT)))
    chk("sizeof(PROCESSENTRY32W) == 568", ctypes.sizeof(winproc.PROCESSENTRY32W) == 568)
    chk("sizeof(PROCESS_MEMORY_COUNTERS_EX) == 80", ctypes.sizeof(winproc.PROCESS_MEMORY_COUNTERS_EX) == 80)
    me = {p.pid: p for p in winproc.list_processes()}.get(os.getpid())
    chk("프로세스 목록에 자기 PID 가 있고 부모 PID 가 맞음", me is not None and me.ppid == os.getppid())
    chk("생성 시각 조회", winproc.creation_time(os.getpid()) is not None)
    before = winproc.memory_of(os.getpid())
    chk("자기 프로세스 메모리 읽기: status ok, PrivateWS <= WS", before["status"] == "ok"
        and 0 < before["private_ws"] <= before["ws"], str(before))
    block = bytearray(b"\x5a") * (64 * MIB)
    after = winproc.memory_of(os.getpid())
    for key in ("private_ws", "private_bytes"):
        delta = (after[key] - before[key]) / MIB
        chk(f"64 MiB 할당 보정: {key} 증가 {delta:.1f} MiB (±5% = 60.8~67.2)", 60.8 <= delta <= 67.2)
    del block


def start_fake(allocs, dash=0, lifetime=120, exit_after=None, exit_role=None):
    CTRL.mkdir(parents=True, exist_ok=True)
    STOP.write_text("run", encoding="utf-8")
    (CTRL / "dashboard.txt").write_text("close", encoding="utf-8")
    cmd = [gui_python(), str(HERE / "fake_target.py"), "--control", str(CTRL), "--stop-file", str(STOP),
           "--alloc", ",".join(map(str, allocs)), "--dash-mib", str(dash), "--lifetime", str(lifetime)]
    if exit_after is not None:
        cmd += ["--exit-after", str(exit_after), "--exit-after-role", exit_role]
    return subprocess.Popen(cmd, stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL, creationflags=0x08000000)


def stop_fake(proc, tracker=None):
    """강제 종료 없이 stop 신호로 스스로 끝나게 하고, 트리가 완전히 비는 것까지 기다린다."""
    STOP.write_text("stop", encoding="utf-8")
    tracker = tracker or TreeTracker(pid=proc.pid)
    end = time.monotonic() + 30
    while time.monotonic() < end:
        if not tracker.update(winproc.list_processes(), winproc.creation_time) and proc.poll() is not None:
            return
        time.sleep(0.3)
    chk("가짜 대상이 stop 신호로 끝남", False)


def settle(tracker, want, timeout=20):
    """트리가 want 개가 되고 값이 안정될 때까지 기다린 뒤 표본 3개의 중앙값 Sample 을 돌려준다."""
    t0, end = time.monotonic(), time.monotonic() + timeout
    while time.monotonic() < end:
        if take_sample(tracker, "settle", t0).proc_count == want:
            break
        time.sleep(0.5)
    time.sleep(2.5)
    samples = sorted((take_sample(tracker, "m", t0) for _ in range(3)), key=lambda s: s.private_ws)
    return samples[1]


def wait_count(tracker, want, timeout=40):
    """트리 프로세스 수가 want 가 될 때까지 1초 간격으로 측정하고 그때의 Sample 을 돌려준다."""
    t0, end = time.monotonic(), time.monotonic() + timeout
    while True:
        s = take_sample(tracker, "wait", t0)
        if s.proc_count == want or time.monotonic() > end:
            return s
        time.sleep(1.0)


def wmi_private_ws(pids):
    ps = ("$p=@(%s); Get-CimInstance Win32_PerfFormattedData_PerfProc_Process | "
          "Where-Object { $p -contains $_.IDProcess } | ForEach-Object { \"$($_.IDProcess),$($_.WorkingSetPrivate)\" }"
          % ",".join(map(str, pids)))
    r = subprocess.run(["powershell", "-NoProfile", "-NonInteractive", "-Command", ps],
                       capture_output=True, encoding="utf-8", errors="replace", timeout=60)
    rows = [line.split(",") for line in r.stdout.split() if "," in line]
    return {int(a): int(b) for a, b in rows}


def test_fake_tree():
    print("\n[3] memmeter 합산 검증 - 가짜 대상 (root -> A, B -> C(손자))")
    allocs = (20, 40, 50, 70)  # 합 180 MiB
    base_proc = start_fake((0, 0, 0, 0))
    tracker = TreeTracker(pid=base_proc.pid)
    base = settle(tracker, 4)
    chk(f"기준선 대상: 프로세스 4개(루트+자식 2+손자 1) 감지", base.proc_count == 4, str(base.proc_count))
    stop_fake(base_proc)

    proc = start_fake(allocs)
    tracker = TreeTracker(pid=proc.pid)
    loaded = settle(tracker, 4)
    pids = [r["pid"] for r in loaded.rows]
    chk("부하 대상: 프로세스 4개 감지", loaded.proc_count == 4)
    for key, label in (("private_ws", "Private WS"), ("private_bytes", "Private Bytes")):
        delta = (getattr(loaded, key) - getattr(base, key)) / MIB
        chk(f"합계 증가분 {label}: {delta:.1f} MiB vs 할당 합 180 MiB (±5% = 171~189)", 171 <= delta <= 189)
    try:
        wmi = wmi_private_ws(pids)
        ours, theirs = loaded.private_ws / MIB, sum(wmi.values()) / MIB
        chk(f"교차 확인: 성능 카운터 WorkingSetPrivate 합 {theirs:.1f} MiB vs 우리 {ours:.1f} MiB (±5% 또는 3 MiB)",
            len(wmi) == 4 and abs(ours - theirs) <= max(3, 0.05 * theirs))
    except Exception as exc:  # 교차 확인은 보조 증거 - 환경 문제로 못 돌리면 실패가 아니라 미실행
        print(f"  [SKIP] 성능 카운터 교차 확인 미실행: {exc.__class__.__name__}")
    stop_fake(proc)

    print("  -- 프로세스가 중간에 사라지는 경우")
    proc = start_fake(allocs, lifetime=60, exit_after=14, exit_role="a")
    tracker = TreeTracker(pid=proc.pid)
    full = settle(tracker, 4)
    lost = wait_count(tracker, 3)
    chk(f"자식 A(40 MiB) 종료 후 합계가 줄고 예외 없이 계속 측정: 4 -> {lost.proc_count}개, "
        f"{(full.private_ws - lost.private_ws) / MIB:.1f} MiB 감소", lost.proc_count == 3
        and 30 <= (full.private_ws - lost.private_ws) / MIB <= 60)  # 40 MiB 할당 + 인터프리터 자체(약 10 MiB): 상한 50 은 경계값이라 흔들렸다(R2-T0)
    stop_fake(proc, tracker)

    print("  -- 루트가 먼저 죽고 고아가 남는 경우")
    proc = start_fake(allocs, lifetime=60, exit_after=14, exit_role="root")
    tracker = TreeTracker(pid=proc.pid)
    settle(tracker, 4)
    orphans = wait_count(tracker, 3)
    chk(f"루트 종료 후에도 고아 자식·손자 3개를 계속 합산: {orphans.proc_count}개, 루트 종료 확인={proc.poll() is not None}",
        orphans.proc_count == 3 and proc.poll() is not None)
    stop_fake(proc, tracker)


def test_scenario_cli():
    print("\n[4] memmeter CLI 시나리오 (유휴 -> 대시보드 열기 -> 닫기 -> 재측정, 축소 시간)")
    proc = start_fake((0, 0, 0, 0), dash=30, lifetime=120)
    time.sleep(3)
    out = HOME / "out"
    r = run_cli("memmeter.py", ["--pid", str(proc.pid), "--label", "selftest", "--interval", "1", "--idle-seconds", "6",
                                "--dashboard", "auto", "--dashboard-open-seconds", "5", "--after-close-seconds", "6",
                                "--wait-start", "10", "--out-dir", str(out)], env_without_home(PCDECK_HOME=str(HOME)))
    chk("memmeter 종료 코드 0 (완료 + 격리 통과)", r.returncode == 0, f"rc={r.returncode} {r.stderr[-200:]}")
    chk("출력에 격리 검사(RG5) 결과 포함", "격리 검사 (RG5): 통과" in r.stdout, r.stdout[-300:])
    summaries = sorted(out.glob("memmeter-selftest-*-summary.json"))
    s = json.loads(summaries[-1].read_text(encoding="utf-8"))
    idle, peak, after = s["m_idle"], s["dashboard_peak"], s["m_after_close"]
    up = peak["private_ws"]["mib"] - idle["private_ws"]["mib"]
    chk(f"요약 JSON: 프로세스 4개, 대시보드 열면 +{up:.1f} MiB (할당 30 MiB, ±5 MiB)", idle["proc_count"] == 4
        and 25 <= up <= 35)
    delta = after["private_ws"]["mib"] - idle["private_ws"]["mib"]
    chk(f"요약 JSON: 닫은 뒤 재측정이 유휴 대비 {delta:+.1f} MiB (±5 MiB 안으로 원복)", abs(delta) <= 5)
    chk("요약 JSON: MiB 와 GB 병기 + 판정 필드", "GB" in idle["private_ws"]["text"] and "MiB" in idle["private_ws"]["text"]
        and s["verdict"]["private_ws"] in ("pass", "gray", "fail") and s["verdict"]["usable"], idle["private_ws"]["text"])
    main_csvs = sorted(p for p in out.glob("memmeter-selftest-*.csv") if not p.name.endswith("-procs.csv"))
    csv_lines = main_csvs[-1].read_text(encoding="utf-8").splitlines()
    chk(f"CSV 합계 파일: 헤더 + 표본 {len(csv_lines) - 1}줄 (>= 17)", len(csv_lines) >= 18)
    print(f"      유휴 {idle['private_ws']['text']}, 열림 {peak['private_ws']['text']}, 닫은 뒤 {after['private_ws']['text']}")
    stop_fake(proc)


def test_click_dry_run():
    print("\n[5] clicktest --dry-run (입력·창 생성 없음)")
    env = env_without_home(PCDECK_HOME=str(HOME))
    r = run_cli("clicktest.py", ["--target-rect", "100,0,500,28", "--dry-run"], env)
    plan = json.loads(r.stdout[r.stdout.index("{"):])
    pts = plan["points"]
    chk("dry-run: 종료 코드 0, 'DRY-RUN' 명시, 클릭 지점 10개, 전부 막대(100,0,500,28) 바깥", r.returncode == 0
        and "DRY-RUN" in r.stdout and len(pts) == 10 and all(p[1] >= 28 for p in pts) and not plan["problems"])
    r = run_cli("clicktest.py", ["--target-rect", "0,100000,500,100028", "--dry-run"], env)
    chk("dry-run: 화면 아래 공간이 없는 대상은 시험 불가로 보고(코드 2 + problems 비어 있지 않음)",
        r.returncode == 2 and bool(json.loads(r.stdout[r.stdout.index("{"):])["problems"]))
    from tests.harness import winmouse
    hwnd = winmouse.find_class("Shell_TrayWnd")
    r = run_cli("clicktest.py", ["--target-hwnd", hex(hwnd), "--dry-run"], env)
    plan = json.loads(r.stdout[r.stdout.index("{"):])
    chk("dry-run: HWND(작업 표시줄, 읽기 전용) 로 사각형을 읽어 계획 산출", tuple(plan["target_rect"]) == tuple(winmouse.window_rect(hwnd)))


def main():
    setup_utf8()
    HOME.mkdir(parents=True, exist_ok=True)
    from tests.harness import winmouse
    winmouse.set_dpi_aware()  # 부모 프로세스도 clicktest 와 같은 좌표계(물리 픽셀)로 창 사각형을 읽게
    os.environ["PCDECK_HOME"] = str(HOME)
    guard = IsolationGuard(report_dir=HOME / "out")
    guard.begin()
    test_gate()
    test_win32_basics()
    print("\n[6] 클릭 계산 단위 시험")
    units.test_click_geometry(chk)
    units.test_norm_convergence(chk)
    units.test_judges(chk)
    print("\n[7] 트리 추적 단위 시험")
    units.test_tree_tracker(chk)
    print("\n[8] 격리 검사 음성 대조군")
    units.test_isolation_negative_control(chk, HOME / "iso")
    units.test_metadata_only(chk)
    test_fake_tree()
    test_scenario_cli()
    test_click_dry_run()
    if "--windows" in sys.argv:
        print("\n[5b] 창을 약 1초씩 띄워 WindowFromPoint 로 대조군 구조 확인 (입력 없음)")
        from tests.harness import selftest_windows
        selftest_windows.test_windows_hit_only(chk)
    print("\n[10] R2-T0 회귀 시험 (고친 결함 5가지)")
    from tests.harness import selftest_r2t0 as r2t0
    r2t0.test_isolated_mode(chk, HOME / "r2t0-iso")
    r2t0.test_exiting_process_samples(chk)
    r2t0.test_exit_detection(chk)
    r2t0.test_click_plan_fullwidth(chk)
    r2t0.test_cover_judgement(chk)
    r2t0.test_command_pacing(chk, HOME / "r2t0-ctl")
    if "--windows" in sys.argv:
        r2t0.test_windows_regressions(chk)
    print("\n[9] 이 자기 시험 자체가 실제 ~/.claude·운영 폴더를 건드리지 않았는가 (RG5)")
    chk("실행 전후 엄격 대상 메타데이터 동일", guard.end())
    failed = [r for r in RESULTS if not r[0]]
    print(f"\n결과: {len(RESULTS) - len(failed)}/{len(RESULTS)} 통과" + ("" if not failed else f", 실패 {len(failed)}건"))
    return 1 if failed else 0


if __name__ == "__main__":
    sys.exit(main())
