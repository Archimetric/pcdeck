"""R5-T7a 대시보드 "내 기기" 탭 시험 - 두 가지 방식.

  python -I -X utf8 tests/r5/dash_peers.py --self-test
      브리지 없는 자기 시험(앱·DB·네트워크 무접촉).
      ① 정적: 금지 표현 · 인코딩 · index.html 이 peers*.js 6개를 순서대로 참조 · 정적 HTML 에는 탭·빈 패널만 · JS 가 보내는 명령 ⊆ IF-09 표
         (peers.events·peers.set_fast_poll 제외) · JS 가 읽는 응답 키 ⊆ 코어 ipc/peers.rs 응답 · 상태·단계·결과 값 = 코어 열거 ·
         §21(상대 글자를 마크업으로 바꾸는 API 0) · 오버레이(닫으면 DOM 에서 뺀다) · 원문 문구 대조(PAIRING-SPEC·03) · 코어가 주는
         문구(조이너 실패·N-07·빈 목록)는 화면이 복사하지 않는다 · 다리가 events·fast_poll 을 거부
      ② 동작: node 로 진짜 JS 를 DOM 흉내(tests/r3/dash_dom_shim.js) 위에서(tests/r5/dash_peers_unit.js) — 가짜 응답은 본체 응답 모양 고정
         JSON(tests/r3/payload_shapes.json)과 대조
      ③ 음성 대조군: 대화상자 빼는 줄 · N-07 막는 줄 · [연결] 초점 금지 줄 · §21 정적 검사를 망가뜨린 사본에서 시험이 실패해야 한다.

  python -I -X utf8 tests/r5/dash_peers.py [--exe <pcdeck.exe 절대 경로>] [--loopback-exe <기능 켠 exe 절대 경로>] [--out <결과.json>] [--shots <폴더>]
      진짜 앱 시험(시험 모드 + %TEMP% 가짜 홈). **실제 LAN·Tailscale 송신 0**.
      A (--exe, 기본 target/release/pcdeck.exe — 운영 빌드): [새 기기 추가](주소 bind)·[연결할 기기 찾기](LAN 방송)·"같은 공유기" [켜기] 를
         누르지 않는다 — 탭 열기, peers.list·pairing.status 읽기, 명령을 보내지 않는 대화상자 열고 닫기, 오버레이 점검, 스크린샷만.
      B (--loopback-exe, R5-T7c — `cargo build -j 2 -p pcdeck --features test-loopback` 의 target/debug/pcdeck.exe): 두 인스턴스가
         각자 127.78.x.y 하나에만 bind(앱이 events.log 에 주소를 알린다 — 시험은 그 줄을 읽는다). 화면 경로로 [새 기기 추가] →
         다른 인스턴스 [연결할 기기 찾기](발견은 알려 준 루프백 주소로만 유니캐스트 — 그동안 peers.list 가 기다리지 않음) →
         [주소 직접 입력] → 코드 → 양쪽 승인 창 세션 확인 값 같음 → [연결] → 카드 "연결됨" → 소켓 루프백만(netstat) → [연결 끊기] →
         "연결 해제됨" → 두 앱 정상 종료(멈출 때 루프백 밖 시도·소켓 0 기록). exe 가 루프백 진입점을 알리지 않으면 B 는 BLOCKED
         (통과·SKIP 아님) — 그때는 아무것도 누르지 않는다.
"""
import argparse
import json
import os
import pathlib
import re
import shutil
import subprocess
import sys
import tempfile
import time

REPO = pathlib.Path(__file__).resolve().parents[2]
UI = REPO / "ui" / "dashboard"
HERE = pathlib.Path(__file__).resolve().parent
CORE = REPO / "crates" / "pcdeck-core" / "src"
APP = REPO / "crates" / "pcdeck" / "src"

NEW_JS = ["peers-text.js", "peers-dialog.js", "peers-approve.js", "peers-host.js", "peers-join.js", "peers.js"]
# crates/pcdeck/src/dashboard/assets.rs 의 BANNED 와 같다
BANNED = ["http://", "https://", "fetch(", "XMLHttpRequest", "WebSocket", "EventSource", "sendBeacon", "importScripts", "eval(",
          "new Function", "document.write", "innerHTML", "outerHTML", "insertAdjacentHTML", "@import", "url(", "<iframe", "<form",
          "<img", "<link rel=\"preload", "javascript:"]
NO_PRECHECK = ["checked: true", ".checked = true", "모두 체크", "전체 체크", "전체 선택", "모두 선택", "select-all", "check-all"]
# 미리 체크 금지의 예외(R9 F-24.6): 위험 경고 창(winset-warn.js)은 사용자가 이미 고른 위험 항목을 다시 보여 주는 확인 창이라 체크 상자가 기본 켜짐이다.
# 내 기기 화면과 무관한 파일이고, 이 파일 하나·이 문구 하나만 허용(tests/r3/dash_storage.py 와 같은 규칙).
NO_PRECHECK_EXCEPT = {"winset-warn.js": {"checked: true"}}
# §21 화면 행: peers*.js 에 상대 값을 마크업·주소·스타일·처리기로 바꾸는 API 0
MARKUP_APIS = ["innerHTML", "outerHTML", "insertAdjacentHTML", "document.write", "setAttribute('href'", "setAttribute('src'",
               "setAttribute('style'", "setAttribute('on", "DOMParser", "createContextualFragment", ".html("]
NEEDS_NODE_MSG = "node 가 없어 동작 자기 시험을 못 돌렸습니다"


class Checks:
    def __init__(self):
        self.results = []

    def check(self, name, ok, detail=""):
        self.results.append({"name": name, "ok": bool(ok), "detail": str(detail)[:800]})
        print(("PASS " if ok else "FAIL ") + name + ((" :: " + str(detail)[:400]) if detail and not ok else ""), flush=True)
        return bool(ok)

    def blocked(self, name, why):
        self.results.append({"name": name, "ok": None, "detail": why})
        print("BLOCKED " + name + " :: " + why, flush=True)

    def summary(self):
        p = sum(1 for r in self.results if r["ok"] is True)
        f = sum(1 for r in self.results if r["ok"] is False)
        b = sum(1 for r in self.results if r["ok"] is None)
        return p, f, b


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


def run_node(node, repo):
    r = subprocess.run([node, str(HERE / "dash_peers_unit.js"), str(repo)], capture_output=True, timeout=300)
    return r.returncode, r.stdout.decode("utf-8", errors="replace"), r.stderr.decode("utf-8", errors="replace")


def strip_comments(js):
    return re.sub(r"(?m)^\s*//.*$|\s//\s.*$", "", re.sub(r"/\*.*?\*/", "", js, flags=re.S))


def markup_hits(body):
    """§21 정적 규칙 위반 목록(주석 밖 코드에서)."""
    code = strip_comments(body)
    return [b for b in MARKUP_APIS if b in code]


def rust_keys(text, fn):
    """peers.rs 의 fn <fn>(…) 본문 안 `("키",` 들."""
    m = re.search(r"(?:pub )?fn %s\(.*?\n\}" % fn, text, re.S)
    return set(re.findall(r'\(\s*"([a-z_]+)"\s*,', m.group(0))) if m else set()


def plain(s):
    """원문 대조용: 굵게 표시(**)·역따옴표만 뺀다."""
    return s.replace("**", "").replace("`", "")


# ---------------- 정적 검사 ----------------

def static_checks(C):
    check = C.check
    html = read(UI / "index.html")
    files = [f.name for f in UI.iterdir() if f.is_file()]
    refs = re.findall(r'(?:src|href)="([^"]+)"', html)
    check("index.html 이 peers*.js 6개를 모두 참조", all(f in refs for f in NEW_JS), [f for f in NEW_JS if f not in refs])
    check("스크립트 순서: text -> dialog -> approve -> host -> join -> peers", [r for r in refs if r in NEW_JS] == NEW_JS)
    check("peers*.js 는 main.js 보다 앞 · format.js·dom.js 보다 뒤", refs.index("format.js") < refs.index("peers-text.js") and refs.index("dom.js") < refs.index("peers-text.js") and refs.index("peers.js") < refs.index("main.js"))
    check("참조하는 파일이 모두 있음 · 외부 참조 없음", all(r in files and "://" not in r for r in refs), [r for r in refs if r not in files])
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
    check("화면 파일 전체: 금지 표현 · 인코딩 이상 없음", not bad, bad)
    check("index.html: 인라인 코드·스타일 없음", "<script>" not in html and " style=" not in html and " onclick=" not in html)
    check("index.html: 내 기기 탭 단추 + 빈 패널(카드는 JS 가 만든다) · 정적 peers- id 없음",
          'id="tab-devices"' in html and 'id="panel-devices"' in html and "id=\"peers-" not in html and
          re.search(r'<section id="panel-devices"[^>]*>\s*</section>', html) is not None)
    tabs_js = re.search(r"const TABS = \[([^\]]+)\]", read(UI / "main.js")).group(1)
    tabs_rs = re.search(r"pub const TABS: \[&str; \d+\] = \[([^\]]+)\]", read(APP / "dashboard" / "policy.rs")).group(1)
    check("탭 목록: main.js TABS = policy.rs TABS(내 기기 = 저장공간 다음)",
          re.findall(r"'([a-z]+)'", tabs_js) == re.findall(r'"([a-z]+)"', tabs_rs) and "'storage', 'devices', 'settings'" in tabs_js, (tabs_js, tabs_rs))
    check("main.js: 내 기기 탭을 떠나면 대화상자를 닫는다 · 탭 갱신은 PC.peers.refresh", "PC.peers.closeDialogs()" in read(UI / "main.js") and "PC.peers.refresh()" in read(UI / "main.js"))

    mine = {f: read(UI / f) for f in NEW_JS}
    allmine = "\n".join(mine.values())
    # §21
    hits = {f: markup_hits(b) for f, b in mine.items() if markup_hits(b)}
    check("§21: peers*.js 에 innerHTML·outerHTML·insertAdjacentHTML·document.write·setAttribute(href|src|style|on*) 0", not hits, hits)
    # 명령 ⊆ IF-09
    pr = read(CORE / "ipc" / "peers.rs")
    names = re.search(r"pub const NAMES: \[&'static str; \d+\] = \[(.*?)\];", pr, re.S).group(1)
    contract = set(re.findall(r'"([a-z_.]+)"', names))
    sent = set(re.findall(r"""'((?:peers|pairing)\.[a-z_]+)'""", allmine))
    check("IF-09 표를 읽음(명령 %d개)" % len(contract), len(contract) >= 22, contract)
    check("JS 가 보내는 명령 ⊆ IF-09 표", sent <= contract, sorted(sent - contract))
    check("JS 는 peers.events(T7b 알림 대기열)·peers.set_fast_poll(본체 몫)을 보내지 않는다", not ({"peers.events", "peers.set_fast_poll"} & sent))
    check("JS 는 그 밖의 IF-09 명령 20개를 모두 쓴다", contract - {"peers.events", "peers.set_fast_poll"} <= sent, sorted(contract - {"peers.events", "peers.set_fast_poll"} - sent))
    check("JS 는 R5b 명령(원격)을 보내지 않는다", not re.search(r"remote_|set_allow", strip_comments(allmine)))
    # 응답 키 ⊆ 코어
    list_k = rust_keys(pr, "list_value")
    status_k = rust_keys(pr, "status_value") | rust_keys(pr, "joiner_value") | rust_keys(pr, "approval_value")
    code_k = rust_keys(pr, "code_value")
    handle_k = rust_keys(pr, "handle")
    check("코어 응답 함수를 읽음(list %d · status %d · code %d · handle %d 키)" % (len(list_k), len(status_k), len(code_k), len(handle_k)),
          len(list_k) >= 25 and len(status_k) >= 25 and len(code_k) == 4 and len(handle_k) >= 9, (list_k, status_k, code_k, handle_k))
    used_list = ["self", "listen", "devices", "device_id", "fingerprint", "name", "is_hq", "key_state", "replace_offered", "open", "port",
                 "lan_enabled", "error", "trust_state", "perm_peer_to_me", "perm_me_to_peer", "transport", "status", "skew_min", "last_error",
                 "paired_at_ms", "revoked_at_ms", "address", "wake", "route", "elapsed_ms", "outcome"]
    used_status = ["host", "joiner", "phase", "tag", "tailscale", "expires_in_ms", "wrong_count", "locked_remaining_ms", "source", "approval",
                   "last", "result", "fail", "fail_text", "shared_address_warning", "peer_name", "confirm", "my_fingerprint", "peer_fingerprint",
                   "revoked_before_ms", "remaining_ms", "default_perm"]
    used_code = ["code", "tag", "expires_in_ms", "tailscale"]
    used_handle = ["candidates", "empty_text", "address", "tag", "selectable", "warning", "online", "powered", "revoked"]
    check("화면이 읽는 peers.list 키 ⊆ 코어 list_value", all(k in list_k and k in allmine for k in used_list), [k for k in used_list if k not in list_k or k not in allmine])
    check("화면이 읽는 pairing.status 키 ⊆ 코어 status_value·joiner_value·approval_value", all(k in status_k and k in allmine for k in used_status), [k for k in used_status if k not in status_k or k not in allmine])
    check("화면이 읽는 코드 응답 키 = 코어 code_value", all(k in code_k and k in allmine for k in used_code))
    check("화면이 읽는 발견·확인·켜짐·새 열쇠 응답 키 ⊆ 코어 handle", all(k in handle_k and k in allmine for k in used_handle), [k for k in used_handle if k not in handle_k])
    check("화면은 머리말 표에만 있고 코드에 없는 last_seen_at_ms 를 읽지 않는다(코드가 SSOT)", "last_seen_at_ms" not in allmine and "last_seen_at_ms" not in list_k)
    # 열거 값
    text_js = mine["peers-text.js"]
    statuses = set(re.findall(r'=> "(connected|no_response|unknown|revoked|confirming)"', pr)) | ({"revoked"} if '"revoked"' in pr else set())
    check("카드 상태 값 5개 = 코어 peers.list status · 화면이 모두 구분", statuses == {"connected", "no_response", "unknown", "revoked", "confirming"} and
          all(("'%s'" % s) in text_js for s in ("connected", "no_response", "revoked", "confirming")), statuses)
    wake_rs = read(CORE / "peers" / "wake.rs")
    outcomes = set(re.findall(r'"(connected|powered_no_session|no_signal|unknown)"', wake_rs))
    check("깨우기 결과 4값 = 코어 wake.rs · 화면이 모두 구분", outcomes == {"connected", "powered_no_session", "no_signal", "unknown"} and
          all(("'%s'" % o) in text_js for o in ("connected", "powered_no_session", "no_signal")), outcomes)
    jr = read(CORE / "peers" / "pairing" / "joiner.rs")
    jphases = set(re.findall(r'=> "([a-z_]+)",', jr.split("impl JoinerPhase")[1].split("fn terminal")[0]))
    check("조이너 단계 = 코어 JoinerPhase · 화면이 모두 다룬다", jphases == {"connecting", "need_code", "checking", "approval", "waiting_peer", "done", "failed"} and
          all(("'%s'" % p) in mine["peers-join.js"] for p in jphases), jphases)
    hr = read(CORE / "peers" / "pairing" / "host.rs")
    hphases = set(re.findall(r'=> "([a-z_]+)",', hr.split("impl HostPhase")[1].split("pub(crate) struct Session")[0])) | {"waiting", "locked", "idle"}
    check("호스트 단계 = 코어 HostPhase + waiting·locked·idle · 화면이 모두 다룬다", {"waiting", "locked", "idle", "connected", "checking", "approval", "committing"} == hphases and
          all(("'%s'" % p) in mine["peers-host.js"] for p in hphases), hphases)
    check("호스트 결과(last.result) approved·expired·rejected·cancelled = 코어 PairingResult", all(('"%s"' % r) in read(CORE / "peers" / "types.rs") and ("'%s'" % r) in mine["peers-host.js"] for r in ("approved", "expired", "rejected", "cancelled")))
    check("연결 받기 오류 값 no_address·ports_taken = 코어", '"no_address"' in read(CORE / "peers" / "mod.rs") and '"ports_taken"' in read(CORE / "peers" / "mod.rs") and "'no_address'" in text_js)
    check("열쇠 상태 not_created·ready·unreadable = 코어 list_value", all(('"%s"' % k) in pr and ("'%s'" % k) in allmine for k in ("not_created", "ready", "unreadable")))
    check("권한 순위 표(N-12): view < relay < control 정수 · 문자열 비교 없음", "RANK = { none: 0, view: 1, relay: 2, control: 3 }" in text_js and not re.search(r"perm[a-z_]*\s*[<>]=?\s*'", strip_comments(allmine)))

    # 오버레이
    css = read(UI / "style.css")
    dlg = read(UI / "peers-dialog.js").split("*/", 1)[1]
    check("오버레이: CSS 에 고정 위치 덮개가 없다(표준 dialog 만)", "position: fixed" not in css and "position:fixed" not in css and "inset: 0" not in css)
    check("오버레이: 대화상자는 닫을 때 DOM 에서 뺀다 · 숨김·inert·pointer-events 없음", "removeChild(dlg)" in dlg and "style.display" not in dlg and "inert" not in dlg and "pointer-events" not in dlg)
    check("오버레이: 대화상자를 만드는 곳은 peers-dialog.js 하나", [f for f in NEW_JS if "h('dialog'" in mine[f]] == ["peers-dialog.js"])
    check("[연결] 기본 초점 금지가 대화상자 도우미에 있다(§6.5)", "el === buttons.connect && !restoring" in dlg)

    # 원문 문구
    spec = plain(read(REPO / "docs" / "r5" / "PAIRING-SPEC.md"))
    f03 = plain(read(REPO / "docs" / "plan" / "03-features.md"))
    plan = plain(read(REPO / "docs" / "r5" / "MASTERPLAN-R5.md"))
    # R13 T-B3: 글자는 코어 문구 표(dash_peers.rs)에 있다 - 한국어 열이 03·PAIRING-SPEC 원문과 같아야 하고 peers-text.js 는 그 키를 부른다(큰따옴표만 작은따옴표)
    sys.path.insert(0, str(REPO))
    from tests.r13.table_ko import KO as _KO  # noqa: E402
    js_text = "\n".join(v for k, v in _KO.items() if k.startswith("dash.peers."))
    check("표의 dash.peers.* 문구는 모두 peers-text.js 가 부른다(죽은 줄 0 — 점이 든 키는 끝 조각으로)", all(k.split(".")[-1] in text_js for k in _KO if k.startswith("dash.peers.")), [k for k in _KO if k.startswith("dash.peers.") and k.split(".")[-1] not in text_js])

    def same(label, phrase, source, src_name):
        check("원문 대조 %s (%s)" % (label, src_name), phrase in source and phrase in js_text, phrase[:80])

    same("두 화면 대조 문구", "상대 PC 화면에도 승인 창이 떠 있고, 두 화면의 확인 값 8글자가 서로 같을 때만 [연결] 을 누르세요(지문은 참고용). 상대 PC 가 '연결하지 못했습니다' 화면이라면 [거절] 하세요.", spec, "§6.5")
    # T10 F-1(N-05): 옛 기준(정적 지문 비교를 단독 조건으로)이 화면 글자·사양 어디에도 남지 않는다.
    old_compare = "이쪽 '상대 지문' 이 그쪽 '이 PC 지문' 과 같을 때만"
    check("F-1 옛 지문 대조 문구가 화면 글자·사양 §6.5 에 없다", old_compare not in js_text and old_compare not in spec)
    same("권한 문구 앞부분", "이 기기를 연결하면 그 기기가 이 PC 의 상태를 볼 수 있습니다.", spec, "§6.5")
    same("권한 문구 끝", "화면을 보거나 파일을 가져가는 기능은 없습니다.", spec, "§6.5")
    same("CGNAT 경고", "이 주소는 사설망이 아니라 공유 주소 공간(예: Tailscale)입니다. 이 기기에서만 허용합니다", f03, "F-05.6")
    same("로그인 대기", "이 PC 는 로그인해야 pcdeck 이 응답합니다. 로그인 없이 연결하려면 별도 서비스 설치가 필요한데 지금 버전은 제공하지 않습니다", f03, "F-05.16")
    same("메인 표시", "메인으로 표시는 이 PC 화면의 이름표입니다. 다른 PC 를 대신 관리하는 서버가 되지는 않습니다.", f03, "F-05.17")
    same("메인 표시 2", "직접 다시 연결(페어링) 해야 합니다", f03, "F-05.17")
    same("깨우기 부분 성공", "켜졌지만 로그인 대기 — 로그인하면 pcdeck 이 연결됩니다", f03, "F-05.8")
    same("깨우기 실패", "90초 안에 켜짐을 확인하지 못했습니다", f03, "F-05.8")
    check("원문 대조 F-05.9 제약 세 가지(WoL 설정 · 같은 네트워크의 켜진 pcdeck PC · 무선 보장 안 됨)",
          all(p in f03 for p in ("깨우기(WoL) 설정이 켜져 있어야 하고", "같은 네트워크에 켜진 pcdeck PC 가 필요하며", "무선 연결은 보장되지 않는다")) and
          all(p in js_text for p in ("깨우기(WoL) 설정이 켜져 있어야 하고", "같은 네트워크에 켜진 pcdeck PC 가 필요하며", "무선 연결은 보장되지 않습니다")))
    check("원문 대조 F-05.15 상태 이름 4개", all(p in f03 and p in _KO.values() for p in ("연결됨", "응답 없음", "연결 해제됨")) and "켜짐 · 로그인 대기" in f03 and "켜짐 · 로그인 대기" in _KO.values())
    check("원문 대조 시계 차이 (§13)", "두 PC 의 시계가 N분 다릅니다 — Windows 시간 동기화를 확인하세요" in spec and
          "두 PC 의 시계가 {n}분 다릅니다 — Windows 시간 동기화를 확인하세요" in js_text)
    same("열쇠를 읽을 수 없음", "기기 열쇠를 읽을 수 없습니다 — 이 PC 와 연결된 기기들은 이 PC 를 더 이상 알아보지 못합니다. 새 열쇠를 만들면 모든 기기를 다시 연결해야 합니다", spec, "§3.1")
    same("새 열쇠 확인", "모든 연결 기기를 다시 연결해야 합니다 — 계속할까요?", spec, "§12.3")
    same("같은 공유기 '개인' 안내", "집 네트워크를 '개인' 으로 바꾸면 카페 같은 공용 망에서는 열리지 않습니다", spec, "§4.6")
    same("방화벽 고치는 길", "Windows 방화벽이 pcdeck 의 연결 받기를 막고 있을 수 있습니다. 한 번 막히면 Windows 가 다시 묻지 않습니다 — 관리자 계정으로 Windows 보안 → 방화벽 및 네트워크 보호 → '방화벽에서 앱 허용' 에서 pcdeck 을 허용하세요(이 PC 의 네트워크가 '공용' 이면 '공용' 칸도)", spec, "§11")
    check("원문 대조 \"이 PC 는 <기기> 를 볼 수 있지만 <기기> 는 이 PC 에 연결하지 못합니다(이 PC 의 방화벽)\" (§11)",
          "이 PC 는 <기기> 를 볼 수 있지만 <기기> 는 이 PC 에 연결하지 못합니다(이 PC 의 방화벽)" in spec and "이 PC 는 {name} 를 볼 수 있지만 {name} 는 이 PC 에 연결하지 못합니다(이 PC 의 방화벽)" in js_text)
    check("원문 대조 대기 꼬리표 \"이 PC: K7QD\" · \"대기 중인 PC · K7QD\" (§5.1)", "\"이 PC: K7QD\"" in spec and "\"대기 중인 PC · K7QD\"" in spec and "이 PC: {tag}" in js_text and "대기 중인 PC · {tag}" in js_text)
    check("원문 대조 인증 전 이름 꼬리표 \"(확인 안 된 이름)\" (§21)", "(확인 안 된 이름)" in spec and _KO["dash.peers.unverified_name"] == "(확인 안 된 이름)")
    check("원문 대조 권한 3칸 이름(보기만 / 깨우기 대행까지 / 제어까지) (§6.2 P4 · TD-8)", "보기만 / 깨우기 대행까지 / 제어까지" in spec and
          (_KO["dash.peers.perm.view"], _KO["dash.peers.perm.relay"], _KO["dash.peers.perm.control"]) == ("보기만", "깨우기 대행까지", "제어까지"))
    check("원문 대조 \"연결이 확인되지 않았습니다\" 계열 — 확인 중 1분(§6.2 P5 · §4.6 O-4)", "1분 안에 실패하면 `revoked`".replace("`", "") in spec and "1분 안에 확인되지 않으면" in js_text)
    check("N-06: 호스트 경고는 \"다른 PC(<출발 주소>)\"", "\"다른 PC(<출발 주소>)\"" in spec and "누군가 잘못된 코드를 입력했습니다 — 다른 PC({addr})" in js_text)
    check("C-2: 승인 단계 실패 경고 \"코드는 맞았지만 연결이 승인되지 않았습니다\"", "코드는 맞았지만 연결이 승인되지 않았습니다" in spec and "코드는 맞았지만 연결이 승인되지 않았습니다" in js_text)
    # 코어가 주는 문구는 화면이 복사하지 않는다(코어 문구가 바뀌어도 화면이 따른다)
    # R13 T-B4a: 코어 문구의 원본은 문구 표(resp_peers.rs) — 한국어 열에서 읽는다
    core_texts = [_KO[k] for k in ("peers.joiner_fail", "peers.duplicate_tag", "peers.empty_list")]
    check("조이너 실패·N-07 흉내 경고·빈 목록 문구는 화면 파일에 복사돼 있지 않다(본체 값 그대로)", all(t[:20] not in allmine for t in core_texts), [t[:20] for t in core_texts])
    check("MASTERPLAN 행: \"상대 글자는 textContent/dom.h({text}) 만, 인증 전 이름 '(확인 안 된 이름)'\"", "상대 글자는 textContent/dom.h({text}) 만" in plan)
    # 다리
    br = read(APP / "dashboard" / "bridge.rs")
    pj = read(APP / "dashboard" / "peers_job.rs")
    check("다리: 내 기기 명령은 모두 작업 스레드 · events·fast_poll 은 대시보드에서 거부", "JobCommand::Peers(request.command)" in br and
          "PeersCommand::Events => Some(" in pj and "PeersCommand::SetFastPoll { .. } => Some(" in pj)
    check("다리: 대시보드 창 열고 닫을 때 본체가 빠른 상태 확인을 켜고 끈다", "peers_job::dashboard_opened()" in read(APP / "dashboard" / "mod.rs") and "peers_job::dashboard_closed()" in read(APP / "dashboard" / "mod.rs"))


# ---------------- 음성 대조군 ----------------

def negative_control(C, node):
    base = pathlib.Path(tempfile.mkdtemp(prefix="pcdeck-r5t7a-neg-"))
    sys.path.insert(0, str(REPO))
    from tests.r2 import hygiene  # noqa: E402  R-018
    hygiene.own(base)
    try:
        cases = (
            ("대화상자를 빼는 줄", "peers-dialog.js", "if (dlg.parentNode) dlg.parentNode.removeChild(dlg);", ""),
            ("N-07 막는 줄(고를 수 없는 항목에 단추)", "peers-join.js", "if (c.selectable === true) {", "if (true) {"),
            ("[연결] 초점 금지 줄", "peers-dialog.js", "if (el && el === buttons.connect && !restoring) el = null;", ""),
            ("닫은 조이너를 되살리지 않는 줄", "peers-join.js", "    if (live) st.dismissed = true;\n", ""),
            ("보낸 코드를 입력 칸에서 지우는 줄", "peers-join.js", "    input.value = ''; // I-P1 — 보낸 뒤 입력 칸에 남기지 않는다\n", ""),
            ("코드를 한 곳에만 넣는 줄(data- 로 새면)", "peers-host.js", "id: 'peers-code', text: X.fmtCode(st.code) }",
             "id: 'peers-code', text: X.fmtCode(st.code), data: { v: st.code } }"),
        )
        for name, f, old, new in cases:
            dest = base / re.sub(r"[^\w]+", "_", name)
            shutil.copytree(UI, dest / "ui" / "dashboard")
            shutil.copytree(REPO / "tests" / "r3", dest / "tests" / "r3", ignore=shutil.ignore_patterns("__pycache__"))
            body = read(dest / "ui" / "dashboard" / f)
            if old not in body:
                C.check("음성 대조군 준비(%s)" % name, False, "바꿀 줄을 못 찾음")
                continue
            (dest / "ui" / "dashboard" / f).write_text(body.replace(old, new), encoding="utf-8", newline="")
            code, out, err = run_node(node, dest)
            C.check("음성 대조군: %s 을 망가뜨리면 동작 시험이 실패한다" % name, "FAIL " in out or code != 0, (out[-200:] + err[-200:]))
        bad = read(UI / "peers.js").replace("h('strong', { class: 'peers-name', text: d.name })",
                                            "(function () { const s = h('strong', { class: 'peers-name' }); s.innerHTML = d.name; return s; })()")
        C.check("음성 대조군: §21 정적 검사가 이름을 innerHTML 로 넣는 사본을 잡는다", "innerHTML" in markup_hits(bad) and not markup_hits(read(UI / "peers.js")))
        C.check("음성 대조군: §21 정적 검사가 setAttribute('href', 상대 값) 를 잡는다", markup_hits("a.setAttribute('href', d.name);") == ["setAttribute('href'"])
    finally:
        hygiene.release(base)


def self_test(allow_no_node):
    C = Checks()
    static_checks(C)
    node = find_node()
    if node is None:
        C.check(NEEDS_NODE_MSG, allow_no_node, "node --version 실패")
        return C
    code, out, err = run_node(node, REPO)
    for ln in [ln for ln in out.splitlines() if ln.startswith(("PASS ", "FAIL "))]:
        C.results.append({"name": ln[5:], "ok": ln.startswith("PASS "), "detail": ""})
        print(ln, flush=True)
    m = re.search(r"NODE-RESULT pass=(\d+) fail=(\d+)", out)
    C.check("동작 자기 시험 실행이 끝까지 감(종료 코드 0, 결과 줄 있음)", code == 0 and m is not None and int(m.group(2)) == 0, (out[-300:] + err[-300:]))
    negative_control(C, node)
    return C


# ---------------- 진짜 앱 ----------------

OVERLAY_JS = ("(function(){var t=Array.from(document.querySelectorAll('a[href],button,input,select,summary')).filter(function(e){var r=e.getBoundingClientRect();"
              "return r.width>8&&r.height>8&&r.top>=0&&r.bottom<=innerHeight&&r.left>=0&&r.right<=innerWidth;});"
              "var b=t.filter(function(e){var r=e.getBoundingClientRect();var top=document.elementFromPoint(r.left+r.width/2,r.top+r.height/2);"
              "return top&&!e.contains(top)&&!top.contains(e)&&getComputedStyle(e).pointerEvents!=='none';});"
              "return JSON.stringify({checked:t.length,blocked:b.length,names:b.map(function(e){return e.textContent.trim().slice(0,25);})});})()")


# 열린 대화상자의 단추(이름 목록)가 모두 창 안에 보이는가
IN_VIEW_JS = ("(function(){var want=%s;var bs=Array.from(document.querySelectorAll('dialog button'));return want.every(function(n){"
              "var b=bs.filter(function(x){return x.textContent===n;})[0];if(!b)return false;var r=b.getBoundingClientRect();"
              "return r.width>0&&r.height>0&&r.top>=0&&r.bottom<=innerHeight&&r.left>=0&&r.right<=innerWidth;});})()")

# 페이지 안 가짜 다리: peers.*·pairing.* 만 가로채 본체에 보내지 않는다(그 밖의 명령은 진짜 다리로)
FAKE_BRIDGE_JS = (
    "(function(){if(window.__origCall)return 1;window.__origCall=PC.bridge.call;"
    "var idleH={phase:'idle',tag:null,tailscale:false,expires_in_ms:null,wrong_count:0,locked_remaining_ms:null,source:null,approval:null,last:null};"
    "var idleJ={phase:'idle',peer:null,approval:null,fail:null,fail_text:null,device_id:null,shared_address_warning:false};"
    "var code={code:'482913',tag:'K7QD',expires_in_ms:120000,tailscale:false};"
    "var dup='\\uac19\\uc740 \\ud45c\\uc2dc\\ub97c \\uac00\\uc9c4 PC \\uac00 \\ub458 \\uc788\\uc2b5\\ub2c8\\ub2e4';"
    "window.__fk={host:idleH,joiner:idleJ,sent:[]};"
    "PC.bridge.call=function(cmd,args,ms){if(!/^(peers|pairing)\\./.test(cmd))return window.__origCall(cmd,args,ms);var f=window.__fk;f.sent.push(cmd);"
    "switch(cmd){case 'peers.list':return Promise.resolve({self:{device_id:null,fingerprint:null,name:null,is_hq:false,key_state:'not_created',replace_offered:false},"
    "listen:{open:false,port:46410,lan_enabled:false,error:null},devices:[]});"
    "case 'pairing.status':return Promise.resolve({host:f.host,joiner:f.joiner});"
    "case 'pairing.start_host':f.host={phase:'waiting',tag:'K7QD',tailscale:false,expires_in_ms:120000,wrong_count:0,locked_remaining_ms:null,source:null,approval:null,last:null};return Promise.resolve(code);"
    "case 'pairing.current_code':case 'pairing.new_code':return Promise.resolve(code);"
    "case 'pairing.discover':return Promise.resolve({candidates:[{address:'192.0.2.10:46410',tag:'K7QD',selectable:true,warning:null},"
    "{address:'192.0.2.20:46410',tag:'ZZ22',selectable:false,warning:dup},{address:'192.0.2.21:46410',tag:'ZZ22',selectable:false,warning:dup}],empty_text:''});"
    "default:return Promise.resolve({});}};return 1;})()")


B_ARGS = ["--test-harness", "--fake-data=normal", "--no-hotkeys"]
STARTED_RE = re.compile(r"peers started .*mode=loopback build=PCDECK_APP_TEST_LOOPBACK_BUILD ip=(127\.78\.\d{1,3}\.\d{1,3}) discover_peers=(\d+)")
CHECK_RE = re.compile(r"peers loopback-check blocked_non_loopback=(\d+) external_sockets=(\S+)")

# 내 기기 탭의 기기 카드(첫 카드) 상태: 코어 status · 화면 배지 키 · 배지 글자
CARD_JS = ("(function(){var li=document.querySelector('#peers-devices li.peers-device');if(!li)return JSON.stringify(null);"
           "var b=li.querySelector('.peers-state');return JSON.stringify({status:li.dataset.status,id:li.dataset.deviceId,"
           "state:b?b.dataset.state:null,label:b?b.textContent:null});})()")


def click_text(dash, text, scope="dialog"):
    """`scope` 안에서 글자가 정확히 `text` 인 단추를 누른다(진짜 click — 화면 처리기를 지난다). 반환 = 눌렀는가."""
    return dash.ev("(function(){var b=Array.from(document.querySelectorAll('%s button')).filter(function(x){return x.textContent===%s&&!x.disabled;})[0];"
                   "if(!b)return false;b.click();return true;})()" % (scope, json.dumps(text, ensure_ascii=True))) is True


def own_sockets(pids):
    """`netstat -ano` (읽기 전용)에서 이 PID 들의 TCP·UDP 줄 → [(proto, local, remote, pid)]."""
    rows = []
    for proto in ("TCP", "UDP", "TCPv6", "UDPv6"):
        r = subprocess.run(["netstat", "-ano", "-p", proto], capture_output=True, text=True, encoding="ascii", errors="replace", check=False)
        for ln in r.stdout.splitlines():
            parts = ln.split()
            if len(parts) < 4 or parts[0].upper() not in ("TCP", "UDP"):
                continue
            pid = parts[-1]
            if pid.isdigit() and int(pid) in pids:
                rows.append((parts[0], parts[1], parts[2] if parts[0].upper() == "TCP" else "", int(pid)))
    return rows


def is_loopback_endpoint(ep):
    host = ep.rsplit(":", 1)[0].strip("[]")
    return host.startswith("127.") or host == "::1"


def open_devices(app, Dash):
    app.command("set capture_exclude=0", settle=1.0)
    dash = Dash(app)
    n0 = len(app.events_lines())
    app.command("dashboard open devices", settle=0.5)
    ok = app.wait_event("dashboard-page-loaded", timeout=25, since=n0) is not None
    ok2, _ = dash.wait_js("document.getElementById('peers-self-card')!==null&&!document.getElementById('peers-self-card').hidden", True, timeout=25)
    return dash, ok and ok2


def mode_b(C, report, exe, shots, apps, App, Dash, snap):
    """두 인스턴스(시험 모드 + 기능 켠 exe) 루프백 페어링을 화면 경로로. 앱이 루프백 진입점을 알리지 않으면 BLOCKED(송신 0 — 누르지 않음)."""
    check = C.check
    name = "B 두 인스턴스 루프백 페어링 — 화면 경로"

    def shot(app, file):
        if not shots:
            return None
        w = app.window("pcdeck-dashboard")
        if not w:
            return None
        p = shots / file
        snap.shot(w, p)
        return str(p)

    if not exe.exists():
        C.blocked(name, "기능 켠 exe 가 없다: %s (cargo build -j 2 -p pcdeck --features test-loopback)" % exe)
        return
    host = App(exe, "r5-t7c-host", B_ARGS)
    apps.append(host)
    host.start()
    ln = host.wait_event("peers ", timeout=25)
    m = STARTED_RE.search(ln or "")
    if not m:
        C.blocked(name, "이 exe 는 시험 모드에서 루프백 내 기기 진입점을 알리지 않는다(test-loopback 기능 꺼진 빌드) — [새 기기 추가]·[연결할 기기 찾기]를 "
                        "누르면 실제 주소 bind·LAN 방송이 일어나므로 누르지 않았다. 시작 줄: %s" % (ln or "없음"))
        return
    host_ip = m.group(1)
    join = App(exe, "r5-t7c-join", B_ARGS, env_extra={"PCDECK_TEST_LOOPBACK_PEERS": host_ip})
    apps.append(join)
    join.start()
    jm = STARTED_RE.search(join.wait_event("peers started", timeout=25) or "")
    join_ip = jm.group(1) if jm else None
    report["b_addresses"] = {"host": host_ip, "join": join_ip}
    check("B0 두 인스턴스 모두 루프백 진입점(기능 표시) · 127.78 대역 서로 다른 주소 · 조이너만 발견 대상 1개",
          jm is not None and join_ip != host_ip and m.group(2) == "0" and jm.group(2) == "1", (host_ip, join_ip, m.group(2), jm and jm.group(2)))
    hd, ok_h = open_devices(host, Dash)
    jd, ok_j = open_devices(join, Dash)
    check("B0 두 대시보드 내 기기 탭 열림 · 새 홈 = 열쇠 없음", ok_h and ok_j and
          ((hd.call("peers.list").get("ok") or {}).get("self") or {}).get("key_state") == "not_created")

    # B1 호스트 [새 기기 추가] → 코드
    hd.ev("document.getElementById('peers-host-start').click();1")
    t0 = time.monotonic()
    code_txt = None
    while time.monotonic() - t0 < 20 and not code_txt:
        v = hd.ev("(function(){var e=document.getElementById('peers-code');return e&&/^\\d{3} \\d{3}$/.test(e.textContent)?e.textContent:'';})()")
        code_txt = v if isinstance(v, str) and v else None
        if not code_txt:
            time.sleep(0.4)
    hl = hd.call("peers.list").get("ok") or {}
    listen = hl.get("listen") or {}
    port = listen.get("port")
    check("B1 호스트 [새 기기 추가] → 코드 6자리 표시 · 수신 소켓 열림(루프백 주소)", bool(code_txt) and listen.get("open") is True and isinstance(port, int), listen)
    code = (code_txt or "").replace(" ", "")
    report["b_shot_host_code"] = shot(host, "t7c-host-code.png")

    # B2 조이너 [연결할 기기 찾기] — 화면이 발견(약 6초)을 시작한 동안 peers.list 가 기다리지 않는다(with_peers 잠금 — T7a 보고 #8)
    # 한 번의 eval 안에서: 단추 클릭(화면이 발견을 바로 시작) → 곧바로 peers.list → 응답이 온 순간의 왕복 ms 와 "찾는 중" 여부를 함께
    # 기록한다(하네스 eval 지연과 무관 — 판정이 페이지 안 시각만으로 끝난다)
    key = "__b2_%d" % time.time_ns()
    jd.ev("window.%(k)s=null;document.getElementById('peers-join-open').click();"
          "var %(k)s_s=document.getElementById('peers-join-search');var %(k)s_b=!!(%(k)s_s&&%(k)s_s.textContent.indexOf('찾는 중')>=0);"
          "var %(k)s_t=performance.now();PC.bridge.call('peers.list',null,20000).then(function(v){var e=document.getElementById('peers-join-search');"
          "window.%(k)s=JSON.stringify({ms:performance.now()-%(k)s_t,before:%(k)s_b,after:!!(e&&e.textContent.indexOf('찾는 중')>=0),ok:!!(v&&v.self)});},"
          "function(e){window.%(k)s=JSON.stringify({err:e});});1" % {"k": key})
    lst = jd.result(key)
    report["b_list_during_discover"] = lst
    check("B2 발견 중 peers.list 응답이 발견을 기다리지 않는다(< 1500 ms · 보낼 때·받을 때 모두 아직 찾는 중 — 페이지 안 판정)",
          isinstance(lst.get("ms"), (int, float)) and lst["ms"] < 1500 and lst.get("ok") is True and lst.get("before") is True and lst.get("after") is True, lst)
    t0 = time.monotonic()
    cands = None
    while time.monotonic() - t0 < 20 and not isinstance(cands, list):
        cands = jd.ev("(function(){var e=document.getElementById('peers-join-search');if(e&&e.textContent.indexOf('찾는 중')>=0)return null;"
                      "return JSON.stringify(Array.from(document.querySelectorAll('#peers-cands li')).map(function(li){return {t:li.textContent.slice(0,80),b:li.querySelectorAll('button').length};}));})()")
        if not isinstance(cands, list):
            time.sleep(0.5)
    report["b_candidates"] = cands
    check("B2 발견 목록(루프백 유니캐스트): 호스트 한 줄 · 고를 수 있음(단추 1)", isinstance(cands, list) and len(cands) == 1 and cands[0].get("b") == 1, cands)

    # B3 [주소 직접 입력] → [이 주소로 연결]
    addr = "%s:%s" % (host_ip, port)
    jd.ev("(function(){var i=document.getElementById('peers-manual');i.value=%s;i.dispatchEvent(new Event('input',{bubbles:true}));})();1" % json.dumps(addr))
    go_on = jd.ev("document.getElementById('peers-manual-go').disabled") is False
    jd.ev("document.getElementById('peers-manual-go').click();1")
    ok, _ = jd.wait_js("document.getElementById('peers-code-input')!==null", True, timeout=20)
    check("B3 조이너 [주소 직접 입력] %s → [이 주소로 연결] → 코드 입력 칸" % addr, go_on and ok)

    # B4 코드 입력 → [확인]
    jd.ev("(function(){var i=document.getElementById('peers-code-input');i.value=%s;})();1" % json.dumps(code))
    pressed = click_text(jd, "확인")
    ok_j, _ = jd.wait_js("document.getElementById('peers-approve-confirm')!==null", True, timeout=25)
    ok_h, _ = hd.wait_js("document.getElementById('peers-approve-confirm')!==null", True, timeout=25)
    cv_h = hd.ev("document.getElementById('peers-approve-confirm').textContent")
    cv_j = jd.ev("document.getElementById('peers-approve-confirm').textContent")
    report["b_confirm"] = {"host": cv_h, "join": cv_j}
    check("B4 코드 [확인] → 양쪽 승인 창 · 세션 확인 값이 같다", pressed and ok_j and ok_h and isinstance(cv_h, str) and
          re.fullmatch(r"[A-Z2-9]{4} [A-Z2-9]{4}", cv_h or "") is not None and cv_h == cv_j, (cv_h, cv_j))
    gone = hd.ev("document.getElementById('peers-code')===null&&document.body.textContent.indexOf(%s)<0" % json.dumps(code_txt or "?"))
    check("B4 호스트 승인 창에는 코드가 없다(I-P1) · 처음 초점 = 권한 '보기만'", gone is True and
          hd.ev("document.activeElement.type+':'+document.activeElement.value") == "radio:view" and
          jd.ev("document.activeElement.type+':'+document.activeElement.value") == "radio:view")
    report["b_shot_host_approval"] = shot(host, "t7c-host-approval.png")
    report["b_shot_join_approval"] = shot(join, "t7c-join-approval.png")

    # B5 양쪽 [연결]
    c1 = click_text(hd, "연결")
    c2 = click_text(jd, "연결")
    check("B5 양쪽 승인 창 [연결] 누름", c1 and c2, (c1, c2))

    # B6 카드 상태 전이 → 양쪽 "연결됨"(빠른 상태 확인 30초 · 필요하면 [다시 확인] 으로 당긴다)
    seen = {"host": [], "join": []}
    last_pull = 0.0
    t0 = time.monotonic()
    done = False
    while time.monotonic() - t0 < 120 and not done:
        states = {}
        for side, d in (("host", hd), ("join", jd)):
            c = d.ev(CARD_JS)
            states[side] = c
            if isinstance(c, dict) and (not seen[side] or seen[side][-1] != c.get("status")):
                seen[side].append(c.get("status"))
        done = all(isinstance(states[s], dict) and states[s].get("status") == "connected" and states[s].get("label") == "연결됨" for s in states)
        if not done and time.monotonic() - last_pull > 8:
            for side, d in (("host", hd), ("join", jd)):
                c = states.get(side)
                if isinstance(c, dict) and c.get("id"):
                    d.ev("(function(){var b=document.getElementById('peers-refresh-%s');if(b&&!b.disabled)b.click();})();1" % c["id"])
            last_pull = time.monotonic()
        if not done:
            time.sleep(1.0)
    report["b_card_transitions"] = seen
    check("B6 양쪽 카드 \"연결됨\"(상태 전이 기록)", done, seen)
    dlg = (hd.ev("document.querySelectorAll('dialog').length"), jd.ev("document.querySelectorAll('dialog').length"))
    if dlg != (0, 0):
        for d in (hd, jd):
            click_text(d, "닫기")
        time.sleep(0.5)
    report["b_shot_host_connected"] = shot(host, "t7c-host-connected.png")
    report["b_shot_join_connected"] = shot(join, "t7c-join-connected.png")

    # B7 송신 0: 두 앱 프로세스의 TCP·UDP 소켓이 모두 루프백(연결된 상태에서 — netstat 읽기 전용)
    socks = own_sockets({host.pid, join.pid})
    outside = [s for s in socks if not is_loopback_endpoint(s[1]) or (s[2] and not is_loopback_endpoint(s[2]) and s[2] not in ("0.0.0.0:0", "[::]:0", "*:*"))]
    report["b_sockets"] = socks
    check("B7 연결된 동안 두 앱의 소켓은 모두 루프백(netstat) · 소켓 1개 이상", len(socks) > 0 and outside == [], outside or len(socks))

    # B8 조이너 [연결 끊기] → 확인 → 양쪽 "연결 해제됨"
    jc = jd.ev(CARD_JS)
    did = jc.get("id") if isinstance(jc, dict) else None
    jd.ev("(function(){var b=document.getElementById('peers-revoke-%s');if(b)b.click();})();1" % did)
    ok, _ = jd.wait_js("document.querySelectorAll('dialog').length", 1, timeout=10)
    c3 = click_text(jd, "연결 끊기")
    t0 = time.monotonic()
    end = {}
    while time.monotonic() - t0 < 60:
        end = {"host": hd.ev(CARD_JS), "join": jd.ev(CARD_JS)}
        for side in end:
            c = end[side]
            if isinstance(c, dict) and seen[side][-1:] != [c.get("status")]:
                seen[side].append(c.get("status"))
        if all(isinstance(c, dict) and c.get("status") == "revoked" for c in end.values()):
            break
        time.sleep(1.0)
    report["b_card_transitions"] = seen
    check("B8 조이너 [연결 끊기] → 확인 → 양쪽 카드 \"연결 해제됨\"", ok and c3 and all(isinstance(c, dict) and c.get("status") == "revoked" and c.get("label") == "연결 해제됨"
                                                                         for c in end.values()), (end, seen))
    report["b_shot_join_revoked"] = shot(join, "t7c-join-revoked.png")
    blocked = hd.ev(OVERLAY_JS)
    check("B8 오버레이 점검: 끝난 뒤 호스트 내 기기 탭 가려진 단추 0", isinstance(blocked, dict) and blocked.get("blocked") == 0, blocked)

    # B9 두 앱 정상 종료 · 루프백 밖 시도 0 · 루프백 밖 소켓 0 · 기록에 코드 없음
    for side, a in (("host", host), ("join", join)):
        code_q = a.quit()
        ev = a.events_text()
        cm = CHECK_RE.search(ev)
        # 코드가 든 줄 — 시험 자신이 `dashboard eval` 로 입력 칸에 넣은 글자의 메아리 줄(하네스 제어 기록)은 앱 기록이 아니므로 뺀다
        pat = re.compile(r"(?<!\d)%s(?!\d)" % re.escape(code)) if code else None
        own_echo = ('command "dashboard eval ',)  # app/test_control.rs: log(format!("command {:?}", …)) — 하네스가 보낸 명령의 메아리
        leaked = [ln[:160] for ln in ev.splitlines() if pat and pat.search(ln) and not any(e in ln for e in own_echo)]
        echoes = sum(1 for ln in ev.splitlines() if pat and pat.search(ln)) - len(leaked)
        report["b_code_lines_%s" % side] = {"app_lines": leaked[:3], "harness_echo_lines": echoes}
        check("B9 %s 정상 종료(0) · 멈출 때 기록: 루프백 밖 시도 0 · 루프백 밖 소켓 0 · events.log 에 코드 없음(시험 입력 메아리 제외)" % side,
              code_q == 0 and cm is not None and cm.group(1) == "0" and cm.group(2) == "0" and not leaked,
              (code_q, cm and cm.groups(), leaked[:2], echoes))


def main_app(exe, out, shots, loopback_exe=None):
    sys.path.insert(0, str(REPO))
    sys.path.insert(0, str(REPO / "tests" / "r1"))
    from tests.r1.winlib import App  # noqa: E402
    from tests.r1 import winlib  # noqa: E402
    from tests.r2 import common  # noqa: E402
    from tests.r2.common import Dash  # noqa: E402
    import snap  # noqa: E402  tests/r1/snap.py — PNG 저장(표준 라이브러리)

    common.setup_utf8()
    winlib.set_dpi_aware()
    C = Checks()
    check = C.check
    report = {}
    exe = pathlib.Path(exe).resolve()
    check("(전제) 시험 exe 가 있다(절대 경로)", exe.exists() and exe.is_absolute(), exe)
    shots = pathlib.Path(shots) if shots else None
    if shots:
        shots.mkdir(parents=True, exist_ok=True)
    apps = []

    def shot(app, name):
        if not shots:
            return None
        w = app.window("pcdeck-dashboard")
        if not w:
            return None
        path = shots / name
        snap.shot(w, path)
        return str(path)

    try:
        app = App(exe, "r5-t7a-a", ["--test-harness", "--fake-data=normal", "--no-hotkeys"])
        app.start()
        apps.append(app)
        # 스크린샷이 대시보드를 잡게(캡처 제외 끔 — 시험 홈 설정, AC-44 대조군과 같은 방법)
        app.command("set capture_exclude=0", settle=1.0)
        dash = Dash(app)
        n0 = len(app.events_lines())
        app.command("dashboard open devices", settle=0.5)
        check("A1 대시보드 열림 · 페이지 로드", app.wait_event("dashboard-open generation", timeout=20, since=n0) is not None and
              app.wait_event("dashboard-page-loaded", timeout=20, since=n0) is not None)
        ok, _ = dash.wait_js("document.getElementById('panel-devices').hidden", False, timeout=20)
        check("A1 #devices 로 열면 내 기기 탭이 보인다 · 탭 단추 선택됨", ok and dash.ev("document.getElementById('tab-devices').getAttribute('aria-selected')") == "true")
        ok, _ = dash.wait_js("document.getElementById('peers-self-card')!==null&&!document.getElementById('peers-self-card').hidden", True, timeout=20)
        check("A1 카드가 그려진다(이 PC · 새 기기 연결 · 연결된 기기 · 연결 받기)", ok and dash.ev(
            "['peers-self-card','peers-pair-card','peers-devices-card','peers-listen-card'].every(function(i){var e=document.getElementById(i);return e&&!e.hidden;})") is True)
        fp = app.wait_event("dashboard-peers fast_poll=true", timeout=15, since=n0)
        check("A1 대시보드를 열면 본체가 빠른 상태 확인을 켠다(사양 §11)", fp is not None and "applied=true" in fp, fp)
        lst = dash.call("peers.list").get("ok") or {}
        report["list_new_home"] = lst
        check("A2 peers.list: 새 시험 홈 = 열쇠 없음 · 기기 0 · 수신 소켓 0 · LAN 받기 꺼짐",
              (lst.get("self") or {}).get("key_state") == "not_created" and lst.get("devices") == [] and
              (lst.get("listen") or {}).get("open") is False and (lst.get("listen") or {}).get("lan_enabled") is False, lst)
        stt = dash.call("pairing.status").get("ok") or {}
        check("A2 pairing.status: 호스트·조이너 모두 idle · 응답에 코드 칸 없음(I-P1)",
              (stt.get("host") or {}).get("phase") == "idle" and (stt.get("joiner") or {}).get("phase") == "idle" and "code" not in json.dumps(stt), stt)
        txt = dash.ev("document.getElementById('panel-devices').textContent")
        check("A2 화면: 열쇠 없음 안내 · 기기 없음 · 연결 받기 꺼짐 줄",
              isinstance(txt, str) and "아직 이 PC 의 기기 열쇠가 없습니다" in txt and "아직 연결한 기기가 없습니다." in txt and "지금은 연결을 받지 않습니다" in txt, (txt or "")[:300])
        boxes = dash.ev("JSON.stringify({lan:document.getElementById('peers-lan').checked,ts:document.getElementById('peers-tailscale').checked,"
                        "host:document.getElementById('peers-host-start').disabled,join:document.getElementById('peers-join-open').disabled})")
        check("A2 \"같은 공유기에서도 연결 받기\" 꺼짐 · \"Tailscale 주소로 받기\" 꺼짐 · 두 단추 켜짐", boxes == {"lan": False, "ts": False, "host": False, "join": False}, boxes)
        report["shot_tab"] = shot(app, "t7a-devices-tab.png")
        # 다리 거부(대시보드는 알림 대기열을 비우지 않는다)
        r1 = dash.call("peers.events")
        r2 = dash.call("peers.set_fast_poll", {"on": False})
        r3 = dash.call("peers.remote_power")
        check("A3 다리: peers.events · peers.set_fast_poll → UNSUPPORTED_TYPE · R5b 명령도 거부",
              (r1.get("err") or {}).get("code") == "UNSUPPORTED_TYPE" and (r2.get("err") or {}).get("code") == "UNSUPPORTED_TYPE" and
              (r3.get("err") or {}).get("code") == "UNSUPPORTED_TYPE", (r1, r2, r3))
        r4 = dash.call("pairing.enter_code", {"code": "12a456"})
        check("A3 다리: 인자 규칙은 코어(6자리 숫자) · 오류에 입력값 없음", (r4.get("err") or {}).get("code") == "INVALID_REQUEST" and "12a456" not in json.dumps(r4), r4)
        # 명령을 보내지 않는 대화상자: "같은 공유기에서도 연결 받기" 를 켜려 하면 안내 → [취소]
        dash.ev("(function(){var b=document.getElementById('peers-lan');b.checked=true;b.dispatchEvent(new Event('change',{bubbles:true}));})();1")
        ok, _ = dash.wait_js("document.querySelectorAll('dialog').length", 1, timeout=10)
        info = dash.ev("JSON.stringify({parent:document.querySelector('dialog').parentNode.tagName,open:document.querySelector('dialog').open,"
                       "active:document.activeElement.textContent,text:document.querySelector('dialog').textContent,lan:document.getElementById('peers-lan').checked})")
        check("A4 LAN 스위치 → 안내 대화상자(body · 열림 · 초점 [취소]) · 방화벽 [허용] 1회 · '개인' 안내 · 아직 꺼짐",
              ok and isinstance(info, dict) and info.get("parent") == "BODY" and info.get("open") is True and info.get("active") == "취소" and
              "[허용]" in info.get("text", "") and "'개인' 으로 바꾸면" in info.get("text", "") and info.get("lan") is False, info)
        report["shot_lan_dialog"] = shot(app, "t7a-lan-dialog.png")
        dash.ev("Array.from(document.querySelectorAll('dialog button')).filter(function(b){return b.textContent==='취소';})[0].click();1")
        time.sleep(0.5)
        check("A4 [취소] → 대화상자 DOM 0 · 스위치 꺼짐", dash.ev("document.querySelectorAll('dialog').length") == 0 and
              dash.ev("document.getElementById('peers-lan').checked") is False)
        lst2 = dash.call("peers.list").get("ok") or {}
        check("A4 [취소] 뒤 본체 LAN 받기 꺼짐 그대로 · 수신 소켓 0", (lst2.get("listen") or {}).get("lan_enabled") is False and (lst2.get("listen") or {}).get("open") is False, lst2.get("listen"))
        # 대화상자를 연 채 탭 이동
        dash.ev("(function(){var b=document.getElementById('peers-lan');b.checked=true;b.dispatchEvent(new Event('change',{bubbles:true}));})();1")
        dash.wait_js("document.querySelectorAll('dialog').length", 1, timeout=10)
        dash.ev("PC.main.show('home');1")
        time.sleep(0.4)
        check("A5 대화상자를 연 채 다른 탭으로 가면 DOM 에서 빠진다", dash.ev("document.querySelectorAll('dialog').length") == 0)
        dash.ev("PC.main.show('devices');1")
        time.sleep(0.8)
        blocked = dash.ev(OVERLAY_JS)
        report["overlay"] = blocked
        check("A5 오버레이 점검: 대화상자를 닫은 뒤 내 기기 탭의 가려진 단추 0", isinstance(blocked, dict) and blocked.get("blocked") == 0 and blocked.get("checked", 0) > 3, blocked)
        dash.ev("document.getElementById('tab-settings').click();1")
        ok, _ = dash.wait_js("document.getElementById('panel-settings').hidden", False, timeout=10)
        check("A5 다른 탭 단추가 눌린다", ok)
        dash.ev("document.getElementById('tab-devices').click();1")
        ok, _ = dash.wait_js("document.getElementById('panel-devices').hidden", False, timeout=10)
        # R9 Windows 설정 · R12 도구 탭이 더해져 탭은 9개 — 역할 tab 요소 수 = 탭 줄(nav.tabs) 단추 수 = 9(역할 tab 이 줄 밖에 새지 않는지)
        check("A5 내 기기 탭 단추가 눌린다(키보드 탭 목록 = 탭 줄 단추 수 · 9개)",
              ok and dash.ev("document.querySelectorAll('[role=tab]').length") == dash.ev("document.querySelectorAll('nav.tabs button').length") == 9)
        # 승인 창 모양(진짜 브라우저 그리기 · 초점) — 명령을 보내지 않는 표시 전용: 승인 본문 도우미에 가짜 승인 칸을 넣어 연다
        fake_ap = {"peer_name": "서재 PC", "peer_app_version": "0.1.0", "peer_device_id": "c" * 32, "confirm": "K7QD2MXA",
                   "my_fingerprint": "aaaa aaaa", "peer_fingerprint": "cccc cccc", "shared_address_warning": True,
                   "revoked_before_ms": 1800000000000, "remaining_ms": 58000, "default_perm": "view"}
        dash.ev("(function(){var v=PC.peersApprove.build(%s,false);window.__ap=PC.peersDialog.open({title:PC.peersText.T.APPROVE_TITLE,body:v.nodes,"
                "buttons:PC.peersApprove.buttons(false,function(d){d.close();},function(d){d.close();}),focus:v.focus});})();1" % json.dumps(fake_ap, ensure_ascii=True))
        ok, _ = dash.wait_js("document.querySelectorAll('dialog').length", 1, timeout=10)
        ap = dash.ev("JSON.stringify({active:document.activeElement.type+':'+document.activeElement.value,connect:document.activeElement.textContent,"
                     "confirm:document.getElementById('peers-approve-confirm').textContent,size:getComputedStyle(document.getElementById('peers-approve-confirm')).fontSize,"
                     "fp:getComputedStyle(document.getElementById('peers-approve-myfp').parentNode).fontSize,"
                     "buttons:Array.from(document.querySelectorAll('dialog button')).map(function(b){return b.textContent;})})")
        check("A8 승인 창(진짜 그리기): 처음 초점 = 권한 '보기만'([연결] 아님) · 확인 값이 지문보다 크게 · [거절] 이 앞",
              ok and isinstance(ap, dict) and ap.get("active") == "radio:view" and ap.get("connect") != "연결" and ap.get("confirm") == "K7QD 2MXA" and
              float(str(ap.get("size", "0")).rstrip("px") or 0) > 2 * float(str(ap.get("fp", "99")).rstrip("px") or 99) and ap.get("buttons") == ["거절", "연결"], ap)
        check("A8 승인 창(경고 두 줄 포함)도 [거절]·[연결]·남은 시간이 창 안에 보인다(본문만 스크롤)", dash.ev(IN_VIEW_JS % "['거절','연결']") is True)
        report["shot_approval"] = shot(app, "t7a-approval-window.png")
        dash.ev("(function(){var d=document.querySelector('dialog');d.dispatchEvent(new Event('cancel',{cancelable:true}));})();1")
        time.sleep(0.4)
        check("A8 Esc → 승인 창 DOM 0", dash.ev("document.querySelectorAll('dialog').length") == 0)

        # A9 화면 경로를 진짜 WebView 에서 그린다 — 페이지 안의 PC.bridge.call 중 peers.*·pairing.* 만 가짜로 바꾼다(본체로 가는 내 기기 명령 0 →
        # 주소 bind·방송 0). 주소는 문서용 예약 대역(192.0.2.0/24 — RFC 5737)만.
        dash.ev(FAKE_BRIDGE_JS)
        check("A9 (전제) 페이지 안 가짜 다리 설치", dash.ev("typeof window.__fk==='object'&&typeof window.__origCall==='function'") is True)
        dash.ev("document.getElementById('peers-host-start').click();1")
        ok, _ = dash.wait_js("document.getElementById('peers-code')?document.getElementById('peers-code').textContent:''", "482 913", timeout=10)
        hostinfo = dash.ev("JSON.stringify({tag:document.getElementById('peers-host-tag').textContent,left:document.getElementById('peers-host-left').textContent,"
                           "active:document.activeElement.textContent,n:document.querySelectorAll('dialog').length})")
        check("A9 [새 기기 추가] → 코드 대화상자(진짜 그리기): 코드 · \"이 PC: K7QD\" · 남은 초 · 초점 [숨기기]",
              ok and isinstance(hostinfo, dict) and hostinfo.get("tag") == "이 PC: K7QD" and hostinfo.get("left", "").endswith("초 남음") and
              hostinfo.get("active") == "숨기기" and hostinfo.get("n") == 1, hostinfo)
        check("A9 코드 대화상자 단추가 창 안에 보인다", dash.ev(IN_VIEW_JS % "['새 코드 만들기','숨기기','대기 끝내기']") is True)
        report["shot_host_code"] = shot(app, "t7a-host-code.png")
        dash.ev("window.__fk.host={phase:'approval',tag:'K7QD',tailscale:false,expires_in_ms:30000,wrong_count:0,locked_remaining_ms:null,source:'192.0.2.10',"
                "approval:{peer_name:'서재 PC',peer_app_version:'0.1.0',peer_device_id:'%s',confirm:'K7QD2MXA',my_fingerprint:'aaaa aaaa',peer_fingerprint:'cccc cccc',"
                "shared_address_warning:false,revoked_before_ms:null,remaining_ms:58000,default_perm:'view'},last:null};1" % ("c" * 32))
        ok, _ = dash.wait_js("document.getElementById('peers-approve-confirm')!==null", True, timeout=10)
        ap2 = dash.ev("JSON.stringify({code:document.getElementById('peers-code')===null&&document.body.textContent.indexOf('482 913')<0,"
                      "active:document.activeElement.type+':'+document.activeElement.value})")
        check("A9 상태가 승인 창으로 → 코드 노드가 문서에서 빠지고(I-P1) 초점은 '보기만'", ok and isinstance(ap2, dict) and ap2.get("code") is True and ap2.get("active") == "radio:view", ap2)
        check("A9 승인 창(기본 — 경고 없음) [거절]·[연결] 이 창 안에", dash.ev(IN_VIEW_JS % "['거절','연결']") is True)
        report["shot_host_approval"] = shot(app, "t7a-host-approval.png")
        dash.ev("Array.from(document.querySelectorAll('dialog button')).filter(function(b){return b.textContent==='거절';})[0].click();"
                "window.__fk.host={phase:'idle',tag:null,tailscale:false,expires_in_ms:null,wrong_count:0,locked_remaining_ms:null,source:null,approval:null,"
                "last:{result:'rejected',device_id:null}};1")
        ok, _ = dash.wait_js("document.querySelectorAll('dialog').length", 0, timeout=10)
        check("A9 [거절] → 끝(rejected) → 대화상자 DOM 0 · 결과 한 줄", ok and "연결하지 않았습니다" in str(dash.ev("document.getElementById('peers-pair-status').textContent")))
        dash.ev("document.getElementById('peers-join-open').click();1")
        ok, _ = dash.wait_js("document.querySelectorAll('#peers-cands li').length", 3, timeout=10)
        cands = dash.ev("JSON.stringify(Array.from(document.querySelectorAll('#peers-cands li')).map(function(li){return {t:li.textContent.slice(0,30),b:li.querySelectorAll('button').length};}))")
        check("A9 [연결할 기기 찾기] → \"대기 중인 PC · 꼬리표\" 3줄 · N-07 두 줄에는 단추 0(진짜 그리기)", ok and isinstance(cands, list) and
              [c.get("b") for c in cands] == [1, 0, 0] and cands[0].get("t", "").startswith("대기 중인 PC · K7QD"), cands)
        report["shot_join_list"] = shot(app, "t7a-join-list.png")
        dash.ev("Array.from(document.querySelectorAll('dialog button')).filter(function(b){return b.textContent==='닫기';})[0].click();1")
        time.sleep(0.4)
        sent = dash.ev("JSON.stringify(window.__fk.sent)")
        dash.ev("PC.bridge.call=window.__origCall;delete window.__origCall;delete window.__fk;1")
        check("A9 가짜 다리 걷음 · 대화상자 DOM 0 · 가짜가 받은 명령에 discover·start_host 포함(본체로는 0)", dash.ev("document.querySelectorAll('dialog').length") == 0 and
              dash.ev("typeof window.__fk") == "undefined" and isinstance(sent, list) and "pairing.discover" in sent and "pairing.start_host" in sent, sent)
        # 실제 송신 0: 새 홈에서 열쇠·소켓을 만들지 않았다
        keyfile = app.home / "keys" / "device.key"
        lst3 = dash.call("peers.list").get("ok") or {}
        check("A6 시험 동안 열쇠 파일 0 · 수신 소켓 0(실제 LAN·Tailscale 수신·송신 길 없음)", not keyfile.exists() and (lst3.get("listen") or {}).get("open") is False and
              (lst3.get("self") or {}).get("key_state") == "not_created", lst3.get("listen"))
        ev = app.events_text()
        check("A6 events.log 에 다리 오류·차단 없음 · 코드·작업 실패 없음", "dashboard-reply-failed" not in ev and "dashboard-request-blocked" not in ev and "dashboard-mode-job-spawn-failed" not in ev)
        n1 = len(app.events_lines())
        app.command("dashboard close", settle=1.0)
        fp_off = app.wait_event("dashboard-peers fast_poll=false", timeout=15, since=n1)
        check("A7 대시보드를 닫으면 본체가 빠른 상태 확인을 끈다", fp_off is not None and "applied=true" in fp_off, fp_off)
        code = app.quit()
        check("A7 pcdeck 정상 종료 (종료 코드 0)", code == 0, code)

        # ===================== B. 두 인스턴스 루프백 페어링(화면 경로) =====================
        mode_b(C, report, pathlib.Path(loopback_exe).resolve() if loopback_exe else exe, shots, apps, App, Dash, snap)
    finally:
        for a in apps:
            try:
                if a.proc is not None and a.proc.poll() is None:
                    a.quit()
            except RuntimeError as e:
                print("WARN " + str(e), flush=True)
            a.cleanup()
    p, f, b = C.summary()
    print("RESULT pass=%d fail=%d blocked=%d" % (p, f, b), flush=True)
    if out:
        pathlib.Path(out).write_text(json.dumps({"results": C.results, "report": report}, ensure_ascii=False, indent=1), encoding="utf-8")
    return C


def main():
    ap = argparse.ArgumentParser()
    ap.add_argument("--self-test", action="store_true")
    ap.add_argument("--allow-no-node", action="store_true")
    ap.add_argument("--exe")
    ap.add_argument("--out")
    ap.add_argument("--shots")
    ap.add_argument("--loopback-exe", help="모드 B 용 기능 켠 exe(cargo build -j 2 -p pcdeck --features test-loopback). 없으면 --exe 로 시도")
    a = ap.parse_args()
    sys.stdout.reconfigure(encoding="utf-8", errors="replace")
    if a.self_test:
        C = self_test(a.allow_no_node)
        p, f, b = C.summary()
        print("RESULT pass=%d fail=%d" % (p, f), flush=True)
        if a.out:
            pathlib.Path(a.out).write_text(json.dumps({"results": C.results}, ensure_ascii=False, indent=1), encoding="utf-8")
        sys.exit(0 if f == 0 else 1)
    exe = a.exe or str(REPO / "target" / "release" / "pcdeck.exe")
    C = main_app(exe, a.out, a.shots, a.loopback_exe)
    p, f, b = C.summary()
    sys.exit(0 if f == 0 and b == 0 else 1)


if __name__ == "__main__":
    main()
