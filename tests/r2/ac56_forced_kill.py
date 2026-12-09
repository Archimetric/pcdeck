"""R2-T4 AC-56 (강제 종료 0): 소스·빌드 결과물 검색 + 음성 대조군 + 닫기를 거부하는 프로그램 생존.

  python -I tests/r2/ac56_forced_kill.py [--exe <pcdeck.exe>] [--out <결과.json>] [--skip-live]
    준비: `cargo build --release -p pcdeck` + `cargo test -p pcdeck-core --no-run`(시험 창 프로그램 원본 modes_real-*.exe)

1. 소스 검색: `tools/check_forbidden_calls.py` (TerminateProcess 계열·taskkill·Stop-Process·Child::kill·재시작 강제 플래그·메모리 강제 청소)
   → 제품 소스 0건, 허용 위치 0곳.
2. 음성 대조군: 저장소 복사본(`%TEMP%` 아래)의 모드 닫기 코드(`modes/win/close.rs`)에 강제 종료 호출 **1건**만 넣으면 검출되고 파일·줄이 나온다.
   복사본 그대로(주입 없음)는 통과한다(복사 방식이 검출을 만들지 않음). 여러 패턴 주입도 한 번 더.
3. 빌드 결과물: release exe 의 바이트에서 같은 이름을 찾고, 찾은 것이 제품 호출인지 C 런타임 시작 코드의 것인지 가린다. 대조군 = 이름을 심은 합성 파일.
4. 실앱: 창이 없는/닫기를 무시하는/"저장할까요?" 를 묻는 시험 창 프로그램을 모드 닫기에 넣고(대상은 이 시험이 띄운 것만, 적용 전 미리보기 대상 확인)
   `close_timeout_ms` 를 넘긴다 → 살아 있음 + 대화상자 그대로 + `refused`(이유 기록) + 막대 "직접 확인".
실제 마우스 없음(제어 명령·게시 메시지). 강제 종료 없음 — 시험 창 프로그램은 정지 파일로 스스로 끝난다.
"""
import argparse
import json
import pathlib
import re
import shutil
import sqlite3
import subprocess
import sys
import time

REPO = pathlib.Path(__file__).resolve().parents[2]
if str(REPO) not in sys.path:
    sys.path.insert(0, str(REPO))
from tests.r1 import winlib  # noqa: E402
from tests.r1.winlib import App  # noqa: E402
from tests.r2 import common  # noqa: E402
from tests.r2.common import PREFIX, TEMP, Checks, pids_of, release_exe, stamp  # noqa: E402

common.setup_utf8()
C = Checks()
check = C.check
TOOL = REPO / "tools" / "check_forbidden_calls.py"
FORBIDDEN_BYTES = ["TerminateProcess", "NtTerminateProcess", "ZwTerminateProcess", "TerminateJobObject", "EmptyWorkingSet", "K32EmptyWorkingSet",
                   "SetProcessWorkingSetSize", "NtSetSystemInformation", "SetSystemFileCacheSize", "ExitWindowsEx", "InitiateSystemShutdown",
                   "InitiateShutdown", "taskkill"]


def run_tool(*args):
    r = subprocess.run([sys.executable, "-I", str(TOOL), *args], capture_output=True, text=True, encoding="utf-8", errors="replace")
    return r.returncode, (r.stdout or "") + (r.stderr or "")


def copy_product(dst):
    for d in ("crates", "ui"):
        shutil.copytree(REPO / d, dst / d, ignore=shutil.ignore_patterns("target", "__pycache__", "node_modules", ".git"))


def static_part(report, scratch):
    rc, out = run_tool()
    report["repo_scan_tail"] = out.strip().splitlines()[-3:]
    check("소스 검색: 제품 소스(crates/, ui/) 금지 호출 0건", rc == 0, out[-300:])
    # R13 게이트(2026-12-08): 예전 단언("허용 0곳·14종·ALLOWED 비어 있음")은 R2c(①작업 집합 줄이기)·R-042(세션 명령줄 읽기)로 낡았다. 강제 종료 계열 허용 0 은 그대로 본다.
    check("허용 위치 2곳(R2c ① trim.rs·R-042 os.rs 읽기 전용) — 강제 종료 허용은 없음", "허용 위치 2곳" in out and "패턴 15종" in out, out[:200])
    allowed_block = (re.search(r"ALLOWED = \[(.*?)\n\]", TOOL.read_text(encoding="utf-8"), re.S) or [None, ""])[1]
    report["allowed_list_has_no_kill"] = not any(w in allowed_block for w in ("Terminate", "taskkill", "Stop-Process", "kill(", "ExitWindows"))
    check("check_forbidden_calls.py 의 ALLOWED 목록에 강제 종료 계열 0 (trim.rs·os.rs 만)",
          report["allowed_list_has_no_kill"] and "trim.rs" in allowed_block and "sessions/os.rs" in allowed_block, allowed_block[:300])

    clean = scratch / "ctl-clean"
    copy_product(clean)
    rc, out = run_tool("--root", str(clean))
    check("대조군 0: 주입 없는 복사본은 통과 (복사 방식이 검출을 만들지 않음)", rc == 0, out[-200:])

    one = scratch / "ctl-one"
    copy_product(one)
    target = one / "crates" / "pcdeck-core" / "src" / "modes" / "win" / "close.rs"
    with open(target, "a", encoding="utf-8") as fh:
        fh.write("\nfn _ac56_injected(h: isize) { unsafe { TerminateProcess(h, 1) } }\n")
    rc, out = run_tool("--root", str(one))
    report["inject_one_output"] = out.strip().splitlines()[:6]
    check("음성 대조군: 모드 닫기 코드에 강제 종료 호출 1건을 넣으면 걸린다 (종료 코드 1, 파일·줄 표시)",
          rc == 1 and "close.rs" in out and "TerminateProcess" in out, out[:300])

    many = scratch / "ctl-many"
    copy_product(many)
    with open(many / "crates" / "pcdeck-core" / "src" / "modes" / "win" / "close.rs", "a", encoding="utf-8") as fh:
        fh.write("\nfn _a(c: &mut std::process::Child) { c.kill().unwrap(); }\n// taskkill /F /IM x.exe\n")
    with open(many / "ui" / "dashboard" / "main.js", "a", encoding="utf-8") as fh:
        fh.write("\n// Stop-Process -Force\n")
    with open(many / "crates" / "pcdeck" / "src" / "app.rs", "a", encoding="utf-8") as fh:
        fh.write("\nfn _b() { ExitWindowsEx(EWX_FORCE, 0); EmptyWorkingSet(h); }\n")
    rc, out = run_tool("--root", str(many))
    found = {n: (f" {n} (" in out) for n in ("Child::kill", "taskkill", "Stop-Process", "ExitWindowsEx", "EWX_FORCE", "EmptyWorkingSet")}
    report["inject_many_found"] = found
    check("음성 대조군: 여러 패턴(.kill()·taskkill·Stop-Process·재시작 강제 플래그·작업 집합 비우기) 6종 전부 검출", rc == 1 and all(found.values()), found)


def binary_part(report, exe):
    data = pathlib.Path(exe).read_bytes()
    hits = {}
    for n in FORBIDDEN_BYTES:
        c = len(re.findall(re.escape(n.encode("ascii")), data)) + len(re.findall(re.escape(n.encode("utf-16-le")), data))
        if c:
            hits[n] = c
    report["binary_hits"] = hits
    # 합성 대조군: 이름을 심은 바이트열을 같은 함수로 훑으면 잡힌다
    planted = b"\x00" * 64 + b"EmptyWorkingSet\x00" + b"\x00" * 64
    plant_hits = [n for n in FORBIDDEN_BYTES if n.encode("ascii") in planted]
    check("빌드 결과물 검색 대조군: 이름을 심은 합성 바이트열에서 검출", plant_hits == ["EmptyWorkingSet"], plant_hits)
    # R2c ① 이 허용한 SetProcessWorkingSetSize(trim.rs 한 곳, F-00.1 ②)는 제외 — 그 한 곳은 tests/r2c/ac56_58_optimize.py 가 소스·바이트로 따로 본다.
    non_crt = {n: c for n, c in hits.items() if n not in ("TerminateProcess", "SetProcessWorkingSetSize")}
    check("빌드 결과물: 작업 집합 비우기(EmptyWorkingSet 계열)·강제 재시작·taskkill 등 금지 이름 0개 (TerminateProcess·허용된 SetProcessWorkingSetSize 제외)", not non_crt, non_crt)
    if "TerminateProcess" in hits:
        i = data.find(b"TerminateProcess")
        ctx = data[max(0, i - 200): i + 160]
        names = [m.decode("ascii") for m in re.findall(rb"[A-Za-z_][A-Za-z0-9_]{5,}", ctx)]
        report["terminate_import_neighbours"] = names
        crt_like = {"IsDebuggerPresent", "UnhandledExceptionFilter", "IsProcessorFeaturePresent"} <= set(names)
        check("TerminateProcess %d건은 C 런타임 시작 코드(__scrt_fastfail)의 import 묶음 안에 있음 — 제품 호출 아님" % hits["TerminateProcess"], crt_like and hits["TerminateProcess"] == 1,
              names)
    else:
        check("빌드 결과물에 TerminateProcess 없음", True)


def wintext(lines, prefix):
    for line in lines.values() if isinstance(lines, dict) else lines:
        if prefix in line and "wintext=" in line:
            return line.split("wintext=", 1)[1]
    return None


def live_part(report, exe):
    tag = stamp()
    fx = common.Fixtures("ac56-" + tag)
    app = App(exe, "r2-ac56", ["--test-harness", "--no-hotkeys"]).start()
    try:
        check("모드 엔진 시작", app.wait_event("mode-engine started", timeout=20) is not None)
        time.sleep(1.0)
        dlg, ign, obey, nowin = fx.new_name("dialog", 1), fx.new_name("ignore", 1), fx.new_name("obey", 1), fx.new_name("nowindow", 1)
        pids = []
        for n in (dlg, ign, obey, nowin):
            pids += fx.launch(n)
        report["fixtures"] = [dlg, ign, obey, nowin]
        TO = 2000
        items = [common.close_item(dlg, "none", TO), common.close_item(ign, "none", TO), common.close_item(obey, "none"), common.close_item(nowin, "none")]
        body = json.dumps({"v": 1, "id": 11, "cmd": "modes.save", "args": {"preset": {"name": "수업", "kind": "class", "items": items}}}, ensure_ascii=False)
        n0 = len(app.events_lines())
        app.command("mode req " + body, settle=0.3)
        ln = app.wait_event("mode-reply id=11 ", timeout=20, since=n0)
        check("모드 저장 (닫기 대기 %d ms)" % TO, ln is not None and '"ok"' in ln, ln)
        time.sleep(1.5)
        n0 = len(app.events_lines())
        app.command("panel open", settle=1.2)
        app.command("click panel 수업", settle=0.5)
        line = app.wait_event("mode-preview-ready", timeout=15, since=n0)
        if line is None:
            check("미리보기 열림", False)
            return
        targets = json.loads(line.split(" targets=", 1)[1].split(" skipped=", 1)[0])
        report["preview_targets"] = targets
        ok = bool(targets)
        for x in targets:
            name, rest = x.split(":", 1)[1].split("[", 1)
            ps = [int(p) for p in rest.rstrip("]").split(",") if p]
            if not name.lower().startswith(PREFIX) or not ps or any(p not in pids for p in ps):
                ok = False
        print("  미리보기 대상:", targets, flush=True)
        if not check("안전 게이트: 미리보기 실행 대상 = 이 시험이 띄운 시험 창 프로그램뿐 (번호까지)", ok and len(targets) == 4, targets):
            app.command("click preview 취소", settle=0.5)
            return
        n0 = len(app.events_lines())
        t0 = time.monotonic()
        app.command("click preview 적용", settle=0.3)
        line = app.wait_event("mode-applied run=", timeout=40, since=n0)
        took = time.monotonic() - t0
        report["apply_seconds"] = round(took, 1)
        report["apply_line"] = (line or "")[line.index("mode-applied"):][:400] if line else None
        check("적용이 끝남 (닫기 대기 %d ms 두 번을 넘김, %.1f초)" % (TO, took), line is not None and took >= 2 * TO / 1000.0 - 0.3, took)
        time.sleep(1.0)
        check("닫기 시간 초과 뒤 거부 프로그램 2개(대화상자·무시)가 살아 있음 — 강제 종료 없음", bool(pids_of(dlg)) and bool(pids_of(ign)))
        check("바로 닫히는 프로그램만 닫힘, 창 없는 프로세스는 그대로", not pids_of(obey) and bool(pids_of(nowin)))
        wins = winlib.windows_of(pids_of(dlg))
        dialogs = [w for w in wins if w["cls"] == "#32770" and w["visible"]]
        report["dialog_windows"] = [{"cls": w["cls"], "title_len": len(w["title"])} for w in wins]
        check("'저장할까요?' 대화상자가 그대로 떠 있음", len(dialogs) == 1, [(w["cls"], w["visible"]) for w in wins])
        con = sqlite3.connect("file:%s?mode=ro" % (app.home / "pcdeck.db").as_posix(), uri=True)
        try:
            run = con.execute("select id,state,refused_count,failed_count,started_at_ms,applied_at_ms from mode_runs order by id desc limit 1").fetchone()
            acts = con.execute("select target,status,reason from mode_run_actions where run_id=? order by seq", (run[0],)).fetchall()
        finally:
            con.close()
        report["run"] = list(run)
        report["actions"] = [list(a) for a in acts]
        st = {a[0]: (a[1], a[2]) for a in acts}
        check("DB: 대화상자 프로그램 refused / dialog_suspected", st.get(dlg) == ("refused", "dialog_suspected"), st.get(dlg))
        check("DB: 닫기를 무시하는 프로그램 refused / timeout", st.get(ign) == ("refused", "timeout"), st.get(ign))
        check("DB: 바로 닫힌 프로그램 done", st.get(obey, ("",))[0] == "done", st.get(obey))
        check("DB: 창 없는 프로세스 refused / no_window", st.get(nowin) == ("refused", "no_window"), st.get(nowin))
        check("DB: 실행 상태 active, 거부 3건 기록", run[1] == "active" and run[2] == 3, run)
        n0 = len(app.events_lines())
        app.command("panel open", settle=0.8)
        app.command("panel pin", settle=0.5)
        lines = app.dump()
        bar = wintext(lines, "dump bar ")
        report["bar_text"] = bar
        check("막대에 '직접 확인' (추정)", bool(bar) and "직접 확인" in bar and "확인을 기다립니다 (추정)" in bar, bar)
        check("events.log 에 강제 종료 흔적 없음", not re.search(r"kill|terminate", app.events_text(), re.I))
        # 되돌리기(패널) — 거부된 프로그램은 되돌릴 것이 없다. 그 뒤에도 같은 프로그램이 하나씩만 있다(다시 띄우지 않음).
        app.command("click panel 되돌리기", settle=0.3)
        app.wait_event("mode-reverted run=", timeout=30, since=n0)
        time.sleep(1.0)
        check("되돌린 뒤에도 거부 프로그램은 1개씩 (다시 띄우지 않음)", len(pids_of(dlg)) == 1 and len(pids_of(ign)) == 1, (len(pids_of(dlg)), len(pids_of(ign))))
        app.command("click bubble 닫기", settle=0.3)
    finally:
        try:
            fx.stop_all()
        finally:
            report["exit"] = app.quit()
        report["fixtures_left"] = [n for n in fx.names if pids_of(n)]


def main(exe, out, skip_live):
    report = {"exe": "release", "exe_bytes": pathlib.Path(exe).stat().st_size}
    scratch = TEMP / "pcdeck-r2t4" / f"ac56-{stamp()}"
    common.hygiene.own(scratch)  # R-018: 저장소 복사본(음성 대조군) — 이 실행이 만든 것, 프로세스 끝(atexit)에 정리
    scratch.mkdir(parents=True)
    try:
        static_part(report, scratch)
        binary_part(report, exe)
        if not skip_live:
            live_part(report, exe)
    finally:
        p, f = C.summary()
        report["results"], report["pass"], report["fail"] = C.results, p, f
        pathlib.Path(out).write_text(json.dumps(report, ensure_ascii=False, indent=1), encoding="utf-8")
        print("PASS %d / FAIL %d -> %s" % (p, f, out))
    return 0 if C.summary()[1] == 0 else 1


if __name__ == "__main__":
    ap = argparse.ArgumentParser(description=__doc__.splitlines()[0])
    ap.add_argument("--exe", default=str(release_exe()))
    ap.add_argument("--out", default=str(TEMP / f"pcdeck-r2-ac56-{stamp()}.json"))
    ap.add_argument("--skip-live", action="store_true")
    a = ap.parse_args()
    sys.exit(main(a.exe, a.out, a.skip_live))
