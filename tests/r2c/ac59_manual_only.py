"""R2c-T4 AC-59 (F-18.9 수동 전용) 앱 쪽 - `auto_apply=1` 모드 + 압박 알림(`--fake-data=danger`)이 있어도 일괄 최적화는 실행되지 않는다.

  python -I -X utf8 tests/r2c/ac59_manual_only.py [--out <결과.json>]
    준비: `cargo build --release -p pcdeck` + `cargo test -p pcdeck-core --no-run`(시험 창 원본 modes_real-*.exe)

흐름 (시험 모드 새 홈 %TEMP%, 실제 마우스 없음):
  1. 압박 트리거 + auto_apply=1(카운트다운 10초) 작업 모드를 IF-09 `modes.save` 로 저장 - 닫을 항목은 **이 시험이 띄운 시험 창 1개뿐**
     (미리보기로 확인, 아니면 멈춤). 이 모드는 압박이 오면 스스로 적용된다(R2 AC-10 경로) - 그 길에 일괄 최적화가 끼지 않는지 본다.
  2. 60초 뒤 압박 알림 말풍선: 버튼에 [일괄 최적화 열기] 가 있고 ①·② 실행 버튼은 없다. 자동 모드는 카운트다운 뒤 적용된다.
  3. [일괄 최적화 열기] -> 미리보기 카드만(실행 0).
  4. DB: `mode_run_actions.action_type='trim_working_set'` 0행, 일괄 최적화 내장 모드의 실행 0, events.log 에 일괄 최적화 실행 요청 0.
원격 메시지 부분: 처리기가 R5 에서 생긴다 - core 시험 `optimize_ipc::remote_path_to_optimize_is_absent`(경로 부재 정적 검사)로 대체,
R5b 에서 실제 연결 기기로 재시험.
안전: 강제 종료 없음(시험 창은 정지 파일, pcdeck 는 quit). ① 은 누르지 않는다. 사용자의 앱은 대상이 아니다.
"""
import argparse
import json
import pathlib
import sqlite3
import subprocess
import sys
import time

REPO = pathlib.Path(__file__).resolve().parents[2]
if str(REPO) not in sys.path:
    sys.path.insert(0, str(REPO))
from tests.r2 import common  # noqa: E402
from tests.r2.common import PREFIX, TEMP, Checks, pids_of, stamp  # noqa: E402
from tests.r2c import t3a_optimize as t3a  # noqa: E402

common.setup_utf8()
C = Checks()
check = C.check
STAMP = stamp()
HOME = TEMP / f"pcdeck-r2c-t4-ac59-home-{STAMP}"


def mreq(app, rid, cmd, args):
    app.mark()
    app.cmd("mode req " + json.dumps({"v": 1, "id": rid, "cmd": cmd, "args": args}, ensure_ascii=False))
    line = app.wait(f"mode-reply id={rid} ", 40)
    return json.loads(line.split(" json=", 1)[1]) if line else None


def main(out):
    report = {}
    fx = common.Fixtures("r2c-t4-ac59-" + STAMP)
    app = t3a.App(HOME, ["--fake-data=danger"])
    t_start = None
    try:
        app.start()
        t_start = time.monotonic()
        report["home_under_temp"] = common.under_temp(HOME)
        name = fx.new_name("obey", 1)
        pids = fx.launch(name)
        item = common.close_item(name, "none")
        r = mreq(app, 951, "modes.save", {"preset": {"name": "AC59 자동", "kind": "custom", "auto_apply": True, "countdown_sec": 10,
                                                     "triggers": [{"type": "pressure"}], "items": [item]}})
        check("auto_apply=1 + 압박 트리거 모드 저장", r is not None and "ok" in r, r)
        pid = r["ok"]["id"]
        pv = mreq(app, 952, "modes.preview", {"preset_id": pid})
        acts = (pv or {}).get("ok", {}).get("plan", {}).get("actions", [])
        pend = [a.get("target") for a in acts if a.get("status") == "pending"]
        gate = pend == [name] and set(pids_of(name)) <= set(pids)
        report["auto_mode_targets"] = pend
        if not check("안전 게이트: 자동 모드의 닫기 대상 = 이 시험의 시험 창 1개뿐", gate, pend):
            return 1
        app.mark()
        shown = app.wait("bubble-shown id=", 100)
        report["alert_line"] = shown[shown.index("bubble-shown"):][:200] if shown else None
        check("압박 알림 말풍선 (시작 뒤 %.0f초)" % (time.monotonic() - t_start), shown is not None and "rule=pressure_commit" in shown, shown)
        dl = app.dump_lines()
        bub = [l for l in dl if "dump bubble" in l]
        report["alert_bubble_dump"] = [b[b.index("dump"):][:400] for b in bub[:2]]
        btxt = bub[0] if bub else ""
        check("알림 말풍선에 [일괄 최적화 열기]", "일괄 최적화 열기" in btxt, btxt[:300])
        check("알림 말풍선에 ①·② 실행 버튼 없음", "① 실행" not in btxt and "② 실행" not in btxt and "그래도 ① 실행" not in btxt, btxt[:300])
        applied = app.wait("mode-applied run=", 40)
        report["auto_applied_line"] = applied[applied.index("mode-applied"):][:300] if applied else None
        check("자동 모드는 카운트다운 뒤 적용됨 (그 길에 일괄 최적화 없음)", applied is not None, applied)
        app.cmd("click bubble 닫기", 0.3)
        # 알림 행에서 [일괄 최적화 열기]
        app.mark()
        app.cmd("panel open", 0.5)
        app.cmd("optimize open", 0.5)
        opened = app.wait("optimize-open source=", 10)
        check("[일괄 최적화 열기] 동작 -> 미리보기 카드", opened is not None, opened)
        app.wait("optimize-preview-ready step=close", 30)
        time.sleep(3.0)
        app.cmd("click preview 닫기", 0.5)
        time.sleep(1.0)
        all_log = app.all_lines()
        bad = [l for l in all_log if "optimize-apply-start" in l or "cmd=optimize.apply" in l or "optimize-applied" in l]
        report["optimize_apply_log_lines"] = bad[:3]
        check("events.log: 일괄 최적화 실행 요청·결과 0", not bad, bad[:2])
        code = app.quit()
        check("quit -> 종료 코드 0", code == 0, code)
    finally:
        if app.proc and app.proc.poll() is None:
            app.cmd("quit", 0.2)
            try:
                app.proc.wait(20)
            except subprocess.TimeoutExpired:
                print("pcdeck 가 끝나지 않음 pid", app.proc.pid, flush=True)
        fx.stop_all()
        report["fixtures_left"] = [n for n in fx.names if pids_of(n)]
    db = HOME / "pcdeck.db"
    if db.exists():
        con = sqlite3.connect(f"file:{db.as_posix()}?mode=ro", uri=True)
        try:
            trims = con.execute("SELECT count(*) FROM mode_run_actions WHERE action_type='trim_working_set'").fetchone()[0]
            opt_runs = con.execute("SELECT count(*) FROM mode_runs WHERE preset_id IN (SELECT id FROM mode_presets WHERE kind='optimize')").fetchone()[0]
            runs = con.execute("SELECT id, preset_name, trigger_source, auto_applied, state FROM mode_runs ORDER BY id").fetchall()
        finally:
            con.close()
        report["trim_rows"] = trims
        report["optimize_runs"] = opt_runs
        report["runs"] = [list(x) for x in runs]
        check("DB: mode_run_actions trim_working_set 0행 (AC-59)", trims == 0, trims)
        check("DB: 일괄 최적화 내장 모드 실행 0", opt_runs == 0, opt_runs)
        check("DB: 실행은 자동 모드 1건(trigger_source=auto)뿐", len(runs) == 1 and runs[0][2] == "auto", runs)
    else:
        check("시험 DB 있음", False, str(db))
    check("시험 창 남은 것 0", not report.get("fixtures_left"), report.get("fixtures_left"))
    for f in t3a.FAILS:
        check("t3a 도우미: " + f, False)
    p, f = C.summary()
    report["results"], report["pass"], report["fail"] = C.results, p, f
    pathlib.Path(out).write_text(json.dumps(report, ensure_ascii=False, indent=1), encoding="utf-8")
    print("PASS %d / FAIL %d -> %s" % (p, f, out))
    return 0 if f == 0 else 1


if __name__ == "__main__":
    ap = argparse.ArgumentParser(description=__doc__.splitlines()[0])
    ap.add_argument("--out", default=str(REPO / "docs" / "r2c" / "measurements" / "data" / "ac59_manual_only.json"))
    a = ap.parse_args()
    sys.exit(main(a.out))
