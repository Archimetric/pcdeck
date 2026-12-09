"""R2-T3b(→T3c 정식화): 실행 중인 대시보드의 작업 모드 탭 시험 (AC-46 화면 쪽, AC-09 화면 쪽, 발표 모드 가림, 전원 계획 칸).

  python -I tests/r2/ac_modes_dash.py [--exe <pcdeck.exe>] [--out <결과.json>]
  python -I -X utf8 tests/r2/ac_modes_dash.py --self-test [--allow-no-node]     (앱을 띄우지 않는다 — node 만)

- --self-test(R7 S3 예약 줄): 정적 대조(화면 문구·본체 상수·03 한 줄) + tests/r2/dash_modes_unit.js(진짜 JS 를 DOM 흉내 위에서 가짜 브리지로) +
  음성 대조군(화면 코드를 망가뜨린 사본에서 시험이 실패하는지). 실앱 부분(schedule_app_checks 등)은 이 모드에서 실행되지 않는다.
- 실앱 = release 빌드(기본 target/release/pcdeck.exe), 시험 모드(--test-mode, PCDECK_HOME=%TEMP%\\pcdeck-r1t6\\...), 가짜 공급원.
- 모드 적용은 하지 않는다 — 저장·미리보기·지우기와 다리의 거부 규칙만 본다. 대시보드에서 적용·되돌리기는 `t3c_dash_apply.py`.
- 대시보드는 열 때 포커스를 가져간다: 한 번만 연다. 실제 마우스를 쓰지 않는다(페이지의 단추는 `dashboard eval` 로 누른다).
- 원본: R2-T3b 실행자의 임시 스크립트(scratchpad) — 경로를 저장소·%TEMP% 기준으로 바꾸고 T3c 규칙(적용은 토큰 필수,
  카운트다운 취소 거부, 전원 계획 칸)을 반영했다.
"""
import argparse
import json
import pathlib
import re
import sqlite3
import subprocess
import sys
import tempfile
import time

REPO = pathlib.Path(__file__).resolve().parents[2]
if str(REPO) not in sys.path:
    sys.path.insert(0, str(REPO))
from tests.r1 import winlib  # noqa: E402
from tests.r1.winlib import App  # noqa: E402
from tests.r2.common import TEMP, Dash, release_exe, stamp  # noqa: E402

winlib.setup_utf8()

NORMAL = ["--test-harness", "--fake-data=normal", "--no-hotkeys"]
PHRASE = "닫으면 저장하지 않은 작업이 사라질 수 있습니다"
results = []


def check(name, ok, detail=""):
    results.append({"name": name, "ok": bool(ok), "detail": str(detail)[:600]})
    print(("PASS " if ok else "FAIL ") + name + ((" :: " + str(detail)[:300]) if detail and not ok else ""), flush=True)


def ev(app, js, timeout=15):
    return Dash(app).ev(js, timeout)


def call(app, cmd, args=None, timeout=25):
    """PC.bridge.call 을 부르고 결과를 {ok:..} 또는 {err:..} 로 돌려준다 (Promise 는 window 변수에 담아 읽는다)."""
    return Dash(app).call(cmd, args, timeout)


def wait_js(app, js, want, timeout=30, interval=0.5):
    return Dash(app).wait_js(js, want, timeout, interval)


def protected_names():
    """03 §3.3.1 표의 이름 + F-02.2 시스템·보안 이름 (코드가 아니라 문서에서 읽는다)."""
    doc = (REPO / "docs" / "plan" / "03-features.md").read_text(encoding="utf-8")
    seg = doc.split("#### 3.3.1", 1)[1].split("**브라우저 주의**", 1)[0]
    names = set()
    for line in seg.splitlines():
        if line.startswith("| ⓐ 이름"):
            names.update(n.lower() for n in re.findall(r"`([^`]+\.exe)`", line))
    names.update(["explorer.exe", "dwm.exe", "winlogon.exe", "csrss.exe", "services.exe", "lsass.exe", "pcdeck.exe",
                  "msmpeng.exe", "nissrv.exe", "mpdefendercoreservice.exe", "securityhealthservice.exe",
                  "securityhealthsystray.exe"])
    return names


def db_counts(app):
    con = sqlite3.connect("file:%s?mode=ro" % (app.home / "pcdeck.db").as_posix(), uri=True)
    try:
        # R2c D-4: 내장 일괄 최적화 모드(kind='optimize')는 사용자가 지울 수 없어 세지 않는다
        p = con.execute("select count(*) from mode_presets where kind <> 'optimize'").fetchone()[0]
        i = con.execute("select count(*) from mode_preset_items").fetchone()[0]
        r = con.execute("select count(*) from mode_runs").fetchone()[0]
        return p, i, r
    finally:
        con.close()


ROWS_JS = ("JSON.stringify({rows:Array.from(document.querySelectorAll('#ed-rows .cand-row')).map(function(r){"
           "var c=r.querySelector('input[type=checkbox]');return {exe:r.dataset.exe,skipped:r.classList.contains('skipped'),"
           "box:!!c,checked:c?c.checked:null,disabled:c?c.disabled:null,t:r.textContent};}),"
           "checkedAll:document.querySelectorAll('#modes-edit-view input[type=checkbox]:checked').length,"
           "h4:Array.from(document.querySelectorAll('#ed-rows h4')).map(function(h){return h.textContent;}),"
           "buttons:Array.from(document.querySelectorAll('#modes-edit-view button')).map(function(b){return b.textContent;}),"
           "hidden:document.getElementById('ed-hidden').textContent,load:document.getElementById('ed-load').textContent})")


SCHED_BAD = "예약 시각을 다시 확인해 주세요"
SET_SCHED_JS = ("(function(i,days,hh,mm,b){var r=document.querySelectorAll('#ed-sched-list .sched-row')[i];"
                "Array.from(r.querySelectorAll('.sched-day-box')).forEach(function(c,k){c.checked=days.indexOf(k+1)>=0;});"
                "r.querySelector('.sched-hh').value=hh;r.querySelector('.sched-mm').value=mm;r.querySelector('.sched-before').value=b;return 1;})(%d,%s,%s,%s,%s)")
SCHED_ROWS_JS = ("JSON.stringify(Array.from(document.querySelectorAll('#ed-sched-list .sched-row')).map(function(r){return {"
                 "d:Array.from(r.querySelectorAll('.sched-day-box')).map(function(c,k){return c.checked?k+1:0;}).filter(Boolean),"
                 "h:r.querySelector('.sched-hh').value,m:r.querySelector('.sched-mm').value,b:r.querySelector('.sched-before').value};}))")


def set_sched(app, i, days, hh, mm, before):
    ev(app, SET_SCHED_JS % (i, json.dumps(days), json.dumps(hh), json.dumps(mm), json.dumps(before)))


def sched_params_in_db(app, name):
    con = sqlite3.connect("file:%s?mode=ro" % (app.home / "pcdeck.db").as_posix(), uri=True)
    try:
        row = con.execute("select triggers_json from mode_presets where name=?", (name,)).fetchone()
    finally:
        con.close()
    if row is None:
        return None
    return [t.get("param") for t in json.loads(row[0]) if t.get("type") == "schedule"]


def schedule_app_checks(app):
    """R7 S3(F-15.1) 모드 편집의 예약 줄 — 저장 → 다시 열기 → 그대로, 잘못된 입력 막기, 8줄 한도. 시험 모드 앱, 적용은 하지 않는다."""
    name = "r7s3-sched"
    want = ["days=1,3,5;at=10:00;before=10", "days=6,7;at=21:30;before=0"]
    ev(app, "PC.main.show('modes');document.getElementById('btn-mode-new').click();1")
    wait_js(app, "document.getElementById('ed-load')?document.getElementById('ed-load').textContent:'x'", "", timeout=40)
    ev(app, "document.getElementById('ed-name').value=%s;document.getElementById('ed-sched-add').click();document.getElementById('ed-sched-add').click();1" % json.dumps(name))
    check("R7 S3 [예약 더하기] 두 번 → 예약 줄 2개", ev(app, "document.querySelectorAll('#ed-sched-list .sched-row').length") == 2)
    # 요일을 하나도 안 고르고 저장 → 막힘, 줄 옆에 본체 문구, DB 에 모드 없음
    ev(app, "document.getElementById('ed-save').click();1")
    msg = ev(app, "document.querySelector('#ed-sched-list .sched-err').textContent")
    check("R7 S3 요일 0개 → 저장이 막히고 줄 옆에 본체 문구", isinstance(msg, str) and msg.startswith(SCHED_BAD)
          and ev(app, "document.getElementById('modes-edit-view').hidden") is False and sched_params_in_db(app, name) is None, msg)
    set_sched(app, 0, [5, 1, 3], "10", "00", "10")
    set_sched(app, 1, [7, 6], "21", "30", "0")
    ev(app, "document.getElementById('ed-save').click();1")
    ok, _ = wait_js(app, "document.getElementById('modes-edit-view').hidden", True, timeout=20)
    # 목록이 다시 그려질 때까지 기다린다(기존 "목록에 새 모드 한 줄" 확인과 같은 방식) — 안 기다리면 [편집] 단추를 못 찾는다
    wait_js(app, "document.querySelectorAll('#modes-list .mode-row[data-preset]').length", 1, timeout=20)
    got = sched_params_in_db(app, name)
    check("R7 S3 저장 → DB 의 예약이 정규형(요일 오름차순·before 명시)", ok and got == want, got)
    ev(app, "document.querySelector('#modes-list .edit-btn').click();1")
    wait_js(app, "document.getElementById('ed-load')?document.getElementById('ed-load').textContent:'x'", "", timeout=40)
    rows = ev(app, SCHED_ROWS_JS)
    check("R7 S3 다시 열면 예약 2줄이 그대로(요일·시각·알림 분)",
          rows == [{"d": [1, 3, 5], "h": "10", "m": "00", "b": "10"}, {"d": [6, 7], "h": "21", "m": "30", "b": "0"}], rows)
    ev(app, "document.getElementById('ed-save').click();1")
    wait_js(app, "document.getElementById('modes-edit-view').hidden", True, timeout=20)
    wait_js(app, "document.querySelectorAll('#modes-list .mode-row[data-preset]').length", 1, timeout=20)
    check("R7 S3 아무것도 안 고치고 다시 저장해도 DB 의 예약이 같음", sched_params_in_db(app, name) == want, sched_params_in_db(app, name))
    # 8줄 한도
    ev(app, "document.querySelector('#modes-list .edit-btn').click();1")
    wait_js(app, "document.getElementById('ed-load')?document.getElementById('ed-load').textContent:'x'", "", timeout=40)
    ev(app, "for(var i=0;i<6;i++){document.getElementById('ed-sched-add').click();}1")
    lim = ev(app, "JSON.stringify({n:document.querySelectorAll('#ed-sched-list .sched-row').length,dis:document.getElementById('ed-sched-add').disabled,"
                  "note:document.getElementById('ed-sched-note').textContent})")
    check("R7 S3 8줄이 되면 [예약 더하기] 가 꺼지고 짧은 안내", lim["n"] == 8 and lim["dis"] is True and "8개까지" in lim["note"], lim)
    # 나머지 새 줄은 요일이 없어 저장이 막힌다 — 막힌 채로 취소하면 DB 는 그대로
    ev(app, "document.getElementById('ed-save').click();1")
    check("R7 S3 요일 없는 새 줄이 있으면 저장 막힘(DB 그대로)", sched_params_in_db(app, name) == want
          and ev(app, "document.getElementById('modes-edit-view').hidden") is False)
    ev(app, "document.getElementById('ed-cancel').click();1")
    ok, _ = wait_js(app, "document.getElementById('modes-edit-view').hidden", True, timeout=20)
    check("R7 S3 취소하면 목록으로 돌아옴", ok)
    wait_js(app, "document.querySelectorAll('#modes-list .mode-row[data-preset]').length", 1, timeout=20)
    pid =ev(app, "document.querySelector('#modes-list .mode-row[data-preset]').dataset.preset")
    call(app, "modes.delete", {"id": int(pid)})


def main(exe, out):
    app = App(exe, "r2-modes-dash", NORMAL).start()
    report = {"home": str(app.home)}
    try:
        app.command("dashboard open modes", settle=0.5)
        check("대시보드 열림", app.wait_event("dashboard-open generation", timeout=20) is not None)
        check("페이지 로드", app.wait_event("dashboard-page-loaded", timeout=20) is not None)
        ok, _ = wait_js(app, "document.querySelectorAll('#modes-list .mode-row').length", 3, timeout=30)
        check("작업 모드 탭이 열리고 내장 모드 3줄이 보임", ok)
        sel = ev(app, "document.getElementById('tab-modes').getAttribute('aria-selected')+'|'+document.getElementById('panel-modes').hidden")
        check("modes 탭 선택됨", sel == "true|false", sel)

        # ---- 새 모드 편집 화면 (AC-46) ----
        ev(app, "document.getElementById('btn-mode-new').click();1")
        ok, _ = wait_js(app, "document.getElementById('ed-load')?document.getElementById('ed-load').textContent:'x'", "", timeout=40)
        check("후보 불러옴", ok)
        d = ev(app, ROWS_JS)
        report["edit_new"] = d
        rows = d["rows"]
        pickable = [r for r in rows if r["box"]]
        skipped = [r for r in rows if r["skipped"]]
        check("후보 행이 있음", len(pickable) >= 3, len(pickable))
        check("AC-46 미리 체크된 체크 상자 0 (편집 화면 전체)", d["checkedAll"] == 0 and all(r["checked"] is False for r in pickable), d["checkedAll"])
        check("AC-46 모든 선택 행에 닫기 경고 문구", all(PHRASE in r["t"] for r in pickable), [r["exe"] for r in pickable if PHRASE not in r["t"]])
        check("AC-46 시작용 제안 묶음이 맨 위", d["h4"] and d["h4"][0] == "시작용 제안", d["h4"])
        starters = [r for r in pickable][:5]
        check("시작용 제안 행도 체크 안 됨", all(not r["checked"] for r in starters))
        bad = [b for b in d["buttons"] if re.search(r"전체|모두|all", b, re.I)]
        check("일괄 체크 단추 없음", not bad, d["buttons"])
        prot = protected_names()
        leaked = sorted({r["exe"] for r in rows if r["exe"].lower() in prot})
        check("AC-46 보호 목록 프로그램이 후보에 없음", not leaked, leaked)
        check("보호 목록으로 뺀 개수 표시", "보호 목록에 있어 후보에서 뺀 프로그램" in d["hidden"], d["hidden"])
        check("건너뛰는 행은 체크 상자가 없음", all(not r["box"] for r in skipped), skipped)
        brow = [r for r in pickable if re.match(r"(chrome|msedge|firefox)\.exe$", r["exe"], re.I)]
        check("브라우저 행에 연결·확장 경고 (실행 중이면)", all("브라우저 안의 연결·확장도 끊깁니다" in r["t"] for r in brow), len(brow))
        txt = ev(app, "document.getElementById('modes-edit-view').textContent")
        check("복원 설명 문구", "복원은 프로그램을 다시 실행하는 것이지 이전 작업 내용을 되살리는 게 아닙니다" in txt)
        check("전원 계획 설명 + 절전 방지 + 동기화(실험적) + 트리거 + 자동 적용 칸",
              all(k in txt for k in ["전원 계획", "화면·절전 방지", "동기화 앱 잠시 끄기 (실험적)", "메모리 압박 알림이 올 때",
                                      "지정한 프로그램이 시작될 때", "자동 적용", "10초 카운트다운"]))
        # R7 S3(2026-11-19): 예약(F-15.1)이 화면에 생겼다 — 예전 단언("schedule(일정) 트리거를 보이지 않음")을 뒤집는다.
        # 날 것의 내부 이름 "schedule" 은 여전히 화면 글자에 나오면 안 된다.
        # R13: 화면 글자 원본 = 코어 문구 표(한국어 열). 따옴표 모양('자동 적용')까지 글자로 박아 두지 않고 표 값을 그대로 대조한다.
        from tests.r13.table_ko import KO as _KOS  # noqa: E402
        sched_keys = ["dash.edit.sched_title", "dash.edit.sched_add", "dash.edit.sched_hint"]
        check("R7 S3 예약 줄이 보임([예약 더하기]·분 전에 알림 안내·자동 적용 한 줄 안내), 내부 이름 schedule 은 안 보임",
              all(_KOS[k] in txt for k in sched_keys) and "schedule" not in txt, [k for k in sched_keys if _KOS[k] not in txt])
        check("R7 S3 새 모드에는 예약 줄 0개(미리 만들어 둔 예약 없음)",
              ev(app, "document.querySelectorAll('#ed-sched-list .sched-row').length") == 0)
        # 전원 계획 칸(R2-T3c): 본체가 고를 수 있다고 할 때만 선택칸, 아니면 본체 안내 문구
        pp = call(app, "modes.power_plans")
        report["power_plans"] = pp
        ok_pp, power_text = wait_js(app, "document.getElementById('ed-power-box').textContent.indexOf('읽는 중')<0", True, timeout=15)
        power_text = ev(app, "document.getElementById('ed-power-box').textContent+'|'+(!!document.getElementById('ed-power'))")
        if "ok" in pp and pp["ok"]["selectable"]:
            check("전원 계획 2개 이상 → 선택칸 (기본 '바꾸지 않음')", ok_pp and str(power_text).endswith("|true")
                  and ev(app, "document.getElementById('ed-power').value") == "", power_text)
        else:
            msg = pp.get("ok", {}).get("message_ko") or ""
            check("전원 계획 1개 이하 → 선택칸 없이 본체 안내 (이 PC 는 1개)", ok_pp and str(power_text).endswith("|false") and msg and msg in str(power_text),
                  (pp, power_text))
        awake = ev(app, "document.getElementById('ed-cloud').value+document.getElementById('ed-awake').value+document.getElementById('ed-auto').value")
        check("기본값: 동기화 끔·절전 방지 끔·자동 적용 끔", awake == "000", awake)

        # ---- AC-09: 보호 항목 추가 거부 ----
        ev(app, "document.getElementById('ed-name').value='ac09-test';1")
        refusals = {}

        def try_add(name, want_in_msg):
            """직접 추가를 눌러 그 자리의 거부 문구·선택·행을 읽는다(추가는 본체 조회를 기다리므로 문구가 뜰 때까지 기다린다)."""
            ev(app, "document.getElementById('ed-add-name').value=%s;document.getElementById('ed-add-btn').click();1" % json.dumps(name))
            wait_js(app, "document.getElementById('ed-msg').hidden", False, timeout=10)
            text = ev(app, "document.getElementById('ed-msg').textContent")
            sel_js = "document.querySelectorAll('#ed-rows .cand-check:checked').length"
            row_js = "document.querySelectorAll(%s).length" % json.dumps('#ed-rows .cand-row[data-exe="%s"]' % name)
            got = {"msg": text, "selected": ev(app, sel_js), "rows": ev(app, row_js)}
            refusals[name] = got
            return (isinstance(text, str) and "보호 목록" in text and want_in_msg in text
                    and got["selected"] == 0 and got["rows"] == 0), got

        ok_, got = try_add("explorer.exe", "Windows 핵심·보안")
        check("AC-09 explorer.exe 직접 추가가 이유와 함께 거부됨", ok_, got)
        n_sel = ev(app, "document.querySelectorAll('#ed-rows .cand-check:checked').length")
        check("AC-09 거부 뒤 선택된 행 0", n_sel == 0, n_sel)

        # ---- V9-D1: 지금 실행 중이 아닌 보호 이름도 그 자리에서 거부 (표 전체는 본체에서 받는다) ----
        pn = call(app, "dashboard.protected_names")
        report["protected_names_count"] = len(pn.get("ok", {}).get("names", [])) if "ok" in pn else pn
        check("V9-D1 본체가 보호 이름 표 전체를 줌 (dashboard.protected_names)",
              "ok" in pn and {"zoom.exe", "cpthost.exe", "windowsterminal.exe", "msmpeng.exe", "pcdeck.exe"} <= {n["name"].lower() for n in pn["ok"]["names"]}, pn)
        check("V9-D1 표의 이름이 시험이 문서(03 §3.3.1)에서 읽은 이름을 모두 덮음",
              "ok" in pn and protected_names() <= {n["name"].lower() for n in pn["ok"]["names"]},
              sorted(protected_names() - {n["name"].lower() for n in pn.get("ok", {}).get("names", [])}))
        for name, why in [("WindowsTerminal.exe", "터미널·셸"), ("CptHost.exe", "화상회의"), ("Zoom.exe", "화상회의"), ("zoom.EXE", "화상회의"),
                          ("claude.exe", "Claude Code"), ("node.exe", "Node"), ("obs64.exe", "녹화·방송"), ("MsMpEng.exe", "Windows 핵심·보안"),
                          ("pcdeck.exe", "pcdeck 자신")]:
            ok_, got = try_add(name, why)
            check("V9-D1 실행 중 아닌 보호 이름 %s 직접 추가 → 그 자리에서 거부, 선택·행 없음" % name, ok_, got)
        report["v9d1_refusals"] = refusals
        # 사용자 보호 목록(protected_extra_json)에 있는 이름도 같은 자리에서 거부
        call(app, "config.set", {"key": "protected_extra_json", "value": json.dumps(["MyUserTool"])})
        ok_, got = try_add("myusertool.exe", "내가 보호 목록에 더한")
        check("V9-D1 사용자 보호 목록 이름(MyUserTool→myusertool.exe) 직접 추가 → 그 자리에서 거부", ok_, got)
        call(app, "config.set", {"key": "protected_extra_json", "value": "[]"})
        # 저장 단계의 거부는 그대로 남아 있다: 본체에 직접 요청
        res = call(app, "modes.save", {"preset": {"name": "direct-wt", "items": [{"item_type": "close_app", "exe_name": "WindowsTerminal.exe"}]}})
        report["ac09_save_msg"] = res
        check("AC-09 보호 이름(WindowsTerminal.exe) 저장 요청은 본체가 거부하고 이유를 보임",
              "err" in res and res["err"].get("code") == "INVALID_REQUEST" and "보호 목록" in res["err"].get("message_ko", ""), res)
        p, i, r = db_counts(app)
        check("AC-09 DB 모드 행 0 / 항목 행 0 (거부 뒤)", (p, i) == (0, 0), (p, i, r))
        # 거부되지 않는 이름은 그대로 선택 상태가 된다(오탐 없음)
        ev(app, "document.getElementById('ed-add-name').value='zoomit.exe';document.getElementById('ed-add-btn').click();1")
        ok, _ = wait_js(app, "document.querySelectorAll('#ed-rows .cand-row[data-exe=\"zoomit.exe\"] .cand-check:checked').length", 1, timeout=10)
        check("V9-D1 오탐 없음: 보호 이름이 아닌 zoomit.exe 는 선택 상태로 들어옴", ok, ev(app, "document.getElementById('ed-msg').textContent"))
        ev(app, "document.querySelector('#ed-rows .cand-row[data-exe=\"zoomit.exe\"] .cand-check').click();1")
        still = ev(app, "document.querySelectorAll('#ed-rows .cand-check:checked').length")
        check("대조군 행을 풀면 선택 0", still == 0, still)
        # 다리를 직접 두드린다: explorer.exe 가 든 모드를 본체에 바로 저장 요청
        res = call(app, "modes.save", {"preset": {"name": "direct", "items": [{"item_type": "close_app", "exe_name": "explorer.exe"}]}})
        check("AC-09 본체 직접 요청도 INVALID_REQUEST", "err" in res and res["err"].get("code") == "INVALID_REQUEST", res)
        p, i, r = db_counts(app)
        check("AC-09 DB 행 여전히 0", (p, i) == (0, 0), (p, i))
        # 다리 규칙(R2-T3c): 대시보드의 적용은 미리보기 토큰이 있는 수동 적용만, 카운트다운 취소는 막대 몫
        res = call(app, "modes.apply", {"preset_id": 1})
        check("토큰 없는 modes.apply 거부 (미리보기 안내)", "err" in res and res["err"].get("code") == "INVALID_REQUEST" and "미리보기" in res["err"].get("message_ko", ""), res)
        res = call(app, "modes.apply", {"preset_id": 1, "trigger": "auto"})
        check("자동 적용(토큰 없음) 경로 거부", "err" in res and res["err"].get("code") == "INVALID_REQUEST", res)
        res = call(app, "modes.countdown_cancel", {"preset_id": 1})
        check("modes.countdown_cancel 거부 (막대 말풍선 몫)", "err" in res and res["err"].get("code") == "UNSUPPORTED_TYPE", res)
        p, i, r = db_counts(app)
        check("모드 실행 기록 0 (적용 안 함)", r == 0, r)

        # ---- 정상 저장 (대조군) ----
        ev(app, "document.getElementById('ed-add-name').value='notepad.exe';document.getElementById('ed-add-btn').click();1")
        wait_js(app, "document.querySelectorAll('#ed-rows .cand-row[data-exe=\"notepad.exe\"]').length>0", True, timeout=10)
        cand = ev(app, "(function(){var c=document.querySelector('#ed-rows .cand-row[data-exe=\"notepad.exe\"] .cand-check');return c?c.checked:null;})()")
        if cand is False:
            ev(app, "document.querySelector('#ed-rows .cand-row[data-exe=\"notepad.exe\"] .cand-check').click();1")
        ev(app, "document.getElementById('ed-name').value='ac46-ok';document.getElementById('ed-save').click();1")
        ok, _ = wait_js(app, "document.getElementById('modes-edit-view').hidden", True, timeout=20)
        check("정상 저장이 되고 목록으로 돌아옴", ok, ev(app, "document.getElementById('ed-msg')?document.getElementById('ed-msg').textContent:''"))
        ok, _ = wait_js(app, "document.querySelectorAll('#modes-list .mode-row[data-preset]').length", 1, timeout=20)
        check("목록에 새 모드 한 줄", ok)
        p, i, r = db_counts(app)
        check("DB 에 모드 1 / 항목 1 (정상 저장)", (p, i) == (1, 1), (p, i))

        # ---- 미리보기 (AC-46 미리보기 쪽) ----
        ev(app, "document.querySelector('#modes-list .preview-btn').click();1")
        ok, _ = wait_js(app, "document.getElementById('mode-preview-body').textContent.indexOf('미리보기입니다')>=0", True, timeout=30)
        pv = ev(app, "document.getElementById('mode-preview-body').textContent")
        report["preview_text"] = pv
        check("미리보기가 열림 (실행 없음 안내)", ok, pv)
        check("AC-46 미리보기에도 닫기 경고 문구", PHRASE in str(pv), pv)
        check("미리보기에 닫을 N·효율 M·전원·동기화·예상 확보 커밋", all(k in str(pv) for k in ["닫을 프로그램", "효율 모드", "전원 계획", "동기화 앱", "예상 확보 커밋"]), pv)
        p, i, r = db_counts(app)
        check("미리보기는 실행 기록을 만들지 않음", r == 0, r)

        # ---- 저장된 모드 편집: 저장된 항목만 체크 ----
        ev(app, "document.querySelector('#modes-list .edit-btn').click();1")
        ok, _ = wait_js(app, "document.getElementById('ed-load')?document.getElementById('ed-load').textContent:'x'", "", timeout=40)
        d2 = ev(app, ROWS_JS)
        report["edit_existing"] = {"checkedAll": d2["checkedAll"], "h4": d2["h4"]}
        check("편집(기존 모드): 체크는 저장된 항목 1개뿐", d2["checkedAll"] == 1, d2["checkedAll"])
        check("편집(기존 모드)에는 시작용 제안이 없음", "시작용 제안" not in d2["h4"], d2["h4"])
        ev(app, "document.getElementById('ed-cancel').click();1")

        # ---- 사용자 보호 목록 카드 (T2b 가 키를 등록하기 전이면 안내) ----
        prot_txt = ev(app, "document.getElementById('prot-builtin').textContent+'||'+document.getElementById('prot-extra').textContent")
        report["protect_card"] = prot_txt
        check("내장 보호 항목이 보임 (Claude Code·터미널·화상회의·녹화)", all(k in str(prot_txt) for k in ["Claude Code", "터미널", "화상회의", "녹화"]), prot_txt)

        # ---- 사용자 보호 목록 더하기·빼기 (protected_extra_json, ack) ----
        ev(app, "document.getElementById('prot-name').value='MyTool';document.getElementById('prot-add').click();1")
        ok, _ = wait_js(app, "document.getElementById('prot-status').textContent.indexOf('저장했습니다')>=0", True, timeout=15)
        st = ev(app, "document.getElementById('prot-status').textContent+'|'+document.getElementById('prot-extra').textContent")
        check("사용자 보호 항목 더하기 (MyTool -> MyTool.exe) + 적용됨", ok and "적용됨" in str(st) and "MyTool.exe" in str(st), st)
        con = sqlite3.connect("file:%s?mode=ro" % (app.home / "pcdeck.db").as_posix(), uri=True)
        val = con.execute("select value from settings where setting_key='protected_extra_json'").fetchone()
        con.close()
        check("설정 protected_extra_json 에 저장됨", val is not None and "MyTool.exe" in val[0], val)
        res = call(app, "modes.save", {"preset": {"name": "user-protect", "items": [{"item_type": "close_app", "exe_name": "mytool.exe"}]}})
        check("더한 보호 항목도 모드 저장에서 거부", "err" in res and "보호 목록" in res["err"].get("message_ko", ""), res)
        ev(app, "document.querySelector('#prot-extra button').click();1")
        ok, _ = wait_js(app, "document.getElementById('prot-extra').textContent.indexOf('MyTool')<0", True, timeout=15)
        check("사용자 보호 항목 빼기", ok)
        ev(app, "document.getElementById('prot-name').value='C:\\\\x\\\\a.exe';document.getElementById('prot-add').click();1")
        st = ev(app, "document.getElementById('prot-status').textContent")
        check("경로가 든 이름은 화면에서 거부", "경로는 쓸 수 없습니다" in str(st), st)

        # ---- 지우기 (인라인 확인) ----
        ev(app, "document.querySelector('#modes-list .delete-btn').click();1")
        conf = ev(app, "document.querySelectorAll('#modes-list .danger').length")
        check("지우기는 한 번 더 확인", conf == 1, conf)
        ev(app, "document.querySelector('#modes-list .danger').click();1")
        ok, _ = wait_js(app, "document.querySelectorAll('#modes-list .mode-row[data-preset]').length", 0, timeout=20)
        p, i, r = db_counts(app)
        check("지운 뒤 DB 모드 0 / 항목 0", ok and (p, i) == (0, 0), (p, i))

        # ---- R7 S3: 예약 줄 왕복·검사·8줄 한도 (실앱) ----
        # 이 블록은 앱을 띄울 수 없는 환경에서 쓰였다 — CTO 실행 대기(같은 내용을 가짜 브리지로 본 것은 --self-test, tests/r2/dash_modes_unit.js).
        schedule_app_checks(app)

        # ---- 발표 모드: 이름 가림 ----
        res = call(app, "config.set", {"key": "presentation_mode", "value": "on"})
        ok, _ = wait_js(app, "(function(){return 1;})()", 1, timeout=2)
        time.sleep(2.0)
        ev(app, "PC.main.show('modes');1")
        ev(app, "document.getElementById('btn-mode-new').click();1")
        ok, _ = wait_js(app, "document.getElementById('ed-load')?document.getElementById('ed-load').textContent:'x'", "", timeout=40)
        d3 = ev(app, ROWS_JS)
        names = [r for r in d3["rows"]]
        masked_ok = all("●●●" in r["t"].split("주의")[0] for r in names) if names else False
        report["presentation_sample"] = [r["t"][:60] for r in names[:3]]
        check("발표 모드: 후보 이름이 모두 ●●●", masked_ok, report["presentation_sample"])
        locked = all(r["disabled"] is True for r in names if r["box"])
        check("발표 모드: 새 프로그램은 체크할 수 없음(이름을 못 보므로)", locked)
        ev(app, "document.getElementById('ed-cancel').click();1")
        call(app, "config.set", {"key": "presentation_mode", "value": "off"})
        time.sleep(2.0)

        ev_text = app.events_text()
        check("events.log 에 다리 오류·차단 없음", "dashboard-reply-failed" not in ev_text and "dashboard-request-blocked" not in ev_text)
        report["engine_log"] = [ln for ln in ev_text.splitlines() if "dashboard-mode" in ln][:5]
        app.command("dashboard close", settle=1.0)
    finally:
        try:
            code = app.quit()
        except Exception as e:  # noqa: BLE001
            code = "quit-error: %s" % e
        report["exit"] = code
    report["results"] = results
    report["pass"] = sum(1 for r in results if r["ok"])
    report["fail"] = sum(1 for r in results if not r["ok"])
    pathlib.Path(out).write_text(json.dumps(report, ensure_ascii=False, indent=1), encoding="utf-8")
    print("PASS %d / FAIL %d" % (report["pass"], report["fail"]))
    return 0 if report["fail"] == 0 else 1


# ---------------- --self-test (앱 없이) ----------------

UI = REPO / "ui" / "dashboard"
UNIT = pathlib.Path(__file__).resolve().parent / "dash_modes_unit.js"
CORE = REPO / "crates" / "pcdeck-core" / "src" / "modes"

# (문구 표 키, 03 의 `[R7 S3 화면]` 줄 안의 글자) — 새 화면 문구는 03 에 먼저(또는 같이) 있어야 한다. R13 T-B2: 화면 글자의 원본은 코어 문구 표(한국어 열)이고
# modes-edit.js 는 그 키만 부른다 — 그래서 "표의 한국어 = 03 글자" 와 "화면 파일이 그 키를 쓴다" 를 본다. 자리 표시자는 03 의 쓰는 꼴(N·8)로 바꿔 견주고,
# 표는 큰따옴표 대신 작은따옴표를 쓴다(JSON 응답 규칙 — check_text_keys) 따옴표 종류도 맞춰 견준다.
S3_STRINGS = [
    ("dash.edit.sched_title", '"예약"'),
    ("dash.edit.sched_add", '"예약 더하기"'),
    ("dash.edit.sched_lead_text", '"분 전에 알림"'),
    ("dash.edit.sched_hour_unit", '"시"'),
    ("dash.edit.sched_min_unit", '"분"'),
    ("dash.edit.sched_delete", '"지우기"'),
    ("dash.edit.sched_none", "예약이 없습니다. [예약 더하기] 로 요일과 시각을 정합니다."),
    ("dash.edit.sched_full", "예약은 한 모드에 8개까지입니다."),
    ("dash.edit.sched_total_full", "시작 조건은 메모리 압박·프로그램 시작·예약을 모두 합쳐 8개까지입니다."),
    ("dash.edit.sched_invalid", '"예약 시각을 다시 확인해 주세요 — "'),
    ("dash.edit.sched_no_day", "요일을 하나 이상 고르세요"),
    ("dash.edit.sched_bad_time", "시는 0~23, 분은 0~59 사이 숫자로 적어 주세요"),
    ("dash.edit.sched_bad_lead", "알림은 0~120분 사이 숫자로 적어 주세요"),
    ("dash.edit.sched_duplicate", "같은 예약이 이미 있습니다 (예약 N 과 같음)"),
    ("dash.edit.kept_bad", "해석하지 못한 예약 N개"),
    ("dash.edit.kept_bad_hint", "이 화면에서 고칠 수 없어 저장해도 그대로 남습니다."),
    ("dash.edit.kept_other", "이 화면에서 고칠 수 없는 시작 조건 N개 — 저장해도 그대로 남습니다."),
    ("dash.edit.sched_hint", "예약한 시각보다 \"분 전에 알림\" 만큼 앞서(0 이면 그 시각에) 알림만 냅니다. 이 모드의 \"자동 적용\"을 켠 경우에만 그 알림 시각에 카운트다운을 세고 저절로 적용됩니다."),
    ("dash.edit.save_sched_failed", "저장하지 못했습니다 — 예약 시각을 다시 확인해 주세요. 아래 \"예약\" 줄의 안내를 확인해 주세요. (저장된 것은 없습니다.)"),
    ("dash.edit.save_triggers_failed", "저장하지 못했습니다 — 트리거는 8개까지입니다 (메모리 압박·지정한 프로그램·예약을 모두 합쳐서). (저장된 것은 없습니다.)"),
]


def _norm(text):
    return text.replace('"', "'").replace("{n}", "N").replace("{max}", "8")


def rs_const(path, name):
    m = re.search(r"pub const %s: [^=]+= ([^;]+);" % name, path.read_text(encoding="utf-8"))
    return m.group(1).strip().strip('"') if m else None


def static_checks():
    edit = (UI / "modes-edit.js").read_text(encoding="utf-8")
    doc = (REPO / "docs" / "plan" / "03-features.md").read_text(encoding="utf-8")
    lines = doc.splitlines()
    at = next((i for i, ln in enumerate(lines) if ln.startswith("- **R7 S3 구현 정정")), None)
    after = lines[at + 1] if at is not None and at + 1 < len(lines) else ""
    check("03: 'R7 S3 구현 정정' 줄 바로 아래에 `[R7 S3 화면]` 한 줄", at is not None and "`[R7 S3 화면]`" in after, after[:80])
    check("03: 그 줄은 새 문구 목록 한 줄(1100자 이하)", 0 < len(after) <= 1100, len(after))
    check("03: 해석하지 못한 예약에 지우기 단추를 약속하지 않음(읽기 전용)", "[지우기]로 뺄 수" not in after and "ed-sched-kept-del" not in edit)
    from tests.r13.table_ko import KO, uses_key  # noqa: E402
    miss = []
    for key, d in S3_STRINGS:
        ko = KO.get(key)
        if ko is None:
            miss.append("표에 없음: " + key)
            continue
        ko_f = _norm(ko).replace("{why}", "예약 시각을 다시 확인해 주세요")
        if d not in after and _norm(d) not in _norm(after):
            miss.append("03 에 없음: " + d)
        elif ko_f not in _norm(after) and _norm(d).strip("'") not in ko_f and ko_f.strip() not in _norm(d):
            miss.append("표와 03 이 다름: " + key)
        if not uses_key(key, edit):
            miss.append("modes-edit.js 가 키를 쓰지 않음: " + key)
    check("새 화면 문구가 문구 표(한국어 열)와 03 `[R7 S3 화면]` 줄 양쪽에 있고 modes-edit.js 가 그 키를 씀", not miss, miss)
    # R13 T-B4a: 문구의 원본은 문구 표 — INVALID_KO 는 표 줄(modes.schedule_invalid)의 한국어를 가리킨다
    check("본체 상수와 같은 한도·문구(INVALID_KO·SCHEDULES_MAX·BEFORE_MAX_MIN·PARAM_MAX_BYTES·TRIGGERS_MAX)",
          rs_const(CORE / "schedule.rs", "INVALID_KO") == "crate::i18n::table::resp_modes::SCHEDULE_INVALID.ko"
          and KO.get("modes.schedule_invalid") == "예약 시각을 다시 확인해 주세요"
          and rs_const(CORE / "schedule.rs", "SCHEDULES_MAX") == "8" and rs_const(CORE / "schedule.rs", "BEFORE_MAX_MIN") == "120"
          and rs_const(CORE / "schedule.rs", "PARAM_MAX_BYTES") == "64" and rs_const(CORE / "validate.rs", "TRIGGERS_MAX") == "8"
          and "const SCHED_MAX = 8;" in edit and "const TRIGGERS_MAX = 8;" in edit and "Number(r.before) > 120" in edit and "param.length > 64" in edit,
          [rs_const(CORE / "schedule.rs", k) for k in ("INVALID_KO", "SCHEDULES_MAX", "BEFORE_MAX_MIN", "PARAM_MAX_BYTES")])
    from tests.r13.table_ko import KO as _KO  # noqa: E402
    check("기존 \"자동 적용\" 이름을 그대로 씀(새 이름 없음)", _KO.get("dash.edit.auto_label") == "자동 적용" and edit.count("field(t('auto_label')") == 1
          and "'자동 적용'을 켠 경우에만" in _KO.get("dash.edit.sched_hint", ""))
    check("모르는 트리거를 지우던 옛 재구성 줄이 없음(procs.split 으로 배열을 다시 만드는 줄)", "ed.procs.split(',').map((s) => s.trim()).filter((s) => s).forEach((p) => triggers.push" not in edit)


def find_node():
    for cand in ("node", "node.exe"):
        try:
            r = subprocess.run([cand, "--version"], capture_output=True, timeout=20)
            if r.returncode == 0:
                return cand
        except (OSError, subprocess.SubprocessError):
            continue
    return None


def run_node(node, override=None):
    cmd = [node, str(UNIT), str(REPO)] + ([str(override)] if override else [])
    r = subprocess.run(cmd, capture_output=True, timeout=300)
    return r.returncode, r.stdout.decode("utf-8", errors="replace"), r.stderr.decode("utf-8", errors="replace")


def negative_control(node):
    """화면 코드를 일부러 망가뜨린 사본에서 동작 시험이 실패하는지 본다(항상 통과하는 시험이 아님을 보인다)."""
    base = pathlib.Path(tempfile.mkdtemp(prefix="pcdeck-r7s3-neg-"))
    from tests.r2 import hygiene  # noqa: E402  R-018
    hygiene.own(base)
    try:
        src = (UI / "modes-edit.js").read_text(encoding="utf-8")
        cases = (
            ("모르는 트리거를 돌려보내는 줄(옛 버그: 조용한 삭제)", "    ed.kept.forEach((x) => triggers.push(Object.assign({}, x)));\n", ""),
            ("저장 전 예약 검사", "const badRow = scheduleProblems();", "const badRow = null;"),
            ("8줄 한도(단추 끄기)", "const full = ed.sched.length >= SCHED_MAX;", "const full = false;"),
            ("정규형 before 명시", "';before=' + Number(r.before)", "''"),
            ("요일 오름차순 정규화", "if (on) days.push(i + 1);", "if (on) days.unshift(i + 1);"),
            ("같은 예약 두 줄 검사", "if (seen.has(key)) why =", "if (false) why ="),
        )
        for name, old, new in cases:
            if src.count(old) != 1:
                check("음성 대조군 준비(%s)" % name, False, "바꿀 줄을 한 번만 찾지 못함: %d" % src.count(old))
                continue
            f = base / (re.sub(r"[^\w]+", "_", name) + ".js")
            f.write_text(src.replace(old, new), encoding="utf-8", newline="")
            code, out, err = run_node(node, f)
            check("음성 대조군: %s 을 망가뜨리면 동작 시험이 실패한다" % name, code != 0 and "FAIL " in out, (out[-200:] + err[-200:]))
    finally:
        hygiene.release(base)


def self_test(allow_no_node):
    static_checks()
    node = find_node()
    if node is None:
        check("node 가 있어야 동작 자기 시험을 돌릴 수 있음(--allow-no-node 로 건너뛰면 BLOCKED 로 남김)", allow_no_node, "node --version 실패")
        return
    code, out, err = run_node(node)
    for ln in [ln for ln in out.splitlines() if ln.startswith(("PASS ", "FAIL "))]:
        results.append({"name": ln[5:], "ok": ln.startswith("PASS "), "detail": ""})
        print(ln, flush=True)
    m = re.search(r"NODE-RESULT pass=(\d+) fail=(\d+)", out)
    check("동작 자기 시험이 끝까지 감(종료 코드 0, 결과 줄 있음)", code == 0 and m is not None and int(m.group(2)) == 0, out[-300:] + err[-300:])
    negative_control(node)


if __name__ == "__main__":
    ap = argparse.ArgumentParser(description=__doc__.splitlines()[0])
    ap.add_argument("--self-test", action="store_true")
    ap.add_argument("--allow-no-node", action="store_true")
    ap.add_argument("--exe", default=None)
    ap.add_argument("--out", default=str(TEMP / f"pcdeck-r2-ac-modes-dash-{stamp()}.json"))
    a = ap.parse_args()
    if a.self_test:
        self_test(a.allow_no_node)
        print("PASS %d / FAIL %d" % (sum(1 for r in results if r["ok"]), sum(1 for r in results if not r["ok"])))
        sys.exit(0 if all(r["ok"] for r in results) else 1)
    sys.exit(main(a.exe or str(release_exe()), a.out))
