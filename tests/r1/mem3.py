"""run_mem.py 를 3번 차례로 돈다 (회차 사이 20초, 그 사이에 다른 빌드 없음).

  python -I mem3.py <exe> <out-dir>
"""
import os
import subprocess
import sys
import time

here = os.path.dirname(os.path.abspath(__file__))
exe, out = sys.argv[1], sys.argv[2]
os.makedirs(out, exist_ok=True)
for n in (1, 2, 3):
    log = os.path.join(out, f"mem-run{n}.log")
    with open(log, "w", encoding="utf-8") as fh:
        rc = subprocess.call([sys.executable, "-I", os.path.join(here, "run_mem.py"), exe, f"run{n}",
                              "--out-dir", os.path.join(out, "mem")], stdout=fh, stderr=subprocess.STDOUT)
    with open(os.path.join(out, "mem-driver.log"), "a", encoding="utf-8") as fh:
        fh.write(f"run{n} exit={rc} at {time.strftime('%H:%M:%S')}\n")
    time.sleep(20)
with open(os.path.join(out, "mem-driver.log"), "a", encoding="utf-8") as fh:
    fh.write("done\n")
