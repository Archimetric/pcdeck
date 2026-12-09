"""R3-T7b E3 ⓐ - 개발자 PC 실제 경로 **읽기 전용**(C-1, `--storage-real-roots-readonly`) profile_large 스캔 1회의 분류 비율.

  python -I -X utf8 tests/r3/t7b_real_large.py [--scope profile_large]

- 시험 모드 + 가짜 홈(%TEMP%\\pcdeck-r1t6\\...) - 기록은 시험 DB 에만. 실행·복원·비우기·온라인 전용은 본체가 OS 호출 전에 LOCAL_REFUSED.
- 결과에는 **경로·이름을 쓰지 않는다**: 분류별 바이트 비율·건수, 소요 초, 상태 값만. storage.items 의 항목 목록은 저장하지 않는다.
- 덤으로 읽기 전용 거부 확인: storage.execute 에 아무 토큰 -> 오류 코드만 기록(파일 무변경 쪽 확인).
"""
import argparse
import pathlib
import sys
import time

sys.path.insert(0, str(pathlib.Path(__file__).resolve().parents[2]))
from tests.r3.t7b_common import MIB, Checks, call, mask, mem, open_dash, quit_app, save, setup_utf8, start_app  # noqa: E402

GIB = 1024 ** 3


def size_class(b):
    if b is None:
        return None
    if b == 0:
        return "0"
    if b < GIB:
        return "<1GiB"
    if b < 10 * GIB:
        return "<10GiB"
    return ">=10GiB"


def main():
    ap = argparse.ArgumentParser()
    ap.add_argument("--scope", default="profile_large")
    a = ap.parse_args()
    setup_utf8()
    C = Checks()
    rep = {"scope": a.scope}
    app = start_app("r3-t7b-real-" + a.scope, ["--storage-real-roots-readonly"])
    try:
        d, ok = open_dash(app)
        C.check("대시보드 열림", ok)
        before = mem(app.pid)
        t0 = time.monotonic()
        k, v = call(d, "storage.scan", {"scope": a.scope})
        C.check("storage.scan 시작", k == "ok", v)
        peak = before.get("private_ws") or 0
        st = None
        while k == "ok":
            k2, st = call(d, "storage.status", None, timeout=30)
            m = mem(app.pid)
            peak = max(peak, m.get("private_ws") or 0)
            if k2 == "ok" and st.get("job") is None:
                break
            if time.monotonic() - t0 > 3600:
                break
            time.sleep(2)
        el = time.monotonic() - t0
        rep["elapsed_s"] = round(el, 1)
        rep["outcome"] = (st or {}).get("last", {}).get("outcome")
        rep["private_ws_before_mib"] = round((before.get("private_ws") or 0) / MIB, 1)
        rep["private_ws_peak_mib"] = round(peak / MIB, 1)
        if k == "ok":
            k3, items = call(d, "storage.items", {"scan_id": v["scan_id"], "offset": 0, "limit": 1}, timeout=120)
            tot = items.get("category_totals") if k3 == "ok" else []
            scan = items.get("scan") if k3 == "ok" else {}
            rep["total_count"] = items.get("total_count") if k3 == "ok" else None
            rep["truncated"] = items.get("truncated") if k3 == "ok" else None
            rep["scan_numbers"] = {kk: vv for kk, vv in (scan or {}).items() if isinstance(vv, (int, float, bool)) and "path" not in kk}
            all_b = sum((t.get("size_bytes") or t.get("bytes") or 0) for t in tot) or 1
            rows = []
            for t in tot:
                b = t.get("size_bytes") if "size_bytes" in t else t.get("bytes", 0)
                rows.append({"category": t.get("category"), "share_pct": round(100.0 * (b or 0) / all_b, 1), "size_class": size_class(b), "count": t.get("count") or t.get("item_count")})
            rep["category_shares"] = rows
            rep["category_total_keys"] = sorted(tot[0].keys()) if tot else []
            unk = next((r["share_pct"] for r in rows if r["category"] == "unknown"), None)
            rep["unknown_share_pct"] = unk
            C.check("스캔 끝(%s) %.1f초" % (rep["outcome"], el), rep["outcome"] == "done")
            nonzero = [r["category"] for r in rows if r["share_pct"] > 0]
            rep["nonzero_categories"] = nonzero
            C.check("RG2: 전부 unknown 아님", nonzero != ["unknown"] and len(nonzero) >= 1, nonzero)
            if a.scope == "profile_large":
                C.check("E3 ⓐ unknown 용량 <= 20%% (실측 %s%%)" % unk, unk is not None and unk <= 20.0, rows)
            k4, e = call(d, "storage.execute", {"token": "t7b-not-a-token"})
            rep["execute_refused_code"] = (e or {}).get("code") if k4 == "err" else "accepted?!"
            C.check("읽기 전용 모드: storage.execute 는 거부(코드 %s)" % rep["execute_refused_code"], k4 == "err", e)
        app.command("dashboard close", settle=1.0)
    finally:
        rep["exit"] = quit_app(app, timeout=120)
    p, f = C.summary()
    rep["pass"], rep["fail"], rep["results"] = p, f, C.results
    out = save("real-" + a.scope, rep)
    print({k: rep.get(k) for k in ("elapsed_s", "outcome", "total_count", "truncated", "unknown_share_pct", "private_ws_before_mib", "private_ws_peak_mib")})
    for r in rep.get("category_shares", []):
        print(" ", r)
    print("실제 경로 읽기 전용 %s PASS %d / FAIL %d -> %s" % (a.scope, p, f, mask(out)))
    return 0 if f == 0 else 1


if __name__ == "__main__":
    sys.exit(main())
