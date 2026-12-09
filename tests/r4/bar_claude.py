"""R4-T4a 실앱 시험 - 막대 ③ Claude 칩·Claude 카드·F-04.1 부재·수신기 시작 조건 (MASTERPLAN-R4 D-7·D-8, 03 F-04.1·.7·.8·.10).

시험 모드 + 가짜 홈(%TEMP%\\pcdeck-r4-t4a-<실행ID>\\)으로만 release pcdeck 를 띄운다. 상태 주입은 **실제 경로**로:
훅 = 실제 중계기 pcdeck-hook.exe(가짜 입력) -> 이름 있는 파이프 -> 수신기 -> DB -> 칩, 세션 파일 = 가짜 Claude 홈의 sessions\\<pid>.json
-> 5초 폴링 -> DB -> 칩. 버튼은 시험 제어(`claude chipclick` = 막대 칩 가운데에 WM_LBUTTONDOWN 게시, `click claude <글자>` = 카드
버튼에 WM_LBUTTONUP 게시) - 창 프로시저의 적중 판정·동작은 사람이 누를 때와 같은 길. 실제 마우스는 `--real-mouse` 일 때만.

  A. F-04.1 부재(AC-67 모양): ① --claude-home 없음(환경 변수 CLAUDE_CONFIG_DIR 만 있음) ② 가짜 홈 폴더 없음 ③ 칩 설정 꺼짐 -> 칩 조각·카드 창·접근성 요소·
     수신기(run\\hook.pipe)·세션 폴링 0, 카드 열기 명령도 창 0. 폴더를 만든 뒤 / 설정을 켠 뒤 재시작하면 나타난다.
  B. 칩 상태별 그리기: 세션 없음 -> 유휴 -> 작업 중(파랑) -> 완료(3초 강조, 10초 뒤 유휴) -> 입력 대기(주황) -> 알 수 없음만("Claude ?")
     -> pid 소멸(F-04.10) -> 0. 상태마다 창 텍스트(접근성 이름) + 화면 픽셀(칩 범위 안 점 색) + 스크린샷.
  C. 카드(D-8): 칩 클릭 -> 패널 + 카드, 문구·버튼 2개, 두 출처가 다르면 두 값(F-04.7), 발표 모드 가림, 칩 밖 클릭 = 패널,
     [닫기] -> 창 파괴 + 그 자리 WindowFromPoint 9지점이 pcdeck 아님, [연결 설정 열기] -> 대시보드 설정 탭 요청.
  D. 설정: 폴링 주기 즉시 반영 + ack, 칩 끄기는 다음 시작(그동안 ack 없음).
  E. DPI 100/125/150/200 주입: 자기 검사 기록의 최악 폭(③ "Claude 12" 포함) 넘침 0·메모리·모드 온전, 칩 범위가 막대 안, 자기 검사 Pass.
  F. (--real-mouse) 실제 마우스: 칩 클릭 -> 카드, 카드 닫은 뒤 그 자리 실제 클릭이 아래 시험 창으로 9/9, 막대 바깥 clicktest.
  G. (--mem) 상주 메모리 한 번(memmeter 60초, 대시보드 닫은 상태).
  H. 정상 종료, 띄운 pcdeck 남은 것 0, 카나리(.key 내용) 가 events.log·DB 에 0.

사용 (저장소 루트에서): python -I -X utf8 tests/r4/bar_claude.py [--shots <폴더>] [--real-mouse] [--mem]
    준비: CARGO_TARGET_DIR=target/r4-t4a cargo build --release -j 2 --workspace  (pcdeck.exe + pcdeck-hook.exe)
"""

import os
import pathlib
import re
import subprocess
import sys
import time

REPO = pathlib.Path(__file__).resolve().parents[2]
if str(REPO) not in sys.path:
    sys.path.insert(0, str(REPO))
from tests.r4 import bar_common as c  # noqa: E402

check = c.check
ARGS = sys.argv[1:]
SHOTS = pathlib.Path(ARGS[ARGS.index("--shots") + 1]) if "--shots" in ARGS else c.BASE / "shots"
CANARY = "CANARY-R4T4A-KEYFILE-7d3a"  # 가짜 값(실제 키 모양 아님)
# 이 기능의 화면 글자: 칩 "Claude 2 —"·"Claude ? —", 카드 "Claude 세션", 버튼 "연결 설정 열기", 창 클래스 이름
FEATURE_RE = re.compile(r"Claude [0-9?]+ —|Claude 세션|연결 설정 열기|pcdeck-claude")
TS_RE = re.compile(r"^(\d{4})-(\d\d)-(\d\d)T(\d\d):(\d\d):(\d\d)\.(\d{3})Z")


def ts_ms(line):
    m = TS_RE.match(line or "")
    if not m:
        return None
    import calendar
    y, mo, d, hh, mm, ss, ms = (int(v) for v in m.groups())
    return calendar.timegm((y, mo, d, hh, mm, ss)) * 1000 + ms


def bar_line(lines):
    return c.line_with(lines, "dump bar ")


def bar_info(app):
    """(막대 창 텍스트, 막대 사각형, 칩 범위(창 좌표) 또는 None, 막대 hwnd, dump 줄들)."""
    lines = app.dump()
    bl = bar_line(lines) or ""
    text = c.wintext_of(lines, "dump bar ")
    rect = c.rect_of(bl)
    m = re.search(r"claude_span=Some\(\((-?\d+), (-?\d+)\)\)", bl)
    span = (int(m.group(1)), int(m.group(2))) if m else None
    h = re.search(r"dump bar hwnd=0x([0-9a-f]+)", bl)
    return text, rect, span, int(h.group(1), 16) if h else 0, lines


def wait_bar_text(app, needle, timeout=12):
    deadline = time.time() + timeout
    text = None
    while time.time() < deadline:
        text, rect, span, hwnd, lines = bar_info(app)
        if text and needle in text:
            return text, rect, span, hwnd, lines
        time.sleep(0.5)
    return text, None, None, 0, []


def pixel_check(app, tag, rect, span, hwnd, tone, shot_name):
    """칩 범위 안 화면 픽셀: 기대 색이 4px 이상, 다른 두 칩 색은 0. 막대 자리를 다른 창이 덮으면(다른 시험 인스턴스 등) 판정 보류."""
    if not rect or not span:
        return check(False, f"{tag}: 칩 범위 읽음", (rect, span))
    l, t, r, b = rect
    cx, cy = l + (span[0] + span[1]) // 2, (t + b) // 2
    owner, opid = c.owner_at(cx, cy)
    w, h, px = c.grab(rect)
    c.save_bmp(SHOTS / f"{shot_name}.bmp", w, h, px)
    print(f"  스크린샷 {SHOTS / (shot_name + '.bmp')}", flush=True)
    if opid != app.pid:
        c.note(f"{tag}: 칩 자리의 맨 위 창이 이 pcdeck 이 아님(pid {opid}) - 픽셀 판정 보류")
        return None
    box = (span[0], 0, span[1], h)
    want = c.TONE_RGB[tone] if tone != "Flash" else c.FLASH_RGB
    n = c.count_color(w, h, px, box, want)
    others = {k: c.count_color(w, h, px, box, v) for k, v in c.TONE_RGB.items() if k != tone}
    print(f"  {tag}: 칩 범위 {span} 기대 색 {tone} {n}px, 다른 색 {others}", flush=True)
    ok = check(n >= 4, f"{tag}: 칩 점 색 = {tone} (화면 픽셀 {n}px)")
    check(all(v == 0 for v in others.values()), f"{tag}: 다른 칩 색 픽셀 0", others)
    return ok


def absent_checks(app, tag, reason):
    lines = app.run_lines()
    init = c.line_with(lines, "claude-ui init ")
    check(init is not None and "enabled=false" in init and f"reason={reason}" in init, f"{tag}: init 꺼짐 reason={reason}", init)
    check(c.line_with(lines, "claude-receiver not-started") is not None, f"{tag}: 수신기 시작 안 함")
    check(c.line_with(lines, "claude-receiver started") is None and c.line_with(lines, "claude-poll started") is None,
          f"{tag}: 수신기·세션 폴링 스레드 0")
    pipe_file = app.home / "run" / "hook.pipe"
    check(not pipe_file.exists() or pipe_file.stat().st_mtime < app.started_at - 0.5,
          f"{tag}: 이번 실행에서 run\\hook.pipe 를 쓰지 않음(파이프 공지 0)")
    text, rect, span, hwnd, lines = bar_info(app)
    check(text is not None and "Claude" not in text, f"{tag}: 막대 창 텍스트(접근성 이름)에 Claude 0", text)
    bl = bar_line(lines) or ""
    check("claude=None" in bl and "claude_span=None" in bl, f"{tag}: 막대 칩 조각 0", bl[-300:])
    check(c.line_with(lines, "dump claude-card none") is not None, f"{tag}: 카드 상태 없음")
    app.mark()
    app.cmd("claude card open", 1.2)
    check(app.wait("claude-card-open-skipped", 3) is not None, f"{tag}: 카드 열기 명령 -> 만들지 않음")
    app.cmd("claude chipclick", 0.8)
    check(app.wait("command-error claude chipclick", 3) is not None, f"{tag}: 칩 클릭 대상 없음")
    app.cmd("panel open", 1.2)
    app.cmd("panel pin", 1.0)  # 시험은 포인터를 움직이지 않는다 - 1.5초 자동 닫기 전에 고정
    wins = c.windows_of(app.pid)
    print(f"  창 목록 {[(cl, t[:40]) for _, cl, t, _ in wins]}", flush=True)
    check(not any(cl == "pcdeck-claude-card" for _, cl, _, _ in wins), f"{tag}: Claude 카드 창 0 (창 목록)")
    # 패널의 "가장 많이 쓰는 프로그램" 목록에는 가짜 공급원의 프로그램 이름 "Claude"(claude.exe)가 있다 - 그것은 이 기능의 요소가
    # 아니므로 칩·카드 글자 모양으로만 찾는다
    check(not any(FEATURE_RE.search(t) for _, _, t, _ in wins), f"{tag}: 창 제목에 Claude 칩·카드 글자 0",
          [t for _, _, t, _ in wins if FEATURE_RE.search(t)])
    check(any(cl == "pcdeck-panel" for _, cl, _, _ in wins), f"{tag}: 패널 열림(비교 대상)")
    out = c.BASE / f"uia-{tag}.txt"
    text, rc = c.uia_dump([app.pid], out)
    names = re.findall(r"\|name=(.*?)\|class=", text)
    found = re.search(r"toplevel_windows_found=(\d+)", text)
    print(f"  UIA 덤프 {out} rc={rc} 최상위={found.group(1) if found else '?'} 이름 {len(names)}개", flush=True)
    check(rc == 0 and found is not None and int(found.group(1)) >= 2, f"{tag}: UIA 덤프 성공(막대·패널 포함)", (rc, found and found.group(0)))
    check(not any(FEATURE_RE.search(n) for n in names), f"{tag}: UIA 트리에 Claude 칩·카드 요소 0", [n for n in names if FEATURE_RE.search(n)])
    check(any("pcdeck 패널" in n for n in names) and any("pcdeck 막대" in n for n in names), f"{tag}: UIA 양성 대조 - 막대·패널 이름은 보임")
    # 중계기를 불러도(수신기 없음) 종료 0·출력 0, 칩은 그대로 없음
    rc, nbytes = app.hook("SessionStart", "absent-s1", source="startup")
    check(rc == 0 and nbytes == 0, f"{tag}: 중계기 종료 코드 0·출력 0바이트(수신기 없음)", (rc, nbytes))
    time.sleep(1.0)
    text, *_ = bar_info(app)
    check(text is not None and "Claude" not in text, f"{tag}: 중계기 뒤에도 칩 없음", text)
    app.cmd("panel close", 0.8)


def phase_a():
    print("== A. F-04.1 부재", flush=True)
    # A1 --claude-home 없음. 환경 변수 CLAUDE_CONFIG_DIR 에 (가짜) 폴더가 있어도 시험 모드는 인자로만 받는다 -> 부재
    env_only = c.BASE / "claude-home-env-only"
    (env_only / "sessions").mkdir(parents=True)
    app = c.App(c.BASE / "home-a1", claude_home=None, extra_env={"CLAUDE_CONFIG_DIR": str(env_only)})
    try:
        app.start("A1")
        absent_checks(app, "A1", "test_mode_without_claude_home_arg")
        check(app.quit() == 0, "A1: 정상 종료")
    finally:
        app.ensure_stopped()
    # A2 가짜 홈 폴더 없음 -> 폴더를 만든 뒤 재시작하면 나타난다
    ch = c.BASE / "claude-home-a2"
    app = c.App(c.BASE / "home-a2", claude_home=ch)
    try:
        app.start("A2")
        absent_checks(app, "A2", "folder_missing")
        check(app.quit() == 0, "A2: 정상 종료")
        (ch / "sessions").mkdir(parents=True)
        app.start("A2-재시작(폴더 만듦)")
        init = c.line_with(app.run_lines(), "claude-ui init ")
        check(init is not None and "enabled=true" in init and "reason=present" in init, "A2: 폴더를 만든 뒤 재시작 -> 켜짐", init)
        text, *_ = wait_bar_text(app, "Claude 0")
        check(text is not None and "Claude 0 — 열린 세션 없음" in text, "A2: 칩이 나타남(Claude 0)", text)
        check((app.home / "run" / "hook.pipe").exists(), "A2: 수신기 시작(run\\hook.pipe)")
        check(app.quit() == 0, "A2: 정상 종료")
    finally:
        app.ensure_stopped()


def hook_ok(app, tag, event, sid, **kw):
    rc, nbytes = app.hook(event, sid, **kw)
    check(rc == 0 and nbytes == 0, f"{tag}: 중계기 {event} 종료 0·출력 0", (rc, nbytes))


def write_session_file(sessions, pid, sid, status, cwd, updated_ms):
    import json
    p = sessions / f"{pid}.json"
    tmp = sessions / f"{pid}.json.tmp-write"
    tmp.write_text(json.dumps({"pid": pid, "sessionId": sid, "cwd": cwd, "status": status, "statusUpdatedAt": updated_ms,
                               "name": "fake"}), encoding="utf-8")
    os.replace(tmp, p)


def phase_b_to_e(real_mouse, mem):
    print("== B~E. 칩 상태·카드·설정·DPI (가짜 Claude 홈)", flush=True)
    ch = c.BASE / "claude-home-b"
    sessions = ch / "sessions"
    sessions.mkdir(parents=True)
    # AC-21 모양 미끼: 허용 이름이 아닌 .key 파일(가짜 카나리) - 열리지 않아야 한다
    (sessions / "4242.key").write_text(CANARY, encoding="utf-8")
    app = c.App(c.BASE / "home-b", claude_home=ch)
    child = None
    pid = None
    try:
        app.start("B")
        pid = app.pid
        init = c.line_with(app.run_lines(), "claude-ui init ")
        check(init is not None and "enabled=true reason=present" in init, "B: init 켜짐", init)
        check(app.wait("claude-receiver started", 5) is not None or c.line_with(app.run_lines(), "claude-receiver started") is not None,
              "B: 수신기 시작")
        check(c.line_with(app.run_lines(), "claude-poll started=true") is not None, "B: 세션 폴링 시작")
        app.cmd("set capture_exclude=0", 1.2)  # 스크린샷·픽셀 판정용(시험 홈 설정만)

        # B0 세션 없음
        text, rect, span, hwnd, _ = wait_bar_text(app, "Claude 0")
        check(text is not None and "Claude 0 — 열린 세션 없음" in text, "B0: 칩 'Claude 0' + 접근성 '열린 세션 없음'", text)
        pixel_check(app, "B0", rect, span, hwnd, "Quiet", "b0-none")

        # B1 유휴
        hook_ok(app, "B1", "SessionStart", "s1", source="startup", cwd=r"C:\fake\work\proj-a")
        text, rect, span, hwnd, _ = wait_bar_text(app, "Claude 1 — 유휴 1")
        check(text is not None and "Claude 1 — 유휴 1" in text, "B1: SessionStart -> 'Claude 1 — 유휴 1'", text)
        pixel_check(app, "B1", rect, span, hwnd, "Quiet", "b1-idle")

        # B2 작업 중(파랑)
        hook_ok(app, "B2", "UserPromptSubmit", "s1", cwd=r"C:\fake\work\proj-a")
        text, rect, span, hwnd, _ = wait_bar_text(app, "작업 중 1")
        check(text is not None and "Claude 1 — 작업 중 1" in text, "B2: UserPromptSubmit -> '작업 중 1'", text)
        pixel_check(app, "B2", rect, span, hwnd, "Working", "b2-working")

        # B3 완료 + 3초 강조(F-04.8), 10초 뒤 유휴
        app.mark()
        hook_ok(app, "B3", "Stop", "s1", cwd=r"C:\fake\work\proj-a")
        on = app.wait("claude-chip-flash on", 6)
        check(on is not None, "B3: 작업 중 -> 완료 = 칩 강조 시작")
        text, rect, span, hwnd, _ = bar_info(app)
        if on and span:
            pixel_check(app, "B3 강조 중", rect, span, hwnd, "Flash", "b3-flash")
        off = app.wait("claude-chip-flash off", 6)
        check(off is not None, "B3: 강조 끝")
        if on and off:
            dt = ts_ms(off) - ts_ms(on)
            print(f"  강조 시간 {dt} ms", flush=True)
            check(2800 <= dt <= 3700, f"B3: 강조 약 3초 ({dt} ms)")
        text, rect, span, hwnd, _ = bar_info(app)
        check(text is not None and "Claude 1 — 완료 1" in text, "B3: '완료 1'", text)
        pixel_check(app, "B3 완료", rect, span, hwnd, "Quiet", "b3-done")
        text, *_ = wait_bar_text(app, "Claude 1 — 유휴 1", 16)
        check(text is not None and "Claude 1 — 유휴 1" in text, "B3: 10초 뒤 유휴(done->idle 틱)", text)

        # B4 입력 대기(주황) - 작업 중 -> 입력 대기도 강조
        hook_ok(app, "B4", "SessionStart", "s2", source="startup", cwd=r"C:\fake\work\proj-b")
        hook_ok(app, "B4", "UserPromptSubmit", "s2", cwd=r"C:\fake\work\proj-b")
        app.mark()
        hook_ok(app, "B4", "Notification", "s2", notification_type="permission_prompt", cwd=r"C:\fake\work\proj-b")
        check(app.wait("claude-chip-flash on", 6) is not None, "B4: 작업 중 -> 입력 대기 = 칩 강조")
        app.wait("claude-chip-flash off", 6)
        text, rect, span, hwnd, _ = wait_bar_text(app, "입력 대기 1")
        check(text is not None and "Claude 2 — 입력 대기 1, 유휴 1" in text, "B4: 'Claude 2 — 입력 대기 1, 유휴 1'", text)
        pixel_check(app, "B4", rect, span, hwnd, "Waiting", "b4-waiting")

        print("== C. 카드", flush=True)
        # C0 고정하지 않은 패널: 칩 클릭 -> 패널 + 카드, 포인터가 막대·패널·카드 밖이면 1.5초 뒤 패널과 함께 카드도 파괴(남지 않음)
        app.mark()
        app.cmd("claude chipclick", 1.0)
        check(app.wait("action ClaudeChip", 4) is not None, "C0: 칩 클릭 -> ClaudeChip 동작(막대 창 프로시저 칩 판정)")
        check(app.wait("panel-created reason=claude_chip", 4) is not None, "C0: 패널 열림")
        check(app.wait("claude-card-open reason=chip", 4) is not None, "C0: 카드 열림")
        gone = app.wait("claude-card-destroyed reason=panel_closed:pointer_left_1500ms", 6)
        if gone:
            check(True, "C0: 포인터가 밖이면 패널과 함께 카드도 닫힘(파괴)")
        else:
            c.note("C0: 1.5초 자동 닫기 미관측 - 사용자 포인터가 막대·패널 위에 있었을 수 있음")
            app.cmd("panel close", 0.8)
        # 이후는 패널을 고정해(시험이 포인터를 움직이지 않으므로) 카드를 본다
        app.cmd("panel open", 1.2)
        app.cmd("panel pin", 0.8)
        app.mark()
        app.cmd("claude chipclick", 1.5)
        check(app.wait("action ClaudeChip", 4) is not None, "C1: 칩 클릭(패널 열림 상태) -> ClaudeChip")
        check(app.wait("claude-card-open reason=chip", 4) is not None, "C1: 카드 열림")
        lines = app.dump()
        card = c.wintext_of(lines, "dump claude-card ")
        cl = c.line_with(lines, "dump claude-card ") or ""
        print("  카드 창 텍스트:", card, flush=True)
        check(c.line_with(lines, "dump panel hwnd") is not None, "C1: 패널도 열림")
        check(card is not None and "Claude 세션 2" in card and "상태는 추정입니다" in card, "C1: 제목·추정 표시", card)
        check(card is not None and "proj-b · 입력 대기 · 방금" in card and "proj-a · 유휴" in card, "C1: 세션 줄(폴더·상태·N분 전, 입력 대기 먼저)", card)
        check(card is not None and card.rstrip('"').endswith("닫기 · 연결 설정 열기"), "C1: 버튼은 [닫기] [연결 설정 열기] 둘뿐", card)
        exm = re.search(r"exstyle=0x([0-9a-f]+)", cl)
        ex = int(exm.group(1), 16) if exm else 0
        check(exm is not None and ex & 0x08000000 and ex & 0x8 and ex & 0x80 and not ex & 0x80000 and not ex & 0x20,
              "C1: 카드 창 = NOACTIVATE·TOPMOST·TOOLWINDOW, LAYERED·TRANSPARENT 없음", cl[:400])
        check("rgn_type=3" in cl or "rgn_type=2" in cl, "C1: 카드 둥근 영역(창 사각형 = 보이는 크기)", cl[:300])
        card_rect = c.rect_of(cl)
        if card_rect:
            w, h, px = c.grab(card_rect)
            c.save_bmp(SHOTS / "c1-card.bmp", w, h, px)
            print(f"  스크린샷 {SHOTS / 'c1-card.bmp'}", flush=True)
        # 두 출처가 다르면 두 값(F-04.7): 세션 파일 = 유휴, 그 뒤 훅 = 작업 중
        write_session_file(sessions, os.getpid(), "s3", "idle", r"C:\fake\work\proj-c", c.now_ms() - 2000)
        time.sleep(6.5)
        hook_ok(app, "C2", "UserPromptSubmit", "s3", cwd=r"C:\fake\work\proj-c")
        time.sleep(1.5)
        lines = app.dump()
        card = c.wintext_of(lines, "dump claude-card ")
        check(card is not None and "proj-c · 작업 중 · 방금 (훅 작업 중 / 세션 파일 유휴)" in card, "C2: 두 출처가 다르면 두 값", card)
        cd = c.line_with(lines, "dump claude poller") or c.line_with(lines, "dump claude enabled")
        m = re.search(r"last_unlisted=(\d+)", cd or "")
        check(m is not None and int(m.group(1)) >= 1, "C2: .key 는 목록에서 세기만(열지 않음)", cd)
        # 발표 모드 가림
        app.cmd("presentation toggle", 1.5)
        lines = app.dump()
        card = c.wintext_of(lines, "dump claude-card ")
        btext = c.wintext_of(lines, "dump bar ")
        check(card is not None and "●●●" in card and not any(p in card for p in ("proj-a", "proj-b", "proj-c")), "C3: 발표 모드 -> 카드 폴더 이름 가림", card)
        check(btext is not None and "Claude 3" in btext, "C3: 발표 모드에도 칩(숫자만)은 그대로", btext)
        app.cmd("presentation toggle", 1.5)
        card = c.wintext_of(app.dump(), "dump claude-card ")
        check(card is not None and "proj-a" in card, "C3: 발표 모드 끄면 다시 보임", card)
        # [닫기] -> 파괴 + 그 자리 클릭이 아래로
        lines = app.dump()
        cl = c.line_with(lines, "dump claude-card ") or ""
        card_rect = c.rect_of(cl)
        hm = re.search(r"hwnd_dec=(\d+)", cl)
        card_hwnd = int(hm.group(1)) if hm else 0
        pts = []
        if card_rect:
            l, t, r_, b = card_rect
            pts = [(l + (r_ - l) * i // 4, t + (b - t) * j // 4) for i in (1, 2, 3) for j in (1, 2, 3)]
            before = [c.owner_at(x, y) for x, y in pts]
            check(all(o[0] == card_hwnd for o in before), "C4: 양성 대조 - 카드가 있을 때 9지점 = 카드 창", before)
        app.mark()
        app.cmd("click claude 닫기", 1.0)
        check(app.wait("claude-card-destroyed reason=button", 4) is not None, "C4: [닫기] -> 카드 파괴")
        check(card_hwnd != 0 and not c.user32.IsWindow(card_hwnd), "C4: 닫은 카드 창 IsWindow=false(숨긴 채 남지 않음)")
        if pts:
            after = [c.owner_at(x, y) for x, y in pts]
            check(all(o[0] != card_hwnd and o[1] != pid for o in after), "C4: 카드 자리 9지점이 pcdeck 창 아님 -> 클릭은 아래로", after)
        check(c.line_with(app.dump(), "dump panel hwnd") is not None, "C4: [닫기] 는 카드만 닫음(패널 유지)")
        # 칩 밖 클릭 = 패널 토글(카드 아님)
        text, rect, span, bar_hwnd, _ = bar_info(app)
        if rect and span:
            x_out = max(5, span[0] - 60) if span[0] > 80 else span[1] + 40
            app.mark()
            c.user32.PostMessageW.argtypes = [c.wt.HWND, c.wt.UINT, c.wt.WPARAM, c.wt.LPARAM]
            c.user32.PostMessageW(bar_hwnd, 0x0201, 0, ((rect[3] - rect[1]) // 2 << 16) | x_out)
            time.sleep(1.0)
            check(app.wait("action TogglePanel", 3) is not None, "C5: 칩 밖 막대 클릭 = 패널 토글", app.lines()[-5:])
            check(c.line_with(app.lines(), "action ClaudeChip") is None, "C5: 칩 밖 클릭은 카드를 열지 않음")
        # 칩 다시 클릭 -> 카드, 한 번 더 -> 패널·카드 닫힘
        app.cmd("panel close", 0.8)
        app.cmd("panel open", 1.2)
        app.cmd("panel pin", 0.8)
        app.mark()
        app.cmd("claude chipclick", 1.5)
        check(app.wait("claude-card-open reason=chip", 4) is not None, "C6: 칩 클릭 -> 카드")
        app.mark()
        app.cmd("claude chipclick", 1.5)
        check(app.wait("claude-card-destroyed reason=panel_closed:claude_chip", 4) is not None, "C6: 카드가 열려 있을 때 칩 클릭 -> 패널과 함께 닫힘")
        check(c.line_with(app.dump(), "dump panel none") is not None, "C6: 패널도 닫힘")
        # [연결 설정 열기]
        app.cmd("panel open", 1.2)
        app.cmd("panel pin", 0.8)
        app.cmd("claude chipclick", 1.5)
        app.mark()
        app.cmd("click claude 연결 설정 열기", 1.5)
        check(app.wait("dashboard-open-requested tab=settings", 6) is not None, "C7: [연결 설정 열기] -> 대시보드 설정 탭")
        check(app.wait("claude-card-destroyed reason=open_settings", 3) is not None or c.line_with(app.lines(), "claude-card-destroyed") is not None,
              "C7: 카드 닫힘")
        time.sleep(2.0)
        app.cmd("dashboard close", 1.5)

        print("== B5~B7. 알 수 없음·'Claude ?'·pid 소멸(F-04.10)", flush=True)
        child = subprocess.Popen([sys.executable, "-I", "-c", "import time; time.sleep(30)"], stdin=subprocess.DEVNULL,
                                 stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL)
        write_session_file(sessions, child.pid, "s4", "thinking-new", r"C:\fake\work\proj-d", c.now_ms())
        text, *_ = wait_bar_text(app, "알 수 없음 1", 12)
        check(text is not None and "알 수 없음 1" in text, "B5: 모르는 status -> 알 수 없음", text)
        for sid in ("s1", "s2", "s3"):
            hook_ok(app, "B6", "SessionEnd", sid, reason="other")
        text, rect, span, hwnd, _ = wait_bar_text(app, "Claude ?", 12)
        check(text is not None and "Claude ? — 알 수 없음 1" in text, "B6: 남은 세션이 모두 알 수 없음 -> 'Claude ?'", text)
        pixel_check(app, "B6", rect, span, hwnd, "Quiet", "b6-unknown")
        print("  시험 자식 프로세스가 스스로 끝나기를 기다림(강제 종료 없음)", flush=True)
        child.wait(40)
        text, *_ = wait_bar_text(app, "Claude 0", 15)
        check(text is not None and "Claude 0 — 열린 세션 없음" in text, "B7: 세션 파일 pid 소멸 -> 종료(F-04.10) -> 'Claude 0'", text)

        print("== D. 설정", flush=True)
        app.mark()
        app.cmd("set claude_session_poll_sec=2", 1.5)
        check(app.wait("claude-settings changed", 3) is not None, "D1: 폴링 주기 변경 반영 기록")
        check(app.wait("claude-settings-ack n=1", 3) is not None or c.line_with(app.lines(), "claude-settings-ack n=") is not None, "D1: ack(IF-08)")
        app.mark()
        app.cmd("set claude_chip_enabled=0", 1.5)
        l = app.wait("claude-settings changed chip_enabled=false", 3)
        # events.log 한 줄은 영어(claude_ui/mod.rs:204 — "applies at the next start"). 예전 한국어 글자와 둘 다 받는다(R13 게이트).
        check(l is not None and ("applies at the next start" in l or "다음 시작에 반영" in l), "D2: 칩 끄기 = 다음 시작에 반영", l)
        check(c.line_with(app.lines(), "claude-settings-ack key=claude_chip_enabled") is None, "D2: 실행 중에는 칩 끄기를 ack 하지 않음(적용 대기)")
        text, *_ = bar_info(app)
        check(text is not None and "Claude 0" in text, "D2: 이번 실행에서는 칩 유지", text)

        print("== E. DPI 100/125/150/200", flush=True)
        for dpi in (96, 120, 144, 192):
            app.mark()
            app.cmd(f"dpi {dpi}", 1.6)
            v = app.wait(f"bar-verify stage=layout:dpi_changed dpi={dpi}", 5)
            s = app.wait("self-check reason=after_layout", 5)
            print(f"  dpi {dpi}: {(v or '')[(v or '').find('text_w='):][:60]} ... {(v or '')[(v or '').find('worst_claude_w='):][:170]}", flush=True)
            check(v is not None and "worst_claude_fits=true" in v and "worst_claude_core_kept=true" in v, f"E dpi {dpi}: 최악 폭(Claude 12 포함) 넘침 0·메모리·모드 온전", v)
            check(v is not None and "text_fits=true" in v and "claude_chip=true" in v and "rect_ok=true" in v and "region_ok=true" in v,
                  f"E dpi {dpi}: 지금 글자 들어감·칩 있음·창/영역 일치", v)
            check(s is not None and "verdict=Pass" in s, f"E dpi {dpi}: 자기 검사 Pass", s)
            text, rect, span, hwnd, _ = bar_info(app)
            check(rect is not None and span is not None and 0 < span[0] < span[1] <= rect[2] - rect[0], f"E dpi {dpi}: 칩 범위가 막대 안", (rect, span))
            if rect and span:
                w, h, px = c.grab(rect)
                c.save_bmp(SHOTS / f"e-dpi{dpi}.bmp", w, h, px)
        app.cmd("display", 1.6)

        if real_mouse:
            from tests.r4 import bar_mouse
            bar_mouse.run(app)
        else:
            c.note("실제 마우스(F) 미실행 - --real-mouse 없음")

        if mem:
            print("== G. 상주 메모리 (대시보드 닫은 상태, 60초)", flush=True)
            env = dict(os.environ, PCDECK_HOME=str(app.home))
            out = subprocess.run([sys.executable, "-I", "-X", "utf8", str(REPO / "tests" / "harness" / "memmeter.py"),
                                  "--pid", str(pid), "--label", "r4-t4a", "--idle-seconds", "60", "--interval", "5",
                                  "--dashboard", "none", "--wait-start", "0"], env=env, capture_output=True)
            txt = out.stdout.decode("utf-8", errors="replace")
            print(txt[-1500:], flush=True)
            check(out.returncode == 0, f"G: memmeter 종료 코드 {out.returncode}")

        print("== H. 정상 종료", flush=True)
        code = app.quit()
        check(code == 0, "H: quit -> 종료 코드 0", code)
        lines = app.run_lines()
        check(c.line_with(lines, "claude-poll stopped") is not None, "H: 세션 폴링 스레드 멈춤")
        check(c.line_with(lines, "claude-receiver stopped") is not None, "H: 수신기 멈춤")
        # 칩 끄기가 다음 시작에 반영 -> 부재, 다시 켜면 나타남
        app.start("D3 재시작(칩 꺼짐)")
        absent_checks(app, "D3", "chip_disabled_setting")
        check(c.line_with(app.run_lines(), "claude-settings-ack key=claude_chip_enabled effective=0 outcome=Ok(Applied)") is not None,
              "D3: 재시작 뒤 칩 끄기 ack(실제 값 0)")
        app.cmd("set claude_chip_enabled=1", 1.2)
        check(app.quit() == 0, "D3: 정상 종료")
        app.start("D4 재시작(칩 켬)")
        text, *_ = wait_bar_text(app, "Claude ")
        check(text is not None and "Claude 0" in text, "D4: 다시 켜고 재시작 -> 칩 나타남", text)
        check(app.quit() == 0, "D4: 정상 종료")
    finally:
        app.ensure_stopped()
        if child and child.poll() is None:
            child.wait(40)
    if pid is not None:
        time.sleep(1.0)
        check(not c.pid_alive(pid), f"H: 띄운 pcdeck(pid {pid}) 남은 것 0")
    leaks = []
    for f in (app.home / "events.log", app.home / "pcdeck.db", app.home / "clicks.log"):
        if f.exists() and CANARY.encode("utf-8") in f.read_bytes():
            leaks.append(f.name)
    for f in app.home.glob("pcdeck.db-*"):
        if CANARY.encode("utf-8") in f.read_bytes():
            leaks.append(f.name)
    check(not leaks, "H: .key 카나리가 events.log·DB 에 0", leaks)


def main():
    for p, what in ((c.EXE, "pcdeck.exe"), (c.HOOK_EXE, "pcdeck-hook.exe")):
        if not check(p.exists(), f"실행 파일 있음 {what} {p}"):
            return 1
    c.common.hygiene.own_container(c.BASE)  # R-018: 증거(캡처·UIA 덤프)가 남지 않았으면 끝에 이 폴더를 치운다
    c.BASE.mkdir(parents=True, exist_ok=True)
    if c.common.under_temp(SHOTS) and not SHOTS.exists():
        c.common.hygiene.own_container(SHOTS)  # 빈 캡처 폴더만 남지 않게(캡처가 있으면 그대로 둔다)
    SHOTS.mkdir(parents=True, exist_ok=True)
    print(f"base {c.BASE}\nshots {SHOTS}", flush=True)
    if "--only-b" not in ARGS:
        phase_a()
    phase_b_to_e("--real-mouse" in ARGS, "--mem" in ARGS)
    for n in c.NOTES:
        print("NOTE " + n)
    return c.finish("R4-T4a bar_claude")


if __name__ == "__main__":
    sys.exit(main())
