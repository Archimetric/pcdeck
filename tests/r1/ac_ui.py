"""R1-T6 AC 별 실앱 시험 (실제 마우스 없음 - SendInput 을 쓰지 않는다).

  python -I ac_ui.py <exe> <out-dir> <시험이름> [...]
시험이름: ac02 ac54 ac44 ac01 fullscreen ac04 ac30child all

- 실앱 = release 빌드 복사본, 시험 모드(--test-mode, PCDECK_HOME=%TEMP%\\pcdeck-r1t6\\...).
- 사용자가 PC 를 쓰는 중(유휴 < 60초)이면 포커스를 가져가는 시험(tk 창, 대시보드)은 건너뛰고 '건너뜀' 으로 기록한다.
- 막대·패널·말풍선은 NOACTIVATE 라 포커스를 뺏지 않는다. 대시보드는 열 때 포커스를 가져간다 (시험마다 1회).
- 판정은 창 텍스트(접근성 이름과 같은 문구)·UI Automation 덤프·화면 복사·WindowFromPoint·events.log·DB 로 한다.
"""
import json
import os
import pathlib
import re
import sqlite3
import subprocess
import sys
import time

sys.path.insert(0, os.path.dirname(os.path.abspath(__file__)))
import winlib  # noqa: E402
from winlib import App, field  # noqa: E402

from tests.harness import clickplan  # noqa: E402  (정식 하네스 tests/harness - winlib 가 저장소 루트를 sys.path 에 넣는다)
from tests.harness.clickplan import Rect  # noqa: E402

winlib.setup_utf8()
winlib.set_dpi_aware()

NORMAL = ["--test-harness", "--fake-data=normal", "--no-hotkeys"]
DANGER = ["--test-harness", "--fake-data=danger", "--no-hotkeys"]
UIA_PS1 = str(pathlib.Path(__file__).with_name("uia_dump.ps1"))
MIN_IDLE_FOR_FOCUS = 60


def log(msg):
    print(msg, flush=True)


def idle_ok():
    return winlib.user_idle_seconds() >= MIN_IDLE_FOR_FOCUS


def vis_text(app, cls):
    w = app.window(cls)
    return (w["title"], w) if w and w["visible"] else (None, w)


def wait_window(app, cls, timeout=15, want_text=None):
    t0 = time.monotonic()
    while time.monotonic() - t0 < timeout:
        txt, w = vis_text(app, cls)
        if txt is not None and (want_text is None or want_text in txt):
            return w
        time.sleep(0.2)
    return None


def uia_dump(pids, out_path):
    """UI Automation 트리 덤프 (PowerShell 5.1 + UIAutomationClient). 파일 경로를 돌려준다."""
    cmd = ["powershell.exe", "-NoProfile", "-NonInteractive", "-ExecutionPolicy", "Bypass", "-File", UIA_PS1,
           "-ProcessIds", ",".join(str(p) for p in pids), "-Out", str(out_path)]
    r = subprocess.run(cmd, capture_output=True, text=True, encoding="utf-8", errors="replace", timeout=120)
    text = pathlib.Path(out_path).read_text(encoding="utf-8") if pathlib.Path(out_path).exists() else ""
    return text, r.returncode, (r.stderr or "")[-400:]


def uia_names(dump_text):
    """덤프에서 name= 값만 모은다."""
    names = []
    for ln in dump_text.splitlines():
        m = re.search(r"\|name=(.*?)\|class=", ln)
        if m and m.group(1):
            names.append(m.group(1))
    return names


# 가짜 공급원(fake normal/danger) 의 프로그램 이름: 실행 파일 이름 + 화면 표시 이름 (text.rs KNOWN_NAMES)
PROGRAM_NAMES = ["chrome.exe", "claude.exe", "code.exe", "msedgewebview2.exe", "zoom.exe", "explorer.exe",
                 "Chrome", "Claude", "VS Code", "WebView2", "Zoom", "파일 탐색기"]


def name_hits(texts):
    """texts(list[str]) 에서 프로그램 이름이 나타난 (이름, 문자열) 목록. 대소문자 무시."""
    hits = []
    for t in texts:
        if t == "Chrome Legacy Window":  # Chromium 내부 창 이름(WebView2 가 노출) - 프로그램 이름이 아니다
            continue
        low = t.lower()
        for n in PROGRAM_NAMES:
            i = low.find(n.lower())
            if i >= 0:
                hits.append((n, t[max(0, i - 25): i + len(n) + 25]))
    return hits


def dash_eval(app, js, timeout=15):
    """대시보드 페이지에서 한 줄 자바스크립트를 실행하고 결과(문자열 또는 JSON)를 돌려준다."""
    n = len(app.events_lines())
    app.command("dashboard eval " + js, settle=0.2)
    ln = app.wait_event("dashboard-eval", timeout=timeout, since=n)
    if ln is None:
        return None
    raw = ln.split("result=", 1)[1] if "result=" in ln else ""
    raw = raw.rsplit(" ok=", 1)[0]  # 줄 끝의 ' ok=true'
    try:
        v = json.loads(raw)
        return json.loads(v) if isinstance(v, str) and v and v[0] in "{[" else v
    except ValueError:
        return raw


DOM_JS = ("JSON.stringify({text: document.body.textContent.replace(/\\s+/g,' '), visible: document.body.innerText.replace(/\\s+/g,' '), "
          "attrs: Array.from(document.querySelectorAll('[aria-label],[title],[alt]')).map(function(e){"
          "return (e.getAttribute('aria-label')||'')+'|'+(e.getAttribute('title')||'')+'|'+(e.getAttribute('alt')||'');})})")


def dom_snapshot(app):
    v = dash_eval(app, DOM_JS)
    if isinstance(v, dict):
        return {"text": v.get("text", ""), "visible": v.get("visible", ""), "attrs": v.get("attrs", [])}
    return {"text": "", "attrs": [], "raw": str(v)[:300]}


# ============================================================================================
# AC-02
# ============================================================================================
def ac02(exe, out):
    app = App(exe, "ac02", NORMAL).start()
    try:
        bar = wait_window(app, "pcdeck-bar", 15, want_text="62%")
        app.command("panel open")
        app.command("panel pin", settle=0.5)
        panel = wait_window(app, "pcdeck-panel", 10, want_text="최근 5분 최소")
        bar_text = bar["title"] if bar else None
        panel_text = panel["title"] if panel else None
        uia_text, rc, err = uia_dump([app.pid], out / "uia-ac02.txt")
        names = uia_names(uia_text)
        d = app.dump()
        res = {
            "bar_text": bar_text, "panel_text": panel_text,
            "uia_names": names, "uia_rc": rc,
            "bar_has_memory_62": bool(bar_text and "메모리 62%" in bar_text),
            "bar_has_available_number": bool(bar_text and re.search(r"0\.7|GB", bar_text)),
            "panel_has_min5": bool(panel_text and "최근 5분 최소 0.7 GB" in panel_text),
            "uia_has_min5": any("최근 5분 최소 0.7 GB" in n for n in names),
            "uia_bar_has_available_number": any(("메모리 62%" in n and re.search(r"0\.7|GB", n)) for n in names),
            "entry": "실제 앱 (--fake-data=normal: 커밋 21.5/34.7 GB = 62%, 가용 최소 0.7 GB 주입) + 시험 명령 'panel open' = 패널 열기 경로(막대 누르기/올려 두기와 같은 open_panel)",
            "dump_panel": d.get("panel"), "dump_bar": d.get("bar"),
        }
        res["pass"] = res["bar_has_memory_62"] and not res["bar_has_available_number"] and res["panel_has_min5"]
        app.command("panel pin", settle=0.3)
        app.command("panel close", settle=0.3)
        return res
    finally:
        res_exit = app.quit()
        log(f"ac02 app exit={res_exit}")


# ============================================================================================
# AC-54 (발표 모드)
# ============================================================================================
def ac54(exe, out):
    res = {"skipped_dashboard": False}
    app = App(exe, "ac54", DANGER).start()
    t_start = time.monotonic()
    try:
        wait_window(app, "pcdeck-bar", 15, want_text="%")

        def panel_text():
            app.command("panel open", settle=0.3)
            app.command("panel pin", settle=0.5)
            w = wait_window(app, "pcdeck-panel", 8)
            t = w["title"] if w else None
            return t

        def panel_done():
            app.command("panel pin", settle=0.3)
            app.command("panel close", settle=0.4)

        # ---- 1. 발표 모드 꺼짐 (기본): 이름이 보인다 (대조군)
        have_dash = idle_ok()
        if have_dash:
            app.command("dashboard open home", settle=0.5)
            app.wait_event("dashboard-open generation", timeout=20)
            time.sleep(3)
        else:
            res["skipped_dashboard"] = True
        off1 = {"bar": vis_text(app, "pcdeck-bar")[0], "panel": panel_text()}
        uia_dump([app.pid], out / "uia-ac54-warm.txt")  # Chromium 접근성 트리는 첫 요청 뒤에 만들어진다 - 예열
        time.sleep(3)
        uia_text, rc, err = uia_dump([app.pid], out / "uia-ac54-off.txt")
        off1["uia_names"] = uia_names(uia_text)
        panel_done()
        if have_dash:
            off1["dom"] = dom_snapshot(app)
        res["off_before"] = off1

        # ---- 2. 발표 모드 켬
        n = len(app.events_lines())
        app.command("set presentation_mode=on", settle=0.3)
        app.wait_event("setting-ack key=presentation_mode", timeout=8, since=n)
        time.sleep(7)  # 대시보드가 새로 읽을 시간
        on = {"bar": vis_text(app, "pcdeck-bar")[0], "panel": panel_text()}
        d_on = app.dump()
        on["dump_state"] = d_on.get("state")
        pids = [app.pid]
        uia_text, rc, err = uia_dump(pids, out / "uia-ac54-on.txt")
        on["uia_page_nodes"] = sum(1 for ln in uia_text.splitlines() if "RootWebArea" in ln or "ControlType.Hyperlink" in ln
                                   or "ControlType.DataItem" in ln or "ControlType.Table" in ln)
        on["uia_rc"], on["uia_err"] = rc, err
        on["uia_names"] = uia_names(uia_text)
        on["uia_toplevel"] = [ln for ln in uia_text.splitlines() if ln.startswith("===")]
        panel_done()
        if have_dash:
            on["dom"] = dom_snapshot(app)
        res["on"] = on
        # 알림: danger 는 60초 뒤 pressure_commit. 발표 모드에서는 말풍선이 없어야 한다
        waited = 0
        while time.monotonic() - t_start < 85:
            time.sleep(1)
        d = app.dump()
        res["on_alert_dump"] = [d.get("alert"), d.get("alerts")]
        res["on_bubble_dump"] = d.get("bubble")
        res["on_bubble_window_visible"] = bool(wait_window(app, "pcdeck-bubble", 1))
        res["on_bar_text_after_alert"] = vis_text(app, "pcdeck-bar")[0]

        # ---- 3. 발표 모드 끔: 이름이 다시 보인다
        app.command("set presentation_mode=off", settle=0.3)
        time.sleep(7)
        off2 = {"bar": vis_text(app, "pcdeck-bar")[0], "panel": panel_text()}
        panel_done()
        if have_dash:
            off2["dom"] = dom_snapshot(app)
        off2["bubble_after_off"] = bool(wait_window(app, "pcdeck-bubble", 4))
        d = app.dump()
        off2["bubble_dump_after_off"] = d.get("bubble")
        res["off_after"] = off2

        # ---- 판정
        def texts_of(section):
            ts = [section.get("bar") or "", section.get("panel") or ""]
            dom = section.get("dom")
            if dom:
                ts.append(dom["text"])
                ts.append(dom.get("visible", ""))
                ts.extend(dom["attrs"])
            return ts

        res["hits_off_before"] = name_hits(texts_of(off1))
        res["hits_on_native"] = name_hits([on["bar"] or "", on["panel"] or ""] + on["uia_names"])
        res["hits_on_dom"] = name_hits([on["dom"]["text"], on["dom"]["visible"]] + on["dom"]["attrs"]) if have_dash else None
        res["hits_off_after"] = name_hits(texts_of(off2))
        return res
    finally:
        try:
            if res.get("skipped_dashboard") is False:
                app.command("dashboard close", settle=1.0)
        except Exception:  # noqa: BLE001
            pass
        log(f"ac54 app exit={app.quit()}")
        # 알림 행 확인 (앱 종료 후, 읽기 전용)
        try:
            con = sqlite3.connect(f"file:{(app.home / 'pcdeck.db').as_posix()}?mode=ro", uri=True)
            cols = [r[1] for r in con.execute("PRAGMA table_info(alerts)")]
            rows = con.execute("SELECT * FROM alerts").fetchall()
            res["alerts_rows"] = {"columns": cols, "rows": [list(r) for r in rows]}
            con.close()
        except Exception as exc:  # noqa: BLE001
            res["alerts_rows_error"] = repr(exc)


# ============================================================================================
# AC-44 캡처 제외
# ============================================================================================
BG = (0x0c, 0x0e, 0x16)  # theme::BG — R7-S1 에서 C안 바탕 #0C0E16 로 바뀜(막대·덱·말풍선·카드 같은 값, 예전 #1F2430)


def _cap_region(w):
    r = w["rect"]
    return winlib.capture_rect(*r)


def _measure(vis, base1, base2):
    return {
        "size": [vis[0], vis[1]],
        "diff_vs_hidden": winlib.diff_pixels(vis, base2),
        "noise_hidden_vs_hidden": winlib.diff_pixels(base1, base2),
        "bg_color_pixels_visible": winlib.count_color(vis, BG),
        "bg_color_pixels_hidden": winlib.count_color(base2, BG),
        "area": vis[0] * vis[1],
    }


def _ac44_launch(exe, out, exclude_on):
    extra = [] if exclude_on else []
    app = App(exe, "ac44-" + ("on" if exclude_on else "off"), DANGER).start()
    r = {"capture_exclude": exclude_on}
    try:
        if not exclude_on:
            app.command("set capture_exclude=0", settle=1.0)
        wait_window(app, "pcdeck-bar", 15, want_text="%")
        t0 = time.monotonic()
        bubble = wait_window(app, "pcdeck-bubble", 110)
        r["bubble_seen_after_s"] = round(time.monotonic() - t0)
        time.sleep(1.2)
        bar = app.window("pcdeck-bar")
        bubble = app.window("pcdeck-bubble")
        d = app.dump()
        r["dump_bar_affinity"] = field(d.get("bar", ""), "affinity_readback")
        r["dump_bubble"] = d.get("bubble")
        r["bar_info"] = {k: bar[k] for k in ("rect", "affinity")} if bar else None
        r["bubble_info"] = {k: bubble[k] for k in ("rect", "affinity")} if bubble else None
        cap = {}
        if bar:
            cap["bar_vis"] = _cap_region(bar)
        if bubble and bubble["visible"]:
            cap["bubble_vis"] = _cap_region(bubble)
        # 말풍선 닫고 그 자리의 바탕 (두 번)
        app.command("bubble close", settle=1.2)
        if bubble:
            cap["bubble_b1"] = winlib.capture_rect(*bubble["rect"])
            time.sleep(0.3)
            cap["bubble_b2"] = winlib.capture_rect(*bubble["rect"])
        # 패널
        app.command("panel open", settle=0.5)
        app.command("panel pin", settle=0.6)
        panel = wait_window(app, "pcdeck-panel", 8)
        if panel:
            d = app.dump()
            r["dump_panel"] = d.get("panel")
            r["panel_info"] = {k: panel[k] for k in ("rect", "affinity")}
            cap["panel_vis"] = _cap_region(panel)
        app.command("panel pin", settle=0.3)
        app.command("panel close", settle=1.2)
        if panel:
            cap["panel_b1"] = winlib.capture_rect(*panel["rect"])
            time.sleep(0.3)
            cap["panel_b2"] = winlib.capture_rect(*panel["rect"])
        # 막대 숨기고 바탕
        app.command("bar hide", settle=1.2)
        if bar:
            cap["bar_b1"] = winlib.capture_rect(*bar["rect"])
            time.sleep(0.3)
            cap["bar_b2"] = winlib.capture_rect(*bar["rect"])
        app.command("bar show", settle=0.5)
        for kind in ("bar", "bubble", "panel"):
            if f"{kind}_vis" in cap:
                r[kind] = _measure(cap[f"{kind}_vis"], cap[f"{kind}_b1"], cap[f"{kind}_b2"])
        return r
    finally:
        log(f"ac44 {'on' if exclude_on else 'off'} app exit={app.quit()}")


def ac44(exe, out):
    return {"on": _ac44_launch(exe, out, True), "off": _ac44_launch(exe, out, False),
            "method": "화면 복사 = GetDC(NULL) + BitBlt(SRCCOPY|CAPTUREBLT) + GetDIBits (표준 라이브러리 ctypes). "
                      "창이 보이는 상태(vis)와 창을 숨기거나 닫은 뒤(hidden) 같은 사각형을 복사해 다른 픽셀 수를 센다."}


# ============================================================================================
# AC-01 자동 부분 (WindowFromPoint)
# ============================================================================================
def _points(rect):
    base = clickplan.click_points(Rect(*rect), n=10)
    pts = []
    for p in base:  # 10 x 에 대해 바깥 1·2·3 픽셀 모두
        for k in (1, 2, 3):
            pts.append((p.x, rect[3] + k - 1, k))
    return pts


def _probe(pts, bar_hwnd, bar_pid):
    """각 지점의 최상위 창: (x,y,k,클래스,pid,막대인가)"""
    out = []
    for x, y, k in pts:
        w = winlib.window_at(x, y)
        out.append((x, y, k, w["cls"] if w else None, w["pid"] if w else None, bool(w and (w["hwnd"] == bar_hwnd))))
    return out


def ac01(exe, out):
    res = {"idle_ok_for_tk": idle_ok()}
    app = App(exe, "ac01", NORMAL).start()
    try:
        bar = wait_window(app, "pcdeck-bar", 15, want_text="%")
        rect = bar["rect"]
        res["bar_rect"] = rect
        pts = _points(rect)
        # (1) 그대로: 막대 바깥 30곳이 막대 창이 아닌가
        plain = _probe(pts, bar["hwnd"], app.pid)
        res["plain"] = {"points": len(plain), "bar_hits": sum(1 for p in plain if p[5]),
                        "classes": sorted({str(p[3]) for p in plain})}
        # 안쪽 대조: 알약 가운데는 막대
        cx, cy = (rect[0] + rect[2]) // 2, (rect[1] + rect[3]) // 2
        inside = winlib.window_at(cx, cy)
        res["inside_center_is_bar"] = bool(inside and inside["hwnd"] == bar["hwnd"])
        # (2) 시험 창을 막대 바로 아래에 (R0 clicktest 와 같은 배치)
        if res["idle_ok_for_tk"]:
            from tests.harness.clickwin import Scene
            r = Rect(*rect)
            test_rect = clickplan.test_window_rect(r)
            for control in (False, True):
                scene = Scene(test_rect, clickplan.overlay_rect(test_rect) if control else None)
                try:
                    actual = scene.test.actual_rect()
                    hits = [winlib.window_at(x, y) for x, y, _ in pts]
                    want = (scene.overlay if control else scene.test).hwnd()
                    got = sum(1 for h in hits if h and h["hwnd"] == want)
                    barhit = sum(1 for h in hits if h and h["hwnd"] == bar["hwnd"])
                    res["control_overlay" if control else "with_test_window"] = {
                        "requested_rect": list(test_rect), "actual_rect": list(actual), "points": len(pts),
                        "hit_expected_window": got, "hit_bar": barhit}
                finally:
                    scene.destroy()
                time.sleep(0.5)
        else:
            res["tk_skipped"] = "사용자 유휴 < 60초 - tk 시험 창 생략"
        res["clicks_log_lines"] = len((app.home / "clicks.log").read_text(encoding="utf-8").splitlines())
    finally:
        log(f"ac01 app exit={app.quit()}")

    # (3) 음성 대조군: 막대 자체가 클릭을 삼키는 구조 (--test-wide-window)
    app = App(exe, "ac01-wide", NORMAL + ["--test-wide-window"])
    wres = {}
    try:
        app.proc = subprocess.Popen([app.exe, *app.args], env=app.env, cwd=str(app.home),
                                    stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL)
        t0 = time.monotonic()
        seen = None
        probes = 0
        while time.monotonic() - t0 < 8:
            w = app.window("pcdeck-bar")
            if w and w["visible"]:
                rect = w["rect"]
                # 알약은 보이는 크기인데 창은 더 크다: 알약 아래 바깥 1~3px 가 막대 창을 가리키는가
                pill_bottom = rect[1] + (rect[3] - rect[1]) * 35 // 55  # 125%: 알약 35px, 창 55px (bar/tests.rs)
                pts_w = [(x, pill_bottom + k - 1, k) for x in range(rect[0] + 60, rect[2] - 60, 40) for k in (1, 2, 3)]
                hits = _probe(pts_w, w["hwnd"], app.pid)
                probes += 1
                n = sum(1 for p in hits if p[5])
                if n and seen is None:
                    seen = {"after_ms": round((time.monotonic() - t0) * 1000), "window_rect": rect,
                            "points": len(hits), "bar_hits": n}
                    break
            time.sleep(0.01)
        wres["external_probe_first_detection"] = seen
        wres["probes"] = probes
        line = app.wait_event("hit_test_failed", timeout=10) or app.wait_event("self-check", timeout=1)
        wres["app_self_check_event"] = line
        time.sleep(1.0)
        d = app.dump()
        wres["dump_bar_after"] = d.get("bar")
        w = app.window("pcdeck-bar")
        wres["bar_visible_after_self_check"] = bool(w and w["visible"])
        # 외부 WindowFromPoint 대조: 스스로 숨긴 막대 창을 이 시험이 잠깐(0.3초) 다시 보이게 하고(SW_SHOWNOACTIVATE),
        # 알약 바로 아래 바깥 1~3px 가 막대 창을 가리키는지 본다 -> 넓은 창이 클릭을 삼키는 구조라는 독립 증거
        if w:
            rect = w["rect"]
            pill_bottom = rect[1] + 35  # 125%: 알약 높이 35px (창은 55px)
            pts_w = [(x, pill_bottom + k - 1, k) for x in range(rect[0] + 60, rect[2] - 60, 40) for k in (1, 2, 3)]
            winlib.user32.ShowWindow(w["hwnd"], 4)
            time.sleep(0.3)
            hits = _probe(pts_w, w["hwnd"], app.pid)
            winlib.user32.ShowWindow(w["hwnd"], 0)
            wres["external_probe_after_forced_show"] = {"points": len(hits), "bar_hits": sum(1 for p in hits if p[5]),
                                                        "classes": sorted({str(p[3]) for p in hits})}
        wres["events_hit_test"] = [ln for ln in app.events_lines() if "hit_test" in ln or "selfcheck" in ln.lower()][:8]
    finally:
        log(f"ac01-wide app exit={app.quit()}")
    res["wide_window_control"] = wres
    return res


# ============================================================================================
# F-01.7 전체 화면 양보
# ============================================================================================
def fullscreen(exe, out):
    import ctypes
    import tkinter as tk
    res = {"idle_ok": idle_ok()}
    app = App(exe, "fs", NORMAL).start()
    root = None
    try:
        wait_window(app, "pcdeck-bar", 15, want_text="%")
        sw = ctypes.windll.user32.GetSystemMetrics(0)
        sh = ctypes.windll.user32.GetSystemMetrics(1)
        res["primary_monitor"] = [0, 0, sw, sh]

        def bar_state():
            d = app.dump()
            w = app.window("pcdeck-bar")
            return {"window_visible": bool(w and w["visible"]), "hide": field(d.get("state", ""), "hide"),
                    "fullscreen_last": (d.get("state", "").split("fullscreen_last=", 1) + [""])[1].split(" hotkeys=")[0]}

        res["baseline"] = bar_state()
        if not res["idle_ok"]:
            res["skipped"] = "사용자 유휴 < 60초 - 전체 화면 창 생략"
            return res
        prev_fg = winlib.foreground_hwnd()
        root = tk.Tk()
        root.overrideredirect(True)
        root.geometry(f"{sw}x{sh}+0+0")
        root.configure(bg="#102030")
        root.update()
        hwnd = ctypes.windll.user32.GetAncestor(root.winfo_id(), 2)
        res["fs_window_hwnd"] = hwnd
        res["fg_after_create_is_fs"] = bool(winlib.foreground_hwnd() == hwnd)
        # (a) 우회 명령: R1-T3 와 같은 경로 (전경 창 대신 이 창을 본다)
        app.command(f"fgoverride {hwnd}", settle=0.2)
        for _ in range(5):
            root.update()
            time.sleep(0.5)
        res["fgoverride_fullscreen"] = bar_state()
        app.command("fgoverride off", settle=0.2)
        # (b) 실제 전경 경로: 이 창을 정말 전경으로 올린다
        u = ctypes.windll.user32
        got = False
        for attempt in ("plain", "alt_trick"):
            if attempt == "alt_trick":
                u.keybd_event(0x12, 0, 0, 0)  # ALT 누름/뗌 - 전경 잠금 해제용 관용구 (마우스 아님)
                u.keybd_event(0x12, 0, 2, 0)
            u.SetForegroundWindow(hwnd)
            root.update()
            time.sleep(0.4)
            if winlib.foreground_hwnd() == hwnd:
                got = True
                res["foreground_acquired_by"] = attempt
                break
        res["foreground_acquired"] = got
        if got:
            for _ in range(8):
                root.update()
                time.sleep(0.5)
            res["real_foreground_fullscreen"] = bar_state()
        # (c) 되돌리기: 창을 닫고 막대가 돌아오나
        root.destroy()
        root = None
        if prev_fg:
            u.SetForegroundWindow(prev_fg)
        time.sleep(3.5)
        res["after_fs_closed"] = bar_state()
        # (d) 대조군: 전체 화면이 아닌 큰 창이 전경이면 숨기지 않는다 (모니터보다 작음)
        root = tk.Tk()
        root.overrideredirect(True)
        root.geometry(f"{sw}x{sh - 60}+0+0")
        root.configure(bg="#203010")
        root.update()
        h2 = u.GetAncestor(root.winfo_id(), 2)
        u.SetForegroundWindow(h2)
        for _ in range(7):
            root.update()
            time.sleep(0.5)
        res["control_not_fullscreen"] = dict(bar_state(), foreground_is_control=bool(winlib.foreground_hwnd() == h2))
        root.destroy()
        root = None
        if prev_fg:
            u.SetForegroundWindow(prev_fg)
        return res
    finally:
        if root is not None:
            root.destroy()
        log(f"fullscreen app exit={app.quit()}")


# ============================================================================================
# AC-04 안전 모드 (release 실앱, 종료 코드 86 = --test-crash)
# ============================================================================================
def ac04(exe, out):
    res = {"crash_runs": []}
    app0 = App(exe, "ac04", ["--fake-data=normal", "--no-hotkeys"])  # home 하나를 5번 재사용
    home = app0.home
    env = app0.env

    def launch(extra, wait_bar=True):
        a = App.__new__(App)
        a.exe, a.home, a.env = exe, home, env
        a.args = ["--test-mode", "--fake-data=normal", "--no-hotkeys", *extra]
        a.proc = None
        a._cmd_seq = 0
        a.proc = subprocess.Popen([a.exe, *a.args], env=a.env, cwd=str(home), stdout=subprocess.DEVNULL,
                                  stderr=subprocess.DEVNULL)
        return a

    for i in (1, 2, 3):
        a = launch(["--test-crash"])
        try:
            code = a.proc.wait(timeout=30)
        except subprocess.TimeoutExpired:
            code = "timeout"
        res["crash_runs"].append({"run": i, "exit_code": code})
        time.sleep(0.5)
    # 4번째 시작: 안전 모드
    a4 = launch([])
    time.sleep(4)
    try:
        bar = a4.window("pcdeck-bar")
        res["run4_bar_window_exists"] = bool(bar)
        res["run4_main_window_exists"] = bool(a4.window("pcdeck-main"))
        d = a4.dump()
        res["run4_dump"] = {"safemode": d.get("safemode"), "state": d.get("state"), "bar": d.get("bar")}
        res["run4_events"] = [ln for ln in a4.events_lines() if "safe" in ln.lower()][:6]
        if idle_ok():
            n = len(a4.events_lines())
            a4.command("dashboard open settings", settle=0.5)
            a4.wait_event("dashboard-open generation", timeout=20, since=n)
            time.sleep(3)
            res["run4_dom_before_clear"] = dash_eval(
                a4, "JSON.stringify({status: document.getElementById('safe-status').textContent, "
                    "disabled: document.getElementById('btn-safe-clear').disabled})")
            # 설정의 [해제] 버튼 - 페이지 자체의 click 핸들러 실행 (IF-09 safemode.clear). 실제 마우스는 개발자 수동 확인 몫.
            dash_eval(a4, "document.getElementById('btn-safe-clear').click() || 'clicked'")
            time.sleep(2)
            res["run4_dom_after_clear"] = dash_eval(
                a4, "JSON.stringify({result: document.getElementById('st-safe').textContent})")
            a4.command("dashboard close", settle=1.0)
        else:
            res["dashboard_skipped"] = "사용자 유휴 < 60초 - 대시보드 해제 경로 생략, 트레이 메뉴와 같은 'safemode clear' 로 해제"
            n = len(a4.events_lines())
            a4.command("safemode clear", settle=0.5)
            res["run4_clear_event"] = [ln for ln in a4.events_lines()[n:] if "safe" in ln.lower()][:4]
    finally:
        log(f"ac04 run4 exit={a4.quit()}")
    time.sleep(1)
    # 5번째 시작: 막대가 나온다
    a5 = launch([])
    try:
        t0 = time.monotonic()
        while time.monotonic() - t0 < 15 and not a5.window("pcdeck-bar"):
            time.sleep(0.2)
        b = a5.window("pcdeck-bar")
        res["run5_bar_window_exists"] = bool(b)
        res["run5_bar_visible"] = bool(b and b["visible"])
    finally:
        log(f"ac04 run5 exit={a5.quit()}")
    res["pass"] = (all(r["exit_code"] == 86 for r in res["crash_runs"]) and not res["run4_bar_window_exists"]
                   and res.get("run5_bar_visible", False))
    return res


# ============================================================================================
# AC-30 자식 합산 (대시보드를 열어 웹뷰 자식이 있는 동안의 행)
# ============================================================================================
def ac30child(exe, out, hold_s=140):
    res = {}
    if not idle_ok():
        return {"skipped": "사용자 유휴 < 60초 - 대시보드 생략"}
    app = App(exe, "ac30child", ["--test-harness"]).start()  # 실제 수집기
    try:
        time.sleep(5)
        app.command("dashboard open diagnostics", settle=0.5)
        app.wait_event("dashboard-open generation", timeout=20)
        time.sleep(hold_s)
        res["diag_dom"] = dash_eval(app, "JSON.stringify({t: document.body.textContent.replace(/\\s+/g,' ').slice(0, 600)})")
        app.command("dashboard close", settle=1.0)
        time.sleep(3)
    finally:
        log(f"ac30child app exit={app.quit()}")
    con = sqlite3.connect(f"file:{(app.home / 'pcdeck.db').as_posix()}?mode=ro", uri=True)
    rows = con.execute("SELECT ts_ms, core_private_bytes, child_private_bytes, total_private_bytes, "
                       "private_working_set_bytes, dashboard_open FROM app_self_samples ORDER BY ts_ms").fetchall()
    con.close()
    res["rows"] = [list(r) for r in rows]
    return res


# ============================================================================================
# AC-49 정상 환경 실앱 (E1 간격 10초 + 5종 컬럼). 카운터 실패 주입은 앱에 경로가 없어 core 시험(별도)으로 증거.
# ============================================================================================
def ac49real(exe, out, run_s=80):
    app = App(exe, "ac49real", ["--test-harness"]).start()  # 실제 수집기
    res = {}
    try:
        n = len(app.events_lines())
        app.command("set sample_interval_sec=10", settle=0.3)  # E1 기간 설정 (IF-08 경로: 저장 -> 수집기 ack)
        res["ack_line"] = app.wait_event("setting-ack key=sample_interval_sec", timeout=10, since=n)
        time.sleep(run_s)
    finally:
        log(f"ac49real app exit={app.quit()}")
    con = sqlite3.connect(f"file:{(app.home / 'pcdeck.db').as_posix()}?mode=ro", uri=True)
    cols = ["page_input_per_sec", "disk_queue_length", "gpu_util_percent", "net_recv_bytes_per_sec", "net_sent_bytes_per_sec"]
    ts = [r[0] for r in con.execute("SELECT ts_ms FROM resource_samples ORDER BY ts_ms")]
    res["rows"] = len(ts)
    res["gaps_s"] = [round((b - a) / 1000, 1) for a, b in zip(ts, ts[1:])]
    res["non_null"] = {c: con.execute(f"SELECT COUNT({c}) FROM resource_samples").fetchone()[0] for c in cols}
    res["capability_probe"] = [r[0] for r in con.execute("SELECT detail_json FROM event_log WHERE kind='capability_probe'")]
    st = con.execute("SELECT value, applied_at_ms, applied_by FROM settings WHERE setting_key='sample_interval_sec'").fetchone()
    res["setting_row"] = list(st) if st else None
    con.close()
    return res


# ============================================================================================
# S-8b 자동 부분: 실제 배율은 바꾸지 않고 앱에 DPI 변경 메시지를 주입 (시험 명령 `dpi <n>`, `display`)
# ============================================================================================
def dpi(exe, out):
    sys.path.insert(0, str(pathlib.Path(__file__).parent))
    import snap
    app = App(exe, "dpi", NORMAL).start()
    res = {"steps": []}
    try:
        app.command("set capture_exclude=0", settle=1.0)
        order = [("start(120=125%)", None), ("dpi 96 (100%)", 96), ("dpi 144 (150%)", 144), ("dpi 120 (125%)", 120),
                 ("dpi 96 (100%)", 96), ("dpi 120 (125%)", 120), ("display (모니터 변경)", "display")]
        for label, v in order:
            if v is not None:
                app.command("display" if v == "display" else f"dpi {v}", settle=2.0)
            time.sleep(0.8)
            d = app.dump()
            b = d.get("bar", "")
            w = app.window("pcdeck-bar")
            png = None
            if w and w["visible"]:
                png = str(out / f"dpi-{len(res['steps'])}.png")
                snap.shot(w, png)
            res["steps"].append({
                "label": label, "window_rect": w["rect"] if w else None,
                "rect_ok": field(b, "rect") == field(b, "expected"),
                "region_ok": field(b, "rgn_box") == field(b, "expected_box"),
                "rgn_type": field(b, "rgn_type"), "dpi_state": field(b, "dpi_state"), "window_dpi": field(b, "window_dpi"),
                "selfcheck": b.split("selfcheck=", 1)[1].split(" redraws=")[0] if "selfcheck=" in b else None,
                "wintext": w["title"] if w else None, "png": png})
        s = res["steps"]
        res["roundtrip_same_as_start"] = (s[0]["window_rect"] == s[3]["window_rect"] == s[5]["window_rect"]
                                          and s[1]["window_rect"] == s[4]["window_rect"])
        res["fit_log"] = [ln for ln in app.events_lines() if "fit" in ln.lower() or "overflow" in ln.lower()][:6]
        res["pass"] = (all(x["rect_ok"] and x["region_ok"] for x in s) and res["roundtrip_same_as_start"]
                       and all(x["selfcheck"] == "Some(Pass)" for x in s))
    finally:
        log(f"dpi app exit={app.quit()}")
    return res


FUNCS = {"dpi": dpi, "ac49real": ac49real, "ac02": ac02, "ac54": ac54, "ac44": ac44, "ac01": ac01, "fullscreen": fullscreen, "ac04": ac04,
         "ac30child": ac30child}


def main():
    exe, out = sys.argv[1], pathlib.Path(sys.argv[2])
    out.mkdir(parents=True, exist_ok=True)
    names = sys.argv[3:]
    if names == ["all"]:
        names = list(FUNCS)
    for name in names:
        log(f"=== {name} 시작 (사용자 유휴 {winlib.user_idle_seconds():.0f}초)")
        t0 = time.time()
        try:
            r = FUNCS[name](exe, out)
        except Exception as exc:  # noqa: BLE001
            import traceback
            r = {"error": repr(exc), "trace": traceback.format_exc()[-1500:]}
        r["_elapsed_s"] = round(time.time() - t0, 1)
        winlib.write_json(out / f"{name}.json", r)
        log(json.dumps(r, ensure_ascii=False, indent=1, default=str)[:3500])


if __name__ == "__main__":
    main()
