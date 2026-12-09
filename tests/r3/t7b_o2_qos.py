"""R3-D7 O-2 원인 가르기 - 같은 pcdeck.exe 프로세스 안에서 같은 격리본(파일 12,000개)을 예약 점검 경로(돌아가며 해시)로
여러 번 해시하면서 프로세스 QoS 만 바꾼다(관측 전용).

  set PCDECK_T7B_EXE=<빌드 폴더>\\target\\release\\pcdeck.exe
  python -I -X utf8 tests/r3/t7b_o2_qos.py <o2-rs 시험 트리 이름(%TEMP%\\pcdeck-r3 아래)> <그 실행의 PCDECK_HOME 이름(%TEMP%\\pcdeck-r1t6 아래)>

순서(대시보드 닫음, 앱 창은 막대만):
  1) 그대로(OS 가 정한 QoS)                       -> `storage check` -> 끝날 때까지 초
  2) SetProcessInformation(ProcessPowerThrottling, 실행 속도 조절 끔 = HighQoS 고정) -> 다시
  3) 실행 속도 조절 켬(EcoQoS 고정)                -> 다시
  4) 대시보드 열어 앞에 둔 채(OS 가 정한 QoS)     -> 다시
하네스가 바꾸는 것은 이 시험 프로세스의 QoS 뿐(같은 사용자가 띄운 자식 프로세스 - 관리자 권한 없음). 강제 종료 없음, 지우지 않음.
"""
import ctypes
import ctypes.wintypes as wt
import os
import pathlib
import re
import sys
import time

sys.path.insert(0, str(pathlib.Path(__file__).resolve().parents[2]))
from tests.r3.t7b_common import R3_ROOT, TEMP, open_dash, quit_app, save, setup_utf8  # noqa: E402
from tests.r3.t7b_restart import reopen  # noqa: E402

k32 = ctypes.WinDLL("kernel32", use_last_error=True)
PROCESS_SET_INFORMATION = 0x0200
PROCESS_QUERY_LIMITED_INFORMATION = 0x1000
ProcessPowerThrottling = 4
PROCESS_POWER_THROTTLING_CURRENT_VERSION = 1
PROCESS_POWER_THROTTLING_EXECUTION_SPEED = 0x1


class PPTS(ctypes.Structure):
    _fields_ = [("Version", wt.ULONG), ("ControlMask", wt.ULONG), ("StateMask", wt.ULONG)]


k32.OpenProcess.restype = wt.HANDLE
k32.OpenProcess.argtypes = [wt.DWORD, wt.BOOL, wt.DWORD]
k32.SetProcessInformation.argtypes = [wt.HANDLE, ctypes.c_int, ctypes.c_void_p, wt.DWORD]
k32.SetProcessInformation.restype = wt.BOOL
k32.CloseHandle.argtypes = [wt.HANDLE]


def set_eco(pid, eco):
    """eco = True(EcoQoS 고정) / False(HighQoS 고정) / None(제어 비트 0 = 시스템이 정함)."""
    h = k32.OpenProcess(PROCESS_SET_INFORMATION | PROCESS_QUERY_LIMITED_INFORMATION, False, pid)
    if not h:
        return "open-failed %d" % ctypes.get_last_error()
    try:
        ctl = 0 if eco is None else PROCESS_POWER_THROTTLING_EXECUTION_SPEED
        st = PPTS(PROCESS_POWER_THROTTLING_CURRENT_VERSION, ctl, PROCESS_POWER_THROTTLING_EXECUTION_SPEED if eco else 0)
        ok = k32.SetProcessInformation(h, ProcessPowerThrottling, ctypes.byref(st), ctypes.sizeof(st))
        return "ok" if ok else "set-failed %d" % ctypes.get_last_error()
    finally:
        k32.CloseHandle(h)


def run_check(app):
    n = len(app.events_lines())
    t0 = time.monotonic()
    app.command("storage check")
    if not app.wait_event("storage-check-forced", timeout=20, since=n):
        return None
    # 예약 점검 스레드가 잠금을 쥔다 -> storage status 의 job 이 None 이 될 때까지
    time.sleep(1.0)
    while time.monotonic() - t0 < 900:
        m = len(app.events_lines())
        app.command("storage status")
        ln = app.wait_event("storage-status", timeout=10, since=m)
        if ln and re.search(r"job: None", ln):
            return round(time.monotonic() - t0, 1)
        time.sleep(1.0)
    return None


def main():
    setup_utf8()
    tree = R3_ROOT / sys.argv[1]
    home = TEMP / "pcdeck-r1t6" / sys.argv[2]
    assert tree.is_dir() and (home / "pcdeck.db").exists(), "시험 트리·홈"
    rep = {"tree": "%TEMP%\\pcdeck-r3\\" + sys.argv[1]}
    app = reopen(home, tree).start(wait_s=30)
    try:
        app.wait_event("storage-startup", timeout=120)
        pid = app.pid
        rep["1_os_default_s"] = run_check(app)
        rep["2_set_highqos"] = set_eco(pid, False)
        rep["2_highqos_s"] = run_check(app)
        rep["3_set_ecoqos"] = set_eco(pid, True)
        rep["3_ecoqos_s"] = run_check(app)
        d, ok = open_dash(app)
        rep["4_dashboard_open"] = ok
        rep["4_set_default"] = set_eco(pid, None)
        rep["4_dash_s"] = run_check(app)
        print(rep)
    finally:
        rep["exit"] = quit_app(app, timeout=60)
    out = save("o2qos", rep)
    print(rep)
    print("->", str(out).replace(str(R3_ROOT), "%TEMP%\\pcdeck-r3"))


if __name__ == "__main__":
    sys.exit(main())
