"""R13 T-P 캡처 — T-C 화면(시작 프로그램 메모리 칸·Windows 설정 탭 "원래대로 돌아간 설정" 줄·막대 알림 말풍선)과 설정 탭의 새 칸 둘("Windows 설정 점검"·"문서" + 문서 대화상자)
× 테마 3종(어두운·밝은·고대비) × 언어 2종(한국어·영어) = 6 실행 × 6장.

  cargo build -j 1 -p pcdeck --features test-winset        (저장소 기본 target/ — 새 빌드 폴더 없음)
  python -I -X utf8 tests/r13/tc_shots.py [--exe target/debug/pcdeck.exe] [--out temp/r13-tc] [--themes dark,light,hc] [--langs ko,en]

장 이름(`<이름>-<테마>-<언어>.png`): tools-startup(시작 프로그램 표 — 메모리 칸에 "N GB" 와 "—" 가 함께) · winset-drift(Windows 설정 탭 맨 위 "원래대로 돌아간 설정" 줄) ·
bubble-drift(막대 알림 말풍선 "설정 N개가 원래대로 돌아갔습니다") · settings-drift-watch(설정 탭 "Windows 설정 점검" 칸) · settings-docs(설정 탭 "문서" 칸) · settings-docs-dialog(문서 대화상자).

한 실행(언어·테마 하나)이 하는 일: 시험 모드 앱(가짜 공급원 + 시험 기능 `test-winset` 의 가짜 Windows 설정 뒷단·시작 프로그램 가짜 항목)을 띄운다 → 대시보드 화면 코드로 내 계정 설정 3개를
적용(가짜 뒷단에만) → 시험 명령 `drift inject 3` 으로 그 3개를 "Windows 가 되돌렸다" 상태로 만들고 점검을 지금 한 번(운영과 같은 `check_drift`) → 말풍선이 뜨면 찍고 → 탭들을 찍는다.

안전 장치는 b2_shots.py·b3_shots.py 와 같다: 시험 모드(`tests/r1/winlib.App` — 데이터 홈 %TEMP%\\pcdeck-r1t6\\r13tc-*\\, 끝나면 정리), 설치된 운영 앱·사용자의 DB·~/.claude·
**실제 레지스트리·Windows 설정 무접촉**(모든 쓰기는 메모리 안 가짜 뒷단 — 실행 파일에 시험 표식 `PCDECK_TEST_WINSET_BUILD` 가 없으면 아예 띄우지 않는다), Windows 고대비·앱 모드는 시험 명령
`theme os hc=<0|1> light=<0|1>` 로만 흉내. **사용자 입력 대기**: 앱을 띄우기 전과 **캡처 직전마다** 마지막 사용자 입력(GetLastInputInfo 와 GetTickCount 의 차)이 60초 이상 지났는지 보고, 아니면
기다린다(최대 10분). 그래도 안 되면 캡처를 **미실행**으로 남기고 끝낸다(앱도 띄우지 않는다). 덮인 창 감지·재시도는 b2 와 같다(창 위 여러 점의 맨 위 창이 이 앱의 것이어야 저장).
말풍선은 30초 뒤 사라지므로 기다리지 않고 지금 입력이 없을 때만 찍는다(아니면 그 한 장은 미실행으로 남긴다). 결과는 저장소 `temp/` 안 PNG(.gitignore 대상, 파일 이름에 claude 없음).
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
from tests.r7.s0_panel import mask_outside_round, write_png  # noqa: E402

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
BUBBLE_CLASS = "pcdeck-bubble"
IDLE_NEEDED_MS = 60_000
IDLE_WAIT_MAX_S = 600
TEST_MARKER = b"PCDECK_TEST_WINSET_BUILD"
INJECT_N = 3
ARGS = None
RESULTS = []
SKIPPED = []
SHOTS = []

# 화면 코드로 하는 일 — 한 줄(시험 명령 `dashboard eval` 은 한 줄만 받는다). 결과는 window.__tc 에 짧은 글자로.
# 내 계정 몫의 켬/끔 항목 중 쓸 수 있는 앞 3개를 지금과 다른 방향으로 미리보기 → 적용(가짜 뒷단에만 쓴다).
JS_APPLY = (
    "window.__tc=null;(async function(){"
    "var c=await PC.bridge.call('winset.catalog');var s=await PC.bridge.call('winset.status');var cur={};"
    "s.statuses.forEach(function(x){cur[x.key]=x.current_direction;});"
    "var picks=c.items.filter(function(i){return i.available&&i.scope==='user'&&i.value&&i.value.kind==='switch'&&i.directions.length===2;})"
    ".slice(0,%d).map(function(i){var d=i.directions.filter(function(x){return x.name!==cur[i.key];})[0]||i.directions[0];return {key:i.key,direction:d.name};});"
    "var p=await PC.bridge.call('winset.preview',{items:picks});"
    "var a=await PC.bridge.call('winset.apply',{preview_token:p.preview_token});"
    "window.__tc=JSON.stringify({picked:picks.length,ok:a.counts.ok});"
    "})().catch(function(e){window.__tc=JSON.stringify({err:String((e&&e.code)||e)});});1"
) % INJECT_N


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
            print(f"[tc] {what}: 사용자가 PC 를 쓰는 중(마지막 입력 {ms // 1000}초 전)이라 {IDLE_WAIT_MAX_S}초를 기다렸지만 아직 — 미실행", flush=True)
            return False
        if not announced:
            print(f"[tc] {what}: 사용자 입력이 60초 이상 없을 때까지 기다림(지금 {ms // 1000}초)", flush=True)
            announced = True
        time.sleep(2.0)


def check(name, ok, detail=""):
    RESULTS.append(bool(ok))
    print(("PASS " if ok else "FAIL ") + name + ((" :: " + str(detail)[:300]) if detail and not ok else ""), flush=True)


def covered(app, w):
    """창 안의 여러 점 위에 다른 프로그램의 창이 있으면 그 창 정보를 돌려준다(없으면 None)."""
    l, t, r, b = w["rect"]
    pts = [(l + (r - l) * fx // 10, t + (b - t) * fy // 10) for fx in (1, 3, 5, 7, 9) for fy in (2, 4, 6, 8)]
    for x, y in pts:
        top = winlib.window_at(x, y)
        if top and top["pid"] != app.proc.pid:
            return top
    return None


def shot_window(app, cls, name, round_radius=None):
    w = app.window(cls)
    if not w:
        print(f"[tc] {name}: 창 없음 ({cls})")
        return False
    over = covered(app, w)
    if over is not None:
        print(f"[tc] {name}: 다른 창이 덮고 있어 저장하지 않음 ({over['cls']})")
        return False
    l, t, r, b = w["rect"]
    img = winlib.capture_rect(l, t, r, b)
    if round_radius:
        img = mask_outside_round(img, round_radius)
    write_png(ARGS.out / f"{name}.png", *img)
    SHOTS.append(f"{name}.png")
    print(f"[tc] {name}.png ({r - l}x{b - t})")
    return True


def capture(app, dash, tag, what, prepare, expect, lang, theme):
    """한 장: 캡처 직전 사용자 입력 대기 → 화면 준비 → 저장(덮였으면 다시 시도). 반환 False = 미실행(사용자 사용 중) — 이 실행의 남은 장을 멈춘다."""
    name = f"{what}-{theme}-{lang}"
    for attempt in range(6):
        if not wait_idle(f"{name} 캡처 직전"):
            SKIPPED.append(name)
            return False
        prepare()
        got = dash.ev("document.documentElement.getAttribute('data-theme')+'|'+document.documentElement.getAttribute('lang')")
        if shot_window(app, CLASS, name):
            check(f"{name}: <html data-theme|lang> = {EXPECT_THEME[theme]}|{lang}", got == f"{EXPECT_THEME[theme]}|{lang}", got)
            if expect is not None:
                expect(name)
            return True
        print(f"[tc] {name}: 다시 시도 {attempt + 1}/6")
        time.sleep(3.0)
    check(f"{name}: 캡처 저장", False, "계속 다른 창이 덮고 있음")
    return True


def show_tab(dash, tab, scroll_to=None):
    dash.ev("PC.main.show('%s');1" % tab)
    time.sleep(1.2)
    dash.ev("PC.t.load().then(function(){window.__lang=PC.t.lang()});1")
    time.sleep(1.4)
    if scroll_to:
        dash.ev("(function(){var c=document.getElementById('%s');if(c){c.scrollIntoView(true);window.scrollBy(0,-8);}return 1;})()" % scroll_to)
    else:
        dash.ev("window.scrollTo(0,0);1")
    time.sleep(0.8)


def run_one(lang, theme):
    """언어·테마 하나 = 앱 한 번. 반환 False = 사용자 사용 중이라 멈춤."""
    tag = f"{theme}-{lang}"
    if not wait_idle(f"{tag} 앱을 띄우기 전"):
        SKIPPED.append(f"(실행 전체) {tag}")
        return False
    hygiene.require_free_disk(what="R13 T-P 캡처")
    app = App(pathlib.Path(ARGS.exe), f"r13tc-{tag}", BASE_ARGS).start()
    try:
        app.command("set capture_exclude=0", settle=1.0)
        app.command(f"set ui_language={lang}", settle=1.0)
        for c in THEMES[theme]:
            app.command(c, settle=0.8)
        time.sleep(0.8)
        dash = Dash(app)
        app.command("dashboard open settings", settle=1.2)
        time.sleep(3.0)

        # ① 가짜 뒷단에 내 계정 설정 3개를 적용(대시보드 일반 적용 흐름 — 가짜 뒷단에만 쓴다)
        dash.ev(JS_APPLY, timeout=30)
        res = None
        for _ in range(40):
            res = dash.ev("window.__tc")
            if res:
                break
            time.sleep(0.5)
        applied = res if isinstance(res, dict) else {}
        check(f"{tag}: 적용 {INJECT_N}개(가짜 뒷단) — 화면 코드 흐름", applied.get("picked") == INJECT_N and applied.get("ok") == INJECT_N, res)

        # ② 설정 탭의 새 칸 둘 + 문서 대화상자(되돌려짐 주입 전 — 설정 탭은 그대로다)
        def drift_card_ok(name):
            got = dash.ev("(function(){var i=document.getElementById('in-settings_drift_watch'),c=document.getElementById('card-drift-watch');"
                          "return (i&&c&&!c.hidden?'card':'none')+'|'+(i&&i.checked?'on':'off');})()")
            check(f"{name}: 점검 칸이 보이고 기본 켬", got == "card|on", got)

        if not capture(app, dash, tag, "settings-drift-watch", lambda: show_tab(dash, "settings", "card-drift-watch"), drift_card_ok, lang, theme):
            return False
        if not capture(app, dash, tag, "settings-docs", lambda: show_tab(dash, "settings", "card-docs"), None, lang, theme):
            return False

        def open_doc():
            show_tab(dash, "settings", "card-docs")
            dash.ev("(function(){var b=document.getElementById('doc-privacy');if(b){b.click();}return 1;})()")
            time.sleep(1.8)

        def doc_dialog_ok(name):
            got = dash.ev("(function(){var d=document.getElementById('doc-dialog'),t=document.getElementById('doc-text');"
                          "return (d&&d.open?'open':'closed')+'|'+(t?t.textContent.length:0);})()")
            check(f"{name}: 문서 대화상자가 열려 있고 본문이 채워짐", isinstance(got, str) and got.startswith("open|") and int(got.split("|")[1]) > 1000, got)

        ok_dialog = capture(app, dash, tag, "settings-docs-dialog", open_doc, doc_dialog_ok, lang, theme)
        dash.ev("(function(){var b=document.getElementById('doc-close');if(b){b.click();}return 1;})()")
        time.sleep(0.5)
        gone = dash.ev("document.querySelectorAll('dialog').length")
        check(f"{tag}: [닫기] 뒤 문서 대화상자가 DOM 에서 빠졌다", gone == 0, gone)
        if not ok_dialog:
            return False

        # ③ 되돌려짐 주입 + 점검 한 번 → 말풍선
        if not wait_idle(f"{tag} 말풍선 준비"):
            SKIPPED.append(f"bubble-drift-{tag}")
            return False
        since = len(app.events_lines())
        app.command(f"drift inject {INJECT_N}", settle=0.5)
        line = app.wait_event("drift-inject", timeout=10, since=since)
        check(f"{tag}: drift inject {INJECT_N} → 3개 바뀜·점검 걸림", bool(line) and f"changed={INJECT_N}" in line and "check_queued=true" in line, line)
        bubble = None
        t0 = time.monotonic()
        while time.monotonic() - t0 < 15:
            bubble = app.window(BUBBLE_CLASS)
            if bubble:
                break
            time.sleep(0.3)
        check(f"{tag}: 점검 뒤 알림 말풍선이 뜬다", bubble is not None)
        if bubble is not None:
            time.sleep(0.8)
            dump = app.dump().get("bubble", "")
            check(f"{tag}: 말풍선 규칙 = settings_reverted", "rule=settings_reverted" in dump, dump[:200])
            name = f"bubble-drift-{theme}-{lang}"
            if idle_ms() >= IDLE_NEEDED_MS:  # 말풍선은 30초 뒤 사라지므로 기다리지 않는다
                if not shot_window(app, BUBBLE_CLASS, name, round_radius=14):
                    SKIPPED.append(name)
            else:
                print(f"[tc] {name}: 사용자가 PC 를 쓰는 중이라 말풍선은 찍지 않음 — 미실행")
                SKIPPED.append(name)
            app.command("bubble close", settle=0.6)

        # ④ Windows 설정 탭 맨 위 "원래대로 돌아간 설정" 줄
        def drift_row_ok(name):
            got = dash.ev("(function(){var s=document.querySelector('.ws-drift');return (s&&!s.hidden?'shown':'hidden')+'|'+document.querySelectorAll('.ws-drift-table tr').length;})()")
            check(f"{name}: 되돌려진 줄이 보이고 항목 {INJECT_N}개", got == f"shown|{INJECT_N}", got)

        if not capture(app, dash, tag, "winset-drift", lambda: (show_tab(dash, "winset"), time.sleep(1.5)), drift_row_ok, lang, theme):
            return False

        # ⑤ 도구 → 시작 프로그램 표(메모리 칸에 "N GB" 와 "—")
        def startup_ok(name):
            got = dash.ev("(function(){var c=Array.prototype.map.call(document.querySelectorAll('#tools-pane-startup td.num'),function(x){return x.textContent;});"
                          "return JSON.stringify(c);})()")
            cells = got if isinstance(got, list) else []
            has_gb = any("GB" in str(x) for x in cells)
            has_dash = any(str(x).strip() == "—" for x in cells)
            check(f"{name}: 메모리 칸에 'N GB' 와 '—' 가 함께", has_gb and has_dash, got)

        def open_startup():
            show_tab(dash, "tools")
            dash.ev("(function(){var b=document.getElementById('tools-sub-startup');if(b){b.click();}return 1;})()")
            time.sleep(2.5)
            dash.ev("window.scrollTo(0,0);1")

        if not capture(app, dash, tag, "tools-startup", open_startup, startup_ok, lang, theme):
            return False
        return True
    finally:
        app.quit()
        app.cleanup()


def main():
    global ARGS
    ap = argparse.ArgumentParser()
    ap.add_argument("--exe", default=str(REPO / "target" / "debug" / "pcdeck.exe"))
    ap.add_argument("--out", default=str(REPO / "temp" / "r13-tc"))
    ap.add_argument("--langs", default="ko,en")
    ap.add_argument("--themes", default="dark,light,hc")
    ARGS = ap.parse_args()
    ARGS.out = pathlib.Path(ARGS.out)
    exe = pathlib.Path(ARGS.exe)
    if TEST_MARKER not in exe.read_bytes():
        print(f"[tc] 중단: {exe} 에 시험 표식 {TEST_MARKER.decode()} 가 없다 — 가짜 Windows 설정 뒷단이 없는 빌드다. "
              "`cargo build -j 1 -p pcdeck --features test-winset` 로 만든 실행 파일로 다시 돌린다(실제 레지스트리를 만지지 않으려는 안전 장치).")
        return 2
    ARGS.out.mkdir(parents=True, exist_ok=True)
    stop = False
    for lang in [x for x in ARGS.langs.split(",") if x]:
        for theme in [x for x in ARGS.themes.split(",") if x]:
            if stop:
                SKIPPED.append(f"(실행 전체) {theme}-{lang}")
                continue
            if not run_one(lang, theme):
                stop = True
    if SKIPPED:
        print(f"[tc] 미실행 {len(SKIPPED)}건 (사용자가 PC 를 쓰는 중): {', '.join(SKIPPED[:8])}{' …' if len(SKIPPED) > 8 else ''}")
    print(f"[tc] 저장 {len(SHOTS)}장 → {ARGS.out}")
    print(f"[tc] 확인 {sum(RESULTS)}/{len(RESULTS)} PASS · 미실행 {len(SKIPPED)}")
    return 0 if all(RESULTS) and not SKIPPED else (3 if SKIPPED else 1)


if __name__ == "__main__":
    sys.exit(main())
