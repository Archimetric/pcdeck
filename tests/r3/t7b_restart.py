"""R3-T7b 실제 프로세스 재시작 반증 - 격리 이동·복원·직접 삭제 **도중** pcdeck 를 정상 종료(quit.txt)하고 같은 시험 홈으로 다시 띄워
시작 복구가 "반쯤 상태" 를 0 으로 만드는지 본다. 강제 종료(TerminateProcess/taskkill)는 쓰지 않는다.

  python -I -X utf8 tests/r3/t7b_restart.py [--files 12000] [--kib 64] [--delays 0,1.5,3,6]

왜 정상 종료로 중단이 되나: 저장공간 작업은 작업마다 만든 스레드에서 돌고, 앱의 종료 경로(shutdown::after_loop)는 그 스레드를
기다리지 않는다 -> 메시지 루프가 끝나 main 이 돌아오면 프로세스가 끝나며 작업 스레드가 그 자리에서 멈춘다(시험 바이너리 쪽 fault 훅은
앱에 연결돼 있지 않아 이것이 앱 수준에서 쓸 수 있는 유일한 중단 방법).

시나리오(시험 트리마다 하나, %TEMP%\\pcdeck-r3\\t7b-rs-*):
  move-<지연>    : 사용자 규칙(작업 폴더) 폴더 1개(파일 N개)를 격리 실행 -> storage.execute 응답 뒤 <지연>초에 종료
  restore-<지연> : 격리를 끝낸 뒤 quarantine.restore 요청 -> <지연>초에 종료
  delete         : 오래된 %TEMP% 폴더(파일 N개, 직접 삭제 후보) 실행 -> 1초에 종료
판정("반쯤 상태 0"):
  - 원장: moving 행 0, restoring·purging 메모 0, verified 는 메모가 있을 때만
  - 실행 항목: executed_action 이 있는 행은 result 도 있음
  - 내용: 시작 전 폴더 해시(상대경로+내용)가 정확히 한 곳(원위치 또는 격리본)에 그대로 있고, 다른 쪽엔 없음(직접 삭제는 제외 - 되돌릴 수 없는 정리)
"""
import argparse
import os
import pathlib
import sqlite3
import sys
import time

sys.path.insert(0, str(pathlib.Path(__file__).resolve().parents[2]))
from tests.r3.t7b_common import (App, Checks, DEFAULT_EXE, call, folder_digest, mask, new_tree, open_dash, quit_app, save,  # noqa: E402
                                 setup_utf8, start_app, wait_job_idle, write_file)

OK_STATES = {"source_removed", "failed", "restored", "purged"}


def make_folder(root, files, kib, old_days=None):
    per = 100
    for i in range(files):
        write_file(root / ("d%03d" % (i // per)) / ("파일%05d.bin" % i), kib * 1024, old_days=old_days)
    if old_days is not None:
        t = time.time() - old_days * 86400
        for p in sorted(root.rglob("*"), reverse=True):
            if p.is_dir():
                os.utime(p, (t, t))
        os.utime(root, (t, t))


def db_rows(home):
    p = home / "pcdeck.db"
    con = sqlite3.connect("file:%s?mode=ro" % p.as_posix(), uri=True)
    try:
        led = con.execute("SELECT id, state, note, original_path, quarantine_path, content_hash IS NOT NULL FROM quarantine_ledger ORDER BY id").fetchall()
        items = con.execute("SELECT id, proposed_action, executed_action, result FROM cleanup_items WHERE executed_action IS NOT NULL OR result IS NOT NULL").fetchall()
    finally:
        con.close()
    return led, items


def payload_dir(qpath):
    """quarantine_path = 볼륨 GUID 경로일 수 있다 -> 드라이브 문자 모양으로는 바꾸지 않고 그대로 연다(\\\\?\\Volume{..}\\ 도 열린다)."""
    return pathlib.Path(qpath)


def state_of(home, original):
    led, items = db_rows(home)
    rows = []
    for (lid, st, note, orig, qp, has_hash) in led:
        rows.append({"id": lid, "state": st, "note": note, "hash": bool(has_hash),
                     "orig_exists": os.path.exists(orig), "payload_exists": os.path.exists(qp) if qp else None, "_qp": qp})
    return {"ledger": rows, "items": [{"id": a, "proposed": b, "executed": c, "result": d} for (a, b, c, d) in items],
            "original_exists": original.exists()}


def reopen(home, tree):
    """같은 시험 홈·같은 시험 트리로 다시 띄운다(트리 인자가 없으면 저장공간 엔진이 꺼진 채 떠 복구가 돌지 않는다 - 첫 판의 하네스 결함)."""
    a = App.__new__(App)
    a.exe = str(DEFAULT_EXE)
    a.home = home
    a.args = ["--test-mode", "--fake-data=normal", "--no-hotkeys", "--test-harness", "--storage-test-tree=%s" % tree]
    a.env = dict(os.environ, PCDECK_HOME=str(home))
    a.proc = None
    a._commands = None
    return a


def half_state_zero(st, before_digest, original, reversible=True):
    bad = []
    for r in st["ledger"]:
        if r["state"] == "moving":
            bad.append("ledger %d moving" % r["id"])
        if r["note"] in ("restoring", "purging"):
            bad.append("ledger %d note=%s" % (r["id"], r["note"]))
        if r["state"] == "verified" and not r["note"]:
            bad.append("ledger %d verified without note" % r["id"])
    for it in st["items"]:
        if it["executed"] and not it["result"]:
            bad.append("item %d executed=%s result=None" % (it["id"], it["executed"]))
    content = None
    if reversible:
        here = folder_digest(original)
        places = []
        if here is not None and here["files"] > 0:
            places.append(("original", here))
        for r in st["ledger"]:
            if r["_qp"]:
                pd = folder_digest(payload_dir(r["_qp"]))
                if pd is not None and pd["files"] > 0:
                    places.append(("payload#%d" % r["id"], pd))
        content = [(n, d["files"], d["hash"] == before_digest["hash"]) for n, d in places]
        if len(places) != 1 or places[0][1]["hash"] != before_digest["hash"]:
            bad.append("content places=%s" % content)
    return bad, content


def run_app_until_quit(app, delay, action):
    """action(d) 를 부르고 delay 초 뒤 정상 종료. 반환 (종료 코드, 종료까지 걸린 초, action 결과)."""
    d, ok = open_dash(app)
    res = action(d)
    time.sleep(delay)
    t0 = time.monotonic()
    code = quit_app(app, timeout=90)
    return code, round(time.monotonic() - t0, 2), res, ok


def scenario_move(C, files, kib, delay):
    tag = "move-%s" % delay
    tree = new_tree("rs-" + tag.replace(".", "_"))
    target = tree / "profile" / "보관대상"
    make_folder(target, files, kib)
    before = folder_digest(target)
    vault = tree / "vault"
    vault.mkdir()
    app = start_app("r3-t7b-" + tag, ["--storage-test-tree=%s" % tree])
    home = app.home
    rep = {"tree": mask(tree), "files": before["files"], "bytes": before["bytes"]}

    def act(d):
        call(d, "config.set", {"key": "quarantine_root", "value": str(vault)})
        call(d, "storage.rule_add", {"path": str(target), "category": "work_folder"})
        k, s = call(d, "storage.scan", {"scope": "rules"})
        wait_job_idle(d, 300)
        sid = s["scan_id"]
        k, items = call(d, "storage.items", {"scan_id": sid, "offset": 0, "limit": 500})
        ids = [i["id"] for i in items["items"] if i["proposed_action"] == "quarantine"]
        k, pv = call(d, "storage.preview", {"scan_id": sid, "item_ids": ids}, timeout=120)
        k, ex = call(d, "storage.execute", {"token": pv["token"]})
        return {"execute": k, "items": len(ids)}

    code, quit_s, res, _ = run_app_until_quit(app, delay, act)
    rep.update({"action": res, "exit_code": code, "quit_seconds": quit_s})
    rep["after_quit"] = strip(state_of(home, target))
    rep["after_quit_original_files"] = (folder_digest(target) or {}).get("files")
    n_ev = len(app.events_lines())
    app2 = reopen(home, tree).start(wait_s=30)
    ln = app2.wait_event("storage-startup", timeout=180, since=n_ev)
    rep["startup_line"] = ln.split("storage-startup", 1)[1][:400] if ln else None
    code2 = quit_app(app2, timeout=90)
    st = state_of(home, target)
    bad, content = half_state_zero(st, before, target)
    rep.update({"after_restart": strip(st), "restart_exit": code2, "content": content, "half_state": bad})
    C.check("[%s] 정상 종료 코드 0 (중단 시점 원장 %s)" % (tag, [(r["state"], r["note"]) for r in rep["after_quit"]["ledger"]]), code == 0, code)
    C.check("[%s] 재시작 복구 뒤 반쯤 상태 0 · 내용이 한 곳에 그대로" % tag, not bad and ln is not None and code2 == 0, (bad, ln))
    return rep, home, target, vault, before


def scenario_restore(C, files, kib, delay):
    tag = "restore-%s" % delay
    # 먼저 끝까지 격리(지연 120초 = 끝날 때까지 기다림)
    tree = new_tree("rs-" + tag.replace(".", "_"))
    target = tree / "profile" / "복원대상"
    make_folder(target, files, kib)
    before = folder_digest(target)
    vault = tree / "vault"
    vault.mkdir()
    app = start_app("r3-t7b-" + tag + "-prep", ["--storage-test-tree=%s" % tree])
    home = app.home
    rep = {"tree": mask(tree), "files": before["files"]}
    try:
        d, ok = open_dash(app)
        call(d, "config.set", {"key": "quarantine_root", "value": str(vault)})
        call(d, "storage.rule_add", {"path": str(target), "category": "work_folder"})
        k, s = call(d, "storage.scan", {"scope": "rules"})
        wait_job_idle(d, 300)
        k, items = call(d, "storage.items", {"scan_id": s["scan_id"], "offset": 0, "limit": 500})
        ids = [i["id"] for i in items["items"] if i["proposed_action"] == "quarantine"]
        k, pv = call(d, "storage.preview", {"scan_id": s["scan_id"], "item_ids": ids}, timeout=120)
        call(d, "storage.execute", {"token": pv["token"]})
        done, last, secs = wait_job_idle(d, 600)
        rep["prep_execute_seconds"] = round(secs, 1)
        k, ql = call(d, "quarantine.list", {"offset": 0, "limit": 10})
        lid = ql["rows"][0]["ledger_id"]
        rep["prep_state"] = ql["rows"][0]["state"]
        key = d.start_call("quarantine.restore", {"ledger_id": lid}, 600000)
        time.sleep(delay)
        t0 = time.monotonic()
    finally:
        code = quit_app(app, timeout=90)
    rep.update({"exit_code": code, "quit_seconds": round(time.monotonic() - t0, 2)})
    rep["after_quit"] = strip(state_of(home, target))
    n_ev = len(app.events_lines())
    app2 = reopen(home, tree).start(wait_s=30)
    ln = app2.wait_event("storage-startup", timeout=180, since=n_ev)
    rep["startup_line"] = ln.split("storage-startup", 1)[1][:400] if ln else None
    code2 = quit_app(app2, timeout=90)
    st = state_of(home, target)
    bad, content = half_state_zero(st, before, target)
    rep.update({"after_restart": strip(st), "restart_exit": code2, "content": content, "half_state": bad})
    C.check("[%s] 정상 종료 코드 0 (중단 시점 원장 %s)" % (tag, [(r["state"], r["note"]) for r in rep["after_quit"]["ledger"]]), code == 0, code)
    C.check("[%s] 재시작 복구 뒤 반쯤 상태 0 · 내용이 한 곳에 그대로" % tag, not bad and ln is not None and code2 == 0, (bad, ln))
    return rep


def scenario_delete(C, files, kib, delay):
    tag = "delete-%s" % delay
    tree = new_tree("rs-" + tag.replace(".", "_"))
    target = tree / "profile" / "AppData" / "Local" / "Temp" / "오래된임시"
    make_folder(target, files, kib, old_days=40)
    app = start_app("r3-t7b-" + tag, ["--storage-test-tree=%s" % tree])
    home = app.home
    rep = {"tree": mask(tree), "files": files}

    def act(d):
        k, s = call(d, "storage.scan", {"scope": "rules"})
        wait_job_idle(d, 300)
        k, items = call(d, "storage.items", {"scan_id": s["scan_id"], "offset": 0, "limit": 500})
        ids = [i["id"] for i in items["items"] if i["proposed_action"] == "delete_regenerable"]
        k, pv = call(d, "storage.preview", {"scan_id": s["scan_id"], "item_ids": ids}, timeout=120)
        k, ex = call(d, "storage.execute", {"token": pv["token"]})
        return {"execute": k, "items": len(ids)}

    code, quit_s, res, _ = run_app_until_quit(app, delay, act)
    rep.update({"action": res, "exit_code": code, "quit_seconds": quit_s})
    rep["after_quit"] = strip(state_of(home, target))
    rep["after_quit_files_left"] = (folder_digest(target) or {}).get("files")
    n_ev = len(app.events_lines())
    app2 = reopen(home, tree).start(wait_s=30)
    ln = app2.wait_event("storage-startup", timeout=180, since=n_ev)
    rep["startup_line"] = ln.split("storage-startup", 1)[1][:400] if ln else None
    code2 = quit_app(app2, timeout=90)
    st = state_of(home, target)
    bad, _ = half_state_zero(st, None, target, reversible=False)
    rep.update({"after_restart": strip(st), "restart_exit": code2, "half_state": bad,
                "files_left_after_restart": (folder_digest(target) or {}).get("files")})
    C.check("[%s] 정상 종료 코드 0 (중단 시점 항목 %s, 남은 파일 %s)" % (tag, rep["after_quit"]["items"], rep["after_quit_files_left"]), code == 0, code)
    C.check("[%s] 재시작 복구 뒤 실행 항목 반쯤 상태 0" % tag, not bad and ln is not None and code2 == 0, (bad, ln))
    return rep


def strip(st):
    """결과 파일에는 경로를 남기지 않는다."""
    return {"ledger": [{k: v for k, v in r.items() if k != "_qp"} for r in st["ledger"]], "items": st["items"], "original_exists": st["original_exists"]}


def main():
    ap = argparse.ArgumentParser()
    ap.add_argument("--files", type=int, default=12000)
    ap.add_argument("--kib", type=int, default=64)
    ap.add_argument("--delays", default="0,1.5,3,6")
    ap.add_argument("--restore-delays", default="0.5,2")
    ap.add_argument("--only", default="move,restore,delete")
    a = ap.parse_args()
    setup_utf8()
    C = Checks()
    rep = {"files": a.files, "kib": a.kib, "scenarios": {}}
    only = a.only.split(",")
    if "move" in only:
        for dl in [float(x) for x in a.delays.split(",")]:
            r = scenario_move(C, a.files, a.kib, dl)[0]
            rep["scenarios"]["move-%s" % dl] = r
    if "restore" in only:
        for dl in [float(x) for x in a.restore_delays.split(",")]:
            rep["scenarios"]["restore-%s" % dl] = scenario_restore(C, a.files, a.kib, dl)
    if "delete" in only:
        rep["scenarios"]["delete-1.0"] = scenario_delete(C, a.files, a.kib, 1.0)
    p, f = C.summary()
    rep["pass"], rep["fail"], rep["results"] = p, f, C.results
    out = save("restart", rep)
    print("재시작 반증 PASS %d / FAIL %d -> %s" % (p, f, mask(out)))
    return 0 if f == 0 else 1


if __name__ == "__main__":
    sys.exit(main())
