"""R3-T7b 탐색 - IF-09 응답 모양 확인용(시험 트리만, 결과는 %TEMP% 결과 폴더). 판정 없음.

  python -I -X utf8 tests/r3/t7b_explore.py
"""
import json
import pathlib
import sys

sys.path.insert(0, str(pathlib.Path(__file__).resolve().parents[2]))
from tests.r3.t7b_common import (call, mask, new_tree, open_dash, quit_app, save, setup_utf8, start_app, wait_job_idle, write_file)  # noqa: E402


def short(v, n=900):
    return json.dumps(v, ensure_ascii=False)[:n]


def main():
    setup_utf8()
    tree = new_tree("explore")
    temp = tree / "profile" / "AppData" / "Local" / "Temp"
    write_file(temp / "old.tmp", 200 * 1024, old_days=40)
    keep = tree / "profile" / "보관대상"
    for i in range(5):
        write_file(keep / ("f%d.bin" % i), 100 * 1024)
    vault = tree / "vault"
    vault.mkdir()
    app = start_app("r3-t7b-explore", ["--storage-test-tree=%s" % tree])
    rep = {}
    try:
        d, ok = open_dash(app)
        rep["config.set"] = call(d, "config.set", {"key": "quarantine_root", "value": str(vault)})
        rep["rule_add"] = call(d, "storage.rule_add", {"path": str(keep), "category": "work_folder"})
        rep["scan"] = call(d, "storage.scan", {"scope": "rules"})
        rep["idle"] = wait_job_idle(d, 120)
        sid = rep["scan"][1]["scan_id"]
        k, items = call(d, "storage.items", {"scan_id": sid, "offset": 0, "limit": 500})
        rep["items_keys"] = sorted(items) if k == "ok" else items
        its = items.get("items", []) if k == "ok" else []
        rep["items"] = [{x: i.get(x) for x in ("id", "category", "proposed_action", "recommended", "selectable", "size_bytes")} for i in its]
        ids = [i["id"] for i in its if i.get("selectable")]
        k, pv = call(d, "storage.preview", {"scan_id": sid, "item_ids": ids})
        rep["preview"] = short(pv)
        if k == "ok":
            rep["execute"] = call(d, "storage.execute", {"token": pv["token"]})
            rep["idle2"] = wait_job_idle(d, 120)
        rep["status"] = call(d, "storage.status")
        rep["qlist"] = short(call(d, "quarantine.list", {"offset": 0, "limit": 50}), 2000)
    finally:
        rep["exit"] = quit_app(app)
    for k, v in rep.items():
        print(k, "=", short(v, 1500))
    save("explore", {"tree": mask(tree)})


if __name__ == "__main__":
    sys.exit(main())
