"""R3-D7 O-2 보조 - 다른 프로세스(이 파이썬)가 막 만든 파일 12,000개(32 KiB) 폴더를 시험 트리에 만들고 경로를 한 줄로 낸다(관측 전용).
이어서 storage_d7_o2 시험을 PCDECK_O2_DIR=<그 경로> 로 돌려 "막 만든 파일의 첫 읽기" 비용을 잰다.

  python -I -X utf8 tests/r3/t7b_o2_fresh.py [--files 12000] [--kib 32]

시험 트리 %TEMP%\\pcdeck-r3\\t7b-o2fresh-<실행ID>\\ 안에만 쓴다. 지우지 않는다.
"""
import argparse
import pathlib
import sys
import time

sys.path.insert(0, str(pathlib.Path(__file__).resolve().parents[2]))
from tests.r3.t7b_common import new_tree, setup_utf8  # noqa: E402
from tests.r3.t7b_restart import make_folder  # noqa: E402


def main():
    ap = argparse.ArgumentParser()
    ap.add_argument("--files", type=int, default=12000)
    ap.add_argument("--kib", type=int, default=32)
    a = ap.parse_args()
    setup_utf8()
    tree = new_tree("o2fresh")
    target = tree / "payload"
    t = time.monotonic()
    make_folder(target, a.files, a.kib)
    print("write_s=%.1f" % (time.monotonic() - t), file=sys.stderr)
    print(target)
    return 0


if __name__ == "__main__":
    sys.exit(main())
