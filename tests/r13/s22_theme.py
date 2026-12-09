"""R13 S-22 스파이크 — 테마 3종(어두운·밝은·고대비) × 네이티브 막대·덱 캡처 (SPEC-R13 §5 S-22, R13-T-A2a) + 언어(R13-T-B1).

  python -I -X utf8 tests/r13/s22_theme.py [--exe target/debug/pcdeck.exe] [--langs ko,en] [--out temp/r13-b1]

언어(T-B1): `--langs ko,en` 이면 시험 명령 `set ui_language=<ko|en>` 으로 언어를 바꿔 가며(다시 시작 없이 — 실행 중인 앱에 명령만) 테마 3 × 언어 2 = 막대·덱
12장을 남기고 파일 이름에 `-<언어>` 가 붙는다. 기본(`ko` 하나)은 예전과 같이 6장·`temp/r13-s22/`.

무엇을 보나
- 세 테마로 막대·덱을 그려 PNG 6장(테마 3 × 막대·덱)을 남기고, 바탕·타일 픽셀이 그 테마의 표 값(고대비 = 지금 Windows 시스템 색)인지
  자동으로 본다. 사람이 PNG 를 보고 "안 보이는 글자·반투명이 밝은 바탕에서 사라짐" 을 판정한다(S-22 실패 조건 — 실패하면 밝은 테마의 막대는
  단색 바탕으로 물러난다).

안전 장치 (05-roadmap RG5, docs/dev/BUILD-TEST-HYGIENE.md)
- 앱은 **시험 모드**로만 띄운다(`tests/r1/winlib.App` — 데이터 홈 %TEMP%\\pcdeck-r1t6\\r13s22-*\\, 끝나면 정리). 사용자의 실제 pcdeck 데이터·
  ~/.claude·격리 보관함을 읽지도 쓰지 않는다. 끝내기는 그 홈의 quit 로만(강제 종료 없음). C: 여유 20 GiB 미만이면 시작 거부.
- **Windows 고대비·앱 모드를 바꾸지 않는다.** 시험 명령 `theme os hc=<0|1> light=<0|1>`(시험 모드 전용 — 앱이 Windows 상태 대신 그 값으로
  판정)만 쓴다. 그래서 "고대비" 캡처는 **지금 Windows 의 시스템 색**(보통 고대비가 아닌 색 구성)으로 그린 시스템 색 단순 모드다 — 실제
  고대비 색 구성(검정 바탕 등)의 모양은 게이트에서 개발자 실기(AC-118)로 본다.
- 캡처: 막대·덱은 기본으로 캡처에서 빠진다(F-01.14) — 시험 홈의 설정만 `set capture_exclude=0`. 둥근 모서리 밖은 검게 칠해 아래 화면이
  남지 않게 한다. 결과(PNG·JSON)는 저장소 `temp/r13-s22/`(다음 실행이 덮어씀, .gitignore 대상).
"""

import argparse
import ctypes
import json
import pathlib
import sys
import time

REPO = pathlib.Path(__file__).resolve().parents[2]
if str(REPO) not in sys.path:
    sys.path.insert(0, str(REPO))
from tests.r1 import winlib  # noqa: E402
from tests.r1.winlib import App  # noqa: E402
from tests.r7.s0_panel import mask_outside_round, open_panel_done, close_panel, write_png  # noqa: E402

winlib.setup_utf8()
winlib.set_dpi_aware()

user32 = ctypes.WinDLL("user32", use_last_error=True)
user32.GetSysColor.restype = ctypes.c_uint32
user32.GetSysColor.argtypes = [ctypes.c_int]
user32.GetDpiForWindow.restype = ctypes.c_uint
user32.GetDpiForWindow.argtypes = [ctypes.c_void_p]

FAKE = ["--fake-data=normal", "--no-hotkeys", "--test-harness"]
OUT = REPO / "temp" / "r13-s22"  # `--out` 으로 바꾼다(저장소 temp/ 안만)
DECK_RADIUS_DIP = 16  # crates/pcdeck/src/panel/layout.rs (tests/r7/s0_panel.py 와 같은 값)
COLOR_WINDOW = 5  # winuser.h


def sys_color(index):
    v = user32.GetSysColor(index)
    return (v & 0xFF, (v >> 8) & 0xFF, (v >> 16) & 0xFF)


def table_values():
    """테마 표(crates/pcdeck/src/theme/table.rs)의 bg·card 어두운·밝은 값 — 검사 도구와 같은 해석기."""
    sys.path.insert(0, str(REPO / "tools"))
    import check_theme  # noqa: E402

    entries, _ = check_theme.read_table((REPO / check_theme.TABLE).read_text(encoding="utf-8"))
    return {name: (dark, light) for name, dark, light, _ in entries.values()}


def pixel(img, x, y):
    w, _h, data = img
    i = (y * w + x) * 4
    return (data[i + 2], data[i + 1], data[i])


def share_of(img, rgb, tol=2):
    w, h, data = img
    n = 0
    for i in range(0, w * h * 4, 4):
        if abs(data[i + 2] - rgb[0]) <= tol and abs(data[i + 1] - rgb[1]) <= tol and abs(data[i] - rgb[2]) <= tol:
            n += 1
    return n / max(1, w * h)


def wait_theme(app, theme, since, timeout=8):
    """`ui-theme-changed theme=<theme>` 줄(바뀐 경우) — 이미 그 테마면 바뀌지 않으므로 None 이어도 된다."""
    t0 = time.monotonic()
    while time.monotonic() - t0 < timeout:
        for ln in app.events_lines()[since:]:
            if f"ui-theme-changed theme={theme} " in ln:
                return ln
        time.sleep(0.2)
    return None


def capture_case(app, name, expect_bg, expect_card, tag=None):
    tag = tag or name
    out = {"theme": name, "tag": tag}
    time.sleep(0.6)  # WM_PAINT 가 돌 시간
    bar = app.window("pcdeck-bar")
    l, t, r, b = bar["rect"]
    img = winlib.capture_rect(l, t, r, b)
    h = b - t
    masked = mask_outside_round(img, max(1, h // 2))
    png = OUT / f"{tag}-bar.png"
    write_png(png, *masked)
    # 막대 바탕: 세로 가운데 줄에서 가장 흔한 색(글자가 적은 가로 끝쪽 4% 지점)
    out["bar_png"] = str(png.relative_to(REPO))
    out["bar_bg_sample"] = "#%02x%02x%02x" % pixel(img, max(2, (r - l) * 4 // 100) + h // 2, h // 2)
    out["bar_bg_share"] = round(share_of(img, expect_bg), 3)
    win, _lines = open_panel_done(app)
    if win:
        pl, pt, pr, pb = win["rect"]
        pimg = winlib.capture_rect(pl, pt, pr, pb)
        dpi = user32.GetDpiForWindow(ctypes.c_void_p(win["hwnd"])) or 96
        ppng = OUT / f"{tag}-deck.png"
        write_png(ppng, *mask_outside_round(pimg, round(DECK_RADIUS_DIP * dpi / 96)))
        out["deck_png"] = str(ppng.relative_to(REPO))
        out["deck_bg_share"] = round(share_of(pimg, expect_bg), 3)
        out["deck_card_share"] = round(share_of(pimg, expect_card), 3)
        close_panel(app)
    else:
        out["deck_png"] = None
    out["expect_bg"] = "#%02x%02x%02x" % expect_bg
    out["expect_card"] = "#%02x%02x%02x" % expect_card
    out["bg_ok"] = out["bar_bg_share"] > 0.3 and out.get("deck_bg_share", 0) > 0.01
    out["card_ok"] = out.get("deck_card_share", 0) > 0.2
    return out


def main():
    ap = argparse.ArgumentParser()
    ap.add_argument("--exe", default=str(REPO / "target" / "debug" / "pcdeck.exe"))
    ap.add_argument("--langs", default="ko", help="쉼표로 나눈 언어(ko·en). 둘 이상이면 파일 이름에 -<언어>")
    ap.add_argument("--out", default=None, help="결과 폴더(저장소 temp/ 안)")
    args = ap.parse_args()
    global OUT
    langs = [x for x in args.langs.split(",") if x in ("ko", "en")]
    if not langs:
        print("[s22] --langs 는 ko·en 만")
        return 2
    if args.out:
        out = (REPO / args.out).resolve()
        if not out.is_relative_to(REPO / "temp"):
            print("[s22] --out 은 저장소 temp/ 안이어야 한다")
            return 2
        OUT = out
    exe = pathlib.Path(args.exe)
    if not exe.is_file():
        print(f"[s22] 실행 파일 없음: {exe} — 먼저 `cargo build -j 1 -p pcdeck`")
        return 2
    OUT.mkdir(parents=True, exist_ok=True)
    tv = table_values()
    hc_window = sys_color(COLOR_WINDOW)
    cases = [
        # (이름, 명령들, 바탕, 타일)
        ("dark", ["theme os hc=0 light=0", "set ui_theme=dark"], tv["bg"][0], tv["card"][0]),
        ("light", ["set ui_theme=light"], tv["bg"][1], tv["card"][1]),
        ("high_contrast", ["theme os hc=1 light=0"], hc_window, hc_window),
    ]
    result = {"exe": str(exe.relative_to(REPO)) if exe.is_relative_to(REPO) else exe.name, "cases": []}
    app = App(exe, "r13s22", FAKE).start()
    try:
        app.command("set capture_exclude=0", settle=1.0)
        start = [ln for ln in app.events_lines() if "ui-theme start" in ln]
        result["start_line"] = start[-1].split(" ui-theme ", 1)[-1] if start else None
        for lang in langs:
            if len(langs) > 1 or langs != ["ko"]:
                app.command(f"set ui_language={lang}", settle=1.0)  # 다시 시작 없이 — 실행 중인 앱의 지금 언어가 바뀐다
            for name, cmds, bg, card in cases:
                since = len(app.events_lines())
                for c in cmds:
                    app.command(c, settle=0.8)
                changed = wait_theme(app, name, since)
                tag = name if langs == ["ko"] else f"{name}-{lang}"
                case = capture_case(app, name, bg, card, tag)
                case["lang"] = lang
                case["changed_line"] = changed.split(" ui-theme-changed ", 1)[-1] if changed else None
                result["cases"].append(case)
                print(f"[s22] {tag}: bar_bg={case['bar_bg_sample']} (기대 {case['expect_bg']}, 비율 {case['bar_bg_share']}) "
                      f"deck_card={case.get('deck_card_share')} 바뀜={'예' if changed else '아니오'}")
        app.command("theme os real", settle=0.8)
    finally:
        result["exit"] = app.quit()
        app.cleanup()
    ok = all(c["bg_ok"] and c["card_ok"] for c in result["cases"])
    result["auto_ok"] = ok
    (OUT / "result.json").write_text(json.dumps(result, ensure_ascii=False, indent=2), encoding="utf-8", newline="\n")
    print(f"[s22] 자동 판정 {'통과' if ok else '확인 필요'} — PNG {2 * len(result['cases'])}장 + result.json: {OUT.relative_to(REPO)}")
    return 0 if ok else 1


if __name__ == "__main__":
    sys.exit(main())
