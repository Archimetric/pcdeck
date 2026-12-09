"""R5-T8c (b) — 대시보드 WebView2 가 **실제 키보드 입력 뒤** 루프백 밖으로 연결하는가, 한다면 어느 기능이 어디로(T8b 보고: 입력 실행 2/2 재현,
입력 없는 실행 5회·10분 0).

  python -X utf8 tests/r5/t8c_webview_input.py [--exe <pcdeck.exe>] [--tab modes] [--field prot-name] [--text Code123]
                                               [--after-s 90] [--sample-ms 250] [--netlog] [--extra-args "<브라우저 인자>"]
                                               [--pre-js JS] [--uia-before] [--uia-after] [--label 이름] [--out <저장소 밖 .json>]

- 시험 모드 + %TEMP% 시험 홈의 앱 1개(기본 = 기능 끈 release)를 띄우고 대시보드 `--tab` 을 연 뒤, `--field` 입력 칸 가운데를 **실제 마우스로
  누르고 실제 키보드(SendInput)로** `--text` 를 친다(그 창이 전경이 아니면 보내지 않고 BLOCKED). 친 뒤 `--after-s` 초 동안 앱과 그 자손의
  TCP·UDP 소켓 표를 `--sample-ms` 간격으로 읽는다(읽기 전용). 치기 전 30초도 같은 표본(입력 전 대조).
- `--netlog`: 환경 변수 `WEBVIEW2_ADDITIONAL_BROWSER_ARGUMENTS` 로 `--log-net-log=<이 시험 폴더 파일>` 을 **덧붙인다**(공식 문서: 환경 변수의
  추가 인자는 옵션의 `AdditionalBrowserArguments` 에 append — 앱의 `BROWSER_ARGS` 는 그대로). 끝나면 NetLog 에서 소켓·URL 요청의 호스트를 뽑고
  파일은 바로 정리한다(R-018 §3).
- DNS 클라이언트 캐시(`Get-DnsClientCache`, 관리자 불필요)를 입력 전·끝에 읽어, **관찰된 원격 주소와 같은 레코드만** 호스트 이름으로 옮긴다
  (그 밖의 캐시 항목은 다른 앱 몫이라 적지 않는다). Chromium 해석기를 거치지 않는 OS 쪽 연결(`--host-resolver-rules` 를 비켜 간 연결)을 가르기 위함.
- browser 자식 프로세스의 적재 모듈 이름을 입력 전·뒤에 비교한다(입력이 새로 불러온 구성요소 — 이름만).
- 원격 주소·호스트 이름 원문은 콘솔과 `--out`(저장소 밖)에만. 저장소 문서에는 기능명·개수만. 강제 종료 0(앱은 quit 명령), 시험 홈·NetLog 는
  이 시험이 만든 `%TEMP%\\pcdeck-r5-t8-<시각>` 아래만, 끝나면 정리.
"""
import argparse
import json
import pathlib
import subprocess
import sys
import time

HERE = pathlib.Path(__file__).resolve().parent
sys.path.insert(0, str(HERE))
import t8_app as T  # noqa: E402  (소켓 표·자손·앱 시작·실제 마우스·키보드 도우미)
import t8b_webview_net as B  # noqa: E402  (자식 명령줄 종류)

REPO = T.REPO


def dns_cache():
    """{(이름, 주소)} — 읽기 전용. 이름은 소문자."""
    ps = ("[Console]::OutputEncoding=[Text.Encoding]::UTF8; Get-DnsClientCache | Where-Object { $_.Type -in 1,28 } | "
          "ForEach-Object { $_.Entry + \"`t\" + $_.Data }")
    r = subprocess.run(["powershell.exe", "-NoProfile", "-NonInteractive", "-Command", ps], capture_output=True, timeout=60)
    out = set()
    for ln in r.stdout.decode("utf-8", errors="replace").splitlines():
        p = ln.strip().split("\t")
        if len(p) == 2 and p[1]:
            out.add((p[0].lower(), p[1].lower()))
    return out


def modules(pid):
    ps = "Get-Process -Id %d -ErrorAction SilentlyContinue | ForEach-Object { $_.Modules } | ForEach-Object { $_.ModuleName }" % pid
    r = subprocess.run(["powershell.exe", "-NoProfile", "-NonInteractive", "-Command", ps], capture_output=True, timeout=60)
    return {ln.strip().lower() for ln in r.stdout.decode("utf-8", errors="replace").splitlines() if ln.strip()}


def netlog_hosts(path):
    """NetLog(JSON, 정상 종료 전이면 잘려 있을 수 있음)에서 호스트·URL 을 관대하게 뽑는다 — 줄 단위 정규식."""
    import re
    if not path.exists():
        return {"exists": False}
    text = path.read_text(encoding="utf-8", errors="replace")
    hosts = {}
    for pat in (r'"host":"([^"]+)"', r'"url":"([a-z]+://[^"/]+)', r'"group_id":"[^"]*?([a-z0-9.-]+\.[a-z]{2,})[:"]', r'"original_url":"([a-z]+://[^"/]+)'):
        for m in re.finditer(pat, text):
            hosts[m.group(1)] = hosts.get(m.group(1), 0) + 1
    # 앱 주소·해석 실패 자리표시 밖의 URL 은 경로까지(쿼리 제외) — 어느 기능의 요청인지 가르기 위함(콘솔·저장소 밖 --out 에만).
    urls = {}
    for m in re.finditer(r'"(?:url|original_url)":"(https?://[^"?#]+)', text):
        u = m.group(1)
        if "pcdeck.example" in u or "notfound" in u.lower():
            continue
        urls[u] = urls.get(u, 0) + 1
    return {"exists": True, "bytes": len(text), "hosts": hosts, "urls": urls, "events": text.count('"type":')}


class Sampler:
    def __init__(self):
        self.seen = {}
        self.kinds = {}
        self.samples = 0

    def sample(self, root_pid, t0, phase):
        now = time.monotonic()
        kids = T.descendants(root_pid) if root_pid else set()
        new = [p for p in kids | {root_pid} if p not in self.kinds]
        if new:
            self.kinds.update(B.cmdlines(new))
        for s in T.outside(T.sockets(kids | {root_pid})):
            if s[3] is None or T.is_loop(s[3]):
                continue
            key = (s[6], s[0], s[3], s[4])
            e = self.seen.setdefault(key, {"first_s": round(now - t0, 2), "samples": 0, "phase": phase,
                                           "type": "app" if s[6] == root_pid else (self.kinds.get(s[6]) or {}).get("type", "?")})
            e["last_s"] = round(now - t0, 2)
            e["samples"] += 1
            e["state"] = s[5]
            if e["samples"] == 1:
                print("SEEN t=%.1fs phase=%s pid=%d type=%s %s → %s:%d state=%s" % (now - t0, phase, s[6], e["type"], s[0], s[3], s[4], s[5]),
                      flush=True)
        self.samples += 1

    def run(self, root_pid, t0, seconds, phase, sample_ms):
        end = time.monotonic() + seconds
        while time.monotonic() < end:
            self.sample(root_pid, t0, phase)
            time.sleep(sample_ms / 1000.0)


def type_into(app, dash, field, text):
    """입력 칸을 실제 마우스로 누르고 실제 키보드로 친다 → (보냈는가, 사유)."""
    cur = T.winmouse.cursor_pos()
    try:
        # 칸이 화면 안에 보이게(접힌 곳·스크롤 밖이면 실제 마우스가 누를 수 없다).
        dash.ev("(function(){var e=document.getElementById(%s);if(e){e.scrollIntoView({block:'center'});}})();1" % json.dumps(field))
        time.sleep(0.5)
        rect = dash.ev("(function(){var e=document.getElementById(%s);if(!e)return null;var r=e.getBoundingClientRect();"
                       "return JSON.stringify({w:r.width,h:r.height,vis:!!(e.offsetParent)});})()" % json.dumps(field))
        clicked, fg = T.real_click_element(app, dash, field)
        if not clicked:
            print("DIAG 입력 칸 %s rect=%s dash_hwnd=%s" % (field, rect, bool(T.dash_hwnd(app))), flush=True)
        focused = dash.ev("document.activeElement&&document.activeElement.id") == field
        if not (clicked and fg and focused and T.foreground_root() == T.dash_hwnd(app)):
            return False, (clicked, fg, focused)
        T.send_keys([ord(ch) for ch in text])
        return True, None
    finally:
        try:
            T.winmouse.restore_cursor(cur[0], cur[1], T.winmouse.virtual_screen())
        except Exception:  # noqa: BLE001 — 커서 원위치 실패는 판정과 무관
            pass


def run(a):
    T.common.setup_utf8()
    T.winlib.set_dpi_aware()
    T.hygiene.require_free_disk(extra_gib=1, what="R5-T8c WebView2 입력 뒤 연결 관찰")
    T.hygiene.own(T.BASE)
    T.BASE.mkdir(parents=True)
    rep = {"label": a.label, "tab": a.tab, "field": a.field, "after_s": a.after_s, "netlog": a.netlog, "extra_args": bool(a.extra_args)}
    app = None
    netlog = T.BASE / "netlog.json"
    rc = 0
    try:
        extra = []
        if a.netlog:
            extra.append("--log-net-log=%s" % netlog)
        if a.extra_args:
            extra.append(a.extra_args)
        env = {"WEBVIEW2_ADDITIONAL_BROWSER_ARGUMENTS": " ".join(extra)} if extra else None
        app = T.App(pathlib.Path(a.exe).resolve(), "r5-t8c-in-" + a.label, T.ARGS_B, env_extra=env)
        app.start()
        app.wait_event("peers ", timeout=25)
        dash = T.Dash(app)
        n0 = len(app.events_lines())
        app.command("dashboard open %s" % a.tab, settle=0.5)
        rep["dashboard_open"] = app.wait_event("dashboard-page-loaded", timeout=25, since=n0) is not None
        if a.pre_js:
            dash.ev(a.pre_js)
            time.sleep(2.0)
        ok, _ = dash.wait_js("!!document.getElementById(%s)" % json.dumps(a.field), True, timeout=20)
        if a.uia_before:
            T.uia(app, "t8c-before")  # 접근성 켜기(T8 main 과 같은 조건)
        rep["field_present"] = ok
        S = Sampler()
        t0 = time.monotonic()
        dns0 = dns_cache()
        S.run(app.pid, t0, a.before_s, "before_input", a.sample_ms)
        kids = T.descendants(app.pid)
        browser = [p for p in kids if (S.kinds.get(p) or {}).get("type") == "browser"]
        mods0 = modules(browser[0]) if browser else set()
        sent, why = type_into(app, dash, a.field, a.text)
        rep["typed"] = sent
        rep["typed_at_s"] = round(time.monotonic() - t0, 2)
        print("INFO 입력 %s %s t=%.1fs" % ("보냄" if sent else "안전 중단", why or "", rep["typed_at_s"]), flush=True)
        if not sent:
            rc = 2
        if a.uia_after:
            S.run(app.pid, t0, 5, "after_input", a.sample_ms)
            T.uia(app, "t8c-after")  # 친 뒤 접근성 트리(T8 main ③ 과 같은 순서 — 조이너는 치고 나서 UIA)
            rep["uia_after_at_s"] = round(time.monotonic() - t0, 2)
        S.run(app.pid, t0, a.after_s, "after_input", a.sample_ms)
        mods1 = modules(browser[0]) if browser else set()
        dns1 = dns_cache()
        rep["browser_new_modules"] = sorted(mods1 - mods0)
        rep["samples"] = S.samples
        rep["children"] = sorted({"%s%s" % (v["type"], ("/" + v["sub"]) if v["sub"] else "") for v in S.kinds.values() if v.get("type")})
        rep["runtime_versions"] = sorted({v["ver"] for v in S.kinds.values() if v.get("ver")})
        remotes = {k[2].lower() for k in S.seen}
        rep["dns_matches"] = sorted({"%s=%s" % (n, ip) for (n, ip) in dns1 if ip in remotes})
        rep["dns_new_matches"] = sorted({"%s=%s" % (n, ip) for (n, ip) in (dns1 - dns0) if ip in remotes})
        rep["external"] = [dict(e, pid=k[0], proto=k[1], remote=k[2], port=k[3]) for k, e in sorted(S.seen.items(), key=lambda kv: kv[1]["first_s"])]
        app.command("dashboard close", settle=2.0)
        app.quit()
        # NetLog 는 브라우저 프로세스가 끝날 때 마감된다 — 자식이 스스로 끝날 시간을 준다.
        time.sleep(3.0)
        if a.netlog:
            rep["netlog_summary"] = netlog_hosts(netlog)
    finally:
        if app is not None:
            try:
                if app.proc is not None and app.proc.poll() is None:
                    app.quit()
            except RuntimeError as e:
                print("WARN " + str(e), flush=True)
            app.cleanup()
        try:
            if netlog.exists():
                netlog.unlink()
        except OSError as e:
            print("WARN NetLog 정리 실패 %s" % e, flush=True)
        T.hygiene.release(T.BASE)
        if a.out:
            pathlib.Path(a.out).write_text(json.dumps(rep, ensure_ascii=False, indent=1), encoding="utf-8")
    ext = rep.get("external", [])
    print("RESULT label=%s typed=%s samples=%s external_endpoints=%d before=%d after=%d children=%s runtime=%s" % (
        a.label, rep.get("typed"), rep.get("samples"), len(ext), sum(1 for e in ext if e["phase"] == "before_input"),
        sum(1 for e in ext if e["phase"] == "after_input"), rep.get("children"), rep.get("runtime_versions")), flush=True)
    for e in ext:
        print("  %s %s %s:%d type=%s first=%.1fs last=%.1fs samples=%d" % (e["phase"], e["proto"], e["remote"], e["port"], e["type"],
                                                                          e["first_s"], e["last_s"], e["samples"]), flush=True)
    print("  dns_matches=%s new=%s" % (rep.get("dns_matches"), rep.get("dns_new_matches")), flush=True)
    print("  browser_new_modules=%s" % rep.get("browser_new_modules"), flush=True)
    if a.netlog:
        print("  netlog=%s" % json.dumps(rep.get("netlog_summary"), ensure_ascii=False)[:3000], flush=True)
    return rc or (0 if not ext else 1)


def main():
    ap = argparse.ArgumentParser()
    ap.add_argument("--exe", default=str(REPO / "target" / "release" / "pcdeck.exe"))
    ap.add_argument("--tab", default="modes")
    ap.add_argument("--field", default="prot-name")
    ap.add_argument("--text", default="Code123")
    ap.add_argument("--before-s", type=float, default=30)
    ap.add_argument("--after-s", type=float, default=90)
    ap.add_argument("--sample-ms", type=int, default=250)
    ap.add_argument("--netlog", action="store_true")
    ap.add_argument("--extra-args", default="")
    ap.add_argument("--pre-js", default="", help="입력 칸을 띄우는 화면 동작(예: 연결할 기기 찾기 단추 누르기)")
    ap.add_argument("--uia-before", action="store_true", help="치기 전에 UIA 덤프(Chromium 접근성 켜짐)")
    ap.add_argument("--uia-after", action="store_true", help="친 5초 뒤 UIA 덤프(T8 main 의 조이너 순서)")
    ap.add_argument("--label", default="run")
    ap.add_argument("--out")
    return run(ap.parse_args())


if __name__ == "__main__":
    sys.exit(main())
