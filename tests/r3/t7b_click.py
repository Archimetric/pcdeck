"""R3-T7b 실제 마우스(SendInput) clicktest - 저장공간 탭 대화상자와 저장공간 알림 말풍선 링크.

  python -I -X utf8 tests/r3/t7b_click.py [--min-idle 15] [--max-wait 600]

안전 장치(오버레이 플레이북 규칙 + R2c clicktest 방식):
  - 클릭마다 직전에 목표 점의 WindowFromPoint -> GA_ROOT 가 **이 시험이 띄운 pcdeck 창**(대시보드/말풍선)인지 확인. 아니면 누르지 않는다.
  - 사용자가 최근 --min-idle 초 안에 입력했으면 기다린다(최대 --max-wait). 끝까지 쓰고 있으면 실제 클릭 없이 "미실행".
  - 시험이 끝나면 커서를 처음 자리로 되돌린다.

A. 대시보드 저장공간 탭(전부 실제 마우스): [스캔] -> 미리 체크된 항목으로 [정리 미리보기] -> [실행 확인…] -> 대화상자 [취소]
   -> 대화상자가 DOM 에서 빠짐 -> [홈] 탭 단추 실제 클릭이 먹음 -> [저장공간] 탭 단추 실제 클릭이 먹음 (정리 실행은 하지 않는다)
B. 저장공간 알림 말풍선: 다리(IF-09)로 작업 폴더 1개를 시험 보관함에 격리 -> 격리본 파일 하나에 1바이트 덧붙여 변조(시험 트리 안)
   -> 시험 제어 `storage check`(24시간 예약 점검과 같은 길) -> ledger_mismatch 말풍선 -> [저장공간 열기] 실제 클릭
   -> 대시보드가 #storage 로 열림 · 말풍선 닫힘 · 원장 행은 그대로(링크는 여는 것뿐)
"""
import argparse
import pathlib
import sys
import time

sys.path.insert(0, str(pathlib.Path(__file__).resolve().parents[2]))
from tests.harness import winmouse  # noqa: E402
from tests.r3.t7b_common import (Checks, call, client_origin, dpi_of, mask, new_tree, open_dash, quit_app, save, setup_utf8,  # noqa: E402
                                 start_app, user_idle_seconds, wait_job_idle, windows_of, write_file)


class NotRun(Exception):
    pass


def px(dpi, dip):
    return int(round(dip * dpi / 96.0))


class Mouse:
    def __init__(self, min_idle, max_wait):
        self.min_idle, self.max_wait = min_idle, max_wait
        self.vs = winmouse.virtual_screen()
        self.home_pos = winmouse.cursor_pos()
        self.log = []
        self.idle_waited = 0.0

    def wait_idle(self):
        t0 = time.monotonic()
        # 시험 자신이 보낸 입력도 유휴 시간을 0 으로 만들므로, 직전 클릭 뒤 2초 안이면 사람 입력으로 보지 않는다
        while user_idle_seconds() < self.min_idle and (time.monotonic() - getattr(self, "last_click", 0)) > self.min_idle + 2:
            if time.monotonic() - t0 > self.max_wait:
                raise NotRun("사용자가 %d초 동안 계속 입력 중 - 실제 클릭을 하지 않음" % self.max_wait)
            time.sleep(2)
        self.idle_waited += time.monotonic() - t0

    def click(self, x, y, want_hwnd, label):
        self.wait_idle()
        root = winmouse.root_hwnd_at(x, y)
        ok = bool(root) and int(root) == int(want_hwnd)
        entry = {"label": label, "pt": "(%d,%d)" % (x, y), "root_is_target": ok, "root_class": winmouse.window_class(root) if root else None}
        self.log.append(entry)
        if not ok:
            raise NotRun("목표 점(%s) 위 최상위 창이 시험 창이 아님(%s) - 누르지 않음" % (label, entry["root_class"]))
        winmouse.move_exact(x, y, self.vs)
        winmouse.click_left()
        self.last_click = time.monotonic()
        time.sleep(0.4)

    def restore(self):
        winmouse.restore_cursor(self.home_pos[0], self.home_pos[1], self.vs)


def dash_hwnd(app):
    for w in windows_of([app.pid]):
        if w["cls"] == "pcdeck-dashboard" and w["visible"]:
            return w["hwnd"]
    return None


def el_point(d, hwnd, js_el):
    """js_el = 요소를 돌려주는 JS 식. 화면 물리 좌표(가운데)."""
    r = d.ev("JSON.stringify((function(){var e=%s;if(!e)return null;e.scrollIntoView({block:'center'});var r=e.getBoundingClientRect();"
             "return {x:r.left+r.width/2,y:r.top+r.height/2,w:r.width,h:r.height,dpr:devicePixelRatio,dis:!!e.disabled};})())" % js_el)
    if not isinstance(r, dict):
        return None
    ox, oy = client_origin(hwnd)
    return int(round(ox + r["x"] * r["dpr"])), int(round(oy + r["y"] * r["dpr"])), r


def click_el(M, d, hwnd, js_el, label):
    winmouse.raise_window(hwnd)
    time.sleep(0.3)
    pt = el_point(d, hwnd, js_el)
    if pt is None:
        raise NotRun("요소 없음: %s" % label)
    M.click(pt[0], pt[1], hwnd, label)
    return pt


def part_a(C, M, app, d, rep):
    check = C.check
    hwnd = dash_hwnd(app)
    check("A: 대시보드 창 찾음", hwnd is not None)
    if hwnd is None:
        raise NotRun("대시보드 창 없음")
    click_el(M, d, hwnd, "document.getElementById('stor-scan-rules')", "[스캔]")
    ok, _ = d.wait_js("document.getElementById('stor-result-card').hidden===false&&document.getElementById('stor-progress').textContent===''&&PC.storItems.scanId()!==null", True, timeout=60)
    check("A: 실제 클릭 [스캔] -> 결과 카드", ok)
    checked = d.ev("document.querySelectorAll('#stor-item-list input.stor-check:checked').length")
    rep["prechecked"] = checked
    check("A: 미리 체크된 항목(직접 삭제 추천) 1개 이상", isinstance(checked, int) and checked >= 1, checked)
    click_el(M, d, hwnd, "document.getElementById('stor-preview-btn')", "[정리 미리보기]")
    ok, _ = d.wait_js("document.getElementById('stor-preview-card').hidden", False, timeout=30)
    check("A: 실제 클릭 [정리 미리보기] -> 미리보기 카드", ok)
    go_text = d.ev("document.getElementById('stor-prev-go').textContent")
    rep["go_text"] = go_text
    click_el(M, d, hwnd, "document.getElementById('stor-prev-go')", "[실행 확인…]")
    ok, n = d.wait_js("document.querySelectorAll('dialog').length", 1, timeout=10)
    open_state = d.ev("JSON.stringify({open:!!(document.querySelector('dialog')&&document.querySelector('dialog').open),modal:document.querySelector('dialog')?document.querySelector('dialog').matches(':modal'):null})")
    rep["dialog_open"] = open_state
    check("A: 실제 클릭 [%s] -> 대화상자 1개 열림" % go_text, ok, (n, open_state))
    click_el(M, d, hwnd, "Array.from(document.querySelectorAll('dialog button')).filter(function(b){return b.textContent==='취소';})[0]", "대화상자 [취소]")
    ok, got = d.wait_js("document.querySelectorAll('dialog').length+'|'+document.getElementById('stor-dialog-host').children.length", "0|0", timeout=10)
    check("A: 실제 클릭 [취소] -> 대화상자가 DOM 에서 빠짐(host 비어 있음)", ok, got)
    # 대화상자를 닫은 뒤 화면 안 단추가 가려지지 않았는지(elementFromPoint) - 플레이북 규칙 4
    blocked = d.ev("(function(){var t=Array.from(document.querySelectorAll('nav.tabs button'));var b=t.filter(function(e){var r=e.getBoundingClientRect();"
                   "var top=document.elementFromPoint(r.left+r.width/2,r.top+r.height/2);return top&&!e.contains(top);});return JSON.stringify({tabs:t.length,blocked:b.length});})()")
    rep["tabs_blocked"] = blocked
    check("A: 탭 단추를 가린 요소 0", isinstance(blocked, dict) and blocked.get("blocked") == 0 and blocked.get("tabs", 0) >= 6, blocked)
    click_el(M, d, hwnd, "document.getElementById('tab-home')", "[홈] 탭")
    ok, _ = d.wait_js("document.getElementById('panel-home').hidden+'|'+document.getElementById('panel-storage').hidden", "false|true", timeout=10)
    check("A: 대화상자를 닫은 뒤 [홈] 탭 실제 클릭이 먹음", ok)
    click_el(M, d, hwnd, "document.getElementById('tab-storage')", "[저장공간] 탭")
    ok, _ = d.wait_js("document.getElementById('panel-storage').hidden", False, timeout=10)
    check("A: 이어서 [저장공간] 탭 실제 클릭도 먹음", ok)


def part_b(C, M, app, d, rep, keep, vault):
    check = C.check
    k, s = call(d, "storage.scan", {"scope": "rules"})
    wait_job_idle(d, 120)
    k, items = call(d, "storage.items", {"scan_id": s["scan_id"], "offset": 0, "limit": 500})
    ids = [i["id"] for i in items["items"] if i["proposed_action"] == "quarantine"]
    k, pv = call(d, "storage.preview", {"scan_id": s["scan_id"], "item_ids": ids})
    call(d, "storage.execute", {"token": pv["token"]})
    wait_job_idle(d, 120)
    k, ql = call(d, "quarantine.list", {"offset": 0, "limit": 10})
    row = ql["rows"][0] if k == "ok" and ql.get("rows") else None
    check("B: 다리로 격리 1건(source_removed)", row is not None and row["state"] == "source_removed", row and row["state"])
    if row is None:
        raise NotRun("격리 실패")
    payload = pathlib.Path(row["display_quarantine_path"])
    victim = sorted(p for p in payload.rglob("*") if p.is_file())[0]
    with open(victim, "ab") as f:  # 시험 트리 안 격리본 - 1바이트 덧붙임(변조)
        f.write(b"x")
    rep["tampered"] = mask(victim)
    app.command("dashboard close", settle=1.5)
    n0 = len(app.events_lines())
    app.command("storage check", settle=0.5)
    ln = app.wait_event("storage-alert rule=ledger_mismatch", timeout=60, since=n0)
    check("B: storage check -> ledger_mismatch 알림 사건", ln is not None, app.events_text()[-600:])
    if ln is None:
        raise NotRun("ledger_mismatch 알림이 안 생김")
    time.sleep(1.5)
    bub = [w for w in windows_of([app.pid]) if w["cls"] == "pcdeck-bubble" and w["visible"]]
    check("B: 말풍선 창이 보임", len(bub) == 1, bub)
    if not bub:
        raise NotRun("말풍선 없음")
    b = bub[0]
    l, t, r, btm = b["rect"]
    dpi = dpi_of(b["hwnd"])
    h = btm - t
    pad = px(dpi, 12.0)
    x = l + pad + px(dpi, 40.0)
    y = t + h - pad // 2 - px(dpi, 22.0) // 2
    rep["bubble"] = {"w": r - l, "h": h, "dpi": dpi, "wintext": b["title"]}
    check("B: 말풍선 글자에 [저장공간 열기] 링크", "저장공간 열기" in (b["title"] or ""), b["title"])
    n1 = len(app.events_lines())
    M.click(x, y, b["hwnd"], "말풍선 [저장공간 열기]")
    opened = app.wait_event("dashboard-open", timeout=20, since=n1)
    check("B: 실제 클릭 [저장공간 열기] -> 대시보드 열림", opened is not None, app.events_text()[-600:])
    from tests.r3.t7b_common import Dash
    d2 = Dash(app)
    ok, _ = d2.wait_js("document.getElementById('panel-storage')&&document.getElementById('panel-storage').hidden", False, timeout=25)
    check("B: 대시보드가 #storage 탭으로 열림", ok)
    still = [w for w in windows_of([app.pid]) if w["cls"] == "pcdeck-bubble" and w["visible"]]
    check("B: 말풍선 닫힘", not still, still)
    k, ql2 = call(d2, "quarantine.list", {"offset": 0, "limit": 10})
    row2 = ql2["rows"][0] if k == "ok" and ql2.get("rows") else None
    rep["ledger_after"] = row2 and {"state": row2["state"], "note": row2["note"]}
    check("B: 링크는 여는 것뿐 - 원장 행 상태 그대로(source_removed)", row2 is not None and row2["state"] == "source_removed", rep["ledger_after"])
    return d2


def main():
    ap = argparse.ArgumentParser()
    ap.add_argument("--min-idle", type=float, default=15)
    ap.add_argument("--max-wait", type=float, default=600)
    a = ap.parse_args()
    setup_utf8()
    winmouse.set_dpi_aware()
    C = Checks()
    rep = {"not_run": None}
    tree = new_tree("click")
    write_file(tree / "profile" / "AppData" / "Local" / "Temp" / "old.tmp", 200 * 1024, old_days=40)
    keep = tree / "profile" / "보관대상"
    for i in range(5):
        write_file(keep / ("f%d.bin" % i), 50 * 1024)
    vault = tree / "vault"
    vault.mkdir()
    rep["tree"] = mask(tree)
    M = Mouse(a.min_idle, a.max_wait)
    app = start_app("r3-t7b-click", ["--storage-test-tree=%s" % tree])
    try:
        d, ok = open_dash(app)
        C.check("대시보드 #storage 열림", ok)
        call(d, "config.set", {"key": "quarantine_root", "value": str(vault)})
        call(d, "storage.rule_add", {"path": str(keep), "category": "work_folder"})
        try:
            part_a(C, M, app, d, rep)
        except NotRun as e:
            rep["not_run"] = "A: %s" % e
            print("미실행", rep["not_run"])
        try:
            part_b(C, M, app, d, rep, keep, vault)
        except NotRun as e:
            rep["not_run_b"] = "B: %s" % e
            print("미실행", rep["not_run_b"])
        app.command("dashboard close", settle=1.0)
    finally:
        M.restore()
        code = quit_app(app)
        rep["exit"] = code
        C.check("pcdeck 정상 종료(코드 0)", code == 0, code)
        rep["clicks"] = M.log
        rep["idle_waited_s"] = round(M.idle_waited, 1)
    p, f = C.summary()
    rep["pass"], rep["fail"], rep["results"] = p, f, C.results
    out = save("click", rep)
    print("clicktest PASS %d / FAIL %d (실제 클릭 %d번) -> %s" % (p, f, len(M.log), mask(out)))
    return 0 if f == 0 and not rep.get("not_run") and not rep.get("not_run_b") else 1


if __name__ == "__main__":
    sys.exit(main())
