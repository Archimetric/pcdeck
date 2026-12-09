"""R13 T-B3 캡처 — 대시보드 저장공간(스캔 결과·미리보기·실행 결과·격리 보관함)·내 기기·설정 탭의 "Claude Code 연결" 카드(미리보기 차이 포함)·업데이트 칸·홈 세션 표
× 테마 3종(어두운·밝은·고대비) × 언어 2종(한국어·영어).

  python -I -X utf8 tests/r13/b3_shots.py [--exe target/debug/pcdeck.exe] [--out temp/r13-b3] [--themes dark,light,hc] [--langs ko,en]

b2_shots.py 와 같은 안전 장치(시험 모드 앱 — 데이터 홈 %TEMP%\\pcdeck-r1t6\\r13b3-*\\, 운영 앱·사용자의 DB·~/.claude 무접촉, 끝나면 정리, 고대비·앱 모드는 시험 명령으로만 흉내)에
**사용자 입력 대기**를 더했다: 창이 사용자 화면 위로 뜨고 다른 창이 대시보드를 덮는 일(R13 T-B2 사고)을 막으려고, 앱을 띄우기 전과 캡처 직전마다 마지막 사용자 입력(GetLastInputInfo 와
GetTickCount 의 차)이 60초 이상 지났는지 보고, 아니면 기다린다(최대 10분). 그래도 안 되면 캡처를 **미실행**으로 남기고 끝낸다(앱도 띄우지 않는다). 덮인 창 감지·재시도는 b2 와 같다.

저장공간 화면은 시험 트리(%TEMP%\\pcdeck-r13b3-*\\ — 앱이 요구하는 `--storage-test-tree` 위치, 이 실행이 만든 것이라 끝나면 정리)로 제품 흐름을 한 번 돈다: 폴더 스캔 → 항목 1개를 격리 보관함으로
실행(결과 카드 + 보관함 원장 행) → 다시 스캔 → 미리보기. Claude 연결 카드는 `--claude-home` 가짜 폴더(%TEMP% 아래, 빈 설정 파일)로 만든다. 결과는 저장소 `temp/` 안 PNG(.gitignore 대상).
"""

import argparse
import ctypes
import os
import pathlib
import sys
import time

REPO = pathlib.Path(__file__).resolve().parents[2]
if str(REPO) not in sys.path:
    sys.path.insert(0, str(REPO))
from tests.r1 import winlib  # noqa: E402
from tests.r1.winlib import App  # noqa: E402
from tests.r2 import hygiene  # noqa: E402
from tests.r2.common import Dash  # noqa: E402
from tests.r3 import dash_storage as DS  # noqa: E402
from tests.r7.s0_panel import write_png  # noqa: E402

winlib.setup_utf8()
winlib.set_dpi_aware()

BASE_ARGS = ["--fake-data=normal", "--no-hotkeys", "--test-harness"]
THEMES = {
    "dark": ["theme os hc=0 light=0", "set ui_theme=dark"],
    "light": ["theme os hc=0 light=0", "set ui_theme=light"],
    "hc": ["theme os hc=1 light=0"],
}
EXPECT_THEME = {"dark": "dark", "light": "light", "hc": "high_contrast"}
CLASS = "pcdeck-dashboard"
IDLE_NEEDED_MS = 60_000
IDLE_WAIT_MAX_S = 600
ARGS = None
RESULTS = []
SKIPPED = []

# (이름, 기본 탭, 카드 id 또는 None)
TABS = [
    ("storage", "storage", None),
    ("storage-preview", "storage", "stor-preview-card"),
    ("storage-result", "storage", "stor-exec-card"),
    ("storage-vault", "storage", "q-card"),
    ("devices", "devices", None),
    ("settings-claude", "settings", "claude-card"),
    ("settings-claude-diff", "settings", "claude-card"),
    ("settings-update", "settings", "card-update"),
    ("home-sessions", "home", "sess-root"),
]


class _LastInput(ctypes.Structure):
    _fields_ = [("cbSize", ctypes.c_uint), ("dwTime", ctypes.c_uint)]


def idle_ms():
    """사용자의 마지막 키보드·마우스 입력 뒤 지난 시간(ms) — GetLastInputInfo 와 GetTickCount 의 차(32비트 한 바퀴 돌아도 맞게 마스크)."""
    info = _LastInput()
    info.cbSize = ctypes.sizeof(info)
    if not ctypes.windll.user32.GetLastInputInfo(ctypes.byref(info)):
        return 0
    ctypes.windll.kernel32.GetTickCount.restype = ctypes.c_uint
    return (ctypes.windll.kernel32.GetTickCount() - info.dwTime) & 0xFFFFFFFF


def wait_idle(what):
    """사용자 입력이 IDLE_NEEDED_MS 이상 없을 때까지 기다린다(최대 IDLE_WAIT_MAX_S). 못 기다리면 False."""
    t0 = time.monotonic()
    announced = False
    while True:
        ms = idle_ms()
        if ms >= IDLE_NEEDED_MS:
            return True
        if time.monotonic() - t0 >= IDLE_WAIT_MAX_S:
            print(f"[b3] {what}: 사용자가 PC 를 쓰는 중(마지막 입력 {ms // 1000}초 전)이라 {IDLE_WAIT_MAX_S}초를 기다렸지만 아직 — 미실행", flush=True)
            return False
        if not announced:
            print(f"[b3] {what}: 사용자 입력이 60초 이상 없을 때까지 기다림(지금 {ms // 1000}초)", flush=True)
            announced = True
        time.sleep(2.0)


def check(name, ok, detail=""):
    RESULTS.append(bool(ok))
    print(("PASS " if ok else "FAIL ") + name + ((" :: " + str(detail)[:300]) if detail and not ok else ""), flush=True)
    return bool(ok)  # dash_storage 도우미(`if not check(...)`)가 이 값을 쓴다 — 돌려주지 않으면 늘 실패로 읽힌다


def covered(app, w):
    """대시보드 창 안의 여러 점 위에 다른 프로그램의 창이 있으면 그 창 정보를 돌려준다(없으면 None)."""
    l, t, r, b = w["rect"]
    pts = [(l + (r - l) * fx // 10, t + (b - t) * fy // 10) for fx in (1, 3, 5, 7, 9) for fy in (2, 4, 6, 8)]
    for x, y in pts:
        top = winlib.window_at(x, y)
        if top and top["pid"] != app.proc.pid:
            return top
    return None


def shot(app, name):
    w = app.window(CLASS)
    if not w:
        print(f"[b3] {name}: 대시보드 창 없음")
        return False
    over = covered(app, w)
    if over is not None:
        print(f"[b3] {name}: 다른 창이 덮고 있어 저장하지 않음 ({over['cls']})")
        return False
    l, t, r, b = w["rect"]
    img = winlib.capture_rect(l, t, r, b)
    write_png(ARGS.out / f"{name}.png", *img)
    print(f"[b3] {name}.png ({r - l}x{b - t})")
    return True


def make_trees(inj_root):
    """저장공간 시험 트리(파일을 만들기만 한다 — 지우지 않는다). 반환 = (스캔할 폴더, 보관함 폴더, 격리 대상)."""
    work = inj_root / "profile" / "r13b3"
    hygiene.own(work)
    for d in ("프로젝트/node_modules/pkg", "프로젝트/src", "격리대상/.git", "격리대상/문서", "빈폴더"):
        (work / d).mkdir(parents=True, exist_ok=True)
    (work / "프로젝트" / "package.json").write_text("{}", encoding="utf-8")
    (work / "프로젝트" / "node_modules" / "pkg" / "index.js").write_text("x" * 65536, encoding="utf-8")
    (work / "격리대상" / ".git" / "HEAD").write_text("ref: refs/heads/main\n", encoding="utf-8")
    (work / "격리대상" / "문서" / "메모.txt").write_text("메모 " * 400, encoding="utf-8")
    old = time.time() - 90 * 86400  # 최근에 바뀐 폴더는 본체가 표시만으로 두므로, 방금 만든 시험 파일의 시각만 90일 전으로
    for base in (work / "프로젝트" / "node_modules", work / "격리대상"):
        for p in sorted(base.rglob("*"), key=lambda x: len(x.parts), reverse=True) + [base]:
            os.utime(p, (old, old))
    return work, inj_root / "vault", work / "격리대상"


def flow_storage(dash, work, vault, target):
    """제품 흐름을 한 번: 보관함 위치 → 폴더 스캔 → 격리 실행 → 다시 스캔(결과 카드가 남게 하지 않고 미리보기까지)."""
    res = dash.call("config.set", {"key": "quarantine_root", "value": str(vault)}, timeout=30)
    check("보관함 위치 = 시험 트리 안 vault", "ok" in res, res)
    dash.ev("PC.quarantine.reload();1")
    sid = DS._scan_folder(dash, target)
    check("격리 대상 폴더 스캔", sid is not None)
    if sid is None or not DS._quarantine_via_screen(dash, check, target, "격리 1"):
        return False
    dash.ev("PC.quarantine.reload();1")
    time.sleep(1.5)
    return True


def prepare_preview(dash, work):
    """작업 폴더 전체를 다시 스캔하고 node_modules 한 항목을 골라 [정리 미리보기] 를 연다. 실행은 하지 않는다."""
    sid = DS._scan_folder(dash, work)
    check("시험 트리 폴더 스캔", sid is not None)
    ids = dash.ev("JSON.stringify(Array.from(document.querySelectorAll('#stor-item-list input.stor-check')).map(function(c){return c.id;}))")
    if ids:
        dash.ev("(function(){var c=document.querySelector('#stor-item-list input.stor-check');if(c){c.checked=true;c.dispatchEvent(new Event('change',{bubbles:true}));}})();1")
        dash.ev("document.getElementById('stor-preview-btn').click();1")
        # 미리보기 카드가 실제로 열렸는지(id·hidden 속성 — 화면 글자 아님)
        opened, _ = dash.wait_js("document.getElementById('stor-preview-card').hidden", False, timeout=30)
        time.sleep(1.0)
        check("[정리 미리보기] 카드가 열림", opened, dash.ev("document.getElementById('stor-preview-status').textContent"))
        return bool(opened)
    return False


def show_tab(app, dash, base, card, name):
    dash.ev("PC.main.show('%s');1" % base)
    time.sleep(1.0)
    dash.ev("PC.t.load().then(function(){window.__lang=PC.t.lang()});1")
    time.sleep(1.2)
    if name == "settings-claude-diff":
        # 연결 미리보기 한 번 — 차이 표시(+ 줄)까지 보이게
        dash.ev("(function(){var b=document.getElementById('claude-preview-install');if(b&&!b.disabled){b.click();}return 1;})()")
        time.sleep(1.5)
    elif name == "settings-claude":
        dash.ev("(function(){var b=document.getElementById('claude-preview-close');if(b){b.click();}return 1;})()")
        time.sleep(0.4)
    if card:
        dash.ev("(function(){var c=document.getElementById('%s');if(c){c.scrollIntoView(true);window.scrollBy(0,-8);}return 1;})()" % card)
    else:
        dash.ev("window.scrollTo(0,0);1")
    time.sleep(0.8)


def main():
    global ARGS
    ap = argparse.ArgumentParser()
    ap.add_argument("--exe", default=str(REPO / "target" / "debug" / "pcdeck.exe"))
    ap.add_argument("--out", default=str(REPO / "temp" / "r13-b3"))
    ap.add_argument("--langs", default="ko,en")
    ap.add_argument("--themes", default="dark,light,hc")
    ARGS = ap.parse_args()
    ARGS.out = pathlib.Path(ARGS.out)
    ARGS.out.mkdir(parents=True, exist_ok=True)
    if not wait_idle("앱을 띄우기 전"):
        print("[b3] 미실행: 사용자가 PC 를 쓰는 중이라 앱을 띄우지 않았다")
        return 3
    hygiene.require_free_disk(what="R13 T-B3 캡처")
    run = time.strftime("%Y%m%d-%H%M%S")
    tmp = pathlib.Path(os.environ.get("TEMP", ".")) / ("pcdeck-r13b3-" + run)
    hygiene.own(tmp)
    inj = tmp / "tree"
    claude_home = tmp / "claude-home"
    claude_home.mkdir(parents=True)
    (claude_home / "settings.json").write_text("{}\n", encoding="utf-8")
    work, vault, target = make_trees(inj)
    app = App(pathlib.Path(ARGS.exe), "r13b3", BASE_ARGS + [f"--storage-test-tree={inj}", f"--claude-home={claude_home}"]).start()
    try:
        app.command("set capture_exclude=0", settle=1.0)
        dash = Dash(app)
        app.command("dashboard open storage", settle=1.2)
        time.sleep(3.0)
        ok_flow = flow_storage(dash, work, vault, target)
        ok_preview = prepare_preview(dash, work) if ok_flow else False
        first = True
        stop = False
        for lang in [x for x in ARGS.langs.split(",") if x]:
            app.command(f"set ui_language={lang}", settle=1.0)
            for theme in [x for x in ARGS.themes.split(",") if x]:
                for c in THEMES[theme]:
                    app.command(c, settle=0.8)
                time.sleep(0.8)
                for name, base, card in TABS:
                    if stop:
                        SKIPPED.append(f"{name}-{theme}-{lang}")
                        continue
                    for attempt in range(6):
                        if not wait_idle(f"{name} {theme} {lang} 캡처 직전"):
                            stop = True
                            SKIPPED.append(f"{name}-{theme}-{lang}")
                            break
                        show_tab(app, dash, base, card, name)
                        if first:
                            time.sleep(2.0)
                            first = False
                        got = dash.ev("document.documentElement.getAttribute('data-theme')+'|'+document.documentElement.getAttribute('lang')")
                        if shot(app, f"{name}-{theme}-{lang}"):
                            check(f"{name} {theme} {lang}: <html data-theme|lang> = {EXPECT_THEME[theme]}|{lang}", got == f"{EXPECT_THEME[theme]}|{lang}", got)
                            if name == "home-sessions":
                                # 세션 표가 반폭 카드 안에 가로 스크롤 없이 들어간다(내역은 아래 보조 행) — 세션이 하나도 없으면(가짜 데이터) 표가 없어 확인할 수 없다고 적는다
                                ov = dash.ev("(function(){var w=document.querySelector('#sess-root .tl-wrap');if(!w){return 'no-table';}return w.scrollWidth<=w.clientWidth+1?'fit':'overflow '+w.scrollWidth+'>'+w.clientWidth;})()")
                                print(f"[b3] 세션 표 가로 맞춤: {ov}")
                                check(f"{name} {theme} {lang}: 세션 표가 가로 스크롤 없이 들어간다(표가 있을 때)", ov in ("fit", "no-table"), ov)
                            more = dash.ev("document.documentElement.scrollHeight-window.innerHeight")
                            if card is None and isinstance(more, (int, float)) and more > 40:
                                dash.ev("window.scrollTo(0, document.documentElement.scrollHeight);1")
                                time.sleep(0.6)
                                if wait_idle(f"{name} {theme} {lang} 맨 아래"):
                                    shot(app, f"{name}-{theme}-{lang}-bottom")
                                dash.ev("window.scrollTo(0, 0);1")
                            break
                        print(f"[b3] {name} {theme} {lang}: 다시 시도 {attempt + 1}/6")
                        time.sleep(3.0)
                    else:
                        check(f"{name} {theme} {lang}: 캡처 저장", False, "계속 다른 창이 덮고 있음")
        check("흐름: 격리 실행 · 미리보기 준비", ok_flow and ok_preview, (ok_flow, ok_preview))
    finally:
        app.quit()
        app.cleanup()
    if SKIPPED:
        print(f"[b3] 미실행 {len(SKIPPED)}장 (사용자가 PC 를 쓰는 중): {', '.join(SKIPPED[:6])}{' …' if len(SKIPPED) > 6 else ''}")
    print(f"[b3] 확인 {sum(RESULTS)}/{len(RESULTS)} PASS · 미실행 {len(SKIPPED)}")
    return 0 if all(RESULTS) and not SKIPPED else (3 if SKIPPED else 1)


if __name__ == "__main__":
    sys.exit(main())
