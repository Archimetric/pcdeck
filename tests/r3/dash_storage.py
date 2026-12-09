"""R3-T5 대시보드 "저장공간" 탭 시험 - 두 가지 방식.

  python -I -X utf8 tests/r3/dash_storage.py --self-test [--allow-no-node]
      브리지 없이 도는 자기 시험(앱·DB·파일 무접촉). T4(명령·브리지)가 커밋되기 전에도 돈다.
      ① 정적: 금지 표현(assets.rs 와 같은 목록) · 인코딩 · 인라인 코드 없음 · index.html 이 모든 파일을 참조 · JS 가 쓰는 DOM id 가 index.html 에 있음 ·
         오버레이 구조(고정 위치 덮개 없음, 대화상자는 닫으면 제거) · JS 가 보내는 명령 이름 ⊆ MASTERPLAN D-10 표(18개 전부 사용) ·
         고정 문구 = 03 원문 · 코드값 사전(분류·처분 결과·사유·원장 상태·메모) = 본체(core) 열거와 같은 집합
      ② 동작: node 로 진짜 JS 를 작은 DOM 흉내 위에서 돌리고 명령은 가짜 브리지가 답한다(dash_storage_unit.js) - 미리 체크 규칙 · 대화상자 제거 ·
         흐름 전체. node 가 없으면 실패(--allow-no-node 면 건너뜀 표시)

  python -I -X utf8 tests/r3/dash_storage.py [--exe <pcdeck.exe>] [--out <결과.json>] [--app-arg X ...]
      진짜 앱 시험(T4 커밋 뒤 CTO 가 돌린다): `dashboard open storage`, 탭 순서, 클라우드 카드 유무 = cloud.roots, 보관함 목록 = quarantine.list,
      시험 트리(%TEMP%\\pcdeck-r3\\<실행ID>\\) 폴더 스캔(A: 화면 경로 = 경로 입력칸 + [이 폴더 스캔] 클릭) -> 분류 표 · 미리 체크 = 본체 recommended ->
      미리보기 -> 대화상자 열고 닫기 -> DOM 에 남지 않음 -> (B: 다리로 직접 시작한 스캔을 화면이 따라잡음) -> 오버레이 점검(elementsFromPoint). **실행(정리)은 하지 않는다** - 파일을 바꾸는 시험은 T7(IF-09 진입점)이 한다.
      시험 모드의 저장소 루트 주입 인자는 T4 가 정한다 -> --app-arg 로 그대로 넘긴다(주입 없이는 storage.scan 이 거부될 수 있고, 그러면 그 구간은 SKIP 으로 표시).
"""
import argparse
import json
import os
import pathlib
import re
import subprocess
import sys
import time

REPO = pathlib.Path(__file__).resolve().parents[2]
UI = REPO / "ui" / "dashboard"
HERE = pathlib.Path(__file__).resolve().parent
CORE = REPO / "crates" / "pcdeck-core" / "src"

NEW_JS = [
    "storage-text.js", "storage-model.js", "storage-dialog.js", "storage-scan.js", "storage-items.js", "storage-tools.js", "storage-root.js",
    "storage-preview.js", "storage-result.js", "quarantine.js", "quarantine-purge.js", "cloud.js", "storage.js",
]
# crates/pcdeck/src/dashboard/assets.rs 의 BANNED 와 같다(+ 미리 체크·일괄 체크 문구 목록)
BANNED = ["http://", "https://", "fetch(", "XMLHttpRequest", "WebSocket", "EventSource", "sendBeacon", "importScripts", "eval(",
          "new Function", "document.write", "innerHTML", "outerHTML", "insertAdjacentHTML", "@import", "url(", "<iframe", "<form",
          "<img", "<link rel=\"preload", "javascript:"]
NO_PRECHECK = ["checked: true", ".checked = true", "모두 체크", "전체 체크", "전체 선택", "모두 선택", "select-all", "check-all"]
# 미리 체크 금지의 예외(R9 F-24.6 — 03 §2.3 "위험 경고 창"): 위험 경고 창은 사용자가 **이미 고른** 위험 항목만 다시 보여 주는 확인 창이라 항목 체크 상자가
# 기본 켜짐이고(저장공간·도구 탭에서는 spec.locked 로 잠김), 처음 초점은 [취소]. 스캔 결과를 미리 체크하는 화면이 아니다. 이 파일 하나, 이 문구 하나만 허용.
NO_PRECHECK_EXCEPT = {"winset-warn.js": {"checked: true"}}
# R12-T6 이 더한 본체 명령 — D-10 표(R3 확정, 18개)는 그대로 두고 R12 가 늘린 명령을 따로 적는다(SPEC-R12 IF-09 storage.confirm_risk).
R12_COMMANDS = {"storage.confirm_risk"}
# JS 가 런타임에 만드는 id (index.html 에 없어도 된다)
DYNAMIC_ID = re.compile(r"^(stor-dlg-title-|stor-it-|stor-root-|stor-purge-text|stor-purge-help|stor-confirm-sum|stor-purge-sum|"
                        r"stor-preview-table|stor-exec-sum|cloud-card|h-cloud|cloud-actions|cloud-path-)")
NEEDS_NODE_MSG = "node 가 없어 동작 자기 시험을 못 돌렸습니다"


class Checks:
    def __init__(self):
        self.results = []

    def check(self, name, ok, detail=""):
        self.results.append({"name": name, "ok": bool(ok), "detail": str(detail)[:800]})
        print(("PASS " if ok else "FAIL ") + name + ((" :: " + str(detail)[:400]) if detail and not ok else ""), flush=True)
        return bool(ok)

    def summary(self):
        p = sum(1 for r in self.results if r["ok"])
        return p, len(self.results) - p


def read(p):
    return pathlib.Path(p).read_text(encoding="utf-8")


def find_node():
    for cand in ("node", "node.exe"):
        try:
            r = subprocess.run([cand, "--version"], capture_output=True, timeout=20)
            if r.returncode == 0:
                return cand
        except (OSError, subprocess.SubprocessError):
            continue
    return None


def run_node(node, *args):
    r = subprocess.run([node, str(HERE / "dash_storage_unit.js"), str(REPO), *args], capture_output=True, timeout=300)
    return r.returncode, r.stdout.decode("utf-8", errors="replace"), r.stderr.decode("utf-8", errors="replace")


# ---------------- 정적 검사 ----------------

def rust_values(text, block):
    """db_enum! { /// … Name { A => "a", ... } } 안의 문자열들."""
    m = re.search(r"\b%s\s*\{(.*?)\n    \}" % block, text, re.S)
    return set(re.findall(r'=>\s*"([^"]+)"', m.group(1))) if m else set()


def static_checks(C, T):
    check = C.check
    html = read(UI / "index.html")
    files = [f.name for f in UI.iterdir() if f.is_file()]
    refs = re.findall(r'(?:src|href)="([^"]+)"', html)
    check("index.html 이 새 파일 %d개를 모두 참조" % len(NEW_JS), all(f in refs for f in NEW_JS), [f for f in NEW_JS if f not in refs])
    check("참조하는 파일이 모두 있음 · 외부 참조 없음", all(r in files and "://" not in r for r in refs), [r for r in refs if r not in files])
    order = [r for r in refs if r in NEW_JS]
    check("스크립트 순서: 의존하는 것이 앞(text -> model -> dialog -> scan -> items -> tools -> root -> preview -> result -> quarantine -> purge -> cloud -> storage)", order == NEW_JS, order)
    check("main.js 가 storage 탭을 가짐", "'storage'" in read(UI / "main.js") and "storage: () => PC.storage.refresh()" in read(UI / "main.js"))
    check("기존 일괄 최적화 줄 보존(assets.rs 시험이 찾는 글자)", "optimize: () => PC.optimize.refresh()" in read(UI / "main.js"))

    bad = {}
    for f in files:
        body = read(UI / f)
        hits = [b for b in BANNED if b in body]
        if f.endswith(".js") or f.endswith(".html"):
            hits += [b for b in NO_PRECHECK if b in body and b not in NO_PRECHECK_EXCEPT.get(f, ())]
        if chr(0xFEFF) in body or chr(0xFFFD) in body:
            hits.append("BOM/U+FFFD")
        if hits:
            bad[f] = hits
    check("화면 파일 전체: 금지 표현 · 미리 체크 문구 · 인코딩 이상 없음", not bad, bad)
    check("index.html: 인라인 코드·스타일 없음", "<script>" not in html and " style=" not in html and " onclick=" not in html)

    # JS 가 쓰는 DOM id
    ids_html = set(re.findall(r'\bid="([^"]+)"', html))
    used = {}
    for f in NEW_JS:
        for i in re.findall(r"""\$\('([^']+)'\)|getElementById\('([^']+)'\)""", read(UI / f)):
            name = i[0] or i[1]
            used.setdefault(name, []).append(f)
    missing = {n: fs for n, fs in used.items() if n not in ids_html and not DYNAMIC_ID.match(n)}
    check("JS 가 찾는 id %d개가 모두 index.html 에 있거나 동적으로 만든 것" % len(used), not missing, missing)

    # 오버레이
    css = read(UI / "style.css")
    dlg = read(UI / "storage-dialog.js")
    mine = "\n".join(read(UI / f) for f in NEW_JS)
    code_only = re.sub(r"(?m)^\s*//.*$|\s//\s.*$", "", re.sub(r"/\*.*?\*/", "", mine, flags=re.S))  # 설명 글을 뺀 코드
    check("오버레이: CSS 에 고정 위치 덮개가 없다(표준 dialog 만)", "position: fixed" not in css and "position:fixed" not in css and "inset: 0" not in css)
    check("오버레이: 대화상자는 닫을 때 DOM 에서 뺀다(removeChild) · 숨김으로 남기지 않는다", "removeChild(dlg)" in dlg and "style.display" not in code_only and "display: none" not in code_only)
    check("오버레이: inert·pointer-events 로 막는 코드 없음", "inert" not in code_only and "pointer-events" not in code_only)
    check("오버레이: 대화상자를 만드는 곳은 storage-dialog.js 하나", len([f for f in NEW_JS if "createElement('dialog')" in read(UI / f) or "h('dialog'" in read(UI / f)]) == 1)
    check("클라우드 카드는 루트가 있을 때만 만든다(hidden 이 아니라 DOM 에 없음)", "PC.dom.fill(host);" in read(UI / "cloud.js") and 'id="cloud-card"' not in html)

    # 명령 이름 ⊆ D-10
    plan = read(REPO / "docs" / "r3" / "MASTERPLAN-R3.md")
    d10 = plan.split("**D-10 IF-09 계약", 1)[1].split("설정 `quarantine_root`", 1)[0]
    cmds_doc = set(re.findall(r"^\| `((?:storage|quarantine|cloud)\.[a-z_]+)`", d10, re.M))
    sent = set(re.findall(r"""'((?:storage|quarantine|cloud|config)\.[a-z_]+)'""", mine))
    check("D-10 표의 명령 %d개를 읽음" % len(cmds_doc), len(cmds_doc) == 18, sorted(cmds_doc))
    check("JS 가 보내는 명령은 모두 D-10 표(또는 config.set · R12 가 더한 storage.confirm_risk) 안",
          sent - cmds_doc - {"config.set"} - R12_COMMANDS == set(), sorted(sent - cmds_doc - R12_COMMANDS))
    check("R12 가 더한 명령(storage.confirm_risk)도 실제로 화면이 보낸다", R12_COMMANDS <= sent, sorted(R12_COMMANDS - sent))
    check("D-10 명령 18개를 모두 쓴다(빠진 화면 기능 없음)", cmds_doc - sent == set(), sorted(cmds_doc - sent))
    check("config.set 은 quarantine_root 하나만 쓴다", re.findall(r"'config\.[a-z_]+'", mine) == ["'config.set'"] and "key: 'quarantine_root'" in mine)
    check("자동 경로·원격 경로 없음(trigger · peers · remote)", not re.search(r"trigger:|'peers\.|remote_|requested_by", mine))

    # 03 원문
    doc = read(REPO / "docs" / "plan" / "03-features.md")
    for key in ("SAME_DRIVE", "REMOVABLE", "SYSTEM_INFO", "DETACHED", "CLOUD_CHANGING", "NO_EFFECT"):
        check("고정 문구 %s = 03 원문" % key, T[key] in doc, T[key])
    check("고정 문구 GIT_UNKNOWN = 03 §3.4.1 B 원문", T["GIT_UNKNOWN"].replace(". 직접 확인하세요", "") in doc and "직접 확인하세요" in doc)
    check("분류 이름 7개 = 03 F-03.2 · AC 원문", all(c["label"] in doc for c in T["CATEGORIES"]) and len(T["CATEGORIES"]) == 7, [c["label"] for c in T["CATEGORIES"] if c["label"] not in doc])
    # R13 T-B4a: 코어 상수는 문구 표 줄(quarantine.purge_confirm)의 한국어를 가리킨다 — 표 한국어 열로 대조
    sys.path.insert(0, str(REPO))
    from tests.r13.table_ko import KO as _KOP  # noqa: E402
    check("영구 삭제 확인 문구 = D-7 · 코어 PURGE_CONFIRM_TEXT(문구 표 quarantine.purge_confirm)", T["PURGE_CONFIRM"] == "영구 삭제"
          and "PURGE_CONFIRM_TEXT: &str = crate::i18n::table::resp_storage::PURGE_CONFIRM.ko" in read(CORE / "storage" / "fsops" / "remove.rs")
          and _KOP.get("quarantine.purge_confirm") == "영구 삭제")
    sys.path.insert(0, str(REPO))
    from tests.r13.table_ko import KO as _KO  # noqa: E402  R13 T-B2: index.html 고정 글자는 문구 표 키
    check("소요 안내 \"몇 분 걸릴 수 있습니다\" 가 큰 폴더 찾기 옆에 있음(문구 표 한국어 = 화면 상수, index.html 이 그 키를 쓴다)",
          T["LARGE_SCAN_NOTE"] in _KO.get("dash.storage.scan_large_hint", "") and 'id="stor-large-note" class="hint" data-t="dash.storage.scan_large_hint"' in html)
    check("클라우드 꺼짐 문구 = D-11 원문(문구 표 한국어 열 — 앱 이름이 앞에 온다)", T["CLOUD_OFF_SAMPLE"] in plan, T["CLOUD_OFF_SAMPLE"])
    check("\"감지된 클라우드 없음\" = 03 F-03.13", T["CLOUD_NONE"] in doc)

    # 코어와 같은 집합
    types = read(CORE / "storage" / "types.rs")
    ledger = read(CORE / "storage" / "quarantine" / "ledger.rs")
    vol = read(CORE / "storage" / "fsops" / "volume.rs")
    check("분류 사전 = 코어 Category 7", {c["key"] for c in T["CATEGORIES"]} == rust_values(types, "Category"), rust_values(types, "Category"))
    # R9 가 ProposedAction 에 delete_irreversible 을 더했다 — 화면은 이 값만 ACTION_LABEL 이 아니라 본문 사전 키(action_irreversible)로 부른다.
    preview_js = read(UI / "storage-preview.js")
    irreversible_mapped = "'delete_irreversible' ? tt('tools.ui.storage.action_irreversible')" in preview_js
    check("처분 사전 = 코어 ProposedAction (되돌릴 수 없는 삭제는 본문 사전 키로 따로 매핑)",
          set(T["ACTION_LABEL"]) | {"delete_irreversible"} == rust_values(types, "ProposedAction") and irreversible_mapped,
          sorted(rust_values(types, "ProposedAction") ^ (set(T["ACTION_LABEL"]) | {"delete_irreversible"})))
    check("결과 사전 = 코어 ItemResult", set(T["RESULT_LABEL"]) == rust_values(types, "ItemResult"))
    check("사유 사전 = 코어 ErrorDetail", set(T["DETAIL_LABEL"]) == rust_values(types, "ErrorDetail"))
    check("원장 상태 사전 = 코어 LedgerState", set(T["LEDGER_STATE"]) == rust_values(types, "LedgerState"))
    core_notes = set(re.findall(r'pub const [A-Z_]+: &str = "([a-z_]+)";', ledger.split("pub mod note", 1)[1].split("/// 원장 한 행", 1)[0]))
    check("원장 메모 사전 ⊇ 코어 note 어휘(진행 표시 restoring·purging 제외)", core_notes - {"restoring", "purging"} - set(T["LEDGER_NOTE"]) == set(), sorted(core_notes - set(T["LEDGER_NOTE"])))
    check("원장 불일치 메모 9개 = 코어 MISMATCH_NOTES", len(T["MISMATCH_NOTES"]) == 9 and set(T["MISMATCH_NOTES"]) <= core_notes)
    kinds = set(re.findall(r'VolumeKind::\w+\s*=>\s*"([a-z_]+)"', vol))
    check("이동식으로 취급하는 드라이브 종류 ⊆ 코어 VolumeKind", set(T["REMOVABLE_KINDS"]) <= kinds and "fixed" in kinds, kinds)
    check("신뢰 표시 사전 = 코어 CloudTrust", set(T["TRUST_LABEL"]) == rust_values(types, "CloudTrust"))
    check("클라우드 결과 사전 ⊆ 코어 CloudActionResult", set(T["CLOUD_RESULT"]) <= rust_values(types, "CloudActionResult"))


def self_test(allow_no_node):
    C = Checks()
    node = find_node()
    if node is None:
        C.check(NEEDS_NODE_MSG, allow_no_node, "node --version 실패 (--allow-no-node 면 건너뜀)")
        if allow_no_node:
            print("SKIP 동작 자기 시험(node 필요)")
        return C
    code, out, err = run_node(node, "--dump-text")
    T = None
    try:
        T = json.loads(out.strip().splitlines()[-1])
    except (ValueError, IndexError):
        pass
    if not C.check("고정 문구 사전을 node 로 읽음", T is not None, (out + err)[:300]):
        return C
    static_checks(C, T)
    code, out, err = run_node(node)
    lines = [ln for ln in out.splitlines() if ln.startswith(("PASS ", "FAIL "))]
    for ln in lines:
        ok = ln.startswith("PASS ")
        C.results.append({"name": ln[5:], "ok": ok, "detail": ""})
        print(ln, flush=True)
    m = re.search(r"NODE-RESULT pass=(\d+) fail=(\d+)", out)
    C.check("동작 자기 시험 실행이 끝까지 감(종료 코드 0, 결과 줄 있음)", code == 0 and m is not None and int(m.group(2)) == 0, (out[-300:] + err[-300:]))
    return C


# ---------------- 진짜 앱 ----------------

# 항목 · 원장 행을 경로(전체 경로 = 짧은 표시의 title, 대소문자 무시)로 찾는 JS
_JS_ITEM = ("(function(){var t=%s.toLowerCase();var li=Array.from(document.querySelectorAll('#stor-item-list li[data-id]')).filter(function(l){"
            "var s=l.querySelector('span.path-short');return s&&(s.getAttribute('title')||'').toLowerCase()===t;})[0];if(!li)return null;"
            "var c=li.querySelector('input.stor-check');var s=li.querySelector('span.path-short');var tail=s.querySelector('span.path-tail');"
            "var head=s.querySelector('span.path-head');var lr=li.getBoundingClientRect(),tr=tail.getBoundingClientRect();"
            "return JSON.stringify({id:li.dataset.id,box:!!c,checked:c?c.checked:null,action:li.dataset.action,cat:li.dataset.category,"
            "head:head?head.textContent:'',tail:tail.textContent,tailFull:tail.scrollWidth<=tail.clientWidth+1,tailIn:tr.width>0&&tr.right<=lr.right+1,"
            "sr:(s.querySelector('span.sr-only')||{}).textContent});})()")
_JS_LEDGER = ("(function(){var t=%s.toLowerCase();return JSON.stringify(Array.from(document.querySelectorAll('#q-body tr[data-ledger]')).filter(function(tr){"
              "var s=tr.querySelector('span.path-short');return s&&(s.getAttribute('title')||'').toLowerCase()===t;}).map(function(tr){"
              "var b=tr.querySelector('button.q-restore');var s=tr.querySelector('span.path-short');return {id:tr.dataset.ledger,state:tr.dataset.state,"
              "restore:!!b,restoreOff:b?b.disabled:null,pick:!!tr.querySelector('input.q-pick'),head:(s.querySelector('span.path-head')||{}).textContent||'',"
              "tail:s.querySelector('span.path-tail').textContent};}));})()")
_JS_IDLE = ("document.getElementById('stor-progress').textContent===''&&document.getElementById('stor-busy').hidden===true&&"
            "document.querySelectorAll('dialog').length===0")


def _is_profile_head(head):
    """짧은 경로의 앞부분 = 본체가 지금 언어로 붙이는 "프로필"(ko) · "Profile"(en) + `\\dash-…` (코어 문구 표 storage.label_profile)."""
    return re.match(r"^(프로필|Profile)\\dash-", str(head)) is not None


def _scan_folder(dash, path):
    """화면 경로로 폴더 스캔: 경로 입력칸 + [이 폴더 스캔] → 새 결과가 다 그려질 때까지. 반환 = 새 스캔 번호(실패 None)."""
    before = dash.ev("PC.storItems.scanId()")
    dash.ev("(function(){var r=document.getElementById('stor-folder-row');r.hidden=false;var i=document.getElementById('stor-folder-path');"
            "i.value=%s;i.dispatchEvent(new Event('input',{bubbles:true}));})();1" % json.dumps(str(path)))
    dash.ev("document.getElementById('stor-folder-go').click();1")
    t0 = time.monotonic()
    while time.monotonic() - t0 < 120:
        v = dash.ev("(PC.storItems.scanId()!==null&&PC.storItems.scanId()!==%s&&document.getElementById('stor-result-note').textContent===''&&%s)?PC.storItems.scanId():0"
                    % (json.dumps(before), _JS_IDLE))
        if isinstance(v, int) and v > 0:
            return v
        time.sleep(0.5)
    return None


def _quarantine_via_screen(dash, check, target, label):
    """화면에서 항목 하나를 골라 [정리 미리보기] → [실행 확인…] → 대화상자 [실행] → 결과 카드. 반환 = 성공 여부."""
    it = dash.ev(_JS_ITEM % json.dumps(str(target)))
    if not check("%s: 격리 대상 항목이 목록에 있고 체크 상자가 있음(작업 폴더 = 격리 제안, 미리 체크 안 함)" % label,
                 isinstance(it, dict) and it["box"] and it["checked"] is False and it["action"] == "quarantine", it):
        return False
    dash.ev("(function(){var c=document.getElementById('stor-it-'+%s);c.checked=true;c.dispatchEvent(new Event('change',{bubbles:true}));})();1" % json.dumps(it["id"]))
    dash.ev("document.getElementById('stor-preview-btn').click();1")
    # R13: 글자는 문구 표 키(언어마다 다름) — 화면 글자와 같은 키를 화면의 PC.t 로 풀어 비교한다(한국어·영어 모두). 단추는 id·클래스로 찾는다
    ok, _ = dash.wait_js("document.getElementById('stor-preview-card').hidden===false&&document.getElementById('stor-prev-go').textContent===PC.t('dash.storage.prev_go')", True, timeout=30)
    if not check("%s: 미리보기 카드 → [실행 확인…](보관함 위치가 정해져 있음)" % label, ok, dash.ev("document.getElementById('stor-preview-status').textContent")):
        return False
    dash.ev("document.getElementById('stor-prev-go').click();1")
    ok, _ = dash.wait_js("document.querySelectorAll('dialog').length", 1, timeout=10)
    # 확인 대화의 [실행] = 본문 단추(primary · 되돌릴 수 없는 항목이 있으면 danger), [취소] 는 클래스 없음(storage-dialog.js · storage-preview.js confirmRun)
    dash.ev("document.querySelector('dialog .dlg-actions button.primary, dialog .dlg-actions button.danger').click();1")
    ok2, _ = dash.wait_js("document.getElementById('stor-exec-card').hidden===false&&" + _JS_IDLE, True, timeout=120)
    # 결과 판정 = 본체 storage.items 의 항목 필드(executed_action · result) — 화면 글자가 아니라 코어 응답
    api = dash.call("storage.items", {"scan_id": dash.ev("PC.storItems.scanId()"), "offset": 0, "limit": 500}, timeout=60).get("ok", {})
    mine = [i for i in api.get("items", []) if str(i.get("id")) == str(it["id"])]
    detail = [(i.get("executed_action"), i.get("result")) for i in mine]
    return check("%s: 확인 대화 [실행] → 결과 카드(격리 1개 완료)" % label,
                 ok and ok2 and len(mine) == 1 and mine[0].get("executed_action") == "quarantined" and mine[0].get("result") == "ok", detail)


def ledger_flow(dash, check, report, work, vault):
    """실제 원장 행 흐름 — 파일을 바꾸는 것은 제품 기능(격리 · 복원 · 영구 비우기)뿐이고 대상은 이 실행이 만든 시험 폴더뿐이다."""
    target = work / "격리대상"
    (target / ".git").mkdir(parents=True, exist_ok=True)
    (target / ".git" / "HEAD").write_text("ref: refs/heads/main\n", encoding="utf-8")
    body = "격리 복원 시험 " * 200
    (target / "작업.txt").write_text(body, encoding="utf-8")

    def age():
        # 최근에 바뀐 작업 폴더는 본체가 "이번에는 정리하지 않습니다"(표시만)로 둔다 — 이 실행이 만든 시험 파일의 시각만 90일 전으로
        old = time.time() - 90 * 86400
        for p in sorted(target.rglob("*"), key=lambda x: len(x.parts), reverse=True) + [target]:
            os.utime(p, (old, old))

    age()
    report["ledger_target"] = "<주입 프로필>\\dash-…\\격리대상"
    res = dash.call("config.set", {"key": "quarantine_root", "value": str(vault)}, timeout=30)
    if not check("보관함 위치 = 이 실행의 시험 트리 안 vault (config.set)", "ok" in res, res):
        return
    # 위치 줄은 본체 current.value 를 보인다(대조 스윕에서 찾은 결함 — 예전엔 늘 "아직 고르지 않았습니다")
    dash.ev("PC.quarantine.reload();1")
    # R13: 위치 줄 글자는 문구 키(dash.quarantine.root_line)라 언어마다 다르다 — 화면의 PC.t 로 풀어 비교
    ok, got = dash.wait_js("document.getElementById('q-root').textContent===PC.t('dash.quarantine.root_line',{path:%s})" % json.dumps(str(vault)), True, timeout=15)
    check("보관함 위치 줄 = 고른 위치(본체 current.value)", ok, got)

    sid = _scan_folder(dash, target)
    if not check("격리 대상 폴더 스캔(화면 경로)", sid is not None, dash.ev("document.getElementById('stor-scan-status').textContent")):
        return
    it = dash.ev(_JS_ITEM % json.dumps(str(target)))
    check("항목 경로 = 짧은 표시 \"프로필\\dash-…\\\" + 끝 이름 \"격리대상\" · 끝 이름이 잘리지 않고 줄 안에 보임 · 전체 경로는 sr-only",
          isinstance(it, dict) and _is_profile_head(it["head"]) and it["tail"] == "격리대상" and it["tailFull"] and it["tailIn"]
          and str(it.get("sr", "")).lower() == str(target).lower(), it)
    if not _quarantine_via_screen(dash, check, target, "격리 1"):
        return
    check("격리 1: 원래 위치에서 사라지고 보관함 폴더가 생김(제품 기능)", not target.exists() and vault.exists())
    dash.ev("PC.quarantine.reload();1")
    t0 = time.monotonic()
    rows = None
    row = None
    while time.monotonic() - t0 < 30:
        rows = dash.ev(_JS_LEDGER % json.dumps(str(target)))
        live = [r for r in (rows or []) if r["state"] == "source_removed" and r["restore"] and r["restoreOff"] is False]
        if live:
            row = live[0]
            break
        time.sleep(0.5)
    if not check("격리 보관함 목록에 원장 행(보관 중 · [복원] 켜짐) · 경로는 짧은 표시", row is not None and _is_profile_head(row["head"]) and row["tail"] == "격리대상", rows):
        return
    report["ledger_first"] = row["id"]
    # [복원] — 화면 단추(원장 번호는 ledger_id 로: R3-D10 회귀)
    dash.ev("(function(){var tr=document.querySelector('#q-body tr[data-ledger=\"'+%s+'\"]');tr.querySelector('button.q-restore').click();})();1" % json.dumps(row["id"]))
    ok, got = dash.wait_js("document.getElementById('q-status').textContent===PC.t('dash.quarantine.restored_ok')", True, timeout=60)
    check("[복원] 클릭 → \"원래 자리로 복원했습니다\"(본체 renamed:false — 다른 이름이라고 하지 않음)", ok, got)
    restored = target / "작업.txt"
    check("원위치 복원: 파일이 원래 경로에 같은 내용으로", restored.exists() and restored.read_text(encoding="utf-8") == body)
    t0 = time.monotonic()
    st = None
    while time.monotonic() - t0 < 20:
        st = [r for r in (dash.ev(_JS_LEDGER % json.dumps(str(target))) or []) if r["id"] == row["id"]]
        if st and st[0]["state"] == "restored":
            break
        time.sleep(0.5)
    check("원장 행 상태 = 복원됨 · [복원] 단추 없음", bool(st) and st[0]["state"] == "restored" and not st[0]["restore"], st)

    # 다시 격리 → [보관함 비우기] + "영구 삭제" 입력 → 사라짐
    age()
    sid2 = _scan_folder(dash, target)
    if not check("복원한 폴더를 다시 스캔", sid2 is not None and sid2 != sid, (sid, sid2)):
        return
    if not _quarantine_via_screen(dash, check, target, "격리 2"):
        return
    ql = dash.call("quarantine.list", {"offset": 0, "limit": 500}, timeout=30).get("ok", {})
    mine = [r for r in ql.get("rows", []) if str(r.get("original_path", "")).lower() == str(target).lower() and r.get("state") == "source_removed"]
    if not check("다시 격리: 새 원장 행(보관 중)", len(mine) == 1 and str(mine[0]["ledger_id"]) != str(row["id"]), [r.get("ledger_id") for r in mine]):
        return
    second = str(mine[0]["ledger_id"])
    vault_copy = pathlib.Path(mine[0].get("display_quarantine_path") or "")
    check("보관함 사본이 있음(비우기 전)", vault_copy.exists(), "보관함 사본 경로 없음")
    dash.ev("PC.quarantine.reload();1")
    ok, _ = dash.wait_js("!!document.querySelector('#q-body tr[data-ledger=\"%s\"] input.q-pick')" % second, True, timeout=20)
    dash.ev("(function(){var c=document.querySelector('#q-body tr[data-ledger=\"%s\"] input.q-pick');c.checked=true;c.dispatchEvent(new Event('change',{bubbles:true}));})();1" % second)
    ok2, _ = dash.wait_js("document.getElementById('q-purge-go').disabled", False, timeout=10)
    check("비우기 대상 체크 → [보관함 비우기] 켜짐", ok and ok2)
    dash.ev("document.getElementById('q-purge-go').click();1")
    ok, _ = dash.wait_js("document.querySelectorAll('dialog').length===1&&!!document.getElementById('stor-purge-text')", True, timeout=20)
    # R13: 확인 문구·결과 글자는 문구 키(dash.quarantine.purge_phrase · purged) — 화면의 PC.t 로 푼다. [영구 삭제] 단추 = 대화의 danger 단추(quarantine-purge.js)
    go_btn = "document.querySelector('dialog .dlg-actions button.danger')"
    off = dash.ev(go_btn + ".disabled")
    check("비우기 대화: 확인 문구 입력 전 [영구 삭제] 꺼짐", ok and off is True, off)
    dash.ev("(function(){var i=document.getElementById('stor-purge-text');i.value=PC.t('dash.quarantine.purge_phrase');i.dispatchEvent(new Event('input',{bubbles:true}));})();1")
    dash.ev(go_btn + ".click();1")
    ok, got = dash.wait_js("document.getElementById('q-status').textContent.indexOf(PC.t('dash.quarantine.purged'))===0&&document.querySelectorAll('dialog').length===0", True, timeout=60)
    check("\"영구 삭제\" 입력 + [영구 삭제] → \"영구 삭제했습니다\" · 대화상자 DOM 에서 빠짐", ok, dash.ev("document.getElementById('q-status').textContent"))
    t0 = time.monotonic()
    st2 = None
    while time.monotonic() - t0 < 20:
        st2 = [r for r in (dash.ev(_JS_LEDGER % json.dumps(str(target))) or []) if r["id"] == second]
        if st2 and st2[0]["state"] == "purged":
            break
        time.sleep(0.5)
    check("비운 원장 행 상태 = 영구 삭제됨 · 보관함 사본이 사라짐", bool(st2) and st2[0]["state"] == "purged" and not vault_copy.exists(), st2)
    check("원래 위치는 비어 있음(격리 2 뒤 그대로)", not target.exists())


def main_app(exe, out, app_args):
    sys.path.insert(0, str(REPO))
    from tests.r1.winlib import App  # noqa: E402
    from tests.r2 import common  # noqa: E402
    from tests.r2.common import TEMP, Checks as AppChecks, Dash, stamp  # noqa: E402

    common.setup_utf8()
    C = AppChecks()
    check = C.check
    report = {}
    app = None
    run_id = stamp()
    tree = TEMP / "pcdeck-r3" / ("dash-" + run_id)
    common.hygiene.require_free_disk(what="저장공간 탭 실앱 시험")
    common.hygiene.own(tree)  # R-018: 만들기 전에 등록 — 끝나면 아래 finally 가 정리
    # 앱에 넘긴 주입 시험 트리(`--storage-test-tree=<폴더>`)가 이 실행 전에는 없던 폴더면 이 실행이 만든 것이므로 같이 정리한다
    injected_trees = []
    inj_root = None
    for a_ in app_args:
        if a_.startswith("--storage-test-tree="):
            inj = pathlib.Path(a_.split("=", 1)[1].strip('"'))
            inj_root = inj
            if common.hygiene.own_if_new(inj):
                injected_trees.append(inj)
            else:
                # 트리가 원래 있던 폴더여도, 앱이 이번에 만드는 주입 배치 폴더(profile · system)는 이 실행이 만든 것이다(R3-D8 §8.5 위생 빈틈)
                for sub in ("profile", "system"):
                    if common.hygiene.own_if_new(inj / sub):
                        injected_trees.append(inj / sub)
    # C 구간(실제 원장 행): 격리 대상은 주입 프로필 안 이 실행 전용 폴더, 보관함은 이 실행의 시험 트리 안(vault.rs judge_location:
    # 주입 %TEMP%(<트리>\profile\AppData\Local\Temp) 밖 · 프로필·로컬 앱 데이터를 품지 않음 · 드라이브 맨 위 아님 · 시스템 폴더 밖)
    work = (inj_root / "profile" / ("dash-" + run_id)) if inj_root is not None else None
    vault = tree / "vault"
    if work is not None:
        common.hygiene.own(work)
    try:
        # 시험 트리(파일을 만들기만 한다 - 지우지 않는다). 한글 이름 포함
        for d in ("프로젝트/node_modules/pkg", "프로젝트/src", "작업폴더/.git", "작업폴더/문서", "빈폴더"):
            (tree / d).mkdir(parents=True, exist_ok=True)
        (tree / "프로젝트" / "package.json").write_text("{}", encoding="utf-8")
        (tree / "프로젝트" / "node_modules" / "pkg" / "index.js").write_text("x" * 4096, encoding="utf-8")
        # 최근 30일 안에 바뀐 빌드 폴더는 본체가 "이번에는 정리하지 않습니다"(표시만)로 두므로, node_modules 아래 시각을 90일 전으로 돌린다
        # (방금 만든 시험 파일의 시각만 바꾼다 - 파일을 지우지 않는다). 그래야 미리보기 구간이 실제로 도는 선택 가능한 항목이 생긴다
        old = time.time() - 90 * 86400
        for p in [tree / "프로젝트" / "node_modules" / "pkg" / "index.js", tree / "프로젝트" / "node_modules" / "pkg", tree / "프로젝트" / "node_modules"]:
            os.utime(p, (old, old))
        (tree / "작업폴더" / ".git" / "HEAD").write_text("ref: refs/heads/main\n", encoding="utf-8")
        (tree / "작업폴더" / "문서" / "메모.txt").write_text("메모" * 100, encoding="utf-8")
        report["tree"] = "%TEMP%\\pcdeck-r3\\dash-" + run_id
        check("시험 트리가 %TEMP% 아래", common.under_temp(tree), tree)

        app = App(exe, "r3-dash-storage", ["--test-harness", "--fake-data=normal", "--no-hotkeys"] + list(app_args)).start()
        dash = Dash(app)
        app.command("dashboard open storage", settle=0.5)
        check("대시보드 열림", app.wait_event("dashboard-open generation", timeout=20) is not None)
        check("페이지 로드", app.wait_event("dashboard-page-loaded", timeout=20) is not None)
        ok, _ = dash.wait_js("document.getElementById('panel-storage').hidden", False, timeout=20)
        sel = dash.ev("document.getElementById('tab-storage').getAttribute('aria-selected')+'|'+document.getElementById('panel-home').hidden")
        check("#storage 로 열리고 그 탭이 선택됨", ok and sel == "true|true", sel)
        # R13: 탭 글자는 문구 키(data-t)라 언어마다 다르다 — 순서는 data-tab 으로(R9 Windows 설정 · R12 도구 탭이 사이에 있다)
        tabs = dash.ev("JSON.stringify(Array.from(document.querySelectorAll('nav.tabs button')).map(function(b){return b.dataset.tab;}))")
        check("탭 순서 = 홈·작업 모드·일괄 최적화·Windows 설정·도구·저장공간·내 기기·설정·진단(data-tab)",
              tabs == ["home", "modes", "optimize", "winset", "tools", "storage", "devices", "settings", "diagnostics"], tabs)
        dash.ev("PC.main.show('home');1")
        app.command("dashboard open storage", settle=0.5)
        ok, _ = dash.wait_js("document.getElementById('panel-storage').hidden", False, timeout=10)
        check("열려 있는 대시보드에서 navigate 푸시로 저장공간 탭으로 옮겨 감", ok)

        # 처음 화면
        # R13: 글자는 문구 키 — 같은 키를 화면의 PC.t 로 풀어 맞는지만 본다(언어 무관)
        first = dash.ev("JSON.stringify({scan:document.getElementById('stor-scan-rules').textContent===PC.t('dash.storage.scan_btn'),"
                        "large:document.getElementById('stor-scan-large').textContent===PC.t('dash.storage.scan_large_btn'),"
                        "folder:document.getElementById('stor-scan-folder').textContent===PC.t('dash.storage.scan_folder_btn'),"
                        "note:document.getElementById('stor-large-note').textContent===PC.t('dash.storage.scan_large_hint'),"
                        "resultHidden:document.getElementById('stor-result-card').hidden,dialogs:document.querySelectorAll('dialog').length,"
                        "checked:document.querySelectorAll('#panel-storage input:checked').length})")
        check("처음: [스캔]·[큰 폴더·파일 찾기]·[폴더 고르기] + 소요 안내, 결과·대화상자 없음, 체크 0",
              first["scan"] is True and first["large"] is True and first["folder"] is True and first["note"] is True
              and first["resultHidden"] is True and first["dialogs"] == 0 and first["checked"] == 0, first)
        ok, _ = dash.wait_js("document.getElementById('stor-trend').textContent.length>1", True, timeout=20)
        report["trend_text"] = dash.ev("document.getElementById('stor-trend').textContent")
        # R13: 변화 줄은 문구 키(trend_unknown · trend_same · trend_delta) — 채워졌고 날 키 글자(dash.…)가 아니면 된다(언어 무관)
        check("맨 위 7일 변화 줄이 채워짐(변화 숫자 또는 계산 불가 안내 — 문구 키가 그대로 보이지 않음)",
              ok and not str(report["trend_text"]).startswith("dash."), report["trend_text"])

        # 클라우드 카드 = cloud.roots
        roots = dash.call("cloud.roots", timeout=30)
        rl = roots.get("ok", [])
        rl = rl if isinstance(rl, list) else rl.get("roots", [])
        n_dom = dash.ev("document.querySelectorAll('#cloud-host section.cloud-root').length")
        card = dash.ev("document.getElementById('cloud-card')===null")
        check("클라우드 카드: 루트 %d개 -> 구역 %d개 (0개면 카드가 DOM 에 없음)" % (len(rl), len(rl)), n_dom == len(rl) and card == (len(rl) == 0), (n_dom, card))
        if len(rl) == 0:
            check("루트 0개: 설정에 \"감지된 클라우드 없음\" 한 줄", dash.ev("PC.main.show('settings');PC.cloud.reload().then(function(){});1") is not None
                  and dash.wait_js("document.getElementById('set-cloud-none').textContent===PC.t('dash.storage.cloud_none')", True, timeout=15)[0])
            dash.ev("PC.main.show('storage');1")

        # 격리 보관함 목록 = quarantine.list
        ql = dash.call("quarantine.list", {"offset": 0, "limit": 200}, timeout=30)
        rows = ql.get("ok", {})
        rows = rows if isinstance(rows, list) else (rows.get("rows") or rows.get("items") or rows.get("entries") or [])
        ok, _ = dash.wait_js("document.querySelectorAll('#q-body tr[data-ledger]').length", len(rows), timeout=20) if rows else (True, 0)
        check("격리 보관함 표 행 수 = quarantine.list (%d)" % len(rows), ok)

        # ---- A. 실제 화면 경로로 시험 트리 폴더 스캔: [폴더 고르기] -> 경로 입력칸 -> [이 폴더 스캔] (저장소 루트 주입이 없으면 본체가 거부 -> 상태 줄에 이유) ----
        dash.ev("document.getElementById('stor-scan-folder').click();1")
        check("[폴더 고르기] -> 경로 입력줄이 열림", dash.ev("document.getElementById('stor-folder-row').hidden") is False)
        dash.ev("(function(){var i=document.getElementById('stor-folder-path');i.value=%s;i.dispatchEvent(new Event('input',{bubbles:true}));})();1" % json.dumps(str(tree)))
        dash.ev("document.getElementById('stor-folder-go').click();1")
        time.sleep(0.5)
        refused = dash.ev("document.getElementById('stor-scan-status').className.indexOf('failed')>=0?document.getElementById('stor-scan-status').textContent:''")
        if refused:
            print("SKIP 폴더 스캔 구간: %s (시험 모드 저장소 루트 주입 인자를 --app-arg 로 넘기세요)" % (refused,), flush=True)
            report["scan_skipped"] = refused
        else:
            ok, _ = dash.wait_js("document.getElementById('stor-result-card').hidden===false&&document.getElementById('stor-progress').textContent===''&&"
                                 "document.getElementById('stor-result-note').textContent===''&&PC.storItems.scanId()!==null", True, timeout=120)
            check("화면에서 시작한 스캔이 끝나면 결과 카드가 보임", ok)
            scan_a = dash.ev("PC.storItems.scanId()")
            d = dash.ev("JSON.stringify({cats:document.querySelectorAll('#stor-cat-body tr').length,"
                        "boxes:Array.from(document.querySelectorAll('#stor-item-list input.stor-check')).map(function(c){var li=c.closest('li');return {id:li.dataset.id,checked:c.checked,action:li.dataset.action};}),"
                        "rows:Array.from(document.querySelectorAll('#stor-item-list li')).map(function(li){return {id:li.dataset.id,action:li.dataset.action,box:!!li.querySelector('input'),cat:li.dataset.category,t:li.textContent.slice(0,500)};})})")
            report["scan_rows"] = len(d["rows"])
            check("분류 표 7행", d["cats"] == 7, d["cats"])
            api = dash.call("storage.items", {"scan_id": scan_a, "offset": 0, "limit": 500}, timeout=60).get("ok", {})
            check("분류 합계 7종 = 본체 category_totals", len(api.get("category_totals", [])) == 7, len(api.get("category_totals", [])))
            exp_rows = [i for i in api.get("items", []) if i.get("experimental")]
            check("실험적 클라우드 항목(%d개)은 체크 상자가 없음" % len(exp_rows), all(not r["box"] for r in d["rows"] if str(r["id"]) in {str(i["id"]) for i in exp_rows}))
            rec = sorted(str(i["id"]) for i in api.get("items", []) if i.get("recommended") and i.get("proposed_action") in ("delete_regenerable", "online_only"))
            chk = sorted(b["id"] for b in d["boxes"] if b["checked"])
            check("미리 체크 = 본체 recommended 중 직접 삭제·온라인 전용 항목(격리 이동 항목은 체크 0)", chk == rec and all(b["action"] != "quarantine" for b in d["boxes"] if b["checked"]), (chk, rec))
            check("표시만(info_only) 항목에는 체크 상자가 없음", all((not r["box"]) for r in d["rows"] if r["action"] == "info_only"))
            git_rows = [r for r in d["rows"] if r["cat"] == "work_folder"]
            git_note = dash.ev("PC.t('dash.storage.m.git_unknown')")  # R13: 글자는 문구 키 — 지금 언어로 푼 같은 문구
            check("작업 폴더 항목: .git 안내 문구", bool(git_note) and all(git_note in r["t"] for r in git_rows), len(git_rows))
            check("폴더 스캔: [이 폴더를 규칙으로 저장] 줄이 보이고 저장 단추가 켜져 있음(경로를 이 화면이 안다)",
                  dash.ev("document.getElementById('stor-folder-tools').hidden") is False and dash.ev("document.getElementById('stor-rule-save').disabled") is False)

            # 미리보기 -> 대화 열고 닫기 (실행은 하지 않는다). 시험 트리의 node_modules(직접 삭제 후보)를 우선 고른다
            pick = dash.ev("(function(){var cs=Array.from(document.querySelectorAll('#stor-item-list input.stor-check'));"
                           "var c=cs.filter(function(x){return x.closest('li').textContent.indexOf('node_modules')>=0;})[0]||cs[0];if(!c)return null;"
                           "if(!c.checked){c.checked=true;c.dispatchEvent(new Event('change',{bubbles:true}));}return c.closest('li').dataset.id;})()")
            report["preview_pick"] = pick
            check("시험 트리에서 선택 가능한 항목이 있음(미리보기 구간이 실제로 돈다)", pick is not None, d["rows"][:3])
            if pick is not None:
                dash.ev("document.getElementById('stor-preview-btn').click();1")
                ok, _ = dash.wait_js("document.getElementById('stor-preview-card').hidden", False, timeout=30)
                check("[정리 미리보기] -> 미리보기 카드", ok, dash.ev("document.getElementById('stor-preview-status').textContent"))
                if ok:
                    dash.ev("document.getElementById('stor-prev-go').click();1")
                    time.sleep(1.5)
                    n = dash.ev("document.querySelectorAll('dialog').length")
                    check("[실행 확인…]/[보관함 위치 고르기] -> 대화상자 1개가 DOM 에 있음", n == 1, n)
                    dash.ev("document.querySelector('dialog .dlg-actions button').click();1")  # 첫 단추 = [취소](storage-preview.js confirmRun · storage-root.js)
                    time.sleep(0.5)
                    check("[취소] -> 대화상자가 DOM 에서 빠짐(host 도 비어 있음)", dash.ev("document.querySelectorAll('dialog').length+'|'+document.getElementById('stor-dialog-host').children.length") == "0|0",
                          dash.ev("document.getElementById('stor-dialog-host').innerText"))
                    dash.ev("document.getElementById('stor-prev-close').click();1")

            # ---- B. 다리로 직접 시작한 스캔도 화면이 따라잡는다(결함 1 회귀): 화면은 A 의 결과를 보고 있는 상태에서 더 새 스캔을 본체에 직접 시킨다 ----
            sub = str(tree / "프로젝트")
            res = dash.call("storage.scan", {"scope": "folder", "root_path": sub}, timeout=40)
            check("다리로 직접 storage.scan 시작(%s)" % ("ok" if "ok" in res else res.get("err")), "ok" in res, res)
            if "ok" in res:
                scan_b = res["ok"]["scan_id"]
                check("(전제) 새 스캔 번호가 화면의 것과 다름", scan_b != scan_a, (scan_a, scan_b))
                ok, got = dash.wait_js("PC.storItems.scanId()===%d&&document.getElementById('stor-progress').textContent===''&&"
                                       "document.getElementById('stor-result-note').textContent===''" % scan_b, True, timeout=60)
                check("다리로 시작한 스캔도 화면이 따라잡아 그 결과를 보임(최대 5초 주기 + 진행 중이면 매초)", ok, got)
                d2 = dash.ev("JSON.stringify({cats:document.querySelectorAll('#stor-cat-body tr').length,rows:document.querySelectorAll('#stor-item-list li').length,"
                             "card:document.getElementById('stor-result-card').hidden,prev:document.getElementById('stor-preview-card').hidden,"
                             "tools:document.getElementById('stor-folder-tools').hidden,save:document.getElementById('stor-rule-save').disabled,"
                             "why:document.getElementById('stor-tools-status').textContent,busy:document.getElementById('stor-busy').hidden})")
                check("따라잡은 결과: 분류 표 7행 · 항목 목록 · 작업 중 안내 없음", isinstance(d2, dict) and d2["cats"] == 7 and d2["rows"] > 0 and d2["card"] is False and d2["busy"] is True, d2)
                check("따라잡은 폴더 스캔: 폴더 도구 줄이 보이되 경로를 몰라 규칙 저장은 꺼지고 이유를 말함",
                      isinstance(d2, dict) and d2["tools"] is False and d2["save"] is True and d2["why"] == dash.ev("PC.t('dash.storage.m.root_unknown')"), d2)
                check("따라잡으며 낡은 미리보기 카드는 닫힘", isinstance(d2, dict) and d2["prev"] is True, d2)
        # ---- C. 실제 원장 행(R3-D10 회귀 · R3-D9 짧은 경로): 격리 → 보관함 목록 → [복원] → 원위치 → 다시 격리 → [보관함 비우기] ----
        if refused:
            pass
        elif work is None:
            print("SKIP 실제 원장 행 구간: --app-arg=--storage-test-tree=<%TEMP%\\pcdeck-r3 절대 경로> 가 없어 주입 프로필을 모릅니다", flush=True)
            report["ledger_skipped"] = "no --storage-test-tree"
        else:
            ledger_flow(dash, check, report, work, vault)
        # 오버레이 점검 (플레이북 규칙 4): 대화상자를 모두 닫은 뒤 화면 안 모든 단추가 클릭을 받을 수 있는지
        blocked = dash.ev("(function(){var t=Array.from(document.querySelectorAll('a[href],button')).filter(function(e){var r=e.getBoundingClientRect();"
                          "return r.width>8&&r.height>8&&r.top>=0&&r.bottom<=innerHeight&&r.left>=0&&r.right<=innerWidth;});"
                          "var b=t.filter(function(e){var r=e.getBoundingClientRect();var top=document.elementFromPoint(r.left+r.width/2,r.top+r.height/2);"
                          "return top&&!e.contains(top)&&!top.contains(e)&&getComputedStyle(e).pointerEvents!=='none';});"
                          "return JSON.stringify({checked:t.length,blocked:b.length,names:b.map(function(e){return e.textContent.trim().slice(0,25);})});})()")
        report["overlay"] = blocked
        check("오버레이 점검: 대화상자를 닫은 뒤 가려진 단추 0", isinstance(blocked, dict) and blocked.get("blocked") == 0 and blocked.get("checked", 0) > 0, blocked)
        # 탭 단추가 실제로 눌리는지(대화상자 흔적이 클릭을 삼키지 않음)
        dash.ev("document.getElementById('tab-home').click();1")
        ok, _ = dash.wait_js("document.getElementById('panel-home').hidden", False, timeout=10)
        check("저장공간 탭에서 쓰고 난 뒤 다른 탭 단추가 눌림", ok)

        ev_text = app.events_text()
        check("events.log 에 다리 오류·차단 없음", "dashboard-reply-failed" not in ev_text and "dashboard-request-blocked" not in ev_text)
        app.command("dashboard close", settle=1.0)
    finally:
        if app is not None:
            try:
                code = app.quit()
            except Exception as e:  # noqa: BLE001
                code = "quit-error: %s" % e
            report["exit"] = code
            check("pcdeck 정상 종료 (종료 코드 0)", code == 0, code)
        # R-018: pcdeck 가 끝난 뒤 이 실행이 만든 시험 홈·시험 트리를 정리한다(도는 중이면 지우지 않고 경고만 — 강제 종료 없음)
        if app is not None:
            app.cleanup()
        common.hygiene.release(tree)
        for extra in injected_trees:
            common.hygiene.release(extra)
    report["results"] = C.results
    p, f = C.summary()
    report["pass"], report["fail"] = p, f
    pathlib.Path(out).write_text(json.dumps(report, ensure_ascii=False, indent=1), encoding="utf-8")
    print("PASS %d / FAIL %d  (결과 %s)" % (p, f, out))
    return 0 if f == 0 else 1


if __name__ == "__main__":
    ap = argparse.ArgumentParser(description=__doc__.splitlines()[0])
    ap.add_argument("--self-test", action="store_true", help="브리지 없는 자기 시험(정적 + node 동작)")
    ap.add_argument("--allow-no-node", action="store_true", help="node 가 없어도 정적 검사만으로 통과 처리하지 않고 건너뜀 표시(자기 시험 전용)")
    ap.add_argument("--exe", default=str(REPO / "target" / "release" / "pcdeck.exe"))
    ap.add_argument("--out", default=str(pathlib.Path(os.environ.get("TEMP", ".")) / ("pcdeck-r3-dash-storage-%s.json" % time.strftime("%Y%m%d-%H%M%S"))))
    ap.add_argument("--app-arg", action="append", default=[], help="앱에 그대로 넘길 인자(시험 모드 저장소 루트 주입 등, T4 가 정함)")
    a = ap.parse_args()
    if a.self_test:
        sys.stdout.reconfigure(encoding="utf-8", errors="replace")
        C = self_test(a.allow_no_node)
        p, f = C.summary()
        print("SELF-TEST PASS %d / FAIL %d" % (p, f))
        sys.exit(0 if f == 0 else 1)
    sys.exit(main_app(a.exe, a.out, a.app_arg))
