"""시험 홈의 pcdeck.db 를 읽기 전용으로 요약한다 (앱이 끝난 뒤). AC-30·AC-49·AC-03 의 DB 증거.

  python -I db_report.py <PCDECK_HOME 폴더> <출력 json>
"""
import json
import pathlib
import sqlite3
import sys

sys.stdout.reconfigure(encoding="utf-8", errors="replace")


def main():
    home = pathlib.Path(sys.argv[1])
    out = pathlib.Path(sys.argv[2])
    db = home / "pcdeck.db"
    con = sqlite3.connect(f"file:{db.as_posix()}?mode=ro", uri=True)
    res = {"home_name": home.name}

    # resource_samples: 행 수·간격·컬럼별 NULL 수
    cols = [r[1] for r in con.execute("PRAGMA table_info(resource_samples)")]
    n = con.execute("SELECT COUNT(*) FROM resource_samples").fetchone()[0]
    res["resource_samples"] = {"rows": n, "non_null": {}}
    for c in cols:
        res["resource_samples"]["non_null"][c] = con.execute(f"SELECT COUNT({c}) FROM resource_samples").fetchone()[0]
    ts = [r[0] for r in con.execute("SELECT ts_ms FROM resource_samples ORDER BY ts_ms")]
    gaps = [round((b - a) / 1000, 1) for a, b in zip(ts, ts[1:])]
    if gaps:
        res["resource_samples"]["gap_s"] = {"min": min(gaps), "max": max(gaps), "median": sorted(gaps)[len(gaps) // 2]}

    # app_self_samples
    rows = con.execute("SELECT ts_ms, core_private_bytes, child_private_bytes, total_private_bytes, "
                       "private_working_set_bytes, cpu_percent, handle_count, uptime_ms, dashboard_open "
                       "FROM app_self_samples ORDER BY ts_ms").fetchall()
    res["app_self_samples"] = {
        "rows": len(rows),
        "gap_s": [round((b[0] - a[0]) / 1000, 1) for a, b in zip(rows, rows[1:])],
        "child_gt0_rows": sum(1 for r in rows if r[2] > 0),
        "dashboard_open_rows": sum(1 for r in rows if r[8] == 1),
        "total_eq_core_plus_child": all(r[3] == r[1] + r[2] for r in rows),
        "first_last_total_mib": [round(rows[0][3] / 1048576, 1), round(rows[-1][3] / 1048576, 1)] if rows else None,
        "max_total_mib": round(max(r[3] for r in rows) / 1048576, 1) if rows else None,
        "rows_detail": [{"t_s": round((r[0] - rows[0][0]) / 1000), "core_mib": round(r[1] / 1048576, 1),
                         "child_mib": round(r[2] / 1048576, 1), "pws_mib": (round(r[4] / 1048576, 1) if r[4] else None),
                         "cpu": r[5], "handles": r[6], "dash": r[8]} for r in rows],
    }

    # event_log
    kinds = con.execute("SELECT kind, COUNT(*) FROM event_log GROUP BY kind ORDER BY 2 DESC").fetchall()
    res["event_log_kinds"] = {k: c for k, c in kinds}
    res["capability_probe"] = [
        {"level": r[0], "subject": r[1], "detail": r[2]}
        for r in con.execute("SELECT level, subject, detail_json FROM event_log WHERE kind='capability_probe' ORDER BY ts_ms")]
    # alerts
    acols = [r[1] for r in con.execute("PRAGMA table_info(alerts)")]
    res["alerts"] = {"columns": acols, "rows": [list(r) for r in con.execute("SELECT * FROM alerts ORDER BY 1")]}
    # process_snapshots 상한
    res["process_snapshots"] = {
        "rows": con.execute("SELECT COUNT(*) FROM process_snapshots").fetchone()[0],
        "max_per_sample": con.execute("SELECT MAX(c) FROM (SELECT COUNT(*) c FROM process_snapshots GROUP BY sample_id)").fetchone()[0],
    }
    con.close()
    out.write_text(json.dumps(res, ensure_ascii=False, indent=1, default=str), encoding="utf-8")
    print(json.dumps({k: v for k, v in res.items() if k not in ("app_self_samples",)}, ensure_ascii=False, default=str)[:3000])
    a = res["app_self_samples"]
    print("app_self_samples rows", a["rows"], "gaps", a["gap_s"], "child>0 rows", a["child_gt0_rows"], "max_total_mib", a["max_total_mib"])


if __name__ == "__main__":
    main()
