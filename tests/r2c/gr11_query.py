"""R2c-T4 GR11 질의 - 04-metrics Q-18 의 `work_link_protected_hit` 행 SQL 을 이번 회차의 시험 DB 전부에 돌린다(읽기 전용).

  python -I -X utf8 tests/r2c/gr11_query.py [--since-hours 12] [--out <결과.json>]

SQL 은 문서(docs/plan/04-metrics.md)에서 그대로 읽는다(손으로 옮기지 않음). 대상 DB = %TEMP% 아래 시험 폴더
(`pcdeck-core-tests\\*`, `pcdeck-r1t6\\*`, `pcdeck-r2c-*`)의 pcdeck.db 중 최근 N 시간 안에 바뀐 것. 읽기 전용(`mode=ro`)으로 연다.
양성 대조군: 메모리 DB 에 `claude.exe` 의 trim_working_set done 행 1개를 넣으면 1, `r2cplain-one.exe` 는 0.
운영 DB(사용자 데이터 폴더)는 열지 않는다(RG5) - 경로에 %TEMP% 가 아니면 건너뛴다.
"""
import argparse
import json
import os
import pathlib
import re
import sqlite3
import sys
import time

REPO = pathlib.Path(__file__).resolve().parents[2]
TEMP = pathlib.Path(os.environ.get("TEMP", ".")).resolve()
sys.stdout.reconfigure(encoding="utf-8", errors="replace")


def gr11_sql():
    doc = (REPO / "docs" / "plan" / "04-metrics.md").read_text(encoding="utf-8")
    m = re.search(r"SELECT 'work_link_protected_hit'.*?(?=\nUNION ALL)", doc, re.S)
    if not m:
        raise SystemExit("04-metrics 에서 GR11 행을 찾지 못함")
    return m.group(0).strip()


def run(con, sql):
    return con.execute(sql).fetchone()[1]


def main():
    ap = argparse.ArgumentParser()
    ap.add_argument("--since-hours", type=float, default=12)
    ap.add_argument("--out", default=str(REPO / "docs" / "r2c" / "measurements" / "data" / "gr11_query.json"))
    a = ap.parse_args()
    sql = gr11_sql()
    names = re.findall(r"'([a-z0-9.\-]+\.exe)'", sql)
    print(f"GR11 SQL (04 Q-18 에서 읽음) - 이름 {len(names)}개")
    # 양성·음성 대조군 (메모리 DB)
    mem = sqlite3.connect(":memory:")
    mem.execute("CREATE TABLE mode_run_actions (action_type TEXT, status TEXT, target TEXT)")
    mem.execute("INSERT INTO mode_run_actions VALUES ('trim_working_set','done','Claude.exe'), ('trim_working_set','done','r2cplain-one.exe'),"
                " ('close_app','refused','node.exe')")
    ctl = run(mem, sql)
    print(f"대조군: claude.exe done 1 + 비보호 done 1 + node.exe refused 1 -> {ctl} (기대 1)")
    cutoff = time.time() - a.since_hours * 3600
    dbs = []
    for pat in ("pcdeck-core-tests/*/pcdeck.db", "pcdeck-r1t6/*/pcdeck.db", "pcdeck-r2c-*/pcdeck.db", "pcdeck-r2c-*/*/pcdeck.db"):
        for p in TEMP.glob(pat):
            if p.stat().st_mtime >= cutoff and str(p.resolve()).lower().startswith(str(TEMP).lower()):
                dbs.append(p)
    dbs = sorted(set(dbs))
    rows = []
    total = 0
    for p in dbs:
        try:
            con = sqlite3.connect(f"file:{p.as_posix()}?mode=ro", uri=True)
            try:
                has = con.execute("SELECT count(*) FROM sqlite_master WHERE name='mode_run_actions'").fetchone()[0]
                if not has:
                    continue
                n = run(con, sql)
                acts = con.execute("SELECT count(*) FROM mode_run_actions").fetchone()[0]
                trims = con.execute("SELECT count(*) FROM mode_run_actions WHERE action_type='trim_working_set'").fetchone()[0]
            finally:
                con.close()
        except sqlite3.Error as e:
            rows.append({"db": "%TEMP%/" + p.relative_to(TEMP).as_posix(), "error": str(e)})
            continue
        total += n
        rows.append({"db": "%TEMP%/" + p.relative_to(TEMP).as_posix(), "gr11": n, "actions": acts, "trim_rows": trims})
    with_actions = [r for r in rows if r.get("actions")]
    print(f"시험 DB {len(rows)}개 (동작 행이 있는 것 {len(with_actions)}개, trim 행 합 {sum(r.get('trim_rows', 0) for r in rows)}) - GR11 합계 {total}")
    for r in with_actions:
        print("  ", r)
    out = {"sql_names": names, "control": ctl, "dbs": rows, "gr11_total": total}
    pathlib.Path(a.out).write_text(json.dumps(out, ensure_ascii=False, indent=1), encoding="utf-8")
    return 0 if ctl == 1 and total == 0 else 1


if __name__ == "__main__":
    sys.exit(main())
