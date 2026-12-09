"""R3-T7b AC-18 사전 탐침 - 개발자의 OneDrive 에 쓰기 **전에** 제품 경로가 `--storage-cloud-test-folder` 를 실제로 쓸 수 있는지 본다.

  python -I -X utf8 tests/r3/t7b_ac18_probe.py

OneDrive 는 건드리지 않는다. 시험 폴더 대역 = %TEMP%\\pcdeck-r3\\t7b-ac18standin-<ID>\\ (시험 트리 밖, OneDrive 시험 폴더와 같은 위치 관계).
  A. 트리 + --storage-test-cloud-root=<트리>\\od + --storage-cloud-test-folder=<대역>  -> cloud.roots(1개) -> cloud.preview(그 루트, 대역)
  B. 트리 + --storage-cloud-test-folder=<대역> 만                                        -> cloud.roots(0개) -> cloud.preview(1, 대역)
  C. 대조: A 의 루트 안 폴더(<트리>\\od\\sub) cloud.preview -> 성공해야 함(경로 자체는 동작)
  D. 앱 인자로 --storage-test-cloud-root=<대역>(트리 밖) -> 저장공간 엔진이 시작을 거부하는지(events.log)
"""
import pathlib
import sys

sys.path.insert(0, str(pathlib.Path(__file__).resolve().parents[2]))
from tests.r3.t7b_common import (Checks, call, mask, new_tree, open_dash, quit_app, save, setup_utf8, start_app, write_file)  # noqa: E402


def roots_of(d):
    k, v = call(d, "cloud.roots")
    rl = v.get("roots") if k == "ok" and isinstance(v, dict) else v
    return rl if isinstance(rl, list) else []


def main():
    setup_utf8()
    C = Checks()
    check = C.check
    tree = new_tree("ac18probe")
    standin = new_tree("ac18standin")
    for i in range(3):
        write_file(standin / ("f%d.bin" % i), 64 * 1024)
    od = tree / "od"
    write_file(od / "sub" / "a.bin", 64 * 1024)
    rep = {"tree": mask(tree), "standin": mask(standin)}

    # A
    app = start_app("r3-t7b-ac18-A", ["--storage-test-tree=%s" % tree, "--storage-test-cloud-root=%s" % od, "--storage-cloud-test-folder=%s" % standin])
    try:
        d, ok = open_dash(app)
        rl = roots_of(d)
        check("A: cloud.roots = 1 (주입 루트)", len(rl) == 1, rl)
        rid = rl[0]["id"] if rl else 1
        k, v = call(d, "cloud.preview", {"root_id": rid, "path": str(standin)})
        rep["A_preview_standin"] = {"kind": k, "code": (v or {}).get("code") if k == "err" else None, "ok_keys": sorted(v) if k == "ok" else None}
        check("A: 시험 폴더(트리 밖) cloud.preview 결과 기록", True, rep["A_preview_standin"])
        k2, v2 = call(d, "cloud.preview", {"root_id": rid, "path": str(od / "sub")})
        rep["C_preview_inside_root"] = {"kind": k2, "files_matched": (v2 or {}).get("files_matched") if k2 == "ok" else None,
                                        "code": (v2 or {}).get("code") if k2 == "err" else None}
        check("C(대조): 주입 루트 안 폴더 cloud.preview 성공", k2 == "ok", v2)
    finally:
        rep["A_exit"] = quit_app(app)
    # B
    app = start_app("r3-t7b-ac18-B", ["--storage-test-tree=%s" % tree, "--storage-cloud-test-folder=%s" % standin])
    try:
        d, ok = open_dash(app)
        rl = roots_of(d)
        rep["B_roots"] = len(rl)
        k, v = call(d, "cloud.preview", {"root_id": 1, "path": str(standin)})
        rep["B_preview_standin"] = {"kind": k, "code": (v or {}).get("code") if k == "err" else None}
        check("B: 루트 0개 + 시험 폴더 cloud.preview 결과 기록", True, rep["B_preview_standin"])
    finally:
        rep["B_exit"] = quit_app(app)
    # D
    app = start_app("r3-t7b-ac18-D", ["--storage-test-tree=%s" % tree, "--storage-test-cloud-root=%s" % standin])
    try:
        ln = app.wait_event("storage-engine", timeout=15)
        rep["D_engine_line_kind"] = "unavailable" if ln and "unavailable" in ln else ("started" if ln else None)
        rep["D_reason"] = ln.split("why=", 1)[1][:120] if ln and "why=" in ln else None
        check("D: 트리 밖 --storage-test-cloud-root 는 엔진이 거부", rep["D_engine_line_kind"] == "unavailable", ln)
    finally:
        rep["D_exit"] = quit_app(app)
    usable = rep["A_preview_standin"]["kind"] == "ok" or rep["B_preview_standin"]["kind"] == "ok"
    rep["cloud_test_folder_usable"] = usable
    print("시험 폴더 경로가 제품에서 쓸 수 있음:", usable)
    p, f = C.summary()
    rep["pass"], rep["fail"], rep["results"] = p, f, C.results
    out = save("ac18probe", rep)
    print("AC-18 탐침 PASS %d / FAIL %d -> %s" % (p, f, mask(out)))
    return 0


if __name__ == "__main__":
    sys.exit(main())
