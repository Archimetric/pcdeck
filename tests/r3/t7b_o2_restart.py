"""R3-D7 O-2 앱 수준 측정 - "재시작 복구의 해시가 실행 중보다 약 10배 느림" 을 같은 조건으로 다시 잰다(관측 전용).

  set PCDECK_T7B_EXE=<빌드 폴더>\\target\\release\\pcdeck.exe
  python -I -X utf8 tests/r3/t7b_o2_restart.py [--files 12000] [--kib 32]

A. 실행 중: 폴더(파일 N개)를 격리 실행 -> storage.execute 응답부터 작업 빔까지 초(이름 바꾸기 + 격리본 해시) -> 정상 종료
B. 재시작 복구: 같은 크기 새 폴더를 격리 실행 -> 1.5초 뒤 정상 종료(원장 moving, 이름 바꾸기 끝·해시 중) -> 같은 홈으로 다시 띄워
   시작 줄의 recovery_ms(원장 복구 = 격리본 해시)·check_ms(시작 점검 = 존재·크기만, R3-D7 O-1) 를 읽는다
C. 한 번 더 재시작(복구할 행 없음) -> check_ms 만
매 단계 앞에 cargo·rustc 프로세스 수를 적는다(다른 작업자 빌드 = 경쟁). 강제 종료 없음, 지우지 않음, 결과에 경로 없음.
"""
import argparse
import re
import subprocess
import sys
import pathlib
import time

sys.path.insert(0, str(pathlib.Path(__file__).resolve().parents[2]))
from tests.r3.t7b_common import (Checks, call, folder_digest, mask, new_tree, open_dash, quit_app, save, setup_utf8,  # noqa: E402
                                 start_app, wait_job_idle)
from tests.r3.t7b_restart import make_folder, reopen  # noqa: E402


def procs():
    out = subprocess.run(["tasklist", "/FO", "CSV", "/NH"], capture_output=True).stdout.decode("oem", errors="replace").lower()
    return {n: out.count('"%s.exe"' % n) for n in ("cargo", "rustc", "pcdeck", "msmpeng")}


def prep(d, vault, target):
    call(d, "config.set", {"key": "quarantine_root", "value": str(vault)})
    call(d, "storage.rule_add", {"path": str(target), "category": "work_folder"})
    k, s = call(d, "storage.scan", {"scope": "rules"})
    wait_job_idle(d, 300)
    k, items = call(d, "storage.items", {"scan_id": s["scan_id"], "offset": 0, "limit": 500})
    ids = [i["id"] for i in items["items"] if i["proposed_action"] == "quarantine"]
    k, pv = call(d, "storage.preview", {"scan_id": s["scan_id"], "item_ids": ids}, timeout=120)
    return pv["token"], len(ids)


def ms_of(line, key):
    m = re.search(r"%s=(\d+)" % key, line or "")
    return int(m.group(1)) if m else None


def tree_with(name, files, kib):
    tree = new_tree(name)
    target = tree / "profile" / "보관대상"
    make_folder(target, files, kib)
    vault = tree / "vault"
    vault.mkdir()
    return tree, target, vault


def main():
    ap = argparse.ArgumentParser()
    ap.add_argument("--files", type=int, default=12000)
    ap.add_argument("--kib", type=int, default=32)
    a = ap.parse_args()
    setup_utf8()
    C = Checks()
    rep = {"files": a.files, "kib": a.kib}

    # A. 실행 중
    rep["A_procs"] = procs()
    tree, target, vault = tree_with("o2-run", a.files, a.kib)
    app = start_app("r3-d7-o2-run", ["--storage-test-tree=%s" % tree])
    try:
        d, _ = open_dash(app)
        token, n = prep(d, vault, target)
        t0 = time.monotonic()
        call(d, "storage.execute", {"token": token})
        done, last, _ = wait_job_idle(d, 900, poll=0.25)
        rep["A_runtime_execute_s"] = round(time.monotonic() - t0, 2)
        rep["A_items"] = n
        C.check("A: 실행 중 격리 끝남", done and (last or {}).get("last", {}).get("outcome") == "done", last)
    finally:
        rep["A_exit"] = quit_app(app, timeout=90)

    # B. 재시작 복구
    rep["B_procs"] = procs()
    tree, target, vault = tree_with("o2-rs", a.files, a.kib)
    app = start_app("r3-d7-o2-rs", ["--storage-test-tree=%s" % tree])
    home = app.home
    try:
        d, _ = open_dash(app)
        token, n = prep(d, vault, target)
        call(d, "storage.execute", {"token": token})
        time.sleep(1.5)
    finally:
        rep["B_quit"] = quit_app(app, timeout=90)
    rep["B_procs_restart"] = procs()
    n_ev = len(app.events_lines())
    t0 = time.monotonic()
    app2 = reopen(home, tree).start(wait_s=30)
    ln = app2.wait_event("storage-startup", timeout=600, since=n_ev)
    rep["B_wall_to_startup_line_s"] = round(time.monotonic() - t0, 2)
    rep["B_recovery_ms"] = ms_of(ln, "recovery_ms")
    rep["B_check_ms"] = ms_of(ln, "check_ms")
    rep["B_line"] = (ln.split("storage-startup", 1)[1][:300] if ln else None)
    rep["B_restart_exit"] = quit_app(app2, timeout=120)
    C.check("B: 재시작 복구가 이름 바꾸기 끝난 행을 마감(finished_rename)", bool(ln) and "finished_rename: 1" in ln, rep["B_line"])

    # C. 한 번 더(복구할 행 없음 - 시작 점검만)
    rep["C_procs"] = procs()
    n_ev = len(app2.events_lines())
    app3 = reopen(home, tree).start(wait_s=30)
    ln = app3.wait_event("storage-startup", timeout=600, since=n_ev)
    rep["C_recovery_ms"] = ms_of(ln, "recovery_ms")
    rep["C_check_ms"] = ms_of(ln, "check_ms")
    rep["C_exit"] = quit_app(app3, timeout=60)
    dg = folder_digest(target)
    rep["B_original_files_left"] = (dg or {}).get("files")
    if rep.get("A_runtime_execute_s") and rep.get("B_recovery_ms"):
        rep["ratio_restart_recovery_over_runtime"] = round(rep["B_recovery_ms"] / 1000 / rep["A_runtime_execute_s"], 2)
        rep["B_ms_per_file"] = round(rep["B_recovery_ms"] / a.files, 3)
        rep["A_ms_per_file"] = round(rep["A_runtime_execute_s"] * 1000 / a.files, 3)
    p, f = C.summary()
    rep["pass"], rep["fail"], rep["results"] = p, f, C.results
    out = save("o2restart", rep)
    print({k: v for k, v in rep.items() if k not in ("results",)})
    print("O-2 측정 PASS %d / FAIL %d -> %s" % (p, f, mask(out)))
    return 0


if __name__ == "__main__":
    sys.exit(main())
