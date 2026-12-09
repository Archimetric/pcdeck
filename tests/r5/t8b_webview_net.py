"""R5-T8b — 대시보드 WebView2 자식 프로세스의 루프백 밖 연결 관찰(T8 발견 2 · 텔레메트리 없음 원칙 F-00.6 · G-10).

  python -X utf8 tests/r5/t8b_webview_net.py [--exe <release pcdeck.exe>] [--minutes N] [--uia-every S] [--eval-every S]
                                             [--sample-ms MS] [--out <저장소 밖 .json>] [--label 이름]

- 시험 모드 + %TEMP% 시험 홈의 앱 1개(기능 끔 release)를 띄우고 대시보드("내 기기" 탭)를 연다. 열린 동안 T8 main 이 재현 조건으로 보인
  두 가지를 반복한다: ① `dashboard eval`(= `ExecuteScript`) `--eval-every` 초마다 ② UIA 덤프(Chromium 접근성 켜짐) `--uia-every` 초마다.
- `--sample-ms` 간격으로 앱과 그 자손 프로세스의 TCP·UDP 소켓 표를 읽는다(`GetExtendedTcpTable`·`GetExtendedUdpTable`, 읽기 전용).
  자식마다 명령줄의 `--type=`·`--utility-sub-type=` 를 한 번 읽어(CIM, 읽기 전용) 어느 자식인지 적는다.
- **한계**: 표본 사이에 열렸다 닫힌 짧은 연결은 놓칠 수 있다(패킷 캡처는 관리자 권한 — 쓰지 않는다). 그래서 표본 간격을 기본 250 ms 로
  짧게 하고, 원격 끝점은 처음·마지막 본 시각과 본 표본 수를 함께 적는다.
- 원격 주소 원문은 콘솔과 `--out`(저장소 밖)에만 — 저장소 문서에는 소유 서비스 이름(역방향 조회)과 개수만 옮긴다. 개발자의 주소·경로는
  적지 않는다(로컬 주소는 종류만).
- 끝나면 앱은 quit 명령으로 닫는다(강제 종료 0). 시험 홈은 `App.cleanup`(R-018).
"""
import argparse
import json
import pathlib
import subprocess
import sys
import time

HERE = pathlib.Path(__file__).resolve().parent
sys.path.insert(0, str(HERE))
import t8_app as T  # noqa: E402  (같은 폴더 — 소켓 표·자손·UIA·앱 시작 도우미)

REPO = T.REPO


def cmdlines(pids):
    """PID → (실행 파일 이름, --type, --utility-sub-type, 런타임 판) — CIM 읽기 전용. 명령줄 원문은 남기지 않는다."""
    if not pids:
        return {}
    flt = " OR ".join("ProcessId=%d" % p for p in sorted(pids))
    ps = ("[Console]::OutputEncoding=[Text.Encoding]::UTF8; Get-CimInstance Win32_Process -Filter '%s' | "
          "ForEach-Object { $_.ProcessId.ToString() + \"`t\" + $_.Name + \"`t\" + $_.ExecutablePath + \"`t\" + $_.CommandLine }" % flt)
    r = subprocess.run(["powershell.exe", "-NoProfile", "-NonInteractive", "-Command", ps], capture_output=True, timeout=60)
    out = {}
    for ln in r.stdout.decode("utf-8", errors="replace").splitlines():
        parts = ln.split("\t", 3)
        if len(parts) < 4 or not parts[0].strip().isdigit():
            continue
        pid, name, path, cl = int(parts[0]), parts[1], parts[2], parts[3]
        typ = sub = ver = ""
        for tok in cl.split():
            if tok.startswith("--type="):
                typ = tok.split("=", 1)[1]
            elif tok.startswith("--utility-sub-type="):
                sub = tok.split("=", 1)[1]
        for seg in pathlib.PureWindowsPath(path or "").parts:
            if seg[:1].isdigit() and seg.count(".") == 3:
                ver = seg
        out[pid] = {"name": name, "type": typ or ("browser" if name.lower() == "msedgewebview2.exe" else ""), "sub": sub, "ver": ver,
                    "path": path}
    return out


def reverse(ip):
    """역방향 조회(소유 서비스 확인용 — 외부 DNS 질의 1회). 실패하면 빈 문자열."""
    import socket
    try:
        return socket.gethostbyaddr(ip)[0]
    except OSError:
        return ""


def run(a):
    T.common.setup_utf8()
    T.winlib.set_dpi_aware()
    T.hygiene.require_free_disk(extra_gib=1, what="R5-T8b WebView2 연결 관찰")
    T.hygiene.own(T.BASE)
    T.BASE.mkdir(parents=True)
    rep = {"label": a.label, "minutes": a.minutes, "sample_ms": a.sample_ms, "uia_every": a.uia_every, "eval_every": a.eval_every}
    seen = {}      # (pid, proto, rip, rport) → {first, last, samples, type}
    kinds = {}     # pid → cmdline 요약
    samples = 0
    app = None
    try:
        app, _, ln = T.start(pathlib.Path(a.exe).resolve(), "r5-t8b-wv-" + a.label)
        dash, ok = T.open_dash(app)
        rep["dashboard_open"] = ok
        print("INFO dashboard open=%s" % ok, flush=True)
        t0 = time.monotonic()
        next_eval = t0 + 5
        next_uia = t0 + 10 if a.uia_every > 0 else float("inf")
        uia_runs = evals = 0
        end = t0 + a.minutes * 60
        while time.monotonic() < end:
            now = time.monotonic()
            kids = T.descendants(app.pid)
            new = [p for p in kids if p not in kinds]
            if new:
                kinds.update(cmdlines(new))
            for s in T.outside(T.sockets(kids | {app.pid})):
                if s[3] is None or T.is_loop(s[3]):
                    continue
                key = (s[6], s[0], s[3], s[4])
                e = seen.setdefault(key, {"first_s": round(now - t0, 2), "samples": 0,
                                          "type": "app" if s[6] == app.pid else (kinds.get(s[6]) or {}).get("type", "?")})
                e["last_s"] = round(now - t0, 2)
                e["samples"] += 1
                e["state"] = s[5]
                if e["samples"] == 1:
                    print("SEEN %s t=%.1fs pid=%d type=%s %s → %s:%d state=%s" % (time.strftime("%H:%M:%S"), now - t0, s[6], e["type"], s[0], s[3], s[4], s[5]), flush=True)
            samples += 1
            if a.eval_every > 0 and now >= next_eval:
                dash.ev("document.title.length")
                evals += 1
                next_eval = now + a.eval_every
            if now >= next_uia:
                T.uia(app, "t8b-%d" % uia_runs)
                uia_runs += 1
                next_uia = time.monotonic() + a.uia_every
            time.sleep(a.sample_ms / 1000.0)
        rep.update({"samples": samples, "uia_runs": uia_runs, "evals": evals,
                    "children": sorted({"%s%s" % (v["type"], ("/" + v["sub"]) if v["sub"] else "") for v in kinds.values()}),
                    "runtime_versions": sorted({v["ver"] for v in kinds.values() if v["ver"]})})
    finally:
        if app is not None:
            try:
                if app.proc is not None and app.proc.poll() is None:
                    app.quit()
            except RuntimeError as e:
                print("WARN " + str(e), flush=True)
            app.cleanup()
        T.hygiene.release(T.BASE)
    conns = []
    for (pid, proto, rip, rport), e in sorted(seen.items(), key=lambda kv: kv[1]["first_s"]):
        conns.append(dict(e, proto=proto, remote=rip, port=rport, rdns=reverse(rip)))
    rep["external"] = conns
    rep["external_count"] = len(conns)
    print("RESULT label=%s samples=%d uia=%d evals=%d external_endpoints=%d children=%s runtime=%s" % (
        a.label, rep.get("samples", 0), rep.get("uia_runs", 0), rep.get("evals", 0), len(conns), rep.get("children"),
        rep.get("runtime_versions")), flush=True)
    for c in conns:
        print("  %s %s:%d rdns=%s type=%s first=%.1fs last=%.1fs samples=%d" % (c["proto"], c["remote"], c["port"], c["rdns"] or "-",
                                                                                c["type"], c["first_s"], c["last_s"], c["samples"]), flush=True)
    if a.out:
        pathlib.Path(a.out).write_text(json.dumps(rep, ensure_ascii=False, indent=1), encoding="utf-8")
    return 0 if not conns else 1


def watch_only(a):
    """`--watch-only`: 앱을 띄우지 않고, 다른 하네스(`t8_app.py --phase main` 등)가 띄운 시험 pcdeck.exe 들(실행 파일 경로가 `--exe-dir`
    아래)과 그 자손의 소켓 표를 `--sample-ms` 간격으로 `--minutes` 동안 본다 — T8 main 의 표본(5회)보다 촘촘하게, 자식 종류와 함께."""
    roots = [str(pathlib.Path(p).resolve()).lower() for p in a.exe_dir]
    seen, kinds, samples = {}, {}, 0
    t0 = time.monotonic()
    end = t0 + a.minutes * 60
    apps_seen = set()
    while time.monotonic() < end:
        now = time.monotonic()
        procs = T.winproc.list_processes()
        apps = {p.pid for p in procs if (p.exe or "").lower().endswith("pcdeck.exe")}
        new_apps = [p for p in apps if p not in kinds]
        if new_apps:
            kinds.update(cmdlines(new_apps))
        mine = set()
        for pid in apps:
            info = kinds.get(pid) or {}
            path = (info.get("path") or "").lower()
            if any(path.startswith(r) for r in roots):
                mine.add(pid)
        apps_seen |= mine
        kids = set()
        for pid in mine:
            kids |= T.descendants(pid)
        new = [p for p in kids if p not in kinds]
        if new:
            kinds.update(cmdlines(new))
        for s in T.outside(T.sockets(kids | mine)) if (kids or mine) else []:
            if s[3] is None or T.is_loop(s[3]):
                continue
            key = (s[6], s[0], s[3], s[4])
            e = seen.setdefault(key, {"first_s": round(now - t0, 2), "samples": 0,
                                      "type": "app" if s[6] in mine else (kinds.get(s[6]) or {}).get("type", "?")})
            e["last_s"] = round(now - t0, 2)
            e["samples"] += 1
            e["state"] = s[5]
            if e["samples"] == 1:
                print("SEEN %s t=%.1fs pid=%d type=%s %s → %s:%d state=%s" % (time.strftime("%H:%M:%S"), now - t0, s[6], e["type"], s[0], s[3], s[4], s[5]), flush=True)
        samples += 1
        time.sleep(a.sample_ms / 1000.0)
    print("RESULT watch samples=%d apps=%d external_endpoints=%d" % (samples, len(apps_seen), len(seen)), flush=True)
    for (pid, proto, rip, rport), e in sorted(seen.items(), key=lambda kv: kv[1]["first_s"]):
        print("  pid=%d %s %s:%d type=%s first=%.1fs last=%.1fs samples=%d" % (pid, proto, rip, rport, e["type"], e["first_s"], e["last_s"], e["samples"]),
              flush=True)
    if a.out:
        pathlib.Path(a.out).write_text(json.dumps({"samples": samples, "external": [dict(e, pid=k[0], proto=k[1], remote=k[2], port=k[3])
                                                                                  for k, e in seen.items()]}, ensure_ascii=False, indent=1), encoding="utf-8")
    return 0 if not seen else 1


def main():
    ap = argparse.ArgumentParser()
    ap.add_argument("--watch-only", action="store_true")
    ap.add_argument("--exe-dir", action="append", default=[], help="--watch-only: 이 폴더 아래 실행 파일의 pcdeck.exe 만 본다")
    ap.add_argument("--exe", default=str(REPO / "target" / "release" / "pcdeck.exe"))
    ap.add_argument("--minutes", type=float, default=5)
    ap.add_argument("--uia-every", type=float, default=60)
    ap.add_argument("--eval-every", type=float, default=10)
    ap.add_argument("--sample-ms", type=int, default=250)
    ap.add_argument("--label", default="run")
    ap.add_argument("--out")
    a = ap.parse_args()
    if a.watch_only:
        if not a.exe_dir:
            a.exe_dir = [str(REPO / "target")]
        return watch_only(a)
    return run(a)


if __name__ == "__main__":
    sys.exit(main())
