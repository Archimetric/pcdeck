"""R13-G 상주 메모리 측정 (SPEC-R13 §7-7, 권고 100 MiB — CLAUDE.md 제품 원칙).

  python -I -X utf8 tests/r13/mem_g.py [--exe target/release/pcdeck.exe] [--out temp/r13-g/mem_g.json] [--settle 300] [--samples 5] [--interval 60]

순서(시험 모드 앱 1개, 실제 수집기 — `tests/r1/run_mem.py` 와 같은 조건 + 막대·덱·대시보드를 한 번씩 연다):
  1. 앱 시작 → 8초 → 시작 직후 표본(기준).
  2. 덱(패널) 열기·고정 → 3초 → 닫기. 대시보드 열기(사용자 입력 60초 이상 없을 때만 — 아니면 기다림, 최대 10분) → 30초 → 닫기.
  3. `--settle` 초(기본 300 = 5분) 둔다(대시보드·덱 닫힘).
  4. `--interval` 초(기본 60) 간격으로 `--samples` 번(기본 5) 잰다 — **그 앱의 PID 와 그 자손만**(설치된 운영 앱의 pcdeck.exe 는 읽지도 않는다).
  5. 대시보드를 다시 열어 30초 뒤 한 번 더 재서 WebView2 자식 프로세스(msedgewebview2.exe)를 따로 적는다 → 닫는다.
  6. 앱을 `quit` 명령으로 정상 종료(강제 종료 없음), 시험 홈 정리.

읽는 값(프로세스별): Private Bytes(= 커밋 차지, `PROCESS_MEMORY_COUNTERS_EX.PrivateUsage`) · Private Working Set(공유 아닌 작업 집합) · Working Set(공유 포함).
합계는 앱 본체(pcdeck.exe) / 자식(WebView2 등) / 트리 전체로 나눈다. 판정은 하지 않고 숫자와 100 MiB 비교만 적는다.
"""
import argparse
import json
import pathlib
import sys
import time

REPO = pathlib.Path(__file__).resolve().parents[2]
if str(REPO) not in sys.path:
    sys.path.insert(0, str(REPO))
from tests.r1 import winlib  # noqa: E402
from tests.r1.winlib import App  # noqa: E402
from tests.r7.s0_panel import close_panel, open_panel_done  # noqa: E402
from tests.harness import winproc  # noqa: E402

winlib.setup_utf8()
MIB = 1024 * 1024
LIMIT_MIB = 100


def descendants(root_pid):
    procs = winproc.list_processes()
    kids = {}
    for p in procs:
        kids.setdefault(p.ppid, []).append(p)
    out, queue = [], [root_pid]
    seen = {root_pid}
    by_pid = {p.pid: p for p in procs}
    while queue:
        pid = queue.pop()
        for c in kids.get(pid, []):
            if c.pid not in seen and c.pid != pid:
                seen.add(c.pid)
                out.append(c)
                queue.append(c.pid)
    return by_pid.get(root_pid), out


def sample(root_pid, label):
    root, kids = descendants(root_pid)
    rows = []
    for p in ([root] if root else []) + kids:
        m = winproc.memory_of(p.pid)
        rows.append({"pid": p.pid, "exe": p.exe, "core": p.pid == root_pid, "status": m["status"],
                     "private_bytes": m["private_bytes"], "private_ws": m["private_ws"], "ws": m["ws"]})

    def tot(sel, key):
        vals = [r[key] for r in rows if sel(r)]
        return None if any(v is None for v in vals) else sum(vals)

    res = {"label": label, "t": time.strftime("%H:%M:%S"), "procs": rows}
    for name, sel in (("core", lambda r: r["core"]), ("children", lambda r: not r["core"]), ("tree", lambda r: True)):
        res[name] = {k: tot(sel, k) for k in ("private_bytes", "private_ws", "ws")}
        res[name]["count"] = sum(1 for r in rows if sel(r))
    res["all_ok"] = all(r["status"] == "ok" for r in rows)
    return res


def fmt(s):
    def mib(v):
        return "-" if v is None else f"{v / MIB:.1f}"

    c, k, t = s["core"], s["children"], s["tree"]
    return (f"[{s['t']}] {s['label']}: 본체 PB {mib(c['private_bytes'])} · PWS {mib(c['private_ws'])} · WS {mib(c['ws'])} MiB | "
            f"자식 {k['count']}개 PB {mib(k['private_bytes'])} · PWS {mib(k['private_ws'])} | "
            f"트리 PB {mib(t['private_bytes'])} · PWS {mib(t['private_ws'])} · WS {mib(t['ws'])} MiB | 읽기 {'완전' if s['all_ok'] else '일부 실패'}")


def open_dashboard(app, report, tag):
    ok, waited, idle = winlib.wait_user_idle(60, 600)
    report.setdefault("dashboard_idle_wait", {})[tag] = {"ok": ok, "waited_s": round(waited), "idle_s": round(idle)}
    if not ok:
        print(f"  [{tag}] 사용자 입력이 있어 대시보드를 열지 않았다(미실행)", flush=True)
        return False
    n = len(app.events_lines())
    app.command("dashboard open home", settle=0.3)
    ln = app.wait_event("dashboard-open generation", timeout=20, since=n)
    print(f"  [{tag}] 대시보드 열림: {ln}", flush=True)
    return ln is not None


def close_dashboard(app):
    n = len(app.events_lines())
    app.command("dashboard close", settle=0.3)
    app.wait_event("dashboard-closed", timeout=20, since=n)


def main():
    ap = argparse.ArgumentParser(description=__doc__.splitlines()[0])
    ap.add_argument("--exe", default=str(REPO / "target" / "release" / "pcdeck.exe"))
    ap.add_argument("--out", default=str(REPO / "temp" / "r13-g" / "mem_g.json"))
    ap.add_argument("--settle", type=float, default=300)
    ap.add_argument("--samples", type=int, default=5)
    ap.add_argument("--interval", type=float, default=60)
    a = ap.parse_args()
    out = pathlib.Path(a.out)
    out.parent.mkdir(parents=True, exist_ok=True)
    report = {"exe": a.exe, "settle_s": a.settle, "interval_s": a.interval, "samples": [], "notes": []}
    report["background"] = winlib.background_conditions()
    app = App(a.exe, "r13g-mem", args=[])
    try:
        app.start()
        print(f"[시작] pid={app.pid}", flush=True)
        time.sleep(8)
        s0 = sample(app.pid, "시작 직후(기준)")
        report["baseline"] = s0
        print(fmt(s0), flush=True)

        win, _ = open_panel_done(app)
        report["deck_opened"] = bool(win)
        time.sleep(3)
        s1 = sample(app.pid, "덱 열림")
        report["deck_open_sample"] = s1
        print(fmt(s1), flush=True)
        close_panel(app)
        time.sleep(1)

        opened = open_dashboard(app, report, "1차")
        report["dashboard_first_opened"] = opened
        if opened:
            time.sleep(30)
            s2 = sample(app.pid, "대시보드 열림 30초")
            report["dashboard_first_sample"] = s2
            print(fmt(s2), flush=True)
            close_dashboard(app)
        else:
            report["notes"].append("1차 대시보드 열기 미실행(사용자 입력)")

        print(f"[대기] 막대·덱·대시보드를 연 뒤 {a.settle:.0f}초 둔다(모두 닫힘)", flush=True)
        time.sleep(a.settle)
        for i in range(a.samples):
            s = sample(app.pid, f"닫힘 {i + 1}/{a.samples}")
            report["samples"].append(s)
            print(fmt(s), flush=True)
            if i + 1 < a.samples:
                time.sleep(a.interval)

        if open_dashboard(app, report, "2차"):
            time.sleep(30)
            s3 = sample(app.pid, "대시보드 열림 30초(2차)")
            report["dashboard_second_sample"] = s3
            print(fmt(s3), flush=True)
            close_dashboard(app)
            time.sleep(5)
            s4 = sample(app.pid, "대시보드 닫은 5초 뒤")
            report["after_close_sample"] = s4
            print(fmt(s4), flush=True)
    finally:
        rc = None
        try:
            rc = app.quit()
        except RuntimeError as exc:
            report["quit_error"] = str(exc)
        report["app_exit_code"] = rc
        time.sleep(2)
        report["pid_still_running"] = any(p.pid == app.pid for p in winproc.list_processes())
        app.cleanup()
    closed = [s["tree"]["private_bytes"] for s in report["samples"] if s["tree"]["private_bytes"] is not None]
    report["closed_tree_private_bytes_max_mib"] = round(max(closed) / MIB, 1) if closed else None
    report["limit_mib"] = LIMIT_MIB
    out.write_text(json.dumps(report, ensure_ascii=False, indent=1), encoding="utf-8")
    print(f"[완료] 정상 종료 코드 {report.get('app_exit_code')} · 남은 pid {report.get('pid_still_running')} · 결과 {out}", flush=True)
    return 0


if __name__ == "__main__":
    sys.exit(main())
