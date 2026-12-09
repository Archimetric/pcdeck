"""R3-D7 AC-18 실행 (제품 결정 T-2 "허락") - 시험 모드 pcdeck 를 실제 OneDrive 시험 폴더로 띄워 IF-09 제품 경로를 그대로 탄다.

  set PCDECK_T7B_EXE=<빌드 폴더>\\target\\release\\pcdeck.exe
  python -I -X utf8 tests/r3/t7b_ac18_run.py

먼저 tests/r3/t7b_ac18_setup.py 가 만든 시험 폴더(상태 파일 ac18-state.json 의 이름)가 업로드 완료여야 한다.
흐름: 앱(시험 모드 + --storage-test-tree=<%TEMP% 새 트리> + --storage-cloud-test-folder=<시험 폴더>)
  -> cloud.roots(실제 레지스트리 원천) -> 경계 확인(루트 자신·없는 형제 이름 = NOT_UNDER_ROOT, 파일 시스템을 건드리기 전 거부)
  -> rules 스캔(시험 트리만 - OneDrive 항목 0)
  -> cloud.preview(시험 폴더) -> cloud.apply -> 5분 뒤 cloud.verify
  -> 속성·AllocationSize(시험 폴더 안 파일만, 노출 모드로 디렉터리 항목 읽기 - 데이터 읽기 0) 전후 비교.
지키는 것: 시험 폴더 밖은 열거·읽기 0(하네스도 시험 폴더 안 파일 이름만 직접 연다). 지우지 않는다. 강제 종료 없음.
결과 파일에는 `<OneDrive>` 자리표시만(계정·사용자 값 없음).
"""
import json
import os
import pathlib
import sqlite3
import sys
import time

REPO = pathlib.Path(__file__).resolve().parents[2]
sys.path.insert(0, str(REPO))
sys.path.insert(0, str(REPO / "spikes" / "s3-onedrive"))
import s3_lib  # noqa: E402
from tests.r3.t7b_common import (Checks, R3_ROOT, call, mask, new_tree, open_dash, quit_app, save, setup_utf8, start_app,  # noqa: E402
                                 wait_job_idle)
from tests.r3.t7b_ac18_setup import STATE, file_names, od_root, states  # noqa: E402

VERIFY_WAIT_S = 5 * 60 + 30


def norm(p):
    return str(p).rstrip("\\").lower()


def main():
    setup_utf8()
    s3_lib.expose_placeholders()
    C = Checks()
    check = C.check
    st = json.loads(STATE.read_text(encoding="utf-8"))
    root = od_root()
    folder = root / st["folder_name"]
    rootmask = lambda s: str(s).replace(str(root), "<OneDrive>") if s is not None else None  # noqa: E731
    rep = {"folder": rootmask(folder), "exe": mask(os.environ.get("PCDECK_T7B_EXE", "")) or "default"}
    before = states(folder)
    rep["before"] = before
    check("사전: 10개 전부 IN_SYNC(업로드 완료)", all(v["in_sync"] for v in before.values()), {k: v["state"] for k, v in before.items()})
    pinned = st["pinned"]
    check("사전: PINNED 파일 1개", "PINNED" in before[pinned]["attrs"], before[pinned]["attrs"])

    tree = new_tree("ac18run")
    app = start_app("r3-d7-ac18", ["--storage-test-tree=%s" % tree, "--storage-cloud-test-folder=%s" % folder])
    home = app.home
    try:
        ln = app.wait_event("storage-engine", timeout=20)
        rep["engine_line"] = "started" if ln and "started" in ln else (rootmask(ln) if ln else None)
        check("엔진 시작(시험 폴더가 동기화 루트 안 - 시작 거부 아님)", rep["engine_line"] == "started", rep["engine_line"])
        d, ok = open_dash(app)
        check("대시보드 열림", ok)
        k, v = call(d, "cloud.roots")
        rl = v.get("roots") if k == "ok" and isinstance(v, dict) else v
        rl = rl if isinstance(rl, list) else []
        mine = [r for r in rl if norm(folder).startswith(norm(r.get("display_path", "")) + "\\")]
        rep["roots"] = [{"provider_key": r.get("provider_key"), "trust_level": r.get("trust_level"), "client_running": r.get("client_running"),
                         "contains_test_folder": r in mine} for r in rl]
        check("cloud.roots: 실제 원천의 루트 중 시험 폴더를 품은 것 1개", len(mine) == 1, rep["roots"])
        rid = mine[0]["id"] if mine else 0
        check("루트 = OneDrive 개인(verified)", bool(mine) and mine[0].get("provider_key") == "onedrive" and mine[0].get("trust_level") == "verified", rep["roots"])

        # 경계 - 루트 자신, 존재하지 않는 형제 이름(파일 시스템을 건드리기 전에 거부되어야 함)
        sibling = root / ("pcdeck-ac18-nonexistent-" + st["folder_name"][-15:])
        for label, p in (("루트 자신", root), ("없는 형제", sibling)):
            k, v = call(d, "cloud.preview", {"root_id": rid, "path": str(p)})
            code = (v or {}).get("code") if k == "err" else None
            rep.setdefault("boundary", {})[label] = code or k
            check("경계: %s cloud.preview = NOT_UNDER_ROOT" % label, code == "NOT_UNDER_ROOT", rep["boundary"][label])

        # rules 스캔은 시험 트리만
        k, s = call(d, "storage.scan", {"scope": "rules"})
        idle, last, secs = wait_job_idle(d, 300)
        sid = s.get("scan_id") if isinstance(s, dict) else None
        k, it = call(d, "storage.items", {"scan_id": sid, "offset": 0, "limit": 500})
        items = it.get("items", []) if isinstance(it, dict) else []
        in_od = [x for x in items if norm(x.get("display_path", "")).startswith(norm(root) + "\\") or norm(x.get("display_path", "")) == norm(root)]
        rep["rules_scan"] = {"secs": round(secs, 1), "items": len(items), "items_in_onedrive": len(in_od)}
        check("rules 스캔: OneDrive 항목 0(시험 트리만 걸음)", idle and not in_od, rep["rules_scan"])

        # 미리보기
        k, pv = call(d, "cloud.preview", {"root_id": rid, "path": str(folder)}, timeout=120)
        rep["preview"] = {kk: pv.get(kk) for kk in ("files_matched", "bytes_local", "skipped_pinned", "client_running", "experimental")} if k == "ok" else pv
        check("cloud.preview: 9개 대상·PINNED 1개 건너뜀·OneDrive 실행 중·verified",
              k == "ok" and pv.get("files_matched") == 9 and pv.get("skipped_pinned") == 1 and pv.get("client_running") is True and pv.get("experimental") is False,
              rep["preview"])
        token = pv.get("token") if k == "ok" else None
        t_apply = time.time()
        k, ap = call(d, "cloud.apply", {"token": token}, timeout=120)
        rep["apply"] = ap if k == "ok" else {"err": ap}
        action_id = ap.get("action_id") if k == "ok" and isinstance(ap, dict) else None
        check("cloud.apply: action_id", action_id is not None, rep["apply"])
        time.sleep(3)
        after_apply = states(folder)
        rep["after_apply"] = after_apply
        unpinned = [n for n, v in after_apply.items() if "UNPINNED" in v["attrs"]]
        check("적용 직후: PINNED 아닌 9개에 UNPINNED 비트", sorted(unpinned) == sorted(n for n in file_names() if n != pinned), unpinned)
        check("적용 직후: PINNED 파일은 그대로(PINNED·UNPINNED 아님)",
              "PINNED" in after_apply[pinned]["attrs"] and "UNPINNED" not in after_apply[pinned]["attrs"], after_apply[pinned]["attrs"])

        # 5분 뒤 재측정
        k, v0 = call(d, "cloud.verify", {"action_id": action_id})
        rep["verify_early"] = v0
        check("5분 전 cloud.verify = pending", k == "ok" and v0.get("result") == "pending", v0)
        while time.time() - t_apply < VERIFY_WAIT_S:
            time.sleep(15)
        k, v1 = call(d, "cloud.verify", {"action_id": action_id}, timeout=120)
        rep["verify"] = v1
        rep["verify_after_s"] = round(time.time() - t_apply, 1)
        final = states(folder)
        rep["final"] = final
        freed_alloc = sum((before[n]["alloc"] or 0) - (final[n]["alloc"] or 0) for n in file_names())
        rep["harness_alloc_freed"] = freed_alloc
        check("cloud.verify: verified + verified_freed_bytes > 0", k == "ok" and v1.get("result") == "verified" and (v1.get("verified_freed_bytes") or 0) > 0, v1)
        check("AllocationSize 감소(하네스 측정, 9개 합)", freed_alloc > 0, {"freed": freed_alloc})
        check("PINNED 파일 AllocationSize 그대로", final[pinned]["alloc"] == before[pinned]["alloc"], (before[pinned]["alloc"], final[pinned]["alloc"]))
        check("제품 재측정 값 = 하네스 측정 합(±0)", k == "ok" and v1.get("verified_freed_bytes") == freed_alloc, (v1.get("verified_freed_bytes") if k == "ok" else None, freed_alloc))
    finally:
        rep["exit"] = quit_app(app, timeout=60)
    # 시험 DB(읽기 전용): 노출 모드 대체·실패 기록 여부, cloud_actions 행
    con = sqlite3.connect("file:%s?mode=ro" % (pathlib.Path(home) / "pcdeck.db").as_posix(), uri=True)
    try:
        caps = con.execute("SELECT detail_json FROM event_log WHERE kind = 'capability_probe'").fetchall()
        rep["capability_probe_expose"] = [c[0] for c in caps if c[0] and "expose" in c[0]]
        rep["cloud_actions"] = [dict(zip(("result", "files_matched", "bytes_before", "bytes_estimated_freed", "verified_freed_bytes", "note"), r))
                                for r in con.execute("SELECT result, files_matched, bytes_before, bytes_estimated_freed, verified_freed_bytes, note FROM cloud_actions")]
    finally:
        con.close()
    check("노출 모드: 스레드 단위로 켜짐(대체·실패 capability_probe 0)", not rep["capability_probe_expose"], rep["capability_probe_expose"])
    p, f = C.summary()
    rep["pass"], rep["fail"], rep["results"] = p, f, C.results
    text = json.dumps(rep, ensure_ascii=False)
    check_leak = str(root).lower() in text.lower()
    rep["leak_root_path"] = check_leak
    out = save("ac18run", json.loads(text.replace(str(root).replace("\\", "\\\\"), "<OneDrive>")))
    print("AC-18 PASS %d / FAIL %d (경로 누출 %s) -> %s" % (p, f, check_leak, str(out).replace(str(R3_ROOT), "%TEMP%\\pcdeck-r3")))
    return 0 if f == 0 else 1


if __name__ == "__main__":
    sys.exit(main())
