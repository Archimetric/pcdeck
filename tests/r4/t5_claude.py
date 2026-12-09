"""R4-T5 Claude 칩 시험·측정 (원장 R-006, MASTERPLAN-R4 §2 T5 행·§4 게이트, 03 AC-19~22·AC-66·AC-67·F-04.8·F-04.10).

시험 모드 + 가짜 데이터 홈 + `--claude-home=<%TEMP% 가짜>` 로만 release pcdeck 를 띄운다. 상태 주입은 실제 경로 - 실제
pcdeck-hook.exe(가짜 입력) -> 이름 있는 파이프 -> 수신기 -> DB -> 칩, 세션 파일 = 가짜 Claude 홈 sessions\\<pid>.json -> 5초 폴링.
IF-09 진입점 = 대시보드 페이지의 `PC.bridge.call`(tests/r2/common.Dash). 실제 Claude Code 를 실행하지 않는다. 실제 ~/.claude 를
읽지도 쓰지 않는다(RG5 해시 비교는 이 하네스 밖에서 시험 전후로 한다). 운영 모드 실행 없음. 강제 종료 없음(앱은 quit 명령, 세션
파일용 자식은 멈춤 파일로 스스로 끝남).

  --phase a67     AC-67: Claude 폴더 없음 -> 막대·패널·대시보드·접근성 트리·창 목록에 Claude 요소 0 -> 폴더 만들고 재시작 -> 나타남
  --phase main    AC-21(.key·허용·모르는 status) · AC-22(이벤트 열 -> 상태 순서 + claude_events 출처) · F-04.8 강조 · 서브에이전트 ·
                  Esc(Stop 없음 -> 세션 파일 idle 로 회복) · F-04.10(pid 소멸) · AC-20(비밀 자리 카나리·토큰 모양 -> DB·events.log·
                  event_log·IF-09·접근성 텍스트·코어 메모리 덤프 0, 남의 토큰 거부·상태 불변)
  --phase ac19    AC-19: 기존 훅 7종 구조 사본 -> IF-09 미리보기·연결 -> 우리 8 + 기존 7/7 -> 해제 -> 바이트 동일 + 되돌림 기록(원문 없음),
                  깨진 사본 11종 -> 쓰기 0, 틀린 토큰 -> 거부·불변
  --phase relay   중계기: 파이프 응답 없음(읽지 않는 서버) -> 종료 0·출력 0·800 ms 상한, 실제 앱 수신기 켬 1세션 100회(교차 확인),
                  AC-66 ③④ release 두 실행 파일 바이트 검사 + 음성 대조군
  --phase mem --run K   상주(칩 켬·세션 4개·5분) Private WS. K=1 은 stale -> unknown -> 다음 신호로 복귀(래치 아님)도 같이 본다.

  사용: python -I -X utf8 tests/r4/t5_claude.py --phase <…> --out <저장소 밖 결과.json>
  준비: cargo build --release -j 2 --workspace (target/release/pcdeck.exe + pcdeck-hook.exe)
"""

import argparse
import hashlib
import json
import os
import pathlib
import re
import sys
import time

REPO = pathlib.Path(__file__).resolve().parents[2]
if str(REPO) not in sys.path:
    sys.path.insert(0, str(REPO))
os.environ.setdefault("PCDECK_EXE", str(REPO / "target" / "release" / "pcdeck.exe"))
os.environ.setdefault("PCDECK_HOOK_EXE", str(REPO / "target" / "release" / "pcdeck-hook.exe"))

from tests.r4 import bar_common as c  # noqa: E402
from tests.r4 import t5_lib as L  # noqa: E402
from tests.r2.common import Dash  # noqa: E402

check = c.check
FIX = REPO / "tests" / "r4" / "fixtures" / "hookcfg"
c.BASE = c.common.TEMP / f"pcdeck-r4-t5-{c.RUN_ID}"
BASE = c.BASE
RESULT = {}
APPS = []
ROWS_RE = re.compile(r'\("(\w+)", (?:Some\("([^"]*)"\)|None), (?:Some\("(\w+)"\)|None)\)')
FEATURE_RE = re.compile(r"Claude [0-9?]+ —|Claude 세션|연결 설정 열기|pcdeck-claude|Claude Code 연결")


class T5App(c.App):
    """bar_common.App + tests/r2/common.Dash 가 쓰는 세 메서드."""

    def __init__(self, *a, **kw):
        super().__init__(*a, **kw)
        APPS.append(self)

    def events_lines(self):
        return self._read_from(0)

    def command(self, text, settle=0.8):
        self.cmd(text, settle)

    def wait_event(self, needle, timeout=15, since=0):
        t0 = time.monotonic()
        while time.monotonic() - t0 < timeout:
            for ln in self.events_lines()[since:]:
                if needle in ln:
                    return ln
            time.sleep(0.25)
        return None


def any_app_alive():
    return any(a.proc is not None and a.proc.poll() is None for a in APPS)


def rows(app):
    """claude dump 의 세션 행 -> {폴더 이름: (상태, 출처)}."""
    app.mark()
    app.cmd("claude dump", 1.0)
    for _ in range(10):
        ln = c.line_with(app.lines(), "dump claude rows=")
        if ln:
            return {m.group(2): (m.group(1), m.group(3)) for m in ROWS_RE.finditer(ln)}
        time.sleep(0.3)
    return {}


def wait_status(app, label, want, timeout=15):
    deadline = time.time() + timeout
    got = None
    while time.time() < deadline:
        got = rows(app).get(label)
        if got and got[0] == want:
            return got
        time.sleep(0.4)
    return got


def wait_from(app, pos, needle, timeout):
    """events.log 의 바이트 위치 pos 뒤에서 needle 줄을 기다린다(rows() 가 mark 를 옮겨도 놓치지 않게)."""
    deadline = time.time() + timeout
    while time.time() < deadline:
        for ln in app._read_from(pos):
            if needle in ln:
                return ln
        time.sleep(0.2)
    return None


def bar_text(app):
    return c.wintext_of(app.dump(), "dump bar ") or ""


def hook(app_home, event, sid, cwd, can=None, args=None, extra_env=None, **extra):
    body = L.hook_body(event, sid, cwd, can, **extra)
    return L.run_hook(c.HOOK_EXE, app_home, event, body, args=args, extra_env=extra_env)


def hook_ok(app, tag, event, sid, cwd, can=None, **extra):
    rc, nbytes, ms = hook(app.home, event, sid, cwd, can, **extra)
    check(rc == 0 and nbytes == 0, f"{tag}: 중계기 {event} 종료 0·출력 0", (rc, nbytes))
    return ms


def open_dashboard(app, tag):
    app.mark()
    app.cmd("dashboard open settings", 0.5)
    ok = app.wait("dashboard-page-loaded", 25) is not None
    check(ok, f"{tag}: 대시보드 페이지 로드")
    dash = Dash(app)
    dash.wait_js("document.getElementById('panel-settings').hidden", False, timeout=20)
    return dash


def uia_names(app, tag):
    out = BASE / f"uia-{tag}.txt"
    text, rc = c.uia_dump([app.pid], out)
    names = re.findall(r"\|name=(.*?)\|class=", text)
    return text, names, rc


# ============================================================ AC-67

def phase_a67():
    from tests.r4 import bar_claude as bc
    print("== AC-67 Claude 폴더 없음 -> 요소 0, 만든 뒤 재시작 -> 나타남", flush=True)
    ch = BASE / "claude-a67"
    app = T5App(BASE / "home-a67", claude_home=ch)
    res = {}
    try:
        app.start("A67-없음")
        bc.absent_checks(app, "A67", "folder_missing")  # 막대 텍스트·칩 조각·카드 창·창 목록·UIA 트리·수신기·중계기 0
        dash = open_dashboard(app, "A67")
        time.sleep(3.0)
        card = dash.ev("document.getElementById('claude-card')===null")
        txt = dash.ev("document.getElementById('panel-settings').textContent") or ""
        check(card is True, "A67: 대시보드 설정 탭에 Claude 카드 DOM 0", card)
        check("Claude Code 연결" not in txt and "pcdeck-hook" not in txt, "A67: 설정 탭 글자에 Claude 연결 문구 0")
        st = dash.call("claude.hook_status")
        res["absent_hook_status"] = st
        okv = st.get("ok") or {}
        check(okv.get("claude_home_found") is False or "err" in st, "A67: IF-09 hook_status = Claude 홈 없음", st)
        wins = c.windows_of(app.pid)
        check(not any(FEATURE_RE.search(t) or cl.startswith("pcdeck-claude") for _, cl, t, _ in wins), "A67: 대시보드 연 뒤 창 목록에도 Claude 요소 0",
              [(cl, t[:40]) for _, cl, t, _ in wins])
        _, names, rc = uia_names(app, "a67-dash")
        check(rc == 0 and not any(FEATURE_RE.search(n) for n in names), "A67: 대시보드 연 뒤 UIA 트리에 Claude 칩·카드 요소 0",
              [n for n in names if FEATURE_RE.search(n)][:5])
        check(app.quit() == 0, "A67: 정상 종료")
        (ch / "sessions").mkdir(parents=True)
        app.start("A67-만든 뒤 재시작")
        init = c.line_with(app.run_lines(), "claude-ui init ")
        check(init is not None and "enabled=true" in init and "reason=present" in init, "A67: 폴더 만든 뒤 재시작 -> 켜짐", init)
        text, *_ = bc.wait_bar_text(app, "Claude 0")
        check(text is not None and "Claude 0 — 열린 세션 없음" in text, "A67: 막대 칩 나타남(Claude 0)", text)
        check((app.home / "run" / "hook.pipe").exists(), "A67: 수신기 시작(run\\hook.pipe)")
        dash = open_dashboard(app, "A67-재시작")
        ok, _ = dash.wait_js("document.getElementById('claude-card')!==null", True, timeout=20)
        check(ok, "A67: 대시보드 Claude 카드 나타남")
        _, names, rc = uia_names(app, "a67-present")
        check(rc == 0 and any("Claude 0 —" in n for n in names), "A67: UIA 트리에 칩 이름 나타남(양성 대조)", [n for n in names if "Claude" in n][:5])
        check(app.quit() == 0, "A67: 정상 종료(재시작 뒤)")
    finally:
        app.ensure_stopped()
    RESULT["a67"] = res


# ============================================================ main (AC-20·21·22 등)

def scan_text(label, text, sets, results):
    found = {}
    for name, can in sets.items():
        f = can.found_in_text(text)
        if f:
            found[name] = f
    results[label] = found
    return found


def phase_main():
    print("== main: AC-21 · AC-22 · F-04.8 · 서브에이전트 · Esc · F-04.10 · AC-20", flush=True)
    hook_can = L.Canaries()   # 훅 비밀 자리
    key_can = L.Canaries()    # .key 파일 내용
    file_can = L.Canaries()   # 세션 파일의 허용 밖 키
    sets = {"hook": hook_can, "key": key_can, "sessionfile": file_can}
    pos_label = "t5pos" + os.urandom(3).hex()
    res = {"pos_label_len": len(pos_label)}
    stops = []
    children = []

    # 남의 설치 토큰: 다른 홈으로 잠깐 띄워 그 홈의 토큰을 만든다
    fch = BASE / "claude-foreign"
    (fch / "sessions").mkdir(parents=True)
    foreign = T5App(BASE / "home-foreign", claude_home=fch)
    try:
        foreign.start("남의 설치(토큰 만들기)")
        check(foreign.quit() == 0, "남의 설치: 정상 종료")
    finally:
        foreign.ensure_stopped()
    check((foreign.home / "run" / "hook.token").exists(), "남의 설치: 토큰 파일 있음")

    ch = BASE / "claude-main"
    sessions = ch / "sessions"
    sessions.mkdir(parents=True)
    (sessions / "4242.key").write_text(key_can["plain"] + "\n" + key_can["anthropic_like"] + "\n", encoding="utf-8")
    (sessions / "notes.txt").write_text(key_can["github_like"], encoding="utf-8")
    (sessions / "77.json.bak").write_text(json.dumps({"sessionId": "x", "status": key_can["base64_like"]}), encoding="utf-8")
    stop_a, stop_b = BASE / "stop-a", BASE / "stop-b"
    stops += [stop_a, stop_b]
    ca, cb = L.child_waiting_for(stop_a), L.child_waiting_for(stop_b)
    children += [ca, cb]
    now = c.now_ms()
    L.write_session_file(sessions, ca.pid, "t5-file-ok", "busy", r"C:\fake\work\t5-file-ok", now,
                         {"lastPrompt": file_can["plain"], "env": {"K": file_can["github_like"]}, "messages": [file_can["anthropic_like"]]})
    L.write_session_file(sessions, cb.pid, "t5-file-unk", "thinking-new", r"C:\fake\work\t5-file-unk", now)
    app = T5App(BASE / "home-main", claude_home=ch)
    try:
        app.start("main")
        check(app.wait("claude-receiver started", 5) is not None or c.line_with(app.run_lines(), "claude-receiver started") is not None, "main: 수신기 시작")

        # ---- AC-21
        ok = wait_status(app, "t5-file-ok", "working", 15)
        check(ok is not None and ok == ("working", "session_file"), "AC-21: 허용 파일 1개 -> 그 상태(busy=작업 중, 출처 세션 파일)", ok)
        unk = wait_status(app, "t5-file-unk", "unknown", 10)
        check(unk is not None and unk[0] == "unknown", "AC-21: 모르는 status 파일 -> 알 수 없음", unk)
        bt = bar_text(app)
        check("작업 중 1" in bt and "알 수 없음 1" in bt, "AC-21: 칩 접근성 이름 = 작업 중 1·알 수 없음 1", bt)
        app.mark()
        app.cmd("claude dump", 1.0)
        pl = c.line_with(app.lines(), "dump claude enabled") or ""
        m_open = re.search(r"last_opened=(\d+)", pl)
        m_unl = re.search(r"last_unlisted=(\d+)", pl)
        res["poller"] = {"last_opened": m_open and int(m_open.group(1)), "last_unlisted": m_unl and int(m_unl.group(1))}
        check(m_open is not None and int(m_open.group(1)) == 2, "AC-21: 연 파일 = 허용 이름 2개뿐", pl[-200:])
        check(m_unl is not None and int(m_unl.group(1)) >= 3, "AC-21: .key·notes.txt·77.json.bak 은 목록에서 세기만", pl[-200:])

        # ---- AC-22 + F-04.8
        print("-- AC-22 이벤트 열", flush=True)
        seq = [("UserPromptSubmit", {}, "working"), ("PreToolUse", {"tool_name": "Bash"}, "working"),
               ("Notification", {"notification_type": "permission_prompt"}, "waiting_input"), ("UserPromptSubmit", {}, "working"),
               ("Stop", {}, "done")]
        observed = []
        flashes = []
        t_stop = None
        for ev, extra, want in seq:
            app.mark()
            pos0 = app.pos
            if ev == "Stop":
                t_stop = time.time()
            hook_ok(app, "AC-22", ev, "t5-ac22", r"C:\fake\work\t5-ac22", **extra)
            got = wait_status(app, "t5-ac22", want, 10)
            observed.append((ev, got and got[0]))
            check(got is not None and got[0] == want, f"AC-22: {ev} -> {want}", got)
            if want in ("waiting_input", "done"):
                on = wait_from(app, pos0, "claude-chip-flash on", 6)
                off = wait_from(app, pos0, "claude-chip-flash off", 6)
                dt = (bc_ts(off) - bc_ts(on)) if on and off else None
                flashes.append((ev, dt))
                check(on is not None and dt is not None and 2800 <= dt <= 3700, f"F-04.8: 작업 중 -> {want} 칩 3초 강조 ({dt} ms)", (on, off))
        idle = None
        while time.time() - t_stop < 25:
            g = rows(app).get("t5-ac22")
            if g and g[0] == "idle":
                idle = time.time() - t_stop
                break
            time.sleep(0.5)
        # 10초(claude_done_to_idle_sec) + 틱 500 ms + 이 하네스의 dump 왕복(약 1~2초)
        check(idle is not None and 9.5 <= idle <= 14.0, f"AC-22: 완료 -> 약 10초 뒤 유휴 (Stop 뒤 {idle and round(idle, 1)} s 에 관측)", idle)
        res["ac22_observed"] = observed
        res["flash_ms"] = flashes
        res["done_to_idle_s"] = idle and round(idle, 1)

        # ---- 서브에이전트
        print("-- 서브에이전트", flush=True)
        hook_ok(app, "SUB", "SessionStart", "t5-sub", r"C:\fake\work\t5-sub", source="startup")
        check(wait_status(app, "t5-sub", "idle", 8) == ("idle", "hook"), "SUB: SessionStart -> 유휴")
        for ev, extra in (("UserPromptSubmit", {}), ("PreToolUse", {}), ("Notification", {"notification_type": "permission_prompt"}), ("Stop", {})):
            hook_ok(app, "SUB", ev, "t5-sub", r"C:\fake\work\t5-sub", agent_id="agent-t5-1", agent_type="general-purpose", **extra)
        time.sleep(1.5)
        g = rows(app).get("t5-sub")
        check(g is not None and g[0] == "idle", "SUB: agent_id 있는 이벤트 4종 -> 상태 불변(유휴)", g)
        hook_ok(app, "SUB", "UserPromptSubmit", "t5-sub", r"C:\fake\work\t5-sub")
        g = wait_status(app, "t5-sub", "working", 8)
        check(g is not None and g[0] == "working", "SUB: 본 세션 신호는 그대로 반영(양성 대조)", g)

        # ---- Esc (Stop 없음) -> 세션 파일 idle 로 회복
        print("-- Esc 중단", flush=True)
        hook_ok(app, "ESC", "UserPromptSubmit", "t5-esc", r"C:\fake\work\t5-esc")
        check(wait_status(app, "t5-esc", "working", 8) is not None, "ESC: 작업 중")
        stop_e = BASE / "stop-e"
        stops.append(stop_e)
        ce = L.child_waiting_for(stop_e)
        children.append(ce)
        time.sleep(1.0)
        L.write_session_file(sessions, ce.pid, "t5-esc", "idle", r"C:\fake\work\t5-esc", c.now_ms())
        t0 = time.time()
        g = wait_status(app, "t5-esc", "idle", 15)
        res["esc_recover_s"] = round(time.time() - t0, 1)
        check(g == ("idle", "session_file"), f"ESC: Stop 없이도 세션 파일 idle(더 늦은 갱신) -> 유휴 ({res['esc_recover_s']} s)", g)

        # ---- F-04.10 pid 소멸
        print("-- F-04.10 pid 소멸", flush=True)
        stop_a.write_text("stop", encoding="utf-8")
        ca.wait(20)
        t0 = time.time()
        gone = None
        while time.time() - t0 < 20:
            if "t5-file-ok" not in rows(app):
                gone = time.time() - t0
                break
            time.sleep(0.5)
        res["pid_gone_s"] = gone and round(gone, 1)
        check(gone is not None, f"F-04.10: 세션 파일 pid 프로세스 끝 -> 종료(열린 세션에서 빠짐, {res['pid_gone_s']} s)")

        # ---- AC-20 카나리
        print("-- AC-20 카나리", flush=True)
        for ev in c_events():
            extra = {"source": "startup"} if ev == "SessionStart" else {"reason": "other"} if ev == "SessionEnd" else \
                {"notification_type": "permission_prompt"} if ev == "Notification" else {}
            if ev == "SessionEnd":
                continue  # 세션을 열린 채로 두어 카드·덤프 양성 대조에 쓴다(SessionEnd 는 아래 다른 세션으로)
            hook_ok(app, "AC-20", ev, "t5-canary", "C:\\fake\\work\\" + pos_label, hook_can, **extra)
            time.sleep(0.1)
        for ev in c_events():
            extra = {"source": "startup"} if ev == "SessionStart" else {"reason": "other"} if ev == "SessionEnd" else \
                {"notification_type": "permission_prompt"} if ev == "Notification" else {}
            if ev == "SessionEnd":
                continue  # 카드에 (가림) 줄이 보이도록 열린 채로 둔다
            hook_ok(app, "AC-20", ev, "t5-cwdtok", "C:\\fake\\work\\" + hook_can["github_like"], hook_can, **extra)
            time.sleep(0.1)
        # SessionEnd(카나리)는 세 번째 세션으로
        hook_ok(app, "AC-20", "SessionStart", "t5-cend", r"C:\fake\work\t5-cend", hook_can, source="startup")
        hook_ok(app, "AC-20", "SessionEnd", "t5-cend", r"C:\fake\work\t5-cend", hook_can, reason="other")
        time.sleep(1.0)
        rr = rows(app)
        check(pos_label in rr and "(가림)" in rr and "t5-cend" not in rr, "AC-20: 카나리 입력 뒤에도 세션은 정상 처리(폴더 이름·(가림)·끝난 세션 빠짐)",
              {("POS" if k == pos_label else k): v for k, v in rr.items()})
        # 남의 토큰 -> 거부·상태 불변
        before = rows(app)
        bt_before = bar_text(app)
        pipe_name = (app.home / "run" / "hook.pipe").read_text(encoding="utf-8")
        (foreign.home / "run" / "hook.pipe").write_text(pipe_name, encoding="utf-8")
        rcs = []
        for ev, extra in (("UserPromptSubmit", {}), ("Notification", {"notification_type": "permission_prompt"}), ("SessionEnd", {"reason": "other"})):
            rc, nb, _ = hook(foreign.home, ev, "t5-ac22", r"C:\fake\work\t5-ac22", **extra)
            rcs.append((rc, nb))
        time.sleep(1.5)
        after = rows(app)
        check(all(r == (0, 0) for r in rcs), "AC-20: 남의 토큰 중계기도 종료 0·출력 0", rcs)
        check(after.get("t5-ac22") == before.get("t5-ac22") and (after.get("t5-ac22") or ("",))[0] == "idle", "AC-20: 남의 토큰 3건 -> 상태 불변(유휴 그대로, 끝남 아님)",
              (before.get("t5-ac22"), after.get("t5-ac22")))
        check(bar_text(app) == bt_before, "AC-20: 남의 토큰 뒤 칩 접근성 이름 불변")

        # ---- 코어 메모리 덤프(대시보드 열기 전)
        print("-- 코어 메모리 덤프", flush=True)
        c.common.hygiene.require_free_disk(extra_gib=2.0, what="코어 메모리 덤프")
        dump = BASE / "core.dmp"
        ok, size, err = L.minidump(app.pid, dump)
        res["dump_ok"], res["dump_mib"], res["dump_err"] = ok, round(size / 1048576, 1), err
        check(ok and size > 1 << 20, f"AC-20: MiniDumpWriteDump 전체 메모리 ({res['dump_mib']} MiB)", err)
        try:
            needles = [(n + ":" + k, b) for n, can in sets.items() for k, b in can.needles()]
            pos = [("pos/utf8", pos_label.encode("utf-8")), ("pos/utf16", pos_label.encode("utf-16-le"))]
            found = L.search_file(dump, needles + pos)
            res["dump_found"] = sorted(found)
            check(any(f.startswith("pos/") for f in found), "AC-20: 덤프 양성 대조 - 세션 폴더 이름은 찾음(검색이 동작)")
            check(not [f for f in found if not f.startswith("pos/")], "AC-20: 코어 메모리 덤프에 카나리·토큰 모양·.key·세션 파일 밖 키 0",
                  [f for f in found if not f.startswith("pos/")])
        finally:
            if dump.exists():
                os.remove(dump)  # R-018 §3: 대용량 시험 파일은 즉시 정리
        check(not dump.exists(), "AC-20: 덤프 파일 정리됨")

        # ---- 접근성 텍스트 + IF-09
        print("-- 접근성 텍스트 · IF-09", flush=True)
        app.cmd("panel open", 1.2)
        app.cmd("panel pin", 0.8)
        app.mark()
        app.cmd("claude card open", 1.5)
        lines = app.dump()
        card = c.wintext_of(lines, "dump claude-card ") or ""
        bt = c.wintext_of(lines, "dump bar ") or ""
        check(pos_label in card, "AC-20: 카드 양성 대조 - 폴더 이름 보임")
        check("(가림)" in card, "AC-20: 토큰 모양 폴더 이름은 카드에 (가림)", card[:300])
        scan_text("bar_wintext", bt, sets, res.setdefault("acc_found", {}))
        scan_text("card_wintext", card, sets, res["acc_found"])
        text, names, rc = uia_names(app, "main-card")
        check(rc == 0 and any(pos_label in n for n in names), "AC-20: UIA 덤프 성공 + 양성 대조(카드 이름에 폴더 이름)")
        scan_text("uia", text, sets, res["acc_found"])
        check(not any(res["acc_found"].values()), "AC-20: 막대·카드 창 텍스트·UIA 트리에 카나리 0", res["acc_found"])
        app.cmd("panel close", 0.8)
        dash = open_dashboard(app, "main")
        st = dash.call("claude.hook_status")
        ss = dash.call("claude.sessions")
        res["if09_sessions"] = ss.get("err") or "ok"
        if09 = json.dumps(st, ensure_ascii=False) + json.dumps(ss, ensure_ascii=False)
        scan_text("if09", if09, sets, res.setdefault("if09_found", {}))
        check("ok" in st and not any(res["if09_found"].values()), "AC-20: IF-09 hook_status·claude.sessions 응답에 카나리 0", res["if09_found"])
        (st.get("ok") or {}).get("signal")
        check(((st.get("ok") or {}).get("signal") or {}).get("verdict") in ("receiving", "not_connected", "no_signal_yet", "silent", "not_receiving"),
              "IF-09: hook_status.signal 판정 읽음", (st.get("ok") or {}).get("signal"))
        app.cmd("dashboard close", 1.5)
        check(app.quit() == 0, "main: 정상 종료")
    finally:
        app.ensure_stopped()
        for s in stops:
            if not s.exists():
                s.write_text("stop", encoding="utf-8")
        for ch_ in children:
            try:
                ch_.wait(20)
            except Exception:  # noqa: BLE001
                print("자식이 끝나지 않음 pid", ch_.pid, flush=True)

    stopped = c.line_with(app.run_lines(), "claude-receiver stopped")
    res["receiver_stopped"] = stopped and stopped.split("claude-receiver stopped", 1)[1].strip()
    m = re.search(r"rejected=(\d+)", stopped or "")
    check(m is not None and int(m.group(1)) >= 3, "AC-20: 수신기 거부 집계 ≥ 3(남의 토큰)", stopped)

    # ---- 끝난 뒤: DB·events.log·event_log
    print("-- DB · events.log · event_log 검색", flush=True)
    needles = [(n + ":" + k, b) for n, can in sets.items() for k, b in can.needles()]
    pos = [("pos/utf8", pos_label.encode("utf-8"))]
    dbf = L.db_files(app.home)
    found_db = set()
    for f in dbf:
        found_db |= {x + "@" + f.name for x in L.search_file(f, needles + pos)}
    res["db_files"] = [f.name for f in dbf]
    res["db_found"] = sorted(found_db)
    check(any(x.startswith("pos/") for x in found_db), "AC-20: DB 양성 대조 - 폴더 이름은 DB 파일에 있음")
    check(not [x for x in found_db if not x.startswith("pos/")], "AC-20/21: DB 파일(본체·WAL)에 카나리·.key·세션 파일 밖 키 0",
          [x for x in found_db if not x.startswith("pos/")])
    found_log = L.search_file(app.log_path, needles)
    res["events_log_found"] = sorted(found_log)
    check(not found_log, "AC-20/21: events.log 에 카나리 0", sorted(found_log))
    other = [p for p in app.home.rglob("*") if p.is_file() and p.suffix not in (".db",) and "pcdeck.db" not in p.name and p.name != "events.log"]
    found_other = {x + "@" + p.name for p in other for x in L.search_file(p, needles)}
    check(not found_other, "AC-20/21: 데이터 폴더의 그 밖 파일 %d개에 카나리 0" % len(other), sorted(found_other))
    db = app.home / "pcdeck.db"
    ev = L.db_rows(db, "SELECT e.source, e.event_name, e.notification_type, e.raw_status, e.status_after FROM claude_events e "
                       "JOIN claude_sessions s ON s.id = e.session_pk WHERE s.cwd_label = ? ORDER BY e.id", ("t5-ac22",))
    res["ac22_events"] = ev
    want = [("hook", "UserPromptSubmit", None, None, "working"), ("hook", "PreToolUse", None, None, "working"),
            ("hook", "Notification", "permission_prompt", None, "waiting_input"), ("hook", "UserPromptSubmit", None, None, "working"),
            ("hook", "Stop", None, None, "done")]
    check(ev[:5] == want, "AC-22: claude_events = 이벤트 5개 순서·출처 hook·상태(done->idle 틱은 기록 안 함 — T1 J 판단)", ev)
    sf = L.db_rows(db, "SELECT s.cwd_label, e.source, e.event_name, e.raw_status, e.status_after FROM claude_events e "
                       "JOIN claude_sessions s ON s.id = e.session_pk WHERE e.source = 'session_file' ORDER BY e.id")
    res["session_file_events"] = sf
    check(("t5-file-ok", "session_file", "status_change", "busy", "working") in sf, "AC-22/21: 세션 파일 출처 행(raw_status=busy)", sf)
    check(any(r[0] == "t5-esc" and r[4] == "idle" for r in sf), "ESC: 세션 파일 출처 idle 행", sf)
    check(any(r[0] == "t5-file-ok" and r[4] == "ended" for r in sf), "F-04.10: 세션 파일 출처 ended 행", sf)
    sess = L.db_rows(db, "SELECT cwd_label, status, status_source, ended_at_ms IS NOT NULL FROM claude_sessions ORDER BY id")
    res["sessions"] = [(("POS" if r[0] == pos_label else r[0]), r[1], r[2], r[3]) for r in sess]
    check(any(r[0] == "(가림)" for r in sess), "AC-20: 토큰 모양 폴더 이름은 DB 에 (가림)", res["sessions"])
    check(not any(r[1] == "unknown" for r in sess if r[0] not in ("t5-file-unk",)) and len({r[1] for r in sess}) >= 3,
          "RG2: claude_sessions 상태가 이벤트별로 찍힘(전부 unknown 아님)", res["sessions"])
    sub = L.db_rows(db, "SELECT e.event_name, e.status_after FROM claude_events e JOIN claude_sessions s ON s.id=e.session_pk "
                        "WHERE s.cwd_label='t5-sub' ORDER BY e.id")
    res["sub_events"] = sub
    el = L.db_rows(db, "SELECT kind, COALESCE(subject,''), COALESCE(detail_json,'') FROM event_log")
    kinds = {}
    for k, _, _ in el:
        kinds[k] = kinds.get(k, 0) + 1
    res["event_log_kinds"] = kinds
    el_text = "\n".join(s + " " + d for _, s, d in el)
    scan_text("event_log", el_text, sets, res.setdefault("event_log_found", {}))
    check(not any(res["event_log_found"].values()), "AC-20: event_log subject·detail 에 카나리 0", res["event_log_found"])
    check(kinds.get("hook_rejected", 0) >= 1, "AC-20: event_log 에 hook_rejected 집계 행(본문 없음)", kinds)
    check(kinds.get("claude_signal_unknown", 0) >= 1, "AC-21: 모르는 status -> claude_signal_unknown", kinds)
    RESULT["main"] = res


def bc_ts(line):
    from tests.r4 import bar_claude as bc
    return bc.ts_ms(line)


def c_events():
    return ["SessionStart", "UserPromptSubmit", "PreToolUse", "PermissionRequest", "Notification", "Stop", "StopFailure", "SessionEnd"]


# ============================================================ AC-19

def leaf_strings(obj, out):
    if isinstance(obj, dict):
        for k, v in obj.items():
            leaf_strings(v, out)
    elif isinstance(obj, list):
        for v in obj:
            leaf_strings(v, out)
    elif isinstance(obj, str) and len(obj) >= 6:
        out.add(obj)
    return out


def phase_ac19():
    from tests.r4 import dash_claude as dc
    print("== AC-19 병합·원복 (IF-09)", flush=True)
    res = {}
    ch = BASE / "claude-ac19"
    ch.mkdir(parents=True)
    settings = ch / "settings.json"
    original = (FIX / "h7_seven_events.settings").read_bytes()
    settings.write_bytes(original)
    orig_obj = json.loads(original.decode("utf-8"))
    hook_exe = pathlib.Path(c.HOOK_EXE)
    app = T5App(BASE / "home-ac19", claude_home=ch)
    try:
        app.start("AC-19")
        dash = open_dashboard(app, "AC-19")
        st = dash.call("claude.hook_status").get("ok") or {}
        check(st.get("state") == "not_installed" and len(st.get("events_missing", [])) == 8, "AC-19: 연결 전 상태(8개 빠짐)", st)
        res["planned_events"] = st.get("planned_events")
        h0 = hashlib.sha256(settings.read_bytes()).hexdigest()
        pv = dash.call("claude.hook_preview", {"action": "install"}).get("ok") or {}
        check(bool(pv.get("token")) and pv.get("changes") is True, "AC-19: 미리보기 토큰", {k: pv.get(k) for k in ("changes", "added", "branch")})
        check(hashlib.sha256(settings.read_bytes()).hexdigest() == h0, "AC-19: 미리보기만으로 파일 불변")
        bad = dash.call("claude.hook_install", {"token": "0" * 32})
        check("err" in bad and hashlib.sha256(settings.read_bytes()).hexdigest() == h0, "AC-19: 틀린 토큰 -> 거부·파일 불변", bad.get("err"))
        r = dash.call("claude.hook_install", {"token": pv.get("token")})
        rok = r.get("ok") or {}
        check(rok.get("result") == "installed", "AC-19: 연결(installed)", r)
        now_obj = json.loads(settings.read_bytes().decode("utf-8"))
        ours = dc.ours_count(now_obj, hook_exe)
        orig_h = {(ev, hd.get("command") or hd.get("url")) for ev, hd in dc.handlers(orig_obj)}
        now_h = {(ev, hd.get("command") or hd.get("url")) for ev, hd in dc.handlers(now_obj)}
        orig_events = set((orig_obj.get("hooks") or {}).keys())
        kept_events = {ev for ev in orig_events if {(e, x) for e, x in orig_h if e == ev} <= now_h}
        res["existing_events"] = len(orig_events)
        res["kept_events"] = len(kept_events)
        res["existing_handlers"] = len(orig_h)
        res["ours"] = ours
        check(len(orig_events) == 7 and kept_events == orig_events, f"AC-19: 연결 직후 기존 훅 {len(kept_events)}/{len(orig_events)} 종 보존(핸들러 {len(orig_h & now_h)}/{len(orig_h)})")
        check(ours == len(res["planned_events"] or []) and ours >= 7, f"AC-19: 우리 조각 {ours}개", ours)
        check(dc.strip_ours(now_obj, hook_exe) == orig_obj, "AC-19: 우리 것만 빼면 원본과 내용 동치(env·permissions·statusLine·미끼 포함)")
        check(not any("onFailure" in hd for _, hd in dc.handlers(now_obj) if str(hd.get("command", "")).lower() == str(hook_exe).lower()), "AC-19: 우리 항목에 onFailure 없음")
        recs = sorted((app.home / "claude-hook").glob("undo-*.json")) if (app.home / "claude-hook").exists() else []
        check(len(recs) >= 1, "AC-19: 되돌림 기록 있음(데이터 폴더)", recs)
        rec_text = recs[-1].read_text(encoding="utf-8") if recs else ""
        # 우리 조각 자체에 든 낱말(예: "type":"command" 의 "command")은 원문 값이 아니므로 뺀다
        ours_words = leaf_strings([hd for _, hd in dc.handlers(now_obj) if str(hd.get("command", "")).lower() == str(hook_exe).lower()], set())
        leaks = [s for s in leaf_strings(orig_obj, set()) - ours_words if s in rec_text]
        res["undo_ours_words_excluded"] = sorted(ours_words & leaf_strings(orig_obj, set()))
        res["undo_record_bytes"] = len(rec_text.encode("utf-8"))
        check(bool(recs) and not leaks, "AC-19: 되돌림 기록에 설정 원문 값 0(원본 사본 없음 — 개발 규칙 §16 ④)", len(leaks))
        check(rok.get("record") is None or not any(s in json.dumps(rok) for s in leaf_strings(orig_obj, set())), "AC-19: IF-09 연결 응답에 설정 원문 값 0")
        pv2 = dash.call("claude.hook_preview", {"action": "remove"}).get("ok") or {}
        r2 = dash.call("claude.hook_remove", {"token": pv2.get("token")})
        res["remove_result"] = (r2.get("ok") or {}).get("result")
        check(res["remove_result"] == "byte_identical" and settings.read_bytes() == original, "AC-19: 해제 -> 바이트 동일(의미상 원본)", r2)
        # 깨진 사본: 쓰기 0
        broken = sorted(FIX.glob("b*.settings"))
        bres = {}
        for f in broken:
            raw = f.read_bytes()
            settings.write_bytes(raw)
            n_rec = len(list((app.home / "claude-hook").glob("undo-*.json")))
            p = dash.call("claude.hook_preview", {"action": "install"})
            tok = (p.get("ok") or {}).get("token")
            inst = dash.call("claude.hook_install", {"token": tok}) if tok else {"err": "no token"}
            unchanged = settings.read_bytes() == raw
            no_tmp = not (ch / "settings.json.pcdeck-tmp").exists()
            no_rec = len(list((app.home / "claude-hook").glob("undo-*.json"))) == n_rec
            code = (p.get("err") or {}).get("code") if isinstance(p.get("err"), dict) else p.get("err")
            bres[f.stem] = {"preview_err": code, "token": bool(tok), "install_ok": "ok" in inst, "unchanged": unchanged, "no_tmp": no_tmp, "no_new_record": no_rec}
            check(unchanged and no_tmp and no_rec and not tok and "ok" not in inst, f"AC-19: 깨진 사본 {f.stem} -> 연결 중단·쓰기 0", bres[f.stem])
        res["broken"] = bres
        check(len(broken) == 11, f"AC-19: 깨진 사본 {len(broken)}종 시험")
        app.cmd("dashboard close", 1.5)
        check(app.quit() == 0, "AC-19: 정상 종료")
    finally:
        app.ensure_stopped()
    RESULT["ac19"] = res


# ============================================================ relay

def phase_relay():
    print("== relay: 파이프 응답 없음 · 실제 앱 수신기 지연 교차 확인 · AC-66 결과물", flush=True)
    res = {}
    can = L.Canaries()
    ch = BASE / "claude-relay"
    (ch / "sessions").mkdir(parents=True)
    app = T5App(BASE / "home-relay", claude_home=ch)
    try:
        app.start("relay")
        # 실제 앱 수신기 켬 - 1세션 100회(파이썬 자식 실행 비용 포함 - 교차 확인용)
        times = []
        for i in range(100):
            rc, nb, ms = hook(app.home, "PreToolUse", "t5-lat", r"C:\fake\work\t5-lat", can, tool_name="Bash")
            check(rc == 0 and nb == 0, "relay: 앱 수신기 켬 호출 종료 0·출력 0", (i, rc, nb)) if (rc, nb) != (0, 0) else None
            times.append(ms)
            time.sleep(0.03)
        times.sort()
        st = {"n": 100, "mean": round(sum(times) / 100, 2), "p50": round(times[49], 2), "p95": round(times[94], 2), "max": round(times[-1], 2)}
        res["app_on_1session"] = st
        print(f"  앱 수신기 켬 1세션 {st}", flush=True)
        check(st["mean"] <= 50 and st["p95"] <= 150, f"relay: 실제 앱 수신기 켬 1세션 평균 {st['mean']} ≤ 50 · p95 {st['p95']} ≤ 150 ms")
        check(wait_status(app, "t5-lat", "working", 8) is not None, "relay: 앱이 신호를 받음(작업 중)")
        check(app.quit() == 0, "relay: 정상 종료")
    finally:
        app.ensure_stopped()
    # 남은 이름으로 읽지 않는 서버 -> 중계기가 쓰기에서 막힘 -> 800 ms 자체 상한
    name = (app.home / "run" / "hook.pipe").read_text(encoding="utf-8").strip()
    srv = L.SilentPipeServer(name)
    times = []
    outs = []
    try:
        for _ in range(10):
            srv.fresh_instance()
            rc, nb, ms = hook(app.home, "Stop", "t5-silent", r"C:\fake\work\t5-silent", can)
            outs.append((rc, nb))
            times.append(ms)
    finally:
        srv.close()
    times.sort()
    res["silent_pipe"] = {"n": 10, "p50": round(times[4], 1), "max": round(times[-1], 1), "min": round(times[0], 1)}
    print(f"  파이프 응답 없음 {res['silent_pipe']}", flush=True)
    check(all(o == (0, 0) for o in outs), "relay: 파이프 응답 없음 -> 종료 0·출력 0 (10/10)", outs)
    check(times[-1] < 1000, f"relay: 파이프 응답 없음 -> 자체 상한으로 끝남(최대 {times[-1]:.0f} ms, 800 ms + 생성)", times)
    res["silent_pipe_blocked"] = times[0] > 700  # 쓰기가 실제로 막혔는지(막혔으면 ~800 ms, 버퍼에 들어갔으면 수십 ms)

    # AC-66 ③④ 결과물: release 두 실행 파일
    needles = {
        "hook": ["permissionDecision", "\"decision\"", "hookSpecificOutput", "\"continue\"", "decision", "SendInput", "keybd_event", "mouse_event",
                 "PostMessageW", "SendMessageW", "PostThreadMessageW"],
        "pcdeck": ["permissionDecision", "\"decision\"", "hookSpecificOutput", "\"continue\"", "SendInput", "keybd_event", "mouse_event",
                   "PostThreadMessageW", "SendNotifyMessageW", "BroadcastSystemMessage", "AttachThreadInput"],
    }
    bins = {"hook": pathlib.Path(c.HOOK_EXE), "pcdeck": pathlib.Path(c.EXE)}
    for k, p in bins.items():
        data = p.read_bytes()
        hits = [n for n in needles[k] if n.encode() in data]
        res[f"binary_{k}_hits"] = hits
        check(not hits, f"AC-66: release {p.name} 바이트에 결정 출력·키 입력 낱말 0", hits)
        check(b"CreateFileW" in data, f"AC-66: {p.name} 가져오기 이름 양성 대조")
        for n in needles[k]:
            mid = len(data) // 2
            copy = data[:mid] + n.encode() + data[mid:]
            if n.encode() not in copy:
                check(False, f"AC-66: 대조군 {k}/{n}")
        check(True, f"AC-66: {p.name} 음성 대조군 {len(needles[k])}건 걸림")
    check(b"PostMessageW" in bins["pcdeck"].read_bytes(), "AC-66: pcdeck.exe 는 창 메시지 보내기를 가져옴(자기 창·WM_CLOSE — 메시지 인자는 claude_ac66.rs 가 검사)")
    RESULT["relay"] = res


# ============================================================ mem

def phase_mem(run_k):
    print(f"== 상주 #{run_k} (칩 켬·세션 4개·5분)" + (" + stale -> unknown -> 복귀" if run_k == 1 else ""), flush=True)
    res = {}
    ch = BASE / f"claude-mem{run_k}"
    (ch / "sessions").mkdir(parents=True)
    app = T5App(BASE / f"home-mem{run_k}", claude_home=ch)
    try:
        app.start(f"mem{run_k}")
        if run_k == 1:
            app.mark()
            app.cmd("set claude_working_stale_min=5", 1.2)
            check(app.wait("claude-settings changed", 4) is not None or c.line_with(app.lines(), "stale_min=5") is not None, "STALE: stale 5분 설정 반영")
        for i in range(1, 5):
            hook_ok(app, f"mem{run_k}", "SessionStart", f"t5-m{i}", f"C:\\fake\\work\\t5-m{i}", source="startup")
        t_sig = time.time()
        hook_ok(app, f"mem{run_k}", "UserPromptSubmit", "t5-m1", r"C:\fake\work\t5-m1")
        hook_ok(app, f"mem{run_k}", "UserPromptSubmit", "t5-m2", r"C:\fake\work\t5-m2")
        hook_ok(app, f"mem{run_k}", "Notification", "t5-m2", r"C:\fake\work\t5-m2", notification_type="permission_prompt")
        hook_ok(app, f"mem{run_k}", "Stop", "t5-m3", r"C:\fake\work\t5-m3")
        r0 = rows(app)
        check(len(r0) == 4 and r0.get("t5-m1", ("",))[0] == "working", f"mem{run_k}: 세션 4개 열림(작업 중·입력 대기·완료·유휴)", r0)
        env = dict(os.environ, PCDECK_HOME=str(app.home))
        out = c.subprocess.run([sys.executable, "-I", "-X", "utf8", str(REPO / "tests" / "harness" / "memmeter.py"), "--pid", str(app.pid),
                                "--label", f"r4-t5-mem{run_k}", "--idle-seconds", "300", "--interval", "5", "--dashboard", "none",
                                "--wait-start", "0"], env=env, capture_output=True, timeout=420)
        txt = out.stdout.decode("utf-8", errors="replace")
        print(txt[-600:], flush=True)
        mm = re.search(r"M\(유휴 \d+초\) = (.*?) -> (\S+)", txt)
        res["memmeter_line"] = mm and (mm.group(1), mm.group(2))
        summ = sorted((app.home / "measurements").glob("*-summary.json"))
        if summ:
            sj = json.loads(summ[-1].read_text(encoding="utf-8"))
            mi = sj.get("m_idle") or {}
            res["private_ws"] = (mi.get("private_ws") or {}).get("text")
            res["private_ws_mib"] = (mi.get("private_ws") or {}).get("mib") or (mi.get("private_ws") or {}).get("value_mib")
            res["private_bytes"] = (mi.get("private_bytes") or {}).get("text")
            res["proc_count"] = mi.get("proc_count")
            res["verdict"] = sj.get("verdict")
            res["m_idle_keys"] = list(mi.keys())[:8]
        check(out.returncode == 0, f"mem{run_k}: memmeter 종료 코드 {out.returncode}")
        if run_k == 1:
            while time.time() - t_sig < 5 * 60 + 20:
                time.sleep(2)
            g = wait_status(app, "t5-m1", "unknown", 30)
            res["stale_after_s"] = round(time.time() - t_sig, 0)
            check(g is not None and g[0] == "unknown", f"STALE: 작업 중 5분 무신호 -> 알 수 없음 ({res['stale_after_s']} s)", g)
            bt = bar_text(app)
            res["stale_bar"] = bt
            hook_ok(app, "STALE", "PreToolUse", "t5-m1", r"C:\fake\work\t5-m1", tool_name="Bash")
            g2 = wait_status(app, "t5-m1", "working", 8)
            check(g2 is not None and g2[0] == "working", "STALE: 다음 신호 하나로 즉시 작업 중 복귀(래치 아님)", g2)
        check(app.quit() == 0, f"mem{run_k}: 정상 종료")
    finally:
        app.ensure_stopped()
    RESULT[f"mem{run_k}"] = res


def main():
    ap = argparse.ArgumentParser()
    ap.add_argument("--phase", required=True, choices=["a67", "main", "ac19", "relay", "mem"])
    ap.add_argument("--run", type=int, default=1)
    ap.add_argument("--out", required=True)
    a = ap.parse_args()
    out = pathlib.Path(a.out)
    check(not str(out.resolve()).lower().startswith(str(REPO).lower()), "결과 파일은 저장소 밖", out)
    for p, what in ((c.EXE, "pcdeck.exe"), (c.HOOK_EXE, "pcdeck-hook.exe")):
        if not check(pathlib.Path(p).exists(), f"실행 파일 있음 {what}"):
            return 1
    c.common.hygiene.own(BASE, alive=any_app_alive)  # R-018: 이 실행 폴더 전체(시험 홈·가짜 Claude 홈·UIA 덤프)를 끝에 정리
    BASE.mkdir(parents=True, exist_ok=True)
    print(f"base {BASE}", flush=True)
    t0 = time.time()
    try:
        {"a67": phase_a67, "main": phase_main, "ac19": phase_ac19, "relay": phase_relay}.get(a.phase, lambda: phase_mem(a.run))()
    finally:
        prev = json.loads(out.read_text(encoding="utf-8")) if out.exists() else {}
        RESULT["_fails_" + a.phase + (str(a.run) if a.phase == "mem" else "")] = list(c.FAILS)
        RESULT["_seconds_" + a.phase + (str(a.run) if a.phase == "mem" else "")] = round(time.time() - t0)
        prev.update(RESULT)
        out.write_text(json.dumps(prev, ensure_ascii=False, indent=1, default=str), encoding="utf-8")
    return c.finish(f"R4-T5 {a.phase}")


if __name__ == "__main__":
    sys.exit(main())
