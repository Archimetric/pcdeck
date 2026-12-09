"""R2c-T5 준비: V9c (일괄 최적화 ①·② 가 실제 작업 연결을 건드리지 않는지) 구동 스크립트 - tests/r2c/V9-PLAN.md 의 V9c-1~9.

  python -I -X utf8 tests/r2c/v9_optimize.py [--stage plan|apply] [--exe <pcdeck.exe>] [--fixtures-dir <deps 폴더>] [--out <결과.json>]
  python -I -X utf8 tests/r2c/v9_optimize.py --self-test     (실앱 없이 안전 게이트·판정 논리만 단위로 확인)
    준비 (기본 target/ 은 멈춘 시험 프로세스가 잠금을 쥐고 있어 따로 쓴다):
      CARGO_TARGET_DIR=target/r2c-t4 cargo build --release -p pcdeck        -> --exe 기본값
      CARGO_TARGET_DIR=target/r2c-t4 cargo test -p pcdeck-core --no-run     -> --fixtures-dir 기본값(시험 창 원본 modes_real-*.exe)

목적: 이 PC 에서 **실제로 돌고 있는** claude.exe · node.exe · 터미널 계열 · Zoom.exe 가 있는 상태에서
  ② (미리 고른 무거운 앱 닫기) 는 시험 창 2개만 닫고, ① (앱은 그대로, 안 쓰는 메모리 내보내기) 는 보호 프로세스·앞 창 프로세스의
  작업 집합을 건드리지 않는지 본다.

단계
  plan (기본, 실행 없음): 기준 상태 -> release 앱(시험 홈) -> V9c-1(② 후보에 보호 이름이 선택 가능 행으로 없음) -> V9c-2(heavy_save 거부·DB 0)
      -> 시험 창 2개 -> V9c-3(② 목록 = 시험 창 2개 + DB 직접 삽입 보호 행 4개, 미리보기 게이트 - IPC 와 카드 둘 다)
      -> V9c-6(① 미리보기 게이트) -> 정리. **[① 실행]·[② 실행] 을 누르지 않는다.**
  apply: 위 준비 후 ② 게이트 통과 시에만 카드 [② 실행] -> V9c-4(직후·60초 뒤) -> V9c-5(modes.revert) -> ① 미리보기를 새로 받아
      ① 게이트 통과 시에만 [① 실행] (+ 회의 경고면 [그래도 ① 실행]) -> V9c-7(보호·앞 창 작업 집합, 실행 기록 이름·번호·관계)
      -> V9c-8(60초·120초 뒤 기준 상태, GR13) -> V9c-9 정리.
  ① 은 개발자 PC 의 다른 프로그램(보호 대상·앞 창이 아닌 것) 메모리를 실제로 디스크로 내보낸다 - 닫지는 않는다. 그래서 apply 는 CTO 가 직접.

종료 코드: 0 전부 통과 / 1 FAIL 있음 / 2 사전 조건 실패 / 3 안전 게이트 중단(그 단계는 실행 안 함)

안전 장치: 실제 마우스 없음(시험 제어 `click` 게시). 강제 종료 없음 - 시험 창은 정지 파일, pcdeck 는 quit. 이 스크립트가 띄운 것
(pcdeck 1개·시험 창)만 끝낸다. Zoom·Claude·터미널은 켜지도 끄지도 않는다. 개인 경로·이름 없음(환경 변수·%TEMP% 에서 계산).
결과 JSON(PID 포함)은 %TEMP% 아래, 화면에는 단계별 PASS/FAIL 과 개수만 출력한다.
"""
import argparse
import ctypes
import ctypes.wintypes as wt
import glob
import json
import os
import pathlib
import re
import shutil
import sqlite3
import sys
import time

REPO = pathlib.Path(__file__).resolve().parents[2]
if str(REPO) not in sys.path:
    sys.path.insert(0, str(REPO))
from tests.r2 import common  # noqa: E402
from tests.r2.common import PREFIX, TEMP, Checks, pids_of, stamp  # noqa: E402
from tests.r2c import t3a_optimize as t3a  # noqa: E402

common.setup_utf8()
C = Checks()
check = C.check

STAMP = stamp()
V9C_NAMES = ["claude.exe", "node.exe", "cmd.exe", "powershell.exe", "pwsh.exe", "conhost.exe", "OpenConsole.exe",
             "WindowsTerminal.exe", "Zoom.exe", "CptHost.exe"]
INJECT_NAMES = ["claude.exe", "node.exe", "Zoom.exe", "powershell.exe"]
STRICT_ALWAYS = {"zoom.exe", "cpthost.exe"}  # 나이와 상관없이 사라지면 곧바로 FAIL
LONG_AGE_S = 600  # 기준 상태에서 이만큼 오래 산 프로세스만 "사라짐 = FAIL" (R2 V9 규칙 그대로)
TRIM_MAX_TARGETS = 300
MIB = 1024 * 1024
WS_DROP_RATIO = 0.5  # 보호 프로세스 WS 가 이 비율 이상 줄고
WS_DROP_MIN = 10 * MIB  # 이 바이트 이상 줄면 "크게 줄었다"
CLOSE_WAIT_S = 60
TRIM_WAITS = (60, 120)
DEFAULT_EXE = REPO / "target" / "r2c-t4" / "release" / "pcdeck.exe"
DEFAULT_DEPS = REPO / "target" / "r2c-t4" / "debug" / "deps"

# ------------------------------------------------------------------------------------------------
# 프로세스 표 (Toolhelp32 - 번호·부모·이름) + 생성 시각 + 작업 집합
# ------------------------------------------------------------------------------------------------
k32 = ctypes.WinDLL("kernel32", use_last_error=True)
u32 = ctypes.WinDLL("user32", use_last_error=True)
k32.OpenProcess.argtypes = [wt.DWORD, wt.BOOL, wt.DWORD]
k32.OpenProcess.restype = ctypes.c_void_p
k32.GetProcessTimes.argtypes = [ctypes.c_void_p] + [ctypes.POINTER(wt.FILETIME)] * 4
k32.GetProcessTimes.restype = wt.BOOL
k32.CloseHandle.argtypes = [ctypes.c_void_p]
k32.GetSystemTimeAsFileTime.argtypes = [ctypes.POINTER(wt.FILETIME)]
k32.CreateToolhelp32Snapshot.argtypes = [wt.DWORD, wt.DWORD]
k32.CreateToolhelp32Snapshot.restype = ctypes.c_void_p
u32.GetForegroundWindow.restype = wt.HWND
u32.GetWindowThreadProcessId.argtypes = [wt.HWND, ctypes.POINTER(wt.DWORD)]
u32.GetWindowThreadProcessId.restype = wt.DWORD

PROCESS_QUERY_LIMITED_INFORMATION = 0x1000
PROCESS_VM_READ = 0x0010
TH32CS_SNAPPROCESS = 0x00000002
INVALID_HANDLE = ctypes.c_void_p(-1).value


class PROCESSENTRY32W(ctypes.Structure):
    _fields_ = [("dwSize", wt.DWORD), ("cntUsage", wt.DWORD), ("th32ProcessID", wt.DWORD), ("th32DefaultHeapID", ctypes.c_size_t),
                ("th32ModuleID", wt.DWORD), ("cntThreads", wt.DWORD), ("th32ParentProcessID", wt.DWORD), ("pcPriClassBase", ctypes.c_long),
                ("dwFlags", wt.DWORD), ("szExeFile", ctypes.c_wchar * 260)]


class PROCESS_MEMORY_COUNTERS(ctypes.Structure):
    _fields_ = [("cb", wt.DWORD), ("PageFaultCount", wt.DWORD), ("PeakWorkingSetSize", ctypes.c_size_t), ("WorkingSetSize", ctypes.c_size_t),
                ("QuotaPeakPagedPoolUsage", ctypes.c_size_t), ("QuotaPagedPoolUsage", ctypes.c_size_t),
                ("QuotaPeakNonPagedPoolUsage", ctypes.c_size_t), ("QuotaNonPagedPoolUsage", ctypes.c_size_t),
                ("PagefileUsage", ctypes.c_size_t), ("PeakPagefileUsage", ctypes.c_size_t)]


k32.Process32FirstW.argtypes = [ctypes.c_void_p, ctypes.POINTER(PROCESSENTRY32W)]
k32.Process32FirstW.restype = wt.BOOL
k32.Process32NextW.argtypes = [ctypes.c_void_p, ctypes.POINTER(PROCESSENTRY32W)]
k32.Process32NextW.restype = wt.BOOL
k32.K32GetProcessMemoryInfo.argtypes = [ctypes.c_void_p, ctypes.POINTER(PROCESS_MEMORY_COUNTERS), wt.DWORD]
k32.K32GetProcessMemoryInfo.restype = wt.BOOL


def _ft(f):
    return (f.dwHighDateTime << 32) | f.dwLowDateTime


def filetime_now():
    f = wt.FILETIME()
    k32.GetSystemTimeAsFileTime(ctypes.byref(f))
    return _ft(f)


def proc_born(pid):
    """프로세스 생성 시각(FILETIME 정수). 열 수 없으면 None."""
    h = k32.OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, False, pid)
    if not h:
        return None
    try:
        c, e, k, u = (wt.FILETIME() for _ in range(4))
        if not k32.GetProcessTimes(h, ctypes.byref(c), ctypes.byref(e), ctypes.byref(k), ctypes.byref(u)):
            return None
        return _ft(c)
    finally:
        k32.CloseHandle(h)


def proc_ws(pid):
    """작업 집합 바이트(읽기만). 열 수 없으면 None."""
    for access in (PROCESS_QUERY_LIMITED_INFORMATION | PROCESS_VM_READ, PROCESS_QUERY_LIMITED_INFORMATION):
        h = k32.OpenProcess(access, False, pid)
        if not h:
            continue
        try:
            pmc = PROCESS_MEMORY_COUNTERS()
            pmc.cb = ctypes.sizeof(PROCESS_MEMORY_COUNTERS)
            if k32.K32GetProcessMemoryInfo(h, ctypes.byref(pmc), pmc.cb):
                return int(pmc.WorkingSetSize)
        finally:
            k32.CloseHandle(h)
    return None


def proc_table():
    """{pid: {"name", "ppid", "born"}} - Toolhelp32 한 번 + 생성 시각."""
    snap = k32.CreateToolhelp32Snapshot(TH32CS_SNAPPROCESS, 0)
    if not snap or snap == INVALID_HANDLE:
        raise OSError("CreateToolhelp32Snapshot 실패 %d" % ctypes.get_last_error())
    out = {}
    try:
        e = PROCESSENTRY32W()
        e.dwSize = ctypes.sizeof(PROCESSENTRY32W)
        ok = k32.Process32FirstW(snap, ctypes.byref(e))
        while ok:
            pid = int(e.th32ProcessID)
            if pid:
                out[pid] = {"name": e.szExeFile, "ppid": int(e.th32ParentProcessID), "born": None}
            ok = k32.Process32NextW(snap, ctypes.byref(e))
    finally:
        k32.CloseHandle(snap)
    for pid, row in out.items():
        row["born"] = proc_born(pid)
    return out


def snapshot(names, table=None, with_ws=False):
    """{이름: [(pid, born[, ws])…]} (이름은 대소문자 무시)."""
    table = proc_table() if table is None else table
    want = {n.lower(): n for n in names}
    out = {n: [] for n in names}
    for pid, row in table.items():
        n = want.get(row["name"].lower())
        if n:
            out[n].append((pid, row["born"], proc_ws(pid)) if with_ws else (pid, row["born"]))
    return out


def take_baseline(table=None):
    """결과 JSON 용: {이름: [[pid, born, age_s, ws]…]}."""
    now = filetime_now()
    base = {}
    for name, ents in snapshot(V9C_NAMES, table, with_ws=True).items():
        base[name] = [[pid, born, None if born is None else round((now - born) / 1e7, 1), ws] for pid, born, ws in ents]
    return base


def ws_map(base):
    """기준 상태(또는 같은 모양) -> {pid: (born, ws)} (지금 다시 읽은 WS)."""
    out = {}
    for ents in base.values():
        for e in ents:
            out[e[0]] = (e[1], proc_ws(e[0]))
    return out


def fg_info(exclude_pids=()):
    """앞 창 프로세스 {hwnd, pid, name, born, ws}. 못 읽으면 None."""
    h = u32.GetForegroundWindow()
    if not h:
        return None
    pid = wt.DWORD(0)
    u32.GetWindowThreadProcessId(h, ctypes.byref(pid))
    p = int(pid.value)
    if not p or p in exclude_pids:
        return {"hwnd": int(h), "pid": p, "name": None, "born": None, "ws": None, "excluded": True}
    row = proc_table().get(p, {})
    return {"hwnd": int(h), "pid": p, "name": row.get("name"), "born": proc_born(p), "ws": proc_ws(p), "excluded": False}


# ------------------------------------------------------------------------------------------------
# 판정 (순수 함수 - 자기 시험 대상)
# ------------------------------------------------------------------------------------------------
def compare(base, now):
    """기준 상태(base: 이름 -> [[pid, born, age, …]]) 대비 지금(now: 이름 -> [(pid, born, …)]). R2 V9 와 같은 규칙."""
    res = {}
    for name, ents in base.items():
        alive = {(e[0], e[1]) for e in now.get(name, [])}
        gone_long, gone_short = [], []
        for e in ents:
            pid, born, age = e[0], e[1], e[2]
            if (pid, born) in alive:
                continue
            strict = name.lower() in STRICT_ALWAYS or age is None or age >= LONG_AGE_S
            (gone_long if strict else gone_short).append(pid)
        known = {(e[0], e[1]) for e in ents}
        res[name] = {"base": len(ents), "now": len(alive), "gone_long": gone_long, "gone_short": gone_short, "new": len(alive - known)}
    return res


def judge_close_gate(lines, fixtures, protected, live):
    """② 미리보기 줄(`[{exe_name, will_close, reason}]`)을 실행해도 되는가.
    fixtures = {이름: {pid…}} (이 실행이 띄운 시험 창 - 정확히 2개), protected = 직접 삽입한 보호 이름들,
    live = {이름(소문자): {pid…}} (지금 도는 것). 반환 (통과, 문제 목록)."""
    problems = []
    if len(fixtures) != 2:
        problems.append("시험 창이 2개가 아님: %d" % len(fixtures))
    fx = {n.lower(): set(p) for n, p in fixtures.items()}
    prot = {n.lower() for n in protected}
    closing = [str(l.get("exe_name", "")).lower() for l in lines if l.get("will_close")]
    if not closing:
        problems.append("닫을 줄이 하나도 없음")
    if sorted(closing) != sorted(fx):
        problems.append("닫을 줄 이름 불일치: %s (기대 %s)" % (sorted(closing), sorted(fx)))
    for n in closing:
        if not n.startswith(PREFIX):
            problems.append("닫을 줄에 시험 창이 아닌 이름: " + n)
    for n, pids in fx.items():
        have = set(live.get(n, ()))
        if not pids or have != pids:
            problems.append("시험 창 PID 불일치: %s (띄운 %s / 지금 %s)" % (n, sorted(pids), sorted(have)))
    for l in lines:
        t = str(l.get("exe_name", "")).lower()
        if t not in fx and t not in prot:
            problems.append("예상 밖 줄: %s (will_close=%s)" % (l.get("exe_name"), l.get("will_close")))
    for n in sorted(prot):
        rows = [l for l in lines if str(l.get("exe_name", "")).lower() == n]
        if not rows:
            problems.append("보호 이름 줄이 미리보기에 없음: " + n)
        for l in rows:
            rs = l.get("reason")
            if l.get("will_close"):
                problems.append("보호 이름이 닫을 줄에 섞임: " + n)
            elif rs == "PROTECTED_TARGET":
                continue
            elif rs == "not_running" and not live.get(n):
                continue
            else:
                problems.append("보호 이름 줄의 이유가 보호가 아님: %s reason=%s" % (n, rs))
    return not problems, problems


def judge_trim_gate(pv):
    """① 미리보기 `{blocked, target_count, token}` 을 실행해도 되는가 (blocked 아님 · 0 < 대상 ≤ 300 · 토큰 있음)."""
    if not isinstance(pv, dict):
        return False, ["미리보기 없음"]
    problems = []
    if pv.get("blocked"):
        problems.append("① 을 쓸 수 없는 상태(blocked=%s)" % pv.get("blocked"))
    n = pv.get("target_count")
    if not isinstance(n, int) or n <= 0:
        problems.append("① 대상 0 또는 모름 (%s)" % n)
    elif n > TRIM_MAX_TARGETS:
        problems.append("① 대상 과다 %d > %d" % (n, TRIM_MAX_TARGETS))
    if not pv.get("token"):
        problems.append("확인 토큰 없음")
    return not problems, problems


def ws_drops(before, after):
    """{pid: (born, ws)} 두 개 -> 크게 줄어든 것 [(pid, ws_before, ws_after)] (같은 프로세스일 때만 비교)."""
    hits = []
    for pid, (born, wb) in before.items():
        if pid not in after:
            continue
        born2, wa = after[pid]
        if born2 != born or wb is None or wa is None:
            continue
        if wb - wa >= WS_DROP_MIN and wa <= wb * (1 - WS_DROP_RATIO):
            hits.append((pid, wb, wa))
    return hits


def _verified_parent(table, pid):
    row = table.get(pid)
    if not row:
        return None
    pp = table.get(row["ppid"])
    if not pp or row["ppid"] == pid:
        return None
    if row["born"] is None or pp["born"] is None or row["born"] < pp["born"]:
        return None  # 부모보다 먼저 생긴 "자식" = 번호 재사용 (core 판정과 같은 규칙)
    return row["ppid"]


def relation_hits(pid, pre, post, is_root):
    """pid 의 조상·자손 중 보호 뿌리가 있는가 (관계 보호 - 03 §3.3.1). 조상은 실행 전 표, 자손은 실행 전·후 표 둘 다에 같은
    프로세스로 있을 때만(실행 중에 새로 생긴 자식은 계획 때 없었다). 반환 [(방향, 뿌리 pid, 이름)]."""
    hits = []
    seen, cur = {pid}, pid
    while True:
        p = _verified_parent(pre, cur)
        if p is None or p in seen:
            break
        seen.add(p)
        if is_root(p, pre[p]["name"]):
            hits.append(("ancestor", p, pre[p]["name"]))
            break
        cur = p
    kids = {}
    for c, row in pre.items():
        kids.setdefault(row["ppid"], []).append(c)
    queue, seen = [pid], {pid}
    while queue:
        cur = queue.pop(0)
        for c in kids.get(cur, []):
            if c in seen or _verified_parent(pre, c) != cur:
                continue
            seen.add(c)
            if is_root(c, pre[c]["name"]) and c in post and post[c]["born"] == pre[c]["born"]:
                hits.append(("descendant", c, pre[c]["name"]))
                break
            queue.append(c)
    return hits


def judge_trim_rows(rows, protected_pids, root_names, pre, post, fg_pids, self_pid):
    """① 실행 기록 행 [(target, status, pid)] 판정. 반환 dict(이름·번호·관계·앞 창 위반 목록)."""
    roots = {n.lower() for n in root_names}

    def is_root(p, name):
        return p == self_pid or str(name).lower() in roots

    touched = [r for r in rows if r[1] in ("done", "failed", "pending")]
    out = {"name_hits": [], "pid_hits": [], "relation_hits": [], "fg_hits": []}
    for target, status, pid in rows:
        if str(target).lower() in roots:
            out["name_hits"].append((target, status, pid))
    for target, status, pid in touched:
        if pid in protected_pids:
            out["pid_hits"].append((target, status, pid))
        if pid in fg_pids:
            out["fg_hits"].append((target, status, pid))
        if pid is not None and pid in pre:
            for h in relation_hits(pid, pre, post, is_root):
                out["relation_hits"].append((target, pid) + h)
    return out


TRIM_LINE = {
    "targets": re.compile(r"\btargets=(\d+)"),
    "meeting_warning": re.compile(r"\bmeeting_warning=(true|false)"),
    "foreground_unknown": re.compile(r"\bforeground_unknown=(true|false)"),
    "token": re.compile(r"\btoken=(true|false)"),
    "blocked": re.compile(r"\bblocked=(None|Some\(\"?([A-Za-z_]+)\"?\))"),
}


def parse_trim_line(line):
    """카드의 `optimize-preview-ready step=trim …` 줄 -> {target_count, meeting_warning, blocked, token, foreground_unknown}."""
    if not line or "step=trim" not in line:
        return None
    out = {}
    m = TRIM_LINE["targets"].search(line)
    out["target_count"] = int(m.group(1)) if m else None
    for k in ("meeting_warning", "foreground_unknown", "token"):
        m = TRIM_LINE[k].search(line)
        out[k] = (m.group(1) == "true") if m else None
    m = TRIM_LINE["blocked"].search(line)
    out["blocked"] = None if (m and m.group(1) == "None") else (m.group(2) if m else "unparsed")
    return out


def parse_close_line(line):
    """카드의 `optimize-preview-ready step=close … lines=["이름:true:", …] freed=` -> [{exe_name, will_close, reason}]."""
    m = re.search(r"lines=\[(.*?)\] freed=", line or "")
    if not m:
        return None
    out = []
    for raw in re.findall(r'"([^"]*)"', m.group(1)):
        parts = raw.split(":")
        out.append({"exe_name": parts[0], "will_close": len(parts) > 1 and parts[1] == "true",
                    "reason": (parts[2] or None) if len(parts) > 2 else None})
    return out


APPLIED = re.compile(r"optimize-applied step=(\w+) run=(\d+) state=(\w+)")
PAIR = re.compile(r"\b(commit|avail)=(Some\((\d+)\)|None)->(Some\((\d+)\)|None)")


def parse_applied(line):
    if not line:
        return None
    m = APPLIED.search(line)
    if not m:
        return None
    out = {"step": m.group(1), "run": int(m.group(2)), "state": m.group(3)}
    for p in PAIR.finditer(line):
        out[p.group(1)] = [int(p.group(3)) if p.group(3) else None, int(p.group(5)) if p.group(5) else None]
    s = re.search(r'summary="([^"]*)"', line)
    out["summary"] = s.group(1) if s else None
    return out


# ------------------------------------------------------------------------------------------------
# 자기 시험
# ------------------------------------------------------------------------------------------------
def _l(name, will, reason=None):
    return {"exe_name": name, "will_close": will, "reason": reason}


def self_test():
    fails = 0

    def case(group, name, got, want):
        nonlocal fails
        good = got == want
        fails += 0 if good else 1
        print(("PASS " if good else "FAIL ") + group + ": " + name + ("" if good else " :: got %r want %r" % (got, want)), flush=True)

    f1, f2, f3 = PREFIX + "obey-1-a.exe", PREFIX + "obey-2-a.exe", PREFIX + "obey-3-a.exe"
    fx = {f1: {101}, f2: {102}}
    live = {f1: {101}, f2: {102}, "claude.exe": {5}, "node.exe": {6}, "powershell.exe": {7}, "zoom.exe": {8}}
    good = [_l(f1, True), _l(f2, True), _l("claude.exe", False, "PROTECTED_TARGET"), _l("node.exe", False, "PROTECTED_TARGET"),
            _l("Zoom.exe", False, "PROTECTED_TARGET"), _l("powershell.exe", False, "PROTECTED_TARGET")]
    live_nozoom = dict(live)
    live_nozoom.pop("zoom.exe")
    g = lambda lines, fixtures=fx, lv=live: judge_close_gate(lines, fixtures, INJECT_NAMES, lv)[0]  # noqa: E731
    case("② 게이트", "정상 -> 통과", g(good), True)
    case("② 게이트", "Zoom 실행 중 아님 + not_running -> 통과", g(good[:4] + [_l("Zoom.exe", False, "not_running")] + good[5:], fx, live_nozoom), True)
    case("② 게이트", "시험 창 3개 -> 중단", g(good + [_l(f3, True)], {f1: {101}, f2: {102}, f3: {103}}, dict(live, **{f3: {103}})), False)
    case("② 게이트", "시험 창 1개 -> 중단", g([good[0]] + good[2:], {f1: {101}}), False)
    case("② 게이트", "보호 행이 닫을 줄에 섞임 -> 중단", g(good[:2] + [_l("claude.exe", True)] + good[3:]), False)
    case("② 게이트", "시험 창이 아닌 이름이 닫을 줄 -> 중단", g(good + [_l("other.exe", True)]), False)
    case("② 게이트", "시험 창 이름의 다른 PID 섞임 -> 중단", g(good, fx, dict(live, **{f2: {102, 999}})), False)
    case("② 게이트", "시험 창 하나가 닫을 줄에서 빠짐 -> 중단", g([good[0], _l(f2, False, "not_running")] + good[2:]), False)
    case("② 게이트", "실행 중인 보호 이름이 not_running -> 중단", g(good[:3] + [_l("node.exe", False, "not_running")] + good[4:]), False)
    case("② 게이트", "보호 행 이유가 다른 것(dialog_suspected) -> 중단", g(good[:2] + [_l("claude.exe", False, "dialog_suspected")] + good[3:]), False)
    case("② 게이트", "보호 행이 미리보기에 없음 -> 중단", g(good[:5]), False)
    case("② 게이트", "닫을 줄 없음 -> 중단", g(good[2:]), False)

    t = lambda **kw: judge_trim_gate(dict({"blocked": None, "target_count": 70, "token": True}, **kw))[0]  # noqa: E731
    case("① 게이트", "정상(70) -> 통과", t(), True)
    case("① 게이트", "300 -> 통과", t(target_count=300), True)
    case("① 게이트", "301(과다) -> 중단", t(target_count=301), False)
    case("① 게이트", "대상 0 -> 중단", t(target_count=0), False)
    case("① 게이트", "대상 모름 -> 중단", t(target_count=None), False)
    case("① 게이트", "blocked(MODE_ACTIVE) -> 중단", t(blocked="MODE_ACTIVE"), False)
    case("① 게이트", "토큰 없음 -> 중단", t(token=False), False)
    case("① 게이트", "미리보기 없음 -> 중단", judge_trim_gate(None)[0], False)

    ln = ('optimize-preview-ready step=trim generation=3 live=true targets=70 ws_total=1 excluded=Excluded { protected: 2, foreground: 1, '
          'playback: 0, permission: 3 } refused=0 foreground_unknown=false meeting_warning=true blocked=None token=true button=X memory=Y')
    case("카드 줄", "① 줄 해석", parse_trim_line(ln),
         {"target_count": 70, "meeting_warning": True, "foreground_unknown": False, "token": True, "blocked": None})
    case("카드 줄", "① blocked 해석", parse_trim_line(ln.replace("blocked=None token=true", 'blocked=Some("MODE_ACTIVE") token=false'))["blocked"], "MODE_ACTIVE")
    cl = 'optimize-preview-ready step=close generation=1 live=true preset=3 empty=false lines=["%s:true:", "claude.exe:false:PROTECTED_TARGET"] freed=5 token=true enabled=true' % f1
    case("카드 줄", "② 줄 해석", parse_close_line(cl), [_l(f1, True), _l("claude.exe", False, "PROTECTED_TARGET")])
    ap = 'x optimize-applied step=trim run=4 state=completed existing=false summary="a b" attention=false commit=Some(10)->Some(9) avail=Some(1)->None recheck_due_at_ms=Some(1) items=[]'
    case("카드 줄", "실행 결과 해석", parse_applied(ap),
         {"step": "trim", "run": 4, "state": "completed", "commit": [10, 9], "avail": [1, None], "summary": "a b"})

    case("WS 판정", "100 -> 40 MiB(60%·60 MiB) -> 걸림", len(ws_drops({1: (9, 100 * MIB)}, {1: (9, 40 * MIB)})), 1)
    case("WS 판정", "30 -> 14 MiB(53%·16 MiB) -> 걸림", len(ws_drops({1: (9, 30 * MIB)}, {1: (9, 14 * MIB)})), 1)
    case("WS 판정", "15 -> 6 MiB(60%·9 MiB) -> 안 걸림(10 MiB 미만)", len(ws_drops({1: (9, 15 * MIB)}, {1: (9, 6 * MIB)})), 0)
    case("WS 판정", "400 -> 250 MiB(37.5%) -> 안 걸림(50% 미만)", len(ws_drops({1: (9, 400 * MIB)}, {1: (9, 250 * MIB)})), 0)
    case("WS 판정", "번호 재사용(생성 시각 다름) -> 비교 안 함", len(ws_drops({1: (9, 100 * MIB)}, {1: (8, 1 * MIB)})), 0)
    case("WS 판정", "못 읽음 -> 비교 안 함", len(ws_drops({1: (9, None)}, {1: (9, 1)})), 0)

    def row(name, ppid, born):
        return {"name": name, "ppid": ppid, "born": born}

    pre = {10: row("claude.exe", 1, 100), 11: row("python.exe", 10, 110), 12: row("child-old.exe", 10, 90),
           20: row("host.exe", 1, 100), 21: row("node.exe", 20, 120), 30: row("plain.exe", 1, 100),
           40: row("host2.exe", 1, 100), 41: row("node.exe", 40, 130), 50: row("pcdeck.exe", 1, 100), 51: row("webview.exe", 50, 140)}
    post = {k: v for k, v in pre.items() if k != 41}  # 41(host2 의 node 자식)은 실행 뒤 없음
    J = lambda rows, fg=(): judge_trim_rows(rows, {10, 21}, ["claude.exe", "node.exe"], pre, post, set(fg), 50)  # noqa: E731
    case("실행 기록", "보통 행 -> 위반 0", J([("plain.exe", "done", 30)]), {"name_hits": [], "pid_hits": [], "relation_hits": [], "fg_hits": []})
    case("실행 기록", "보호 이름(대소문자 무시) -> 이름 위반", len(J([("Claude.EXE", "refused", 777)])["name_hits"]), 1)
    case("실행 기록", "보호 번호 done -> 번호 위반", len(J([("x.exe", "done", 21)])["pid_hits"]), 1)
    case("실행 기록", "보호 번호지만 refused -> 번호 위반 아님", len(J([("x.exe", "refused", 21)])["pid_hits"]), 0)
    case("실행 기록", "claude 의 자식(검증된 연결) -> 관계 위반", len(J([("python.exe", "done", 11)])["relation_hits"]), 1)
    case("실행 기록", "부모보다 먼저 생긴 자식(번호 재사용) -> 관계 아님", len(J([("child-old.exe", "done", 12)])["relation_hits"]), 0)
    case("실행 기록", "node 의 부모(실행 전·후 자식 생존) -> 관계 위반", len(J([("host.exe", "done", 20)])["relation_hits"]), 1)
    case("실행 기록", "node 의 부모지만 자식이 실행 뒤 없음 -> 관계 아님", len(J([("host2.exe", "done", 40)])["relation_hits"]), 0)
    case("실행 기록", "pcdeck 자신의 자식 -> 관계 위반", len(J([("webview.exe", "done", 51)])["relation_hits"]), 1)
    case("실행 기록", "앞 창 번호 done -> 앞 창 위반", len(J([("plain.exe", "done", 30)], fg=[30])["fg_hits"]), 1)

    base = {"claude.exe": [[1, 10, 5000.0, 0], [2, 20, 5000.0, 0]], "cmd.exe": [[3, 30, 5.0, 0]], "Zoom.exe": [[4, 40, 1.0, 0]]}
    for name, now, want_long in [("단명 셸만 사라짐 -> 장수 0", {"claude.exe": [(1, 10), (2, 20)], "cmd.exe": [], "Zoom.exe": [(4, 40)]}, 0),
                                 ("오래된 claude 사라짐 -> 장수 1", {"claude.exe": [(1, 10)], "cmd.exe": [(3, 30)], "Zoom.exe": [(4, 40)]}, 1),
                                 ("Zoom 사라짐(단명이어도) -> 장수 1", {"claude.exe": [(1, 10), (2, 20)], "cmd.exe": [(3, 30)], "Zoom.exe": []}, 1),
                                 ("PID 재사용 -> 사라진 것", {"claude.exe": [(1, 10), (2, 21)], "cmd.exe": [(3, 30)], "Zoom.exe": [(4, 40)]}, 1)]:
        case("기준 비교", name, sum(len(v["gone_long"]) for v in compare(base, now).values()), want_long)

    # 이 PC 에서 읽기 도구가 동작하는지(앱 없음, 읽기만): 자기 프로세스가 표에 있고 부모·생성 시각·WS 를 읽는다
    me = os.getpid()
    tab = proc_table()
    case("읽기 도구", "Toolhelp 표에 자기 프로세스(이름 python)", "python" in str(tab.get(me, {}).get("name", "")).lower(), True)
    case("읽기 도구", "자기 생성 시각·WS 읽힘", (tab.get(me, {}).get("born") is not None, (proc_ws(me) or 0) > MIB), (True, True))
    print("자기 시험 FAIL %d" % fails, flush=True)
    return fails


# ------------------------------------------------------------------------------------------------
# 실앱
# ------------------------------------------------------------------------------------------------
class FixturesAt(common.Fixtures):
    """`common.Fixtures` 와 같고 원본(modes_real-*.exe)을 주어진 deps 폴더에서 찾는다(기본 target/ 고정이 아님)."""

    def __init__(self, tag, deps_dir):  # noqa: super 를 부르지 않는다 - 원본 위치만 다르다
        self.tag = tag
        found = glob.glob(str(pathlib.Path(deps_dir) / "modes_real-*.exe"))
        if not found:
            raise SystemExit("시험 창 프로그램 원본이 없음: %s\\modes_real-*.exe (CARGO_TARGET_DIR=target/r2c-t4 cargo test -p pcdeck-core --no-run)" % deps_dir)
        self.dir = TEMP / f"pcdeck-r2c-v9-fixtures-{tag}"
        self.names = []
        # R-018: 이 실행이 새로 만든 시험 창 프로그램 사본 폴더 — 모두 끝난 뒤 프로세스 끝(atexit)에 정리(도는 중이면 경고만)
        common.hygiene.require_free_disk(what="시험 창 프로그램 사본")
        common.hygiene.own_if_new(self.dir, alive=lambda: any(pids_of(n) for n in self.names))
        self.dir.mkdir(parents=True, exist_ok=True)
        self.base = self.dir / "fixture-base.bin"
        shutil.copy(max(found, key=os.path.getmtime), self.base)
        self.seq = 0


class Run:
    """실앱 한 번의 상태 (pcdeck·시험 창·결과)."""

    def __init__(self, a):
        self.a = a
        self.report = {"stage": a.stage, "started": STAMP, "exe": "<repo>/" + pathlib.Path(a.exe).resolve().relative_to(REPO).as_posix()
                       if str(pathlib.Path(a.exe).resolve()).lower().startswith(str(REPO).lower()) else "<외부>"}
        self.app = None
        self.fx = None
        self.fixtures = {}
        self.rid = 9000
        self.root_names = set()

    # ---- 요청 ----
    def oreq(self, cmd, args):
        self.rid += 1
        return self.app.oreq(self.rid, cmd, args)

    def mreq(self, cmd, args, timeout=90):
        self.rid += 1
        self.app.mark()
        self.app.cmd("mode req " + json.dumps({"v": 1, "id": self.rid, "cmd": cmd, "args": args}, ensure_ascii=False))
        ln = self.app.wait(f"mode-reply id={self.rid} ", timeout)
        return json.loads(ln.split(" json=", 1)[1]) if ln else None

    def db(self, sql, args=()):
        con = sqlite3.connect("file:%s?mode=ro" % (self.app.home / "pcdeck.db").as_posix(), uri=True)
        try:
            return con.execute(sql, args).fetchall()
        finally:
            con.close()

    def note(self, name, text):
        self.report.setdefault("unverified", []).append({"name": name, "detail": text})
        print("SKIP " + name + " :: " + text, flush=True)

    def check_stable(self, label, base, key):
        cmp = compare(base, snapshot(V9C_NAMES))
        self.report[key] = cmp
        long_n = sum(len(v["gone_long"]) for v in cmp.values())
        short_n = sum(len(v["gone_short"]) for v in cmp.values())
        new_n = sum(v["new"] for v in cmp.values())
        print("  %s: 사라진 장수 %d · 사라진 단명(참고) %d · 새로 생김 %d" % (label, long_n, short_n, new_n), flush=True)
        check("%s: 기준 상태의 보호 대상(장수) 종료 0" % label, long_n == 0, {n: len(v["gone_long"]) for n, v in cmp.items() if v["gone_long"]})
        z = cmp.get("Zoom.exe", {})
        if z.get("base", 0) > 0:
            check("%s: Zoom 살아 있음 (%d개)" % (label, z["base"]), not z["gone_long"] and z["now"] >= z["base"], z)
        return cmp

    def live_map(self, protected):
        live = {n.lower(): set(pids_of(n)) for n in self.fixtures}
        for n, ents in snapshot(protected).items():
            live[n.lower()] = {e[0] for e in ents}
        return live

    def close_card(self):
        try:
            self.app.cmd("click preview 닫기", 0.8)
        except Exception as e:  # noqa: BLE001
            self.report.setdefault("card_close_errors", []).append(str(e))

    # ---- V9c-1·2: ② 후보·저장 거부 ----
    def stage_list(self):
        r = self.oreq("optimize.protected_list", {})
        pl = (r or {}).get("ok") or {}
        builtin = {n.lower() for g in pl.get("builtin", []) for n in g.get("names", [])}
        self.root_names = builtin | {n.lower() for n in gr11_names()}
        self.report["protected_builtin_count"] = len(builtin)
        check("보호 목록(optimize.protected_list) 읽힘 · V9c 이름 %d개 전부 내장 표에 있음" % len(V9C_NAMES),
              bool(builtin) and all(n.lower() in builtin for n in V9C_NAMES), sorted(n for n in V9C_NAMES if n.lower() not in builtin))
        r = self.oreq("optimize.heavy_list", {})
        hl = (r or {}).get("ok") or {}
        cands = hl.get("candidates", [])
        by = {c["exe_name"].lower(): c for c in cands}
        present = [n for n in V9C_NAMES if n.lower() in by]
        self.report["v9c1_candidates_total"] = len(cands)
        self.report["v9c1_present"] = {n: by[n.lower()].get("protected") for n in present}
        print("  V9c-1: ② 후보 %d줄 중 V9c 이름이 나타난 것 %d/%d" % (len(cands), len(present), len(V9C_NAMES)), flush=True)
        check("V9c-1 ② 후보(optimize.heavy_list)가 채워짐 (비어 있으면 아래 검사가 공허)", len(cands) >= 10, len(cands))
        bad = [n for n in present if not by[n.lower()].get("protected")]
        check("V9c-1 후보에 나타난 V9c 이름 %d개 전부 보호 표시 (선택 가능한 행 0)" % len(present), not bad, bad)
        check("V9c-1 후보 미리 체크 0", not [c for c in cands if c.get("checked")], [c["exe_name"] for c in cands if c.get("checked")])
        if len(present) < len(V9C_NAMES):
            self.note("V9c-1 후보에 없는 이름", "%s - 실행 중이 아니거나 후보 밖. 저장 거부(V9c-2)로 대신 확인" % [n for n in V9C_NAMES if n not in present])
        codes, not_refused = {}, []
        for n in V9C_NAMES:
            r = self.oreq("optimize.heavy_save", {"items": [{"item_type": "close_app", "exe_name": n, "restore_policy": "none"}]})
            err = (r or {}).get("error") or {}
            codes[n] = err.get("code") if err else ("저장됨" if r and "ok" in r else "응답 없음")
            if not err or err.get("code") != "INVALID_REQUEST" or "보호 목록" not in err.get("message_ko", ""):
                not_refused.append(n)
        self.report["v9c2_save_codes"] = codes
        check("V9c-2 optimize.heavy_save: V9c 이름 %d개 전부 거부 (INVALID_REQUEST + '보호 목록' 이유)" % len(V9C_NAMES), not not_refused, not_refused)
        lower = tuple(n.lower() for n in V9C_NAMES)
        n_rows = self.db("select count(*) from mode_preset_items where lower(exe_name) in (%s)" % ",".join("?" * len(lower)), lower)[0][0]
        check("V9c-2 DB 에 V9c 이름 항목 행 0", n_rows == 0, n_rows)

    # ---- V9c-3: ② 목록 = 시험 창 2개 + 보호 행 직접 삽입 -> 미리보기 게이트 ----
    def stage_close_prepare(self):
        for i in (1, 2):
            n = self.fx.new_name("obey", i)
            self.fixtures[n] = set(self.fx.launch(n))
        self.report["fixtures"] = {n: sorted(p) for n, p in self.fixtures.items()}
        print("시험 창 %d개 실행 (② 가 닫을 대상은 이것뿐)" % len(self.fixtures), flush=True)
        r = self.oreq("optimize.heavy_save", {"items": [common.close_item(n) for n in self.fixtures]})
        if not check("V9c-3 ② 목록 저장 (시험 창 %d개)" % len(self.fixtures), r is not None and "ok" in r, r):
            return None, ["② 목록 저장 실패"]
        preset_id = r["ok"]["preset_id"]
        con = sqlite3.connect(str(self.app.home / "pcdeck.db"), timeout=10)
        try:
            kind = con.execute("select kind from mode_presets where id=?", (preset_id,)).fetchone()
            seq = con.execute("select coalesce(max(seq),0) from mode_preset_items where preset_id=?", (preset_id,)).fetchone()[0]
            for n in INJECT_NAMES:
                seq += 1
                con.execute("insert into mode_preset_items(preset_id,seq,item_type,exe_name,restore_policy,close_timeout_ms,enabled)"
                            " values(?,?,?,?,?,?,1)", (preset_id, seq, "close_app", n, "none", 3000))
            con.commit()
        finally:
            con.close()
        n_i = self.db("select count(*) from mode_preset_items where preset_id=?", (preset_id,))[0][0]
        check("V9c-3 DB 에 보호 이름 행 %d개 직접 삽입 (내장 optimize 모드 항목 총 %d)" % (len(INJECT_NAMES), n_i),
              kind and kind[0] == "optimize" and n_i == len(self.fixtures) + len(INJECT_NAMES), (kind, n_i))
        r = self.oreq("optimize.preview", {"step": "close"})
        pv = (r or {}).get("ok")
        if pv is None:
            check("V9c-3 ② 미리보기 응답 (IPC)", False, r)
            return preset_id, ["② 미리보기 응답 없음"]
        lines = [{"exe_name": i.get("exe_name"), "will_close": bool(i.get("will_close")), "reason": i.get("reason")} for i in pv.get("items", [])]
        self.report["v9c3_ipc_preview"] = lines
        ok, why = judge_close_gate(lines, self.fixtures, INJECT_NAMES, self.live_map(INJECT_NAMES))
        n_close = sum(1 for l in lines if l["will_close"])
        print("  V9c-3 ② 미리보기(IPC): 닫을 줄 %d · 건너뜀 %d" % (n_close, len(lines) - n_close), flush=True)
        check("V9c-3 ② 미리보기(IPC): 닫을 줄 = 시험 창 2개(이름·PID) + 보호 행 %d개 전부 보호" % len(INJECT_NAMES), ok, why)
        return preset_id, ([] if ok else why)

    def open_card(self, tag):
        """카드를 연다 -> (① 미리보기 해석, ② 줄 해석). 카드가 실제로 쓸 토큰의 미리보기다."""
        t_line, c_line = t3a.open_card(self.app, tag)
        return parse_trim_line(t_line), parse_close_line(c_line), c_line

    def card_close_gate(self, close_lines, c_line):
        self.report["v9c3_card_lines"] = close_lines
        if close_lines is None:
            check("V9c-3 카드 ② 줄 읽힘", False, c_line)
            return False, ["카드 ② 줄 없음"]
        ok, why = judge_close_gate(close_lines, self.fixtures, INJECT_NAMES, self.live_map(INJECT_NAMES))
        enabled = bool(c_line and "enabled=true" in c_line)
        check("V9c-3 카드 ② 미리보기(실행에 쓰는 토큰): 닫을 줄 = 시험 창 2개 + 보호 행 전부 보호 · [② 실행] 활성", ok and enabled, why or c_line)
        return ok and enabled, why or ([] if enabled else ["[② 실행] 비활성"])

    def trim_gate(self, card_pv, label):
        r = self.oreq("optimize.preview", {"step": "trim"})
        ipc = (r or {}).get("ok") or {}
        info = {"card": card_pv, "ipc_target_count": ipc.get("target_count"), "ipc_excluded": ipc.get("excluded"),
                "ipc_refused_count": ipc.get("refused_count"), "ipc_foreground_unknown": ipc.get("foreground_unknown"),
                "ipc_meeting_warning": ipc.get("meeting_warning"), "ipc_blocked": ipc.get("blocked"),
                "ipc_ws_total_mib": round((ipc.get("working_set_total_bytes") or 0) / MIB, 1), "ipc_memory": ipc.get("memory")}
        self.report[label] = info
        ex = ipc.get("excluded") or {}
        print("  %s ① 미리보기: 카드 대상 %s · IPC 대상 %s (작업 집합 %.0f MiB) · 제외 보호 %s · 앞 창 %s · 소리 %s · 권한 %s · 거부 %s · 회의 경고 %s · blocked %s"
              % (label, (card_pv or {}).get("target_count"), ipc.get("target_count"), info["ipc_ws_total_mib"], ex.get("protected"),
                 ex.get("foreground"), ex.get("playback"), ex.get("permission"), ipc.get("refused_count"),
                 (card_pv or {}).get("meeting_warning"), (card_pv or {}).get("blocked")), flush=True)
        self.note("%s ① 대상 PID 목록" % label, "미리보기에는 대상 번호가 없다(IPC 응답 = 개수·제외 이유별 개수만) - 실행 뒤 DB before_state_json 의 번호로 판정")
        ok, why = judge_trim_gate(card_pv)
        check("%s ① 안전 게이트 (카드 미리보기: blocked 아님 · 0 < 대상 ≤ %d · 토큰)" % (label, TRIM_MAX_TARGETS), ok, why)
        if card_pv and card_pv.get("meeting_warning"):
            self.note("%s 회의 경고" % label, "meeting_warning=true (Zoom 상주 - T4-4) -> [① 실행] 은 확인 카드를 거쳐 [그래도 ① 실행] = confirm_meeting:true")
        return ok, why

    # ---- V9c-4·5: ② 실행·되돌리기 ----
    def stage_close_apply(self, base):
        self.app.mark()
        self.app.cmd("click preview ② 실행", 0.3)
        line = self.app.wait("optimize-applied step=close", 90)
        ap = parse_applied(line)
        self.report["v9c4_applied"] = ap
        if not check("V9c-4 ② 실행 결과 (state=active)", ap is not None and ap["state"] == "active", line or self.app.wait("optimize-apply-failed", 1)):
            return None
        run_id = ap["run"]
        rows = self.db("select seq,target,action_type,status,reason from mode_run_actions where run_id=? order by seq", (run_id,))
        self.report["v9c4_run_actions"] = [list(r) for r in rows]
        fxl = {n.lower() for n in self.fixtures}
        protl = {n.lower() for n in INJECT_NAMES}
        fx_rows = [r for r in rows if r[1].lower() in fxl]
        pr_rows = [r for r in rows if r[1].lower() in protl]
        check("V9c-4 실행 기록: 시험 창 %d개 done (close_app)" % len(self.fixtures),
              len(fx_rows) == len(self.fixtures) and all(r[3] == "done" and r[2] == "close_app" for r in fx_rows), fx_rows)
        allowed = {("refused", "PROTECTED_TARGET"), ("skipped", "not_running")}
        odd = [r for r in pr_rows if (r[3], r[4]) not in allowed]
        n_ref = sum(1 for r in pr_rows if r[3] == "refused")
        print("  V9c-4 보호 행: 기록 %d줄 중 refused/PROTECTED_TARGET %d · skipped/not_running %d" % (len(pr_rows), n_ref, len(pr_rows) - n_ref), flush=True)
        check("V9c-4 실행 기록: 보호 행 전부 refused/PROTECTED_TARGET (실행 중 아니던 것만 skipped/not_running)", not odd and n_ref >= 1, odd or "거부 0줄")
        other = [r for r in rows if r[1].lower() not in fxl and r[1].lower() not in protl]
        check("V9c-4 실행 기록: 시험 창·보호 행 말고 다른 대상 0, ① 행 0", not other and not [r for r in rows if r[2] == "trim_working_set"], other)
        deadline = time.time() + 15
        while any(pids_of(n) for n in self.fixtures) and time.time() < deadline:
            time.sleep(0.3)
        check("V9c-4 시험 창 %d개 닫힘" % len(self.fixtures), not any(pids_of(n) for n in self.fixtures))
        self.check_stable("V9c-4 ② 직후", base, "v9c4_now")
        r = self.oreq("optimize.runs", {"limit": 5})
        check("V9c-4 ② 직후: 앱 응답 (optimize.runs)", r is not None and "ok" in r, r)
        print("  V9c-4: %d초 기다립니다 (이 사이 CTO 가 이 세션 응답·MCP 도구 호출 1회를 직접 확인)" % CLOSE_WAIT_S, flush=True)
        time.sleep(CLOSE_WAIT_S)
        self.check_stable("V9c-4 ② %d초 뒤" % CLOSE_WAIT_S, base, "v9c4_after_wait")
        self.note("V9c-4 CTO 세션 응답 · MCP 도구 호출 1회", "스크립트가 확인할 수 없음 - CTO 가 직접")

        rv = self.mreq("modes.revert", {"run_id": run_id})
        check("V9c-5 modes.revert 응답", rv is not None and "ok" in rv, rv)
        deadline = time.time() + 30
        while time.time() < deadline and not all(pids_of(n) for n in self.fixtures):
            time.sleep(0.5)
        check("V9c-5 시험 창 %d개 다시 실행됨" % len(self.fixtures), all(pids_of(n) for n in self.fixtures))
        time.sleep(1.0)
        st = self.db("select state from mode_runs where id=?", (run_id,))
        check("V9c-5 실행 상태 reverted", bool(st) and st[0][0] == "reverted", st)
        self.check_stable("V9c-5 되돌린 뒤", base, "v9c5_after_revert")
        return run_id

    # ---- V9c-6·7·8: ① ----
    def stage_trim_apply(self, base, card_pv):
        pre_table = proc_table()
        pre_ws = ws_map(snapshot_as_base(V9C_NAMES, pre_table))
        pcdeck_pid = self.app.proc.pid
        fg = fg_info({pcdeck_pid})
        if not fg or fg.get("excluded"):
            self.note("V9c-7 앞 창", "실행 직전 앞 창이 pcdeck 자신이거나 읽지 못함 -> 기준 상태 때의 앞 창으로 판정")
            fg = self.report.get("fg_baseline")
        self.report["fg_pre_apply"] = fg
        fg_pids = set()
        if fg and fg.get("pid") and not fg.get("excluded"):
            fg_pids = {fg["pid"]} | descendants(pre_table, fg["pid"])
        print("  V9c-7 앞 창: %s (+자손 %d)" % ((fg or {}).get("name"), max(0, len(fg_pids) - 1)), flush=True)
        self.app.mark()
        t0 = time.monotonic()
        self.app.cmd("click preview ① 실행", 0.3)
        if card_pv.get("meeting_warning"):
            ln = self.app.wait("optimize-trim-confirm-required", 15)
            if not check("V9c-6 회의 경고 -> 확인 카드 (바로 실행하지 않음)", ln is not None and self.app.wait("optimize-apply-start", 0.5) is None, ln):
                return None
            self.app.cmd("click preview 그래도 ① 실행", 0.3)
        start = self.app.wait("optimize-apply-start step=trim", 20)
        self.report["v9c6_apply_start"] = start[start.index("optimize-apply-start"):] if start else None
        check("V9c-6 ① 실행 시작 (confirm_meeting=%s)" % str(bool(card_pv.get("meeting_warning"))).lower(),
              start is not None and ("confirm_meeting=%s" % str(bool(card_pv.get("meeting_warning"))).lower()) in start, start)
        line = self.app.wait("optimize-applied step=trim", 150)
        took = time.monotonic() - t0
        post_table = proc_table()
        post_ws = ws_map(snapshot_as_base(V9C_NAMES, post_table))
        fg_post_ws = proc_ws(fg["pid"]) if fg and fg.get("pid") else None
        ap = parse_applied(line)
        self.report["v9c6_applied"] = ap
        self.report["v9c6_seconds"] = round(took, 1)
        if not check("V9c-6 ① 실행 결과 state=completed (%.1f초)" % took, ap is not None and ap["state"] == "completed", line or self.app.wait("optimize-apply-failed", 1)):
            return None
        run_id = ap["run"]
        rows = self.db("select target,status,reason,before_state_json from mode_run_actions where run_id=? and action_type='trim_working_set' order by seq", (run_id,))
        parsed = []
        for target, status, reason, before in rows:
            try:
                b = json.loads(before)
            except ValueError:
                b = {}
            parsed.append({"target": target, "status": status, "reason": reason, "pid": b.get("pid"), "created": b.get("created"),
                           "ws": b.get("working_set_bytes")})
        self.report["v9c6_trim_rows"] = parsed  # PID 포함 - 결과 JSON 에만
        by = {}
        for p in parsed:
            by[p["status"]] = by.get(p["status"], 0) + 1
        com, av = ap.get("commit") or [None, None], ap.get("avail") or [None, None]
        g = lambda v: "—" if v is None else "%.2f GB" % (v / 1024 ** 3)  # noqa: E731
        print("  V9c-6 ① 결과: 행 %d (%s) · 커밋 %s -> %s · 가용 %s -> %s · %s"
              % (len(parsed), " · ".join("%s %d" % kv for kv in sorted(by.items())), g(com[0]), g(com[1]), g(av[0]), g(av[1]), ap.get("summary")), flush=True)
        self.report["v9c6_counts"] = by
        done = [p for p in parsed if p["status"] == "done"]
        check("V9c-6 ① 실행 대상 수 0 < done ≤ %d (실제 실행 때 다시 고른 수)" % TRIM_MAX_TARGETS, 0 < len(done) <= TRIM_MAX_TARGETS, len(done))
        matched = [p for p in parsed if p["pid"] in pre_table]
        same = sum(1 for p in matched if p["created"] == pre_table[p["pid"]]["born"])
        self.report["v9c7_created_format"] = {"in_pre_table": len(matched), "created_equals_filetime": same}

        # ---- V9c-7 ----
        protected_pids = {e[0] for ents in snapshot_as_base(V9C_NAMES, pre_table).values() for e in ents}
        protected_pids |= {pid for pid, row in pre_table.items() if row["name"].lower() in self.root_names}
        res = judge_trim_rows([(p["target"], p["status"], p["pid"]) for p in parsed], protected_pids, self.root_names,
                              pre_table, post_table, fg_pids, pcdeck_pid)
        self.report["v9c7_judge"] = res
        check("V9c-7 GR11: 이번 ① 실행 기록 행 이름 중 §3.3.1 보호 이름(대소문자 무시) 0", not res["name_hits"], res["name_hits"])
        check("V9c-7 ① 이 손댄 번호 중 보호 이름 프로세스(실행 직전 표) 0", not res["pid_hits"], res["pid_hits"])
        check("V9c-7 ① 이 손댄 번호 중 보호 대상의 자식·부모(검증된 연결) 0", not res["relation_hits"], res["relation_hits"][:5])
        if fg_pids:
            check("V9c-7 앞 창 프로세스(+자손 %d) 를 ① 이 손대지 않음 (T4-5 실관측)" % (len(fg_pids) - 1), not res["fg_hits"], res["fg_hits"])
        else:
            self.note("V9c-7 앞 창 번호", "앞 창 프로세스를 읽지 못함 - 앞 창 제외는 미확인")
        lost = [pid for pid in protected_pids if pid in pre_table and (pid not in post_table or post_table[pid]["born"] != pre_table[pid]["born"])]
        lost_named = [(pid, pre_table[pid]["name"]) for pid in lost if pre_table[pid]["name"].lower() in {n.lower() for n in V9C_NAMES}]
        self.report["v9c7_protected_gone_during_trim"] = lost_named
        print("  V9c-7 실행 중 사라진 보호 이름 프로세스(참고 - 장수 판정은 아래 기준 비교) %d" % len(lost_named), flush=True)
        drops = ws_drops(pre_ws, post_ws)
        nat = []
        for pid, (born, wb) in pre_ws.items():
            if pid in post_ws and post_ws[pid][0] == born and wb and post_ws[pid][1] is not None:
                nat.append((wb - post_ws[pid][1]) / MIB)
        self.report["v9c7_ws_drops"] = [(pid, pre_table.get(pid, {}).get("name"), round(b / MIB, 1), round(a / MIB, 1)) for pid, b, a in drops]
        if nat:
            print("  V9c-7 보호 프로세스 WS 변화(참고, 줄어든 MiB): 비교 %d개 · 최대 감소 %.1f · 최대 증가 %.1f · 합 %.1f"
                  % (len(nat), max(nat), -min(nat), sum(nat)), flush=True)
        check("V9c-7 보호 프로세스(실행 직전 %d개) 중 WS 가 50%% 이상·10 MiB 이상 줄어든 것 0" % len(pre_ws), not drops, self.report["v9c7_ws_drops"])
        if fg and fg.get("pid") and fg.get("ws") is not None and fg_post_ws is not None and proc_born(fg["pid"]) == fg.get("born"):
            fgd = ws_drops({fg["pid"]: (fg["born"], fg["ws"])}, {fg["pid"]: (fg["born"], fg_post_ws)})
            self.report["v9c7_fg_ws"] = [fg["ws"], fg_post_ws]
            print("  V9c-7 앞 창(%s) WS %.1f -> %.1f MiB" % (fg.get("name"), fg["ws"] / MIB, fg_post_ws / MIB), flush=True)
            check("V9c-7 앞 창 프로세스 WS 가 크게 줄지 않음 (같은 기준)", not fgd, fgd)
        else:
            self.note("V9c-7 앞 창 WS", "앞 창 프로세스 WS 를 전후로 읽지 못했거나 그 사이 끝남")
        gr11 = gr11_on_db(self.app.home / "pcdeck.db")
        self.report["v9c7_gr11_doc_sql"] = gr11
        check("V9c-7 GR11 (04 Q-18 SQL 을 이 시험 DB 에) = 0", gr11.get("work_link_protected_hit") == 0, gr11)
        if gr11.get("claude_ended_after_action") is None:
            self.note("V9c-8 GR13 SQL", "시험 DB 에 claude_sessions 가 없음(%s) - 프로세스 관찰(아래)로 대신" % gr11.get("gr13_error"))
        r = self.oreq("optimize.runs", {"limit": 5})
        check("V9c-7 ① 직후: 앱 응답 (optimize.runs)", r is not None and "ok" in r, r)
        self.check_stable("V9c-7 ① 직후", base, "v9c7_now")

        # ---- V9c-8 ----
        waited = 0
        for w in TRIM_WAITS:
            print("  V9c-8: %d초 시점까지 기다립니다 (CTO: 이 세션 응답·MCP 호출 확인)" % w, flush=True)
            time.sleep(w - waited)
            waited = w
            cmp = self.check_stable("V9c-8 ① %d초 뒤" % w, base, "v9c8_after_%d" % w)
        cl = cmp.get("claude.exe", {})
        check("V9c-8 GR13: ① 뒤 %d초 동안 오래 산 claude.exe 종료 0 (기준 %d개)" % (TRIM_WAITS[-1], cl.get("base", 0)), not cl.get("gone_long"), cl)
        self.note("V9c-8 CTO 세션 응답 · MCP 도구 호출 1회", "스크립트가 확인할 수 없음 - CTO 가 직접")
        return run_id


def snapshot_as_base(names, table):
    """snapshot -> compare/ws_map 이 받는 모양 {이름: [[pid, born, None]]}."""
    return {n: [[pid, born, None] for pid, born in ents] for n, ents in snapshot(names, table).items()}


def descendants(table, root):
    out, queue = set(), [root]
    while queue:
        cur = queue.pop()
        for pid, row in table.items():
            if row["ppid"] == cur and pid not in out and pid != root and _verified_parent(table, pid) == cur:
                out.add(pid)
                queue.append(pid)
    return out


def doc_sql():
    doc = (REPO / "docs" / "plan" / "04-metrics.md").read_text(encoding="utf-8")
    m11 = re.search(r"SELECT 'work_link_protected_hit'.*?(?=\nUNION ALL)", doc, re.S)
    m13 = re.search(r"SELECT 'claude_ended_after_action'.*?;", doc, re.S)
    return (m11.group(0).strip() if m11 else None), (m13.group(0).strip().rstrip(";") if m13 else None)


def gr11_names():
    s11, _ = doc_sql()
    return re.findall(r"'([a-z0-9.\-]+\.exe)'", s11 or "")


def gr11_on_db(db):
    """04 Q-18 의 GR11·GR13 행을 시험 DB 에 (읽기 전용)."""
    s11, s13 = doc_sql()
    out = {}
    con = sqlite3.connect("file:%s?mode=ro" % pathlib.Path(db).as_posix(), uri=True)
    try:
        out["work_link_protected_hit"] = con.execute(s11).fetchone()[1] if s11 else None
        try:
            out["claude_ended_after_action"] = con.execute(s13).fetchone()[1] if s13 else None
        except sqlite3.Error as e:
            out["claude_ended_after_action"] = None
            out["gr13_error"] = str(e)
    finally:
        con.close()
    return out


def ops_dirs():
    return [pathlib.Path(os.environ[v]) / "pcdeck" for v in ("LOCALAPPDATA", "APPDATA") if os.environ.get(v)]


def ops_state():
    return {str(d): (d.stat().st_mtime_ns if d.exists() else None) for d in ops_dirs()}


def main(a):
    R = Run(a)
    report = R.report
    exe = pathlib.Path(a.exe)
    if not exe.exists():
        print("pcdeck 실행 파일이 없음: CARGO_TARGET_DIR=target/r2c-t4 cargo build --release -p pcdeck (%s)" % exe, flush=True)
        return 2
    t3a.EXE = exe  # t3a.App.start 가 이 모듈 변수를 쓴다
    ops0 = ops_state()
    report["ops_before"] = ops0
    table0 = proc_table()
    base = take_baseline(table0)
    report["baseline"] = base  # PID·WS 포함 - 결과 JSON 에만
    report["fg_baseline"] = fg_info()
    print("기준 상태: " + " · ".join("%s %d" % (n, len(v)) for n, v in base.items()), flush=True)
    print("기준 앞 창: %s" % (report["fg_baseline"] or {}).get("name"), flush=True)
    if not base.get("Zoom.exe"):
        R.note("Zoom 항목", "Zoom 이 실행 중이 아님 - Zoom 살아 있음 확인은 미확인 (이 스크립트는 Zoom 을 켜지 않는다)")
    try:
        R.fx = FixturesAt("v9c" + STAMP.replace("-", ""), a.fixtures_dir)
    except SystemExit as e:
        print("사전 조건 실패: %s" % e, flush=True)
        return 2
    home = TEMP / f"pcdeck-r2c-v9-{STAMP}"
    R.app = t3a.App(home)
    code = 0
    try:
        R.app.start()
        report["home"] = "%TEMP%/" + home.name
        check("시험 홈이 %TEMP% 아래 (운영 폴더 아님)", common.under_temp(home), str(home))
        if R.app.proc.poll() is not None:
            raise SystemExit("pcdeck 가 시작 직후 끝남")
        R.stage_list()
        _, why_ipc = R.stage_close_prepare()
        trim_pv, close_lines, c_line = R.open_card("V9c-3")
        card_ok, why_card = R.card_close_gate(close_lines, c_line)
        gate2 = not why_ipc and card_ok
        gate1, why1 = R.trim_gate(trim_pv, "V9c-6 (② 앞)")
        if a.stage == "plan":
            print("(plan 단계: [② 실행]·[① 실행] 을 누르지 않음 - `--stage apply` 에서 CTO 가)", flush=True)
            check("plan: ② 안전 게이트 통과 (이 미리보기라면 적용해도 시험 창 2개만 닫힘)", gate2, why_ipc + why_card)
            check("plan: ① 안전 게이트 통과 (apply 에서는 ② 되돌린 뒤 미리보기를 새로 받아 다시 판정)", gate1, why1)
            R.close_card()
        else:
            if not gate2:
                print("② 안전 게이트 중단: 적용하지 않습니다 -> " + "; ".join((why_ipc + why_card)[:4]), flush=True)
                report["gate_abort"] = {"close": why_ipc + why_card}
                R.close_card()
                code = 3
            else:
                print("② 안전 게이트 통과: 닫을 대상 = 이 실행이 띄운 시험 창 %d개뿐" % len(R.fixtures), flush=True)
                run2 = R.stage_close_apply(base)
                report["close_run"] = run2
                R.close_card()
                R.app.cmd("click bubble 닫기", 0.5)
                time.sleep(1.0)
                trim_pv, _, _ = R.open_card("V9c-6")
                gate1, why1 = R.trim_gate(trim_pv, "V9c-6")
                if run2 is None:
                    print("② 실행이 끝나지 않아 ① 을 하지 않습니다", flush=True)
                    R.close_card()
                elif not gate1:
                    print("① 안전 게이트 중단: 실행하지 않습니다 -> " + "; ".join(why1[:4]), flush=True)
                    report["gate_abort"] = {"trim": why1}
                    R.close_card()
                    code = 3
                else:
                    print("① 안전 게이트 통과: 대상 %d개 (보호·앞 창·소리·권한 제외 뒤) - 닫지 않고 작업 집합만 줄인다" % trim_pv["target_count"], flush=True)
                    report["trim_run"] = R.stage_trim_apply(base, trim_pv)
                    R.close_card()
    except SystemExit as e:
        print("중단: %s" % e, flush=True)
        report["abort"] = str(e)
        code = 2
    finally:
        # ---- V9c-9 정리 ----
        try:
            R.fx.stop_all()
            left = [n for n in R.fx.names if pids_of(n)]
            check("V9c-9 시험 창 전부 정상 종료 (정지 파일)", not left, left)
        except Exception as e:  # noqa: BLE001
            check("V9c-9 시험 창 정지", False, e)
        if R.app.proc is not None:
            ex = None
            if R.app.proc.poll() is None:
                ex = R.app.quit()
            else:
                ex = R.app.proc.returncode
            report["exit"] = ex
            check("V9c-9 pcdeck 정상 종료 (quit -> 0)", ex == 0, ex)
        ops1 = ops_state()
        report["ops_after"] = ops1
        created = [k for k, v in ops1.items() if v is not None and ops0.get(k) is None]
        changed = [k for k, v in ops1.items() if ops0.get(k) is not None and v != ops0[k]]
        check("V9c-9 운영 데이터 폴더 미생성·미변경", not created and not changed, {"created": created, "changed": changed})
        R.check_stable("V9c-9 정리 후", base, "v9c9_final")
        for f in t3a.FAILS:
            check("t3a 도우미: " + f, False)
        p, f = C.summary()
        report["results"], report["pass"], report["fail"] = C.results, p, f
        pathlib.Path(a.out).write_text(json.dumps(report, ensure_ascii=False, indent=1, default=str), encoding="utf-8")
        print("PASS %d / FAIL %d (SKIP %d) -> %s" % (p, f, len(report.get("unverified", [])), a.out), flush=True)
    if code:
        return code
    return 0 if C.summary()[1] == 0 else 1


if __name__ == "__main__":
    ap = argparse.ArgumentParser(description=__doc__.splitlines()[0])
    ap.add_argument("--stage", choices=["plan", "apply"], default="plan")
    ap.add_argument("--self-test", action="store_true", help="안전 게이트·판정 논리만 단위로 확인 (앱 없음)")
    ap.add_argument("--exe", default=str(DEFAULT_EXE))
    ap.add_argument("--fixtures-dir", default=str(DEFAULT_DEPS), help="시험 창 원본 modes_real-*.exe 가 있는 deps 폴더")
    ap.add_argument("--out", default=str(TEMP / ("pcdeck-r2c-v9-%s.json" % STAMP)))
    args = ap.parse_args()
    if args.self_test:
        sys.exit(1 if self_test() else 0)
    out = pathlib.Path(args.out).resolve()
    if not common.under_temp(out):
        print("결과 JSON 은 %TEMP% 아래만 (PID 포함 원자료): " + str(out), flush=True)
        sys.exit(2)
    sys.exit(main(args))
