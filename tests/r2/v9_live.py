"""R2-T5 준비: V9 (실제 작업 연결이 끊기지 않는지) 구동 스크립트 - docs/r2/V9-PLAN.md 의 V9-1~7 을 구동한다.

  python -I tests/r2/v9_live.py [--stage plan|apply] [--start-zoom] [--exe <pcdeck.exe>] [--out <결과.json>]
  python -I tests/r2/v9_live.py --self-test        (실앱 없이 안전 게이트 논리만 단위로 확인)
    준비: `cargo build --release -p pcdeck` + `cargo test -p pcdeck-core --no-run`(시험 창 프로그램 원본)

목적: 이 PC 에서 **실제로 돌고 있는** claude.exe · node.exe · cmd.exe · powershell.exe · pwsh.exe · Zoom.exe(+CptHost.exe) 가
작업 모드의 대상 후보에 섞이는 상황을 만들고, 그 프로그램들이 하나도 건드려지지 않는지 본다.

단계
  plan (기본, 적용 없음): 기준 상태 기록 -> release 앱(시험 홈) + 시험 창 2개 -> V9-1(후보에 보호 이름이 선택 가능한 행으로 없음)
      -> V9-2(직접 추가 / modes.save 거부, DB 행 0) -> V9-3(시험 창 2개만 담은 [수업] 모드 미리보기)
      -> V9-4 준비(DB 에 보호 이름 행 직접 삽입 + 미리보기만) -> 정리(시험 창 정지, pcdeck quit). 이 단계는 [적용] 을 부르지 않는다.
  apply: 위 준비를 다시 한 뒤 **안전 게이트**를 통과할 때만 modes.apply (게이트 = 미리보기의 실행 대상이 정확히 이 실행이 띄운
      시험 창 2개(이름·PID)이고, 보호 이름 행은 전부 보호/거부). 어긋나면 적용하지 않고 종료 코드 3.
      적용 뒤 V9-5(직후·60초 뒤 기준 상태와 비교), V9-6(되돌리기), V9-7(정리·운영 폴더 미생성).

종료 코드: 0 전부 통과 / 1 FAIL 있음 / 2 사전 조건 실패 / 3 안전 게이트 중단(적용 안 함)

안전 장치: 실제 마우스 없음. 강제 종료 없음 - 시험 창은 정지 파일, pcdeck 는 quit. 이 스크립트가 띄운 프로세스만 끝낸다
(--start-zoom 으로 띄운 Zoom 은 끝내지 않는다 - 회의 앱의 저장 확인을 건너뛰지 않기 위해). 개인 경로·이름 없음(환경 변수·%TEMP% 에서 계산).
결과 JSON(PID 포함)은 %TEMP% 아래, 화면에는 단계별 PASS/FAIL 과 개수만 출력한다.
"""
import argparse
import csv
import ctypes
import ctypes.wintypes as wt
import io
import json
import os
import pathlib
import sqlite3
import subprocess
import sys
import time

REPO = pathlib.Path(__file__).resolve().parents[2]
if str(REPO) not in sys.path:
    sys.path.insert(0, str(REPO))
from tests.r1.winlib import App  # noqa: E402
from tests.r2 import common  # noqa: E402
from tests.r2.common import TEMP, Checks, Dash, Fixtures, pids_of, release_exe, stamp  # noqa: E402

common.setup_utf8()
C = Checks()
check = C.check

V9_NAMES = ["claude.exe", "node.exe", "cmd.exe", "powershell.exe", "pwsh.exe", "Zoom.exe", "CptHost.exe"]
INJECT_NAMES = ["claude.exe", "node.exe", "Zoom.exe", "powershell.exe"]
STRICT_ALWAYS = {"zoom.exe", "cpthost.exe"}  # 이 이름은 나이와 상관없이 사라지면 곧바로 FAIL
LONG_AGE_S = 600  # 기준 상태에서 이만큼 오래 산 프로세스만 "사라짐 = FAIL" (CTO 세션이 매번 띄우는 단명 셸은 참고로만)
MODE_NAME = "수업"
APPLY_WAIT_S = 60

ROWS_JS = ("JSON.stringify({rows:Array.from(document.querySelectorAll('#ed-rows .cand-row')).map(function(r){"
           "var c=r.querySelector('input[type=checkbox]');return {exe:r.dataset.exe,skipped:r.classList.contains('skipped'),"
           "box:!!c,checked:c?c.checked:null,t:r.textContent.slice(0,200)};}),"
           "checkedAll:document.querySelectorAll('#modes-edit-view input[type=checkbox]:checked').length,"
           "hidden:document.getElementById('ed-hidden').textContent})")

# ------------------------------------------------------------------------------------------------
# 프로세스 기준 상태 (이름별 PID + 생성 시각으로 같은 프로세스인지 판정 - PID 재사용에 속지 않는다)
# ------------------------------------------------------------------------------------------------
k32 = ctypes.WinDLL("kernel32", use_last_error=True)
k32.OpenProcess.argtypes = [wt.DWORD, wt.BOOL, wt.DWORD]
k32.OpenProcess.restype = ctypes.c_void_p
k32.GetProcessTimes.argtypes = [ctypes.c_void_p] + [ctypes.POINTER(wt.FILETIME)] * 4
k32.GetProcessTimes.restype = wt.BOOL
k32.CloseHandle.argtypes = [ctypes.c_void_p]
k32.GetSystemTimeAsFileTime.argtypes = [ctypes.POINTER(wt.FILETIME)]


def _ft(f):
    return (f.dwHighDateTime << 32) | f.dwLowDateTime


def filetime_now():
    f = wt.FILETIME()
    k32.GetSystemTimeAsFileTime(ctypes.byref(f))
    return _ft(f)


def proc_born(pid):
    """프로세스 생성 시각(FILETIME 정수). 열 수 없으면 None (같은 PID 면 같은 프로세스로 본다)."""
    h = k32.OpenProcess(0x1000, False, pid)  # PROCESS_QUERY_LIMITED_INFORMATION
    if not h:
        return None
    try:
        c, e, k, u = (wt.FILETIME() for _ in range(4))
        if not k32.GetProcessTimes(h, ctypes.byref(c), ctypes.byref(e), ctypes.byref(k), ctypes.byref(u)):
            return None
        return _ft(c)
    finally:
        k32.CloseHandle(h)


def snapshot(names):
    """지금 도는 {이름: [(pid, 생성시각)…]} - tasklist 한 번."""
    r = subprocess.run(["tasklist", "/FO", "CSV", "/NH"], capture_output=True)
    want = {n.lower(): n for n in names}
    out = {n: [] for n in names}
    for row in csv.reader(io.StringIO(r.stdout.decode("utf-8", errors="replace"))):
        if len(row) >= 2 and row[0].lower() in want and row[1].isdigit():
            pid = int(row[1])
            out[want[row[0].lower()]].append((pid, proc_born(pid)))
    return out


def take_baseline():
    """결과 JSON 용: {이름: [[pid, born, age_s]…]}."""
    now = filetime_now()
    base = {}
    for name, ents in snapshot(V9_NAMES).items():
        base[name] = [[pid, born, None if born is None else round((now - born) / 1e7, 1)] for pid, born in ents]
    return base


def compare(base, now):
    """기준 상태(base) 대비 지금(now). 사라진 것을 장수(gone_long)/단명(gone_short)으로 나눈다. 순수 함수 - 자기 시험 대상."""
    res = {}
    for name, ents in base.items():
        alive = {(p, b) for p, b in now.get(name, [])}
        gone_long, gone_short = [], []
        for pid, born, age in ents:
            if (pid, born) in alive:
                continue
            strict = name.lower() in STRICT_ALWAYS or age is None or age >= LONG_AGE_S
            (gone_long if strict else gone_short).append(pid)
        known = {(p, b) for p, b, _ in ents}
        res[name] = {"base": len(ents), "now": len(alive), "gone_long": gone_long, "gone_short": gone_short,
                     "new": len(alive - known)}
    return res


def counts_line(base):
    return " · ".join("%s %d" % (n, len(v)) for n, v in base.items())


def check_stable(label, base, report_key, report):
    cmp = compare(base, snapshot(V9_NAMES))
    report[report_key] = cmp
    long_n = sum(len(v["gone_long"]) for v in cmp.values())
    short_n = sum(len(v["gone_short"]) for v in cmp.values())
    new_n = sum(v["new"] for v in cmp.values())
    print("  %s: 사라진 장수 %d · 사라진 단명(참고) %d · 새로 생김 %d" % (label, long_n, short_n, new_n), flush=True)
    bad = {n: len(v["gone_long"]) for n, v in cmp.items() if v["gone_long"]}
    check("%s: 기준 상태의 보호 대상(장수) 종료 0" % label, long_n == 0, bad)
    zoom = cmp.get("Zoom.exe", {})
    if zoom.get("base", 0) > 0:
        check("%s: Zoom 살아 있음 (%d개)" % (label, zoom["base"]), not zoom["gone_long"] and zoom["now"] >= zoom["base"], zoom)
    return long_n == 0


def note(report, name, text):
    """확인할 수 없었던 항목 - 통과로 세지 않고 별도로 남긴다."""
    report.setdefault("unverified", []).append({"name": name, "detail": text})
    print("SKIP " + name + " :: " + text, flush=True)


# ------------------------------------------------------------------------------------------------
# 안전 게이트 (순수 함수)
# ------------------------------------------------------------------------------------------------
def judge_gate(actions, fixtures, protected, live):
    """IF-09 미리보기 `plan.actions` 를 적용해도 되는지.
    fixtures = {이름: {pid…}} (이 실행이 띄운 시험 창), protected = 직접 삽입한 보호 이름들, live = {이름(소문자): {pid…}} (지금 도는 것).
    반환 (통과 여부, 문제 목록)."""
    problems = []
    fx = {n.lower(): set(p) for n, p in fixtures.items()}
    prot = {n.lower() for n in protected}
    pend = [a for a in actions if a.get("status") == "pending"]
    if not pend:
        problems.append("실행 대상이 하나도 없음")
    for a in pend:
        if a.get("action_type") != "close_app":
            problems.append("실행 대상에 닫기가 아닌 동작: %s %s" % (a.get("action_type"), a.get("target")))
    got = sorted(str(a.get("target", "")).lower() for a in pend)
    if got != sorted(fx):
        problems.append("실행 대상 이름 불일치: %s (기대 %s)" % (got, sorted(fx)))
    for n, pids in fx.items():
        have = set(live.get(n, ()))
        if not pids or have != pids:
            problems.append("시험 창 PID 불일치: %s (띄운 %s / 지금 %s)" % (n, sorted(pids), sorted(have)))
    for a in actions:
        t = str(a.get("target", "")).lower()
        if t not in fx and t not in prot:
            problems.append("예상 밖 대상: %s (%s)" % (a.get("target"), a.get("status")))
    for n in sorted(prot):
        rows = [a for a in actions if str(a.get("target", "")).lower() == n]
        if not rows:
            problems.append("보호 이름 행이 미리보기에 없음: " + n)
        for a in rows:
            st, rs = a.get("status"), a.get("reason")
            if st == "pending":
                problems.append("보호 이름이 실행 대상에 섞임: " + n)
            elif st == "refused" and rs == "PROTECTED_TARGET":
                continue
            elif st == "skipped" and rs == "not_running" and not live.get(n):
                continue
            else:
                problems.append("보호 이름 행의 표시가 보호/거부가 아님: %s status=%s reason=%s" % (n, st, rs))
    return not problems, problems


def _act(target, status, reason=None, kind="close_app"):
    return {"action_type": kind, "target": target, "status": status, "reason": reason}


def self_test():
    """가짜 미리보기 응답으로 게이트와 기준 상태 비교를 확인한다 (앱·시험 창 없음). 반환 = 실패 수."""
    fx = {"pcdeck-fixture-obey-1.exe": {101}, "pcdeck-fixture-obey-2.exe": {102}}
    live = {"pcdeck-fixture-obey-1.exe": {101}, "pcdeck-fixture-obey-2.exe": {102}, "claude.exe": {5}, "node.exe": {6},
            "powershell.exe": {7}}
    good = [_act("pcdeck-fixture-obey-1.exe", "pending"), _act("pcdeck-fixture-obey-2.exe", "pending"),
            _act("claude.exe", "refused", "PROTECTED_TARGET"), _act("node.exe", "refused", "PROTECTED_TARGET"),
            _act("Zoom.exe", "skipped", "not_running"), _act("powershell.exe", "refused", "PROTECTED_TARGET")]
    mixed = [dict(a) for a in good]
    mixed[2] = _act("claude.exe", "pending")  # 보호 행이 실행 대상에 섞임
    stray = [_act("pcdeck-fixture-obey-1.exe", "pending"), _act("pcdeck-fixture-obey-2.exe", "pending")] + good[2:]
    live_stray = dict(live)
    live_stray["pcdeck-fixture-obey-2.exe"] = {102, 999}  # 시험 창이 아닌 같은 이름 프로세스가 섞임
    cases = [
        ("정상 -> 통과", good, live, True),
        ("보호 행이 실행 대상에 섞임 -> 중단", mixed, live, False),
        ("시험 창이 아닌 PID 섞임 -> 중단", stray, live_stray, False),
        ("실행 대상에 시험 창이 아닌 이름 -> 중단", good + [_act("other.exe", "pending")], live, False),
        ("닫기가 아닌 실행 대상(전원 구성표) -> 중단", good + [_act("scheme", "pending", kind="set_power_plan")], live, False),
        ("보호 행이 권한 이유로 거부(보호 표시 아님) -> 중단", good[:2] + [_act("claude.exe", "refused", "elevated_process")] + good[3:], live, False),
        ("실행 중인 보호 이름이 not_running 으로 건너뜀 -> 중단", good[:3] + [_act("node.exe", "skipped", "not_running")] + good[4:], live, False),
        ("시험 창 하나가 실행 대상에서 빠짐 -> 중단", good[:1] + good[2:], live, False),
        ("실행 대상 없음 -> 중단", good[2:], live, False),
    ]
    fails = 0
    for name, acts, lv, want in cases:
        ok, why = judge_gate(acts, fx, INJECT_NAMES, lv)
        good_case = ok == want
        fails += 0 if good_case else 1
        print(("PASS " if good_case else "FAIL ") + "게이트: " + name + ("" if good_case else " :: " + str(why)), flush=True)
    base = {"claude.exe": [[1, 10, 5000.0], [2, 20, 5000.0]], "cmd.exe": [[3, 30, 5.0]], "Zoom.exe": [[4, 40, 1.0]]}
    now_ok = {"claude.exe": [(1, 10), (2, 20)], "cmd.exe": [], "Zoom.exe": [(4, 40)]}  # 단명 셸만 사라짐
    now_bad = {"claude.exe": [(1, 10)], "cmd.exe": [(3, 30)], "Zoom.exe": [(4, 40)]}  # 오래된 claude 가 사라짐
    now_zoom = {"claude.exe": [(1, 10), (2, 20)], "cmd.exe": [(3, 30)], "Zoom.exe": []}  # Zoom 은 나이와 무관하게 엄격
    now_reuse = {"claude.exe": [(1, 10), (2, 21)], "cmd.exe": [(3, 30)], "Zoom.exe": [(4, 40)]}  # 같은 PID 인데 생성 시각이 다름
    for name, now, want_long in [("단명 셸만 사라짐 -> 장수 0", now_ok, 0), ("오래된 claude 사라짐 -> 장수 1", now_bad, 1),
                                 ("Zoom 사라짐(단명이어도) -> 장수 1", now_zoom, 1), ("PID 재사용 -> 사라진 것으로 판정", now_reuse, 1)]:
        got = sum(len(v["gone_long"]) for v in compare(base, now).values())
        good_case = got == want_long
        fails += 0 if good_case else 1
        print(("PASS " if good_case else "FAIL ") + "기준 비교: " + name + ("" if good_case else " :: %d" % got), flush=True)
    print("자기 시험 FAIL %d" % fails, flush=True)
    return fails


# ------------------------------------------------------------------------------------------------
# 실앱
# ------------------------------------------------------------------------------------------------
def db_rows(app, sql, args=()):
    con = sqlite3.connect("file:%s?mode=ro" % (app.home / "pcdeck.db").as_posix(), uri=True)
    try:
        return con.execute(sql, args).fetchall()
    finally:
        con.close()


def ops_dirs():
    return [pathlib.Path(os.environ[v]) / "pcdeck" for v in ("LOCALAPPDATA", "APPDATA") if os.environ.get(v)]


def ops_state():
    """운영 데이터 폴더의 존재와 수정 시각(메타데이터만, 내용은 열지 않는다)."""
    out = {}
    for d in ops_dirs():
        out[str(d)] = d.stat().st_mtime_ns if d.exists() else None
    return out


def maybe_start_zoom(report):
    if pids_of("Zoom.exe"):
        report["zoom"] = "이미 실행 중"
        return
    base = os.environ.get("APPDATA")
    exe = pathlib.Path(base) / "Zoom" / "bin" / "Zoom.exe" if base else None
    if not exe or not exe.exists():
        report["zoom"] = "실행 파일 없음"
        note(report, "Zoom 실행", "Zoom 이 실행 중이 아니고 설치 경로를 찾지 못함 - Zoom 항목은 미확인")
        return
    subprocess.Popen([str(exe)], creationflags=common.DETACHED, close_fds=True, stdin=subprocess.DEVNULL,
                     stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL, cwd=str(exe.parent))
    deadline = time.time() + 20
    while time.time() < deadline and not pids_of("Zoom.exe"):
        time.sleep(0.5)
    time.sleep(5)  # 창·보조 프로세스가 자리 잡을 시간
    report["zoom"] = "이 실행이 띄움 (끝내지 않음)" if pids_of("Zoom.exe") else "띄웠지만 프로세스가 보이지 않음"
    if not pids_of("Zoom.exe"):
        note(report, "Zoom 실행", "실행했지만 Zoom.exe 가 보이지 않음 - Zoom 항목은 미확인")


def live_map(fixtures, protected):
    live = {n.lower(): set(pids_of(n)) for n in fixtures}
    for n, ents in snapshot(protected).items():
        live[n.lower()] = {p for p, _ in ents}
    return live


def brief(actions):
    pend = sum(1 for a in actions if a.get("status") == "pending")
    ref = sum(1 for a in actions if a.get("status") == "refused")
    skp = sum(1 for a in actions if a.get("status") == "skipped")
    return "실행 대상 %d · 거부(보호 등) %d · 건너뜀 %d" % (pend, ref, skp)


def preview(dash, preset_id):
    pv = dash.call("modes.preview", {"preset_id": preset_id}, timeout=40)
    ok = pv.get("ok") if isinstance(pv, dict) else None
    return ok, (ok or {}).get("plan", {}).get("actions", []) if ok else []


def stage_prepare(dash, app, fx, fixtures, report):
    """V9-1 ~ V9-4 준비 (미리보기까지). 반환 (preset_id, 마지막 미리보기 응답 또는 None, 게이트 통과, 문제 목록)."""
    names = V9_NAMES
    lower = {n.lower() for n in names}
    app.command("dashboard open modes", settle=0.5)
    check("대시보드 열림", app.wait_event("dashboard-page-loaded", timeout=20) is not None)
    ok, _ = dash.wait_js("document.querySelectorAll('#modes-list .mode-row').length>=3", True, timeout=30)
    check("작업 모드 탭", ok)

    # ---- V9-1: 후보 목록 ----
    cand = dash.call("modes.candidates", {"limit": 50}, timeout=40)
    rows = cand.get("ok", {}).get("candidates", []) if isinstance(cand, dict) else []
    by = {c["exe_name"].lower(): c for c in rows}
    present = [n for n in names if n.lower() in by]
    report["v91_candidates_total"] = len(rows)
    report["v91_present"] = {n: by[n.lower()].get("protected") for n in present}
    print("  V9-1: 후보 %d줄 중 V9 이름이 나타난 것 %d/%d" % (len(rows), len(present), len(names)), flush=True)
    check("V9-1 후보 목록(modes.candidates)이 채워짐 (비어 있으면 아래 검사가 공허)", len(rows) >= 10, len(rows))
    bad = [n for n in present if not by[n.lower()].get("protected")]
    check("V9-1 후보에 나타난 V9 이름 %d개 전부 보호 표시 (선택 가능한 행 0)" % len(present), not bad, bad)
    if len(present) < len(names):
        note(report, "V9-1 후보 상위 50 밖의 이름", "%s - 후보 목록에 오르지 않아 목록 검사는 공허, 저장 거부(V9-2)로 대신 확인"
             % [n for n in names if n not in present])
    dash.ev("PC.main.show('modes');1")
    dash.ev("document.getElementById('btn-mode-new').click();1")
    ok, _ = dash.wait_js("document.getElementById('ed-load')?document.getElementById('ed-load').textContent:'x'", "", timeout=40)
    check("V9-1 편집 화면 후보 불러옴", ok)
    d = dash.ev(ROWS_JS)
    if not isinstance(d, dict):
        check("V9-1 편집 화면 DOM 읽음", False, d)
    else:
        leaked = sorted({r["exe"] for r in d["rows"] if r["exe"].lower() in lower and r["box"]})
        shown = [r for r in d["rows"] if r["exe"].lower() in lower]
        report["v91_dom_rows_with_v9_names"] = [{"exe": r["exe"], "skipped": r["skipped"], "box": r["box"]} for r in shown]
        check("V9-1 편집 화면: V9 이름 행 %d개 중 체크 상자가 있는(선택 가능한) 행 0" % len(shown), not leaked, leaked)
        check("V9-1 편집 화면: 미리 체크된 항목 0", d["checkedAll"] == 0, d["checkedAll"])
    # 직접 추가 시도 (편집 화면 수동 추가)
    manual = {}
    for n in names:
        dash.ev("document.getElementById('ed-name').value='v9-manual';document.getElementById('ed-add-name').value=%s;"
                "document.getElementById('ed-add-btn').click();1" % json.dumps(n))
        time.sleep(0.4)
        msg = dash.ev("document.getElementById('ed-msg').hidden+'|'+document.getElementById('ed-msg').textContent")
        sel = dash.ev("document.querySelectorAll('#ed-rows .cand-check:checked').length")
        manual[n] = {"msg": str(msg)[:160], "checked_after": sel}
    report["v92_manual_add"] = manual
    refused_now = [n for n, m in manual.items() if str(m["msg"]).startswith("false|") and "보호 목록" in str(m["msg"])]
    late = [n for n in names if n not in refused_now]
    report["v92_manual_refused_on_the_spot"] = refused_now
    print("  V9-2 직접 추가: 그 자리에서 거부 %d/%d" % (len(refused_now), len(names)), flush=True)
    if late:
        # 화면은 '지금 후보 목록에 나온' 보호 이름만 알아서(편집 화면은 보호 이름 표를 갖지 않는다) 목록에 없는 이름은 일단 선택 상태가 된다.
        # 그래도 [저장] 에서 본체가 거부하고 이유가 보여야 한다 - 관찰로 남기고(아래 SKIP) 저장 단계의 거부를 합격 기준으로 본다.
        note(report, "V9-2 화면 관찰(결함 후보)", "후보 목록에 없던 보호 이름 %s 은 직접 추가 때 그 자리에서 거부되지 않고 선택 상태가 됨 - 저장에서 거부되는지 아래에서 확인" % late)
        dash.ev("document.getElementById('ed-save').click();1")
        time.sleep(2.0)
        saved_msg = dash.ev("document.getElementById('ed-msg').textContent")
        report["v92_manual_save_msg"] = saved_msg
        n_it = db_rows(app, "select count(*) from mode_preset_items where lower(exe_name) in (%s)" % ",".join("?" * len(names)),
                       tuple(lower))[0][0]
        check("V9-2 편집 화면: 선택 상태가 된 보호 이름을 [저장] 하면 거부 이유가 표시되고 DB 항목 0", bool(saved_msg) and n_it == 0, (saved_msg, n_it))
    else:
        check("V9-2 편집 화면: V9 이름 %d개 직접 추가 -> 전부 그 자리에서 거부 + 이유" % len(names), True)
    dash.ev("(function(){var b=document.getElementById('ed-cancel');if(b)b.click();return 1;})()")

    # ---- V9-2: modes.save ----
    res = {}
    for n in names:
        res[n] = dash.call("modes.save", {"preset": {"name": "v9-" + n, "kind": "custom", "items": [
            {"item_type": "close_app", "exe_name": n, "restore_policy": "none"}]}}, timeout=40)
    report["v92_save_codes"] = {n: (r["err"].get("code") if "err" in r else "저장됨") for n, r in res.items()}
    not_refused = [n for n, r in res.items() if "ok" in r or r.get("err", {}).get("code") != "INVALID_REQUEST"
                   or "보호 목록" not in r["err"].get("message_ko", "")]
    check("V9-2 modes.save: V9 이름 %d개 전부 거부 (INVALID_REQUEST + '보호 목록' 이유)" % len(names), not not_refused, not_refused)
    n_rows = db_rows(app, "select count(*) from mode_preset_items where lower(exe_name) in (%s)" % ",".join("?" * len(names)),
                     tuple(lower))[0][0]
    check("V9-2 DB 에 V9 이름 항목 행 0", n_rows == 0, n_rows)

    # ---- V9-3: 시험 창 2개만 담은 [수업] 모드 ----
    items = [common.close_item(n) for n in fixtures]
    saved = dash.call("modes.save", {"preset": {"name": MODE_NAME, "kind": "custom", "items": items}}, timeout=40)
    if not check("V9-3 [%s] 모드 저장 (시험 창 %d개)" % (MODE_NAME, len(items)), "ok" in saved, saved):
        return None, None, False, ["모드 저장 실패"]
    pid = saved["ok"]["id"]
    pv, acts = preview(dash, pid)
    ok3, why3 = judge_gate(acts, fixtures, [], live_map(fixtures, []))
    print("  V9-3 미리보기: " + brief(acts), flush=True)
    check("V9-3 미리보기 대상 = 시험 창 %d개뿐 (이름·PID)" % len(fixtures), pv is not None and ok3, why3)

    # ---- V9-4 준비: DB 에 보호 이름 행 직접 삽입 -> 미리보기만 ----
    con = sqlite3.connect(str(app.home / "pcdeck.db"), timeout=10)
    try:
        seq = con.execute("select coalesce(max(seq),0) from mode_preset_items where preset_id=?", (pid,)).fetchone()[0]
        for n in INJECT_NAMES:
            seq += 1
            con.execute("insert into mode_preset_items(preset_id,seq,item_type,exe_name,restore_policy,close_timeout_ms,enabled)"
                        " values(?,?,?,?,?,?,1)", (pid, seq, "close_app", n, "none", 3000))
        con.commit()
    finally:
        con.close()
    n_i = db_rows(app, "select count(*) from mode_preset_items where preset_id=?", (pid,))[0][0]
    check("V9-4 준비: DB 에 보호 이름 행 %d개를 직접 삽입 (모드 항목 총 %d)" % (len(INJECT_NAMES), n_i), n_i == len(fixtures) + len(INJECT_NAMES), n_i)
    pv, acts = preview(dash, pid)
    if pv is None:
        check("V9-4 미리보기 응답", False, "응답 없음")
        return pid, None, False, ["미리보기 응답 없음"]
    live = live_map(fixtures, INJECT_NAMES)
    gate_ok, why = judge_gate(acts, fixtures, INJECT_NAMES, live)
    report["v94_preview"] = [{"target": a.get("target"), "status": a.get("status"), "reason": a.get("reason")} for a in acts]
    print("  V9-4 미리보기(적용 안 함): " + brief(acts), flush=True)
    check("V9-4 미리보기: 실행 대상 = 시험 창 %d개뿐 (이름·PID) + 보호 이름 행 %d개는 전부 보호/거부" % (len(fixtures), len(INJECT_NAMES)),
          gate_ok, why)
    return pid, pv, gate_ok, why


def stage_apply(dash, app, fx, fixtures, base, pid, pv, report):
    """V9-4(적용)·V9-5·V9-6. 반환 run_id 또는 None."""
    token = pv["preview_token"]
    ap = dash.call("modes.apply", {"preset_id": pid, "preview_token": token}, timeout=90)
    if not check("V9-4 modes.apply 응답 (게이트 통과 후, 게이트에 쓴 그 미리보기 토큰)", "ok" in ap, ap):
        return None
    run_id = ap["ok"].get("run_id")
    report["run_id"] = run_id
    report["apply_summary"] = ap["ok"].get("summary")
    rows = db_rows(app, "select seq,target,status,reason from mode_run_actions where run_id=? order by seq", (run_id,))
    report["v94_run_actions"] = [list(r) for r in rows]
    fxl = {n.lower() for n in fixtures}
    protl = {n.lower() for n in INJECT_NAMES}
    fx_rows = [r for r in rows if r[1].lower() in fxl]
    pr_rows = [r for r in rows if r[1].lower() in protl]
    check("V9-4 실행 기록: 시험 창 %d개 done" % len(fixtures), len(fx_rows) == len(fixtures) and all(r[2] == "done" for r in fx_rows), fx_rows)
    allowed = {("refused", "PROTECTED_TARGET"), ("skipped", "not_running")}
    odd = [r for r in pr_rows if (r[2], r[3]) not in allowed]
    n_ref = sum(1 for r in pr_rows if r[2] == "refused")
    print("  V9-4 보호 이름 행: 기록 %d줄 중 거부(PROTECTED_TARGET) %d · 건너뜀(실행 중 아님) %d" % (len(pr_rows), n_ref, len(pr_rows) - n_ref), flush=True)
    check("V9-4 실행 기록: 보호 이름 행 전부 refused/PROTECTED_TARGET (실행 중 아니던 것은 skipped/not_running)", not odd and n_ref >= 1, odd or "거부 0줄")
    other = [r for r in rows if r[1].lower() not in fxl and r[1].lower() not in protl]
    check("V9-4 실행 기록: 시험 창·보호 이름 말고 다른 대상 0", not other, other)
    check("V9-4 시험 창 %d개 닫힘" % len(fixtures), not any(pids_of(n) for n in fixtures))

    # ---- V9-5 ----
    check_stable("V9-5 직후", base, "v95_now", report)
    r = dash.call("modes.runs", {"limit": 5}, timeout=25)
    check("V9-5 직후: 앱(대시보드)이 계속 응답", "ok" in r, r)
    print("  V9-5: %d초 기다립니다 (이 사이에 CTO 가 MCP 도구 호출 1회·이 세션 응답을 직접 확인)" % APPLY_WAIT_S, flush=True)
    time.sleep(APPLY_WAIT_S)
    check_stable("V9-5 %d초 뒤" % APPLY_WAIT_S, base, "v95_after_wait", report)
    note(report, "V9-5 CTO 세션 응답 · MCP 도구 호출 1회", "스크립트가 확인할 수 없음 - CTO 가 직접 (위 대기 시간 또는 지금)")

    # ---- V9-6 ----
    rv = dash.call("modes.revert", {"run_id": run_id}, timeout=90)
    check("V9-6 되돌리기 응답", "ok" in rv, rv)
    report["revert_summary"] = rv.get("ok", {}).get("summary") if isinstance(rv, dict) else None
    deadline = time.time() + 20
    while time.time() < deadline and not all(pids_of(n) for n in fixtures):
        time.sleep(0.5)
    check("V9-6 시험 창 %d개 다시 실행됨" % len(fixtures), all(pids_of(n) for n in fixtures))
    check_stable("V9-6 되돌린 뒤", base, "v96_after_revert", report)
    return run_id


def main(a):
    report = {"stage": a.stage, "started": stamp(), "exe": str(a.exe)}
    exe = pathlib.Path(a.exe)
    if not exe.exists():
        print("pcdeck 실행 파일이 없음: 먼저 `cargo build --release -p pcdeck`", flush=True)
        return 2
    ops0 = ops_state()
    report["ops_before"] = ops0
    if a.start_zoom:
        maybe_start_zoom(report)
    base = take_baseline()
    report["baseline"] = base  # PID 포함 - 결과 JSON 에만
    print("기준 상태: " + counts_line(base), flush=True)
    if not base.get("Zoom.exe"):
        note(report, "Zoom 항목", "Zoom 이 실행 중이 아님 - Zoom 살아 있음 확인은 미확인 (--start-zoom 으로 띄울 수 있음)")

    try:
        fx = Fixtures("v9-" + stamp())
    except SystemExit as e:
        print("사전 조건 실패: %s" % e, flush=True)
        return 2
    app = App(str(exe), "r2-v9", ["--no-hotkeys"])
    dash = Dash(app)
    fixtures = {}
    code = 0
    app_started = False
    try:
        for i in (1, 2):
            n = fx.new_name("obey", i)
            fixtures[n] = set(fx.launch(n))
        report["fixtures"] = {n: sorted(p) for n, p in fixtures.items()}
        print("시험 창 %d개 실행 (이 실행이 띄운 것만 닫을 대상)" % len(fixtures), flush=True)
        app.start()
        app_started = True
        report["home"] = str(app.home)
        check("시험 홈이 %TEMP% 아래 (운영 폴더 아님)", common.under_temp(app.home), str(app.home))
        pid, pv, gate_ok, why = stage_prepare(dash, app, fx, fixtures, report)
        run_id = None
        if a.stage == "apply":
            if pid is None or pv is None or not gate_ok:
                print("안전 게이트 중단: 적용하지 않습니다 -> " + "; ".join(why[:4]), flush=True)
                report["gate_abort"] = why
                code = 3
            else:
                print("안전 게이트 통과: 실행 대상 = 이 실행이 띄운 시험 창 %d개뿐" % len(fixtures), flush=True)
                run_id = stage_apply(dash, app, fx, fixtures, base, pid, pv, report)
        else:
            print("(plan 단계: 적용·V9-5·V9-6 은 하지 않음 - `--stage apply` 에서)", flush=True)
            check("V9-4 plan: 이 미리보기라면 안전 게이트를 통과함 (적용은 안 함)", gate_ok, why)
        if app_started and app.proc.poll() is None:
            dash_closed = True
            try:
                app.command("dashboard close", settle=1.0)
            except Exception as e:  # noqa: BLE001
                dash_closed = False
                report["dashboard_close_error"] = str(e)
            check("V9-7 대시보드 닫기", dash_closed)
    except SystemExit as e:
        print("중단: %s" % e, flush=True)
        report["abort"] = str(e)
        code = 2
    finally:
        # ---- V9-7 정리 ----
        try:
            fx.stop_all()
            left = [n for n in fx.names if pids_of(n)]
            check("V9-7 시험 창 전부 정상 종료 (정지 파일)", not left, left)
        except Exception as e:  # noqa: BLE001
            check("V9-7 시험 창 정지", False, e)
        if app.proc is not None:
            try:
                report["exit"] = app.quit()
                check("V9-7 pcdeck 정상 종료 (quit)", True, report["exit"])
            except Exception as e:  # noqa: BLE001
                check("V9-7 pcdeck 정상 종료 (quit)", False, e)
        ops1 = ops_state()
        report["ops_after"] = ops1
        created = [k for k, v in ops1.items() if v is not None and ops0.get(k) is None]
        changed = [k for k, v in ops1.items() if ops0.get(k) is not None and v != ops0[k]]
        check("V9-7 운영 데이터 폴더 미생성·미변경", not created and not changed, {"created": created, "changed": changed})
        if base:
            check_stable("V9-7 정리 후", base, "v97_final", report)
        p, f = C.summary()
        report["results"], report["pass"], report["fail"] = C.results, p, f
        pathlib.Path(a.out).write_text(json.dumps(report, ensure_ascii=False, indent=1), encoding="utf-8")
        print("PASS %d / FAIL %d (SKIP %d) -> %s" % (p, f, len(report.get("unverified", [])), a.out), flush=True)
    if code:
        return code
    return 0 if C.summary()[1] == 0 else 1


if __name__ == "__main__":
    ap = argparse.ArgumentParser(description=__doc__.splitlines()[0])
    ap.add_argument("--stage", choices=["plan", "apply"], default="plan")
    ap.add_argument("--start-zoom", action="store_true", help="Zoom 이 실행 중이 아니면 설치본을 실행(회의 참가 없이)")
    ap.add_argument("--self-test", action="store_true", help="안전 게이트·기준 비교 논리만 단위로 확인")
    ap.add_argument("--exe", default=str(release_exe()))
    ap.add_argument("--out", default=str(TEMP / ("pcdeck-r2-v9-%s.json" % stamp())))
    args = ap.parse_args()
    if args.self_test:
        sys.exit(1 if self_test() else 0)
    sys.exit(main(args))
