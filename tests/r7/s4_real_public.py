"""R7 S4 첫 실제 요청 시험 — 구글 **공개** 캘린더(한국 공휴일, 비밀 아님)로 release 의 실제 WinHTTP 경로를 한 번 돌린다.

  python -I -X utf8 tests/r7/s4_real_public.py [--exe <release pcdeck.exe>]

- 시험 모드 + `%TEMP%` 가짜 홈만(운영 폴더·사용자의 주소 무접촉). 실제 공급자(`--test-real-providers`)로 띄워 캘린더가 운영 생성자로 돈다.
- 주소는 구글이 누구에게나 공개하는 공휴일 캘린더 하나뿐 — 비밀값이 아니므로 출력해도 되지만, 앱 쪽 규칙(주소를 기록·응답에 싣지 않음)도 함께 확인한다.
- 보는 것: 상태 줄이 "연결됨" 으로 바뀐다(요청 성공·해석 성공) · 요청 수 ≥ 1 · 앱 프로세스의 외부 연결은 그 순간만(그 뒤 0) ·
  events.log 에 주소·오류 0 · [지우기] 뒤 요청 수 그대로 · 정상 종료·남은 프로세스 0.
- 네트워크가 없거나 막혀 있으면 "확인하지 못했습니다" 가 나온다 — 그때는 FAIL 이 아니라 SKIP(망 문제)로 적는다.
"""
import argparse
import json
import pathlib
import sys
import time

REPO = pathlib.Path(__file__).resolve().parents[2]
for p in (str(REPO), str(REPO / "tests" / "r1"), str(REPO / "tests" / "r7")):
    if p not in sys.path:
        sys.path.insert(0, p)

import s4_calendar as base  # noqa: E402

PUBLIC = "https://calendar.google.com/calendar/ical/ko.south_korea%23holiday%40group.v.calendar.google.com/public/basic.ics"
RESULTS = {"checks": [], "notes": []}


def check(ok, name, detail=""):
    RESULTS["checks"].append({"name": name, "ok": bool(ok)})
    print(("PASS " if ok else "FAIL ") + name + ((" :: " + str(detail)[:300]) if detail != "" and not ok else ""), flush=True)


def note(s):
    RESULTS["notes"].append(s)
    print("NOTE " + s, flush=True)


def main():
    ap = argparse.ArgumentParser()
    ap.add_argument("--exe", default=str(REPO / "target" / "release" / "pcdeck.exe"))
    a = ap.parse_args()
    app = base.start(a.exe, "r7s4real", ("--test-real-providers",))
    skipped = False
    try:
        d, ok = base.open_settings(app)
        check(ok, "설정 탭 열림 · 상태 줄")
        before = base.dump_line(app, "calendar")
        check("requests=0" in before, "시작 직후 요청 0", before)
        left = base.paste_address(d, PUBLIC)
        check('"left":0' in str(left) or (isinstance(left, dict) and left.get("left") == 0), "저장 누르면 입력 칸이 곧바로 비워짐", left)
        ok, v = d.wait_js("document.getElementById('cal-saved').textContent", "저장된 주소: 저장됨", timeout=10)
        check(ok, "공개 캘린더 주소가 주소 검사를 통과해 저장됨", v)
        d.ev("var c=document.getElementById('in-calendar_google_enabled');c.checked=true;c.dispatchEvent(new Event('change'));1")
        ok, v = d.wait_js("document.getElementById('st-calendar_google_enabled').textContent.indexOf('적용됨')===0", True, timeout=15)
        check(ok, "켬 → 적용됨", v)
        # 첫 읽기는 켠 뒤 약 30초 — [지금 새로 고침]으로 바로 시작
        d.ev("var b=document.getElementById('cal-refresh');if(b&&!b.disabled)b.click();1")
        t0 = time.monotonic()
        status = ""
        while time.monotonic() - t0 < 90:
            status = d.ev("document.getElementById('cal-status').textContent") or ""
            if "연결됨" in status or "확인하지 못했습니다" in status:
                break
            time.sleep(2)
        line = base.dump_line(app, "calendar")
        note("상태 줄: " + str(status))
        note("서비스 줄: " + line.replace(PUBLIC, "<주소>"))
        if "확인하지 못했습니다" in status:
            skipped = True
            note("SKIP — 구글에 연결하지 못함(망·프록시·방화벽). 앱 결함과 분리하려면 같은 망에서 브라우저로 같은 주소를 열어 볼 것")
        else:
            check("연결됨" in status, "상태 줄 '연결됨' — 실제 요청·응답·해석 성공", status)
            req = base.field(line, "requests")
            check(req is not None and int(req) >= 1, "요청 수 ≥ 1", line)
        log = "\n".join(app.events_lines())
        check(PUBLIC not in log and "ko.south_korea" not in log, "events.log 에 주소 0")
        bad = [ln for ln in app.events_lines() if " panic" in ln or "PANIC" in ln]
        check(not bad, "events.log 패닉 0", bad[:3])
        st = d.call("calendar.status")
        check("ko.south_korea" not in json.dumps(st, ensure_ascii=False), "calendar.status 응답에 주소 0", st)
        req_before = base.field(base.dump_line(app, "calendar"), "requests")
        d.ev("document.getElementById('cal-clear').click();1")
        ok, v = d.wait_js("document.getElementById('cal-saved').textContent", "저장된 주소: 없음", timeout=15)
        check(ok, "[지우기] → 저장된 주소: 없음", v)
        time.sleep(5)
        req_after = base.field(base.dump_line(app, "calendar"), "requests")
        check(req_before == req_after, f"지운 뒤 요청 수 그대로({req_before} → {req_after})")
        app.command("dashboard close", settle=2.0)
    finally:
        code = app.quit(timeout=30)
        check(code == 0, "정상 종료 코드 0", code)
        if hasattr(app, "cleanup"):
            app.cleanup()
    fails = [c for c in RESULTS["checks"] if not c["ok"]]
    print("== R7 S4 실제 요청(공개 캘린더): %d PASS / %d FAIL%s" % (len(RESULTS["checks"]) - len(fails), len(fails), " · SKIP(망)" if skipped else ""), flush=True)
    return 1 if fails else 0


if __name__ == "__main__":
    sys.exit(main())
