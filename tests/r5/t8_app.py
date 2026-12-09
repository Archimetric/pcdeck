"""R5-T8 실앱 시험·측정 — 두(세) 인스턴스 루프백(`test-loopback` 기능 빌드 + 시험 모드 + %TEMP% 시험 홈). **실제 LAN·Tailscale 송신 0.**

  python -I -X utf8 tests/r5/t8_app.py --phase main [--exe <release>] [--loopback-exe <기능 빌드>] [--out <저장소 밖 .json>] [--no-real-input] [--strict-dump]
  python -I -X utf8 tests/r5/t8_app.py --phase key  [--loopback-exe …] [--out …]
  python -I -X utf8 tests/r5/t8_app.py --phase mem --run K [--exe …] [--loopback-exe …] [--out …]
  python -I -X utf8 tests/r5/t8_app.py --phase mem0 --run K [--exe …] [--out …]   (release 연결 0, 대시보드를 한 번도 열지 않음 — R4 상주 방법과 같은 조건)
  python -I -X utf8 tests/r5/t8_app.py --phase f6 [--seconds S≤45] [--loopback-exe …]   (R5-T8b · T10 F-6: 조이너 먼저 승인 → 호스트 결정 대기 중 호스트 CPU)
  python -I -X utf8 tests/r5/t8_app.py --phase revoke [--repeat N] [--max-delay S] [--loopback-exe …]   (R5-T8c: main ⑤ 해제 단계만 N 번 — 시각·통보 수용)

main — AC-70·AC-33(프로세스 단위)·AC-69(접근성 트리)·I-P1 코드 카나리(events.log·브리지 로그·DB 본체/WAL/SHM·`event_log`·IF-09·접근성·
       메모리 덤프)·주소·이름 텍스트 로그 0·R-18·게이트 10(실제 키보드 Enter 로 연결되지 않음)·외부 송신 관찰(소켓 표 표본).
  ① release(기능 끔) 새 홈: 대시보드를 열기 전·연 뒤 그 PID 의 TCP·UDP 소켓 0(`GetExtendedTcpTable`·`GetExtendedUdpTable` 읽기 전용, 20초).
  ② 기능 빌드 두 인스턴스 H·J: 새 홈 소켓 0 → H [새 기기 추가](대시보드 단추) → H 소켓 생김(대조군) → **코드는 하네스가 H 화면에서 UIA 로
     읽는다**(H 프로세스에 하네스가 코드를 넣지 않음) → J [주소 직접 입력] → J 코드 칸을 실제 마우스로 누르고 **실제 키보드(SendInput)로
     입력**(J 프로세스에도 하네스 명령으로 코드가 들어가지 않음 — `dashboard eval` 메아리 0) → [확인] → 양쪽 승인 창.
     실제 키보드로 그 창이 전경이 아니면 **보내지 않고**(안전 중단) `--no-real-input` 과 같은 대체 경로(입력 칸에 eval — J 쪽 코드 카나리는
     "하네스 오염" 으로 표시)로 간다.
  ③ AC-69: 두 UIA 트리에서 "이 PC 지문"·"상대 지문"·세션 확인 값 — H 의 상대 지문 = J 의 이 PC 지문(반대도), 확인 값 같음, 처음 초점 '보기만'
     ([연결] 아님), 실제 키보드 Enter 한 번 → 연결되지 않음(게이트 10).
  ④ 양쪽 [연결] → 카드 "연결됨" → 대화상자 0 → 카나리 검색(위 목록) + 양성 대조(코드 대화상자가 떠 있을 때 H UIA·H 메모리 덤프에는 있다) +
     무작위 대조 번호 20개(덤프에 우연히 나오는 6자리 빈도).
  ⑤ J [연결 끊기] → 양쪽 "연결 해제됨" → 신뢰 0 → 두 프로세스 소켓 0(R-18) → 정상 종료 → 멈출 때 기록(루프백 밖 시도 0·소켓 0).
  내내: 두 앱과 WebView2 자식 프로세스의 소켓 표를 표본으로 — 원격 주소가 루프백 밖이면 기록(앱 = 실패, WebView2 = 보고).

key — AC-72·R-24 실앱: 키를 만든 홈의 키 파일 1바이트 뒤집기 → 재시작 → 조용한 재생성 0·소켓 0·안내 + [새 열쇠 만들기](DOM·UIA) → 누름 →
       `key_replaced` 1행·새 device_id → 새 키로 페어링 성공. 음성 대조군: 정상 키 홈은 버튼이 DOM 에 없다.

mem — 상주 ×3(F-D2 0.1 GB): ⓐ release(기능 끔) 연결 0 ⓑ 기능 빌드 연결 0 ⓒ 기능 빌드 연결 2(H 가 J1·J2 와 페어링). 대시보드 닫고
       memmeter 300초·5초 간격(R4 와 같은 방법). ⓑ·ⓒ 는 같은 빌드라 차이 = 연결 2개 비용.

공통: 강제 종료 0(앱은 quit 명령). 시험 홈·덤프·UIA 파일은 이 시험이 만든 `%TEMP%\\pcdeck-r5-t8-<시각>` 아래만, 끝나면 정리(R-018).
결과 JSON 에 주소·코드·경로 원문을 넣지 않는다(개수·판정만).
"""
import argparse
import ctypes
import json
import os
import pathlib
import random
import re
import socket
import sqlite3
import struct
import subprocess
import sys
import time
from ctypes import wintypes as wt

REPO = pathlib.Path(__file__).resolve().parents[2]
for p in (str(REPO), str(REPO / "tests" / "r1")):
    if p not in sys.path:
        sys.path.insert(0, p)

from tests.r1 import winlib  # noqa: E402
from tests.r1.winlib import App  # noqa: E402
from tests.r2 import common, hygiene  # noqa: E402
from tests.r2.common import Dash  # noqa: E402
from tests.r4 import t5_lib as L  # noqa: E402
from tests.harness import winmouse, winproc  # noqa: E402

ARGS_B = ["--test-harness", "--fake-data=normal", "--no-hotkeys"]
STARTED_RE = re.compile(r"peers started key=\"?(\w+)\"? listen_open=(\w+) mode=loopback build=PCDECK_APP_TEST_LOOPBACK_BUILD ip=(127\.78\.\d{1,3}\.\d{1,3}) discover_peers=(\d+)")
CHECK_RE = re.compile(r"peers loopback-check blocked_non_loopback=(\d+) external_sockets=(\S+)")
UIA_PS1 = REPO / "tests" / "r1" / "uia_dump.ps1"
STRICT_DUMP = False
BASE = hygiene.TEMP / ("pcdeck-r5-t8-" + common.stamp())
CARD_JS = ("(function(){var li=document.querySelector('#peers-devices li.peers-device');if(!li)return JSON.stringify(null);"
           "var b=li.querySelector('.peers-state');return JSON.stringify({status:li.dataset.status,id:li.dataset.deviceId,"
           "label:b?b.textContent:null});})()")


class Checks:
    def __init__(self):
        self.results = []

    def check(self, name, ok, detail=""):
        self.results.append({"name": name, "ok": bool(ok), "detail": str(detail)[:600]})
        print(("PASS " if ok else "FAIL ") + name + ((" :: " + str(detail)[:400]) if detail and not ok else ""), flush=True)
        return bool(ok)

    def blocked(self, name, why):
        self.results.append({"name": name, "ok": None, "detail": why})
        print("BLOCKED " + name + " :: " + why, flush=True)

    def info(self, name, detail):
        self.results.append({"name": name, "ok": "info", "detail": str(detail)[:800]})
        print("INFO " + name + " :: " + str(detail)[:400], flush=True)

    def summary(self):
        p = sum(1 for r in self.results if r["ok"] is True)
        f = sum(1 for r in self.results if r["ok"] is False)
        b = sum(1 for r in self.results if r["ok"] is None)
        return p, f, b


# ------------------------------------------------------------------ 소켓 표 (읽기 전용)

iphlp = ctypes.WinDLL("iphlpapi")
iphlp.GetExtendedTcpTable.argtypes = [ctypes.c_void_p, ctypes.POINTER(wt.DWORD), wt.BOOL, wt.ULONG, ctypes.c_int, wt.ULONG]
iphlp.GetExtendedUdpTable.argtypes = [ctypes.c_void_p, ctypes.POINTER(wt.DWORD), wt.BOOL, wt.ULONG, ctypes.c_int, wt.ULONG]
TCP_TABLE_OWNER_PID_ALL, UDP_TABLE_OWNER_PID = 5, 1
AF_INET, AF_INET6 = 2, 23
TCP_LISTEN = 2


def _table(fn, af, cls):
    size = wt.DWORD(0)
    fn(None, ctypes.byref(size), False, af, cls, 0)
    for _ in range(4):
        buf = ctypes.create_string_buffer(size.value + 4096)
        size = wt.DWORD(len(buf))
        rc = fn(buf, ctypes.byref(size), False, af, cls, 0)
        if rc == 0:
            return buf.raw
        if rc != 122:  # ERROR_INSUFFICIENT_BUFFER
            raise OSError(rc, "소켓 표 조회 실패")
    raise OSError(122, "소켓 표 버퍼")


def _port(dw):
    return socket.ntohs(dw & 0xFFFF)


def sockets(pids):
    """그 PID 들의 소켓 → [(proto, local_ip, local_port, remote_ip|None, remote_port, state|None, pid)]."""
    pids = set(pids)
    out = []
    raw = _table(iphlp.GetExtendedTcpTable, AF_INET, TCP_TABLE_OWNER_PID_ALL)
    n = struct.unpack_from("<I", raw, 0)[0]
    for i in range(n):
        st, la, lp, ra, rp, pid = struct.unpack_from("<6I", raw, 4 + i * 24)
        if pid in pids:
            out.append(("tcp", socket.inet_ntoa(struct.pack("<I", la)), _port(lp), socket.inet_ntoa(struct.pack("<I", ra)), _port(rp), st, pid))
    raw = _table(iphlp.GetExtendedTcpTable, AF_INET6, TCP_TABLE_OWNER_PID_ALL)
    n = struct.unpack_from("<I", raw, 0)[0]
    for i in range(n):
        off = 4 + i * 56
        la = raw[off:off + 16]
        lp = struct.unpack_from("<I", raw, off + 20)[0]
        ra = raw[off + 24:off + 40]
        rp, st, pid = struct.unpack_from("<3I", raw, off + 44)
        if pid in pids:
            out.append(("tcp6", socket.inet_ntop(socket.AF_INET6, la), _port(lp), socket.inet_ntop(socket.AF_INET6, ra), _port(rp), st, pid))
    raw = _table(iphlp.GetExtendedUdpTable, AF_INET, UDP_TABLE_OWNER_PID)
    n = struct.unpack_from("<I", raw, 0)[0]
    for i in range(n):
        la, lp, pid = struct.unpack_from("<3I", raw, 4 + i * 12)
        if pid in pids:
            out.append(("udp", socket.inet_ntoa(struct.pack("<I", la)), _port(lp), None, 0, None, pid))
    raw = _table(iphlp.GetExtendedUdpTable, AF_INET6, UDP_TABLE_OWNER_PID)
    n = struct.unpack_from("<I", raw, 0)[0]
    for i in range(n):
        off = 4 + i * 28
        la = raw[off:off + 16]
        lp, pid = struct.unpack_from("<2I", raw, off + 20)
        if pid in pids:
            out.append(("udp6", socket.inet_ntop(socket.AF_INET6, la), _port(lp), None, 0, None, pid))
    return out


def is_loop(ip):
    return ip is None or ip.startswith("127.") or ip in ("::1", "0.0.0.0", "::")


def outside(socks):
    """루프백 밖 로컬·원격 주소를 가진 소켓(와일드카드 원격 0.0.0.0·:: 은 연결 없음)."""
    return [s for s in socks if not s[1].startswith("127.") and s[1] != "::1" or (s[3] is not None and not is_loop(s[3]))]


def descendants(pid):
    procs = winproc.list_processes()
    kids, frontier = set(), {pid}
    while frontier:
        nxt = {p.pid for p in procs if p.ppid in frontier and p.pid not in kids and p.pid != pid}
        kids |= nxt
        frontier = nxt
    return kids


class Watch:
    """앱·WebView2 자식 소켓 표본(외부 송신 관찰 — 패킷 캡처 대체: 관리자 권한이 필요한 캡처는 쓰지 않는다)."""

    def __init__(self):
        self.samples = 0
        self.app_outside = set()
        self.child_outside = set()
        self.child_remote_ports = set()
        self.printed = set()

    def sample(self, apps):
        self.samples += 1
        for a in apps:
            if a.proc is None or a.proc.poll() is not None:
                continue
            for s in outside(sockets({a.pid})):
                self.app_outside.add((s[0], s[1].split(".")[0] if "." in s[1] else "v6", s[3] is not None and not is_loop(s[3])))
            kids = descendants(a.pid)
            for s in outside(sockets(kids)) if kids else []:
                # 주소 원문은 결과 JSON 에 남기지 않는다 — 종류·포트만. 원인 조사(R5-T8b, T8 발견 2)용으로 처음 볼 때 콘솔에만 끝점·자식을 적는다.
                key = (s[0], bool(s[3] and not is_loop(s[3])))
                if s[3] and not is_loop(s[3]) and (s[6], s[3], s[4]) not in self.printed:
                    self.printed.add((s[6], s[3], s[4]))
                    print("WATCH 루프백 밖 연결 pid=%d(앱 %d 의 자식) %s → %s:%d state=%s 표본=%d" % (s[6], a.pid, s[0], s[3], s[4], s[5], self.samples),
                          flush=True)
                self.child_outside.add(key)
                if s[3] and not is_loop(s[3]):
                    self.child_remote_ports.add(s[4])


# ------------------------------------------------------------------ 앱·대시보드

NETLOG = False   # R5-T8c (b): `--netlog` 이면 앱마다 WebView2 NetLog 를 이 시험 폴더에(환경 변수 추가 인자 — 앱의 BROWSER_ARGS 에 덧붙음)


def start(exe, name, env_extra=None):
    if NETLOG:
        env_extra = dict(env_extra or {}, WEBVIEW2_ADDITIONAL_BROWSER_ARGUMENTS="--log-net-log=%s" % (BASE / ("netlog-%s.json" % name)))
    a = App(exe, name, ARGS_B, env_extra=env_extra)
    a.start()
    ln = a.wait_event("peers ", timeout=25)
    m = STARTED_RE.search(ln or "")
    return a, m, ln


def open_dash(app):
    dash = Dash(app)
    n0 = len(app.events_lines())
    app.command("dashboard open devices", settle=0.5)
    ok = app.wait_event("dashboard-page-loaded", timeout=25, since=n0) is not None
    ok2, _ = dash.wait_js("document.getElementById('peers-self-card')!==null&&!document.getElementById('peers-self-card').hidden", True, timeout=25)
    return dash, ok and ok2


def click_text(dash, text, scope="dialog"):
    return dash.ev("(function(){var b=Array.from(document.querySelectorAll('%s button')).filter(function(x){return x.textContent===%s&&!x.disabled;})[0];"
                   "if(!b)return false;b.click();return true;})()" % (scope, json.dumps(text, ensure_ascii=True))) is True


_WARMED = set()


def uia(app, tag):
    """UIA 덤프(읽기 전용). 첫 UIA 질의가 Chromium 접근성을 켜므로(R3 t7b_ac17 관찰) 프로세스마다 한 번 데우고 3초 뒤 읽는다."""
    out = BASE / ("uia-%s.txt" % tag)
    base = ["powershell.exe", "-NoProfile", "-NonInteractive", "-ExecutionPolicy", "Bypass", "-File", str(UIA_PS1), "-ProcessIds", str(app.pid)]
    if app.pid not in _WARMED:
        subprocess.run(base + ["-Out", str(out) + ".warm", "-MaxNodes", "500"], capture_output=True, timeout=240)
        _WARMED.add(app.pid)
        time.sleep(3.0)
    r = subprocess.run(base + ["-Out", str(out), "-MaxNodes", "20000", "-MaxDepth", "60"], capture_output=True, timeout=240)
    text = out.read_text(encoding="utf-8") if out.exists() else ""
    return text, r.returncode


def uia_names(text):
    return [m.group(1) for m in re.finditer(r"\|name=(.*?)\|class=", text)]


def cpu_seconds(pid):
    """그 프로세스의 누적 CPU 시간(커널 + 사용자, 초) — `GetProcessTimes` 읽기 전용. 열 수 없으면 None."""
    h = winproc.kernel32.OpenProcess(winproc.PROCESS_QUERY_LIMITED_INFORMATION, False, pid)
    if not h:
        return None
    try:
        c, e, k, u = (wt.FILETIME() for _ in range(4))
        if not winproc.kernel32.GetProcessTimes(h, *(ctypes.byref(x) for x in (c, e, k, u))):
            return None
        return (((k.dwHighDateTime << 32) | k.dwLowDateTime) + ((u.dwHighDateTime << 32) | u.dwLowDateTime)) / 1e7
    finally:
        winproc.kernel32.CloseHandle(h)


def wait_until(fn, timeout, interval=0.5):
    t0 = time.monotonic()
    v = None
    while time.monotonic() - t0 < timeout:
        v = fn()
        if v:
            return v
        time.sleep(interval)
    return v


def _bounded_count(data, needle, unit):
    """`needle` 이 나오는 곳 중 앞뒤 한 글자(`unit` 바이트)가 ASCII 숫자가 아닌 곳의 수. bytes.find 로 찾는다 — 정규식 뒤보기는
    리터럴 앞찾기를 끄므로 100 MiB 덤프에서 너무 느리다(2026-11-18 첫 실행: 대조 번호 20개에 수 분)."""
    n, i = 0, data.find(needle)
    while i >= 0:
        prev = data[i - unit:i] if i >= unit else b""
        nxt = data[i + len(needle):i + len(needle) + unit]
        is_digit = lambda b: len(b) == unit and 0x30 <= b[0] <= 0x39 and all(x == 0 for x in b[1:])  # noqa: E731
        if not is_digit(prev) and not is_digit(nxt):
            n += 1
        i = data.find(needle, i + 1)
    return n


def digit_hits(data, code_b):
    """숫자 경계 일치 수(앞뒤가 숫자가 아님) — UTF-8 과 UTF-16LE."""
    return _bounded_count(data, code_b, 1) + _bounded_count(data, code_b.decode().encode("utf-16-le"), 2)


# ------------------------------------------------------------------ 덤프 문맥 판별 (R5-T8c — T8b 보고 (a))
# 덤프에서 `"code":"…"` 문맥 일치가 어느 구조인지 가른다: 인코딩(UTF-8 = 앱 Rust 문자열 쪽, UTF-16 = 웹뷰·COM 쪽), 앞 글자(요청 봉투
# `"args":{` / 응답 봉투 `"ok":{`, 이스케이프된 메시지 JSON), 그 주소가 든 메모리 영역(모듈 이미지·공유 매핑·사설 영역). 덤프 파일은 이 모듈의
# `_minidump_full` 로 만든다(`MiniDumpWithFullMemoryInfo` 를 더해 영역 정보를 함께 — tests/r4 도우미는 그대로 둔다).
# 콘솔에만 적고 코드 숫자는 `######` 로 가린다. 결과 JSON 에는 분류 개수만.

_DBG = None
MD_FULL_MEMORY, MD_FULL_MEMORY_INFO = 0x00000002, 0x00000800
CTX_DETAIL = []   # 실행 중 모은 문맥 일치 분류(결과 JSON 용 — 원문 없음)


def _minidump_full(pid, path):
    """전체 메모리 + 메모리 영역 정보 덤프 → (성공, 크기, 오류). 읽기 권한만(PROCESS_QUERY_INFORMATION|PROCESS_VM_READ)."""
    global _DBG
    if _DBG is None:
        _DBG = ctypes.WinDLL("dbghelp", use_last_error=True)
        _DBG.MiniDumpWriteDump.argtypes = [wt.HANDLE, wt.DWORD, wt.HANDLE, wt.DWORD, ctypes.c_void_p, ctypes.c_void_p, ctypes.c_void_p]
        _DBG.MiniDumpWriteDump.restype = wt.BOOL
    k32 = ctypes.WinDLL("kernel32", use_last_error=True)
    k32.OpenProcess.restype = wt.HANDLE
    k32.CreateFileW.restype = wt.HANDLE
    k32.CreateFileW.argtypes = [wt.LPCWSTR, wt.DWORD, wt.DWORD, ctypes.c_void_p, wt.DWORD, wt.DWORD, wt.HANDLE]
    k32.CloseHandle.argtypes = [wt.HANDLE]
    hp = k32.OpenProcess(0x0400 | 0x0010, False, pid)
    if not hp:
        return False, 0, ctypes.get_last_error()
    try:
        hf = k32.CreateFileW(str(path), 0x40000000, 0, None, 2, 0x80, None)
        if not hf or hf == wt.HANDLE(-1).value:
            return False, 0, ctypes.get_last_error()
        try:
            ok = bool(_DBG.MiniDumpWriteDump(hp, pid, hf, MD_FULL_MEMORY | MD_FULL_MEMORY_INFO, None, None, None))
            err = 0 if ok else ctypes.get_last_error()
        finally:
            k32.CloseHandle(hf)
    finally:
        k32.CloseHandle(hp)
    size = pathlib.Path(path).stat().st_size if pathlib.Path(path).exists() else 0
    return ok, size, err


class _DumpMap:
    """미니덤프의 Memory64List(파일 위치 → 가상 주소)·MemoryInfoList(영역)·ModuleList(모듈 범위·이름)."""

    def __init__(self, data):
        self.ranges, self.infos, self.mods, self.groups = [], [], [], {}
        nstreams, dir_rva = struct.unpack_from("<II", data, 8)
        for i in range(nstreams):
            typ, size, rva = struct.unpack_from("<III", data, dir_rva + 12 * i)
            if typ == 9:  # Memory64ListStream
                n, base = struct.unpack_from("<QQ", data, rva)
                off = base
                for j in range(n):
                    start, ln = struct.unpack_from("<QQ", data, rva + 16 + 16 * j)
                    self.ranges.append((off, off + ln, start))
                    off += ln
            elif typ == 16:  # MemoryInfoListStream
                hsz, esz, n = struct.unpack_from("<IIQ", data, rva)
                for j in range(n):
                    b, ab, _ap, _a1, rs, st, pr, ty = struct.unpack_from("<QQIIQIII", data, rva + hsz + esz * j)
                    self.infos.append((b, ab, rs, st, pr, ty))
            elif typ == 4:  # ModuleListStream
                n = struct.unpack_from("<I", data, rva)[0]
                for j in range(n):
                    m = rva + 4 + 108 * j
                    b, sz, _c, _t, nrva = struct.unpack_from("<QIIII", data, m)
                    nlen = struct.unpack_from("<I", data, nrva)[0]
                    name = data[nrva + 4:nrva + 4 + nlen].decode("utf-16-le", errors="replace")
                    self.mods.append((b, b + sz, pathlib.PureWindowsPath(name).name))
        self.ranges.sort()
        self.infos.sort()

    def va(self, off):
        for a, b, start in self.ranges:
            if a <= off < b:
                return start + (off - a)
        return None

    def group(self, va):
        """할당 묶음 번호(AllocationBase 를 원문 없이 이 덤프에서 처음 본 순서로 A1, A2 …) — 비이스케이프 문맥이 이스케이프형(앱이 만들지
        않는 형태 = 웹뷰 런타임)과 같은 할당 묶음에 있는지 가르기 위함."""
        if va is None:
            return "?"
        for b, ab, rs, _st, _pr, _ty in self.infos:
            if b <= va < b + rs:
                if ab not in self.groups:
                    self.groups[ab] = "A%d" % (len(self.groups) + 1)
                return self.groups[ab]
        return "?"

    def region(self, va):
        """그 주소의 영역 분류 문자열(주소 원문 없음) — 모듈 이미지 / 영역 종류(private·mapped) + 할당 기준 주소가 2 MiB 정렬인가
        (Chromium PartitionAlloc 의 슈퍼 페이지 모양). 힙 귀속은 하지 않는다 — 대상 프로세스의 힙 목록을 읽으려면 그 안에서 스레드가
        돌아 해제된 블록을 재사용할 수 있다(측정 대상을 건드림, R5-T8c 검토)."""
        if va is None:
            return "?"
        for b, e, name in self.mods:
            if b <= va < e:
                return "image:" + name
        for b, ab, rs, _st, pr, ty in self.infos:
            if b <= va < b + rs:
                kind = {0x20000: "private", 0x40000: "mapped", 0x1000000: "image"}.get(ty, hex(ty))
                return "%s:alloc-%s" % (kind, "2MiB-aligned" if ab % (2 << 20) == 0 else "other")
        return "?"


def _mask(text, code):
    return text.replace(code, "######").replace("%s %s" % (code[:3], code[3:]), "### ###")


def _ctx_kind(before):
    if '"args":{' in before or "pairing.enter_code" in before:
        return "request(enter_code)"
    if '"ok":{' in before:
        return "response"
    return "other"


def ctx_detail(data, code, dm, side, tag):
    """`"code":"<코드>"` 일치 하나하나를 분류해 콘솔에 적고, (인코딩, 종류, 영역) 개수를 돌려준다. 이스케이프형 `\\"code\\":\\"` 는 따로 센다."""
    out = {}
    for enc, unit in (("utf8", 1), ("utf16", 2)):
        needle = ('"code":"%s"' % code).encode("utf-8" if unit == 1 else "utf-16-le")
        i = data.find(needle)
        while i >= 0:
            back = 96 * unit
            raw_b = data[max(0, i - back):i]
            raw_a = data[i + len(needle):i + len(needle) + 32 * unit]
            if unit == 2 and (i - max(0, i - back)) % 2:
                raw_b = raw_b[1:]
            dec = "utf-8" if unit == 1 else "utf-16-le"
            before = raw_b.decode(dec, errors="replace")
            after = raw_a.decode(dec, errors="replace")
            kind = _ctx_kind(before)
            va = dm.va(i)
            reg = dm.region(va)
            key = "%s|%s|%s" % (enc, kind, reg)
            out[key] = out.get(key, 0) + 1
            show = lambda s: "".join(ch if 0x20 <= ord(ch) < 0x7F or 0xAC00 <= ord(ch) <= 0xD7A3 else "." for ch in s)  # noqa: E731
            print("CTX %s %s enc=%s kind=%s region=%s alloc=%s before=[%s] after=[%s]" % (
                side, tag, enc, kind, reg, dm.group(va),
                show(_mask(before, code))[-90:], show(_mask(after, code))[:30]), flush=True)
            i = data.find(needle, i + 1)
    esc = sum(data.count(('\\"code\\":\\"%s' % code).encode(e)) for e in ("utf-8", "utf-16-le"))
    return out, esc


def digit_regions(data, code, dm, side="?", tag=""):
    """숫자 경계 일치(문맥 무관)의 (인코딩, 영역, 앞 글자 모양) 개수 — 해제된 힙 잔여가 어디에 몰리는지 기록용. 콘솔에 가린 앞뒤 글자."""
    out = {}
    show = lambda s: "".join(ch if 0x20 <= ord(ch) < 0x7F else "." for ch in s)  # noqa: E731
    for enc, needle, unit in (("utf8", code.encode(), 1), ("utf16", code.encode("utf-16-le"), 2)):
        i = data.find(needle)
        while i >= 0:
            prev = data[i - unit:i] if i >= unit else b""
            nxt = data[i + len(needle):i + len(needle) + unit]
            is_digit = lambda b: len(b) == unit and 0x30 <= b[0] <= 0x39 and all(x == 0 for x in b[1:])  # noqa: E731
            if not is_digit(prev) and not is_digit(nxt):
                dec = "utf-8" if unit == 1 else "utf-16-le"
                lo = max(0, i - 64 * unit)
                lo += (i - lo) % unit
                before = data[lo:i].decode(dec, errors="replace")
                after = data[i + len(needle):i + len(needle) + 24 * unit].decode(dec, errors="replace")
                shape = "escaped-json" if '\\"' in before[-12:] else ("json" if '":"' in before[-12:] else "bare")
                reg = dm.region(dm.va(i))
                key = "%s|%s|%s" % (enc, reg, shape)
                out[key] = out.get(key, 0) + 1
                print("DIG %s %s enc=%s region=%s alloc=%s shape=%s before=[%s] after=[%s]" % (
                    side, tag, enc, reg, dm.group(dm.va(i)), shape, show(_mask(before, code))[-64:], show(_mask(after, code))[:24]), flush=True)
            i = data.find(needle, i + 1)
    return out


def dump_hits(pid, path, codes, controls, side="?", tag=""):
    """전체 메모리 덤프 → {코드: 일치 수}, {코드: 문맥 수}, 대조 번호 일치 수 목록, 덤프 MiB. 덤프는 바로 지운다(R-018 §3).
    문맥 일치는 하나하나 분류해 콘솔(가림)과 `CTX_DETAIL`(개수)에 남긴다(R5-T8c)."""
    ok, size, err = _minidump_full(pid, path)
    if not ok:
        return None, None, 0, err
    try:
        data = pathlib.Path(path).read_bytes()
        hits = {c: digit_hits(data, c.encode()) for c in codes}
        ctx = {c: data.count(('"code":"%s"' % c).encode()) + data.count(('"code":"%s"' % c).encode("utf-16-le")) for c in codes}
        ctrl = [digit_hits(data, c.encode()) for c in controls]
        try:
            dm = _DumpMap(data)
            for c in codes:
                kinds, esc = ctx_detail(data, c, dm, side, tag)
                regs = digit_regions(data, c, dm, side, tag)
                CTX_DETAIL.append({"side": side, "tag": tag, "ctx": kinds, "escaped_ctx": esc, "digit_regions": regs})
                print("CTXSUM %s %s ctx=%s escaped=%d digit_regions=%s" % (side, tag, kinds, esc, regs), flush=True)
        except (struct.error, IndexError, UnicodeDecodeError) as e:  # 분류 실패는 판정에 영향 없음 — 기록만
            print("WARN 덤프 분류 실패 %r" % e, flush=True)
        return hits, ctx, ctrl, round(size / 2 ** 20, 1)
    finally:
        try:
            pathlib.Path(path).unlink()
        except OSError as e:
            print("WARN 덤프 정리 실패 %s" % e, flush=True)


DOM_FNV_JS = ("(function(){var m=document.body.textContent.match(/\\d{3} ?\\d{3}/g)||[];return JSON.stringify(m.map(function(s){"
              "s=s.replace(' ','');var h=2166136261;for(var i=0;i<s.length;i++){h^=s.charCodeAt(i);h=Math.imul(h,16777619)>>>0;}return h;}));})()")


def fnv1a(s):
    h = 2166136261
    for ch in s:
        h = ((h ^ ord(ch)) * 16777619) & 0xFFFFFFFF
    return h


def code_in_text(text, code):
    """화면 글자에 코드(붙여 쓴 6자리 또는 화면 형식 "ddd ddd")가 숫자 경계로 있는가."""
    return bool(re.search(r"(?<!\d)(?:%s|%s %s)(?!\d)" % (code, code[:3], code[3:]), text))


def scan_home(home, code, skip_names=()):
    """시험 홈의 모든 파일(덤프·UIA 제외)에서 코드 — {상대 경로 표식: 수}. events.log 는 하네스 메아리 줄을 따로 센다."""
    found = {}
    for p in pathlib.Path(home).rglob("*"):
        if not p.is_file() or p.name in skip_names:
            continue
        try:
            data = p.read_bytes()
        except OSError:
            continue
        n = digit_hits(data, code.encode())
        if n:
            found[p.relative_to(home).as_posix()] = n
    return found


def events_split(app, code):
    """events.log 의 코드 줄을 (앱 기록, 하네스 메아리) 로 나눈다."""
    app_lines, echo = [], 0
    pat = re.compile(r"(?<!\d)%s(?!\d)" % re.escape(code))
    for ln in app.events_lines():
        if pat.search(ln):
            if 'command "dashboard eval ' in ln or "dashboard-eval result=" in ln:
                echo += 1
            else:
                app_lines.append(ln[:80])
    return app_lines, echo


def event_log_rows(home):
    try:
        return L.db_rows(pathlib.Path(home) / "pcdeck.db", "SELECT kind, COALESCE(subject,''), COALESCE(detail_json,'') FROM event_log")
    except sqlite3.Error as e:
        return [("ERROR", str(e), "")]


U32 = ctypes.WinDLL("user32", use_last_error=True)
U32.GetForegroundWindow.restype = wt.HWND
U32.GetAncestor.argtypes = [wt.HWND, wt.UINT]
U32.GetAncestor.restype = wt.HWND
U32.ClientToScreen.argtypes = [wt.HWND, ctypes.POINTER(wt.POINT)]


def _h(v):
    return int(v or 0)


def foreground_root():
    h = U32.GetForegroundWindow()
    return _h(U32.GetAncestor(h, 2)) if h else 0


def dash_hwnd(app):
    w = app.window("pcdeck-dashboard")
    return _h(w["hwnd"]) if w else 0


def real_click_element(app, dash, elem_id):
    """그 요소 가운데를 실제 마우스로 누른다 → (눌렀는가, 대시보드가 전경인가)."""
    hwnd = dash_hwnd(app)
    r = dash.ev("(function(){var e=document.getElementById(%s);if(!e)return null;var r=e.getBoundingClientRect();"
                "return JSON.stringify({x:r.left+r.width/2,y:r.top+r.height/2,dpr:devicePixelRatio});})()" % json.dumps(elem_id))
    if not hwnd or not isinstance(r, dict):
        return False, False
    pt = wt.POINT(0, 0)
    U32.ClientToScreen(hwnd, ctypes.byref(pt))
    x, y = int(pt.x + r["x"] * r["dpr"]), int(pt.y + r["y"] * r["dpr"])
    vs = winmouse.virtual_screen()
    winmouse.raise_window(hwnd)
    if _h(winmouse.root_hwnd_at(x, y)) != hwnd:
        return False, False
    winmouse.move_exact(x, y, vs)
    winmouse.click_left()
    time.sleep(0.4)
    return True, foreground_root() == hwnd


class KI(ctypes.Structure):
    _fields_ = [("wVk", wt.WORD), ("wScan", wt.WORD), ("dwFlags", wt.DWORD), ("time", wt.DWORD), ("dwExtraInfo", ctypes.c_size_t)]


class _KU(ctypes.Union):
    _fields_ = [("ki", KI), ("pad", ctypes.c_byte * 32)]


class KINPUT(ctypes.Structure):
    _fields_ = [("type", wt.DWORD), ("u", _KU)]


def send_keys(units, vk=False):
    """유니코드 글자(또는 vk=True 면 가상 키 코드)를 실제 키보드 입력으로."""
    u32 = ctypes.windll.user32
    u32.SendInput.argtypes = [wt.UINT, ctypes.POINTER(KINPUT), ctypes.c_int]
    for u in units:
        flags = 0 if vk else 0x0004
        a = KINPUT(1, _KU(ki=KI(u if vk else 0, 0 if vk else u, flags, 0, 0)))
        b = KINPUT(1, _KU(ki=KI(u if vk else 0, 0 if vk else u, flags | 0x0002, 0, 0)))
        arr = (KINPUT * 2)(a, b)
        u32.SendInput(2, arr, ctypes.sizeof(KINPUT))
        time.sleep(0.03)


# ------------------------------------------------------------------ 해제 시각 (R5-T8c — T8b 보고 (c))

def _list_dev(d, device_id):
    for x in (d.call("peers.list").get("ok") or {}).get("devices", []):
        if x.get("device_id") == device_id:
            return x
    return None


def revoke_timed(hd, jd, H, J, timeout=60):
    """J 카드의 [연결 끊기] 를 화면 단추로 누르고(main ⑤ 와 같은 경로) 0.5초 간격으로 네 시각을 잰다 — J 카드 해제, H 의 `peers.list`
    trust_state 해제(코어), H 카드 해제(화면 — 5초 목록 갱신), 둘 다. 누르기 직전 J 가 본 H 상태(응답 없음이면 통보를 건너뛴다 —
    §12.1 의 3)와 H 의 `event_log` revoked_by_peer 행 수(통보가 받아들여졌는가)도 남긴다. 주소·이름은 넣지 않는다."""
    jc, hc = jd.ev(CARD_JS), hd.ev(CARD_JS)
    did = jc.get("id") if isinstance(jc, dict) else None          # J 가 보는 H 의 id
    hid = hc.get("id") if isinstance(hc, dict) else None          # H 가 보는 J 의 id
    pre_j = _list_dev(jd, did) or {}
    pre_h = _list_dev(hd, hid) or {}
    res = {"pre_j_view": {k: pre_j.get(k) for k in ("status", "failures", "last_error")},
           "pre_h_view": {k: pre_h.get(k) for k in ("status", "failures", "last_error")},
           "clicked": False, "j_card_s": None, "h_list_s": None, "h_card_s": None, "both_s": None}
    jd.ev("(function(){var b=document.getElementById('peers-revoke-%s');if(b)b.click();})();1" % did)
    jd.wait_js("document.querySelectorAll('dialog').length", 1, timeout=10)
    t0 = time.monotonic()
    res["clicked"] = click_text(jd, "연결 끊기")
    while time.monotonic() - t0 < timeout:
        now = round(time.monotonic() - t0, 1)
        if res["j_card_s"] is None:
            c = jd.ev(CARD_JS)
            if isinstance(c, dict) and c.get("status") == "revoked":
                res["j_card_s"] = now
        if res["h_list_s"] is None:
            x = _list_dev(hd, hid)
            if x is not None and x.get("trust_state") == "revoked":
                res["h_list_s"] = now
        if res["h_card_s"] is None:
            c = hd.ev(CARD_JS)
            if isinstance(c, dict) and c.get("status") == "revoked":
                res["h_card_s"] = now
        if res["j_card_s"] is not None and res["h_card_s"] is not None:
            res["both_s"] = max(res["j_card_s"], res["h_card_s"])
            break
        time.sleep(0.5)
    rows = event_log_rows(H.home)
    res["h_revoked_by_peer_rows"] = sum(1 for r in rows if r[0] == "peer_event" and "revoked_by_peer" in r[2])
    res["h_list_final"] = (_list_dev(hd, hid) or {}).get("trust_state")
    return res


def revoke_diag(hd, jd, H, J):
    """해제 실패 진단(R5-T8b) — 두 카드·기기 상태와 앱 기록의 내 기기 줄(시험 주소만 — 콘솔에만)."""
    for side, d, a in (("H", hd, H), ("J", jd, J)):
        devs = [(x.get("trust_state"), x.get("status"), x.get("failures"), x.get("last_error"))
                for x in (d.call("peers.list").get("ok") or {}).get("devices", [])]
        print("DIAG ⑤ %s 카드=%s 기기=%s" % (side, d.ev(CARD_JS), devs), flush=True)
        for ln in [x for x in a.events_lines() if "peer" in x and "dashboard eval" not in x][-25:]:
            print("DIAG ⑤ %s | %s" % (side, ln[:220]), flush=True)
        rows = [r[:2] for r in event_log_rows(a.home) if r[0] == "peer_event"]
        print("DIAG ⑤ %s event_log peer_event %s" % (side, [(r[0], r[1][:8]) for r in rows][-10:]), flush=True)


def phase_revoke(C, rep, lexe, repeat, max_delay):
    """R5-T8c (c): main ⑤ 의 해제 단계만 `repeat` 번 — 매번 새 두 인스턴스(새 홈), IPC 로 페어링(코드 카나리 아님), 양쪽 카드
    "연결됨" 뒤 0~`max_delay` 초 무작위로 기다린 다음(상태 교환 30초 주기의 여러 위상을 밟게) J [연결 끊기] → 60초 안에 양쪽 해제."""
    rows = []
    for k in range(repeat):
        apps = []
        try:
            H, mh, _ = start(lexe, "r5-t8c-rv-h%d" % k)
            apps.append(H)
            if not mh:
                C.blocked("해제 반복", "기능 빌드 진입점 없음")
                return
            hip = mh.group(3)
            J, _, _ = start(lexe, "r5-t8c-rv-j%d" % k, {"PCDECK_TEST_LOOPBACK_PEERS": hip})
            apps.append(J)
            hd, _ = open_dash(H)
            jd, _ = open_dash(J)
            paired = pair_ipc(hd, jd, hip)
            conn = wait_until(lambda: all(isinstance(d.ev(CARD_JS), dict) and d.ev(CARD_JS).get("status") == "connected" for d in (hd, jd)), 90, 1.0)
            delay = round(random.uniform(0, max_delay), 1)
            time.sleep(delay)
            rv = revoke_timed(hd, jd, H, J)
            rv.update({"k": k, "paired": bool(paired), "connected": conn is True, "delay_s": delay})
            ok = rv["clicked"] and rv["both_s"] is not None
            if not ok:
                revoke_diag(hd, jd, H, J)
            gone = wait_until(lambda: not sockets({H.pid, J.pid}), 20, 1.0)
            rv["sockets_zero"] = gone is True
            print("INFO 해제 %d %s" % (k, rv), flush=True)
            rows.append(rv)
            C.check("해제 %d/%d: 페어링·연결됨 → 지연 %.1f초 → J [연결 끊기] → 60초 안에 양쪽 '연결 해제됨' · 소켓 0" % (k + 1, repeat, delay),
                    paired and conn is True and ok and gone is True, rv)
            for a in (H, J):
                a.command("dashboard close", settle=0.5)
                a.quit()
        finally:
            for a in apps:
                try:
                    if a.proc is not None and a.proc.poll() is None:
                        a.quit()
                except RuntimeError as e:
                    print("WARN " + str(e), flush=True)
                a.cleanup()
    rep["revoke_runs"] = rows
    fails = [r["k"] for r in rows if r.get("both_s") is None]
    hs = sorted(r["h_card_s"] for r in rows if r.get("h_card_s") is not None)
    print("RESULT 해제 반복 %d회 실패 %d %s · H 카드 해제 시각(초) %s" % (len(rows), len(fails), fails, hs), flush=True)


IDENTITY_MODULES = ("oneauth.dll", "microsoftaccountwamextension.dll", "windows.security.authentication.web.core.dll", "wininet.dll")


def _module_home(path):
    """모듈 파일 위치의 종류만(경로 원문 없음): WebView2 런타임 설치 폴더 / Windows 시스템 폴더 / 그 밖."""
    pl = (path or "").lower().replace("/", chr(92))
    if (chr(92) + "edgewebview" + chr(92) + "application" + chr(92)) in pl:
        return "webview2-runtime"
    windir = os.environ.get("SystemRoot", "C:" + chr(92) + "Windows").lower()
    if pl.startswith(windir + chr(92) + "system32" + chr(92)):
        return "windows-system32"
    if pl.startswith(windir + chr(92)):
        return "windows-other"
    return "other"


def identity_modules(apps):
    """R5-T8c (b): 앱마다 WebView2 자식 프로세스에 계정 인증(OneAuth·WAM)·WinINet 모듈이 올라왔는가 — 단일 앱 재현(t8c_webview_input.py)
    에서 루프백 밖 443 연결이 날 때 browser 프로세스에 함께 올라온 모듈들. 모듈 이름과 **파일 위치의 종류**(런타임 폴더·Windows 시스템 폴더
    — 런타임이 싣고 온 것인지 OS 구성요소인지 가르기 위함, 경로 원문 없음). 읽기 전용(Get-Process)."""
    out = {}
    for side, a in apps.items():
        kids = sorted(descendants(a.pid)) if a.proc is not None and a.proc.poll() is None else []
        if not kids:
            out[side] = {}
            continue
        ps = ("[Console]::OutputEncoding=[Text.Encoding]::UTF8; Get-Process -Id %s -ErrorAction SilentlyContinue | ForEach-Object "
              "{ $p = $_.Id; $_.Modules | ForEach-Object { [string]$p + '|' + $_.ModuleName + '|' + $_.FileName } }" % ",".join(str(k) for k in kids))
        r = subprocess.run(["powershell.exe", "-NoProfile", "-NonInteractive", "-Command", ps], capture_output=True, timeout=120)
        have = {}
        for ln in r.stdout.decode("utf-8", errors="replace").splitlines():
            parts = ln.strip().split("|", 2)
            if len(parts) == 3 and parts[1].lower() in IDENTITY_MODULES:
                have.setdefault("%s@%s" % (parts[1].lower(), _module_home(parts[2])), set()).add(parts[0])
        out[side] = {m: len(v) for m, v in sorted(have.items())}
    print("INFO WebView2 자식의 계정 인증·WinINet 모듈@위치(프로세스 수) %s" % out, flush=True)
    return out


def netlog_report(rep, W):
    """`--netlog`: 앱마다 NetLog 의 호스트·URL(쿼리 제외) 과, Watch 가 본 루프백 밖 원격 주소와 같은 DNS 캐시 레코드(그 밖 항목은 안 적음).
    콘솔·저장소 밖 --out 에만. 브라우저가 끝난 뒤라 NetLog 는 마감돼 있다(아니면 잘린 채 관대하게 읽음). 파일은 BASE 정리 때 함께 지운다."""
    out = {}
    for f in sorted(BASE.glob("netlog-*.json")):
        text = f.read_text(encoding="utf-8", errors="replace")
        urls = {}
        for m in re.finditer(r'"(?:url|original_url)":"(https?://[^"?#]+)', text):
            u = m.group(1)
            if "pcdeck.example" not in u and "notfound" not in u.lower():
                urls[u] = urls.get(u, 0) + 1
        hosts = sorted({m.group(1) for m in re.finditer(r'"host":"([^"]+)"', text)} - {"appassets.pcdeck.example"})
        out[f.stem] = {"bytes": len(text), "urls": urls, "hosts": hosts}
        print("NETLOG %s bytes=%d urls=%s hosts=%s" % (f.stem, len(text), urls, hosts), flush=True)
    remotes = {r[1].lower() for r in W.printed}
    ps = ("[Console]::OutputEncoding=[Text.Encoding]::UTF8; Get-DnsClientCache | Where-Object { $_.Type -in 1,28 } | "
          "ForEach-Object { $_.Entry + \"`t\" + $_.Data }")
    r = subprocess.run(["powershell.exe", "-NoProfile", "-NonInteractive", "-Command", ps], capture_output=True, timeout=60)
    dns = sorted({ln.strip() for ln in r.stdout.decode("utf-8", errors="replace").splitlines()
                  if chr(9) in ln and ln.strip().split(chr(9))[-1].lower() in remotes})
    print("NETLOG dns_matches=%s" % dns, flush=True)
    rep["netlog"] = {"files": out, "dns_matches": dns}


# ------------------------------------------------------------------ main

def phase_main(C, rep, exe, lexe, real_input):
    W = Watch()
    apps = []
    try:
        # ① release(기능 끔) 새 홈 — 소켓 0
        if exe.exists():
            r, m, ln = start(exe, "r5-t8-rel")
            apps.append(r)
            C.check("① release: 루프백 진입점을 알리지 않는다(기능 끔) · 내 기기 시작 = 키 없음", m is None and ln is not None and "not_created" in ln, ln)
            seen = []
            for _ in range(10):
                seen += sockets({r.pid})
                time.sleep(1.0)
            C.check("① AC-70·AC-33 release 새 홈: 대시보드 열기 전 10초 동안 TCP·UDP 소켓 0", not seen, len(seen))
            d, ok = open_dash(r)
            lst = d.call("peers.list").get("ok") or {}
            seen = []
            for _ in range(10):
                seen += sockets({r.pid})
                time.sleep(1.0)
            C.check("① AC-70 release: 대시보드(내 기기 탭)를 연 뒤에도 앱 프로세스 소켓 0 · listen.open=false", ok and not seen and
                    (lst.get("listen") or {}).get("open") is False, (ok, len(seen), lst.get("listen")))
            W.sample([r])
            kids = descendants(r.pid)
            rep["release_webview_children"] = len(kids)
            r.command("dashboard close", settle=1.0)
            C.check("① release 정상 종료", r.quit() == 0)
        else:
            C.blocked("① release 새 홈 소켓 0", "release exe 없음 — cargo build --release -j 2 -p pcdeck")

        # ② 기능 빌드 H·J
        if not lexe.exists():
            C.blocked("② 두 인스턴스 루프백", "기능 빌드 exe 없음 — cargo build -j 2 -p pcdeck --features test-loopback")
            return
        H, mh, lnh = start(lexe, "r5-t8-host")
        apps.append(H)
        if not mh:
            C.blocked("② 두 인스턴스 루프백", "이 exe 는 루프백 진입점을 알리지 않는다(기능 꺼진 빌드) — 누르지 않음: %s" % (lnh or "없음")[:120])
            return
        hip = mh.group(3)
        J, mj, _ = start(lexe, "r5-t8-join", {"PCDECK_TEST_LOOPBACK_PEERS": hip})
        apps.append(J)
        print("INFO 앱 PID H=%d J=%d (WebView2 연결 관찰 대조용) t=%s" % (H.pid, J.pid, time.strftime("%H:%M:%S")), flush=True)
        jip = mj.group(3) if mj else None
        C.check("② 두 인스턴스 루프백 진입점 · 서로 다른 주소 · 새 홈 키 없음", mj is not None and jip != hip and mh.group(1) == "not_created")
        s0 = sockets({H.pid, J.pid})
        C.check("② AC-70 기능 빌드 새 홈 두 인스턴스: 소켓 0", not s0, len(s0))
        hd, okh = open_dash(H)
        jd, okj = open_dash(J)
        C.check("② 두 대시보드 내 기기 탭", okh and okj)
        W.sample(apps)
        # H [새 기기 추가] — 코드는 화면에만(하네스는 eval 로 읽지 않는다)
        hd.ev("document.getElementById('peers-host-start').click();1")
        ok, _ = hd.wait_js("!!document.getElementById('peers-code')", True, timeout=20)
        listen = wait_until(lambda: (hd.call("peers.list").get("ok") or {}).get("listen", {}).get("open") is True, 15)
        sh = sockets({H.pid})
        C.check("② AC-70 대조군: 대기를 켜면 H 에 수신 소켓(TCP LISTEN + UDP) — 모두 루프백",
                ok and listen and any(s[0] == "tcp" and s[5] == TCP_LISTEN for s in sh) and any(s[0] == "udp" for s in sh) and not outside(sh),
                [(s[0], s[5]) for s in sh])
        port = (hd.call("peers.list").get("ok") or {}).get("listen", {}).get("port")
        # 코드 = H 의 UIA 트리에서
        text, rc = uia(H, "host-code")
        codes = [n for n in uia_names(text) if re.fullmatch(r"\d{3} \d{3}", n)]
        C.check("② 코드를 H 화면(UIA)에서 읽음 — 양성 대조: 표시 중인 코드 대화상자는 접근성 노드에 있다(I-P1 허용)", rc == 0 and len(set(codes)) == 1, (rc, len(codes)))
        if not codes:
            return
        code = codes[0].replace(" ", "")
        controls = []
        while len(controls) < 20:
            c = "%06d" % random.randrange(1_000_000)
            if c != code and c not in controls:
                controls.append(c)
        hits, ctx, ctrl, mib = dump_hits(H.pid, BASE / "h-open.dmp", [code], controls, "H", "open")
        rep["dump_h_open"] = {"mib": mib, "code_hits": hits and hits[code], "ctx": ctx and ctx[code], "controls_max": ctrl and max(ctrl)}
        C.info("② 양성 대조: 코드 대화상자가 떠 있을 때 H 메모리 덤프의 코드 일치(숫자 경계) / 문맥 \"code\":\"…\" / 무작위 대조 20개 최대",
               rep["dump_h_open"])
        # J [연결할 기기 찾기] → [주소 직접 입력] → 코드 칸
        jd.ev("document.getElementById('peers-join-open').click();1")
        wait_until(lambda: jd.ev("(function(){var e=document.getElementById('peers-join-search');return !(e&&e.textContent.indexOf('찾는 중')>=0);})()") is True, 20)
        jd.ev("(function(){var i=document.getElementById('peers-manual');i.value=%s;i.dispatchEvent(new Event('input',{bubbles:true}));})();1"
              % json.dumps("%s:%s" % (hip, port)))
        jd.ev("document.getElementById('peers-manual-go').click();1")
        ok, _ = jd.wait_js("document.getElementById('peers-code-input')!==null", True, timeout=20)
        C.check("② J [주소 직접 입력] → 코드 입력 칸", ok)
        contaminated = True
        if real_input:
            cur = winmouse.cursor_pos()
            clicked, fg = real_click_element(J, jd, "peers-code-input")
            focused = jd.ev("document.activeElement&&document.activeElement.id") == "peers-code-input"
            if clicked and fg and focused and foreground_root() == dash_hwnd(J):
                send_keys([ord(ch) for ch in code])
                contaminated = False
            else:
                C.info("② 실제 키보드 안전 중단 — J 대시보드가 전경이 아니거나 칸에 초점이 없어 키를 보내지 않음", (clicked, fg, focused))
            try:
                winmouse.restore_cursor(cur[0], cur[1], winmouse.virtual_screen())
            except Exception:  # noqa: BLE001 — 커서 원위치는 실패해도 시험 판정과 무관
                pass
        if contaminated:
            jd.ev("(function(){var i=document.getElementById('peers-code-input');i.value=%s;})();1" % json.dumps(code))
        rep["code_input"] = "real_keyboard" if not contaminated else "harness_eval(J 오염)"
        n_len = jd.ev("document.getElementById('peers-code-input').value.length")
        C.check("② J 코드 칸에 6글자(%s)" % rep["code_input"], n_len == 6, n_len)
        pressed = click_text(jd, "확인")
        okj, _ = jd.wait_js("document.getElementById('peers-approve-confirm')!==null", True, timeout=25)
        okh, _ = hd.wait_js("document.getElementById('peers-approve-confirm')!==null", True, timeout=25)
        if not C.check("② [확인] → 양쪽 승인 창", pressed and okj and okh):
            # 진단(R5-T8c): 양쪽 페어링 단계·실패 사유(코드 없음 — `pairing.status` 는 코드를 싣지 않는다)
            for side, d in (("H", hd), ("J", jd)):
                st = d.call("pairing.status").get("ok") or {}
                print("DIAG ② %s pressed=%s host=%s joiner=%s" % (side, pressed, (st.get("host") or {}).get("phase"),
                                                               {k: (st.get("joiner") or {}).get(k) for k in ("phase", "fail")}), flush=True)
        W.sample(apps)
        # ③ AC-69 — 접근성 트리
        th, _ = uia(H, "host-approve")
        tj, _ = uia(J, "join-approve")

        def fps(text):
            names = uia_names(text)
            joined = "\n".join(names)
            my = re.search(r"이 PC 지문\s*\n?\s*([0-9a-f]{4} ?[0-9a-f]{4})", joined)
            peer = re.search(r"상대 지문\s*\n?\s*([0-9a-f]{4} ?[0-9a-f]{4})", joined)
            conf = [n for n in names if re.fullmatch(r"[A-Z2-9]{4} [A-Z2-9]{4}", n)]
            return (my and my.group(1).replace(" ", ""), peer and peer.group(1).replace(" ", ""), conf[:1])

        fh, fj = fps(th), fps(tj)
        rep["ac69_shapes"] = {"host": [bool(x) for x in fh], "join": [bool(x) for x in fj]}
        C.check("③ AC-69 접근성 트리: 두 창 모두 이 PC 지문·상대 지문·세션 확인 값", all(fh) and all(fj), rep["ac69_shapes"])
        C.check("③ AC-69 H 의 '상대 지문' = J 의 '이 PC 지문' · J 의 '상대 지문' = H 의 '이 PC 지문'", all(fh) and all(fj) and fh[1] == fj[0] and fj[1] == fh[0])
        C.check("③ AC-69 세션 확인 값 두 화면 같음(접근성 트리)", all(fh) and all(fj) and fh[2] == fj[2])
        compare = "두 화면의 확인 값 8글자가 서로 같을 때만 [연결] 을 누르세요(지문은 참고용)"  # T10 F-1 · N-05
        C.check("③ 승인 창 UIA 에 두 화면 대조 문구(확인 값 기준)", compare in th and compare in tj)
        C.check("③ F-1 승인 창 UIA 에 옛 지문 대조 문구 0", "이쪽 '상대 지문' 이 그쪽 '이 PC 지문' 과 같을 때만" not in th + tj)
        C.check("③ I-P1 승인 창이 뜬 뒤 H 접근성 트리에 코드 0(코드 대화상자는 닫힘)", not any(re.fullmatch(r"\d{3} \d{3}", n) for n in uia_names(th)) and not code_in_text(th, code))
        act = [d.ev("document.activeElement.type+':'+document.activeElement.value") for d in (hd, jd)]
        C.check("③ AC-69 처음 초점 = 권한 '보기만'([연결] 아님) · 기본 선택 보기만", act == ["radio:view", "radio:view"] and
                hd.ev("document.querySelector('input[type=radio]:checked').value") == "view", act)
        # 게이트 10: 실제 키보드 Enter 한 번 → 연결되지 않음
        if real_input:
            cur = winmouse.cursor_pos()
            hid_radio = hd.ev("(function(){var r=document.querySelector('dialog input[type=radio][value=view]');if(!r)return null;if(!r.id)r.id='t8-view-radio';return r.id;})()")
            clicked, fg = real_click_element(H, hd, hid_radio) if hid_radio else (False, False)
            if clicked and fg and foreground_root() == dash_hwnd(H):
                send_keys([0x0D], vk=True)
                time.sleep(1.5)
                still = hd.ev("document.getElementById('peers-approve-confirm')!==null")
                st = (hd.call("pairing.status").get("ok") or {}).get("host", {}).get("phase")
                C.check("③ 게이트 10 실제 키보드: '보기만' 을 누르고 Enter 한 번 → 승인 창 그대로·연결 안 됨", still is True and st == "approval", (still, st))
            else:
                C.info("③ 게이트 10 실제 키보드 안전 중단(H 가 전경이 아님 — 키 보내지 않음)", (clicked, fg))
            try:
                winmouse.restore_cursor(cur[0], cur[1], winmouse.virtual_screen())
            except Exception:  # noqa: BLE001
                pass
        # ④ 양쪽 [연결]
        C.check("④ 양쪽 [연결]", click_text(jd, "연결") and click_text(hd, "연결"))

        def both_connected():
            for d in (hd, jd):
                c = d.ev(CARD_JS)
                if not (isinstance(c, dict) and c.get("status") == "connected"):
                    for dd in (hd, jd):
                        cc = dd.ev(CARD_JS)
                        if isinstance(cc, dict) and cc.get("id"):
                            dd.ev("(function(){var b=document.getElementById('peers-refresh-%s');if(b&&!b.disabled)b.click();})();1" % cc["id"])
                    return False
            return True

        C.check("④ 양쪽 카드 '연결됨'", wait_until(both_connected, 120, 2.0) is True)
        for d in (hd, jd):
            if d.ev("document.querySelectorAll('dialog').length"):
                click_text(d, "닫기")
        time.sleep(1.0)
        W.sample(apps)
        rep["webview_identity_modules"] = identity_modules({"H": H, "J": J})
        socks = sockets({H.pid, J.pid})
        C.check("④ 연결된 동안 두 앱 소켓 모두 루프백(로컬·원격)", socks and not outside(socks), len(outside(socks)))
        # 카나리 — 코드
        for side, a, d in (("H", H, hd), ("J", J, jd)):
            # 코드를 페이지에 보내지 않는다(보내면 그 명령 메아리가 events.log·메모리에 코드를 남긴다) — 페이지의 6자리 후보를
            # FNV-1a 로 줄여 돌려받아 하네스 쪽에서 비교한다.
            hashes = d.ev(DOM_FNV_JS)
            dom_has = not isinstance(hashes, list) or fnv1a(code) in hashes
            C.check("④ I-P1 %s 대화상자를 닫은 뒤 DOM 에 코드 0(페이지 6자리 후보 FNV 비교)" % side, not dom_has,
                    len(hashes) if isinstance(hashes, list) else hashes)
            t, rc = uia(a, "after-%s" % side)
            C.check("④ I-P1 %s 대화상자를 닫은 뒤 접근성 트리에 코드 0" % side, rc == 0 and not code_in_text(t, code), rc)
            app_lines, echo = events_split(a, code)
            tolerated = side == "J" and contaminated
            C.check("④ I-P1 %s events.log(브리지 로그 포함) 앱 기록에 코드 0 · 하네스 메아리 %d줄%s" % (side, echo, " (J 대체 경로)" if tolerated else ""),
                    not app_lines and (echo == 0 or tolerated), (len(app_lines), echo))
            found = scan_home(a.home, code, skip_names=("events.log",))
            dbf = {k: v for k, v in found.items() if k.startswith("pcdeck.db")}
            C.check("④ I-P1 %s DB 본체·WAL·SHM 바이트(UTF-8·UTF-16)에 코드 0" % side, not dbf, dbf)
            other = {k: v for k, v in found.items() if not k.startswith("pcdeck.db") and not k.startswith("control/")}
            C.check("④ I-P1 %s 시험 홈의 그 밖 파일에 코드 0(하네스 명령 파일 제외)" % side, not other, other)
            rows = event_log_rows(a.home)
            C.check("④ I-P1 %s event_log 전 행·전 칸에 코드 0 (%d행)" % (side, len(rows)), rows and not any(re.search(r"(?<!\d)%s(?!\d)" % code, " ".join(r)) for r in rows))
            other_ip, my_ip = (jip, hip) if side == "H" else (hip, jip)
            logs = [ln for ln in a.events_lines() if 'command "dashboard eval ' not in ln and "dashboard-eval result=" not in ln and "peers started" not in ln]
            C.check("④ §16 %s events.log 에 상대 주소·자기 주소 0(시작 줄 제외) · 기기 이름 0" % side,
                    not any(other_ip in ln or my_ip in ln for ln in logs) and not any("시험 PC" in ln for ln in logs))
            C.check("④ §16 %s event_log 에 주소 0" % side, not any(other_ip in " ".join(r) or my_ip in " ".join(r) for r in rows))
        for side, a in (("H", H), ("J", J)):
            hits, ctx, ctrl, mib = dump_hits(a.pid, BASE / ("%s-after.dmp" % side), [code], controls, side, "after")
            rep["dump_%s_after" % side] = {"mib": mib, "code_hits": hits and hits[code], "ctx": ctx and ctx[code], "controls_max": ctrl and max(ctrl),
                                           "controls_mean": ctrl and round(sum(ctrl) / len(ctrl), 2)}
            # I-P1(§6.6) 판정 규칙 — R5-T8c CTO 결정: 게이트 = 앱 소유 저장소 지움(단위 시험 `ipc::peers::tests::
            # wipes_cover_the_whole_owned_allocation`·`dashboard::bridge::tests::peers_code_reply_splices_code_into_exact_buffer`) + 덤프에서
            # `"code":"<코드>"` 문맥 일치(UTF-8·UTF-16LE) 0. 숫자 단독 일치는 해제된 힙·웹뷰 런타임 잔여로 **기록만**(수·영역·모양을 계속 출력).
            # `--strict-dump` 는 예전 이름 그대로 받는다(판정식은 같다 — 문맥 0).
            ok_ctx = ctx is not None and ctx[code] == 0
            C.check("④ I-P1 %s 메모리 덤프(대화상자 닫은 뒤) — 문맥 \"code\":\"…\" 0 [게이트]" % side, ok_ctx, rep["dump_%s_after" % side])
            last = CTX_DETAIL[-1] if CTX_DETAIL and CTX_DETAIL[-1]["side"] == side and CTX_DETAIL[-1]["tag"] == "after" else {}
            rep["dump_%s_after" % side]["digit_regions"] = last.get("digit_regions")
            rep["dump_%s_after" % side]["escaped_ctx"] = last.get("escaped_ctx")
            C.info("④ I-P1 %s 메모리 덤프 숫자 단독 일치(기록 — 판정 아님): 코드 %s · 무작위 대조 20개 최대 %s · 영역·모양 %s · 이스케이프형 문맥 %s" % (
                side, hits and hits[code], ctrl and max(ctrl), last.get("digit_regions"), last.get("escaped_ctx")), rep["dump_%s_after" % side])
        # ⑤ 해제 → 소켓 0
        rv = revoke_timed(hd, jd, H, J)
        rep["revoke"] = rv
        print("INFO ⑤ 해제 시각 %s" % rv, flush=True)
        if not C.check("⑤ J [연결 끊기] → 양쪽 '연결 해제됨'", rv["clicked"] and rv["both_s"] is not None, rv):
            revoke_diag(hd, jd, H, J)
        gone = wait_until(lambda: not [s for s in sockets({H.pid, J.pid})], 20, 1.0)
        C.check("⑤ R-18·AC-70 신뢰 0 → 두 앱 소켓 0", gone is True, [(s[0], s[5]) for s in sockets({H.pid, J.pid})])
        W.sample(apps)
        for side, a in (("H", H), ("J", J)):
            a.command("dashboard close", settle=1.0)
            q = a.quit()
            cm = CHECK_RE.search(a.events_text())
            C.check("⑤ %s 정상 종료 · 멈출 때 루프백 밖 시도 0 · 루프백 밖 소켓 0" % side, q == 0 and cm and cm.group(1) == "0" and cm.group(2) == "0",
                    (q, cm and cm.groups()))
        if NETLOG:
            netlog_report(rep, W)
        rep["watch"] = {"samples": W.samples, "app_outside": sorted(map(str, W.app_outside)), "child_outside": sorted(map(str, W.child_outside)),
                        "child_remote_ports": sorted(W.child_remote_ports)}
        C.check("관찰 앱 프로세스 루프백 밖 소켓 0 (표본 %d회)" % W.samples, not W.app_outside, rep["watch"]["app_outside"])
        C.info("관찰 WebView2 자식 프로세스 루프백 밖 소켓(주소 원문 없이 종류·원격 포트만)", rep["watch"])
    finally:
        for a in apps:
            try:
                if a.proc is not None and a.proc.poll() is None:
                    a.quit()
            except RuntimeError as e:
                print("WARN " + str(e), flush=True)
            a.cleanup()


# ------------------------------------------------------------------ key (AC-72)

def phase_key(C, rep, lexe):
    apps = []
    try:
        if not lexe.exists():
            C.blocked("AC-72 실앱", "기능 빌드 exe 없음")
            return
        A, m, ln = start(lexe, "r5-t8-key")
        apps.append(A)
        if not m:
            C.blocked("AC-72 실앱", "루프백 진입점 없음 — 누르지 않음")
            return
        d, ok = open_dash(A)
        d.ev("document.getElementById('peers-host-start').click();1")
        made = wait_until(lambda: (d.call("peers.list").get("ok") or {}).get("self", {}).get("key_state") == "ready", 20)
        click_text(d, "대기 끝내기")
        time.sleep(1.0)
        lst = d.call("peers.list").get("ok") or {}
        id1 = (lst.get("self") or {}).get("device_id")
        C.check("AC-72 준비: [새 기기 추가] 로 키를 만들고 대기를 끝냄", made and id1 and (lst.get("listen") or {}).get("open") is False)
        btn_normal = d.ev("!!Array.from(document.querySelectorAll('button')).filter(function(b){return b.textContent==='새 열쇠 만들기';})[0]")
        C.check("AC-72 음성 대조군: 정상 키 → [새 열쇠 만들기] 가 DOM 에 없다", btn_normal is False, btn_normal)
        A.command("dashboard close", settle=1.0)
        C.check("AC-72 첫 실행 정상 종료", A.quit() == 0)
        keyf = A.home / "keys" / "device.key"
        b = bytearray(keyf.read_bytes())
        before = hashlib_sha(bytes(b))
        b[len(b) // 2] ^= 0x01
        keyf.write_bytes(bytes(b))
        flipped = hashlib_sha(bytes(b))
        # 같은 홈으로 다시 시작(App 은 새 홈을 만들므로 홈을 넘긴다)
        B = App.__new__(App)
        B.exe, B.home, B.args = A.exe, A.home, A.args
        B.env = dict(A.env)
        B.proc = None
        B._commands = None
        n_before = len(A.events_lines())  # 같은 events.log 에 이어 쓴다 — 첫 실행의 시작 줄을 다시 읽지 않게
        B.start()
        apps.append(B)
        ln2 = B.wait_event("peers ", timeout=25, since=n_before)
        C.check("AC-72 재시작: 열쇠 상태 = 읽을 수 없음(시작 기록)", ln2 is not None and "unreadable" in ln2, ln2)
        C.check("AC-72 조용한 재생성 0: 키 파일이 뒤집은 그대로", hashlib_sha(keyf.read_bytes()) == flipped and flipped != before)
        s = sockets({B.pid})
        C.check("AC-72 수신 소켓 0(프로세스 소켓 표)", not s, len(s))
        d2, ok = open_dash(B)
        txt = d2.ev("document.getElementById('panel-devices').textContent") or ""
        has_btn = d2.ev("!!Array.from(document.querySelectorAll('button')).filter(function(b){return b.textContent==='새 열쇠 만들기';})[0]")
        C.check("AC-72 안내 '기기 열쇠를 읽을 수 없습니다' + [새 열쇠 만들기] 단추(DOM)", "기기 열쇠를 읽을 수 없습니다" in txt and has_btn is True, (len(txt), has_btn))
        t, rc = uia(B, "key-unreadable")
        C.check("AC-72 접근성 트리에도 안내·단추", rc == 0 and "기기 열쇠를 읽을 수 없습니다" in t and "새 열쇠 만들기" in t, rc)
        d2.ev("Array.from(document.querySelectorAll('button')).filter(function(b){return b.textContent==='새 열쇠 만들기';})[0].click();1")
        d2.wait_js("document.querySelectorAll('dialog').length", 1, timeout=10)
        dlg = d2.ev("document.querySelector('dialog')?document.querySelector('dialog').textContent:''") or ""
        C.check("AC-72 확인 대화상자 문구(§12.3)", "모든 연결 기기를 다시 연결해야 합니다 — 계속할까요?" in dlg, dlg[:120])
        btns = d2.ev("JSON.stringify(Array.from(document.querySelectorAll('dialog button')).map(function(b){return b.textContent;}))")
        go = next((x for x in (btns or []) if x not in ("취소", "닫기")), None)
        click_text(d2, go) if go else None
        ok_new = wait_until(lambda: (d2.call("peers.list").get("ok") or {}).get("self", {}).get("key_state") == "ready", 20)
        lst2 = d2.call("peers.list").get("ok") or {}
        id2 = (lst2.get("self") or {}).get("device_id")
        C.check("AC-72 [새 열쇠 만들기] → 열쇠 준비됨 · 새 device_id", ok_new and id2 and id2 != id1)
        C.check("AC-72 확인 대화상자 닫힌 뒤 DOM 0 · 버튼 사라짐",
                d2.ev("document.querySelectorAll('dialog').length") == 0 and
                d2.ev("!!Array.from(document.querySelectorAll('button')).filter(function(b){return b.textContent==='새 열쇠 만들기';})[0]") is False)
        rows = event_log_rows(B.home)
        C.check("AC-72 event_log peer_event key_replaced 1행", sum(1 for r in rows if r[0] == "peer_event" and "key_replaced" in r[2]) == 1)
        # 새 키로 페어링(IF-09 — 이 단계는 코드 카나리를 보지 않는다)
        mb = STARTED_RE.search(ln2 or "")
        J, mj, _ = start(lexe, "r5-t8-key-j", {"PCDECK_TEST_LOOPBACK_PEERS": mb.group(3) if mb else ""})
        apps.append(J)
        jd, okj = open_dash(J)
        st = d2.call("pairing.start_host", {"tailscale": False}).get("ok") or {}
        port = (d2.call("peers.list").get("ok") or {}).get("listen", {}).get("port")
        jd.call("pairing.join", {"manual": "%s:%s" % (mb.group(3), port)})
        wait_until(lambda: (jd.call("pairing.status").get("ok") or {}).get("joiner", {}).get("phase") == "need_code", 20)
        jd.call("pairing.enter_code", {"code": st.get("code")})
        wait_until(lambda: (d2.call("pairing.status").get("ok") or {}).get("host", {}).get("phase") == "approval", 25)
        jd.call("pairing.approve", {"perm": "view"})
        d2.call("pairing.approve", {"perm": "view"})
        done = wait_until(lambda: any(x.get("trust_state") == "trusted" for x in (d2.call("peers.list").get("ok") or {}).get("devices", [])), 30)
        C.check("AC-72 새 키로 페어링 성공(호스트 기기 목록 trusted 1)", done)
        for a in (J, B):
            a.command("dashboard close", settle=1.0)
            C.check("AC-72 정상 종료", a.quit() == 0)
    finally:
        for a in apps:
            try:
                if a.proc is not None and a.proc.poll() is None:
                    a.quit()
            except RuntimeError as e:
                print("WARN " + str(e), flush=True)
        for a in apps:
            if hasattr(a, "cleanup") and a.home.exists():
                a.cleanup()


def hashlib_sha(b):
    import hashlib
    return hashlib.sha256(b).hexdigest()


# ------------------------------------------------------------------ mem

def memmeter(app, label, seconds):
    env = dict(os.environ, PCDECK_HOME=str(app.home))
    return subprocess.Popen([sys.executable, "-I", "-X", "utf8", str(REPO / "tests" / "harness" / "memmeter.py"), "--pid", str(app.pid),
                             "--label", label, "--idle-seconds", str(seconds), "--interval", "5", "--dashboard", "none", "--wait-start", "0"],
                            env=env, stdout=subprocess.PIPE, stderr=subprocess.STDOUT)


def mem_result(app, proc, timeout):
    out, _ = proc.communicate(timeout=timeout)
    summ = sorted((app.home / "measurements").glob("*-summary.json"))
    res = {"rc": proc.returncode}
    if summ:
        sj = json.loads(summ[-1].read_text(encoding="utf-8"))
        mi = sj.get("m_idle") or {}
        res.update({"private_ws": (mi.get("private_ws") or {}).get("text"), "private_bytes": (mi.get("private_bytes") or {}).get("text"),
                    "private_ws_mib": (mi.get("private_ws") or {}).get("mib"), "private_bytes_mib": (mi.get("private_bytes") or {}).get("mib"),
                    "proc_count": mi.get("proc_count"), "verdict": sj.get("verdict")})
    return res


def pair_ipc(hd, jd, host_ip):
    st = hd.call("pairing.start_host", {"tailscale": False}).get("ok") or {}
    port = (hd.call("peers.list").get("ok") or {}).get("listen", {}).get("port")
    jd.call("pairing.join", {"manual": "%s:%s" % (host_ip, port)})
    wait_until(lambda: (jd.call("pairing.status").get("ok") or {}).get("joiner", {}).get("phase") == "need_code", 20)
    jd.call("pairing.enter_code", {"code": st.get("code")})
    wait_until(lambda: (hd.call("pairing.status").get("ok") or {}).get("host", {}).get("phase") == "approval", 25)
    jd.call("pairing.approve", {"perm": "view"})
    hd.call("pairing.approve", {"perm": "view"})
    return wait_until(lambda: (hd.call("pairing.status").get("ok") or {}).get("host", {}).get("phase") == "idle", 25)


def phase_mem(C, rep, exe, lexe, run_k, seconds):
    apps = []
    try:
        R, _, _ = start(exe, "r5-t8-mem-rel%d" % run_k)
        apps.append(R)
        F, mf, _ = start(lexe, "r5-t8-mem-f0-%d" % run_k)
        apps.append(F)
        H, mh, _ = start(lexe, "r5-t8-mem-h%d" % run_k)
        apps.append(H)
        if not (mf and mh):
            C.blocked("상주 연결 2", "기능 빌드 진입점 없음")
            return
        hip = mh.group(3)
        J1, _, _ = start(lexe, "r5-t8-mem-j1-%d" % run_k, {"PCDECK_TEST_LOOPBACK_PEERS": hip})
        J2, _, _ = start(lexe, "r5-t8-mem-j2-%d" % run_k, {"PCDECK_TEST_LOOPBACK_PEERS": hip})
        apps += [J1, J2]
        hd, _ = open_dash(H)
        j1d, _ = open_dash(J1)
        ok1 = pair_ipc(hd, j1d, hip)
        j2d, _ = open_dash(J2)
        ok2 = pair_ipc(hd, j2d, hip)
        devs = wait_until(lambda: [x for x in (hd.call("peers.list").get("ok") or {}).get("devices", []) if x.get("trust_state") == "trusted"]
                          if len([x for x in (hd.call("peers.list").get("ok") or {}).get("devices", []) if x.get("trust_state") == "trusted"]) == 2 else None, 40)
        C.check("mem%d: H 가 J1·J2 와 연결(trusted 2)" % run_k, ok1 and ok2 and devs and len(devs) == 2)
        # 같은 조건: 세 측정 대상 모두 대시보드를 한 번 열고 닫은 뒤(WebView2 를 한 번 띄운 흔적을 같게)
        for a in (R, F):
            open_dash(a)
        for a in (R, F, H, J1, J2):
            a.command("dashboard close", settle=1.0)
        time.sleep(5)
        procs = [(R, memmeter(R, "r5-t8-rel-c0-%d" % run_k, seconds)), (F, memmeter(F, "r5-t8-dbg-c0-%d" % run_k, seconds)),
                 (H, memmeter(H, "r5-t8-dbg-c2-%d" % run_k, seconds))]
        res = {}
        for tag, (a, p) in zip(("release_c0", "debug_c0", "debug_c2"), procs):
            res[tag] = mem_result(a, p, seconds + 180)
        # 측정 동안 H 의 연결이 살아 있었는가(목록 상태)
        hd2, _ = open_dash(H)
        st = [x.get("status") for x in (hd2.call("peers.list").get("ok") or {}).get("devices", [])]
        res["h_device_status_after"] = st
        rep["mem%d" % run_k] = res
        for tag in ("release_c0", "debug_c0", "debug_c2"):
            r = res[tag]
            # memmeter 종료 4 = 측정 동안 ~/.claude 엄격 항목 변화(IsolationGuard). 시험 모드 pcdeck 은 Claude 폴더가 없어(--claude-home
            # 없음 → 부재) 그 폴더를 열지 않는다 — 같은 PC 의 다른 Claude Code 세션 몫이라 판정에서 빼고 따로 기록한다(T8-RESULT §6).
            C.check("mem%d %s: 판정 %s · Private WS %s (memmeter 종료 %s)" % (run_k, tag, (r.get("verdict") or {}).get("private_ws"), r.get("private_ws"), r.get("rc")),
                    (r.get("verdict") or {}).get("private_ws") == "pass" and r.get("rc") in (0, 4), r)
        C.check("mem%d: 측정 뒤 H 의 두 기기 상태 '연결됨'" % run_k, st.count("connected") == 2, st)
        for a in apps:
            a.command("dashboard close", settle=0.5)
    finally:
        for a in apps:
            try:
                if a.proc is not None and a.proc.poll() is None:
                    a.quit()
            except RuntimeError as e:
                print("WARN " + str(e), flush=True)
            a.cleanup()


def phase_f6(C, rep, lexe, seconds):
    """R5-T8b · T10 F-6: 조이너가 먼저 [연결] 한 뒤 호스트가 결정하는 동안 호스트 본체(pcdeck.exe) CPU. 고치기 전에는 호스트 승인 대기
    루프가 닫힌 통로에서 즉시 돌아와 한 코어를 썼다(최대 60초). 두 인스턴스 루프백, IPC 로 승인 창까지(코드는 하네스가 IPC 로 운반 —
    이 단계는 카나리 시험이 아니다). 대조: 같은 창에서 조이너 CPU."""
    apps = []
    try:
        H, mh, _ = start(lexe, "r5-t8b-f6-h")
        apps.append(H)
        if not mh:
            C.blocked("F-6", "기능 빌드 진입점 없음")
            return
        hip = mh.group(3)
        J, _, _ = start(lexe, "r5-t8b-f6-j", {"PCDECK_TEST_LOOPBACK_PEERS": hip})
        apps.append(J)
        hd, _ = open_dash(H)
        jd, _ = open_dash(J)
        st = hd.call("pairing.start_host", {"tailscale": False}).get("ok") or {}
        port = (hd.call("peers.list").get("ok") or {}).get("listen", {}).get("port")
        jd.call("pairing.join", {"manual": "%s:%s" % (hip, port)})
        wait_until(lambda: (jd.call("pairing.status").get("ok") or {}).get("joiner", {}).get("phase") == "need_code", 20)
        jd.call("pairing.enter_code", {"code": st.get("code")})
        both = wait_until(lambda: (hd.call("pairing.status").get("ok") or {}).get("host", {}).get("phase") == "approval" and
                          (jd.call("pairing.status").get("ok") or {}).get("joiner", {}).get("phase") == "approval", 25)
        C.check("F-6 양쪽 승인 창", both is True)
        # 대시보드는 열어 둔 채(두 앱 같은 조건 — 페이지가 상태를 폴링한다). 조이너가 먼저 [연결].
        jd.call("pairing.approve", {"perm": "view"})
        time.sleep(1.0)  # 조이너의 approve 가 호스트 읽기 스레드에 닿을 때까지
        window = float(seconds)
        h0, j0, t0 = cpu_seconds(H.pid), cpu_seconds(J.pid), time.monotonic()
        time.sleep(window)
        h1, j1, t1 = cpu_seconds(H.pid), cpu_seconds(J.pid), time.monotonic()
        wall = t1 - t0
        pct = lambda a, b: None if a is None or b is None else round(100.0 * (b - a) / wall, 2)  # noqa: E731
        res = {"window_s": round(wall, 1), "host_cpu_pct_of_one_core": pct(h0, h1), "joiner_cpu_pct_of_one_core": pct(j0, j1),
               "host_cpu_s": None if h0 is None or h1 is None else round(h1 - h0, 3)}
        rep["f6"] = res
        print("INFO F-6 %s" % res, flush=True)
        hp = res["host_cpu_pct_of_one_core"]
        C.check("F-6 조이너 승인 뒤 호스트 결정 대기 %.0f초: H CPU < 5%% (한 코어 기준 — 고치기 전 ≈100%%)" % wall,
                hp is not None and hp < 5.0, res)
        phase = (hd.call("pairing.status").get("ok") or {}).get("host", {}).get("phase")
        C.check("F-6 기다리는 동안 호스트는 여전히 승인 창(시한 안)", phase == "approval", phase)
        t2 = time.monotonic()
        hd.call("pairing.approve", {"perm": "view"})
        idle = wait_until(lambda: (hd.call("pairing.status").get("ok") or {}).get("host", {}).get("phase") == "idle", 25, 0.2)
        res["host_done_after_approve_s"] = round(time.monotonic() - t2, 2)
        C.check("F-6 호스트 [연결] → 곧바로 페어링 끝(잠든 대기가 결정에 깨어남)", idle is True and res["host_done_after_approve_s"] < 5, res)
    finally:
        for a in apps:
            try:
                if a.proc is not None and a.proc.poll() is None:
                    a.quit()
            except RuntimeError as e:
                print("WARN " + str(e), flush=True)
            a.cleanup()


def phase_mem0(C, rep, exe, run_k, seconds):
    """R4 상주 방법과 같은 조건(대시보드를 한 번도 열지 않음) — release 연결 0. R4 기록(칩 켬·세션 4개) 과의 비교 기준."""
    apps = []
    try:
        R, _, _ = start(exe, "r5-t8-mem0-%d" % run_k)
        apps.append(R)
        time.sleep(5)
        r = mem_result(R, memmeter(R, "r5-t8-rel-c0-nodash-%d" % run_k, seconds), seconds + 180)
        rep["mem0_%d" % run_k] = r
        C.check("mem0-%d release 연결 0(대시보드 안 엶): 판정 %s · Private WS %s" % (run_k, r.get("verdict"), r.get("private_ws")),
                r.get("verdict", {}).get("private_ws") == "pass", r)
    finally:
        for a in apps:
            try:
                if a.proc is not None and a.proc.poll() is None:
                    a.quit()
            except RuntimeError as e:
                print("WARN " + str(e), flush=True)
            a.cleanup()


def main():
    sys.stdout.reconfigure(encoding="utf-8", errors="replace")
    ap = argparse.ArgumentParser()
    ap.add_argument("--phase", required=True, choices=["main", "key", "mem", "mem0", "f6", "revoke"])
    ap.add_argument("--exe", default=str(REPO / "target" / "release" / "pcdeck.exe"))
    ap.add_argument("--loopback-exe", default=str(REPO / "target" / "debug" / "pcdeck.exe"))
    ap.add_argument("--out")
    ap.add_argument("--run", type=int, default=1)
    ap.add_argument("--seconds", type=int, default=300)
    ap.add_argument("--no-real-input", action="store_true")
    ap.add_argument("--repeat", type=int, default=10, help="revoke: 반복 횟수")
    ap.add_argument("--netlog", action="store_true", help="main: 앱마다 WebView2 NetLog(이 시험 폴더) + DNS 캐시 대조(R5-T8c)")
    ap.add_argument("--max-delay", type=float, default=35.0, help="revoke: 연결됨 뒤 무작위 지연 상한(초)")
    ap.add_argument("--strict-dump", action="store_true",
                    help="예전 이름 호환(R5-T8c 부터 판정식은 기본과 같다: 덤프의 \"code\":\"…\" 문맥 0 = 게이트, 숫자 단독 일치는 기록)")
    a = ap.parse_args()
    global STRICT_DUMP, NETLOG
    STRICT_DUMP = a.strict_dump
    NETLOG = a.netlog
    common.setup_utf8()
    winlib.set_dpi_aware()
    hygiene.require_free_disk(extra_gib=2, what="R5-T8 실앱(메모리 덤프 포함)")
    hygiene.own(BASE)
    BASE.mkdir(parents=True)
    C = Checks()
    rep = {}
    try:
        exe, lexe = pathlib.Path(a.exe).resolve(), pathlib.Path(a.loopback_exe).resolve()
        if a.phase == "main":
            phase_main(C, rep, exe, lexe, not a.no_real_input)
        elif a.phase == "key":
            phase_key(C, rep, lexe)
        elif a.phase == "f6":
            # 승인 창 60초(단조) 안에서 재야 한다 — 최대 45초.
            phase_f6(C, rep, lexe, min(a.seconds, 45))
        elif a.phase == "mem0":
            phase_mem0(C, rep, exe, a.run, a.seconds)
        elif a.phase == "revoke":
            phase_revoke(C, rep, lexe, a.repeat, a.max_delay)
        else:
            phase_mem(C, rep, exe, lexe, a.run, a.seconds)
    finally:
        hygiene.release(BASE)
    p, f, b = C.summary()
    print("RESULT pass=%d fail=%d blocked=%d" % (p, f, b), flush=True)
    if a.out:
        rep["dump_ctx_detail"] = CTX_DETAIL
        pathlib.Path(a.out).write_text(json.dumps({"results": C.results, "report": rep}, ensure_ascii=False, indent=1), encoding="utf-8")
    return 0 if f == 0 and b == 0 else 1


if __name__ == "__main__":
    sys.exit(main())
