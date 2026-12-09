"""R2-T4 실앱 상주 메모리 측정 (게이트 5, F-D2 B = 100 MiB = 0.1 GB).

  python -I tests/r2/run_mem_r2.py standard <라벨> --out-dir <폴더> [--idle-seconds 600] [--dashboard-open-seconds 30] [--after-close-seconds 300]
  python -I tests/r2/run_mem_r2.py postuse  <라벨> --out-dir <폴더> [--idle-seconds 600]

standard: release 실앱(--test-mode 만 — 실제 수집기, 모드 엔진 작업 스레드 켜짐, 전역 단축키 켬), 대시보드 닫힘, 10분 유휴 →
          대시보드(작업 모드 탭) 열기 30초 → 닫기 → 5분 뒤 재측정. R1-T6 `tests/r1/run_mem.py` 와 같은 조건 + 모드 엔진.
postuse : 같은 앱에서 ① 60초 유휴(적용 전) ② 이 시험이 띄운 시험 창 프로그램 3개로 모드 1개를 **적용 → 되돌리기**(IF-09 제어 명령,
          미리보기 대상이 시험 창 프로그램뿐인지 확인한 뒤에만 적용) ③ 사용 직후 30초 ④ 10분 유휴. 엔진 사용 뒤 메모리 잔류를 본다.
          끝나면 그 적용의 `mode_runs`(전후 커밋·가용 — F-02.10)를 읽는다.
실제 마우스를 쓰지 않는다. 대시보드를 열 때만 포커스를 가져가므로 사용자 유휴 20초 이상을 기다린다(최대 15분). 이 시험이 띄운 PID 만 정상 종료한다.
"""
import argparse
import json
import os
import pathlib
import sqlite3
import sys
import time

REPO = pathlib.Path(__file__).resolve().parents[2]
if str(REPO) not in sys.path:
    sys.path.insert(0, str(REPO))
from tests.r1 import winlib  # noqa: E402
from tests.r2 import common  # noqa: E402

winlib.setup_utf8()


def read_self_samples(db_path):
    con = sqlite3.connect(f"file:{db_path.as_posix()}?mode=ro", uri=True)
    try:
        cur = con.execute(
            "SELECT ts_ms, core_private_bytes, child_private_bytes, total_private_bytes, private_working_set_bytes,"
            " cpu_percent, handle_count, uptime_ms, dashboard_open, app_version FROM app_self_samples ORDER BY ts_ms")
        cols = [d[0] for d in cur.description]
        return [dict(zip(cols, r)) for r in cur.fetchall()]
    finally:
        con.close()


def read_runs(db_path):
    con = sqlite3.connect(f"file:{db_path.as_posix()}?mode=ro", uri=True)
    try:
        cur = con.execute(
            "SELECT id, state, trigger_source, started_at_ms, applied_at_ms, reverted_at_ms, commit_before_bytes, commit_after_bytes,"
            " avail_phys_before_bytes, avail_phys_after_bytes, refused_count, failed_count FROM mode_runs ORDER BY id")
        cols = [d[0] for d in cur.description]
        runs = [dict(zip(cols, r)) for r in cur.fetchall()]
        acts = con.execute("SELECT run_id, seq, action_type, status, reason, commit_freed_bytes FROM mode_run_actions ORDER BY run_id, seq").fetchall()
        return runs, [list(a) for a in acts]
    finally:
        con.close()


class Req:
    """IF-09 제어 명령(`mode req`) 도우미."""

    def __init__(self, app):
        self.app = app
        self.n = 0

    def __call__(self, cmd, args, timeout=40):
        self.n += 1
        rid = 900 + self.n
        n0 = len(self.app.events_lines())
        self.app.command("mode req " + json.dumps({"v": 1, "id": rid, "cmd": cmd, "args": args}, ensure_ascii=False), settle=0.3)
        ln = self.app.wait_event(f"mode-reply id={rid} ", timeout=timeout, since=n0)
        if ln is None:
            raise RuntimeError(f"응답 없음: {cmd}")
        return json.loads(ln.split(" json=", 1)[1])


def use_engine_once(app, info):
    """시험 창 프로그램 3개로 모드 1개 적용 → 되돌리기. 미리보기 대상이 시험 창 프로그램뿐이 아니면 적용하지 않고 RuntimeError."""
    fx = common.Fixtures("memuse-" + common.stamp())
    req = Req(app)
    try:
        names = [fx.new_name("obey", i) for i in (1, 2, 3)]
        pids = []
        for n in names:
            pids += fx.launch(n)
        saved = req("modes.save", {"preset": {"name": "메모리 시험", "kind": "custom", "items": [common.close_item(n) for n in names]}})
        pid = saved["ok"]["id"]
        pv = req("modes.preview", {"preset_id": pid})
        ok, targets = common.targets_are_fixtures(pv["ok"]["plan"]["actions"], pids)
        print("  미리보기 대상:", targets, flush=True)
        info["preview_targets_are_fixtures_only"] = ok
        if not ok or len(targets) != 3:
            raise RuntimeError(f"미리보기 대상이 시험 창 프로그램 3개뿐이 아님: {targets}")
        t0 = time.monotonic()
        ap = req("modes.apply", {"preset_id": pid, "preview_token": pv["ok"]["preview_token"]})
        info["apply_seconds"] = round(time.monotonic() - t0, 1)
        info["apply_reply_state"] = ap.get("ok", {}).get("state")
        run_id = ap["ok"]["run_id"]
        time.sleep(2.0)
        rv = req("modes.revert", {"run_id": run_id})
        info["revert_reply_state"] = rv.get("ok", {}).get("state")
        time.sleep(2.0)
    finally:
        fx.stop_all()


def main():
    ap = argparse.ArgumentParser()
    ap.add_argument("kind", choices=["standard", "postuse"])
    ap.add_argument("label")
    ap.add_argument("--exe", default=str(common.release_exe()))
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
    os.environ["PCDECK_HOME"] = str(app.home)
    from tests.harness import memmeter, winproc

    info = {"kind": a.kind, "waited": {}, "started_epoch": time.time()}

    def dashboard_step(mode, home, text, prompt):
        if text == "open":
            ok, w, idle = winlib.wait_user_idle(20, 900)
            info["waited"].update(open_wait_s=round(w), user_idle_ok=ok, user_idle_s=round(idle))
            print(f"  [대시보드 열기 전 유휴 대기] {info['waited']}", flush=True)
            n = len(app.events_lines())
            app.command("dashboard open modes", settle=0.3)
            ln = app.wait_event("dashboard-open generation", timeout=20, since=n)
            print(f"  [대시보드 열림 확인] {ln}", flush=True)
        else:
            n = len(app.events_lines())
            app.command("dashboard close", settle=0.3)
            ln = app.wait_event("dashboard-closed", timeout=20, since=n)
            print(f"  [대시보드 닫힘 확인] {ln}", flush=True)

    memmeter.dashboard_step = dashboard_step

    app.start()
    print(f"[시작] kind={a.kind} pid={app.pid} home={app.home.name}", flush=True)
    check_engine = app.wait_event("mode-engine started", timeout=20)
    info["mode_engine_started"] = check_engine is not None
    print(f"[모드 엔진] {check_engine}", flush=True)
    time.sleep(8)
    codes = {}
    base_args = ["--pid", str(app.pid), "--wait-start", "5", "--out-dir", str(out_dir)]
    if a.kind == "standard":
        codes["main"] = memmeter.main(base_args + ["--label", a.label, "--idle-seconds", str(a.idle_seconds), "--dashboard", "auto",
                                                   "--dashboard-open-seconds", str(a.dashboard_open_seconds),
                                                   "--after-close-seconds", str(a.after_close_seconds)])
    else:
        codes["pre"] = memmeter.main(base_args + ["--label", a.label + "-pre", "--idle-seconds", "60", "--dashboard", "none"])
        try:
            use_engine_once(app, info)
        except Exception as exc:  # noqa: BLE001
            info["use_error"] = repr(exc)
            print("[모드 사용 실패]", exc, flush=True)
        codes["after_use"] = memmeter.main(base_args + ["--label", a.label + "-after", "--idle-seconds", "30", "--dashboard", "none"])
        codes["idle"] = memmeter.main(base_args + ["--label", a.label + "-idle", "--idle-seconds", str(a.idle_seconds), "--dashboard", "none"])
    info["memmeter_exit"] = codes
    print(f"[memmeter 종료 코드] {codes}", flush=True)

    info["events_tail"] = app.events_lines()[-10:]
    rc = None
    try:
        rc = app.quit()
    except RuntimeError as exc:
        info["quit_error"] = str(exc)
    info["app_exit_code"] = rc
    time.sleep(2)
    info["pcdeck_pid_still_running"] = any(p.pid == app.pid for p in winproc.list_processes())
    db = app.home / "pcdeck.db"
    try:
        info["app_self_samples"] = read_self_samples(db)
        info["mode_runs"], info["mode_run_actions"] = read_runs(db)
    except Exception as exc:  # noqa: BLE001
        info["db_error"] = repr(exc)
    winlib.write_json(out_dir / f"run-{a.label}.json", info)
    print(f"[완료] app_self_samples 행 {len(info.get('app_self_samples', []))}", flush=True)
    return 0


if __name__ == "__main__":
    sys.exit(main())
