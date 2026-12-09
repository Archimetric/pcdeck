"""R5-T8c (a) — 키보드 없는 A/B: 대시보드 다리로 `pairing.enter_code` 요청 1건을 보내고 곧바로 앱 본체 메모리 덤프에서 그 코드의 문맥
`"code":"<코드>"`(비이스케이프, UTF-8·UTF-16LE)과 이스케이프형 `\\"code\\":\\"<코드>` 를 센다 — `--rounds` 번, 한 덤프에 요청 1건.

  python -X utf8 tests/r5/t8c_dump_ab.py [--exe target/debug/pcdeck.exe] [--rounds 10] [--label 이름] [--out <저장소 밖 .json>]

- 앱 1개(시험 모드 + %TEMP% 시험 홈, 새 홈 — 조이너 세션이 없어 요청은 오류 응답으로 끝난다: 그래도 다리는 요청을 받아 해석·지움을 거친다).
- **코드는 페이지가 만든다**: 하네스는 숫자가 없는 글자 씨앗(영문 6자)만 eval 로 보내고, 페이지가 글자마다 `charCodeAt % 10` 으로 숫자를 만들어
  `PC.bridge.call('pairing.enter_code', {code})` 를 부른다. eval 원문·결과에 코드 숫자가 없다(결과는 응답 오류 코드 이름만). 하네스는 같은
  규칙으로 코드를 계산해 덤프에서 찾는다.
- 문맥 일치마다 영역(모듈 이미지·사설·공유 매핑, 2 MiB 정렬)과 **할당 묶음 번호**(AllocationBase 를 원문 없이 처음 본 순서로 번호)를 콘솔에
  적는다 — 비이스케이프 문맥이 이스케이프형(앱은 만들지 않는 형태 = 웹뷰 런타임)과 같은 묶음이면 런타임 할당자 몫.
- 덤프는 이 시험의 %TEMP% 폴더에만 만들고 검색 직후 지운다(R-018 §3). 앱은 quit 명령(강제 종료 0).
"""
import argparse
import json
import pathlib
import random
import sys
import time

HERE = pathlib.Path(__file__).resolve().parent
sys.path.insert(0, str(HERE))
import t8_app as T  # noqa: E402  (덤프·덤프 지도·앱 시작 도우미)

REPO = T.REPO
LETTERS = "abcdefghijklmnopqrstuvwxyz"


def code_of(seed):
    return "".join(str(ord(c) % 10) for c in seed)


def scan(data, code, dm):
    """(비이스케이프 문맥 [(인코딩, 영역, 묶음)], 이스케이프형 [(인코딩, 영역, 묶음)])."""
    plain, esc = [], []
    for enc in ("utf-8", "utf-16-le"):
        for pat, sink in (('"code":"%s"' % code, plain), ('\\"code\\":\\"%s' % code, esc)):
            needle = pat.encode(enc)
            i = data.find(needle)
            while i >= 0:
                va = dm.va(i)
                sink.append((enc, dm.region(va), dm.group(va)))
                i = data.find(needle, i + 1)
    return plain, esc


def roundtrip(dash):
    """R5-T8c: 새 받는 길(JSON 형태 + 직접 풀기)이 비 ASCII·따옴표·역빗금이 든 요청을 실앱 다리로 그대로 나르는가.
    ① `config.set` 보호 목록 = 한글 이름 1개(값이 JSON 이라 바깥 요청에 `\\"` 이스케이프가 생긴다) → `config.get` 으로 같은 값
    ② `peers.set_permission` 에 따옴표·역빗금·한글이 든 기기 id → 형식 오류 응답(INVALID_REQUEST — 요청이 풀려 코어까지 갔다; 시간 초과·거부가 아님)
    — 네트워크를 쓰지 않는 명령만."""
    out = {}
    names = ["한글시험이름.exe"]
    value = json.dumps(names, ensure_ascii=False)
    r1 = dash.call("config.set", {"key": "protected_extra_json", "value": value})
    r2 = dash.call("config.get", {"keys": ["protected_extra_json"]})
    got = json.dumps(r2.get("ok"), ensure_ascii=False)
    out["config_set_ok"] = "ok" in r1
    out["config_get_has_value"] = "한글시험이름.exe" in got
    r3 = dash.call("peers.set_permission", {"device_id": 'x\\"한글\\y', "perm": "view"})
    out["bad_id_reply"] = (r3.get("err") or {}).get("code") if "err" in r3 else ("ok" if "ok" in r3 else r3)
    r4 = dash.call("config.set", {"key": "protected_extra_json", "value": "[]"})
    out["config_reset_ok"] = "ok" in r4
    print("ROUNDTRIP %s" % out, flush=True)
    return out


def run(a):
    T.common.setup_utf8()
    T.hygiene.require_free_disk(extra_gib=2, what="R5-T8c 덤프 A/B")
    T.hygiene.own(T.BASE)
    T.BASE.mkdir(parents=True)
    rep = {"label": a.label, "rounds": []}
    app = None
    try:
        app = T.App(pathlib.Path(a.exe).resolve(), "r5-t8c-ab-" + a.label, T.ARGS_B)
        app.start()
        app.wait_event("peers ", timeout=25)
        dash, ok = T.open_dash(app)
        rep["dashboard_open"] = ok
        rep["webview_mode"] = [ln.split("dashboard-webview2-controller ", 1)[1][:40] for ln in app.events_lines()
                               if "dashboard-webview2-controller inprivate" in ln]
        print("INFO 대시보드=%s 컨트롤러=%s" % (ok, rep["webview_mode"]), flush=True)
        if a.roundtrip:
            rep["roundtrip"] = roundtrip(dash)
            a.rounds = 0
        for k in range(a.rounds):
            seed = "".join(random.choice(LETTERS) for _ in range(6))
            code = code_of(seed)
            js = ("(function(){var s=%s;var c='';for(var i=0;i<s.length;i++){c+=String(s.charCodeAt(i)%%10);}"
                  "window.__t8c=null;PC.bridge.call('pairing.enter_code',{code:c}).then(function(){window.__t8c='ok';},"
                  "function(e){window.__t8c=(e&&e.code)||'err';});c=null;return 1;})()" % json.dumps(seed))
            dash.ev(js)
            ok, res = dash.wait_js("window.__t8c!==null", True, timeout=15)
            reply = dash.ev("window.__t8c")
            time.sleep(1.0)
            path = T.BASE / ("ab-%d.dmp" % k)
            okd, size, err = T._minidump_full(app.pid, path)
            try:
                data = path.read_bytes() if okd else b""
                if okd:
                    dm = T._DumpMap(data)
                    plain, esc = scan(data, code, dm)
                    digits = T.digit_hits(data, code.encode())
                else:
                    plain, esc, digits = None, None, None
            finally:
                if path.exists():
                    path.unlink()
            row = {"k": k, "reply": reply, "dump_ok": okd, "mib": round(size / 2 ** 20, 1), "plain_ctx": plain, "escaped_ctx": esc,
                   "digit_hits": digits}
            rep["rounds"].append(row)
            print("ROUND %d reply=%s plain=%s escaped=%s digits=%s" % (k, reply, plain, esc, digits), flush=True)
        app.command("dashboard close", settle=1.0)
        app.quit()
    finally:
        if app is not None:
            try:
                if app.proc is not None and app.proc.poll() is None:
                    app.quit()
            except RuntimeError as e:
                print("WARN " + str(e), flush=True)
            app.cleanup()
        T.hygiene.release(T.BASE)
        if a.out:
            pathlib.Path(a.out).write_text(json.dumps(rep, ensure_ascii=False, indent=1), encoding="utf-8")
    rounds = rep["rounds"]
    n_plain = sum(1 for r in rounds if r["plain_ctx"])
    print("RESULT label=%s rounds=%d 비이스케이프_문맥_있는_회=%d 비이스케이프_문맥_합=%d 이스케이프형_합=%d replies=%s" % (
        a.label, len(rounds), n_plain, sum(len(r["plain_ctx"] or []) for r in rounds), sum(len(r["escaped_ctx"] or []) for r in rounds),
        sorted({str(r["reply"]) for r in rounds})), flush=True)
    if a.roundtrip:
        rt = rep.get("roundtrip") or {}
        return 0 if rt.get("config_set_ok") and rt.get("config_get_has_value") and rt.get("bad_id_reply") == "INVALID_REQUEST" else 1
    return 0 if n_plain == 0 else 1


def main():
    ap = argparse.ArgumentParser()
    ap.add_argument("--exe", default=str(REPO / "target" / "debug" / "pcdeck.exe"))
    ap.add_argument("--rounds", type=int, default=10)
    ap.add_argument("--label", default="run")
    ap.add_argument("--out")
    ap.add_argument("--roundtrip", action="store_true", help="덤프 대신 비 ASCII·이스케이프 요청 왕복만(R5-T8c)")
    return run(ap.parse_args())


if __name__ == "__main__":
    sys.exit(main())
