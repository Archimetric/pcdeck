"""R2c-T4 AC-56·AC-58 (일괄 최적화 ②) + A2 표기 확인 - 실앱(release, 시험 모드) + 정적 검사.

  python -I -X utf8 tests/r2c/ac56_58_optimize.py [--out <결과.json>] [--skip-static]
    준비: `cargo build --release -p pcdeck` + `cargo test -p pcdeck-core --no-run`(시험 창 원본 modes_real-*.exe)

1. 정적 (AC-56 · F-00.16): `tools/check_forbidden_calls.py` - 금지 호출 0 + 허용 위치 1곳(R2c 의 ① `modes/win/trim.rs`, F-00.1 ②).
   음성 대조군 = 저장소 복사본(%TEMP%)의 ② 경로(`modes/engine/optimize_close.rs`)에 `TerminateProcess` 1건 / ② 경로에
   작업 집합 비우기 호출 1건(허용 위치 밖) / 깨끗한 복사본(통과해야 함). 빌드 결과물 바이트: 금지 이름은 C 런타임의
   `TerminateProcess` 1건(R2 D4 수용)과 허용된 ① 의 `SetProcessWorkingSetSizeEx` 뿐인지.
2. 실앱 AC-56: "저장할까요?" 를 묻는 시험 창(닫기 대기 2000 ms) + 바로 닫히는 시험 창 2개를 ② 목록에 저장 -> 패널 카드 ->
   **안전 게이트**(② 의 닫을 줄 = 이 시험이 띄운 시험 창 3개, 번호까지) -> [② 실행] -> 대화상자 시험 창 생존·대화상자(#32770)
   그대로·`refused`/`dialog_suspected`·막대 "직접 확인".
3. 실앱 AC-58: 같은 실행에서 바로 닫히는 2개 `done` + `state='active'` -> 패널 [되돌리기] -> `reverted`·두 시험 창 다시 실행,
   되돌리기 결과 말풍선 제목 "일괄 최적화 ② 되돌림"(A2 - 전에는 "일괄 최적화 되돌림"). 빈 목록 저장 -> 카드의 [② 실행] 비활성 +
   "닫을 앱을 먼저 고르세요". (미리 체크 0 은 대시보드 DOM - `t3b_dash.py` 결과 재사용)
안전: 홈은 %TEMP% 아래 새 폴더, 실제 마우스 없음(`click` 게시), 강제 종료 없음(시험 창은 정지 파일, pcdeck 는 quit). ① 은 누르지 않는다.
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
from tests.r2 import common  # noqa: E402
from tests.r2.common import PREFIX, TEMP, Checks, pids_of, stamp  # noqa: E402
from tests.r2c import t3a_optimize as t3a  # noqa: E402

common.setup_utf8()
C = Checks()
check = C.check
TOOL = REPO / "tools" / "check_forbidden_calls.py"
STAMP = stamp()
HOME = TEMP / f"pcdeck-r2c-t4-ac5658-home-{STAMP}"
EMPTY_LIST = "닫을 앱을 먼저 고르세요"
FORBIDDEN_BYTES = ["TerminateProcess", "NtTerminateProcess", "ZwTerminateProcess", "TerminateJobObject", "EmptyWorkingSet", "K32EmptyWorkingSet",
                   "SetProcessWorkingSetSize", "NtSetSystemInformation", "SetSystemFileCacheSize", "ExitWindowsEx", "InitiateSystemShutdown",
                   "InitiateShutdown", "taskkill"]


def run_tool(*args):
    r = subprocess.run([sys.executable, "-I", "-X", "utf8", str(TOOL), *args], capture_output=True, text=True, encoding="utf-8", errors="replace")
    return r.returncode, (r.stdout or "") + (r.stderr or "")


def copy_product(dst):
    for d in ("crates", "ui"):
        shutil.copytree(REPO / d, dst / d, ignore=shutil.ignore_patterns("target", "__pycache__", "node_modules", ".git"))


def static_part(report, scratch):
    rc, out = run_tool()
    report["repo_scan"] = out.strip().splitlines()
    check("소스: 허용 위치 밖 금지 호출 0건 (강제 종료·작업 집합 비우기·강제 재시작)", rc == 0 and "허용 위치 밖 금지 호출 0건" in out, out[-300:])
    # R13 게이트(2026-12-08): R-042 가 허용 위치를 한 곳 더했다(collector/sessions/os.rs 의 NtQueryInformationProcess — 명령줄 읽기 전용) 그리고 패턴이 15종이 됐다.
    # 예전 단언("1곳·14종")은 낡았다 — 지금 허용 목록 = 이 두 곳뿐이고 강제 종료 허용은 0 임을 대신 본다.
    check("허용 위치 2곳 (① 실행 함수 modes/win/trim.rs - F-00.1 ② + R-042 sessions/os.rs 읽기 전용)", "허용 위치 2곳" in out and "패턴 15종" in out, out)
    src = TOOL.read_text(encoding="utf-8")
    allowed = re.search(r"ALLOWED = \[(.*?)\n\]", src, re.S)
    report["allowed_block"] = allowed.group(1).strip() if allowed else None
    check("ALLOWED 항목 = trim.rs 의 작업 집합 줄이기 + sessions/os.rs 의 NtQueryInformationProcess(읽기) 둘뿐 (강제 종료 허용 0)",
          allowed is not None and sum(1 for ln in allowed.group(1).splitlines() if ln.strip().startswith("(")) == 2
          and "trim.rs" in allowed.group(1) and "SetProcessWorkingSetSize" in allowed.group(1)
          and "sessions/os.rs" in allowed.group(1) and "NtQueryInformationProcess" in allowed.group(1)
          and "Terminate" not in allowed.group(1) and "kill" not in allowed.group(1).lower(),
          report["allowed_block"])

    clean = scratch / "ctl-clean"
    copy_product(clean)
    rc, out = run_tool("--root", str(clean))
    check("대조군 0: 주입 없는 복사본은 통과", rc == 0, out[-200:])

    one = scratch / "ctl-close-terminate"
    copy_product(one)
    tgt = one / "crates" / "pcdeck-core" / "src" / "modes" / "engine" / "optimize_close.rs"
    with open(tgt, "a", encoding="utf-8") as fh:
        fh.write("\nfn _r2c_injected(h: isize) { unsafe { TerminateProcess(h, 1) } }\n")
    rc, out = run_tool("--root", str(one))
    report["inject_terminate"] = out.strip().splitlines()[:6]
    check("음성 대조군: ② 경로(optimize_close.rs)에 TerminateProcess 1건 -> 검출 (파일·줄)", rc == 1 and "optimize_close.rs" in out and "TerminateProcess" in out, out[:300])

    two = scratch / "ctl-close-trim"
    copy_product(two)
    tgt = two / "crates" / "pcdeck-core" / "src" / "modes" / "engine" / "optimize_close.rs"
    with open(tgt, "a", encoding="utf-8") as fh:
        fh.write("\nfn _r2c_injected2(h: HANDLE) { unsafe { SetProcessWorkingSetSizeEx(h, usize::MAX, usize::MAX, 0) }; }\n")
    rc, out = run_tool("--root", str(two))
    report["inject_trim_outside"] = out.strip().splitlines()[:6]
    check("음성 대조군: 허용 위치 밖(② 경로)의 작업 집합 줄이기 1건 -> 검출", rc == 1 and "optimize_close.rs" in out, out[:300])


def binary_part(report, exe):
    data = pathlib.Path(exe).read_bytes()
    hits = {}
    for n in FORBIDDEN_BYTES:
        c = len(re.findall(re.escape(n.encode("ascii")), data)) + len(re.findall(re.escape(n.encode("utf-16-le")), data))
        if c:
            hits[n] = c
    report["binary_hits"] = hits
    planted = b"\x00" * 64 + b"TerminateJobObject\x00" + b"\x00" * 64
    check("결과물 검색 대조군: 이름을 심은 합성 바이트열에서 검출", [n for n in FORBIDDEN_BYTES if n.encode() in planted] == ["TerminateJobObject"])
    other = {n: c for n, c in hits.items() if n not in ("TerminateProcess", "SetProcessWorkingSetSize")}
    check("결과물: 강제 재시작·taskkill·대기 목록 비우기·EmptyWorkingSet 등 0개", not other, other)
    check("결과물: SetProcessWorkingSetSize(Ex) 는 ① 허용 호출 1건", hits.get("SetProcessWorkingSetSize", 0) == 1, hits)
    if "TerminateProcess" in hits:
        i = data.find(b"TerminateProcess")
        names = [m.decode("ascii") for m in re.findall(rb"[A-Za-z_][A-Za-z0-9_]{5,}", data[max(0, i - 200): i + 160])]
        report["terminate_import_neighbours"] = names
        check("TerminateProcess %d건 = C 런타임 시작 코드 import 묶음(R2 D4 수용과 같음)" % hits["TerminateProcess"],
              hits["TerminateProcess"] == 1 and {"IsDebuggerPresent", "UnhandledExceptionFilter", "IsProcessorFeaturePresent"} <= set(names), names)


def wintext_of(lines, needle):
    for line in lines:
        if needle in line and "wintext=" in line:
            return line.split("wintext=", 1)[1]
    return None


def live_part(report):
    fx = common.Fixtures("r2c-t4-ac56-" + STAMP)
    app = t3a.App(HOME)
    try:
        app.start()
        report["home_under_temp"] = common.under_temp(HOME)
        dlg, ob1, ob2 = fx.new_name("dialog", 1), fx.new_name("obey", 1), fx.new_name("obey", 2)
        pids = []
        for n in (dlg, ob1, ob2):
            pids += fx.launch(n)
        report["fixtures"] = [dlg, ob1, ob2]
        TO = 2000
        items = [common.close_item(dlg, "none", TO), common.close_item(ob1), common.close_item(ob2)]
        r = app.oreq(901, "optimize.heavy_save", {"items": items})
        check("② 목록 저장 (대화상자 시험 창 닫기 대기 %d ms + 바로 닫히는 2개)" % TO, r is not None and "ok" in r, r)
        time.sleep(1.0)
        _, close_line = t3a.open_card(app, "AC-56")
        lines = t3a.parse_close_lines(close_line)
        report["close_preview_lines"] = lines
        closing = [n for n, will in lines if will]
        gate = (sorted(closing) == sorted([dlg, ob1, ob2]) and all(n.lower().startswith(PREFIX) for n in closing)
                and all(pids_of(n) and set(pids_of(n)) <= set(pids) for n in closing))
        if not check("안전 게이트: ② 닫을 줄 = 이 시험이 띄운 시험 창 3개뿐 (번호까지)", gate, lines):
            app.cmd("click preview 닫기", 0.8)
            return
        app.mark()
        t0 = time.monotonic()
        app.cmd("click preview ② 실행", 0.3)
        applied = app.wait("optimize-applied step=close", 90)
        took = time.monotonic() - t0
        report["apply_seconds"] = round(took, 1)
        report["applied_line"] = applied[applied.index("optimize-applied"):][:600] if applied else None
        check("② 실행 끝 (닫기 대기 %d ms 를 넘김, %.1f초)" % (TO, took), applied is not None and took >= TO / 1000.0, took)
        check("AC-58: state=active", applied is not None and "state=active" in applied, applied)
        deadline = time.time() + 15
        while (pids_of(ob1) or pids_of(ob2)) and time.time() < deadline:
            time.sleep(0.3)
        check("AC-58: 바로 닫히는 시험 창 2개 정상 종료(WM_CLOSE)", not pids_of(ob1) and not pids_of(ob2))
        check("AC-56: 닫기 시간 초과 뒤 대화상자 시험 창 생존 (강제 종료 없음)", bool(pids_of(dlg)))
        wins = winlib.windows_of(pids_of(dlg))
        dialogs = [w for w in wins if w["cls"] == "#32770" and w["visible"]]
        report["dialog_windows"] = [{"cls": w["cls"], "visible": w["visible"]} for w in wins]
        check("AC-56: '저장할까요?' 대화상자(#32770) 그대로 보임", len(dialogs) == 1, report["dialog_windows"])
        con = sqlite3.connect("file:%s?mode=ro" % (HOME / "pcdeck.db").as_posix(), uri=True)
        try:
            run = con.execute("select id,state,refused_count,failed_count from mode_runs order by id desc limit 1").fetchone()
            acts = con.execute("select target,action_type,status,reason from mode_run_actions where run_id=? order by seq", (run[0],)).fetchall()
            trims = con.execute("select count(*) from mode_run_actions where action_type='trim_working_set'").fetchone()[0]
        finally:
            con.close()
        report["run"] = list(run)
        report["actions"] = [list(a) for a in acts]
        st = {a[0]: (a[2], a[3]) for a in acts}
        check("AC-56: DB 대화상자 시험 창 refused / dialog_suspected", st.get(dlg) == ("refused", "dialog_suspected"), st.get(dlg))
        check("AC-58: DB 두 시험 창 done", st.get(ob1, ("",))[0] == "done" and st.get(ob2, ("",))[0] == "done", (st.get(ob1), st.get(ob2)))
        check("DB: 실행 active, 거부 1건, ① 행 0", run[1] == "active" and run[2] == 1 and trims == 0, (run, trims))
        app.cmd("click preview 닫기", 0.8)
        dl = app.dump_lines()
        bar = wintext_of(dl, "dump bar ")
        report["bar_text"] = bar
        check("AC-56: 막대 '일괄 최적화 ② N분 · 직접 확인 … 확인을 기다립니다 (추정)'",
              bool(bar) and "일괄 최적화 ②" in bar and "직접 확인" in bar and "확인을 기다립니다 (추정)" in bar, bar)
        all_log = "\n".join(app.all_lines())
        check("events.log 에 강제 종료 흔적 없음", not re.search(r"\bkill\b|terminate", all_log, re.I))

        # AC-58 되돌리기 + A2 말풍선 표기
        app.mark()
        app.cmd("panel open", 0.3)
        app.cmd("click panel 되돌리기", 0.3)
        rv = app.wait("mode-reverted run=", 60)
        check("AC-58: 패널 [되돌리기] -> reverted", rv is not None and "state=reverted" in rv, rv)
        deadline = time.time() + 20
        while not (pids_of(ob1) and pids_of(ob2)) and time.time() < deadline:
            time.sleep(0.3)
        check("AC-58: 되돌리기 -> 두 시험 창 다시 실행", bool(pids_of(ob1)) and bool(pids_of(ob2)), [(n, pids_of(n)) for n in (ob1, ob2)])
        check("되돌리기 뒤 대화상자 시험 창은 1개 그대로(다시 띄우지 않음)", len(pids_of(dlg)) == 1, pids_of(dlg))
        time.sleep(1.0)
        dl = app.dump_lines()
        bubble = [l for l in dl if "kind=Bubble" in l and "wintext=" in l]
        report["revert_bubble"] = bubble[:1]
        btext = bubble[0].split("wintext=", 1)[1] if bubble else ""
        check("A2: ② 되돌리기 결과 말풍선 제목 '일괄 최적화 ② 되돌림'", "일괄 최적화 ② 되돌림" in btext, btext)
        check("A2: '일괄 최적화 되돌림'(② 없음) 표기 없음", "일괄 최적화 되돌림" not in btext, btext)
        app.cmd("click bubble 닫기", 0.5)

        # AC-58 빈 목록
        r = app.oreq(902, "optimize.heavy_save", {"items": []})
        check("빈 목록 저장", r is not None and "ok" in r, r)
        time.sleep(0.8)
        _, close_line = t3a.open_card(app, "AC-58 빈 목록")
        text, _, _ = app.card()
        report["empty_card"] = text
        check("AC-58: 빈 목록 -> [② 실행] 비활성", text is not None and "② 실행(누를 수 없음)" in text, text)
        check("AC-58: 빈 목록 -> '닫을 앱을 먼저 고르세요'", text is not None and EMPTY_LIST in text, text)
        app.mark()
        app.cmd("click preview ② 실행", 0.8)
        check("AC-58: 비활성 [② 실행] 을 눌러도 실행 0", app.wait("optimize-apply-start", 3) is None)
        app.cmd("click preview 닫기", 0.5)
        code = app.quit()
        report["exit"] = code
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
        check("시험 창 남은 것 0", not report["fixtures_left"], report["fixtures_left"])


def main(out, skip_static):
    report = {}
    scratch = TEMP / "pcdeck-r2c-t4" / f"ac56-{STAMP}"
    common.hygiene.own(scratch)  # R-018: 저장소 복사본(음성 대조군) 폴더 — 이 실행이 만든 것, 프로세스 끝(atexit)에 정리
    scratch.mkdir(parents=True)
    report["scratch"] = "%TEMP%/pcdeck-r2c-t4/" + scratch.name
    try:
        if not skip_static:
            static_part(report, scratch)
            binary_part(report, common.release_exe())
        live_part(report)
    finally:
        for f in t3a.FAILS:
            check("t3a 도우미: " + f, False)
        p, f = C.summary()
        report["results"], report["pass"], report["fail"] = C.results, p, f
        pathlib.Path(out).write_text(json.dumps(report, ensure_ascii=False, indent=1), encoding="utf-8")
        print("PASS %d / FAIL %d -> %s" % (p, f, out))
    return 0 if C.summary()[1] == 0 else 1


if __name__ == "__main__":
    ap = argparse.ArgumentParser(description=__doc__.splitlines()[0])
    ap.add_argument("--out", default=str(REPO / "docs" / "r2c" / "measurements" / "data" / "ac56_58_optimize.json"))
    ap.add_argument("--skip-static", action="store_true")
    a = ap.parse_args()
    sys.exit(main(a.out, a.skip_static))
