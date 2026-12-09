"""R2c-T3b 실앱 시험 - 대시보드 "일괄 최적화" 탭(#optimize)의 DOM 과 다리 규칙.

  python -I -X utf8 tests/r2c/t3b_dash.py [--exe <pcdeck.exe>] [--out <결과.json>] [--recorder]
    준비: pcdeck 빌드(기본 target/release/pcdeck.exe, --exe 로 바꿈) + `cargo test -p pcdeck-core --no-run`
          (비보호 더미 원본 target/debug/deps/protect-*.exe)

보는 것 (모두 시험 전용 PCDECK_HOME=%TEMP%\\pcdeck-r1t6\\..., 가짜 공급원, 실제 마우스 없음 - 페이지 단추는 `dashboard eval`):
  1. 탭: `dashboard open optimize` 가 #optimize 로 열림, 탭 순서, 예전 탭에서 push(navigate)로 옮겨 감
  2. ② 목록: 미리 체크 0 / 일괄 체크 단추 없음 / 행마다 03 F-18.8 안내 / 빈 목록 문구 / 브라우저 안내(맨 아래) / 보호 프로그램은 후보에 없음
  3. 저장: 체크 -> [저장] -> heavy_list.in_list 반영, DB 에 optimize 모드 1개·항목 1개, 실행 기록 0, 작업 모드 탭에는 optimize 모드 없음
  4. 보호: 보호 이름 더미 저장 거부(03 §3.3.1 표 전체 + 이유), 사용자 보호 목록에 더하면 저장된 행이 이유와 함께 거부되고 DB 는 그대로
  5. 보호 목록 카드: 맨 위 문구, 범주별 표·행동 보호·관계 설명이 본체 응답과 같음, [보호에 더하기] 가 작업 모드 탭과 같은 흐름
  6. 실행 기록: 시험 DB 에 ①·② 기록을 넣어(코어 시험 경로 없이 SQL) 날짜·단계·커밋 전후 GB·사용 중 메모리 전후 GB·5분 뒤 값 칸 확인
  7. 실행 금지: 대시보드가 보내는 optimize.apply 는 ①·② 모두 거부, 단추 없음, 실행 기록 불변, 더미 생존
  8. 발표 모드: 이름이 ●●● 로 가려지고 새 체크 불가
  --recorder: 마이크 캡처 더미(회의·녹음 중 흉내)를 띄워 "이번에는 건너뜁니다" 이유 줄을 본다 (마이크 사용 표시가 잠깐 뜬다)
**일괄 최적화 ①·② 는 실행하지 않는다.** 더미는 창이 없는 시험 프로세스이고, 시험이 띄운 것만 표준 입력을 닫아 스스로 끝나게 한다.
"""
import argparse
import json
import math
import pathlib
import re
import sqlite3
import sys
import time

REPO = pathlib.Path(__file__).resolve().parents[2]
if str(REPO) not in sys.path:
    sys.path.insert(0, str(REPO))
from tests.r1 import winlib  # noqa: E402
from tests.r1.winlib import App  # noqa: E402
from tests.r2 import common  # noqa: E402
from tests.r2.ac55_protect import Dummies, all_procs  # noqa: E402
from tests.r2.common import TEMP, Checks, Dash, release_exe, stamp  # noqa: E402

common.setup_utf8()
C = Checks()
check = C.check

NORMAL = ["--test-harness", "--fake-data=normal", "--no-hotkeys"]
DOC = (REPO / "docs" / "plan" / "03-features.md").read_text(encoding="utf-8")
# 03 원문에서 그대로 따온 문구 - 본체가 주는 문구와 화면이 이 글자와 같아야 한다
ROW_WARNING = "닫으면 저장하지 않은 작업이 사라질 수 있습니다 — 프로그램이 물어보면 답해야 닫힙니다"
EMPTY_LIST = "닫을 앱을 먼저 고르세요"
BROWSER_NOTE = "브라우저를 닫으면 브라우저 안의 연결·확장도 끊깁니다"
PROTECTED_NOTICE = "Claude Code·터미널·Zoom·녹화 프로그램은 일괄 최적화가 건드리지 않습니다"
SKIP_MEETING = "지금 회의·녹음 중이라 이번에는 건너뜁니다"
DUMMIES = ["r2t3b-one.exe", "r2t3b-two.exe", "r2t3b-three.exe"]
RECORDER = "r2t3b-rec.exe"
GIB = 1 << 30

ROWS_JS = ("JSON.stringify({rows:Array.from(document.querySelectorAll('#opt-rows .cand-row')).map(function(r){"
           "var c=r.querySelector('input[type=checkbox]');return {exe:r.dataset.exe,skipped:r.classList.contains('skipped'),"
           "box:!!c,checked:c?c.checked:null,disabled:c?c.disabled:null,t:r.textContent.slice(0,400)};}),"
           "checkedAll:document.querySelectorAll('#panel-optimize input[type=checkbox]:checked').length,"
           "h4:Array.from(document.querySelectorAll('#opt-rows h4')).map(function(h){return h.textContent;}),"
           "buttons:Array.from(document.querySelectorAll('#panel-optimize button')).map(function(b){return b.textContent;}),"
           "hidden:document.getElementById('opt-hidden').textContent,load:document.getElementById('opt-load').textContent,"
           "emptyHidden:document.getElementById('opt-empty').hidden,empty:document.getElementById('opt-empty').textContent,"
           "browser:document.getElementById('opt-browser-note').textContent,now:document.getElementById('opt-now').textContent,"
           "status:document.getElementById('opt-save-status').textContent,saveDisabled:document.getElementById('opt-save').disabled})")


def fmt_gb(b):
    """format.js fmtGb 와 같다: 2^30, 100 GB 미만은 소수 한 자리 버림."""
    gb = max(b, 0) / GIB
    if gb < 100:
        return "%.1f" % (math.floor(gb * 10) / 10)
    return str(int(math.floor(gb)))


def date_time(ms):
    t = time.localtime(ms / 1000.0)
    return "%04d-%02d-%02d %02d:%02d" % (t.tm_year, t.tm_mon, t.tm_mday, t.tm_hour, t.tm_min)


def table_names():
    """03 §3.3.1 표의 ⓐ 이름 + F-02.2 시스템·보안 이름 (코드가 아니라 문서에서 읽는다)."""
    seg = DOC.split("#### 3.3.1", 1)[1].split("**브라우저 주의**", 1)[0]
    names = set()
    for line in seg.splitlines():
        if line.startswith("| ⓐ 이름"):
            names.update(n for n in re.findall(r"`([^`]+\.exe)`", line))
    return sorted(names)


SYSTEM = ["explorer.exe", "dwm.exe", "winlogon.exe", "csrss.exe", "services.exe", "lsass.exe", "pcdeck.exe",
          "MsMpEng.exe", "NisSrv.exe", "MpDefenderCoreService.exe", "SecurityHealthService.exe", "SecurityHealthSystray.exe"]


def db(app):
    return sqlite3.connect("file:%s?mode=ro" % (app.home / "pcdeck.db").as_posix(), uri=True)


def db_rows(app, sql, args=()):
    con = db(app)
    try:
        return con.execute(sql, args).fetchall()
    finally:
        con.close()


def counts(app):
    """(optimize 모드 수, 그 모드의 항목 이름들, 전체 실행 기록 수, trim 동작 행 수)"""
    p = db_rows(app, "select count(*) from mode_presets where kind='optimize'")[0][0]
    items = [r[0] for r in db_rows(app, "select i.exe_name from mode_preset_items i join mode_presets p on p.id=i.preset_id "
                                        "where p.kind='optimize' order by i.seq")]
    runs = db_rows(app, "select count(*) from mode_runs")[0][0]
    trim = db_rows(app, "select count(*) from mode_run_actions where action_type='trim_working_set'")[0][0]
    return p, items, runs, trim


def main(exe, out, recorder):
    report = {}
    app = None
    dummies = None
    try:
        before = all_procs()
        names_all = DUMMIES + ([RECORDER] if recorder else [])
        left = [n for n in names_all if n.lower() in before]
        if not check("사전: 이전 시험 더미가 남아 있지 않음", not left, left):
            return 2
        report["user_idle_s_at_start"] = round(winlib.user_idle_seconds())

        app = App(exe, "r2c-t3b-dash", NORMAL).start()
        dash = Dash(app)
        report["home"] = str(app.home)
        check("시험 홈이 %TEMP% 아래", common.under_temp(app.home), app.home)

        # ---- 1. 탭 열기 ----
        app.command("dashboard open optimize", settle=0.5)
        check("대시보드 열림", app.wait_event("dashboard-open generation", timeout=20) is not None)
        check("페이지 로드", app.wait_event("dashboard-page-loaded", timeout=20) is not None)
        ok, _ = dash.wait_js("document.getElementById('panel-optimize').hidden", False, timeout=20)
        sel = dash.ev("document.getElementById('tab-optimize').getAttribute('aria-selected')+'|'+document.getElementById('panel-modes').hidden")
        check("#optimize 로 열리고 그 탭이 선택됨", ok and sel == "true|true", sel)
        # R13: 탭 글자는 문구 키(data-t)라 언어마다 다르다 — 순서는 data-tab 으로(R9 Windows 설정 · R12 도구 탭이 사이에 있다)
        tabs = dash.ev("JSON.stringify(Array.from(document.querySelectorAll('nav.tabs button')).map(function(b){return b.dataset.tab;}))")
        check("탭 순서 = 홈·작업 모드·일괄 최적화·Windows 설정·도구·저장공간·내 기기·설정·진단(data-tab)",
              tabs == ["home", "modes", "optimize", "winset", "tools", "storage", "devices", "settings", "diagnostics"], tabs)
        dash.ev("PC.main.show('home');1")
        app.command("dashboard open optimize", settle=0.5)  # 이미 열려 있음 -> navigate 푸시
        ok, _ = dash.wait_js("document.getElementById('panel-optimize').hidden", False, timeout=10)
        check("열려 있는 대시보드에서 navigate 푸시로 일괄 최적화 탭으로 옮겨 감", ok)
        ok, _ = dash.wait_js("document.getElementById('opt-load').textContent", "", timeout=40)
        check("목록을 불러옴(불러오는 중 문구가 사라짐)", ok, dash.ev("document.getElementById('opt-load').textContent"))

        # ---- 2-a. 더미를 띄우기 전: 빈 목록 문구, 미리 체크 0 ----
        hl = dash.call("optimize.heavy_list", timeout=40)
        check("optimize.heavy_list 응답", "ok" in hl, hl)
        h0 = hl.get("ok", {})
        report["heavy_list_sample"] = {k: h0.get(k) for k in ("preset_id", "row_warning_ko", "browser_note_ko", "empty_ko")}
        check("본체 문구 = 03 원문 (행 안내·브라우저 안내·빈 목록)",
              (h0.get("row_warning_ko"), h0.get("browser_note_ko"), h0.get("empty_ko")) == (ROW_WARNING, BROWSER_NOTE, EMPTY_LIST),
              report["heavy_list_sample"])
        check("03 문서에 그 문구가 있음", all(p in DOC for p in (ROW_WARNING, EMPTY_LIST, BROWSER_NOTE, PROTECTED_NOTICE)))
        d = dash.ev(ROWS_JS)
        report["tab_initial"] = {k: d[k] for k in ("h4", "hidden", "empty", "browser", "now", "buttons")}
        check("빈 목록: '닫을 앱을 먼저 고르세요' 가 보임", d["emptyHidden"] is False and d["empty"] == EMPTY_LIST, d["empty"])
        check("AC-58 미리 체크된 체크 상자 0 (탭 전체)", d["checkedAll"] == 0 and all(r["checked"] is False for r in d["rows"] if r["box"]), d["checkedAll"])
        pickable = [r for r in d["rows"] if r["box"]]
        check("후보 행이 있음", len(pickable) >= 3, len(pickable))
        bad = [b for b in d["buttons"] if re.search(r"전체|모두|\ball\b", b, re.I)]
        check("일괄 체크 단추 없음", not bad, d["buttons"])
        bad = [b for b in d["buttons"] if re.search(r"적용|되돌리|지금 실행|^실행$|최적화 실행", b)]
        check("대시보드에 실행·되돌리기 단추 없음", not bad, d["buttons"])
        check("모든 선택 행에 03 F-18.8 안내 문구", all(ROW_WARNING in r["t"] for r in pickable), [r["exe"] for r in pickable if ROW_WARNING not in r["t"]])
        check("화면 아래 브라우저 안내 = 본체 문구", d["browser"] == BROWSER_NOTE, d["browser"])
        pos = dash.ev("(document.getElementById('opt-rows').compareDocumentPosition(document.getElementById('opt-browser-note'))&4)!==0")
        check("브라우저 안내가 목록 아래에 있음", pos is True, pos)
        brow = [r for r in pickable if re.match(r"(chrome|msedge|firefox|whale|brave)\.exe$", r["exe"], re.I)]
        check("브라우저 행에는 연결·확장 안내가 붙음 (실행 중이면)", all(BROWSER_NOTE in r["t"] for r in brow), len(brow))
        prot = {n.lower() for n in table_names() + SYSTEM}
        leaked = sorted({r["exe"] for r in d["rows"] if r["exe"].lower() in prot and r["box"]})
        check("보호 목록 프로그램이 선택 가능한 행으로 없음", not leaked, leaked)
        check("보호 목록으로 뺀 개수 표시", "보호 목록에 있어 후보에서 뺀 프로그램" in d["hidden"], d["hidden"])
        check("지금 상태 줄(커밋 차지·사용 중 메모리)", "지금 커밋 차지" in d["now"] and "사용 중 메모리" in d["now"], d["now"])
        pv0 = dash.call("optimize.preview", {"step": "close"}, timeout=40)
        mem = pv0.get("ok", {}).get("memory", {})
        total = mem.get("total_phys_bytes")
        check("미리보기(읽기)가 전체 메모리를 줌", isinstance(total, int) and total > 0, pv0)
        check("빈 목록 미리보기: empty + 토큰 없음", pv0.get("ok", {}).get("empty") is True and pv0["ok"].get("preview_token") is None, pv0)
        check("보호 이름 후보의 기본 상태: DB 에 optimize 모드 1·항목 0·실행 0", counts(app) == (1, [], 0, 0), counts(app))

        # ---- 더미 띄우기 (후보 상위 50 에 들도록 커밋 자리를 채운다) ----
        pre = h0.get("candidates", [])
        branches = [[(n, "idle")] for n in DUMMIES]
        if recorder:
            branches.append([(RECORDER, "capture")])
        rank = max(0, 50 - len(branches) - 3)
        base_mib = (pre[rank]["commit_bytes"] >> 20) if len(pre) > rank else 1
        ballast = min(max(base_mib + 2, 8), 400)
        report["ballast_mib_per_dummy"] = ballast
        print("  자리 채우기: 더미마다 커밋 %d MiB (작업 집합은 늘지 않음)" % ballast, flush=True)
        dummies = Dummies(stamp(), branches, ballast)
        ready = dummies.wait_ready(60)
        check("더미 %d개 준비" % len(branches), ready, "%d/%d" % (len(dummies.ready), dummies.expected))
        if not ready:
            return 2
        mine = {r["pid"] for r in dummies.ready}
        rec = next((r for r in dummies.ready if r["name"] == RECORDER), None)
        report["recorder_status"] = rec["status"] if rec else None
        time.sleep(2.0)
        dash.ev("document.getElementById('opt-reload').click();1")
        ok, _ = dash.wait_js("document.querySelectorAll('#opt-rows .cand-row[data-exe=\"r2t3b-one.exe\"]').length", 1, timeout=60)
        check("[다시 읽기] 뒤 더미가 목록에 나타남", ok)
        d = dash.ev(ROWS_JS)
        one = next((r for r in d["rows"] if r["exe"] == "r2t3b-one.exe"), None)
        check("더미 행: 체크 상자 있음·체크 안 됨 + 안내 문구", one is not None and one["box"] and one["checked"] is False and ROW_WARNING in one["t"], one)
        check("더미를 띄운 뒤에도 체크 0", d["checkedAll"] == 0, d["checkedAll"])

        if recorder and rec and rec["status"] == "capturing":
            hl = dash.call("optimize.heavy_list", timeout=40)
            rc = next((c for c in hl["ok"]["candidates"] if c["exe_name"] == RECORDER), None)
            check("본체: 녹음 더미는 audio_capture 보호 + 이유 문구", rc is not None and rc["protected"] == "protected_audio_capture" and rc["protected_ko"] == SKIP_MEETING, rc)
            skipped = next((r for r in d["rows"] if r["exe"] == RECORDER), None)
            check("화면: '이번에는 건너뜁니다' 이유 줄 (체크 상자 없음)", skipped is not None and skipped["skipped"] and not skipped["box"] and SKIP_MEETING in skipped["t"], skipped)
            check("녹음 더미를 선택 가능한 행으로 내지 않음", not any(r["exe"] == RECORDER and r["box"] for r in d["rows"]))
        elif recorder:
            print("SKIP 녹음 더미가 캡처 스트림을 열지 못함: %s" % (rec and rec["status"]), flush=True)

        # ---- 3. 체크 -> 저장 ----
        dash.ev("document.querySelector('#opt-rows .cand-row[data-exe=\"r2t3b-one.exe\"] .cand-check').click();1")
        d = dash.ev(ROWS_JS)
        check("하나만 체크됨 (저장 전)", d["checkedAll"] == 1, d["checkedAll"])
        dash.ev("document.getElementById('opt-save').click();1")
        ok, _ = dash.wait_js("document.getElementById('opt-save-status').textContent.indexOf('저장했습니다')>=0", True, timeout=60)
        d = dash.ev(ROWS_JS)
        check("[저장] -> '저장했습니다' 안내", ok and "닫을 프로그램 1개" in d["status"], d["status"])
        hl = dash.call("optimize.heavy_list", timeout=40)["ok"]
        in_list = sorted(c["exe_name"] for c in hl["candidates"] if c["in_list"])
        check("heavy_list.in_list 에 저장한 것만 반영", in_list == ["r2t3b-one.exe"], in_list)
        check("저장한 뒤에도 checked 필드는 전부 false (미리 체크 아님)", all(c["checked"] is False for c in hl["candidates"]))
        ok, _ = dash.wait_js("document.querySelectorAll('#panel-optimize input[type=checkbox]:checked').length", 1, timeout=30)
        d = dash.ev(ROWS_JS)
        one = next((r for r in d["rows"] if r["exe"] == "r2t3b-one.exe"), None)
        check("다시 읽은 화면: 저장한 행만 체크됨", ok and one is not None and one["checked"] is True, d["checkedAll"])
        check("목록이 비지 않았으니 빈 목록 문구는 숨김", d["emptyHidden"] is True, d["empty"])
        check("지금 상태 줄에 저장한 목록의 예상 확보 커밋", "예상 확보 커밋" in d["now"], d["now"])
        c = counts(app)
        report["db_after_save"] = c
        check("DB: optimize 모드 1개·항목 [r2t3b-one.exe]·실행 기록 0·trim 동작 0", c == (1, ["r2t3b-one.exe"], 0, 0), c)
        # 작업 모드 탭 목록에는 optimize 모드가 나오지 않는다
        dash.ev("PC.main.show('modes');1")
        ok, _ = dash.wait_js("document.querySelectorAll('#modes-list .mode-row').length", 3, timeout=30)
        kinds = dash.ev("JSON.stringify(Array.from(document.querySelectorAll('#modes-list .mode-row')).map(function(r){return r.dataset.kind;}))")
        check("작업 모드 탭 목록: 내장 3줄뿐, optimize 모드 없음", ok and "optimize" not in kinds, kinds)
        dash.ev("PC.main.show('optimize');1")
        # 저장은 막대·패널 쪽에도 알린다 (links::modes_changed_elsewhere) - 앱이 죽지 않고 모드 덤프에 응답
        n = len(app.events_lines())
        app.command("mode dump", settle=0.4)
        check("저장 뒤 막대·패널 쪽 모드 상태 읽기가 정상", app.wait_event("dump modes ", timeout=8, since=n) is not None)

        # ---- 4. 보호 이름 저장 거부 (본체) ----
        prot_names = table_names() + SYSTEM
        refused, leaked_ok = [], []
        for nm in prot_names:
            r = dash.call("optimize.heavy_save", {"items": [{"exe_name": "r2t3b-one.exe"}, {"exe_name": nm}]}, timeout=40)
            e = r.get("err", {})
            if e.get("code") == "INVALID_REQUEST" and nm.lower() in e.get("message_ko", "").lower():
                refused.append(nm)
            else:
                leaked_ok.append((nm, r))
        report["protected_names_checked"] = len(prot_names)
        check("보호 이름 %d개 전부 저장 거부(이유에 이름 포함)" % len(prot_names), not leaked_ok, leaked_ok[:3])
        check("거부 뒤 DB 그대로 (모드 1·항목 [r2t3b-one.exe])", counts(app)[:2] == (1, ["r2t3b-one.exe"]), counts(app))
        r = dash.call("optimize.heavy_save", {"items": [{"exe_name": "x.exe", "item_type": "throttle_app"}]})
        check("닫기가 아닌 항목 종류 거부", r.get("err", {}).get("code") == "INVALID_REQUEST", r)

        # ---- 4-b. 사용자 보호 목록에 더하기 (작업 모드 탭과 같은 흐름) -> 저장된 행이 이유와 함께 거부됨 ----
        dash.ev("document.getElementById('opt-prot-name').value='r2t3b-one';document.getElementById('opt-prot-add').click();1")
        ok, _ = dash.wait_js("document.getElementById('opt-prot-status').textContent.indexOf('저장했습니다')>=0", True, timeout=20)
        st = dash.ev("document.getElementById('opt-prot-status').textContent+'|'+document.getElementById('opt-prot-extra').textContent")
        check("[보호에 더하기] r2t3b-one -> r2t3b-one.exe 저장 + 적용됨", ok and "적용됨" in str(st) and "r2t3b-one.exe" in str(st), st)
        ok, _ = dash.wait_js("document.querySelector('#opt-rows .cand-row[data-exe=\"r2t3b-one.exe\"] .warn-line.strong')!==null", True, timeout=60)
        hl = dash.call("optimize.heavy_list", timeout=40)["ok"]
        rc = next((c for c in hl["candidates"] if c["exe_name"] == "r2t3b-one.exe"), None)
        check("본체: 저장돼 있던 행이 사용자 보호로 표시됨", rc is not None and rc["protected"] == "protected_user_name" and rc["in_list"] is True, rc)
        d = dash.ev(ROWS_JS)
        one = next((r for r in d["rows"] if r["exe"] == "r2t3b-one.exe"), None)
        check("화면: 그 행에 본체의 이유 문구(protected_ko)", ok and one is not None and rc is not None and rc["protected_ko"] in one["t"], one)
        dash.ev("document.getElementById('opt-save').click();1")
        ok, _ = dash.wait_js("document.getElementById('opt-save-status').textContent.indexOf('저장하지 못했습니다')>=0", True, timeout=60)
        d = dash.ev(ROWS_JS)
        one = next((r for r in d["rows"] if r["exe"] == "r2t3b-one.exe"), None)
        check("[저장] -> 거부 이유 표시, 그 행 체크 해제", ok and "r2t3b-one.exe" in d["status"] and "저장된 것은 없습니다" in d["status"] and one["checked"] is False, d["status"])
        check("거부된 저장은 DB 를 바꾸지 않음 (항목 그대로)", counts(app)[:2] == (1, ["r2t3b-one.exe"]), counts(app))
        # 보호 목록 카드의 사용자 항목 = 본체 응답
        pl = dash.call("optimize.protected_list")["ok"]
        dom_user = dash.ev("JSON.stringify(Array.from(document.querySelectorAll('#opt-prot-extra li span')).map(function(s){return s.textContent;}))")
        check("보호 카드의 '내가 더한 항목' = 본체의 user 목록", dom_user == pl["user"] == ["r2t3b-one.exe"], (dom_user, pl["user"]))
        # 체크를 푼 채 저장 -> 빈 목록 저장, 빈 목록 문구
        dash.ev("document.getElementById('opt-save').click();1")
        ok, _ = dash.wait_js("document.getElementById('opt-save-status').textContent.indexOf('저장했습니다')>=0", True, timeout=60)
        check("체크를 푼 채 저장하면 목록이 비고 빈 목록 문구가 다시 보임", ok and counts(app)[1] == []
              and dash.ev("document.getElementById('opt-empty').textContent") == EMPTY_LIST, counts(app))
        # 빼기 (같은 흐름)
        dash.ev("document.querySelector('#opt-prot-extra button').click();1")
        ok, _ = dash.wait_js("document.getElementById('opt-prot-extra').textContent.indexOf('r2t3b-one')<0", True, timeout=20)
        check("[빼기] 로 사용자 보호 항목 제거", ok)
        ok, _ = dash.wait_js("document.querySelectorAll('#opt-rows .cand-row[data-exe=\"r2t3b-one.exe\"] .cand-check').length", 1, timeout=60)
        check("제거 뒤 후보 목록이 다시 읽혀 r2t3b-one 이 선택 가능", ok)
        # 작업 모드 탭의 보호 카드도 같은 목록을 본다 (공유 흐름)
        dash.ev("PC.main.show('modes');1")
        dash.wait_js("document.getElementById('prot-extra').textContent.indexOf('r2t3b-one')<0", True, timeout=20)
        dash.ev("PC.main.show('optimize');1")

        # ---- 5. 보호 목록 카드 ----
        dash.ev("document.getElementById('opt-reload').click();1")
        dash.wait_js("document.querySelectorAll('#opt-prot-builtin li').length>0", True, timeout=40)
        pl = dash.call("optimize.protected_list")["ok"]
        card = dash.ev("JSON.stringify({notice:document.getElementById('opt-prot-notice').textContent,"
                       "first:document.querySelector('#h-opt-prot').nextElementSibling.id,"
                       "cats:Array.from(document.querySelectorAll('#opt-prot-builtin li')).map(function(l){return l.textContent;}),"
                       "beh:Array.from(document.querySelectorAll('#opt-prot-behavior li')).map(function(l){return l.textContent;}),"
                       "rel:document.getElementById('opt-prot-relation').textContent,sys:document.getElementById('opt-prot-system').textContent,"
                       "add:document.getElementById('opt-prot-add').textContent})")
        report["protect_card"] = {"cats": card["cats"], "n_beh": len(card["beh"])}
        check("보호 카드 맨 위 문구 = 03 원문", card["notice"] == PROTECTED_NOTICE == pl["notice_ko"] and card["first"] == "opt-prot-notice", card["notice"])
        check("범주 %d개 = 본체 응답" % len(pl["builtin"]), len(card["cats"]) == len(pl["builtin"]) == 5
              and all(b["category_ko"] in t for b, t in zip(pl["builtin"], card["cats"])), card["cats"])
        text_all = " ".join(card["cats"])
        missing = [n for n in table_names() if n not in text_all]
        check("03 §3.3.1 표의 이름이 범주별 목록에 모두 있음", not missing, missing)
        check("행동 보호 줄 = 본체 응답", card["beh"] == pl["behavior_ko"] and len(card["beh"]) >= 3, card["beh"])
        check("관계 설명 = 본체 응답", card["rel"] == pl["relation_ko"] and "띄운" in card["rel"], card["rel"])
        check("Windows 핵심·보안 이름이 모두 있음", all(n in card["sys"] for n in SYSTEM if n != "pcdeck.exe"), card["sys"])
        check("[보호에 더하기] 단추", card["add"] == "보호에 더하기", card["add"])

        # ---- 6. 실행 기록 (시험 DB 에 ①·② 기록을 넣는다 - 실제 실행 아님) ----
        preset_id = hl["preset_id"]
        now = int(time.time() * 1000)
        a_b, a_a, a_r = int(total * 0.30), int(total * 0.50), int(total * 0.44)
        seed = [
            # (state, started_ago_s, commit_before, commit_after, avail_before, avail_after, recheck, action)
            ("completed", 3600, 20 * GIB, 19 * GIB + GIB // 2, a_b, a_a, a_r, "trim_working_set"),
            ("completed", 7200, 21 * GIB, 21 * GIB, a_b, a_a, None, "trim_working_set"),
            ("completed", 20, 18 * GIB, 18 * GIB, a_b, a_a, None, "trim_working_set"),
            ("active", 1800, 22 * GIB, 20 * GIB, a_b, a_a, None, "close_app"),
            ("reverted", 5400, 23 * GIB, 21 * GIB, a_b, a_a, None, "close_app"),
        ]
        con = sqlite3.connect((app.home / "pcdeck.db").as_posix(), timeout=15)
        ids = []
        try:
            for st_, ago, cb, ca, ab, aa, rc_, act in seed:
                started = now - ago * 1000
                cur = con.execute(
                    "insert into mode_runs(preset_id,preset_name,trigger_source,auto_applied,state,started_at_ms,applied_at_ms,"
                    "commit_before_bytes,commit_after_bytes,avail_phys_before_bytes,avail_phys_after_bytes,avail_phys_recheck_bytes,"
                    "refused_count,failed_count) values(?,?,?,?,?,?,?,?,?,?,?,?,0,0)",
                    (preset_id, "일괄 최적화", "manual", 0, st_, started, started + 12000, cb, ca, ab, aa, rc_))
                rid = cur.lastrowid
                ids.append(rid)
                con.execute("insert into mode_run_actions(run_id,seq,action_type,target,before_state_json,status,executed_at_ms) "
                            "values(?,?,?,?,?,?,?)", (rid, 1, act, "r2t3b-seed.exe", "{}", "done", started + 1000))
            con.commit()
        finally:
            con.close()
        report["seeded_run_ids"] = ids
        dash.ev("PC.optimize.refresh();1")
        rr = dash.call("optimize.runs", {"limit": 20})["ok"]["runs"]
        check("optimize.runs: ①×3 ②×2 (새것부터)", [r["step"] for r in rr] == ["close", "close", "trim", "trim", "trim"], [r["step"] for r in rr])
        ok, _ = dash.wait_js("document.querySelectorAll('#opt-runs-body tr[data-run]').length", 5, timeout=30)
        rows = dash.ev("JSON.stringify(Array.from(document.querySelectorAll('#opt-runs-body tr[data-run]')).map(function(tr){"
                       "return {run:tr.dataset.run,step:tr.dataset.step,cells:Array.from(tr.children).map(function(c){return c.textContent;})};}))")
        report["runs_table"] = rows
        check("기록 표 5줄, 본체 순서와 같음", ok and [r["run"] for r in rows] == [str(r["run_id"]) for r in rr], rows)
        by_run = {int(r["run"]): r["cells"] for r in rows}
        total_ = total

        def expect(r):
            inb, ina = total_ - r["avail_phys_before_bytes"], total_ - r["avail_phys_after_bytes"]
            return {"date": date_time(r["started_at_ms"]),
                    "commit": "%s → %s GB" % (fmt_gb(r["commit_before_bytes"]), fmt_gb(r["commit_after_bytes"])),
                    "inuse": "%s → %s GB" % (fmt_gb(inb), fmt_gb(ina))}
        ok_all = True
        for r in rr:
            ex, cells = expect(r), by_run.get(r["run_id"])
            good = cells is not None and cells[0] == ex["date"] and cells[3] == ex["commit"] and cells[4] == ex["inuse"]
            ok_all = ok_all and good
            if not good:
                print("  불일치 run", r["run_id"], ex, cells, flush=True)
        check("날짜·커밋 차지 전→후 GB·사용 중 메모리 전→후 GB 가 계산값(2^30, 소수 1자리)과 같음", ok_all)
        steps = {int(r["run"]): r["cells"][1] for r in rows}
        check("단계 칸: ① / ② 구분", all(steps[r["run_id"]].startswith("① " if r["step"] == "trim" else "② ") for r in rr), steps)
        r_have = next(r for r in rr if r["step"] == "trim" and r["avail_phys_recheck_bytes"] is not None)
        cell = by_run[r_have["run_id"]][5]
        grown = r_have["avail_phys_after_bytes"] - r_have["avail_phys_recheck_bytes"]
        want = "사용 중 %s GB · 다시 늘어난 양 %s GB" % (fmt_gb(total - r_have["avail_phys_recheck_bytes"]), fmt_gb(max(grown, 0)))
        check("① 5분 뒤 값이 있으면 사용 중 메모리와 다시 늘어난 양", cell == want, (cell, want))
        old = next(r for r in rr if r["step"] == "trim" and r["avail_phys_recheck_bytes"] is None and now - r["started_at_ms"] > 3600 * 1000 + 1)
        check("5분 뒤 값이 없고 오래됐으면 '5분 뒤 값 없음(그 전에 종료)'", by_run[old["run_id"]][5] == "5분 뒤 값 없음(그 전에 종료)", by_run[old["run_id"]][5])
        fresh = next(r for r in rr if r["step"] == "trim" and r["avail_phys_recheck_bytes"] is None and now - r["started_at_ms"] < 60 * 1000)
        check("방금 끝난 ① 은 '5분 뒤 값을 기다리는 중'", by_run[fresh["run_id"]][5] == "5분 뒤 값을 기다리는 중", by_run[fresh["run_id"]][5])
        check("② 의 5분 뒤 칸은 '—'", all(by_run[r["run_id"]][5] == "—" for r in rr if r["step"] == "close"))
        check("요약 칸 = 본체 text_ko (되돌렸으면 '되돌림: …')",
              all(by_run[r["run_id"]][6] == (("되돌림: " + r["revert"]["text_ko"]) if r["revert"] else r["apply"]["text_ko"]) for r in rr),
              [by_run[r["run_id"]][6] for r in rr])
        n_btn = dash.ev("document.querySelectorAll('#opt-runs-body button').length")
        check("기록 표에 단추 없음 (되돌리기는 패널)", n_btn == 0, n_btn)

        # ---- 7. 실행 금지 ----
        c0 = counts(app)
        runs_before = db_rows(app, "select count(*) from mode_runs")[0][0]
        denied = []
        for step, extra in (("trim", {}), ("close", {}), ("trim", {"preview_token": "ot1"}), ("trim", {"preview_token": "ot1", "confirm_meeting": True}),
                            ("close", {"preview_token": "ot1"})):
            r = dash.call("optimize.apply", dict({"step": step}, **extra))
            e = r.get("err", {})
            denied.append(e.get("code") == "LOCAL_REFUSED" and "패널" in e.get("message_ko", ""))
        check("대시보드의 optimize.apply 는 ①·② 모두(토큰 유무 불문) LOCAL_REFUSED", all(denied) and len(denied) == 5, denied)
        r = dash.call("optimize.apply", {"step": "trim", "trigger": "auto"})
        check("trigger 인자는 해석 단계에서 INVALID_REQUEST (자동 경로 없음)", r.get("err", {}).get("code") == "INVALID_REQUEST", r)
        time.sleep(1.5)
        check("거부 뒤 실행 기록·trim 동작 행·DB 그대로", db_rows(app, "select count(*) from mode_runs")[0][0] == runs_before
              and counts(app) == c0, (counts(app), c0))
        live = all_procs()
        check("더미 전부 생존 (아무것도 닫거나 줄이지 않음)", all(any(p in mine for p in live.get(n.lower(), [])) for n in names_all if n != RECORDER or (rec and rec['status'] == 'capturing')), names_all)
        for step in ("trim", "close"):
            pv = dash.call("optimize.preview", {"step": step}, timeout=40)
            check("optimize.preview(%s) 읽기 허용·기록 불변" % step, "ok" in pv and db_rows(app, "select count(*) from mode_runs")[0][0] == runs_before, pv.get("err"))

        # ---- 8. 발표 모드 ----
        res = dash.call("config.set", {"key": "presentation_mode", "value": "on"})
        check("발표 모드 켜기", "ok" in res, res)
        time.sleep(2.0)
        dash.ev("PC.optimize.refresh();1")
        ok, _ = dash.wait_js("document.getElementById('opt-presentation').hidden", False, timeout=30)
        d = dash.ev(ROWS_JS)
        names_on = dash.ev("JSON.stringify(Array.from(document.querySelectorAll('#opt-rows .cand-name')).map(function(n){return n.textContent;}))")
        check("발표 모드: 안내 줄이 보이고 프로그램 이름이 모두 ●●●", ok and names_on and all(n == "●●●" for n in names_on), names_on[:3])
        check("발표 모드: 체크 안 된 상자는 잠김(이름을 못 보므로)", all(r["disabled"] is True for r in d["rows"] if r["box"] and not r["checked"]))
        dash.call("config.set", {"key": "presentation_mode", "value": "off"})
        time.sleep(2.0)

        ev_text = app.events_text()
        check("events.log 에 다리 오류·차단 없음", "dashboard-reply-failed" not in ev_text and "dashboard-request-blocked" not in ev_text)
        app.command("dashboard close", settle=1.0)
    finally:
        if dummies is not None:
            left = dummies.stop()
            check("더미 정리: 남은 더미 0 (표준 입력을 닫아 스스로 종료)", not left, left)
            dummies.cleanup()  # R-018: 더미가 모두 끝난 뒤 더미 실행 파일 폴더 정리(남아 있으면 경고만)
        if app is not None:
            try:
                code = app.quit()
            except Exception as e:  # noqa: BLE001
                code = "quit-error: %s" % e
            report["exit"] = code
            check("pcdeck 정상 종료 (종료 코드 0)", code == 0, code)
            app.cleanup()  # R-018: pcdeck 가 끝난 뒤 이 실행이 만든 시험 홈을 정리(도는 중이면 경고만)
    report["results"] = C.results
    p, f = C.summary()
    report["pass"], report["fail"] = p, f
    pathlib.Path(out).write_text(json.dumps(report, ensure_ascii=False, indent=1), encoding="utf-8")
    print("PASS %d / FAIL %d  (결과 %s)" % (p, f, out))
    return 0 if f == 0 else 1


if __name__ == "__main__":
    ap = argparse.ArgumentParser(description=__doc__.splitlines()[0])
    ap.add_argument("--exe", default=str(release_exe()))
    ap.add_argument("--out", default=str(TEMP / f"pcdeck-r2c-t3b-dash-{stamp()}.json"))
    ap.add_argument("--recorder", action="store_true", help="마이크 캡처 더미로 '회의·녹음 중 건너뜀' 줄을 본다")
    a = ap.parse_args()
    sys.exit(main(a.exe, a.out, a.recorder))
