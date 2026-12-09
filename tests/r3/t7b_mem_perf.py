"""R3-T7b 상주 메모리 ×3 + 합성 트리 스캔 성능 (D-3 예산).

  python -I -X utf8 tests/r3/t7b_mem_perf.py --tree <t7b_gen_tree 가 만든 트리> [--runs 3] [--settle 300] [--large-runs 1]

회차마다(새 시험 홈, 같은 합성 트리 - 스캔은 읽기 전용):
  1. 시험 모드 + --storage-test-tree 로 띄우고 대시보드 #storage 를 연다 -> 20초 안정 -> 시작 전 값(pcdeck.exe Private WS·Private Bytes·WS)
  2. storage.scan {scope:rules} (IF-09) -> 끝날 때까지 0.25초마다 표본 -> 소요·최고치·증가
  3. (--large-runs 회차까지) storage.scan {scope:profile_large} 도 같은 방식
  4. 취소 응답: profile_large 를 한 번 더 시작하고 3초 뒤 storage.cancel -> job 이 비기까지 걸린 초
  5. 대시보드를 닫고 --settle 초(기본 300 = D-3 "스캔 끝 5분 뒤") 기다린 뒤 상주 값 -> 상한 100 MiB(F-D2) · 시작 전 +5 MiB(D-3, 대시보드 닫힘 보정 없이 참고)
수치는 pcdeck.exe 한 프로세스(웹뷰 msedgewebview2 자식 프로세스는 별도 칸).
"""
import argparse
import pathlib
import sys
import threading
import time

sys.path.insert(0, str(pathlib.Path(__file__).resolve().parents[2]))
from tests.harness import winproc  # noqa: E402
from tests.r1.winlib import background_conditions  # noqa: E402
from tests.r3.t7b_common import (MIB, Checks, call, mask, mem, open_dash, quit_app, save, setup_utf8, start_app)  # noqa: E402

LIMIT = 100 * MIB


class Sampler:
    def __init__(self, pid):
        self.pid = pid
        self.samples = []
        self._stop = threading.Event()
        self.t = threading.Thread(target=self.run, daemon=True)

    def run(self):
        while not self._stop.is_set():
            m = mem(self.pid)
            if m.get("private_ws"):
                self.samples.append((time.monotonic(), m))
            time.sleep(0.25)

    def start(self):
        self.t.start()
        return self

    def stop(self):
        self._stop.set()
        self.t.join(5)

    def peak(self, key):
        v = [m[key] for _, m in self.samples if m.get(key)]
        return max(v) if v else None


def webview_children(pid):
    procs = winproc.list_processes()
    kids = {p.pid for p in procs if p.ppid == pid}
    # 웹뷰는 손자까지(브라우저 -> 렌더러)
    kids |= {p.pid for p in procs if p.ppid in kids}
    tot = 0
    for k in kids:
        m = winproc.memory_of(k)
        tot += m.get("private_ws") or 0
    return len(kids), tot


def scan_measure(d, pid, scope):
    s = Sampler(pid).start()
    t0 = time.monotonic()
    k, v = call(d, "storage.scan", {"scope": scope})
    if k != "ok":
        s.stop()
        return {"error": v}
    sid = v["scan_id"]
    last = None
    while True:
        k, st = call(d, "storage.status", None, timeout=30)
        if k == "ok" and st.get("job") is None:
            last = st
            break
        if time.monotonic() - t0 > 1800:
            break
        time.sleep(1.0)
    el = time.monotonic() - t0
    s.stop()
    k, items = call(d, "storage.items", {"scan_id": sid, "offset": 0, "limit": 1}, timeout=60)
    tot = items.get("category_totals") if k == "ok" else None
    scan = items.get("scan") if k == "ok" else None
    return {"scope": scope, "scan_id": sid, "elapsed_s": round(el, 1), "outcome": (last or {}).get("last", {}).get("outcome"),
            "peak_private_ws_mib": round((s.peak("private_ws") or 0) / MIB, 1), "peak_private_bytes_mib": round((s.peak("private_bytes") or 0) / MIB, 1),
            "samples": len(s.samples), "total_count": items.get("total_count") if k == "ok" else None, "truncated": items.get("truncated") if k == "ok" else None,
            "scan_row": {kk: vv for kk, vv in scan.items() if (isinstance(vv, (int, float, bool)) or vv is None or kk in ("status", "scope"))} if isinstance(scan, dict) else None,
            "category_totals": tot}


def cancel_measure(d):
    k, v = call(d, "storage.scan", {"scope": "profile_large"})
    if k != "ok":
        return {"error": v}
    time.sleep(3.0)
    t0 = time.monotonic()
    k, c = call(d, "storage.cancel", None)
    t_reply = time.monotonic() - t0
    while True:
        k2, st = call(d, "storage.status", None, timeout=30)
        if k2 == "ok" and st.get("job") is None:
            break
        if time.monotonic() - t0 > 60:
            break
        time.sleep(0.2)
    # 다리 왕복(명령 파일 0.5초 틱 + eval) 자체가 ~1초이므로 같은 방식으로 잰 빈 호출 시간을 함께 남긴다
    t1 = time.monotonic()
    call(d, "storage.status", None)
    rt = time.monotonic() - t1
    return {"cancel_reply": c, "cancel_call_s": round(t_reply, 2), "until_idle_s": round(time.monotonic() - t0, 2), "bridge_roundtrip_s": round(rt, 2),
            "outcome": (st or {}).get("last", {}).get("outcome")}


def one_run(C, i, tree, settle, do_large):
    rep = {"run": i, "background": background_conditions()}
    app = start_app("r3-t7b-mem%d" % i, ["--storage-test-tree=%s" % tree])
    pid = app.pid
    try:
        d, ok = open_dash(app)
        time.sleep(20)
        before = mem(pid)
        rep["before_mib"] = {k: round(v / MIB, 1) for k, v in before.items() if isinstance(v, int)}
        r = scan_measure(d, pid, "rules")
        r["increase_private_ws_mib"] = round(r.get("peak_private_ws_mib", 0) - before["private_ws"] / MIB, 1)
        rep["rules"] = r
        C.check("run%d rules 스캔 끝(%s) %.1f초" % (i, r.get("outcome"), r.get("elapsed_s", -1)), r.get("outcome") == "done", r)
        if do_large:
            pl = scan_measure(d, pid, "profile_large")
            pl["increase_private_ws_mib"] = round(pl.get("peak_private_ws_mib", 0) - before["private_ws"] / MIB, 1)
            rep["profile_large"] = pl
            rep["cancel"] = cancel_measure(d)
        after_scan = mem(pid)
        rep["after_scan_mib"] = {k: round(v / MIB, 1) for k, v in after_scan.items() if isinstance(v, int)}
        app.command("dashboard close", settle=2.0)
        time.sleep(settle)
        res = mem(pid)
        n_kids, kids_ws = webview_children(pid)
        rep["resident_after_settle_mib"] = {k: round(v / MIB, 1) for k, v in res.items() if isinstance(v, int)}
        rep["webview_children_after_close"] = {"count": n_kids, "private_ws_mib": round(kids_ws / MIB, 1)}
        rep["resident_pass"] = res["private_ws"] <= LIMIT
        C.check("run%d 상주(대시보드 닫고 %d초) Private WS %.1f MiB <= 100 MiB" % (i, settle, res["private_ws"] / MIB), rep["resident_pass"])
    finally:
        rep["exit"] = quit_app(app)
    return rep


def main():
    ap = argparse.ArgumentParser()
    ap.add_argument("--tree", required=True)
    ap.add_argument("--runs", type=int, default=3)
    ap.add_argument("--settle", type=int, default=300)
    ap.add_argument("--large-runs", type=int, default=1)
    a = ap.parse_args()
    setup_utf8()
    C = Checks()
    tree = pathlib.Path(a.tree)
    rep = {"tree": mask(tree), "runs": []}
    for i in range(1, a.runs + 1):
        r = one_run(C, i, tree, a.settle, i <= a.large_runs)
        rep["runs"].append(r)
        print("run%d" % i, {k: r.get(k) for k in ("before_mib", "after_scan_mib", "resident_after_settle_mib")}, flush=True)
        print("  rules", {k: r["rules"].get(k) for k in ("elapsed_s", "peak_private_ws_mib", "increase_private_ws_mib", "total_count", "truncated", "scan_row")}, flush=True)
        if "profile_large" in r:
            print("  profile_large", {k: r["profile_large"].get(k) for k in ("elapsed_s", "peak_private_ws_mib", "increase_private_ws_mib", "total_count", "truncated", "scan_row")}, flush=True)
            print("  cancel", r.get("cancel"), flush=True)
    p, f = C.summary()
    rep["pass"], rep["fail"], rep["results"] = p, f, C.results
    out = save("memperf", rep)
    print("메모리·성능 PASS %d / FAIL %d -> %s" % (p, f, mask(out)))
    return 0 if f == 0 else 1


if __name__ == "__main__":
    sys.exit(main())
