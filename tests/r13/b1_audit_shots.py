"""R13 T-B1 감사 후속 캡처 — 누를 수 없는 버튼·디스크 칩·세션 칩·실패 문구 덱·작업 모드 카드·알림 말풍선 (SPEC-R13 D-10·D-18, 감사 결함 1·3·5).

  python -I -X utf8 tests/r13/b1_audit_shots.py [--exe target/debug/pcdeck.exe] [--out temp/r13-b1]

3테마 x 2언어 막대·덱 12장은 `tests/r13/s22_theme.py --langs ko,en --out temp/r13-b1` 가 찍는다. 이 스크립트는 추가분이다.

안전 장치는 s22 와 같다: 시험 모드(`tests/r1/winlib.App` — 데이터 홈 %TEMP%\\pcdeck-r1t6\\r13b1-*\\, 끝나면 정리), 운영 앱·사용자의 DB·~/.claude 무접촉, Windows 고대비·앱 모드는
시험 명령 `theme os hc=<0|1> light=<0|1>` 로만 흉내 낸다(실제 설정을 바꾸지 않는다). 결과는 저장소 `temp/` 안 PNG. 파일 이름에 claude 를 넣지 않는다(R4 F-04.1).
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
from tests.r7.s0_panel import close_panel, mask_outside_round, open_panel_done, write_png  # noqa: E402

winlib.setup_utf8()
winlib.set_dpi_aware()

FAKE = ["--no-hotkeys", "--test-harness"]
THEMES = {
    "dark": ["theme os hc=0 light=0", "set ui_theme=dark"],
    "light": ["theme os hc=0 light=0", "set ui_theme=light"],
    "hc": ["theme os hc=1 light=0"],
}
OUT = REPO / "temp" / "r13-b1"


def set_theme(app, name):
    for c in THEMES[name]:
        app.command(c, settle=0.8)
    time.sleep(0.8)


def shot_window(app, cls, name, radius=14):
    w = app.window(cls)
    if not w:
        print(f"[b1] {name}: 창 없음 ({cls})")
        return False
    l, t, r, b = w["rect"]
    img = winlib.capture_rect(l, t, r, b)
    write_png(OUT / f"{name}.png", *mask_outside_round(img, radius))
    print(f"[b1] {name}.png")
    return True


def with_app(label, fake, fn):
    app = App(pathlib.Path(ARGS.exe), label, ["--fake-data=" + fake] + FAKE).start()
    try:
        app.command("set capture_exclude=0", settle=1.0)
        fn(app)
    finally:
        app.quit()
        app.cleanup()


def scene_normal(app):
    # 1. 누를 수 없는 버튼이 보이는 덱 (작업 모드 진행 중 → 모드 버튼·[Optimize] 가 눌리지 않음) — 테마 3 x 영어, 밝은 한국어 하나
    for lang in ("en", "ko"):
        app.command(f"set ui_language={lang}", settle=1.0)
        for theme in ("light", "hc", "dark") if lang == "en" else ("light",):
            set_theme(app, theme)
            app.command("modes busy on", settle=0.8)
            win, _ = open_panel_done(app)
            if win:
                pl, pt, pr, pb = win["rect"]
                write_png(OUT / f"disabled-{theme}-{lang}-deck.png", *mask_outside_round(winlib.capture_rect(pl, pt, pr, pb), 16))
                print(f"[b1] disabled-{theme}-{lang}-deck.png")
            close_panel(app)
            app.command("modes busy off", settle=0.6)
    app.command("set ui_language=en", settle=1.0)
    # 1b. 일괄 최적화 진행 줄("Freeing memory — step ①") — 밝은 영어 덱
    set_theme(app, "light")
    app.command("modes busy opt", settle=0.8)
    win, _ = open_panel_done(app)
    if win:
        pl, pt, pr, pb = win["rect"]
        write_png(OUT / "freeing-memory-light-en-deck.png", *mask_outside_round(winlib.capture_rect(pl, pt, pr, pb), 16))
        print("[b1] freeing-memory-light-en-deck.png")
    close_panel(app)
    app.command("modes busy off", settle=0.6)
    # 2. 세션 칩 상태 (막대) — 밝은 영어 3상태 + 고대비 입력 대기 + 어두운 입력 대기
    for theme, states in (("light", ("waiting", "working", "quiet")), ("hc", ("waiting",)), ("dark", ("waiting",))):
        set_theme(app, theme)
        for st in states:
            app.command(f"claude chip {st}", settle=1.2)
            shot_window(app, "pcdeck-bar", f"sessions-chip-{st}-{theme}-en-bar", radius=14)
        app.command("claude chip none", settle=0.6)
    # 3. 작업 모드 카드(밝은 영어) — 모드가 비어 있어 "No apps to close…" 카드가 뜬다. 한국어 한 장
    for lang in ("en", "ko"):
        app.command(f"set ui_language={lang}", settle=1.0)
        set_theme(app, "light")
        win, _ = open_panel_done(app)
        label = "Class" if lang == "en" else "수업"
        app.command(f"click panel {label}", settle=1.6)
        shot_window(app, "pcdeck-mode-card", f"mode-card-light-{lang}")
        app.command("click preview " + ("Close" if lang == "en" else "닫기"), settle=0.6)
        close_panel(app)
    # 4. 알림 말풍선 (밝은 영어) — 메모리 위험·타이머 끝
    app.command("set ui_language=en", settle=1.0)
    set_theme(app, "light")
    for what in ("pressure", "timer"):
        app.command(f"bubble show {what}", settle=1.4)
        shot_window(app, "pcdeck-bubble", f"bubble-{what}-light-en")
        app.command("bubble close", settle=0.6)
    # 5. 말풍선·카드 고대비(점선·실선) 한 장씩 — 말풍선만
    set_theme(app, "hc")
    app.command("bubble show pressure", settle=1.4)
    shot_window(app, "pcdeck-bubble", "bubble-pressure-hc-en")
    app.command("bubble close", settle=0.6)


def scene_disk(app):
    app.command("set bar_show_disk=1", settle=1.0)
    app.command("set ui_language=en", settle=1.0)
    for theme in ("light", "dark", "hc"):
        set_theme(app, theme)
        time.sleep(0.8)
        shot_window(app, "pcdeck-bar", f"diskchip-danger-{theme}-en-bar", radius=14)


def scene_blind(app):
    for lang in ("ko", "en"):
        app.command(f"set ui_language={lang}", settle=1.0)
        for theme in ("dark", "light"):
            set_theme(app, theme)
            win, _ = open_panel_done(app)
            if win:
                pl, pt, pr, pb = win["rect"]
                write_png(OUT / f"failure-{theme}-{lang}-deck.png", *mask_outside_round(winlib.capture_rect(pl, pt, pr, pb), 16))
                print(f"[b1] failure-{theme}-{lang}-deck.png")
            close_panel(app)


def main():
    global ARGS, OUT
    ap = argparse.ArgumentParser()
    ap.add_argument("--exe", default=str(REPO / "target" / "debug" / "pcdeck.exe"))
    ap.add_argument("--out", default="temp/r13-b1")
    ARGS = ap.parse_args()
    OUT = (REPO / ARGS.out).resolve()
    if not OUT.is_relative_to(REPO / "temp"):
        print("[b1] --out 은 저장소 temp/ 안이어야 한다")
        return 2
    if not pathlib.Path(ARGS.exe).is_file():
        print("[b1] 실행 파일 없음 — 먼저 `cargo build -j 1 -p pcdeck`")
        return 2
    OUT.mkdir(parents=True, exist_ok=True)
    with_app("r13b1a", "normal", scene_normal)
    with_app("r13b1b", "disk-low", scene_disk)
    with_app("r13b1c", "blind", scene_blind)
    return 0


if __name__ == "__main__":
    sys.exit(main())
