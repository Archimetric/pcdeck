"""R1-T6 실앱 상주 메모리 1회 측정 (게이트 3, F-D2 B=100 MiB).

  python -I run_mem.py <exe> <라벨> [--idle-seconds 600] [--dashboard-open-seconds 30] [--after-close-seconds 300]

실제 release 앱(--test-mode 만, 실제 수집기, 전역 단축키 켬)을 시험 홈으로 띄우고 tests/harness/memmeter.py 로
10분 유휴 -> 대시보드 열기 30초 -> 닫기 -> 5분 뒤 재측정한다 (프로세스 트리 Private WS · Private Bytes).
- 대시보드 열기는 harness 의 dashboard_step 를 바꿔 `command.txt` 의 `dashboard open home` / `dashboard close` 로 보낸다
  (사용자 진입점과 같은 IF-09 쪽 Action::OpenDashboard 경로를 시험 제어 명령이 탄다).
- 열 때만 포커스를 가져가므로, 사용자가 쉬는 중(유휴 20초 이상)일 때까지 최대 15분 기다린 뒤 연다. 기다린 시간은 기록한다.
- 끝나면 app_self_samples(AC-30)를 읽기 전용으로 읽고, 정상 종료(quit.txt) 후 남은 프로세스를 확인한다.
"""
import argparse
import os
import pathlib
import sqlite3
import sys
import time

sys.path.insert(0, os.path.dirname(os.path.abspath(__file__)))
import winlib  # noqa: E402

winlib.setup_utf8()


def read_self_samples(db_path):
    # 읽기 전용(uri mode=ro) - 앱은 이미 종료된 뒤다
    con = sqlite3.connect(f"file:{db_path.as_posix()}?mode=ro", uri=True)
    try:
        cur = con.execute(
            "SELECT ts_ms, core_private_bytes, child_private_bytes, total_private_bytes, private_working_set_bytes,"
            " cpu_percent, handle_count, uptime_ms, dashboard_open, app_version FROM app_self_samples ORDER BY ts_ms")
        cols = [d[0] for d in cur.description]
        return [dict(zip(cols, r)) for r in cur.fetchall()]
    finally:
        con.close()


def main():
    ap = argparse.ArgumentParser()
    ap.add_argument("exe")
    ap.add_argument("label")
    ap.add_argument("--idle-seconds", type=float, default=600)
    ap.add_argument("--dashboard-open-seconds", type=float, default=30)
    ap.add_argument("--after-close-seconds", type=float, default=300)
    ap.add_argument("--out-dir", required=True)
    a = ap.parse_args()

    out_dir = pathlib.Path(a.out_dir)
    out_dir.mkdir(parents=True, exist_ok=True)
    bg = winlib.background_conditions()
    winlib.write_json(out_dir / f"bg-{a.label}.json", bg)
    print("[배경]", bg, flush=True)

    app = winlib.App(a.exe, f"mem-{a.label}", args=[])
    os.environ["PCDECK_HOME"] = str(app.home)  # harness 의 PCDECK_HOME 게이트용
    from tests.harness import memmeter  # 정식 하네스 tests/harness (winlib 가 저장소 루트를 sys.path 에 넣음)

    waited = {}

    def dashboard_step(mode, home, text, prompt):
        if text == "open":
            ok, w, idle = winlib.wait_user_idle(20, 900)
            waited.update(open_wait_s=round(w), user_idle_ok=ok, user_idle_s=round(idle))
            print(f"  [대시보드 열기 전 유휴 대기] {waited}", flush=True)
            n = len(app.events_lines())
            app.command("dashboard open home", settle=0.3)
            ln = app.wait_event("dashboard-open generation", timeout=20, since=n)
            print(f"  [대시보드 열림 확인] {ln}", flush=True)
        else:
            n = len(app.events_lines())
            app.command("dashboard close", settle=0.3)
            ln = app.wait_event("dashboard-closed", timeout=20, since=n)
            print(f"  [대시보드 닫힘 확인] {ln}", flush=True)

    memmeter.dashboard_step = dashboard_step

    started = time.time()
    app.start()
    print(f"[시작] pid={app.pid} home={app.home.name} exe_sha={a.exe}", flush=True)
    time.sleep(8)  # 시작 직후 한 번의 초기화(수집기 첫 표본·창 생성)가 가라앉게. memmeter 는 이후 idle_seconds 를 잰다
    code = memmeter.main(["--pid", str(app.pid), "--label", a.label, "--idle-seconds", str(a.idle_seconds),
                          "--dashboard", "auto", "--dashboard-open-seconds", str(a.dashboard_open_seconds),
                          "--after-close-seconds", str(a.after_close_seconds), "--wait-start", "5",
                          "--out-dir", str(out_dir)])
    print(f"[memmeter 종료 코드] {code}", flush=True)

    run_info = {"memmeter_exit": code, "waited": waited, "started_epoch": started, "events_tail": app.events_lines()[-12:]}
    rc = None
    try:
        rc = app.quit()
    except RuntimeError as exc:
        run_info["quit_error"] = str(exc)
    run_info["app_exit_code"] = rc
    time.sleep(2)

    from tests.harness import winproc
    left = [p.exe for p in winproc.list_processes() if p.pid == app.pid]
    run_info["pcdeck_pid_still_running"] = bool(left)
    db = app.home / "pcdeck.db"
    try:
        rows = read_self_samples(db)
        run_info["app_self_samples"] = rows
    except Exception as exc:  # noqa: BLE001
        run_info["app_self_samples_error"] = repr(exc)
    winlib.write_json(out_dir / f"run-{a.label}.json", run_info)
    print(f"[완료] app_self_samples 행 {len(run_info.get('app_self_samples', []))}", flush=True)
    return code


if __name__ == "__main__":
    sys.exit(main())
