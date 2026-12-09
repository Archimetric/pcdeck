"""R4-T5 Claude 칩 시험·측정 도우미 - 카나리 생성, 실제 중계기 실행, 코어 메모리 덤프(MiniDumpWriteDump), 바이트 검색,
응답 없는 파이프 서버, DB 읽기(읽기 전용, 앱이 끝난 뒤). Python 표준 라이브러리 + ctypes 만(설치 0).

안전 장치:
- 카나리·토큰 모양 문자열은 실행 중 조각을 이어 붙여 만든다(소스에 완성형 없음). 값은 어디에도 출력하지 않는다(종류 이름만).
- 메모리 덤프는 이 시험이 띄운 pcdeck PID 하나만, %TEMP%\\pcdeck-r4-t5-<실행ID>\\ 아래에 쓰고 검색이 끝나면 바로 지운다
  (R-018 §3 대용량 시험 파일 즉시 정리). 덤프 내용은 출력하지 않는다.
- 응답 없는 파이프 서버는 이 시험 프로세스 안의 핸들이다(다른 프로세스를 건드리지 않음). 앱이 끝난 뒤 남은 이름으로만 만든다.
- DB 는 앱이 끝난 뒤 `mode=ro` 로만 연다.
"""

import ctypes
import json
import os
import pathlib
import secrets
import sqlite3
import string
import subprocess
import sys
import time
from ctypes import wintypes as wt

ALNUM = string.ascii_letters + string.digits
B64 = ALNUM + "+/"


def _noise(n, alphabet):
    return "".join(secrets.choice(alphabet) for _ in range(n))


class Canaries:
    """평문 카나리 + 토큰 모양 가짜 3종(Anthropic 키 형·GitHub 토큰 형·긴 base64). 실제 키가 아니다."""

    def __init__(self):
        self.values = {
            "plain": "-".join(["PCD", "T5", "CANARY", _noise(10, ALNUM)]),
            "anthropic_like": "".join(["sk", "-", "ant", "-", "api03", "-", _noise(80, ALNUM)]),
            "github_like": "".join(["gh", "p_", _noise(36, ALNUM)]),
            "base64_like": _noise(120, B64),
        }

    def __getitem__(self, k):
        return self.values[k]

    def needles(self):
        """[(종류, 바이트)] - UTF-8 과 UTF-16LE."""
        out = []
        for k, v in self.values.items():
            out.append((k + "/utf8", v.encode("utf-8")))
            out.append((k + "/utf16", v.encode("utf-16-le")))
        return out

    def found_in_text(self, text):
        return sorted(k for k, v in self.values.items() if v in (text or ""))


def search_file(path, needles, chunk=64 << 20):
    """파일에서 needles([(이름, 바이트)])를 찾는다 -> 찾은 이름 집합. 큰 파일은 겹치게 나눠 읽는다."""
    found = set()
    if not pathlib.Path(path).exists():
        return found
    overlap = max((len(b) for _, b in needles), default=0)
    tail = b""
    with open(path, "rb") as f:
        while True:
            buf = f.read(chunk)
            if not buf:
                break
            data = tail + buf
            for name, b in needles:
                if name not in found and b in data:
                    found.add(name)
            tail = data[-overlap:] if overlap else b""
    return found


def search_bytes(data, needles):
    return {name for name, b in needles if b in data}


# ------------------------------------------------------------------ 중계기

def hook_body(event, session_id, cwd, can=None, **extra):
    """훅 입력 JSON 바이트. can 이 있으면 비밀 자리 전부에 카나리."""
    body = {"session_id": session_id, "cwd": cwd, "hook_event_name": event, "permission_mode": "default"}
    if can is not None:
        p, a, g, b = can["plain"], can["anthropic_like"], can["github_like"], can["base64_like"]
        body.update({
            "transcript_path": "C:\\fake\\%s\\%s.jsonl" % (p, a),
            "prompt": "%s %s %s %s" % (p, a, g, b),
            "tool_name": "Bash",
            "tool_input": {"command": "echo " + a, "env": {"T": g}, "k": [{"x": b}]},
            "tool_response": {"stdout": p, "stderr": g},
            "last_assistant_message": "%s %s" % (p, b),
            "message": a,
            "stop_hook_active": False,
        })
    else:
        body["transcript_path"] = "C:\\fake\\t.jsonl"
    body.update(extra)
    return json.dumps(body, ensure_ascii=False).encode("utf-8")


def run_hook(hook_exe, home, event, body, args=None, extra_env=None, timeout=10):
    """실제 pcdeck-hook.exe 한 번(자식, 끝날 때까지 기다림) -> (종료 코드, 출력 바이트 수, ms)."""
    env = {k: v for k, v in os.environ.items() if k.upper() not in ("CLAUDE_CONFIG_DIR", "PCDECK_HOME", "PCDECK_HOOK_FAULT")}
    env["PCDECK_TEST_MODE"] = "1"
    if home is not None:
        env["PCDECK_HOME"] = str(home)
    env.update(extra_env or {})
    argv = [str(hook_exe)] + (args if args is not None else ["--event", event])
    t0 = time.perf_counter()
    r = subprocess.run(argv, input=body, env=env, capture_output=True, timeout=timeout)
    ms = (time.perf_counter() - t0) * 1000.0
    return r.returncode, len(r.stdout) + len(r.stderr), ms


# ------------------------------------------------------------------ Win32

k32 = ctypes.WinDLL("kernel32", use_last_error=True)
k32.OpenProcess.argtypes = [wt.DWORD, wt.BOOL, wt.DWORD]
k32.OpenProcess.restype = wt.HANDLE
k32.CloseHandle.argtypes = [wt.HANDLE]
k32.CreateFileW.argtypes = [wt.LPCWSTR, wt.DWORD, wt.DWORD, ctypes.c_void_p, wt.DWORD, wt.DWORD, wt.HANDLE]
k32.CreateFileW.restype = wt.HANDLE
k32.CreateNamedPipeW.argtypes = [wt.LPCWSTR, wt.DWORD, wt.DWORD, wt.DWORD, wt.DWORD, wt.DWORD, wt.DWORD, ctypes.c_void_p]
k32.CreateNamedPipeW.restype = wt.HANDLE
INVALID_HANDLE = ctypes.c_void_p(-1).value


def _bad(h):
    return h in (None, 0) or h == INVALID_HANDLE


def minidump(pid, path):
    """그 PID 의 전체 메모리 덤프(MiniDumpWithFullMemory). -> (성공, 크기, 오류 코드)."""
    dbg = ctypes.WinDLL("dbghelp", use_last_error=True)
    dbg.MiniDumpWriteDump.argtypes = [wt.HANDLE, wt.DWORD, wt.HANDLE, wt.DWORD, ctypes.c_void_p, ctypes.c_void_p, ctypes.c_void_p]
    dbg.MiniDumpWriteDump.restype = wt.BOOL
    PROCESS_QUERY_INFORMATION, PROCESS_VM_READ = 0x0400, 0x0010
    hp = k32.OpenProcess(PROCESS_QUERY_INFORMATION | PROCESS_VM_READ, False, pid)
    if _bad(hp):
        return False, 0, ctypes.get_last_error()
    try:
        hf = k32.CreateFileW(str(path), 0x40000000, 0, None, 2, 0x80, None)  # GENERIC_WRITE, CREATE_ALWAYS, NORMAL
        if _bad(hf):
            return False, 0, ctypes.get_last_error()
        try:
            MiniDumpWithFullMemory = 0x00000002
            ok = bool(dbg.MiniDumpWriteDump(hp, pid, hf, MiniDumpWithFullMemory, None, None, None))
            err = 0 if ok else ctypes.get_last_error()
        finally:
            k32.CloseHandle(hf)
    finally:
        k32.CloseHandle(hp)
    size = pathlib.Path(path).stat().st_size if pathlib.Path(path).exists() else 0
    return ok, size, err


class SilentPipeServer:
    """읽지도 연결을 받아 주지도 않는 파이프 서버(버퍼 0) - "파이프 응답 없음" 주입. 같은 이름의 새 인스턴스를 호출마다 만든다."""

    def __init__(self, name):
        self.name = name
        self.h = None

    def fresh_instance(self):
        self.close()
        PIPE_ACCESS_INBOUND = 0x1
        PIPE_TYPE_MESSAGE, PIPE_READMODE_MESSAGE, PIPE_WAIT = 0x4, 0x2, 0x0
        h = k32.CreateNamedPipeW(self.name, PIPE_ACCESS_INBOUND, PIPE_TYPE_MESSAGE | PIPE_READMODE_MESSAGE | PIPE_WAIT, 255, 0, 0, 0, None)
        if _bad(h):
            raise OSError("CreateNamedPipeW 실패 %d" % ctypes.get_last_error())
        self.h = h

    def close(self):
        if self.h is not None:
            k32.CloseHandle(self.h)
            self.h = None


# ------------------------------------------------------------------ DB (앱이 끝난 뒤, 읽기 전용)

def db_rows(db_path, sql, args=()):
    uri = pathlib.Path(db_path).resolve().as_uri() + "?mode=ro"
    con = sqlite3.connect(uri, uri=True, timeout=5)
    try:
        return con.execute(sql, args).fetchall()
    finally:
        con.close()


def db_files(home):
    home = pathlib.Path(home)
    return [p for p in [home / "pcdeck.db", home / "pcdeck.db-wal", home / "pcdeck.db-shm"] if p.exists()] + sorted(home.glob("pcdeck.db.*"))


def child_waiting_for(stop_file):
    """stop_file 이 생기면 스스로 끝나는 자식(세션 파일의 살아 있는 pid 용 - 강제 종료 없이 끝낸다). 상한 15분."""
    code = ("import os,sys,time\np=sys.argv[1]\nt=time.time()\n"
            "while not os.path.exists(p) and time.time()-t<900:\n    time.sleep(0.2)\n")
    return subprocess.Popen([sys.executable, "-I", "-c", code, str(stop_file)],
                            stdin=subprocess.DEVNULL, stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL)


def write_session_file(sessions, pid, sid, status, cwd, updated_ms, extra=None):
    body = {"pid": pid, "sessionId": sid, "cwd": cwd, "status": status, "statusUpdatedAt": updated_ms, "name": "fake"}
    body.update(extra or {})
    p = pathlib.Path(sessions) / ("%d.json" % pid)
    tmp = pathlib.Path(sessions) / ("%d.json.tmp-write" % pid)
    tmp.write_text(json.dumps(body, ensure_ascii=False), encoding="utf-8")
    os.replace(tmp, p)
    return p
