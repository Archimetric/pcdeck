"""R2-T4 F-02.10 전후 커밋·가용 메모리 기록 (게이트 3 — NSM·E2 데이터원).

  python -I tests/r2/f0210_record.py [--exe <pcdeck.exe>] [--out <결과.json>] [--hold-seconds 40]
    준비: `cargo build --release -p pcdeck` + `cargo test -p pcdeck-core --no-run`(시험 창 프로그램 원본 modes_real-*.exe)

실제 수집기가 도는 release 실앱에서 시험 창 프로그램 3개로 모드를 적용하고, 활성인 채로 `hold-seconds` 동안 둔 뒤 되돌린다.
적용 전에 미리보기 대상이 시험 창 프로그램뿐인지 확인한다(아니면 적용하지 않음). 읽는 것:
  1. `mode_runs` — `commit_before/after_bytes`·`avail_phys_before/after_bytes`·`applied_at_ms` (F-02.10: 적용 전후 커밋·가용)
  2. `mode_run_actions.commit_freed_bytes` — 닫기 확보량(실제로 끝난 인스턴스의 실행 직전 커밋 합)
  3. `resource_samples.active_run_id` — E2 비교용 "샘플 시점에 활성이던 모드 실행" (03 §4.3·§8.x E2, 04-metrics Q-10 평시 분포가 이 열이 비어 있는 행을 평시로 센다).
     표본 간격을 10초로 줄여(`set sample_interval_sec=10` — E1 기간 설정) 활성 구간에 표본이 들어가게 한다.
제품 코드는 고치지 않는다 — 읽기만 한다.
"""
import argparse
import json
import pathlib
import sqlite3
import sys
import time

REPO = pathlib.Path(__file__).resolve().parents[2]
if str(REPO) not in sys.path:
    sys.path.insert(0, str(REPO))
from tests.r1 import winlib  # noqa: E402
from tests.r1.winlib import App  # noqa: E402
from tests.r2 import common  # noqa: E402
from tests.r2.common import TEMP, Checks, ModeReq  # noqa: E402

common.setup_utf8()
C = Checks()
check = C.check


def db(app, sql, args=()):
    con = sqlite3.connect("file:%s?mode=ro" % (app.home / "pcdeck.db").as_posix(), uri=True)
    try:
        return con.execute(sql, args).fetchall()
    finally:
        con.close()


def main(exe, out, hold):
    report = {}
    fx = common.Fixtures("f0210-" + common.stamp())
    app = App(exe, "r2-f0210", ["--no-hotkeys"]).start()  # 실제 수집기
    try:
        check("모드 엔진 시작", app.wait_event("mode-engine started", timeout=20) is not None)
        app.command("set sample_interval_sec=10", settle=0.3)  # E1 기간 설정 (IF-08 경로: 저장 → 수집기 적용). 적용 여부는 아래 표본 간격으로 확인한다
        req = ModeReq(app)
        names = [fx.new_name("obey", i) for i in (1, 2, 3)]
        pids = []
        for nme in names:
            pids += fx.launch(nme)
        pid = req("modes.save", {"preset": {"name": "F-02.10 시험", "kind": "custom", "items": [common.close_item(x) for x in names]}})["ok"]["id"]
        pv = req("modes.preview", {"preset_id": pid})
        ok, targets = common.targets_are_fixtures(pv["ok"]["plan"]["actions"], pids)
        print("  미리보기 대상:", targets, flush=True)
        if not check("안전 게이트: 미리보기 대상 = 시험 창 프로그램 3개뿐", ok and len(targets) == 3, targets):
            return 2
        time.sleep(12)  # 적용 전 표본이 적어도 한 개 들어가게
        ap = req("modes.apply", {"preset_id": pid, "preview_token": pv["ok"]["preview_token"]})
        run_id = ap["ok"]["run_id"]
        check("적용 → active", ap["ok"].get("state") == "active", ap["ok"].get("state"))
        time.sleep(hold)
        rv = req("modes.revert", {"run_id": run_id}, timeout=60)
        check("되돌리기 → reverted", rv["ok"].get("state") == "reverted", rv["ok"].get("state"))
        time.sleep(12)
        run = db(app, "select id,state,started_at_ms,applied_at_ms,reverted_at_ms,commit_before_bytes,commit_after_bytes,avail_phys_before_bytes,"
                      "avail_phys_after_bytes,refused_count,failed_count from mode_runs where id=?", (run_id,))[0]
        keys = ["id", "state", "started_at_ms", "applied_at_ms", "reverted_at_ms", "commit_before_bytes", "commit_after_bytes",
                "avail_phys_before_bytes", "avail_phys_after_bytes", "refused_count", "failed_count"]
        r = dict(zip(keys, run))
        gib = 1024 ** 3
        report["mode_run"] = {k: r[k] for k in keys}
        report["commit_gb"] = {"before": round(r["commit_before_bytes"] / gib, 3), "after": round(r["commit_after_bytes"] / gib, 3),
                               "delta_mib": round((r["commit_after_bytes"] - r["commit_before_bytes"]) / 1048576, 1)}
        report["avail_gb"] = {"before": round(r["avail_phys_before_bytes"] / gib, 3), "after": round(r["avail_phys_after_bytes"] / gib, 3)}
        check("F-02.10: commit_before/after·avail_phys_before/after 네 값이 모두 채워짐(양수)",
              all(isinstance(r[k], int) and r[k] > 0 for k in ("commit_before_bytes", "commit_after_bytes", "avail_phys_before_bytes", "avail_phys_after_bytes")), r)
        check("F-02.10: 적용 시각(applied_at_ms)이 시작 시각 이후, 되돌린 시각이 그 이후", r["started_at_ms"] <= r["applied_at_ms"] <= r["reverted_at_ms"], r)
        freed = db(app, "select action_type,target,status,commit_freed_bytes from mode_run_actions where run_id=? order by seq", (run_id,))
        report["actions"] = [[a[0], a[2], a[3]] for a in freed]
        check("닫기 확보량(commit_freed_bytes)이 동작마다 채워짐", all(a[3] and a[3] > 0 for a in freed), report["actions"])
        # E2: 활성 구간의 표본
        samples = db(app, "select ts_ms, active_run_id from resource_samples order by ts_ms")
        inside = [s for s in samples if r["applied_at_ms"] <= s[0] <= r["reverted_at_ms"]]
        gaps = sorted({round((b[0] - a[0]) / 1000) for a, b in zip(samples, samples[1:])})
        report["sample_gaps_s"] = gaps
        check("표본 간격 10초 설정이 수집기에 적용됨 (표본 사이 간격이 10초 안팎)", len(samples) >= 5 and max(gaps) <= 12, gaps)
        report["samples_total"] = len(samples)
        report["samples_inside_active_window"] = len(inside)
        report["samples_inside_active_run_ids"] = sorted({str(s[1]) for s in inside})
        print("  활성 구간 표본 %d개, active_run_id 값: %s" % (len(inside), report["samples_inside_active_run_ids"]), flush=True)
        check("활성 구간에 수집기 표본이 들어감 (E2 비교 전제)", len(inside) >= 2, len(inside))
        check("E2: 활성 구간 표본의 resource_samples.active_run_id 가 그 실행 번호", bool(inside) and all(s[1] == run_id for s in inside),
              report["samples_inside_active_run_ids"])
    finally:
        try:
            fx.stop_all()
        finally:
            report["exit"] = app.quit()
        p, f = C.summary()
        report["results"], report["pass"], report["fail"] = C.results, p, f
        pathlib.Path(out).write_text(json.dumps(report, ensure_ascii=False, indent=1), encoding="utf-8")
        print("PASS %d / FAIL %d -> %s" % (p, f, out))
    return 0 if C.summary()[1] == 0 else 1


if __name__ == "__main__":
    ap = argparse.ArgumentParser(description=__doc__.splitlines()[0])
    ap.add_argument("--exe", default=str(common.release_exe()))
    ap.add_argument("--out", default=str(TEMP / f"pcdeck-r2-f0210-{common.stamp()}.json"))
    ap.add_argument("--hold-seconds", type=float, default=40)
    a = ap.parse_args()
    winlib.setup_utf8()
    sys.exit(main(a.exe, a.out, a.hold_seconds))
