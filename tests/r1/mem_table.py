"""memmeter 요약 JSON 3개에서 메모리 표를 만든다 (GB 먼저, MiB 병기).

  python -I mem_table.py <mem 폴더> <run-*.json 이 있는 폴더 아님: 같은 폴더>
"""
import glob
import json
import os
import sys

sys.stdout.reconfigure(encoding="utf-8", errors="replace")
d = sys.argv[1]
MIB, GIB = 1048576, 1024 ** 3


def g(b):
    return f"{b / GIB:.3f} GB ({b / MIB:.1f} MiB)"


rows = []
for n in (1, 2, 3):
    sp = sorted(glob.glob(os.path.join(d, f"memmeter-run{n}-*-summary.json")))[-1]
    s = json.load(open(sp, encoding="utf-8"))
    bg = json.load(open(os.path.join(d, f"bg-run{n}.json"), encoding="utf-8"))
    run = json.load(open(os.path.join(d, f"run-run{n}.json"), encoding="utf-8"))
    rows.append((n, s, bg, run))
    print(f"--- run{n} (aborted={s['aborted']}, verdict={s['verdict']})")
    print(" 유휴10분 Private WS", g(s["m_idle"]["private_ws"]["bytes"]), "| Private Bytes", g(s["m_idle"]["private_bytes"]["bytes"]),
          "| 프로세스", s["m_idle"]["proc_count"], "| 마지막60초 최대", g(s["idle_last_60s"]["max"]["bytes"]))
    print(" 대시보드 열림 최대 Private WS", g(s["dashboard_peak"]["private_ws"]["bytes"]), "| Private Bytes", g(s["dashboard_peak"]["private_bytes"]["bytes"]),
          "| 프로세스", s["dashboard_peak"]["proc_count"])
    print(" 닫고 5분 뒤 Private WS", g(s["m_after_close"]["private_ws"]["bytes"]), "| Private Bytes", g(s["m_after_close"]["private_bytes"]["bytes"]),
          "| 프로세스", s["m_after_close"]["proc_count"], "| 유휴 대비", s["after_close_delta"]["sign"], f"{s['after_close_delta']['mib']} MiB")
    print(" 배경:", {k: bg[k] for k in ("time", "ac_power", "phys_avail_mib", "memory_load_percent", "commit_used_mib", "msedgewebview2_count_before")},
          [f"{t['exe']} {t['ws_mib']}" for t in bg["top_working_set"]])
    print(" 대시보드 열기 전 유휴 대기:", run["waited"], "| 앱 종료 코드", run["app_exit_code"], "| 남은 pid", run["pcdeck_pid_still_running"])
    print(" app_self_samples 행", len(run.get("app_self_samples", [])))
