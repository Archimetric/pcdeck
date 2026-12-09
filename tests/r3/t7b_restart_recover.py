"""R3-T7b 재시작 반증 2단계 - t7b_restart.py 첫 판(재시작 인자 누락 하네스 결함)이 남긴 "중단된 시험 홈" 들을 올바른 인자로 다시 띄워 복구를 판정.

  python -I -X utf8 tests/r3/t7b_restart_recover.py --since 20261112-052200

첫 판의 두 번째 실행은 --storage-test-tree 없이 떠서 저장공간 엔진이 꺼져 있었다(events.log "storage-engine unavailable") -> DB·파일은 첫 실행이
정상 종료로 끊긴 그 상태 그대로다. 여기서는 각 홈(r3-t7b-move-*, r3-t7b-restore-*-prep-*, r3-t7b-delete-*, --since 이후)을
같은 시험 트리(DB 의 실행 항목 경로에서 찾음)로 다시 띄워 시작 복구 결과를 본다.
기대 내용 해시는 시험 데이터 생성 규칙(t7b_common.write_file: 경로마다 정해진 패턴)으로 다시 계산한다(파일을 읽지 않고 기대값만).
"""
import argparse
import hashlib
import os
import pathlib
import re
import sqlite3
import sys

sys.path.insert(0, str(pathlib.Path(__file__).resolve().parents[2]))
from tests.r3.t7b_common import TEMP, Checks, mask, quit_app, save, setup_utf8  # noqa: E402
from tests.r3.t7b_restart import half_state_zero, reopen, state_of, strip  # noqa: E402

HOMES = TEMP / "pcdeck-r1t6"
PAT = re.compile(r"^r3-t7b-(move-[\d.]+|restore-[\d.]+-prep|delete-[\d.]+)-(\d{8}-\d{6})$")


def expected_digest(root, files, kib):
    paths = sorted(root / ("d%03d" % (i // 100)) / ("파일%05d.bin" % i) for i in range(files))
    h = hashlib.sha256()
    total = 0
    for p in paths:
        chunk = hashlib.sha256(str(p).encode("utf-8")).digest() * 2048
        data = chunk[:kib * 1024]
        total += len(data)
        h.update(str(p.relative_to(root)).encode("utf-8") + b"\0" + hashlib.sha256(data).digest())
    return {"hash": h.hexdigest(), "files": files, "bytes": total}


def target_of(home):
    con = sqlite3.connect("file:%s?mode=ro" % (home / "pcdeck.db").as_posix(), uri=True)
    try:
        r = con.execute("SELECT original_path FROM quarantine_ledger ORDER BY id LIMIT 1").fetchone()
        if not r:
            r = con.execute("SELECT path FROM cleanup_items WHERE executed_action IS NOT NULL ORDER BY id LIMIT 1").fetchone()
        if not r:
            # 실행 의도 기록 전에 끝남 - 스캔 항목 중 격리/직접 삭제 후보
            r = con.execute("SELECT path FROM cleanup_items WHERE proposed_action IN ('quarantine','delete_regenerable') ORDER BY id LIMIT 1").fetchone()
    finally:
        con.close()
    return pathlib.Path(r[0]) if r else None


def tree_of(target):
    parts = target.parts
    for i, part in enumerate(parts):
        if part.startswith("t7b-rs-"):
            return pathlib.Path(*parts[: i + 1])
    return None


def main():
    ap = argparse.ArgumentParser()
    ap.add_argument("--since", required=True, help="YYYYMMDD-HHMMSS (이 시각 이후 만든 홈만)")
    ap.add_argument("--files", type=int, default=12000)
    ap.add_argument("--kib", type=int, default=32)
    a = ap.parse_args()
    setup_utf8()
    C = Checks()
    rep = {"homes": []}
    for home in sorted(HOMES.iterdir()):
        m = PAT.match(home.name)
        if not m or m.group(2) < a.since:
            continue
        tag = m.group(1)
        target = target_of(home)
        if target is None:
            C.check("[%s] 실행 대상 경로를 DB 에서 찾음" % tag, False, mask(home))
            continue
        tree = tree_of(target)
        r = {"tag": tag, "home": mask(home), "tree": mask(tree)}
        r["before_restart"] = strip(state_of(home, target))
        n_ev = len((home / "events.log").read_text(encoding="utf-8", errors="replace").splitlines())
        app = reopen(home, tree).start(wait_s=30)
        ln = app.wait_event("storage-startup", timeout=180, since=n_ev)
        r["startup_line"] = ln.split("storage-startup", 1)[1][:600] if ln else None
        code = quit_app(app, timeout=90)
        st = state_of(home, target)
        reversible = not tag.startswith("delete")
        exp = expected_digest(target, a.files, a.kib) if reversible else None
        bad, content = half_state_zero(st, exp, target, reversible=reversible)
        r.update({"after_restart": strip(st), "restart_exit": code, "content": content, "half_state": bad})
        if not reversible:
            from tests.r3.t7b_common import folder_digest
            r["files_left"] = (folder_digest(target) or {}).get("files")
        C.check("[%s] 중단 상태(원장 %s · 항목 %s) -> 재시작 복구 뒤 반쯤 상태 0%s" % (
            tag, [(x["state"], x["note"]) for x in r["before_restart"]["ledger"]],
            [(x["executed"], x["result"]) for x in r["before_restart"]["items"]], " · 내용 한 곳에 그대로" if reversible else ""),
            not bad and ln is not None and code == 0, (bad, (ln or "")[:300]))
        rep["homes"].append(r)
    p, f = C.summary()
    rep["pass"], rep["fail"], rep["results"] = p, f, C.results
    out = save("restart-recover", rep)
    print("재시작 복구 PASS %d / FAIL %d -> %s" % (p, f, mask(out)))
    return 0 if f == 0 else 1


if __name__ == "__main__":
    sys.exit(main())
