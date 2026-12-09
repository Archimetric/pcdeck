"""R4-T4b 대시보드 "Claude Code 연결" 카드 시험 - 두 가지 방식.

  python -I -X utf8 tests/r4/dash_claude.py --self-test
      브리지 없이 도는 자기 시험(앱·DB·파일 무접촉, 실제 ~/.claude 무접촉).
      ① 정적: 금지 표현 · 인코딩 · 인라인 코드 없음 · index.html 이 새 파일 4개를 순서대로 참조 · 정적 HTML 에 Claude 카드 요소 없음(F-04.1) ·
         JS 가 보내는 명령 = 4개(모두 사용) · JS 가 읽는 응답 키가 코어 ipc/claude.rs 응답표에 있음 · 상태·갈래 값이 코어 열거와 같음 ·
         오버레이(대화상자는 닫을 때 DOM 에서 뺀다, 고정 위치 덮개·inert·pointer-events 없음) · 03·MASTERPLAN 원문 문구
      ② 동작: node 로 진짜 JS 를 작은 DOM 흉내(tests/r3/dash_dom_shim.js) 위에서 돌리고 명령은 가짜 브리지가 답한다(dash_claude_unit.js) +
         음성 대조군(카드 지우는 줄·대화상자 빼는 줄을 망가뜨린 사본에서 시험이 실패해야 한다).

  python -I -X utf8 tests/r4/dash_claude.py [--exe <pcdeck.exe>] [--out <결과.json>]
      진짜 앱 시험: 시험 모드 + 가짜 데이터 홈 + --claude-home=<%TEMP% 아래 가짜 Claude 홈>(훅 7종 구조의 가짜 설정, tests/r4/fixtures/hookcfg/).
      A 폴더 있음: 설정 탭에 카드 → 미리보기(우리 조각만, 사용자 설정의 다른 줄은 화면에 없음) → 취소(대화상자 DOM 0, 파일 불변) → 연결(우리 조각 8개,
         기존 7종 보존, 되돌림 기록 있음, 기록에 설정 원문 없음) → 해제(바이트 동일) → 재연결 + 사용자 수정 → 해제(내용 동치) → 이전 위치 항목(고르면 지움,
         미끼 보존)·disableAllHooks 안내 → 깨진 설정(읽을 수 없음·쓰기 0) → 낡은 토큰 거부 → 대화상자 연 채 탭 이동(DOM 0) → 오버레이 점검.
      B Claude 폴더가 없음 · C --claude-home 없음 → 카드 DOM 자체 없음(F-04.1).
      시작·끝에 실제 ~/.claude/settings.json 의 해시가 같은지 본다(값은 출력하지 않는다, RG5).
      이 시험은 실제 Claude Code 를 실행하지 않고, 실제 사용자 설정에 [연결] 을 누르지 않는다(그건 개발자가 S0a 시작일에 직접 — TD-1).
"""
import argparse
import hashlib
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
FIX = HERE / "fixtures" / "hookcfg"

NEW_JS = ["claude-text.js", "claude-dialog.js", "claude-diff.js", "claude.js"]
CMDS = ["claude.hook_status", "claude.hook_preview", "claude.hook_install", "claude.hook_remove"]
# crates/pcdeck/src/dashboard/assets.rs 의 BANNED 와 같다
BANNED = ["http://", "https://", "fetch(", "XMLHttpRequest", "WebSocket", "EventSource", "sendBeacon", "importScripts", "eval(",
          "new Function", "document.write", "innerHTML", "outerHTML", "insertAdjacentHTML", "@import", "url(", "<iframe", "<form",
          "<img", "<link rel=\"preload", "javascript:"]
NO_PRECHECK = ["checked: true", ".checked = true", "모두 체크", "전체 체크", "전체 선택", "모두 선택", "select-all", "check-all"]
# 미리 체크 금지의 예외(R9 F-24.6): 위험 경고 창(winset-warn.js)은 사용자가 이미 고른 위험 항목을 다시 보여 주는 확인 창이라 체크 상자가 기본 켜짐이다
# (tests/r3/dash_storage.py·r5/dash_peers.py 와 같은 규칙 — 이 파일 하나·이 문구 하나만).
NO_PRECHECK_EXCEPT = {"winset-warn.js": {"checked: true"}}
NEEDS_NODE_MSG = "node 가 없어 동작 자기 시험을 못 돌렸습니다"
EVENTS = ["SessionStart", "UserPromptSubmit", "PreToolUse", "PermissionRequest", "Notification", "Stop", "StopFailure", "SessionEnd"]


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


def run_node(node, repo):
    r = subprocess.run([node, str(HERE / "dash_claude_unit.js"), str(repo)], capture_output=True, timeout=300)
    return r.returncode, r.stdout.decode("utf-8", errors="replace"), r.stderr.decode("utf-8", errors="replace")


def rust_keys(text, fn):
    """claude.rs 의 fn <fn>(…) 본문 안 `("키",` 들."""
    m = re.search(r"pub fn %s\(.*?\n\}" % fn, text, re.S)
    return set(re.findall(r'\(\s*"([a-z_]+)"\s*,', m.group(0))) if m else set()


# ---------------- 정적 검사 ----------------

def static_checks(C):
    check = C.check
    html = read(UI / "index.html")
    files = [f.name for f in UI.iterdir() if f.is_file()]
    refs = re.findall(r'(?:src|href)="([^"]+)"', html)
    check("index.html 이 새 파일 %d개를 모두 참조" % len(NEW_JS), all(f in refs for f in NEW_JS), [f for f in NEW_JS if f not in refs])
    order = [r for r in refs if r in NEW_JS]
    check("스크립트 순서: text -> dialog -> diff -> claude", order == NEW_JS, order)
    check("claude*.js 는 settings.js 보다 앞(main.js 가 부를 때 모두 준비됨)", refs.index("claude.js") < refs.index("settings.js") < refs.index("main.js"))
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
    check("F-04.1: 정적 index.html 에 Claude 카드 요소 id 가 하나도 없다(카드는 폴더가 있다고 본체가 말한 뒤 JS 가 만든다)",
          not re.search(r'id="claude', html) and "claude-card" not in html)

    mine = "\n".join(read(UI / f) for f in NEW_JS)
    code_only = re.sub(r"(?m)^\s*//.*$|\s//\s.*$", "", re.sub(r"/\*.*?\*/", "", mine, flags=re.S))
    sent = re.findall(r"""'(claude\.[a-z_]+)'""", mine)
    check("JS 가 보내는 명령은 4개뿐", set(sent) == set(CMDS), sorted(set(sent)))
    check("자동 경로·원격 경로·직접 쓰기 없음(trigger · peers · remote · hook_write)", not re.search(r"trigger:|'peers\.|remote_|hook_write|requested_by", mine))
    check("연결·해제 명령은 미리보기 토큰과 함께만 보낸다", "{ token: p.data.token }" in read(UI / "claude.js"))
    check("카드는 폴더가 없으면 지운다(hidden 으로 숨기지 않는다)", "removeCard()" in read(UI / "claude.js") and not re.search(r"\.hidden\s*=", code_only))

    # 오버레이
    css = read(UI / "style.css")
    dlg = read(UI / "claude-dialog.js")
    check("오버레이: CSS 에 고정 위치 덮개가 없다(표준 dialog 만)", "position: fixed" not in css and "position:fixed" not in css and "inset: 0" not in css)
    check("오버레이: 대화상자는 닫을 때 DOM 에서 뺀다(removeChild) · 숨김으로 남기지 않는다", "removeChild(dlg)" in dlg and "style.display" not in code_only and "display: none" not in code_only)
    check("오버레이: inert·pointer-events 로 막는 코드 없음", "inert" not in code_only and "pointer-events" not in code_only)
    check("오버레이: 대화상자를 만드는 곳은 claude-dialog.js 하나", len([f for f in NEW_JS if "h('dialog'" in read(UI / f) or "createElement('dialog')" in read(UI / f)]) == 1)
    check("main.js: 설정 탭을 떠나면 대화상자를 닫는다 + 설정 탭 갱신이 카드 판단을 한다", "PC.claude.closeDialogs()" in read(UI / "main.js") and "PC.claude.refresh()" in read(UI / "main.js"))

    # 코어 응답표와 같은 모양
    cl = read(CORE / "ipc" / "claude.rs")
    status_k, prev_k, out_k = rust_keys(cl, "status_value"), rust_keys(cl, "preview_value"), rust_keys(cl, "outcome_value")
    status_k = status_k | rust_keys(cl, "signal_value")  # T5a: hook_status.signal 의 안쪽 키
    check("코어 응답표를 읽음(상태 %d · 미리보기 %d · 결과 %d 키)" % (len(status_k), len(prev_k), len(out_k)), len(status_k) >= 15 and len(prev_k) >= 11 and len(out_k) >= 6, (status_k, prev_k, out_k))
    used_status = ["claude_home_found", "settings_found", "state", "events_installed", "events_missing", "planned_events", "legacy_count",
                   "duplicated_events", "disable_all_hooks", "allow_managed_hooks_only", "managed_read", "temp_left", "hook_exe_found",
                   "signal", "verdict", "last_hook_ms", "silent_after_min", "now_ms"]
    used_prev = ["original_absent", "added", "already", "legacy_found", "legacy_removed", "removed_handlers", "branch", "hunks", "disable_all_hooks_user", "token", "changes"]
    used_out = ["result", "added", "disable_all_hooks_effective"]
    txt = read(UI / "claude-text.js") + read(UI / "claude.js")
    check("화면이 읽는 상태 키 ⊆ 코어 hook_status 응답", all(k in status_k and k in txt for k in used_status), [k for k in used_status if k not in status_k])
    # 본체 글자 칸은 언어 중립 이름으로 읽는다(PC.t.pick — 'problem' 이 없으면 옛 problem_ko, SPEC-R13 D-2) — 코어는 아직 problem_ko 만 준다(T-B4)
    check("본체 글자 칸 problem_ko = 코어 hook_status 응답 · 화면은 PC.t.pick(st, 'problem') 으로 읽는다", "problem_ko" in status_k and "PC.t.pick(st, 'problem')" in txt, sorted(status_k))
    check("화면이 읽는 미리보기 키 ⊆ 코어 hook_preview 응답", all(k in prev_k and k in txt for k in used_prev), [k for k in used_prev if k not in prev_k])
    check("화면이 읽는 결과 키 ⊆ 코어 hook_install·remove 응답", all(k in out_k and k in txt for k in used_out), [k for k in used_out if k not in out_k])
    svc = read(CORE / "claude" / "hookcfg" / "service.rs")
    states = set(re.findall(r'"(unavailable|unreadable|not_installed|partial|installed)"', svc))
    check("상태 값 5개 = 코어 HookStatus.state", states == {"unavailable", "unreadable", "not_installed", "partial", "installed"}, states)
    check("화면이 구분하는 상태 값(unreadable·installed·partial)과 갈래(byte_identical·content_equivalent)가 코어와 같다",
          all(("'%s'" % s) in read(UI / "claude-text.js") for s in ("unreadable", "installed", "partial", "byte_identical", "content_equivalent")) and
          '"byte_identical"' in read(CORE / "claude" / "hookcfg" / "engine.rs") and '"content_equivalent"' in read(CORE / "claude" / "hookcfg" / "engine.rs"))
    check("명령 4개 = 코어 ClaudeCommand::NAMES", all(('"%s"' % c) in cl for c in CMDS))
    sig_rs = read(CORE / "claude" / "signals.rs")
    verdicts = set(re.findall(r'=> "(not_connected|not_receiving|no_signal_yet|receiving|silent)"', sig_rs))
    ctext = read(UI / "claude-text.js")
    check("T5a 신호 판정 값 5개 = 코어 SignalVerdict · 화면이 구분하는 4개(receiving·silent·no_signal_yet·not_receiving)가 코어 값",
          len(verdicts) == 5 and all(("'%s'" % v) in ctext and v in verdicts for v in ("receiving", "silent", "no_signal_yet", "not_receiving")), verdicts)
    check("T5a 신호는 미리보기를 낡게 만들지 않는다(서명에서 signal 을 뺀다)", "delete copy.signal;" in read(UI / "claude.js") and "JSON.stringify(st)" not in read(UI / "claude.js"))

    # 원문 문구
    plan = read(REPO / "docs" / "r4" / "MASTERPLAN-R4.md")
    doc = read(REPO / "docs" / "plan" / "03-features.md")
    # R13 T-B3: 글자는 코어 문구 표(dash_hooks.rs)에 있다 — 한국어 열이 원문과 글자까지 같고, 화면 파일(claude-text.js)이 그 키를 부른다
    sys.path.insert(0, str(REPO))
    from tests.r13.table_ko import KO as _KO  # noqa: E402
    check("안내 문구 \"승인·거부는 언제나 Claude Code 에서 직접 하세요\" = MASTERPLAN D-8 원문(문구 표 한국어 열)", "승인·거부는 언제나 Claude Code 에서 직접 하세요" in plan and "승인·거부는 언제나 Claude Code 에서 직접 하세요" in _KO["dash.hooks.no_approval"] and "no_approval" in read(UI / "claude-text.js"))
    check("F-04.9 \"대신 누르지 않는다\" 와 모순되는 말(승인 · 허용 버튼)이 화면에 없다", not re.search(r"허용\s*버튼|승인\s*버튼|Allow", mine))
    ora = read(REPO / "docs" / "r4" / "DOC-ORACLE.md")
    check("disableAllHooks · allowManagedHooksOnly 는 DOC-ORACLE A-12 가 근거로 삼은 이름 그대로", "disableAllHooks" in ora and "allowManagedHooksOnly" in ora and "disableAllHooks" in _KO["dash.hooks.n_disable_file"] and "allowManagedHooksOnly" in _KO["dash.hooks.n_managed_only"])
    check("F-04.1 원문 확인(없으면 이 기능의 화면 요소가 존재하지 않는다)", "이 기능의 화면 요소가 존재하지 않는다" in doc)
    d5 = "연결했지만 신호가 없습니다 — Claude Code 설정(disableAllHooks, 관리자 정책)이 막고 있을 수 있습니다"
    check("T5a \"연결했지만 신호 없음\" 문구 = MASTERPLAN D-5 원문(따옴표 표기만 뺌) · 5분 기준 원문", d5 in plan.replace("`", "") and d5 in _KO["dash.hooks.sig_silent"] and
          "5분 동안 훅 신호가 0" in plan and "SILENT_AFTER_MS: i64 = 5 * 60_000" in sig_rs)


def negative_control(C, node):
    """망가뜨린 사본에서 동작 시험이 실제로 실패하는가(항상 통과하는 시험이 아니다)."""
    base = pathlib.Path(tempfile.mkdtemp(prefix="pcdeck-r4t4b-neg-"))
    sys.path.insert(0, str(REPO))
    from tests.r2 import hygiene  # noqa: E402  R-018
    hygiene.own(base)
    try:
        for name, mutate in (("카드를 지우는 줄", ("claude.js", "      removeCard();\n      return;", "      return;")),
                             ("대화상자를 빼는 줄", ("claude-dialog.js", "if (dlg.parentNode) dlg.parentNode.removeChild(dlg);", "")),
                             ("신호를 서명에서 빼는 줄", ("claude.js", "    delete copy.signal;\n", ""))):
            dest = base / name.replace(" ", "_")
            shutil.copytree(UI, dest / "ui" / "dashboard")
            f, old, new = mutate
            body = read(dest / "ui" / "dashboard" / f)
            if old not in body:
                C.check("음성 대조군 준비(%s)" % name, False, "바꿀 줄을 못 찾음")
                continue
            (dest / "ui" / "dashboard" / f).write_text(body.replace(old, new), encoding="utf-8", newline="")
            code, out, err = run_node(node, dest)
            C.check("음성 대조군: %s 을 망가뜨리면 동작 시험이 실패한다" % name, "FAIL " in out or code != 0, (out[-200:] + err[-200:]))
    finally:
        # R-018: 이 자기 시험이 만든 임시 폴더(mkdtemp)를 정리한다(동작 시험이 끝난 뒤라 쓰는 프로세스 없음)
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

def real_claude_settings():
    d = os.environ.get("CLAUDE_CONFIG_DIR") or str(pathlib.Path.home() / ".claude")
    return pathlib.Path(d) / "settings.json"


def real_hash():
    """실제 사용자 설정의 해시(RG5 전후 비교 전용 — 값은 어디에도 출력하지 않는다)."""
    p = real_claude_settings()
    try:
        return hashlib.sha256(p.read_bytes()).hexdigest()
    except OSError:
        return "absent"


def sha(p):
    return hashlib.sha256(pathlib.Path(p).read_bytes()).hexdigest()


def handlers(obj):
    for ev, groups in (obj.get("hooks") or {}).items():
        for g in groups or []:
            for hd in (g.get("hooks") or []):
                yield ev, hd


def ours_count(obj, hook_exe):
    return sum(1 for _, hd in handlers(obj) if str(hd.get("command", "")).lower() == str(hook_exe).lower())


def strip_ours(obj, hook_exe):
    """우리 핸들러를 뺀 사본(비게 된 묶음·이벤트도 뺀다)."""
    import copy
    o = copy.deepcopy(obj)
    hooks = o.get("hooks")
    if not isinstance(hooks, dict):
        return o
    for ev in list(hooks):
        groups = []
        for g in hooks[ev]:
            hs = [hd for hd in g.get("hooks", []) if str(hd.get("command", "")).lower() != str(hook_exe).lower()]
            if hs or not g.get("hooks"):
                g = dict(g)
                g["hooks"] = hs
                groups.append(g)
        if groups:
            hooks[ev] = groups
        else:
            del hooks[ev]
    if not hooks:
        del o["hooks"]
    return o


def main_app(exe, out):
    sys.path.insert(0, str(REPO))
    from tests.r1.winlib import App  # noqa: E402
    from tests.r2 import common  # noqa: E402
    from tests.r2.common import TEMP, Checks as AppChecks, Dash  # noqa: E402

    common.setup_utf8()
    C = AppChecks()
    check = C.check
    report = {}
    exe = pathlib.Path(exe).resolve()
    hook_exe = exe.with_name("pcdeck-hook.exe")
    run_id = "%s-%d" % (common.stamp(), os.getpid())
    base = TEMP / ("pcdeck-r4-t4b-" + run_id)
    claude = base / "claude-home"
    common.hygiene.require_free_disk(what="Claude 카드 실앱 시험")
    common.hygiene.own(base)  # R-018: 만들기 전에 등록 — 끝나면 아래 finally 가 정리(가짜 Claude 홈 포함)
    claude.mkdir(parents=True, exist_ok=True)
    check("가짜 Claude 홈이 %TEMP% 아래", common.under_temp(claude), claude)
    real_before = real_hash()
    check("(전제) 시험 exe·중계기가 있다", exe.exists() and hook_exe.exists(), (exe, hook_exe))
    settings = claude / "settings.json"
    original = (FIX / "h7_seven_events.settings").read_bytes()
    settings.write_bytes(original)
    orig_obj = json.loads(original.decode("utf-8"))
    report["claude_home"] = "%TEMP%\\pcdeck-r4-t4b-" + run_id + "\\claude-home"
    apps = []

    def launch(name, claude_arg):
        args = ["--test-harness", "--fake-data=normal", "--no-hotkeys"] + (["--claude-home=" + str(claude_arg)] if claude_arg else [])
        app = App(exe, name, args)
        app.env.pop("CLAUDE_CONFIG_DIR", None)  # 사용자 환경의 전역 값이 시험 홈 가드와 겹치지 않게
        app.start()
        apps.append(app)
        dash = Dash(app)
        app.command("dashboard open settings", settle=0.5)
        check(name + ": 대시보드 열림", app.wait_event("dashboard-open generation", timeout=20) is not None)
        check(name + ": 페이지 로드", app.wait_event("dashboard-page-loaded", timeout=20) is not None)
        dash.wait_js("document.getElementById('panel-settings').hidden", False, timeout=20)
        return app, dash

    def card_text(dash, sel):
        return dash.ev("(function(){var e=document.getElementById(%s);return e?e.textContent:null;})()" % json.dumps(sel))

    def notices(dash):
        return dash.ev("JSON.stringify(Array.from(document.querySelectorAll('#claude-notices p')).map(function(p){return p.dataset.notice;}))")

    def dialogs(dash):
        return dash.ev("document.querySelectorAll('dialog').length")

    def click(dash, el_id):
        return dash.ev("(function(){var e=document.getElementById(%s);if(!e||e.disabled)return false;e.click();return true;})()" % json.dumps(el_id))

    def refresh(dash):
        dash.ev("PC.claude.refresh(true);1")
        time.sleep(0.8)

    def do_flow(dash, action, legacy=False, expect_in_result=None):
        """미리보기 → 확인 대화 → 대화의 실행 단추. 결과 줄 글자를 돌려준다."""
        dash.ev("document.getElementById('claude-result').textContent='';1")
        if legacy:
            dash.ev("(function(){var b=document.getElementById('claude-legacy');if(b&&!b.checked){b.checked=true;b.dispatchEvent(new Event('change',{bubbles:true}));}})();1")
        click(dash, "claude-preview-" + action)
        ok, _ = dash.wait_js("document.getElementById('claude-confirm')!==null", True, timeout=15)
        if not ok:
            return None
        click(dash, "claude-confirm")
        dash.wait_js("document.querySelectorAll('dialog').length", 1, timeout=10)
        label = "연결" if action == "install" else "연결 해제"
        dash.ev("Array.from(document.querySelectorAll('dialog button')).filter(function(b){return b.textContent===%s;})[0].click();1" % json.dumps(label))
        dash.wait_js("document.getElementById('claude-result').textContent.length>0", True, timeout=20)
        return card_text(dash, "claude-result")

    try:
        # ===================== A. 폴더 있음 =====================
        app, dash = launch("r4-t4b-a", claude)
        ok, _ = dash.wait_js("document.getElementById('claude-card')!==null", True, timeout=20)
        check("A1 Claude 폴더가 있으면 설정 탭에 카드가 생긴다", ok)
        check("A1 카드는 설정 탭(panel-settings) 안에 있다", dash.ev("document.getElementById('claude-card').parentNode.id") == "panel-settings")
        st = dash.call("claude.hook_status").get("ok", {})
        check("A1 본체 상태: 홈 있음 · 연결 안 됨 · 이벤트 8개 빠짐 · 중계기 있음", st.get("claude_home_found") is True and st.get("state") == "not_installed" and
              len(st.get("events_missing", [])) == 8 and st.get("hook_exe_found") is True and st.get("temp_left") is False, st)
        report["planned_events"] = st.get("planned_events")
        check("A1 화면 상태 줄 = 연결 안 됨", card_text(dash, "claude-headline") == "연결 안 됨", card_text(dash, "claude-headline"))
        check("A1 안내: 승인·거부는 Claude Code 에서", "승인·거부는 언제나 Claude Code 에서 직접 하세요" in card_text(dash, "claude-card"))
        reduced = "reduced" in (notices(dash) or "")
        check("A1 축소안 안내는 계획에 PreToolUse 가 없을 때만(지금 계획 = %s)" % ("PreToolUse 없음" if "PreToolUse" not in (st.get("planned_events") or []) else "8개 전부"),
              reduced == ("PreToolUse" not in (st.get("planned_events") or [])), notices(dash))
        buttons = dash.ev("JSON.stringify({i:document.getElementById('claude-preview-install').disabled,r:document.getElementById('claude-preview-remove').disabled})")
        check("A1 버튼: [변경 미리보기] 켜짐 · [연결 해제 미리보기] 꺼짐", buttons == {"i": False, "r": True}, buttons)

        # --- 미리보기: 우리 조각만 ---
        h0 = sha(settings)
        click(dash, "claude-preview-install")
        ok, _ = dash.wait_js("document.getElementById('claude-preview-box')!==null", True, timeout=15)
        check("A2 [변경 미리보기] → 차이 화면", ok)
        pv_text = card_text(dash, "claude-preview") or ""
        adds = dash.ev("document.querySelectorAll('span.cd-add').length")
        dels = dash.ev("document.querySelectorAll('span.cd-del').length")
        check("A2 차이: 더해질 줄 8줄 이상(\"+ \" 표시) · 빠질 줄 0", isinstance(adds, int) and adds >= 8 and dels == 0, (adds, dels))
        check("A2 차이에 우리 중계기 이름이 있다", "pcdeck-hook.exe" in pv_text)
        markers = ["banner.ps1", "route.py", "guard_bash", "guard_edit", "after_write", "stop_log", "status.py", "FAKE_ONLY", "git status", "defaultMode",
                   "includeCoAuthoredBy", "127.0.0.1", "echo pcdeck-hook", "$schema"]
        leaked = [m for m in markers if m in (card_text(dash, "claude-card") or "")]
        check("A2 사용자 설정의 다른 줄(env·permissions·기존 훅 7종·미끼)이 카드 화면에 하나도 없다(코어가 우리 줄만 준다)", not leaked, leaked)
        check("A2 미리보기만으로 설정 파일은 불변", sha(settings) == h0)
        check("A2 [연결] 버튼과 토큰 안내", "10분" in pv_text and dash.ev("document.getElementById('claude-confirm').textContent") == "연결")

        # --- 확인 대화: 취소 ---
        click(dash, "claude-confirm")
        ok, _ = dash.wait_js("document.querySelectorAll('dialog').length", 1, timeout=10)
        check("A3 [연결] → 확인 대화상자 1개", ok)
        dlg_info = dash.ev("JSON.stringify({parent:document.querySelector('dialog').parentNode.tagName,open:document.querySelector('dialog').open,"
                           "active:document.activeElement.textContent})")
        check("A3 대화상자는 body 에 붙고 열려 있으며 처음 초점은 [취소]", dlg_info == {"parent": "BODY", "open": True, "active": "취소"}, dlg_info)
        dash.ev("Array.from(document.querySelectorAll('dialog button')).filter(function(b){return b.textContent==='취소';})[0].click();1")
        time.sleep(0.4)
        check("A3 [취소] → 대화상자가 DOM 에 0개", dialogs(dash) == 0, dialogs(dash))
        check("A3 [취소] 뒤 설정 파일 불변 · 되돌림 기록 폴더에 새 기록 없음", sha(settings) == h0 and not list((app.home / "claude-hook").glob("undo-*.json")) if (app.home / "claude-hook").exists() else sha(settings) == h0)

        # --- 연결 ---
        res_text = do_flow(dash, "install")
        report["install_result"] = res_text
        check("A4 연결 결과: 연결했습니다 + 항목 8개", res_text is not None and "연결했습니다 — pcdeck 항목 8개" in res_text, res_text)
        check("A4 연결 뒤 대화상자 DOM 0개 · 미리보기 영역 비어 있음", dialogs(dash) == 0 and (card_text(dash, "claude-preview") or "") == "", dialogs(dash))
        now_obj = json.loads(settings.read_bytes().decode("utf-8"))
        check("A4 설정 파일에 우리 조각 8개", ours_count(now_obj, hook_exe) == 8, ours_count(now_obj, hook_exe))
        check("A4 우리 것만 빼면 원본과 내용이 같다(기존 훅 7종 · env · permissions · statusLine 모두 보존)", strip_ours(now_obj, hook_exe) == orig_obj)
        orig_cmds = {(ev, hd.get("command") or hd.get("url")) for ev, hd in handlers(orig_obj)}
        now_cmds = {(ev, hd.get("command") or hd.get("url")) for ev, hd in handlers(now_obj)}
        check("A4 기존 훅 7종(핸들러 9개) 보존 %d/%d" % (len(orig_cmds & now_cmds), len(orig_cmds)), orig_cmds <= now_cmds, orig_cmds - now_cmds)
        check("A4 우리 항목에는 onFailure 가 없다", not any("onFailure" in hd for _, hd in handlers(now_obj) if str(hd.get("command", "")).lower() == str(hook_exe).lower()))
        recs = sorted((app.home / "claude-hook").glob("undo-*.json")) if (app.home / "claude-hook").exists() else []
        check("A4 되돌림 기록이 데이터 폴더에 있다", len(recs) >= 1, recs)
        rec_text = recs[-1].read_text(encoding="utf-8") if recs else ""
        check("A4 되돌림 기록에 설정 원문(env 값 등)이 없다(원본 사본 없음, 개발 규칙 §16 ④)", bool(recs) and "FAKE_ONLY" not in rec_text and "banner.ps1" not in rec_text, rec_text[:120])
        ok, _ = dash.wait_js("document.getElementById('claude-headline').textContent", "연결됨 — pcdeck 항목 8/8", timeout=15)
        check("A4 상태 줄 = 연결됨 — pcdeck 항목 8/8", ok, card_text(dash, "claude-headline"))
        # --- T5a ②: 신호 한 줄(연결 뒤 아직 신호 없음 → 실제 중계기로 신호 1건 → 마지막 신호: 방금) ---
        sg = (dash.call("claude.hook_status").get("ok", {}) or {}).get("signal") or {}
        check("A4s 연결 직후 signal.verdict = no_signal_yet(수신기 켜짐 · 활동 없음) · 5분 기준", sg.get("verdict") == "no_signal_yet" and sg.get("silent_after_min") == 5, sg)
        refresh(dash)
        check("A4s 화면 신호 줄 = \"아직 신호가 없습니다…\"", (card_text(dash, "claude-signal") or "").startswith("아직 신호가 없습니다"), card_text(dash, "claude-signal"))
        henv = {k: v for k, v in os.environ.items() if k.upper() not in ("CLAUDE_CONFIG_DIR", "PCDECK_HOME")}
        henv.update({"PCDECK_TEST_MODE": "1", "PCDECK_HOME": str(app.home)})
        body = {"hook_event_name": "SessionStart", "session_id": "t5a-dash-1", "cwd": r"C:\fake\work\proj-t5a", "source": "startup"}
        hr = subprocess.run([str(hook_exe), "--event", "SessionStart"], input=json.dumps(body).encode("utf-8"), env=henv, capture_output=True, timeout=10)
        check("A4s 실제 중계기 SessionStart 1건: 종료 0 · 출력 0바이트", hr.returncode == 0 and len(hr.stdout) + len(hr.stderr) == 0, (hr.returncode, len(hr.stdout), len(hr.stderr)))
        sg2 = {}
        for _ in range(20):
            sg2 = (dash.call("claude.hook_status").get("ok", {}) or {}).get("signal") or {}
            if sg2.get("verdict") == "receiving":
                break
            time.sleep(0.5)
        check("A4s 신호 뒤 signal.verdict = receiving · last_hook_ms ≤ now_ms", sg2.get("verdict") == "receiving" and isinstance(sg2.get("last_hook_ms"), int) and sg2["last_hook_ms"] <= sg2.get("now_ms", 0), sg2)
        refresh(dash)
        ok, _ = dash.wait_js("document.getElementById('claude-signal').textContent", "마지막 신호: 방금", timeout=15)
        check("A4s 화면 신호 줄 = \"마지막 신호: 방금\" · data-verdict=receiving", ok and dash.ev("document.getElementById('claude-signal').dataset.verdict") == "receiving", card_text(dash, "claude-signal"))
        evt = app.events_text()
        check("A4 events.log: 연결 기록(dashboard-claude-hook install) + DB event_log claude_hook_config", "dashboard-claude-hook event=install" in evt and "kind=claude_hook_config" in evt)
        buttons = dash.ev("JSON.stringify({i:document.getElementById('claude-preview-install').disabled,r:document.getElementById('claude-preview-remove').disabled})")
        check("A4 연결됨: [변경 미리보기] 꺼짐 · [연결 해제 미리보기] 켜짐", buttons == {"i": True, "r": False}, buttons)
        h1 = sha(settings)
        # 두 번 연결 = 한 번(멱등) — 화면이 막아도 다리로 직접
        pv = dash.call("claude.hook_preview", {"action": "install"}).get("ok", {})
        check("A4 이미 연결됨 → 미리보기는 바뀔 것 없음 · 토큰 없음(멱등)", pv.get("changes") is False and pv.get("token") is None and sha(settings) == h1, pv)

        # --- 해제: 바이트 동일 ---
        click(dash, "claude-preview-remove")
        ok, _ = dash.wait_js("document.getElementById('claude-preview-box')!==null", True, timeout=15)
        pv_text = card_text(dash, "claude-preview") or ""
        check("A5 해제 미리보기: 빼는 항목 8개 · 바이트 동일 안내 · 빠질 줄(\"− \")", ok and "pcdeck 항목 8개를 뺍니다" in pv_text and "바이트 동일" in pv_text and dash.ev("document.querySelectorAll('span.cd-del').length") > 0, pv_text[:200])
        leaked = [m for m in markers if m in (card_text(dash, "claude-card") or "")]
        check("A5 해제 차이에도 사용자 설정의 다른 줄이 없다", not leaked, leaked)
        dash.ev("document.getElementById('claude-preview-close').click();1")
        res_text = do_flow(dash, "remove")
        report["remove_result"] = res_text
        check("A5 해제 결과: 바이트 동일", res_text is not None and "바이트 동일" in res_text and "내용 동치" not in res_text, res_text)
        check("A5 해제 뒤 설정 파일이 원본과 바이트까지 동일(해시)", sha(settings) == h0 and settings.read_bytes() == original)
        check("A5 해제 뒤 대화상자 DOM 0개 · 상태 줄 = 연결 안 됨", dialogs(dash) == 0 and dash.wait_js("document.getElementById('claude-headline').textContent", "연결 안 됨", timeout=15)[0])

        # --- 재연결 + 사용자 수정 → 내용 동치 ---
        res_text = do_flow(dash, "install")
        check("A6 다시 연결", res_text is not None and "연결했습니다" in res_text, res_text)
        text_now = settings.read_text(encoding="utf-8")
        edited = text_now.replace("{", '{\n  "zzUserEdit": 1,', 1)
        settings.write_text(edited, encoding="utf-8", newline="")
        refresh(dash)
        click(dash, "claude-preview-remove")
        dash.wait_js("document.getElementById('claude-preview-box')!==null", True, timeout=15)
        pv_text = card_text(dash, "claude-preview") or ""
        check("A6 연결 뒤 사용자가 고쳤으면 해제 미리보기가 \"내용 동치\"(바이트 동일을 약속하지 않음)", "내용 동치" in pv_text and "바이트 동일" not in pv_text, pv_text[:240])
        dash.ev("document.getElementById('claude-preview-close').click();1")
        res_text = do_flow(dash, "remove")
        check("A6 해제 결과: 내용 동치로 구분해서 말한다", res_text is not None and "내용 동치" in res_text and "바이트 동일" not in res_text, res_text)
        after = json.loads(settings.read_bytes().decode("utf-8"))
        want = dict(orig_obj)
        want["zzUserEdit"] = 1
        check("A6 해제 뒤: 사용자 수정 보존 · 우리 것 0 · 나머지는 원본과 같음", after.get("zzUserEdit") == 1 and ours_count(after, hook_exe) == 0 and after == want, ours_count(after, hook_exe))

        # --- 이전 위치 항목 · disableAllHooks ---
        legacy_bytes = (FIX / "l01_legacy_and_bait.settings").read_bytes()
        settings.write_bytes(legacy_bytes)
        refresh(dash)
        nt = notices(dash)
        check("A7 이전 위치 항목 안내 + disableAllHooks 경고", isinstance(nt, list) and "legacy" in nt and "disable" in nt, nt)
        check("A7 체크 상자 \"이전 위치의 pcdeck 항목도 함께 정리\" 가 기본 해제", dash.ev("document.getElementById('claude-legacy')&&document.getElementById('claude-legacy').checked") is False)
        disable_text = dash.ev("(function(){var p=Array.from(document.querySelectorAll('#claude-notices p')).filter(function(x){return x.dataset.notice==='disable';})[0];return p?p.textContent:'';})()")
        check("A7 disableAllHooks 안내: 어떤 훅도 실행되지 않는다 · pcdeck 은 값을 바꾸지 않는다", "어떤 훅도 실행하지 않습니다" in disable_text and "바꾸지 않습니다" in disable_text, disable_text)
        click(dash, "claude-preview-install")
        dash.wait_js("document.getElementById('claude-preview-box')!==null", True, timeout=15)
        pv_text = card_text(dash, "claude-preview") or ""
        check("A7 체크 안 하면 이전 위치 항목은 그대로 둔다고 말하고 빠질 줄이 없다", "그대로 둡니다" in pv_text and dash.ev("document.querySelectorAll('span.cd-del').length") == 0, pv_text[:200])
        dash.ev("document.getElementById('claude-preview-close').click();1")
        dash.ev("(function(){var b=document.getElementById('claude-legacy');b.checked=true;b.dispatchEvent(new Event('change',{bubbles:true}));})();1")
        click(dash, "claude-preview-install")
        dash.wait_js("document.getElementById('claude-preview-box')!==null", True, timeout=15)
        all_text = card_text(dash, "claude-card") or ""
        check("A7 체크하면 이전 위치 항목이 \"− \" 줄로 보이고, 미끼(echo pcdeck-hook · 셸 문자열)는 화면에 없다",
              dash.ev("document.querySelectorAll('span.cd-del').length") > 0 and "old-install" in all_text and "echo pcdeck-hook" not in all_text and "fake" not in all_text, all_text[-300:])
        dash.ev("document.getElementById('claude-preview-close').click();1")
        res_text = do_flow(dash, "install", legacy=True)
        check("A7 연결 결과에 disableAllHooks 때문에 신호가 안 온다는 말이 붙는다", res_text is not None and "연결했습니다" in res_text and "disableAllHooks" in res_text, res_text)
        obj = json.loads(settings.read_bytes().decode("utf-8"))
        cmds = [str(hd.get("command", "")) for _, hd in handlers(obj)]
        check("A7 이전 위치 항목은 지워지고(old-install 0) 미끼 2개는 보존 · 우리 8개 · disableAllHooks 값은 그대로 true",
              not any("old-install" in c for c in cmds) and "echo pcdeck-hook" in cmds and any(c.startswith('"C:\\fake\\pcdeck-hook.exe"') for c in cmds) and ours_count(obj, hook_exe) == 8 and obj.get("disableAllHooks") is True, cmds)

        # --- 깨진 설정 ---
        broken = (FIX / "b01_trailing_comma.settings").read_bytes()
        settings.write_bytes(broken)
        hb = sha(settings)
        refresh(dash)
        head = card_text(dash, "claude-headline") or ""
        btn = dash.ev("JSON.stringify({i:document.getElementById('claude-preview-install').disabled,r:document.getElementById('claude-preview-remove').disabled})")
        check("A8 깨진 설정: \"읽을 수 없음\" + 본체가 준 이유 + 두 버튼 꺼짐", "읽을 수 없음" in head and "problem" in (notices(dash) or "") and btn == {"i": True, "r": True}, (head, btn))
        r1 = dash.call("claude.hook_preview", {"action": "install"})
        check("A8 다리로 직접 미리보기해도 거부 · 설정 파일 불변", "err" in r1 and sha(settings) == hb, r1)

        # --- 토큰 위생 ---
        settings.write_bytes(original)
        refresh(dash)
        r2 = dash.call("claude.hook_install", {"token": "hk1-424242"})
        check("A9 없는 토큰으로 연결 → PREVIEW_EXPIRED · 파일 불변", r2.get("err", {}).get("code") == "PREVIEW_EXPIRED" and sha(settings) == h0, r2)
        r3 = dash.call("claude.hook_install", {"token": "t", "force": True})
        check("A9 모르는 인자 거부(INVALID_REQUEST)", r3.get("err", {}).get("code") == "INVALID_REQUEST", r3)
        r4 = dash.call("claude.hook_write_raw")
        check("A9 모르는 명령 거부(UNSUPPORTED_TYPE)", r4.get("err", {}).get("code") == "UNSUPPORTED_TYPE", r4)
        pvr = dash.call("claude.hook_preview", {"action": "install"}).get("ok", {})
        tok = pvr.get("token")
        r5 = dash.call("claude.hook_remove", {"token": tok})
        check("A9 연결용 토큰을 해제에 쓰면 거부(다른 동작의 토큰) · 파일 불변", "err" in r5 and sha(settings) == h0, r5)

        # --- 대화상자를 연 채 탭 이동 ---
        refresh(dash)
        click(dash, "claude-preview-install")
        dash.wait_js("document.getElementById('claude-confirm')!==null", True, timeout=15)
        click(dash, "claude-confirm")
        ok, _ = dash.wait_js("document.querySelectorAll('dialog').length", 1, timeout=10)
        dash.ev("PC.main.show('home');1")
        time.sleep(0.4)
        check("A10 대화상자를 연 채 다른 탭으로 가면 DOM 에서 빠진다(숨겨진 탭 안에 열린 채 남지 않는다)", ok and dialogs(dash) == 0, dialogs(dash))
        dash.ev("PC.main.show('settings');1")
        time.sleep(0.6)
        # 오버레이 점검(플레이북 규칙 4)
        blocked = dash.ev("(function(){var t=Array.from(document.querySelectorAll('a[href],button,input')).filter(function(e){var r=e.getBoundingClientRect();"
                          "return r.width>8&&r.height>8&&r.top>=0&&r.bottom<=innerHeight&&r.left>=0&&r.right<=innerWidth;});"
                          "var b=t.filter(function(e){var r=e.getBoundingClientRect();var top=document.elementFromPoint(r.left+r.width/2,r.top+r.height/2);"
                          "return top&&!e.contains(top)&&!top.contains(e)&&getComputedStyle(e).pointerEvents!=='none';});"
                          "return JSON.stringify({checked:t.length,blocked:b.length,names:b.map(function(e){return e.textContent.trim().slice(0,25);})});})()")
        report["overlay"] = blocked
        check("A10 오버레이 점검: 대화상자를 닫은 뒤 설정 탭의 가려진 단추 0", isinstance(blocked, dict) and blocked.get("blocked") == 0 and blocked.get("checked", 0) > 0, blocked)
        dash.ev("document.getElementById('tab-home').click();1")
        ok, _ = dash.wait_js("document.getElementById('panel-home').hidden", False, timeout=10)
        check("A10 대화상자를 쓰고 난 뒤 다른 탭 단추가 눌린다", ok)
        check("A10 열었다 닫은 뒤 body 아래 dialog 0 · 쓰기 명령은 이 구간에서 0건(파일 불변)", dialogs(dash) == 0 and sha(settings) == h0)
        ev_text = app.events_text()
        check("A11 events.log 에 다리 오류·차단 없음", "dashboard-reply-failed" not in ev_text and "dashboard-request-blocked" not in ev_text)
        app.command("dashboard close", settle=1.0)
        code = app.quit()
        check("A11 pcdeck 정상 종료 (종료 코드 0)", code == 0, code)

        # ===================== B. Claude 폴더가 없음 =====================
        missing = base / "no-such-claude-home"
        app, dash = launch("r4-t4b-b", missing)
        time.sleep(2.0)
        st = dash.call("claude.hook_status").get("ok", {})
        check("B1 폴더가 없으면 본체 상태 claude_home_found=false", st.get("claude_home_found") is False, st)
        n = dash.ev("Array.from(document.querySelectorAll('[id]')).filter(function(e){return /claude/i.test(e.id);}).length")
        card = dash.ev("document.getElementById('claude-card')===null")
        check("B1 카드 DOM 자체가 없다(id 에 claude 가 든 요소 0) — F-04.1·AC-67", n == 0 and card is True, (n, card))
        pr = dash.call("claude.hook_preview", {"action": "install"})
        check("B1 쓰기 길도 거부(Claude 폴더 없음)", "err" in pr and not missing.exists(), pr)
        check("B1 거부해도 폴더를 만들지 않는다", not missing.exists())
        app.command("dashboard close", settle=1.0)
        check("B1 pcdeck 정상 종료", app.quit() == 0)

        # ===================== C. --claude-home 없음(시험 모드) =====================
        app, dash = launch("r4-t4b-c", None)
        time.sleep(2.0)
        st = dash.call("claude.hook_status").get("ok", {})
        n = dash.ev("Array.from(document.querySelectorAll('[id]')).filter(function(e){return /claude/i.test(e.id);}).length")
        check("C1 시험 모드에 --claude-home 이 없으면 서비스 자체가 없다 → 상태 부재 · 카드 DOM 0(실제 ~/.claude 는 열지도 않는다)", st.get("claude_home_found") is False and n == 0, (st, n))
        check("C1 이유가 events.log 에 한 줄(경로 없이)", "dashboard-claude unavailable" in app.events_text())
        app.command("dashboard close", settle=1.0)
        check("C1 pcdeck 정상 종료", app.quit() == 0)

        # ===================== D. 칩을 끈 채 시작(T5a ⑤ — 연결 카드는 Claude 홈만 있으면 있다) =====================
        claude_d = base / "claude-home-d"
        claude_d.mkdir(parents=True, exist_ok=True)
        (claude_d / "settings.json").write_bytes(original)
        app, dash = launch("r4-t5a-d", claude_d)
        app.command("set claude_chip_enabled=0", settle=1.0)
        app.command("dashboard close", settle=1.0)
        check("D0 칩 끄기 설정 뒤 정상 종료", app.quit() == 0)
        n0 = len(app.events_lines())
        app.start()
        check("D1 재시작: 칩 꺼짐 → 수신기 시작 안 함(F-04.1 막대 쪽)", app.wait_event("claude-receiver not-started", timeout=20, since=n0) is not None)
        dec = app.wait_event("claude-home decided", timeout=5, since=n0) or ""
        check("D1 시작 결정 1줄(이유 이름만 · 경로 없음)", "reason=present" in dec and str(claude_d) not in dec, dec)
        dash = Dash(app)
        app.command("dashboard open settings", settle=0.5)
        check("D1 대시보드 열림", app.wait_event("dashboard-page-loaded", timeout=20, since=n0) is not None)
        dash.wait_js("document.getElementById('panel-settings').hidden", False, timeout=20)
        ok, _ = dash.wait_js("document.getElementById('claude-card')!==null", True, timeout=20)
        check("D1 칩이 꺼져 있어도 Claude 홈이 있으면 연결 카드가 있다(D-8 — 존재 조건은 홈 하나)", ok)
        st = dash.call("claude.hook_status").get("ok", {})
        check("D1 본체 상태: 홈 있음 · 연결 안 됨 · signal = not_connected", st.get("claude_home_found") is True and st.get("state") == "not_installed" and
              (st.get("signal") or {}).get("verdict") == "not_connected", st.get("signal"))
        res = do_flow(dash, "install")
        check("D2 칩이 꺼져 있어도 연결할 수 있다", res is not None and "연결했습니다" in res, res)
        sg = (dash.call("claude.hook_status").get("ok", {}) or {}).get("signal") or {}
        check("D2 연결 뒤 signal = not_receiving(수신기 없음 — 신호 없음 경고를 내지 않는다)", sg.get("verdict") == "not_receiving", sg)
        refresh(dash)
        check("D2 화면 신호 줄 = 신호를 받지 않는다는 안내", "신호를 받고 있지 않습니다" in (card_text(dash, "claude-signal") or ""), card_text(dash, "claude-signal"))
        res = do_flow(dash, "remove")
        check("D3 칩이 꺼져 있어도 [연결 해제] 길이 있다 → 바이트 동일", res is not None and "바이트 동일" in res and sha(claude_d / "settings.json") == hashlib.sha256(original).hexdigest(), res)
        app.command("dashboard close", settle=1.0)
        check("D3 pcdeck 정상 종료", app.quit() == 0)
    finally:
        for a in apps:
            try:
                if a.proc is not None and a.proc.poll() is None:
                    a.quit()
            except Exception as e:  # noqa: BLE001
                print("정리 중 오류:", e, flush=True)
        # R-018: pcdeck 가 끝난 뒤 이 실행이 만든 시험 홈들·가짜 Claude 홈을 정리한다(도는 중이면 지우지 않고 경고만 — 강제 종료 없음)
        for a in apps:
            a.cleanup()
        common.hygiene.release(base)
        real_after = real_hash()
        check("RG5 실제 ~/.claude/settings.json 의 해시가 시험 전후 같다(값 출력 없음, 없었으면 둘 다 absent)", real_after == real_before, "before/after 가 다르다")
        report["real_settings_unchanged"] = real_after == real_before
    report["results"] = C.results
    p, f = C.summary()
    report["pass"], report["fail"] = p, f
    pathlib.Path(out).write_text(json.dumps(report, ensure_ascii=False, indent=1), encoding="utf-8")
    print("PASS %d / FAIL %d  (결과 %s)" % (p, f, out))
    return 0 if f == 0 else 1


if __name__ == "__main__":
    ap = argparse.ArgumentParser(description=__doc__.splitlines()[0])
    ap.add_argument("--self-test", action="store_true", help="브리지 없는 자기 시험(정적 + node 동작 + 음성 대조군)")
    ap.add_argument("--allow-no-node", action="store_true")
    ap.add_argument("--exe", default=str(REPO / "target" / "r4-t4b" / "release" / "pcdeck.exe"))
    ap.add_argument("--out", default=str(pathlib.Path(os.environ.get("TEMP", ".")) / ("pcdeck-r4-dash-claude-%s.json" % time.strftime("%Y%m%d-%H%M%S"))))
    a = ap.parse_args()
    if a.self_test:
        sys.stdout.reconfigure(encoding="utf-8", errors="replace")
        C = self_test(a.allow_no_node)
        p, f = C.summary()
        print("SELF-TEST PASS %d / FAIL %d" % (p, f))
        sys.exit(0 if f == 0 else 1)
    sys.exit(main_app(a.exe, a.out))
