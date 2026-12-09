"""R2-T4 실앱 경계 중단 행렬 (§8.4 "모드 엔진: 동작 경계마다 프로세스 강제 종료", AC-05·AC-08) + AC-07(되돌리기 두 번).

  python -I tests/r2/crash_matrix.py [--exe <pcdeck.exe>] [--out <결과.json>] [--only 지점,…] [--skip-ac07]
    준비: `cargo build --release -p pcdeck` + `cargo test -p pcdeck-core --no-run`(시험 창 프로그램 원본 modes_real-*.exe)

엔진 단위 시험(`crates/pcdeck-core/tests/modes_engine.rs`)은 가짜 세계에서 43개 경계 × 갈래 69가지를 돌린다. 이 스크립트는 **진짜 pcdeck 프로세스**가
엔진의 경계에서 스스로 끝나는(`mode crashat <지점>` — 시험 모드 전용, 종료 코드 87, 제품에 종료 호출 없음) 대표 15개 경계를 실제 시험 창 프로그램과 돌린다:
  적용 쪽 8곳: 계획 기록 직후 · 동작 1 직전/시작 표시 뒤/OS 뒤/기록 뒤 · 동작 2 직전/OS 뒤 · 마무리 직전
  되돌리기 쪽 7곳: 시작 직후 · 동작(역순 첫째 = seq 2) 직전/OS 뒤/기록 뒤 · 동작(둘째 = seq 1) 직전/OS 뒤 · 마무리 직전
각 경계마다: 중단 → 재시작 → 복구 안내(`mode-recovery`) → [되돌리기] → `state='reverted'` · `recovered_at_ms` 기록 · 대기(pending) 행 0 ·
'실행 여부 모름' 행 0 · 시험 창 프로그램이 정확히 1개씩 살아 있음(두 번 다시 실행하지 않음) · 한 번 더 되돌려도 아무 일 없음(`already`).
AC-07: 적용 뒤 [되돌리기]를 (a) 연달아 두 번 (b) 한 틱에 동시에 두 번(대시보드 페이지의 `Promise.all`) — 두 번째는 아무 동작도 하지 않는다.
안전: 대상은 이 시험이 띄운 시험 창 프로그램뿐(적용 전 미리보기 대상 확인), 실제 마우스 없음, 강제 종료 없음(시험 창 프로그램은 정지 파일).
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
from tests.r2.common import TEMP, Checks, Dash, ModeReq, pids_of  # noqa: E402

common.setup_utf8()
C = Checks()
check = C.check

APPLY_POINTS = ["AfterPlanRecorded", "BeforeAction(1)", "AfterActionStarted(1)", "AfterActionOs(1)", "AfterActionRecorded(1)",
                "BeforeAction(2)", "AfterActionOs(2)", "BeforeFinalize"]
REVERT_POINTS = ["AfterRevertStarted", "BeforeRevertAction(2)", "AfterRevertOs(2)", "AfterRevertRecorded(2)", "BeforeRevertAction(1)",
                 "AfterRevertOs(1)", "BeforeRevertFinalize"]
CRASH_EXIT = 87


def db(app, sql, args=()):
    con = sqlite3.connect("file:%s?mode=ro" % (app.home / "pcdeck.db").as_posix(), uri=True)
    try:
        return con.execute(sql, args).fetchall()
    finally:
        con.close()


def fault_name(p):
    """`BeforeAction(1)` 같은 표기를 Rust Debug 이름 그대로 (`BeforeAction(1)`) 쓴다."""
    return p


def setup(exe, tag, fx):
    """앱 + 시험 창 프로그램 2개 + 모드 1개 저장. 반환 (app, req, names, pids, preset_id)."""
    app = App(exe, "r2-crash-" + tag, ["--no-hotkeys"]).start()
    if app.wait_event("mode-engine started", timeout=20) is None:
        raise RuntimeError("모드 엔진이 시작되지 않음")
    time.sleep(1.0)
    req = ModeReq(app)
    a, b = fx.new_name("obey", 1), fx.new_name("obey", 2)
    pids = fx.launch(a) + fx.launch(b)
    saved = req("modes.save", {"preset": {"name": "경계 시험", "kind": "custom", "items": [common.close_item(a), common.close_item(b)]}})
    return app, req, [a, b], pids, saved["ok"]["id"]


def preview_gate(req, preset_id, pids):
    pv = req("modes.preview", {"preset_id": preset_id})
    ok, names = common.targets_are_fixtures(pv["ok"]["plan"]["actions"], pids)
    return ok and len(names) == 2, names, pv["ok"]["preview_token"]


def world_ok(names):
    return all(len(pids_of(n)) == 1 for n in names)


def after_restart_revert(app, req, names, run_id, scenario, point):
    """재시작 → 복구 안내 → [되돌리기] → 불변식 검사. 반환 dict."""
    n0 = len(app.events_lines())
    app.start()
    line = app.wait_event("mode-recovery items=", timeout=20, since=n0)
    found = line is not None and "items=1" in line and f"run={run_id}" in line
    check(f"[{scenario} {point}] 재시작 뒤 복구 안내 1건", found, line)
    rev = req("modes.revert", {"run_id": run_id}, timeout=60)
    ok_rev = bool(rev) and "ok" in rev and rev["ok"].get("state") == "reverted"
    check(f"[{scenario} {point}] [되돌리기] → reverted", ok_rev, rev)
    time.sleep(1.5)
    run = db(app, "select state, recovered_at_ms, reverted_at_ms from mode_runs where id=?", (run_id,))[0]
    acts = db(app, "select seq,status,reason from mode_run_actions where run_id=? order by seq", (run_id,))
    check(f"[{scenario} {point}] DB: state=reverted · recovered_at_ms 기록 (AC-08)", run[0] == "reverted" and run[1] is not None, run)
    bad = [a for a in acts if a[1] == "pending" or (a[1] == "failed" and a[2] == "interrupted_midway")
           or a[1] not in ("reverted", "refused", "skipped", "failed", "done")]
    check(f"[{scenario} {point}] 대기(pending)·'실행 여부 모름' 행 0 — 반쯤 적용 상태 없음", not bad, bad)
    check(f"[{scenario} {point}] 시험 창 프로그램이 정확히 1개씩 (닫힌 채·중복 실행 없음)", world_ok(names), [len(pids_of(n)) for n in names])
    again = req("modes.revert", {"run_id": run_id})
    check(f"[{scenario} {point}] 한 번 더 되돌려도 아무 일 없음 (already)", bool(again) and again.get("ok", {}).get("already") is True, again)
    time.sleep(0.5)
    check(f"[{scenario} {point}] 그 뒤에도 정확히 1개씩", world_ok(names), [len(pids_of(n)) for n in names])
    return {"run": list(run), "actions": [list(a) for a in acts]}


def scenario_apply(exe, point, report):
    fx = common.Fixtures("cm-a-" + common.stamp() + "-" + point.replace("(", "").replace(")", ""))
    app, req, names, pids, pid = setup(exe, "a", fx)
    try:
        ok, targets, token = preview_gate(req, pid, pids)
        if not check(f"[적용 {point}] 안전 게이트: 미리보기 대상 = 시험 창 프로그램 2개뿐", ok, targets):
            return
        app.command("mode crashat " + fault_name(point), settle=0.5)
        rid, n0 = req.send("modes.apply", {"preset_id": pid, "preview_token": token})
        try:
            code = app.proc.wait(timeout=40)
        except Exception as e:  # noqa: BLE001
            code = repr(e)
        check(f"[적용 {point}] pcdeck 프로세스가 경계에서 스스로 끝남 (종료 코드 {CRASH_EXIT})", code == CRASH_EXIT, code)
        alive_after_crash = [len(pids_of(n)) for n in names]
        run = db(app, "select id,state from mode_runs order by id desc limit 1")[0]
        acts_mid = db(app, "select seq,status,reason,executed_at_ms is not null from mode_run_actions where run_id=? order by seq", (run[0],))
        check(f"[적용 {point}] 중단 직후 DB: 실행 기록(applying) 존재", run[1] == "applying", run)
        report[f"apply:{point}"] = {"exit": code, "alive_names_after_crash": alive_after_crash, "run_after_crash": list(run),
                                    "actions_after_crash": [list(a) for a in acts_mid]}
        report[f"apply:{point}"].update(after_restart_revert(app, req, names, run[0], "적용", point))
    finally:
        try:
            fx.stop_all()
        finally:
            app.quit()


def scenario_revert(exe, point, report):
    fx = common.Fixtures("cm-r-" + common.stamp() + "-" + point.replace("(", "").replace(")", ""))
    app, req, names, pids, pid = setup(exe, "r", fx)
    try:
        ok, targets, token = preview_gate(req, pid, pids)
        if not check(f"[되돌리기 {point}] 안전 게이트: 미리보기 대상 = 시험 창 프로그램 2개뿐", ok, targets):
            return
        ap = req("modes.apply", {"preset_id": pid, "preview_token": token})
        run_id = ap["ok"]["run_id"]
        check(f"[되돌리기 {point}] 먼저 정상 적용 (active, 두 프로그램 닫힘)", ap["ok"].get("state") == "active" and not any(pids_of(n) for n in names), ap)
        app.command("mode crashat " + fault_name(point), settle=0.5)
        req.send("modes.revert", {"run_id": run_id})
        try:
            code = app.proc.wait(timeout=40)
        except Exception as e:  # noqa: BLE001
            code = repr(e)
        check(f"[되돌리기 {point}] pcdeck 프로세스가 경계에서 스스로 끝남 (종료 코드 {CRASH_EXIT})", code == CRASH_EXIT, code)
        run = db(app, "select state from mode_runs where id=?", (run_id,))[0]
        check(f"[되돌리기 {point}] 중단 직후 DB: reverting 이거나 active 로 남음 (reverted 아님)", run[0] in ("reverting", "active"), run)
        report[f"revert:{point}"] = {"exit": code, "state_after_crash": run[0], "alive_names_after_crash": [len(pids_of(n)) for n in names]}
        report[f"revert:{point}"].update(after_restart_revert(app, req, names, run_id, "되돌리기", point))
    finally:
        try:
            fx.stop_all()
        finally:
            app.quit()


def scenario_ac07(exe, report):
    fx = common.Fixtures("cm-ac07-" + common.stamp())
    app, req, names, pids, pid = setup(exe, "ac07", fx)
    dash = Dash(app)
    try:
        ok, targets, token = preview_gate(req, pid, pids)
        if not check("[AC-07] 안전 게이트: 미리보기 대상 = 시험 창 프로그램 2개뿐", ok, targets):
            return
        ap = req("modes.apply", {"preset_id": pid, "preview_token": token})
        run_id = ap["ok"]["run_id"]
        check("[AC-07] 모드가 active", ap["ok"].get("state") == "active", ap)
        # (a) 연달아 두 번 (제어 명령)
        r1 = req("modes.revert", {"run_id": run_id}, timeout=60)
        time.sleep(1.0)
        n_after_first = [len(pids_of(n)) for n in names]
        r2 = req("modes.revert", {"run_id": run_id})
        time.sleep(1.0)
        rows1 = db(app, "select state, reverted_at_ms from mode_runs where id=?", (run_id,))[0]
        check("[AC-07] 첫 [되돌리기]: reverted, 두 프로그램이 1개씩 다시 실행", r1["ok"]["state"] == "reverted" and n_after_first == [1, 1], (r1, n_after_first))
        check("[AC-07] 두 번째 [되돌리기]: 아무 동작도 하지 않고 같은 결과 (already, 같은 요약)",
              r2["ok"].get("already") is True and r2["ok"].get("summary") == r1["ok"].get("summary") and world_ok(names), (r1["ok"].get("summary"), r2["ok"]))
        report["ac07_sequential"] = {"first": r1["ok"].get("summary"), "second_already": r2["ok"].get("already"), "run": list(rows1)}
        # 전원 계획은 이 PC 에 1개뿐이라 바꾸지 않는다(실제 전환·복원은 시험하지 못함 — core 가짜 세계 시험이 증거)
        # (b) 한 틱에 동시에 두 번 — 새 실행으로
        for n in names:
            fx.stop(n)
        pids2 = []
        for n in names:
            pids2 += fx.launch(n)
        ok, targets, token = preview_gate(req, pid, pids2)
        if not check("[AC-07 동시] 안전 게이트: 미리보기 대상 = 시험 창 프로그램 2개뿐", ok, targets):
            return
        ap2 = req("modes.apply", {"preset_id": pid, "preview_token": token})
        run2 = ap2["ok"]["run_id"]
        app.command("dashboard open modes", settle=0.5)
        check("[AC-07 동시] 대시보드 열림", app.wait_event("dashboard-page-loaded", timeout=20) is not None)
        dash.wait_js("typeof PC!=='undefined' && !!PC.bridge", True, timeout=20)
        js = ("window.__rv=null;Promise.all([PC.bridge.call('modes.revert',{run_id:%d},30000).then(function(v){return {ok:v};},function(e){return {err:e};}),"
              "PC.bridge.call('modes.revert',{run_id:%d},30000).then(function(v){return {ok:v};},function(e){return {err:e};})])"
              ".then(function(a){window.__rv=JSON.stringify(a);});1" % (run2, run2))
        dash.ev(js)
        res = None
        for _ in range(60):
            res = dash.ev("window.__rv")
            if isinstance(res, list):
                break
            time.sleep(0.5)
        report["ac07_concurrent"] = res
        time.sleep(1.5)
        oks = [x for x in (res or []) if "ok" in x]
        errs = [x["err"].get("code") for x in (res or []) if "err" in x]
        st2 = db(app, "select state from mode_runs where id=?", (run2,))[0][0]
        check("[AC-07 동시] 한 틱에 두 번 눌러도 최종 reverted, 시험 창 프로그램은 정확히 1개씩 (중복 실행 없음)", st2 == "reverted" and world_ok(names), (st2, [len(pids_of(n)) for n in names]))
        check("[AC-07 동시] 두 요청 모두 오류 없이 답하거나 두 번째가 BUSY 로 거절됨 (둘 다 동작하지 않음)",
              len(oks) >= 1 and all(e in ("BUSY",) for e in errs), (len(oks), errs))
        n_first = [x["ok"].get("already") for x in oks]
        report["ac07_concurrent_summary"] = {"ok_already_flags": n_first, "error_codes": errs}
        app.command("dashboard close", settle=1.0)
    finally:
        try:
            fx.stop_all()
        finally:
            app.quit()


def main():
    ap = argparse.ArgumentParser(description=__doc__.splitlines()[0])
    ap.add_argument("--exe", default=str(common.release_exe()))
    ap.add_argument("--out", default=str(TEMP / f"pcdeck-r2-crash-matrix-{common.stamp()}.json"))
    ap.add_argument("--only", help="쉼표로 구분한 경계 이름만")
    ap.add_argument("--skip-ac07", action="store_true")
    a = ap.parse_args()
    only = set(a.only.split(",")) if a.only else None
    report = {}
    try:
        for p in APPLY_POINTS:
            if only is None or p in only:
                scenario_apply(a.exe, p, report)
        for p in REVERT_POINTS:
            if only is None or p in only:
                scenario_revert(a.exe, p, report)
        if not a.skip_ac07 and only is None:
            scenario_ac07(a.exe, report)
    finally:
        p, f = C.summary()
        report["results"], report["pass"], report["fail"] = C.results, p, f
        pathlib.Path(a.out).write_text(json.dumps(report, ensure_ascii=False, indent=1), encoding="utf-8")
        print("PASS %d / FAIL %d -> %s" % (p, f, a.out))
    return 0 if C.summary()[1] == 0 else 1


if __name__ == "__main__":
    winlib.setup_utf8()
    sys.exit(main())
