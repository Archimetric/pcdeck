"""한 번의 측정(표본) 수집과 CSV 기록.

표본 1개 = 그 순간 대상 프로세스 트리 전체의 Private Working Set 합 + Private Bytes 합.

프로세스 상태(status)와 표본 완전성:
  ok / partial / denied  읽은 결과. partial(Private WS 만 못 읽음)·denied(아무것도 못 읽음)가 살아 있는 프로세스에서
                         나면 incomplete=1 - 합계가 실제보다 작을 수 있으므로 판정에 그대로 쓰면 안 된다.
  exited                 읽기에 실패했지만 프로세스 종료가 확인됨(대시보드를 닫는 순간의 웹뷰 등). 합계에서 빼고 센다.
  gone                   스냅샷에는 있었으나 열어 보니 이미 없음. 합계에서 빼고 센다.
  exited/gone 이 하나라도 있으면 그 표본은 '부분 표본'(partial_exit=1, complete=0) - 트리가 바뀌는 중에 잰 값이라
  유휴·재측정 판정에는 쓰지 않는다(memsummary 가 직전의 완전한 표본으로 대신한다). 측정 전체를 무효로 만들지는 않는다(R2-T0).
"""

import csv
import datetime
import pathlib
import time

from tests.harness import winproc

MAIN_COLUMNS = ["ts", "t_s", "phase", "proc_count", "private_ws_bytes", "private_ws_mib",
                "private_bytes", "private_bytes_mib", "ws_bytes", "gone", "incomplete", "exited", "complete"]
PROC_COLUMNS = ["ts", "phase", "pid", "ppid", "exe", "private_ws", "private_bytes", "ws", "status"]
MIB = 1024 * 1024


class Sample:
    def __init__(self, ts, t_s, phase, rows):
        live = [r for r in rows if r["status"] not in ("gone", "exited")]
        self.ts, self.t_s, self.phase = ts, t_s, phase
        self.proc_count = len(live)
        self.gone = sum(1 for r in rows if r["status"] == "gone")
        self.exited = sum(1 for r in rows if r["status"] == "exited")
        self.private_ws = sum(r["private_ws"] or 0 for r in live)
        self.private_bytes = sum(r["private_bytes"] or 0 for r in live)
        self.ws = sum(r["ws"] or 0 for r in live)
        self.incomplete = int(any(r["status"] in ("partial", "denied") for r in live))
        self.partial_exit = int(self.gone + self.exited > 0)
        self.rows = rows

    @property
    def complete(self):
        """판정에 쓸 수 있는 표본: 살아 있는 프로세스를 전부 읽었고, 읽는 도중 사라진 프로세스도 없음."""
        return not self.incomplete and not self.partial_exit

    def main_row(self):
        return {"ts": self.ts, "t_s": round(self.t_s, 2), "phase": self.phase,
                "proc_count": self.proc_count, "private_ws_bytes": self.private_ws,
                "private_ws_mib": round(self.private_ws / MIB, 2), "private_bytes": self.private_bytes,
                "private_bytes_mib": round(self.private_bytes / MIB, 2), "ws_bytes": self.ws,
                "gone": self.gone, "incomplete": self.incomplete, "exited": self.exited,
                "complete": int(self.complete)}


def take_sample(tracker, phase, t0, list_fn=None, mem_fn=None, exited_fn=None):
    """트리를 갱신하고 각 프로세스의 메모리를 읽어 Sample 을 만든다.

    읽기에 실패한(partial/denied) 프로세스는 종료 중인지 확인해 exited 로 바꾼다. 확인은 표본 1회에 한 번만(모아서)
    하므로 실패한 프로세스가 없으면 비용이 없다. list_fn/mem_fn/exited_fn 은 시험용 주입."""
    list_fn = list_fn or winproc.list_processes
    mem_fn = mem_fn or winproc.memory_of
    exited_fn = exited_fn or winproc.exited_pids
    ts = datetime.datetime.now().isoformat(timespec="milliseconds")
    procs = tracker.update(list_fn(), winproc.creation_time)
    rows = []
    for p in procs:
        mem = mem_fn(p.pid)
        rows.append({"ts": ts, "phase": phase, "pid": p.pid, "ppid": p.ppid, "exe": p.exe,
                     "private_ws": mem["private_ws"], "private_bytes": mem["private_bytes"],
                     "ws": mem["ws"], "status": mem["status"]})
    failed = [r["pid"] for r in rows if r["status"] in ("partial", "denied")]
    if failed:
        gone_now = exited_fn(failed)
        for r in rows:
            if r["pid"] in gone_now:
                r.update(private_ws=None, private_bytes=None, ws=None, status="exited")
    return Sample(ts, time.monotonic() - t0, phase, rows)


class SampleLog:
    """<prefix>.csv (합계) 와 <prefix>-procs.csv (프로세스별) 에 줄마다 기록하고 flush 한다."""

    def __init__(self, out_dir, prefix):
        out_dir = pathlib.Path(out_dir)
        out_dir.mkdir(parents=True, exist_ok=True)
        self.main_path = out_dir / f"{prefix}.csv"
        self.procs_path = out_dir / f"{prefix}-procs.csv"
        self._main_fh = open(self.main_path, "w", encoding="utf-8", newline="")
        self._procs_fh = open(self.procs_path, "w", encoding="utf-8", newline="")
        self._main = csv.DictWriter(self._main_fh, MAIN_COLUMNS)
        self._procs = csv.DictWriter(self._procs_fh, PROC_COLUMNS)
        self._main.writeheader()
        self._procs.writeheader()

    def write(self, sample):
        self._main.writerow(sample.main_row())
        self._procs.writerows(sample.rows)
        self._main_fh.flush()
        self._procs_fh.flush()

    def close(self):
        self._main_fh.close()
        self._procs_fh.close()
