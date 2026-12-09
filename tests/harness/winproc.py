"""프로세스 목록·메모리 측정용 Win32 래퍼 (ctypes, 표준 라이브러리만).

사용하는 API (공식 문서 대조는 README 의 evidence 표):
  CreateToolhelp32Snapshot / Process32FirstW / Process32NextW  - 프로세스 목록과 부모 PID
  OpenProcess / GetProcessTimes / CloseHandle                  - 생성 시각(PID 재사용 방지)
  K32GetProcessMemoryInfo + PROCESS_MEMORY_COUNTERS_EX         - Private Bytes(PrivateUsage), WS
  K32QueryWorkingSet + PSAPI_WORKING_SET_BLOCK                 - Private Working Set

Private Working Set = 작업 집합 페이지 중 Shared 비트가 0 인 페이지 수 x 4096.
"""

import ctypes
import time
from ctypes import wintypes as wt

if ctypes.sizeof(ctypes.c_void_p) != 8:
    raise RuntimeError("64비트 파이썬 필요 (PSAPI_WORKING_SET_BLOCK 비트 배치가 64비트 기준)")

kernel32 = ctypes.WinDLL("kernel32", use_last_error=True)

TH32CS_SNAPPROCESS = 0x2
PROCESS_QUERY_INFORMATION = 0x0400
PROCESS_VM_READ = 0x0010
PROCESS_QUERY_LIMITED_INFORMATION = 0x1000
ERROR_BAD_LENGTH = 24
ERROR_ACCESS_DENIED = 5
ERROR_INVALID_PARAMETER = 87  # OpenProcess: 그 PID 의 프로세스가 없음
SYNCHRONIZE = 0x00100000
WAIT_OBJECT_0 = 0
PAGE_SIZE = 4096
SHARED_BIT = 8  # Protection:5, ShareCount:3, Shared:1 -> Shared 는 하위 9번째 비트
INVALID_HANDLE = ctypes.c_void_p(-1).value


class PROCESSENTRY32W(ctypes.Structure):
    _fields_ = [("dwSize", wt.DWORD), ("cntUsage", wt.DWORD), ("th32ProcessID", wt.DWORD),
                ("th32DefaultHeapID", ctypes.c_size_t), ("th32ModuleID", wt.DWORD),
                ("cntThreads", wt.DWORD), ("th32ParentProcessID", wt.DWORD),
                ("pcPriClassBase", wt.LONG), ("dwFlags", wt.DWORD), ("szExeFile", wt.WCHAR * 260)]


class PROCESS_MEMORY_COUNTERS_EX(ctypes.Structure):
    _fields_ = [("cb", wt.DWORD), ("PageFaultCount", wt.DWORD),
                ("PeakWorkingSetSize", ctypes.c_size_t), ("WorkingSetSize", ctypes.c_size_t),
                ("QuotaPeakPagedPoolUsage", ctypes.c_size_t), ("QuotaPagedPoolUsage", ctypes.c_size_t),
                ("QuotaPeakNonPagedPoolUsage", ctypes.c_size_t), ("QuotaNonPagedPoolUsage", ctypes.c_size_t),
                ("PagefileUsage", ctypes.c_size_t), ("PeakPagefileUsage", ctypes.c_size_t),
                ("PrivateUsage", ctypes.c_size_t)]


kernel32.CreateToolhelp32Snapshot.argtypes = [wt.DWORD, wt.DWORD]
kernel32.CreateToolhelp32Snapshot.restype = wt.HANDLE
kernel32.Process32FirstW.argtypes = [wt.HANDLE, ctypes.POINTER(PROCESSENTRY32W)]
kernel32.Process32FirstW.restype = wt.BOOL
kernel32.Process32NextW.argtypes = [wt.HANDLE, ctypes.POINTER(PROCESSENTRY32W)]
kernel32.Process32NextW.restype = wt.BOOL
kernel32.OpenProcess.argtypes = [wt.DWORD, wt.BOOL, wt.DWORD]
kernel32.OpenProcess.restype = wt.HANDLE
kernel32.CloseHandle.argtypes = [wt.HANDLE]
kernel32.CloseHandle.restype = wt.BOOL
kernel32.GetProcessTimes.argtypes = [wt.HANDLE, ctypes.POINTER(wt.FILETIME), ctypes.POINTER(wt.FILETIME),
                                     ctypes.POINTER(wt.FILETIME), ctypes.POINTER(wt.FILETIME)]
kernel32.GetProcessTimes.restype = wt.BOOL
kernel32.K32GetProcessMemoryInfo.argtypes = [wt.HANDLE, ctypes.POINTER(PROCESS_MEMORY_COUNTERS_EX), wt.DWORD]
kernel32.K32GetProcessMemoryInfo.restype = wt.BOOL
kernel32.K32QueryWorkingSet.argtypes = [wt.HANDLE, ctypes.c_void_p, wt.DWORD]
kernel32.K32QueryWorkingSet.restype = wt.BOOL
kernel32.WaitForSingleObject.argtypes = [wt.HANDLE, wt.DWORD]
kernel32.WaitForSingleObject.restype = wt.DWORD


class ProcInfo:
    __slots__ = ("pid", "ppid", "exe")

    def __init__(self, pid, ppid, exe):
        self.pid, self.ppid, self.exe = pid, ppid, exe


def list_processes():
    """현재 프로세스 스냅샷 -> [ProcInfo]."""
    snap = kernel32.CreateToolhelp32Snapshot(TH32CS_SNAPPROCESS, 0)
    if snap in (None, INVALID_HANDLE):
        raise OSError(ctypes.get_last_error(), "CreateToolhelp32Snapshot 실패")
    procs = []
    try:
        entry = PROCESSENTRY32W()
        entry.dwSize = ctypes.sizeof(entry)
        ok = kernel32.Process32FirstW(snap, ctypes.byref(entry))
        while ok:
            procs.append(ProcInfo(entry.th32ProcessID, entry.th32ParentProcessID, entry.szExeFile))
            ok = kernel32.Process32NextW(snap, ctypes.byref(entry))
    finally:
        kernel32.CloseHandle(snap)
    return procs


def _open(pid, access):
    return kernel32.OpenProcess(access, False, pid)


def creation_time(pid):
    """프로세스 생성 시각(FILETIME 정수). 열 수 없으면 None."""
    handle = _open(pid, PROCESS_QUERY_LIMITED_INFORMATION)
    if not handle:
        return None
    try:
        created, exited, kern, user = (wt.FILETIME() for _ in range(4))
        if not kernel32.GetProcessTimes(handle, *(ctypes.byref(x) for x in (created, exited, kern, user))):
            return None
        return (created.dwHighDateTime << 32) | created.dwLowDateTime
    finally:
        kernel32.CloseHandle(handle)


def _private_ws_pages(handle, hint_pages):
    """QueryWorkingSet 으로 Shared 비트가 0 인 페이지 수를 센다. 실패하면 None."""
    entries = max(hint_pages + 2048, 4096)
    for _ in range(6):  # 작업 집합이 호출 사이에 커질 수 있다 -> ERROR_BAD_LENGTH 면 키워서 재시도
        buf = (ctypes.c_uint64 * (entries + 1))()  # [0] = NumberOfEntries, [1:] = PSAPI_WORKING_SET_BLOCK
        if kernel32.K32QueryWorkingSet(handle, buf, ctypes.sizeof(buf)):
            count = min(buf[0], entries)
            return sum(1 for w in buf[1:1 + count] if not (w >> SHARED_BIT) & 1)
        if ctypes.get_last_error() != ERROR_BAD_LENGTH:
            return None
        entries = int(max(buf[0], entries) * 1.25) + 1024  # 실패 시에도 NumberOfEntries 에 필요한 수가 들어온다
    return None


def memory_of(pid):
    """-> dict(private_ws, private_bytes, ws, status). 접근 불가 값은 None.

    status: ok | partial (Private WS 만 못 읽음) | denied (아무것도 못 읽음) | gone (열 수 없음 - 이미 없음)
    (`exited` 는 여기서 정하지 않는다: 읽기에 실패한 프로세스가 '종료 중'인지는 has_exited 로 따로 확인 - memsample)
    """
    handle = _open(pid, PROCESS_QUERY_INFORMATION | PROCESS_VM_READ)
    full = bool(handle)
    if not handle:
        handle = _open(pid, PROCESS_QUERY_LIMITED_INFORMATION)
    if not handle:
        return {"private_ws": None, "private_bytes": None, "ws": None,
                "status": "denied" if ctypes.get_last_error() == 5 else "gone"}
    try:
        counters = PROCESS_MEMORY_COUNTERS_EX()
        counters.cb = ctypes.sizeof(counters)
        if not kernel32.K32GetProcessMemoryInfo(handle, ctypes.byref(counters), counters.cb):
            return {"private_ws": None, "private_bytes": None, "ws": None, "status": "denied"}
        pages = _private_ws_pages(handle, counters.WorkingSetSize // PAGE_SIZE) if full else None
        private_ws = None if pages is None else pages * PAGE_SIZE
        return {"private_ws": private_ws, "private_bytes": counters.PrivateUsage,
                "ws": counters.WorkingSetSize, "status": "ok" if private_ws is not None else "partial"}
    finally:
        kernel32.CloseHandle(handle)


def has_exited(pid):
    """True = 종료 확인, False = 아직 실행 중, None = 알 수 없음(열 수 없음 - 권한 등).

    프로세스 객체는 종료가 끝나는 순간 신호 상태가 된다 -> WaitForSingleObject(0) == WAIT_OBJECT_0 이면 종료.
    SYNCHRONIZE 를 못 얻는 프로세스는 종료 코드 대신 '열 수 없음'(None)으로 둔다 (종료로 단정하지 않는다).
    """
    handle = _open(pid, PROCESS_QUERY_LIMITED_INFORMATION | SYNCHRONIZE)
    if not handle:
        return True if ctypes.get_last_error() == ERROR_INVALID_PARAMETER else None
    try:
        return kernel32.WaitForSingleObject(handle, 0) == WAIT_OBJECT_0
    finally:
        kernel32.CloseHandle(handle)


def exited_pids(pids, grace_s=0.3, step_s=0.05, check=None, sleep=time.sleep, clock=time.monotonic):
    """읽기에 실패한 프로세스들 중 '종료가 확인된' PID 집합.

    종료 중인 프로세스는 읽기가 실패한 순간에는 아직 신호 상태가 아닐 수 있어, 전부 판정되거나 grace_s 가 지날 때까지
    step_s 간격으로 다시 본다. 끝까지 종료가 확인되지 않은 PID(살아 있는데 못 읽음)는 포함하지 않는다.
    check/sleep/clock 은 시험용 주입."""
    check = check or has_exited
    pending, done = set(pids), set()
    deadline = clock() + grace_s
    while pending:
        for pid in list(pending):
            state = check(pid)
            if state:
                done.add(pid)
                pending.discard(pid)
            elif state is None:  # 열 수 없음 - 기다려도 알 수 없다
                pending.discard(pid)
        if not pending or clock() >= deadline:
            break
        sleep(step_s)
    return done
