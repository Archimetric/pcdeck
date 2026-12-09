"""R2c-T4 상주 메모리 표 - `tests/r2/run_mem_r2.py standard` 가 남긴 memmeter 요약(JSON)을 R2 SUMMARY §2 와 같은 칸으로 묶는다.

  python -I -X utf8 tests/r2c/mem_table.py [<폴더> 기본 docs/r2c/measurements/data/mem]

칸: 유휴 10분 Private WS · Private Bytes · 대시보드 열림 최대 WS · 닫고 5분 뒤 WS · 판정(유휴 Private WS <= 0.1 GB = 100 MiB).
"""
import json
import pathlib
import sys

REPO = pathlib.Path(__file__).resolve().parents[2]
sys.stdout.reconfigure(encoding="utf-8", errors="replace")
LIMIT = 100 * 1024 * 1024


def cell(d):
    if not d:
        return "—"
    return f"{d['gb']:.3f} GB ({d['mib']:.1f} MiB)"


def main():
    folder = pathlib.Path(sys.argv[1]) if len(sys.argv) > 1 else REPO / "docs" / "r2c" / "measurements" / "data" / "mem"
    rows = []
    ok = True
    for f in sorted(folder.glob("memmeter-*-summary.json")):
        d = json.loads(f.read_text(encoding="utf-8"))
        if "m_idle" not in d:
            continue
        idle = d["m_idle"]["private_ws"]
        pb = d["m_idle"]["private_bytes"]
        peak = (d.get("dashboard_peak") or {}).get("private_ws")
        after = (d.get("m_after_close") or {}).get("private_ws")
        passed = idle["bytes"] <= LIMIT and d["m_idle"].get("complete", False)
        ok &= passed
        rows.append(f"| {d['params']['label']} | **{cell(idle)}** | {pb['mib']:.1f} MiB | {cell(peak)} | {cell(after)} | {'합격' if passed else '불합격'} |")
    print("| 회차 | 유휴 10분 Private WS | Private Bytes | 열림 최대 WS | 닫고 5분 뒤 | 판정 |")
    print("|---|---|---|---|---|---|")
    print("\n".join(rows))
    print(f"\n{len(rows)}회, 전부 합격: {ok and bool(rows)}")
    return 0 if ok and rows else 1


if __name__ == "__main__":
    sys.exit(main())
