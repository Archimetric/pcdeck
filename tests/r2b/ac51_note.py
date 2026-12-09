"""R2b AC-51 실앱 검증 - 메모 카나리가 `widget_notes` 에만 있고 로그·IPC 응답·대시보드에는 0건, 안내 문구, 발표 모드 가림 (F-10.2).

흐름 (시험 홈 = 새 %TEMP% 폴더, --fake-data=normal):
  A. 패널 열기 -> 안내 문구 원문·"저장된 메모 없음"·입력 칸(EDIT) 확인
  B. 입력 칸에 카나리 문장(한글+영문 무작위)을 WM_CHAR 로 게시(명령 파일·로그를 거치지 않음) -> 패널 [저장](시험 제어 click)
     -> note-saved, 입력 칸 비워짐, 최근 메모 = 그 메모(덤프에서는 본문 대신 가림 표시)
  C. 두 번째 카나리 + Enter(WM_KEYDOWN VK_RETURN) -> 저장(origin=enter)
  D. 시험 제어 `widget req widgets.notes.save`(본문 = 표지 문자열) -> 명령 기록에 원문 없음, 응답은 개수만
  E. 발표 모드 켜기 -> 패널 "최근 메모: ●●●", 입력 칸 가림 문자 ●, 끄면 되돌아옴 (AC-54 의 메모 부분)
  F. IPC 개요/상태 응답: 대시보드를 열어 overview.get·diagnostics.capabilities·config.get 원문 + 화면 DOM 에 카나리 0,
     대시보드에서 widgets.notes.list·summary.preview = UNSUPPORTED_TYPE(메모를 읽을 길·요약 내보내기 경로 없음)
  G. 패널 닫기 -> 패널·입력 칸 창 파괴, 패널 자리 9지점이 pcdeck 창이 아님(클릭 통과 - 오버레이 플레이북)
  H. quit -> 시험 홈의 DB 밖 모든 파일(events.log·clicks.log·webview2 폴더 …)에서 카나리 0건(UTF-8·UTF-16),
     DB 는 widget_notes 에만 1건씩
  (선택) --real-mouse: 실제 마우스로 입력 칸을 눌러 패널이 전경이 되는지, SendInput 유니코드 타자 + Enter 로 저장되는지.
         --ime 를 함께 주면 한/영 키(VK_HANGUL)로 한글 IME 를 켜고 2벌식 'dkssudgktpdy' -> "안녕하세요" 가 조합되어 저장되는지.
         실제 커서가 움직인다 - 사용자가 PC 를 쓰지 않을 때만.

사용 (저장소 루트에서): python -I -X utf8 tests/r2b/ac51_note.py [--exe <pcdeck.exe>] [--real-mouse [--ime]]
"""

import ctypes
import json
import pathlib
import re
import secrets
import sys
import time
from ctypes import wintypes as wt

REPO = pathlib.Path(__file__).resolve().parents[2]
if str(REPO) not in sys.path:
    sys.path.insert(0, str(REPO))
from tests.r2 import common  # noqa: E402
from tests.r2b import r2b_app as h  # noqa: E402

HOME = common.TEMP / f"pcdeck-r2b-ac51-home-{common.stamp()}"
WARNING = "비밀번호나 키는 적지 마세요 — 메모는 암호화되지 않습니다"
REDACTED = "(메모 본문 — 기록 안 함)"
CANARY = f"카나리 메모 {secrets.token_hex(6)} 장보기"
CANARY2 = f"둘째카나리-{secrets.token_hex(6)}"
MARKER = f"CMDMARK{secrets.token_hex(5)}"
WM_KEYDOWN = 0x0100
VK_RETURN = 0x0D
EDIT_RE = re.compile(r"dump note-edit hwnd=0x[0-9a-f]+ hwnd_dec=(\d+) rect=\((-?\d+),(-?\d+)\)-\((-?\d+),(-?\d+)\)")
PANEL_RE = re.compile(r"dump panel hwnd=0x([0-9a-f]+) rect=\((-?\d+),(-?\d+)\)-\((-?\d+),(-?\d+)\)")


def edit_info(lines):
    l = h.line_with(lines, "dump note-edit hwnd=")
    m = EDIT_RE.search(l or "")
    if not m:
        return None, None, l
    return int(m.group(1)), tuple(int(x) for x in m.groups()[1:]), l


def panel_info(lines):
    m = PANEL_RE.search(h.line_with(lines, "dump panel hwnd=") or "")
    return (int(m.group(1), 16), tuple(int(x) for x in m.groups()[1:])) if m else (0, None)


def dash_eval(app, js, timeout=15):
    app.mark()
    app.cmd("dashboard eval " + js, 0.2)
    ln = app.wait("dashboard-eval", timeout)
    if ln is None:
        return None
    raw = ln.split("result=", 1)[1] if "result=" in ln else ""
    raw = raw.rsplit(" ok=", 1)[0]
    try:
        v = json.loads(raw)
        return json.loads(v) if isinstance(v, str) and v and v[0] in "{[" else v
    except ValueError:
        return raw


def bridge_call(app, cmd, args=None):
    """대시보드 페이지의 PC.bridge.call 결과(원문 JSON 문자열)를 돌려준다."""
    key = "__r2b%d" % time.time_ns()
    a = "null" if args is None else json.dumps(args, ensure_ascii=True)
    dash_eval(app, "window.%s=null;PC.bridge.call(%s,%s,15000).then(function(v){window.%s=JSON.stringify({ok:v})},"
                   "function(e){window.%s=JSON.stringify({err:e})});1" % (key, json.dumps(cmd), a, key, key))
    deadline = time.time() + 20
    while time.time() < deadline:
        v = dash_eval(app, "window." + key)
        if v not in (None, "null", ""):
            return v if isinstance(v, str) else json.dumps(v, ensure_ascii=False)
        time.sleep(0.5)
    return None


def scan_files(root, needles):
    """DB(pcdeck.db*) 밖의 모든 파일에서 needle 을 UTF-8·UTF-16LE 로 찾는다. 반환 [(파일, needle)]."""
    hits = []
    pats = [(n, n.encode("utf-8")) for n in needles] + [(n, n.encode("utf-16-le")) for n in needles]
    files = 0
    for p in pathlib.Path(root).rglob("*"):
        if not p.is_file() or p.name.startswith("pcdeck.db"):
            continue
        files += 1
        try:
            data = p.read_bytes()
        except OSError:
            continue
        for n, b in pats:
            if b in data:
                hits.append((str(p), n))
    return hits, files


def db_check(app, needle):
    """(widget_notes 일치 행 수, 다른 테이블·칸에서 찾은 곳)."""
    con = app.db()
    try:
        n = con.execute("SELECT count(*) FROM widget_notes WHERE body = ?", (needle,)).fetchone()[0]
        other = []
        tables = [r[0] for r in con.execute("SELECT name FROM sqlite_master WHERE type='table' AND name NOT LIKE 'sqlite_%' AND name <> 'widget_notes'")]
        for t in tables:
            cols = [r[1] for r in con.execute(f"PRAGMA table_info('{t}')")]
            for c in cols:
                k = con.execute(f'SELECT count(*) FROM "{t}" WHERE CAST("{c}" AS TEXT) LIKE \'%\' || ? || \'%\'', (needle,)).fetchone()[0]
                if k:
                    other.append(f"{t}.{c}")
        return n, other
    finally:
        con.close()


# ---------------- 실제 마우스·키보드 (--real-mouse) ----------------

class MOUSEINPUT(ctypes.Structure):
    _fields_ = [("dx", wt.LONG), ("dy", wt.LONG), ("mouseData", wt.DWORD), ("dwFlags", wt.DWORD), ("time", wt.DWORD),
                ("dwExtraInfo", ctypes.c_size_t)]


class KEYBDINPUT(ctypes.Structure):
    _fields_ = [("wVk", wt.WORD), ("wScan", wt.WORD), ("dwFlags", wt.DWORD), ("time", wt.DWORD), ("dwExtraInfo", ctypes.c_size_t)]


class _U(ctypes.Union):
    _fields_ = [("mi", MOUSEINPUT), ("ki", KEYBDINPUT), ("pad", ctypes.c_byte * 32)]


class INPUT(ctypes.Structure):
    _fields_ = [("type", wt.DWORD), ("u", _U)]


user32 = h.user32
user32.SendInput.argtypes = [wt.UINT, ctypes.POINTER(INPUT), ctypes.c_int]
user32.SendInput.restype = wt.UINT
user32.SetCursorPos.argtypes = [ctypes.c_int, ctypes.c_int]
user32.GetForegroundWindow.restype = wt.HWND
KEYEVENTF_KEYUP, KEYEVENTF_UNICODE = 0x0002, 0x0004
MOUSEEVENTF_LEFTDOWN, MOUSEEVENTF_LEFTUP = 0x0002, 0x0004
VK_HANGUL = 0x15


def send(inputs):
    arr = (INPUT * len(inputs))(*inputs)
    return user32.SendInput(len(inputs), arr, ctypes.sizeof(INPUT))


def click_at(x, y):
    user32.SetCursorPos(x, y)
    time.sleep(0.15)
    send([INPUT(0, _U(mi=MOUSEINPUT(0, 0, 0, MOUSEEVENTF_LEFTDOWN, 0, 0))), INPUT(0, _U(mi=MOUSEINPUT(0, 0, 0, MOUSEEVENTF_LEFTUP, 0, 0)))])


def key(vk, up=False):
    return INPUT(1, _U(ki=KEYBDINPUT(vk, 0, KEYEVENTF_KEYUP if up else 0, 0, 0)))


def type_unicode(text):
    for cu in [int.from_bytes(text.encode("utf-16-le")[i:i + 2], "little") for i in range(0, len(text.encode("utf-16-le")), 2)]:
        send([INPUT(1, _U(ki=KEYBDINPUT(0, cu, KEYEVENTF_UNICODE, 0, 0))), INPUT(1, _U(ki=KEYBDINPUT(0, cu, KEYEVENTF_UNICODE | KEYEVENTF_KEYUP, 0, 0)))])
        time.sleep(0.01)


def type_keys(ascii_keys):
    for ch in ascii_keys:
        vk = ord(ch.upper())
        send([key(vk), key(vk, True)])
        time.sleep(0.03)


def real_mouse_flow(app):
    print("== R. 실제 마우스·키보드 (--real-mouse)", flush=True)
    app.cmd("panel open", 0.3)
    app.cmd("panel pin", 0.8)  # 포인터가 패널 밖이라 1.5초 뒤 닫히지 않게(사람은 패널 위에서 타자)
    lines = app.dump()
    edit, rect, raw = edit_info(lines)
    if not h.check(edit is not None, "R: 입력 칸 있음", raw):
        return None, None
    x, y = (rect[0] + rect[2]) // 2, (rect[1] + rect[3]) // 2
    app.mark()
    click_at(x, y)
    line = app.wait("note-focus", 5)
    focused = line is not None and "panel_is_foreground=true" in line
    h.check(focused, "R: 입력 칸 클릭 -> 패널이 전경 + 입력 초점", line)
    if not focused or user32.GetForegroundWindow() != panel_info(app.dump())[0]:
        # 안전: 패널이 전경이 아니면 타자·Enter 가 사용자의 다른 창(터미널 등)으로 간다 — 보내지 않고 끝낸다
        h.check(False, "R: 패널이 전경이 아니라 실제 타자를 보내지 않음(안전 중단)")
        app.cmd("panel close", 1.0)
        return None, 0
    real = f"실제타자{secrets.token_hex(4)}"
    type_unicode(real)
    time.sleep(0.3)
    send([key(VK_RETURN), key(VK_RETURN, True)])
    line = app.wait("note-saved", 5)
    h.check(line is not None and "origin=enter" in line, "R: 실제 키보드 Enter -> 저장", line)
    ime_text = None
    if "--ime" in h.ARGS:
        click_at(x, y)
        time.sleep(0.3)
        if user32.GetForegroundWindow() != panel_info(app.dump())[0]:
            h.check(False, "R: IME 단계 - 패널이 전경이 아니라 타자를 보내지 않음(안전 중단)")
            app.cmd("panel close", 1.0)
            return real, None
        send([key(VK_HANGUL), key(VK_HANGUL, True)])  # 한/영 -> 한글
        time.sleep(0.3)
        type_keys("dkssudgktpdy")  # 2벌식 "안녕하세요"
        send([key(VK_HANGUL), key(VK_HANGUL, True)])  # 되돌림
        time.sleep(0.3)
        app.mark()
        send([key(VK_RETURN), key(VK_RETURN, True)])
        line = app.wait("note-saved", 5)
        h.check(line is not None, "R: IME 조합 뒤 Enter -> 저장", line)
        ime_text = "안녕하세요"
    app.cmd("panel close", 1.0)
    return real, ime_text


def main():
    if not h.check(h.EXE.exists(), f"실행 파일 있음 {h.EXE}"):
        return 1
    app = h.App(HOME, ["--fake-data=normal"])
    pid = None
    real_text = None
    ime_text = None
    try:
        app.start("A")
        pid = app.proc.pid
        print("== A. 패널 위젯 칸: 안내 문구·빈 메모·입력 칸", flush=True)
        app.cmd("panel open", 0.3)
        app.cmd("panel pin", 0.8)  # 포인터가 패널 밖이라 1.5초 뒤 닫히지 않게(사람은 패널 위에서 타자)
        lines = app.dump()
        ptext = h.wintext_of(lines, "dump panel hwnd=")
        print("  패널:", (ptext or "")[-260:], flush=True)
        h.check(ptext is not None and WARNING in ptext, "A: 입력창 아래 안내 문구(F-10.2 원문)가 보인다", ptext)
        h.check(ptext is not None and "저장된 메모 없음" in ptext, "A: 저장된 메모 없음")
        edit, erect, raw = edit_info(lines)
        h.check(edit is not None and "class=Edit" in (raw or ""), "A: 입력 칸 = 시스템 EDIT 자식 창", raw)
        h.check("panel_is_foreground=false" in (raw or ""), "A: 패널을 열어도 전경을 뺏지 않는다(입력 칸을 누르기 전)", raw)
        h.check("password_char=0x0 " in (raw or ""), "A: 발표 모드 꺼짐 -> 가림 문자 없음", raw)

        print("== B. 카나리 입력 -> [저장]", flush=True)
        h.check(h.post_text(edit, CANARY), "B: 입력 칸에 WM_CHAR 게시")
        time.sleep(0.5)
        _, _, raw = edit_info(app.dump())
        h.check(f"text_chars={len(CANARY)} " in (raw or ""), f"B: 입력 칸 글자 수 {len(CANARY)} (한글 포함)", raw)
        app.mark()
        app.cmd("click panel 저장", 1.0)
        line = app.wait("note-saved", 5)
        h.check(line is not None and f"chars={len(CANARY)}" in line and "origin=panel_button" in line, "B: [저장] -> note-saved", line)
        lines = app.dump()
        _, _, raw = edit_info(lines)
        h.check("text_chars=0 " in (raw or ""), "B: 저장 뒤 입력 칸 비움", raw)
        ptext = h.wintext_of(lines, "dump panel hwnd=") or ""
        h.check(f"최근 메모: {REDACTED}" in ptext, "B: 패널 최근 메모 = 그 메모(덤프에는 본문 대신 가림 표시)", ptext[-200:])
        h.check("저장했습니다" in ptext, "B: 저장 결과 한 마디")

        print("== C. 두 번째 카나리 + Enter", flush=True)
        h.post_text(edit, CANARY2)
        time.sleep(0.3)
        app.mark()
        user32.PostMessageW(edit, WM_KEYDOWN, VK_RETURN, 1)
        line = app.wait("note-saved", 5)
        h.check(line is not None and "origin=enter" in line, "C: Enter -> 저장", line)
        h.check(app.wait("note-save-rejected", 1) is None, "C: 거부 없음")

        print("== D. 시험 제어 widgets.notes.save / list (명령 기록에 원문 없음)", flush=True)
        r = app.wreq(61, "widgets.notes.save", {"body": MARKER})
        h.check(r is not None and "ok saved id=3" in r and MARKER not in r, "D: 저장 응답 = id·글자 수만", r)
        r = app.wreq(62, "widgets.notes.list", {"limit": 10})
        h.check(r is not None and "ok notes=3" in r, "D: 목록 응답 = 개수만 기록", r)
        r = app.wreq(63, "widgets.notes.save", {"body": "   "})
        h.check(r is not None and "error=INVALID_REQUEST" in r, "D: 빈 메모 거부", r)
        # 패널 최근 메모를 MARKER 로 두면 아래 가림 시험이 MARKER 로 본다 -> 카나리를 다시 최근으로
        h.post_text(edit, CANARY)
        app.cmd("click panel 저장", 1.0)

        print("== E. 발표 모드 가림 (F-01.15)", flush=True)
        app.cmd("set presentation_mode=on", 1.5)
        lines = app.dump()
        ptext = h.wintext_of(lines, "dump panel hwnd=") or ""
        _, _, raw = edit_info(lines)
        print("  패널(발표):", ptext[-160:], flush=True)
        h.check("최근 메모: ●●●" in ptext and REDACTED not in ptext, "E: 패널 최근 메모 = ●●● (창 텍스트에 본문 없음)", ptext[-200:])
        h.check("password_char=0x25cf" in (raw or ""), "E: 입력 칸 가림 문자 ●", raw)
        app.cmd("set presentation_mode=off", 1.5)
        lines = app.dump()
        _, _, raw = edit_info(lines)
        h.check("password_char=0x0 " in (raw or ""), "E: 끄면 가림 해제", raw)
        h.check(f"최근 메모: {REDACTED}" in (h.wintext_of(lines, "dump panel hwnd=") or ""), "E: 끄면 다시 보인다")

        print("== F. IPC 개요/상태 응답·대시보드 화면에 카나리 0", flush=True)
        app.cmd("panel close", 0.8)
        app.mark()
        app.cmd("dashboard open home", 1.0)
        h.check(app.wait("dashboard-page-loaded", 30) is not None, "F: 대시보드 열림(dashboard-page-loaded)")
        time.sleep(2.5)
        replies = {}
        for cmd, args in [("overview.get", None), ("diagnostics.capabilities", None), ("config.get", None), ("processes.top", {"n": 10})]:
            replies[cmd] = bridge_call(app, cmd, args)
            print(f"  {cmd}: {(replies[cmd] or '')[:140]}", flush=True)
            h.check(replies[cmd] is not None and '"ok"' in replies[cmd], f"F: {cmd} 응답 받음", replies[cmd])
            h.check(not any(c in (replies[cmd] or "") for c in (CANARY, CANARY2, MARKER)), f"F: {cmd} 응답 원문에 카나리 0")
            h.check("note" not in (replies[cmd] or "").lower() or cmd == "config.get", f"F: {cmd} 응답에 메모 칸·개수 없음", replies[cmd])
        r = bridge_call(app, "widgets.notes.list", None)
        print(f"  widgets.notes.list: {r}", flush=True)
        h.check(r is not None and "UNSUPPORTED_TYPE" in r, "F: 대시보드에서 widgets.notes.list = UNSUPPORTED_TYPE", r)
        # R13 게이트(2026-12-08): 요약 내보내기(F-17, R6 S2)가 생겨 summary.preview 는 더는 UNSUPPORTED_TYPE 이 아니다 — 예전 단언(R2b 시점, "이 빌드에 없음")은
        # 낡았다. AC-51 의 본뜻("메모 본문이 대시보드로 나가는 길 없음")대로, 요약 미리보기 응답에 카나리·메모 칸이 없음을 본다.
        r = bridge_call(app, "summary.preview", None)
        print(f"  summary.preview: {(r or '')[:140]}", flush=True)
        h.check(r is not None and '"ok"' in r, "F: summary.preview 응답 받음(R6 S2 — 요약 내보내기 있음)", r)
        h.check(not any(c in (r or "") for c in (CANARY, CANARY2, MARKER)), "F: summary.preview 응답 원문에 카나리 0")
        h.check('"note' not in (r or "").lower() and "memo" not in (r or "").lower(), "F: summary.preview 응답에 메모 칸 없음", (r or "")[:300])
        dom = dash_eval(app, "JSON.stringify(document.body.textContent)")
        h.check(isinstance(dom, str) and len(dom) > 20 and not any(c in dom for c in (CANARY, CANARY2, MARKER)), "F: 대시보드 홈 DOM 에 카나리 0", str(dom)[:200])
        h.note("요약 내보내기 파일 검사는 tests/r6/s2_summary.py 가 맡는다(카나리 0 · 허용 목록 44개 필드)")
        app.cmd("dashboard close", 1.5)

        if "--real-mouse" in h.ARGS:
            real_text, ime_text = real_mouse_flow(app)
        else:
            h.note("실제 마우스·키보드(--real-mouse)는 돌리지 않음 - 사용자가 PC 를 쓰는 중일 수 있음. 한글 IME 조합 확인은 --real-mouse --ime")

        print("== G. 패널 닫은 뒤 클릭 통과 (오버레이 플레이북)", flush=True)
        app.cmd("panel open", 0.3)
        app.cmd("panel pin", 0.8)  # 포인터가 패널 밖이라 1.5초 뒤 닫히지 않게(사람은 패널 위에서 타자)
        lines = app.dump()
        panel_hwnd, prect = panel_info(lines)
        edit, _, _ = edit_info(lines)
        h.check(prect is not None and edit is not None, "G: 패널·입력 칸 사각형 읽음", prect)
        if prect:
            l, t, r_, b = prect
            pts = [(l + (r_ - l) * i // 4, t + (b - t) * j // 4) for i in (1, 2, 3) for j in (1, 2, 3)]
            before = [h.owner_at(x, y) for x, y in pts]
            mine = sum(1 for o in before if o[1] == pid)
            # 다른 앱의 항상-위 창이 패널 일부를 덮을 수 있다(사용자 화면 그대로 시험) — 하나 이상이면 판정기가 패널을 본다
            h.check(mine >= 1, f"G: 양성 대조 - 패널이 있을 때 그 자리 {mine}/9 지점이 pcdeck 창", before)
            if mine < len(pts):
                others = sorted({o[1] for o in before if o[1] != pid})
                h.note(f"G: 패널 자리 {len(pts) - mine}/9 지점은 다른 앱의 항상-위 창(pid {others})이 덮고 있었음 - 닫은 뒤 판정은 9지점 모두")
            app.cmd("panel close", 1.0)
            h.check(not user32.IsWindow(panel_hwnd) and not user32.IsWindow(edit), "G: 닫은 패널·입력 칸 창은 파괴됨(IsWindow=false)")
            after = [h.owner_at(x, y) for x, y in pts]
            h.check(all(o[1] != pid for o in after), "G: 패널 자리 9지점 모두 pcdeck 창이 아님 -> 클릭은 아래 창으로", after)
        lines = app.dump()
        h.check(h.line_with(lines, "dump note-edit none") is not None, "G: 입력 칸 기억도 지움")

        print("== H. 종료 후 시험 홈 전체 검색", flush=True)
        h.check(app.quit() == 0, "H: quit -> 종료 코드 0")
    finally:
        app.ensure_stopped()
    time.sleep(1.0)
    if pid is not None:
        h.check(not h.pid_alive(pid), f"H: 띄운 pcdeck(pid {pid}) 남은 것 0")
    hits, files = scan_files(HOME, [CANARY, CANARY2])
    print(f"  DB 밖 파일 {files}개 검색", flush=True)
    h.check(files > 0 and not hits, "H: 로그·제어·대시보드 데이터 등 DB 밖 모든 파일에 카나리 0건", hits)
    ev = app.log_path.read_bytes().decode("utf-8", errors="replace") if app.log_path.exists() else ""
    h.check(MARKER not in ev, "H: 시험 제어로 보낸 메모 본문도 events.log 에 0건(명령 줄 기록 가림)")
    cmdfile = (HOME / "control" / "command.txt")
    h.note(f"command.txt 에는 마지막 명령만 남는다(시험 제어 입력 파일, 운영 모드에 없음): MARKER 존재={MARKER in cmdfile.read_text(encoding='utf-8')}"
           if cmdfile.exists() else "command.txt 없음")
    if ime_text:
        n, _ = db_check(app, ime_text)
        h.check(n >= 1, "H: 한글 IME 조합 결과 '안녕하세요' 가 그대로 저장됨", n)
    for c in (CANARY, CANARY2, MARKER) + ((real_text,) if real_text else ()):
        n, other = db_check(app, c)
        h.check(n >= 1 and not other, f"H: DB 에서 '{c[:6]}…' 는 widget_notes 에만 ({n}행, 다른 곳 {other})")
    return h.finish("AC-51")


if __name__ == "__main__":
    sys.exit(main())
