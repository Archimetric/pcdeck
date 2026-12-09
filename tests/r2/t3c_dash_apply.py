"""R2-T3c 실앱 시험: 대시보드에서 미리보기 → [적용] → 막대·패널 갱신 → 기록의 [되돌리기]·[다시 실행], 적용 중 조회 응답 시간,
전원 계획 목록, 안전 모드에서 대시보드 모드 명령 거부.

사용 (저장소 루트에서): python -I tests/r2/t3c_dash_apply.py [--exe <pcdeck.exe>] [--out <결과.json>] [--only main|safe]
    준비: `cargo build --release -p pcdeck` + `cargo test -p pcdeck-core --no-run`(시험 창 프로그램 원본)

안전 장치 (tests/r2/common.py 머리말):
- 대상은 이 스크립트가 띄운 시험 창 프로그램(pcdeck-fixture-*.exe, 사본 이름이 매번 유일)뿐. [적용] 을 누르기 전에 같은 모드의
  IF-09 미리보기 대상이 전부 그 프로그램이고 번호가 이 스크립트가 띄운 번호인지 확인한다 — 아니면 누르지 않고 멈춘다.
- 실제 마우스를 쓰지 않는다: 페이지의 단추는 `dashboard eval` 로 누르고, 막대·패널은 제어 명령으로 읽는다.
- 시험 프로그램은 정지 파일로 스스로 끝난다. pcdeck 는 quit 로 끝낸다. 강제 종료하지 않는다.
"""
import argparse
import json
import pathlib
import statistics
import sys
import time

REPO = pathlib.Path(__file__).resolve().parents[2]
if str(REPO) not in sys.path:
    sys.path.insert(0, str(REPO))
from tests.r1 import winlib  # noqa: E402
from tests.r1.winlib import App  # noqa: E402
from tests.r2 import common  # noqa: E402
from tests.r2.common import TEMP, Checks, Dash, pids_of  # noqa: E402

common.setup_utf8()
C = Checks()
check = C.check


def wintext(lines, prefix):
    for line in lines.values() if isinstance(lines, dict) else lines:
        if prefix in line and "wintext=" in line:
            return line.split("wintext=", 1)[1]
    return None


def mode_dump(app):
    n = len(app.events_lines())
    app.command("mode dump", settle=0.3)
    return app.wait_event("dump modes ", timeout=8, since=n) or ""


def scenario_main(exe, report):
    tag = common.stamp()
    fx = common.Fixtures("t3c-" + tag)
    app = App(exe, "r2-t3c-dash", ["--test-harness", "--no-hotkeys"]).start()
    dash = Dash(app)
    report["home"] = str(app.home)
    try:
        dlg, ob1, ob2 = fx.new_name("dialog", 1), fx.new_name("obey", 1), fx.new_name("obey", 2)
        pids = []
        for n in (dlg, ob1, ob2):
            pids += fx.launch(n)
        report["fixtures"] = [dlg, ob1, ob2]
        app.command("dashboard open modes", settle=0.5)
        check("대시보드 열림", app.wait_event("dashboard-page-loaded", timeout=20) is not None)
        ok, _ = dash.wait_js("document.querySelectorAll('#modes-list .mode-row').length>=3", True, timeout=30)
        check("작업 모드 탭", ok)

        # ---- 대시보드 저장 → 막대·패널 쪽 목록 갱신 (ⓓ5) ----
        items = [common.close_item(dlg), common.close_item(ob1), common.close_item(ob2, "ask")]
        saved = dash.call("modes.save", {"preset": {"name": "T3c 시험", "kind": "custom", "items": items}})
        check("대시보드에서 모드 저장", "ok" in saved, saved)
        pid = saved["ok"]["id"]
        time.sleep(1.5)
        line = mode_dump(app)
        check("저장 뒤 막대·패널 쪽 모드 목록에 새 모드 (modes_changed_elsewhere)", "T3c 시험" in line, line[:300])
        check("events.log 에 대시보드 자기 엔진 없음", "dashboard-mode-engine source=own" not in app.events_text())

        # ---- 미리보기 (안전 확인) ----
        pv = dash.call("modes.preview", {"preset_id": pid})
        ok_targets, names = common.targets_are_fixtures(pv.get("ok", {}).get("plan", {}).get("actions", []), pids)
        report["preview_targets"] = names
        if not check("미리보기 대상 = 이 스크립트가 띄운 시험 창 프로그램 3개뿐", ok_targets and len(names) == 3, names):
            return
        dash.ev("PC.main.show('modes');1")
        dash.wait_js("!!document.querySelector('#modes-list .mode-row[data-preset=\"%d\"] .preview-btn')" % pid, True, timeout=15)
        dash.ev("document.querySelector('#modes-list .mode-row[data-preset=\"%d\"] .preview-btn').click();1" % pid)
        ok, _ = dash.wait_js("!!document.getElementById('btn-preview-apply')", True, timeout=30)
        body = dash.ev("document.getElementById('mode-preview-body').textContent")
        check("미리보기 카드에 [적용] + 실행 없음 안내 + 닫기 경고", ok and "아직 아무것도 실행하지 않았습니다" in str(body) and common.CLOSE_WARNING in str(body), body)

        # ---- [적용] + 적용 중 조회 응답 시간 (ⓑ) ----
        app.command("panel open", settle=0.5)
        app.command("panel pin", settle=0.3)
        # 페이지 안에서 modes.runs 를 쉬지 않고 연달아 부르며 왕복 시간을 잰다(계획 판정 구간 포함) — [적용] 과 같은 eval 에서 시작
        t0 = time.monotonic()
        dash.ev("window.__lat=[];window.__busy=0;window.__stop=false;(async function(){while(!window.__stop){"
                "const t=performance.now();try{const r=await PC.bridge.call('modes.runs',{limit:5},20000);"
                "if(r.busy_run!==null)window.__busy++;}catch(e){window.__lat.push(-1);continue;}"
                "window.__lat.push(performance.now()-t);}})();"
                "document.getElementById('btn-preview-apply').click();1")
        while time.monotonic() - t0 < 60:
            title = dash.ev("document.getElementById('mode-preview-title').textContent")
            if "적용 결과" in str(title):
                break
            time.sleep(0.5)
        apply_s = time.monotonic() - t0
        lat = dash.ev("window.__stop=true;JSON.stringify({lat:window.__lat,busy:window.__busy})") or {}
        samples = [x for x in lat.get("lat", []) if x >= 0]
        errors = len([x for x in lat.get("lat", []) if x < 0])
        report["apply_seconds"] = round(apply_s, 1)
        report["read_latency_ms_during_apply"] = {
            "n": len(samples), "errors": errors, "busy_samples": lat.get("busy"),
            "max": round(max(samples), 1) if samples else None,
            "p50": round(statistics.median(samples), 1) if samples else None,
            "p99": round(sorted(samples)[int(len(samples) * 0.99) - 1], 1) if len(samples) >= 100 else None,
        }
        check("적용 중 modes.runs 조회가 계속 답함 (오류 0, 최대 < 300 ms)", len(samples) >= 20 and errors == 0 and max(samples) < 300,
              report["read_latency_ms_during_apply"])
        check("적용 중 busy_run 이 보임", (lat.get("busy") or 0) > 0)
        res = dash.ev("document.getElementById('mode-preview-body').textContent")
        report["apply_result_text"] = res
        check("적용 결과: 성공 2 · 거부 1 · 실패 0 · 건너뜀 0 + 직접 확인", "성공 2 · 거부 1 · 실패 0 · 건너뜀 0" in str(res) and "직접 확인" in str(res), res)
        check("저장 묻는 시험 프로그램은 살아 있음(강제 종료 없음), 나머지 둘은 닫힘", bool(pids_of(dlg)) and not pids_of(ob1) and not pids_of(ob2))
        lines = app.dump()
        bar = wintext(lines, "dump bar ")
        report["bar_after_apply"] = bar
        check("막대 갱신: 'T3c 시험 모드 N분' + 직접 확인", bool(bar) and "T3c 시험 모드" in bar and "직접 확인" in bar, bar)
        panel = wintext(lines, "dump panel ")
        check("패널 갱신: [되돌리기]", bool(panel) and "되돌리기" in panel, panel)
        app.command("panel close", settle=0.3)

        # ---- 기록의 [되돌리기] (ⓐ1 요약 숫자) ----
        fx.stop(dlg)
        run = dash.call("modes.runs", {"limit": 5})["ok"]["runs"][0]
        rid = run["run_id"]
        dash.ev("PC.modes.refresh(true);1")
        dash.wait_js("!!document.querySelector('#runs-body tr[data-run=\"%d\"] .run-revert')" % rid, True, timeout=15)
        dash.ev("document.querySelector('#runs-body tr[data-run=\"%d\"] .run-revert').click();1" % rid)
        ok, st = dash.wait_js("document.getElementById('modes-list-status').textContent.indexOf('되돌렸습니다')>=0", True, timeout=60)
        st = dash.ev("document.getElementById('modes-list-status').textContent")
        report["revert_status"] = st
        check("되돌리기 요약: 성공 1 · 거부 0 · 실패 0 · 건너뜀 1 · 물어봄 1 (예전 결함이면 성공 2)", ok and "성공 1 · 거부 0 · 실패 0 · 건너뜀 1 · 물어봄 1" in str(st), st)
        time.sleep(1.5)
        check("relaunch 항목(obey-1) 다시 실행됨", bool(pids_of(ob1)))
        check("ask 항목(obey-2)은 아직 실행 안 함", not pids_of(ob2))
        lines = app.dump()
        bar = wintext(lines, "dump bar ")
        check("막대에서 모드 자리 사라짐", bool(bar) and "T3c 시험 모드" not in bar, bar)

        # ---- [다시 실행] (ask 항목) ----
        dash.wait_js("!!document.querySelector('#runs-body tr[data-run=\"%d\"] .run-relaunch')" % rid, True, timeout=15)
        dash.ev("document.querySelector('#runs-body tr[data-run=\"%d\"] .run-relaunch').click();1" % rid)
        ok, _ = dash.wait_js("document.getElementById('modes-list-status').textContent.indexOf('다시 실행했습니다')>=0", True, timeout=30)
        time.sleep(1.5)
        check("[다시 실행] → obey-2 실행됨", ok and bool(pids_of(ob2)))
        runs = dash.call("modes.runs", {"limit": 5})["ok"]["runs"]
        rv = next(r for r in runs if r["run_id"] == rid)["revert"]
        report["revert_after_relaunch"] = rv["text_ko"]
        check("다시 실행한 항목은 성공으로 (물어봄 사라짐)", rv["text_ko"] == "성공 2 · 거부 0 · 실패 0 · 건너뜀 1" and rv["ask_user"] == [], rv["text_ko"])
        n_btn = dash.ev("document.querySelectorAll('#runs-body .run-relaunch').length")
        check("[다시 실행] 단추 사라짐", n_btn == 0, n_btn)

        # ---- 전원 계획 목록 (ⓔ) ----
        pp = dash.call("modes.power_plans")
        report["power_plans"] = pp.get("ok")
        ok_pp = "ok" in pp and len(pp["ok"]["plans"]) >= 1 and all(p.get("name") for p in pp["ok"]["plans"])
        if ok_pp and len(pp["ok"]["plans"]) < 2:
            check("전원 계획 1개 → 고를 수 없음 + 안내 (이름 읽힘)", not pp["ok"]["selectable"] and "1개뿐" in (pp["ok"]["message_ko"] or ""), pp)
        else:
            check("전원 계획 2개 이상 → 고를 수 있음 (이름 읽힘)", ok_pp and pp["ok"]["selectable"], pp)

        ev_text = app.events_text()
        check("events.log 에 다리 오류 없음", "dashboard-reply-failed" not in ev_text and "dashboard-mode-reply-dropped" not in ev_text)
        report["mode_job_lines"] = [ln for ln in ev_text.splitlines() if "mode-job-done" in ln and ("apply" in ln or "revert" in ln or "relaunch" in ln)]
        app.command("dashboard close", settle=1.0)
    finally:
        try:
            fx.stop_all()
        finally:
            report["exit_main"] = app.quit()


def scenario_safe(exe, report):
    """3분 안에 3번 비정상 종료(--test-crash, 종료 코드 86) → 4번째 시작은 안전 모드. 대시보드 모드 명령이 모두 거부된다."""
    first = App(exe, "r2-t3c-safe", ["--fake-data=normal", "--no-hotkeys"])
    codes = []
    for _ in range(3):
        a = App.__new__(App)
        a.exe, a.home, a.env = first.exe, first.home, first.env
        a.args = ["--test-mode", "--fake-data=normal", "--no-hotkeys", "--test-crash"]
        a.start(ready=None)
        try:
            codes.append(a.proc.wait(timeout=30))
        except Exception as e:  # noqa: BLE001
            codes.append(str(e))
        time.sleep(0.5)
    report["safe_crash_codes"] = codes
    check("--test-crash 3번 (종료 코드 86)", codes == [86, 86, 86], codes)
    since = len(first.events_lines())  # 앞의 비정상 종료 3번은 보통 시작이라 엔진을 띄웠다 — 4번째 시작 뒤 줄만 본다
    app = first.start(ready=None)
    dash = Dash(app)
    try:
        check("4번째 시작 = 안전 모드", app.wait_event("safe-mode active", timeout=20) is not None)
        app.command("dashboard open modes", settle=0.5)
        check("안전 모드에서도 대시보드 열림", app.wait_event("dashboard-page-loaded", timeout=20) is not None)
        out = {}
        for cmd, args in [("modes.list", None), ("modes.power_plans", None), ("modes.preview", {"preset_id": 1}),
                          ("modes.apply", {"preset_id": 1, "preview_token": "x"}), ("modes.revert", {"run_id": 1})]:
            r = dash.call(cmd, args)
            out[cmd] = r.get("err")
            check("안전 모드: %s 거부 (LOCAL_REFUSED, 안전 모드 안내)" % cmd,
                  isinstance(r.get("err"), dict) and r["err"].get("code") == "LOCAL_REFUSED" and "안전 모드" in r["err"].get("message_ko", ""), r)
        report["safe_mode_replies"] = out
        text = "\n".join(app.events_lines()[since:])
        check("안전 모드: 대시보드가 자기 엔진을 만들지 않음", "dashboard-mode-engine" not in text and "mode-engine started" not in text
              and "mode-engine not started" in text, text[-600:])
        app.command("dashboard close", settle=1.0)
    finally:
        report["exit_safe"] = app.quit()


def main():
    ap = argparse.ArgumentParser(description=__doc__.splitlines()[0])
    ap.add_argument("--exe", default=str(common.release_exe()))
    ap.add_argument("--out", default=str(TEMP / f"pcdeck-r2-t3c-dash-apply-{common.stamp()}.json"))
    ap.add_argument("--only", choices=["main", "safe"])
    a = ap.parse_args()
    report = {}
    try:
        if a.only in (None, "main"):
            scenario_main(a.exe, report)
        if a.only in (None, "safe"):
            scenario_safe(a.exe, report)
    finally:
        p, f = C.summary()
        report["results"], report["pass"], report["fail"] = C.results, p, f
        pathlib.Path(a.out).write_text(json.dumps(report, ensure_ascii=False, indent=1), encoding="utf-8")
        print("PASS %d / FAIL %d -> %s" % (p, f, a.out))
    return 0 if C.summary()[1] == 0 else 1


if __name__ == "__main__":
    winlib.setup_utf8()
    sys.exit(main())
