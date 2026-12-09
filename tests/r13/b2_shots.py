"""R13 T-B2 캡처 — 대시보드 홈·작업 모드(목록·새 모드 편집)·일괄 최적화·설정·진단 × 테마 3종(어두운·밝은·고대비) × 언어 2종(한국어·영어).

  python -I -X utf8 tests/r13/b2_shots.py [--exe target/debug/pcdeck.exe] [--out temp/r13-b2] [--tabs home,modes,modes-edit,optimize,settings,diagnostics]

무엇을 하나: 시험 모드 앱(가짜 공급원)을 띄우고 시험 명령 `set ui_theme=…`·`set ui_language=…`·`theme os hc=…` 로 테마·언어를 바꿔 가며(다시 시작 없이 —
실행 중인 앱의 대시보드가 theme.changed·i18n.table 로 따라간다) `dashboard open <탭>` 의 창을 PNG 로 남긴다. 사람이 PNG 를 보고 잘림·겹침·안 보이는 글자를 판정한다
(AC-105·116) — 이 스크립트는 판정하지 않고, 화면의 `<html data-theme>`·`lang` 이 기대한 값인지 PASS/FAIL 한 줄로만 본다.

안전 장치는 s22_theme.py 와 같다: 시험 모드(`tests/r1/winlib.App` — 데이터 홈 %TEMP%\\pcdeck-r1t6\\r13b2-*\\, 끝나면 정리), 설치된 운영 앱·사용자의 DB·~/.claude 무접촉,
Windows 고대비·앱 모드는 시험 명령 `theme os hc=<0|1> light=<0|1>` 로만 흉내 낸다(실제 설정을 바꾸지 않는다 — 그래서 "고대비" 캡처는 앱 테마 high_contrast 가 지금 Windows 시스템
색으로 그린 모습이다. 실제 고대비 색 구성은 게이트의 개발자 실기 AC-118). 결과는 저장소 `temp/` 안 PNG(.gitignore 대상, 파일 이름에 claude 없음).
"""

import argparse
import pathlib
import sys
import time

REPO = pathlib.Path(__file__).resolve().parents[2]
if str(REPO) not in sys.path:
    sys.path.insert(0, str(REPO))
from tests.r1 import winlib  # noqa: E402
from tests.r1.winlib import App  # noqa: E402
from tests.r2.common import Dash  # noqa: E402
from tests.r7.s0_panel import write_png  # noqa: E402

winlib.setup_utf8()
winlib.set_dpi_aware()

FAKE = ["--fake-data=normal", "--no-hotkeys", "--test-harness"]
THEMES = {
    "dark": ["theme os hc=0 light=0", "set ui_theme=dark"],
    "light": ["theme os hc=0 light=0", "set ui_theme=light"],
    "hc": ["theme os hc=1 light=0"],
}
EXPECT_THEME = {"dark": "dark", "light": "light", "hc": "high_contrast"}
CLASS = "pcdeck-dashboard"
ARGS = None
RESULTS = []


def check(name, ok, detail=""):
    RESULTS.append(bool(ok))
    print(("PASS " if ok else "FAIL ") + name + ((" :: " + str(detail)[:300]) if detail and not ok else ""), flush=True)


def covered(app, w):
    """대시보드 창 안의 여러 점 위에 다른 프로그램의 창이 있으면 그 창 정보를 돌려준다(없으면 None). 사용자가 PC 를 쓰는 중에 다른 창이 위로 올라오면
    캡처에 그 창이 찍혀 남의 화면이 증거에 섞이므로, 덮였으면 저장하지 않는다(호출한 쪽이 탭을 다시 열어 다시 시도)."""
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
        print(f"[b2] {name}: 대시보드 창 없음")
        return False
    over = covered(app, w)
    if over is not None:
        print(f"[b2] {name}: 다른 창이 덮고 있어 저장하지 않음 ({over['cls']})")
        return False
    l, t, r, b = w["rect"]
    img = winlib.capture_rect(l, t, r, b)
    write_png(ARGS.out / f"{name}.png", *img)
    print(f"[b2] {name}.png ({r - l}x{b - t})")
    return True


def open_tab(app, dash, tab):
    """탭을 연다. modes-edit 는 작업 모드 탭에서 [새 모드 만들기] 를 눌러 편집 화면을 연다."""
    if tab == "modes-edit":
        app.command("dashboard open modes", settle=1.2)
        time.sleep(1.5)
        dash.ev("(function(){var b=document.getElementById('btn-mode-new');if(b){b.click();}return 1;})()")
        time.sleep(2.0)
        return
    # 카드 하나를 화면 맨 위로 올려 찍는 가짜 탭: 기본 탭 + 카드 id (홈의 세션 표·나의 기록, 설정의 화면 테마 칸)
    parts = {"home-sessions": ("home", "sess-root"), "home-history": ("home", "card-history"), "settings-theme": ("settings", "card-theme")}
    if tab in parts:
        base, card = parts[tab]
        app.command("dashboard open " + base, settle=1.2)
        time.sleep(2.0)
        dash.ev("PC.t.load().then(function(){window.__lang=PC.t.lang()});1")
        time.sleep(1.2)
        dash.ev("(function(){var c=document.getElementById('%s');if(c){c.scrollIntoView(true);window.scrollBy(0,-8);}return 1;})()" % card)
        time.sleep(0.8)
        return
    app.command("dashboard open " + tab, settle=1.2)
    time.sleep(2.0)
    if tab == "modes":
        dash.ev("(function(){var b=document.getElementById('ed-cancel-top');if(b&&!document.getElementById('modes-edit-view').hidden){b.click();}return 1;})()")
        time.sleep(0.6)


def main():
    global ARGS
    ap = argparse.ArgumentParser()
    ap.add_argument("--exe", default=str(REPO / "target" / "debug" / "pcdeck.exe"))
    ap.add_argument("--out", default=str(REPO / "temp" / "r13-b2"))
    ap.add_argument("--tabs", default="home,modes,modes-edit,optimize,settings,diagnostics,home-sessions,home-history,settings-theme")
    ap.add_argument("--langs", default="ko,en")
    ap.add_argument("--themes", default="dark,light,hc")
    ARGS = ap.parse_args()
    ARGS.out = pathlib.Path(ARGS.out)
    ARGS.out.mkdir(parents=True, exist_ok=True)
    tabs = [t for t in ARGS.tabs.split(",") if t]
    app = App(pathlib.Path(ARGS.exe), "r13b2", FAKE).start()
    try:
        app.command("set capture_exclude=0", settle=1.0)
        dash = Dash(app)
        first = True
        for lang in [x for x in ARGS.langs.split(",") if x]:
            app.command(f"set ui_language={lang}", settle=1.0)
            for theme in [x for x in ARGS.themes.split(",") if x]:
                for c in THEMES[theme]:
                    app.command(c, settle=0.8)
                time.sleep(0.8)
                for tab in tabs:
                    for attempt in range(6):
                        open_tab(app, dash, tab)
                        # 시험 명령 set ui_language 는 앱의 지금 언어만 바꾼다 — 실제 설정 화면(winset-lang.js)이 하듯 페이지가 문구 표를 다시 받게 한다
                        dash.ev("PC.t.load().then(function(){window.__lang=PC.t.lang()});1")
                        time.sleep(1.2)
                        if first:
                            time.sleep(2.0)
                            first = False
                        got = dash.ev("document.documentElement.getAttribute('data-theme')+'|'+document.documentElement.getAttribute('lang')")
                        if shot(app, f"{tab}-{theme}-{lang}"):
                            break
                        print(f"[b2] {tab} {theme} {lang}: 다시 시도 {attempt + 1}/6")
                        time.sleep(3.0)
                    else:
                        check(f"{tab} {theme} {lang}: 캡처 저장", False, "계속 다른 창이 덮고 있음")
                        continue
                    check(f"{tab} {theme} {lang}: <html data-theme|lang> = {EXPECT_THEME[theme]}|{lang}", got == f"{EXPECT_THEME[theme]}|{lang}", got)
                    # 한 화면에 안 들어가는 탭은 맨 아래도 한 장 더(스크롤 뒤) — 카드 가짜 탭은 한 장
                    more = 0 if tab in ("home-sessions", "home-history", "settings-theme") else dash.ev("document.documentElement.scrollHeight-window.innerHeight")
                    if isinstance(more, (int, float)) and more > 40:
                        dash.ev("window.scrollTo(0, document.documentElement.scrollHeight);1")
                        time.sleep(0.6)
                        shot(app, f"{tab}-{theme}-{lang}-bottom")
                        dash.ev("window.scrollTo(0, 0);1")
    finally:
        app.quit()
        app.cleanup()
    print(f"[b2] 확인 {sum(RESULTS)}/{len(RESULTS)} PASS")
    return 0 if all(RESULTS) else 1


if __name__ == "__main__":
    sys.exit(main())
