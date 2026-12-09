"""selftest 용 가짜 대상 프로세스 트리 (memmeter 합산 검증용).

구조: root -> child A, child B -> grandchild C   (모두 python, 각자 지정한 MiB 를 실제로 채움)
root 는 $control/dashboard.txt 를 감시해 'open' 이면 dash-mib 를 더 잡고 'close' 면 놓는다
(실제 스켈레톤의 대시보드 열기/닫기를 흉내).

종료: 전부 스스로 끝난다 (강제 종료 없음). stop 파일 내용이 'stop' 이 되거나 lifetime 이 지나면 끝난다.
  --exit-after SEC   이 역할만 SEC 초 뒤 먼저 끝난다 (프로세스가 중간에 사라지는 경우 시험)
"""

import argparse
import os
import pathlib
import subprocess
import sys
import time

MIB = 1024 * 1024
CREATE_NO_WINDOW = 0x08000000


def gui_python():
    """콘솔 없는 pythonw.exe — python.exe 로 띄우면 프로세스마다 conhost.exe 자식이 붙어 실제
    GUI 스켈레톤(막대)과 트리 모양이 달라진다."""
    pyw = pathlib.Path(sys.executable).with_name("pythonw.exe")
    return str(pyw) if pyw.is_file() else sys.executable


def fill(mib):
    """mib MiB 를 실제로 기록해 페이지를 작업 집합에 올린다 (0 으로 두면 게으른 커밋이 된다)."""
    return bytearray(b"\x5a") * (mib * MIB)


def stopped(stop):
    """stop 파일 내용이 'stop' 이면 끝낸다 (파일을 지우지 않고 덮어써서 재사용하기 위해 내용으로 판정)."""
    try:
        return stop.read_text(encoding="utf-8").strip() == "stop"
    except OSError:
        return False


def spawn(role, args, allocs):
    cmd = [gui_python(), os.path.abspath(__file__), "--role", role,
           "--alloc", ",".join(map(str, allocs)), "--stop-file", args.stop_file,
           "--lifetime", str(args.lifetime), "--control", args.control]
    if args.exit_after_role == role:
        cmd += ["--exit-after", str(args.exit_after)]
    return subprocess.Popen(cmd, stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL,
                            creationflags=CREATE_NO_WINDOW)


def main():
    ap = argparse.ArgumentParser()
    ap.add_argument("--role", default="root", choices=("root", "a", "b", "c"))
    ap.add_argument("--alloc", default="0,0,0,0", help="root,a,b,c 가 채울 MiB")
    ap.add_argument("--dash-mib", type=int, default=0)
    ap.add_argument("--control", required=True, help="dashboard.txt 가 있는 폴더")
    ap.add_argument("--stop-file", required=True)
    ap.add_argument("--lifetime", type=float, default=300)
    ap.add_argument("--exit-after", type=float, default=None)
    ap.add_argument("--exit-after-role", default=None, help="exit-after 를 적용할 역할 (자식에게 전달)")
    args = ap.parse_args()

    allocs = [int(x) for x in args.alloc.split(",")]
    mine = {"root": allocs[0], "a": allocs[1], "b": allocs[2], "c": allocs[3]}[args.role]
    kids = []
    if args.role == "root":
        kids = [spawn("a", args, allocs), spawn("b", args, allocs)]
    elif args.role == "b":
        kids = [spawn("c", args, allocs)]
    block = fill(mine) if mine else None
    self_exit = args.exit_after is not None and args.exit_after_role in (None, args.role)
    dash, start = None, time.monotonic()
    control = pathlib.Path(args.control) / "dashboard.txt"
    stop = pathlib.Path(args.stop_file)
    while time.monotonic() - start < args.lifetime and not stopped(stop):
        if self_exit and time.monotonic() - start >= args.exit_after:
            break
        if args.role == "root" and args.dash_mib and control.exists():
            state = control.read_text(encoding="utf-8").strip()
            if state == "open" and dash is None:
                dash = fill(args.dash_mib)
            elif state == "close" and dash is not None:
                dash = None
        time.sleep(0.2)
    del block, dash
    for kid in kids:
        if not self_exit:
            kid.wait()  # 먼저 끝나는 시험(self_exit)에서는 자식을 기다리지 않는다 (고아 상태 유지)


if __name__ == "__main__":
    main()
