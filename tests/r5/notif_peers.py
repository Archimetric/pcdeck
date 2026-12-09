"""R5-T7b 내 기기 막대·패널 알림 시험.

  python -I -X utf8 tests/r5/notif_peers.py
      소스 자기 시험(앱·DB·네트워크 무접촉, 임시 파일 0):
      ① `peers.events` 를 비우는 곳은 앱 안에 notify/peers.rs 한 곳뿐(대시보드 다리는 받지 않는다 — 비우면 알림이 사라진다)
      ② `with_peers`(서비스 잠금을 오래 쥘 수 있음)는 작업 스레드(poll_loop·apply_hq)에서만 — UI 틱 경로에서 부르지 않는다
      ③ [이 PC 도 맞추기] = `peers.set_hq` 는 링크 클릭 분기에서만(알림이 오는 것만으로는 적용하지 않는다, P-12)
      ④ 로그에 이름·주소·기기 id 를 쓰지 않는다(§16) · 문구는 GDI 글자로만(HTML·마크업 API 없음)
      ⑤ 사양 문구(F-05.12·F-05.14·C-2·N-06·P-12·S-23) · 발표 모드 가림(F-01.15) 연결
      ⑥ 음성 대조군: ③ 을 망가뜨린 사본(알림 수신 즉시 적용)에서 시험이 실패해야 한다.
      문구·합치기·발표 모드 가림·대기열 규칙은 단위 시험이 한다 — `cargo test -j 2 -p pcdeck notify`.

  실앱 절(R5-T8 — T7b 의 BLOCKED 를 닫음): 위 소스 자기 시험 뒤에 두 인스턴스 루프백(`test-loopback` 기능 빌드 + 시험 모드 + %TEMP% 시험 홈,
  R5-T7c 진입점)으로 **실제 상대 인스턴스가 일으킨** 알림 말풍선을 본다 — 제품 코드에 시험용 알림 주입은 없다.
      ① 틀린 코드 → 호스트 말풍선 "누군가 잘못된 코드를 입력했습니다 — 다른 PC(<출발 주소>) · 틀린 횟수 1회"(N-06), [닫기]
      ② 올바른 코드로 연결 — 음성 대조군: 그동안 틀린 코드 말풍선 0
      ③ 발표 모드 중 상대가 메인(HQ)을 바꿈 → 말풍선 창 0·막대에 이름 0(보류) → 풀면 뜸 → [이 PC 도 맞추기](링크) → 이 PC 도 같은 메인(P-12)
      ④ 상대가 [연결 끊기] → "<이름> 이(가) 연결을 끊었습니다 …" → 떠 있는 동안 발표 모드 → 닫힘 → 풀면 다시 뜸(대기열 원본)
      ⑤ 말풍선·대기열 기록 줄에 이름·주소·기기 id 0
  exe 가 루프백 진입점을 알리지 않으면 실앱 절은 BLOCKED(아무것도 누르지 않음 — 실제 주소 bind 방지). BLOCKED 도 종료 코드 1.

  python -I -X utf8 tests/r5/notif_peers.py [--loopback-exe <기능 빌드 pcdeck.exe>] [--static-only]
      기본 exe = target/debug/pcdeck.exe(`cargo build -j 2 -p pcdeck --features test-loopback`). `--static-only` 는 소스 자기 시험만.
"""
import json
import pathlib
import re
import sys
import time

REPO = pathlib.Path(__file__).resolve().parents[2]
if str(REPO) not in sys.path:
    sys.path.insert(0, str(REPO))
from tests.r13.table_ko import EN, KO  # noqa: E402  (R13: 화면 글자 원본 = 코어 문구 표)

APP = REPO / "crates" / "pcdeck" / "src"
NOTIFY = APP / "notify"


class Checks:
    def __init__(self):
        self.results = []

    def check(self, name, ok, detail=""):
        self.results.append((name, bool(ok)))
        print(("PASS " if ok else "FAIL ") + name + ((" :: " + str(detail)[:400]) if detail and not ok else ""), flush=True)
        return bool(ok)

    def blocked(self, name, why):
        self.results.append((name, None))
        print("BLOCKED " + name + " :: " + why, flush=True)

    def summary(self):
        p = sum(1 for _, ok in self.results if ok is True)
        f = sum(1 for _, ok in self.results if ok is False)
        b = sum(1 for _, ok in self.results if ok is None)
        return p, f, b


def read(p):
    return pathlib.Path(p).read_text(encoding="utf-8")


def strip_tests(src):
    """`#[cfg(test)]` 모듈 뒤는 시험 코드 - 제품 코드 검사에서 뺀다."""
    i = src.find("#[cfg(test)]")
    return src if i < 0 else src[:i]


def fn_body(src, name):
    """`fn name(` 부터 그 함수의 닫는 중괄호까지(문자열·주석 속 중괄호는 이 소스에 없다고 보고 단순 계산)."""
    m = re.search(r"\bfn\s+" + re.escape(name) + r"\b[^{]*\{", src)
    if not m:
        return None
    depth, i = 1, m.end()
    while i < len(src) and depth:
        c = src[i]
        depth += (c == "{") - (c == "}")
        i += 1
    return src[m.start():i]


def run_static(c, peers_src, model_src):
    prod_peers = strip_tests(peers_src)
    prod_model = strip_tests(model_src)

    # ① peers.events 를 비우는 호출은 앱 전체에서 notify/peers.rs 한 곳
    callers = []
    for f in sorted(APP.rglob("*.rs")):
        t = strip_tests(read(f))
        for m in re.finditer(r"handle\(\s*svc\s*,\s*(?:ipc_peers::)?PeersCommand::Events\s*\)", t):
            callers.append(f.relative_to(APP).as_posix())
    c.check("① peers.events 를 꺼내는 곳은 notify/peers.rs 한 곳", callers == ["notify/peers.rs"], callers)
    bridge = read(APP / "dashboard" / "peers_job.rs")
    c.check("① 대시보드 다리는 peers.events 를 받지 않는다(T7a)", "peers.events" in bridge and "refused" in bridge)

    # ② with_peers 는 작업 스레드 함수 안에서만
    uses = [m.start() for m in re.finditer(r"with_peers\(", prod_peers)]
    allowed = [fn_body(prod_peers, n) for n in ("poll_loop", "apply_hq")]
    spans = []
    for body in allowed:
        if body is not None:
            s = prod_peers.find(body)
            spans.append((s, s + len(body)))
    outside = [u for u in uses if not any(a <= u < b for a, b in spans)]
    c.check("② with_peers 는 poll_loop·apply_hq(작업 스레드) 안에서만", uses and not outside, f"사용 {len(uses)}곳, 바깥 {len(outside)}곳")
    c.check("② 꺼내기·적용은 스레드 위에서 돈다(thread::Builder)", prod_peers.count("std::thread::Builder::new()") >= 2)
    tick_body = (fn_body(prod_peers, "on_tick") or "") + (fn_body(prod_peers, "show_next") or "") + (fn_body(prod_peers, "ready_to_show") or "")
    c.check("② UI 틱 경로(on_tick·show_next·ready_to_show)에 서비스 호출 0", tick_body and "with_peers" not in tick_body and "ipc_peers" not in tick_body)
    main_win = read(APP / "app" / "main_window.rs")
    c.check("② 앱 틱은 한 줄만 부른다", main_win.count("crate::notify::peers::on_tick()") == 1)

    # ③ set_hq 는 링크 분기에서만
    sethq = [m.start() for m in re.finditer(r"PeersCommand::SetHq", prod_peers)]
    apply_def = fn_body(prod_peers, "apply_hq") or ""
    in_apply = [s for s in sethq if prod_peers.find(apply_def) <= s < prod_peers.find(apply_def) + len(apply_def)]
    c.check("③ SetHq 는 apply_hq 안에만", len(sethq) == 1 and len(in_apply) == 1, sethq)
    calls = [m.start() for m in re.finditer(r"\bapply_hq\(", prod_peers)]
    c.check("③ apply_hq 는 정의 1 + 호출 1", len(calls) == 2, calls)
    act = fn_body(prod_peers, "on_bubble_action") or ""
    branch = re.search(r"ACT_OPTIMIZE\s*=>\s*\{(.*?)\n        \}", act, re.S)
    c.check("③ 호출은 ACT_OPTIMIZE(링크 클릭) 분기 안", bool(branch) and "apply_hq(" in branch.group(1), act[:200])
    c.check("③ 링크 분기에서도 HqAnnounced 일 때만", bool(branch) and "PeerKind::HqAnnounced" in branch.group(1))
    c.check("③ 수신 경로(push_all·drain)는 적용하지 않는다", "apply_hq" not in (fn_body(prod_peers, "push_all") or "") + (fn_body(prod_peers, "drain") or ""))

    # ④ 로그에 이름·주소·id 0, 마크업 0
    log_lines = [ln for ln in prod_peers.splitlines() if "log(" in ln]
    leaks = [ln.strip() for ln in log_lines if re.search(r"\.name\b|\.source\b|hq_device_id|device_name|device_id|\bnames\b|raw\.", ln)]
    c.check("④ peers.rs 로그에 이름·주소·기기 id 없음", log_lines and not leaks, leaks)
    c.check("④ 문구 파일은 마크업·HTML 을 만들지 않는다", not re.search(r"innerHTML|<b>|<a |href=", prod_model))
    # R13: 이름은 문구 표 틀의 {who} 자리로 들어간다(`("who", &who)`) — 예전 `format!("{who}…")` 글자 대조를 대체
    c.check("④ 이름은 코어 값 그대로(`text::peer_text` 한 곳으로만 끼움)", prod_model.count("text::peer_text(") >= 3 and '("who", &who)' in prod_model)

    # ⑤ 사양 문구 — R13: 글자 원본은 코어 문구 표(i18n/table/notify.rs). 한국어 열 = 예전 사양 문구 그대로, 영어 열은 비어 있지 않고 같은 자리 표시자를 가짐,
    # 앱 파일(peers_model.rs)은 그 키를 부른다.
    must = {
        "F-05.14·N-06 출발 주소": ("native.notify.peer.other_pc", "다른 PC({a})"),
        "F-05.14 틀린 코드": ("native.notify.peer.wrong_code.title", "누군가 잘못된 코드를 입력했습니다"),
        "C-2 승인 안 됨": ("native.notify.peer.code_ok.body", "연결이 승인되지 않았습니다 — 상대 화면을 확인하세요"),
        "잠금 안내": ("native.notify.peer.locked", "[새 코드 만들기]"),
        "F-05.12 깨우기 대행": ("native.notify.peer.wake.body", "의 요청으로 {target} 을(를) 깨웠습니다"),
        "F-05.12 저장공간 요약": ("native.notify.peer.cleanup.body", "이(가) 저장공간 요약을 요청했습니다"),
        "해제당함": ("native.notify.peer.revoked.body", "이(가) 연결을 끊었습니다 — 다시 연결하려면 새로 페어링하세요"),
        "P-12 링크": ("native.notify.peer.hq_label", "이 PC 도 맞추기"),
        "S-23 외 N건": ("native.notify.peer.more", " 외 {n}건"),
    }
    for label, (key, needle) in must.items():
        ko, en = KO.get(key, ""), EN.get(key, "")
        ph = sorted(set(re.findall(r"\{[a-z]+\}", ko)))
        ok = needle in ko and bool(en) and sorted(set(re.findall(r"\{[a-z]+\}", en))) == ph and f'"{key}"' in prod_model
        c.check(f"⑤ 문구 — {label}", ok, f"{key} ko={ko!r} en={en!r}")
    c.check("⑤ 문구 — F-01.15 가림 연결", "text::MASK" in prod_model, "text::MASK")
    c.check("⑤ N-06 이후 '(확인 안 된 이름)' 꼬리표 문구 없음", "확인 안 된 이름" not in prod_model)
    c.check("⑤ 말풍선 내용은 발표 모드 값을 읽어 가린다(모르면 가림)", "presentation_active()" in prod_peers and "model::content(n, masked)" in prod_peers)
    flow = read(NOTIFY / "flow.rs")
    c.check("⑤ 대기열에 없는 알림은 창을 만들기 전에 그만둔다", "why=not_queued" in flow and flow.index("why=not_queued") < flow.index("notify::create("))


def main():
    c = Checks()
    peers_src = read(NOTIFY / "peers.rs")
    model_src = read(NOTIFY / "peers_model.rs")
    run_static(c, peers_src, model_src)

    # ⑥ 음성 대조군 — 알림 수신(push_all)에서 곧바로 적용하도록 망가뜨린 사본은 시험을 실패시켜야 한다
    bad = peers_src.replace(
        "let kind = notice.kind;",
        "let kind = notice.kind;\n                if let Some(h) = notice.hq_device_id.clone() { apply_hq(h); }",
        1,
    )
    sink = Checks()
    sink.check = lambda name, ok, detail="": (sink.results.append((name, bool(ok))), bool(ok))[1]
    run_static(sink, bad, model_src)
    broken = [n for n, ok in sink.results if ok is False]
    c.check("⑥ 음성 대조군: 수신 즉시 적용으로 망가뜨린 사본은 실패한다", bool(broken), "망가뜨려도 통과함")

    args = sys.argv[1:]
    if "--static-only" not in args:
        exe = pathlib.Path(args[args.index("--loopback-exe") + 1]) if "--loopback-exe" in args else REPO / "target" / "debug" / "pcdeck.exe"
        run_app(c, exe.resolve())
    p, f, b = c.summary()
    print(f"결과: PASS {p} / FAIL {f} / BLOCKED {b}")
    return 1 if f or b else 0


# ---------------------------------------------------------------- 실앱 절 (R5-T8 — T7b BLOCKED 닫기)

STARTED_RE = re.compile(r"peers started .*mode=loopback build=PCDECK_APP_TEST_LOOPBACK_BUILD ip=(127\.78\.\d{1,3}\.\d{1,3})")
WINTEXT_RE = re.compile(r'wintext="(.*)"\s*$')


def _bubble_after(app, since, rule, timeout=25):
    """`since` 줄 뒤에 `rule` 말풍선이 뜨면 (말풍선 창 글자, 다음 줄 위치). 그 사이 다른 내 기기 말풍선은 닫아 넘긴다."""
    t0 = time.monotonic()
    pos = since
    while time.monotonic() - t0 < timeout:
        lines = app.events_lines()
        for i in range(pos, len(lines)):
            ln = lines[i]
            if "bubble-shown" in ln and " rule=peer_" in ln:
                pos = i + 1
                if (" rule=%s " % rule) in ln:
                    d = app.dump()
                    m = WINTEXT_RE.search(d.get("bubble") or "")
                    return (m.group(1) if m else ""), pos
                app.command("bubble close", settle=0.6)
        time.sleep(0.3)
    return None, pos


def _close_bubble(app):
    n = len(app.events_lines())
    app.command("bubble close", settle=0.6)
    return app.wait_event("bubble-destroyed", timeout=8, since=n) is not None


def _call(dash, cmd, args=None):
    return dash.call(cmd, args).get("ok") or {}


def _wait(fn, timeout, interval=0.4):
    t0 = time.monotonic()
    while time.monotonic() - t0 < timeout:
        v = fn()
        if v:
            return v
        time.sleep(interval)
    return None


def _diag(*apps):
    """실패 진단 — 각 홈의 event_log 중 내 기기 행(종류·결과만, 읽기 전용)."""
    import sqlite3
    out = []
    for a in apps:
        try:
            con = sqlite3.connect((a.home / "pcdeck.db").resolve().as_uri() + "?mode=ro", uri=True, timeout=5)
            rows = con.execute("SELECT ts_ms, kind, detail_json FROM event_log WHERE kind IN ('remote_request','peer_event','peer_rejected') "
                               "ORDER BY id DESC LIMIT 8").fetchall()
            con.close()
            out.append((a.home.name[:14], [(r[0] % 1_000_000, r[1], r[2]) for r in rows]))
        except sqlite3.Error as e:
            out.append((a.home.name[:14], str(e)))
    return out


def run_app(c, exe):
    """두 인스턴스 루프백(`test-loopback` 기능 빌드 + 시험 모드 + %TEMP% 시험 홈)으로 실제 말풍선을 일으킨다 — 틀린 코드·해제당함·
    HQ 변경 + [이 PC 도 맞추기]·발표 모드 보류/가림. 실제 LAN·Tailscale 송신 0(기능 빌드의 소켓 관문). 이 절의 코드는 IF-09 로 오간다
    (코드 카나리는 `t8_app.py` 몫 — 여기서는 보지 않는다)."""
    sys.path.insert(0, str(REPO))
    sys.path.insert(0, str(REPO / "tests" / "r1"))
    from tests.r1.winlib import App  # noqa: E402
    from tests.r1 import winlib  # noqa: E402
    from tests.r2 import common  # noqa: E402
    from tests.r2.common import Dash  # noqa: E402

    common.setup_utf8()
    winlib.set_dpi_aware()
    name = "실앱 알림(틀린 코드·해제당함·HQ 변경·발표 모드)"
    if not exe.exists():
        c.blocked(name, "기능 빌드 exe 가 없다: cargo build -j 2 -p pcdeck --features test-loopback")
        return
    args = ["--test-harness", "--fake-data=normal", "--no-hotkeys"]
    apps = []
    try:
        H = App(exe, "r5-t8-notif-h", args)
        apps.append(H)
        H.start()
        m = STARTED_RE.search(H.wait_event("peers ", timeout=25) or "")
        if not m:
            c.blocked(name, "이 exe 는 루프백 진입점을 알리지 않는다(기능 꺼진 빌드) — 아무것도 누르지 않음")
            return
        hip = m.group(1)
        J = App(exe, "r5-t8-notif-j", args, env_extra={"PCDECK_TEST_LOOPBACK_PEERS": hip})
        apps.append(J)
        J.start()
        jm = STARTED_RE.search(J.wait_event("peers started", timeout=25) or "")
        c.check("실앱 0 두 인스턴스 루프백 진입점", jm is not None and jm.group(1) != hip)
        dashes = {}
        for side, a in (("H", H), ("J", J)):
            d = Dash(a)
            n0 = len(a.events_lines())
            a.command("dashboard open devices", settle=0.5)
            a.wait_event("dashboard-page-loaded", timeout=25, since=n0)
            d.wait_js("document.getElementById('peers-self-card')!==null", True, timeout=25)
            dashes[side] = d
        hd, jd = dashes["H"], dashes["J"]
        # 1. 틀린 코드 (F-05.14 · N-06 · AC-68)
        st = _call(hd, "pairing.start_host", {"tailscale": False})
        port = (_call(hd, "peers.list").get("listen") or {}).get("port")
        code = st.get("code") or "000000"
        wrong = "%06d" % ((int(code) + 1) % 1_000_000)
        mark = len(H.events_lines())
        _call(jd, "pairing.join", {"manual": "%s:%s" % (hip, port)})
        _wait(lambda: (_call(jd, "pairing.status").get("joiner") or {}).get("phase") == "need_code", 20)
        _call(jd, "pairing.enter_code", {"code": wrong})
        text, mark = _bubble_after(H, mark, "peer_wrong_code")
        c.check("실앱 1 틀린 코드 → H 말풍선 '누군가 잘못된 코드를 입력했습니다 — 다른 PC(<출발 주소>)' (N-06 · 틀린 횟수 1회)",
                text is not None and "누군가 잘못된 코드를 입력했습니다" in text and ("다른 PC(%s)" % jm.group(1)) in text and "틀린 횟수 1회" in text, text)
        c.check("실앱 1 말풍선 [닫기] → 창 없어짐", _close_bubble(H))
        # 2. 올바른 코드로 페어링 — 음성 대조군: 틀린 코드 말풍선 0
        _wait(lambda: (_call(hd, "pairing.status").get("host") or {}).get("phase") == "waiting", 20)
        code2 = _call(hd, "pairing.current_code").get("code")
        mark = len(H.events_lines())
        _call(jd, "pairing.join", {"manual": "%s:%s" % (hip, port)})
        _wait(lambda: (_call(jd, "pairing.status").get("joiner") or {}).get("phase") == "need_code", 20)
        _call(jd, "pairing.enter_code", {"code": code2})
        _wait(lambda: (_call(hd, "pairing.status").get("host") or {}).get("phase") == "approval", 25)
        _call(jd, "pairing.approve", {"perm": "view"})
        _call(hd, "pairing.approve", {"perm": "view"})
        def connected():
            if any(x.get("status") == "connected" for x in _call(jd, "peers.list").get("devices", [])):
                return True
            jd.ev("(function(){var b=document.querySelector('[id^=peers-refresh-]');if(b&&!b.disabled)b.click();})();0")
            return False

        ok = _wait(connected, 90, 2.0)
        time.sleep(2.0)
        wrong_again = [ln for ln in H.events_lines()[mark:] if "rule=peer_wrong_code" in ln]
        c.check("실앱 2 올바른 코드로 연결 · 음성 대조군: 그동안 틀린 코드 말풍선 0", bool(ok) and not wrong_again, (ok, len(wrong_again)))
        while True:  # 연결 요청 등 남은 말풍선 정리
            dd = H.dump().get("bubble") or ""
            if "rule=peer_" not in dd:
                break
            _close_bubble(H)
        hid = (_call(hd, "peers.list").get("self") or {}).get("device_id")
        jid = (_call(jd, "peers.list").get("self") or {}).get("device_id")
        jname = (_call(jd, "peers.list").get("self") or {}).get("name") or ""
        # 3. 발표 모드 중 HQ 변경 — 말풍선 보류(창 0) → 풀면 뜸 · [이 PC 도 맞추기]
        H.command("presentation toggle", settle=1.0)
        pres = "presentation_active=true" in (H.dump().get("state") or "")
        c.check("실앱 3 H 발표 모드 켬(dump state presentation_active=true)", pres)
        mark = len(H.events_lines())
        _call(jd, "peers.set_hq", {"device_id": jid})
        queued = H.wait_event("kind=peer_hq_announced", timeout=60, since=mark)
        time.sleep(3.0)
        shown = [ln for ln in H.events_lines()[mark:] if "bubble-shown" in ln]
        bar = H.dump().get("bar") or ""
        c.check("실앱 3 발표 모드: HQ 변경 알림은 대기열에만(말풍선 창 0) · 막대 글자에 상대 이름 0",
                queued is not None and not shown and (not jname or jname not in bar), (queued is not None, len(shown)))
        H.command("presentation toggle", settle=1.0)
        text, mark2 = _bubble_after(H, mark, "peer_hq_announced", timeout=20)
        c.check("실앱 3 발표 모드를 풀면 HQ 변경 말풍선이 뜬다 — 이름·'메인'·[이 PC 도 맞추기]",
                text is not None and jname in text and "메인" in text and "이 PC 도 맞추기" in text, text)
        n = len(H.events_lines())
        H.command("bubble optimize", settle=1.0)
        applied = H.wait_event("peer-hq-apply ok", timeout=15, since=n)
        hq_now = [x for x in _call(hd, "peers.list").get("devices", []) if x.get("device_id") == jid]
        c.check("실앱 3 [이 PC 도 맞추기](링크) → H 도 같은 기기를 메인으로(P-12)", applied is not None and hq_now and hq_now[0].get("is_hq") is True,
                (applied is not None, hq_now and hq_now[0].get("is_hq")))
        # 4. 해제당함 (+ 말풍선이 떠 있을 때 발표 모드를 켜면 닫히고, 풀면 다시 뜬다 — 대기열이 원본)
        # 해제당함은 S-23 1분 합치기에서 빠진다(R5-T8b, T8 발견 3 — 보안 관련 알림은 즉시). ③ 의 HQ 변경 알림으로 같은 기기의 합치기 창이
        # 열려 있는 상태 그대로가 대조 조건이다: T8 에서는 이 자리에서 52.8초 뒤 "외 1건" 으로 떴다.
        mark = len(H.events_lines())
        t_rev = time.monotonic()
        _call(jd, "peers.revoke", {"device_id": hid})
        text, mark = _bubble_after(H, mark, "peer_revoked_by_peer", timeout=90)
        took = time.monotonic() - t_rev
        print("INFO 실앱 4 해제당함 말풍선까지 %.1f 초 · 합쳐짐 표시 %s" % (took, bool(text and " 외 " in text)), flush=True)
        c.check("실앱 4 J [연결 끊기] → H 말풍선 '<이름> 이(가) 연결을 끊었습니다 — 다시 연결하려면 새로 페어링하세요' — 즉시(≤20초)·'외 N건' 없음"
                "(합치기 창이 열린 채)",
                text is not None and jname in text and "이(가) 연결을 끊었습니다 — 다시 연결하려면 새로 페어링하세요" in text
                and " 외 " not in text and took <= 20, (round(took, 1), text) if text is not None else _diag(H, J))
        n = len(H.events_lines())
        H.command("presentation toggle", settle=1.0)
        closed = H.wait_event("bubble-destroyed", timeout=8, since=n)
        gone = "rule=peer_revoked_by_peer" not in (H.dump().get("bubble") or "")
        H.command("presentation toggle", settle=1.0)
        again, _ = _bubble_after(H, n, "peer_revoked_by_peer", timeout=15)
        c.check("실앱 4 말풍선이 떠 있을 때 발표 모드 → 닫힘(가림) · 풀면 같은 알림이 다시 뜸(대기열 원본)",
                closed is not None and gone and again is not None and jname in again, (closed is not None, gone, again is not None))
        _close_bubble(H)
        logs = [ln for ln in H.events_lines() if "peer-notice" in ln or "bubble-" in ln]
        c.check("실앱 5 말풍선·대기열 기록 줄에 이름·주소·기기 id 0(§16)",
                logs and not any((jname and jname in ln) or jm.group(1) in ln or (jid and jid in ln) for ln in logs), len(logs))
        for side, a in (("H", H), ("J", J)):
            a.command("dashboard close", settle=1.0)
            c.check("실앱 %s 정상 종료" % side, a.quit() == 0)
    finally:
        for a in apps:
            try:
                if a.proc is not None and a.proc.poll() is None:
                    a.quit()
            except RuntimeError as e:
                print("WARN " + str(e), flush=True)
            a.cleanup()


if __name__ == "__main__":
    sys.exit(main())
