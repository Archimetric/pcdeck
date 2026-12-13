"""R6 S5 설치기 실측 — 시험 기능(`test-root`) 설치기로 시험 위치에서 설치·실행·다시 설치·업데이트·다운그레이드·제거 왕복 (SPEC-R6 §9 S5 행).

  python -I -X utf8 tests/r6/s5_setup.py [--max-wait 1800] [--skip-build] [--shot <png 경로>]

순서:
  0. 실제 사용자 위치 상태 기록(설치 폴더 `%LOCALAPPDATA%\\Programs\\pcdeck` 목록·HKCU 제거 항목 값·Run 값·시작 메뉴 바로 가기·
     `%LOCALAPPDATA%\\pcdeck` 의 맨 위 이름들). 끝에 같음을 단언한다(이 시험은 그 위치를 한 번도 쓰지 않는다 — 시험 위치만 준다).
  1. 빌드: `cargo build -j 2 -p pcdeck -p pcdeck-hook`(담을 앱) → `cargo build -j 2 -p pcdeck-setup --features test-root`
     (담을 파일 경로·해시를 환경 변수로). 설치기를 시험 폴더 안 공백이 든 "내려받은" 폴더로 복사.
  2. 인자 거부(창 없음): 모르는 인자·`/uninstall` 과 다른 인자·`/uninstall-continue <폴더>` → 3, 시험 위치 밖 `/test-root` → 3.
  버전: 작업 공간 버전 `CUR` = 루트 `Cargo.toml` 의 `[workspace.package] version`(못 읽으면 준비 실패, 종료 코드 2). `HIGHER` = minor + 1(`x.(y+1).0`),
     `HIGHER2` = minor + 2, `LOWER` = `0.0.9`. 설치기는 빌드된 버전(`CUR`)으로 처음 설치하고, 업데이트 시험은 `/test-version` 으로 설치기 버전을 올려 준다.
  3. (유휴 ≥ 60초 확인 뒤 — 창이 뜬다) 처음 설치(버전 `CUR`) + [pcdeck 시작] → 설치 폴더 파일 여덟(실행 파일 셋·목록·문서 셋·`LICENSE.txt`)·
     목록 해시·제거 항목 값·Run 값·바로 가기, 앱 실행. SP-4: 실행 중 `pcdeck.exe` 이름 바꾸기 실측(바꿨다가 되돌림).
  4. 같은 버전 다시 설치(실행 중 앱 → WM_CLOSE 정상 종료 확인) + [pcdeck 시작].
  5. 높은 버전 `/update HIGHER`(`CUR` → `HIGHER`, 실행 중 앱 → WM_CLOSE 정상 종료: 앱 기록 `wm-close → quit`·종료 코드 0) → 새 pcdeck 시작 확인.
  6. 낮은 버전(`LOWER`) 설치 → 4, `/update` 버전 불일치(`HIGHER2`) → 3, 아무것도 안 바뀜.
  7. 제거 거부 둘: 훅 정리 실패(깨진 Claude 설정) → 2·아무것도 안 지움 / 목록 `name` 에 `..\\x`·절대 경로·ADS → 2·아무것도 안 지움.
  8. 제거(실행 중 앱 닫기 포함): 목록 밖 파일·해시 다른 파일 남음, 데이터 폴더 그대로, 훅 원복(우리 항목만 빠짐), 시험 키의 제거 항목·Run 값 비움, 바로 가기 없음.
  9. 두 번째 왕복: 자동 시작 끔 + Run 값을 남의 경로로 → 제거 뒤에도 그대로.
 10. 카나리 DLL(rustc 로 만든 cdylib — 적재되면 표식 파일): ① 직접 적재하면 표식 생김(카나리 동작 확인) ② 링크 플래그 없는 실행 파일 옆 →
     잡힘(음성 대조) ③ 설치기 가져오기 표 DLL 이름 + 흔한 동적 DLL 이름으로 설치기 옆·`.local` 폴더에 두고 시험 설치 → 적재 0
     ④ (있으면) release 설치기 옆에 두고 `/bogus`(종료 코드 3) → 적재 0.
 11. 매니페스트 asInvoker·DependentLoadFlags 0x800(시험 설치기 + release 설치기), release 설치기에 `test-root`·`/test-reg` 0,
     시험 설치기에는 있음(음성 대조).
 12. 실제 사용자 위치 상태 = 0 의 기록.

종료 코드: 0 = 전부 통과 · 1 = 실패 있음 · 2 = 준비 실패 · 3 = 사용자가 PC 를 쓰는 중이라 창 시험 미실행.
안전: 시험 폴더 `%TEMP%\\pcdeck-r6-s5 <시각>`(공백 포함)·시험 HKCU `Software\\pcdeck-test-s5-<시각>` 만 쓰고 끝나면 정리(성공·실패 무관).
강제 종료 없음 — 시험이 띄운 앱은 정상 종료(설치기의 WM_CLOSE 또는 quit 명령)만. 실제 `~/.claude` 무접촉(가짜 Claude 홈).
"""
import argparse
import ctypes
import ctypes.wintypes as wt
import datetime
import hashlib
import json
import os
import pathlib
import re
import shutil
import subprocess
import sys
import time
import winreg

REPO = pathlib.Path(__file__).resolve().parents[2]
if str(REPO) not in sys.path:
    sys.path.insert(0, str(REPO))
sys.path.insert(0, str(REPO / "tools"))
import build_release  # noqa: E402
from tests.r1 import winlib  # noqa: E402
from tests.r2 import hygiene  # noqa: E402

winlib.setup_utf8()

TEMP = pathlib.Path(os.environ.get("TEMP", ".")).resolve()
STAMP = datetime.datetime.now().strftime("%Y%m%d-%H%M%S")
ROOT = TEMP / f"pcdeck-r6-s5 {STAMP}"
REG = f"Software\\pcdeck-test-s5-{STAMP.replace('-', '')}"
INSTALL = ROOT / "Programs" / "pcdeck"
START_MENU = ROOT / "StartMenu" / "Programs"
DATA = ROOT / "data"
CLAUDE = ROOT / "claude"
LOGS = ROOT / "logs"
DL = ROOT / "내려받은 파일"
CANARY = ROOT / "canary dir"
INSTALL_FILES = {"pcdeck.exe", "pcdeck-hook.exe", "pcdeck-setup.exe", "install-manifest.json", "DISCLAIMER.txt", "PRIVACY.txt", "TERMS.txt",
                 "LICENSE.txt"}  # R13 T-B5: 문서 셋 추가 · R-044: 라이선스 원문 추가
TEST_ARGS = ["/test-root", str(ROOT), "/test-reg", REG]
# 버전 상수 — main() 이 루트 Cargo.toml 에서 읽어 채운다(workspace_versions). 설치기 버전을 하드코딩하지 않는다.
CUR = HIGHER = HIGHER2 = None
LOWER = "0.0.9"


def workspace_versions():
    """루트 `Cargo.toml` 의 `[workspace.package]` 표 안 `version = "x.y.z"` 한 줄 → (CUR, HIGHER, HIGHER2). 못 읽으면 ValueError."""
    try:
        text = (REPO / "Cargo.toml").read_text(encoding="utf-8")
    except OSError as e:
        raise ValueError(f"루트 Cargo.toml 을 읽지 못함: {e.__class__.__name__}")
    m = re.search(r'^\[workspace\.package\][^\[]*?^version\s*=\s*"(\d+)\.(\d+)\.(\d+)"\s*$', text, re.M | re.S)
    if not m:
        raise ValueError("루트 Cargo.toml 의 [workspace.package] version 줄을 찾지 못함")
    x, y, z = (int(g) for g in m.groups())
    if (x, y, z) <= (0, 0, 9):
        raise ValueError(f"작업 공간 버전 {x}.{y}.{z} 가 낮은 버전 시험값 {LOWER} 이하")
    return f"{x}.{y}.{z}", f"{x}.{y + 1}.0", f"{x}.{y + 2}.0"
RESULTS = []

kernel32 = ctypes.WinDLL("kernel32", use_last_error=True)
user32 = ctypes.WinDLL("user32", use_last_error=True)
kernel32.OpenProcess.restype = ctypes.c_void_p
kernel32.OpenProcess.argtypes = [wt.DWORD, wt.BOOL, wt.DWORD]
kernel32.WaitForSingleObject.argtypes = [ctypes.c_void_p, wt.DWORD]
kernel32.GetExitCodeProcess.argtypes = [ctypes.c_void_p, ctypes.POINTER(wt.DWORD)]
kernel32.CloseHandle.argtypes = [ctypes.c_void_p]
kernel32.OpenMutexW.restype = ctypes.c_void_p
kernel32.OpenMutexW.argtypes = [wt.DWORD, wt.BOOL, wt.LPCWSTR]
kernel32.LoadLibraryW.restype = ctypes.c_void_p
kernel32.LoadLibraryW.argtypes = [wt.LPCWSTR]
kernel32.FreeLibrary.argtypes = [ctypes.c_void_p]
kernel32.SetErrorMode.argtypes = [wt.UINT]
user32.FindWindowW.restype = ctypes.c_void_p
user32.FindWindowW.argtypes = [wt.LPCWSTR, wt.LPCWSTR]
user32.GetWindowThreadProcessId.argtypes = [ctypes.c_void_p, ctypes.POINTER(wt.DWORD)]
user32.PostMessageW.argtypes = [ctypes.c_void_p, wt.UINT, wt.WPARAM, wt.LPARAM]


def check(name, ok, detail=""):
    RESULTS.append({"name": name, "ok": bool(ok), "detail": str(detail)[:400]})
    print(f"  [{'통과' if ok else '실패'}] {name}" + (f" — {detail}" if detail and not ok else ""), flush=True)
    return bool(ok)


def note(text):
    RESULTS.append({"name": "note", "ok": True, "detail": text})
    print(f"  · {text}", flush=True)


def sha(p):
    return hashlib.sha256(pathlib.Path(p).read_bytes()).hexdigest()


# ------------------------------------------------------------------ 실제 사용자 위치(읽기만)

def known_folder(guid):
    class GUID(ctypes.Structure):
        _fields_ = [("a", wt.DWORD), ("b", wt.WORD), ("c", wt.WORD), ("d", ctypes.c_ubyte * 8)]
    g = GUID()
    ctypes.oledll.ole32.CLSIDFromString(guid, ctypes.byref(g))
    p = ctypes.c_wchar_p()
    ctypes.windll.shell32.SHGetKnownFolderPath(ctypes.byref(g), 0x00004000, None, ctypes.byref(p))  # KF_FLAG_DONT_VERIFY
    out = p.value
    ctypes.windll.ole32.CoTaskMemFree(p)
    return pathlib.Path(out)


def reg_values(sub):
    try:
        with winreg.OpenKey(winreg.HKEY_CURRENT_USER, sub) as k:
            out, i = {}, 0
            while True:
                try:
                    n, v, t = winreg.EnumValue(k, i)
                except OSError:
                    return out
                out[n] = (v, t)
                i += 1
    except FileNotFoundError:
        return None


def reg_value(sub, name):
    v = reg_values(sub)
    return None if v is None else v.get(name, (None, None))[0]


def tree_state(p, deep=True):
    p = pathlib.Path(p)
    if not p.exists():
        return None
    if not deep:
        return sorted(x.name for x in p.iterdir())
    out = []
    for x in sorted(p.rglob("*")):
        st = x.stat()
        out.append((str(x.relative_to(p)), st.st_size, int(st.st_mtime)))
    return out


def real_state():
    programs = known_folder("{5CD7AEE2-2219-4A67-B85D-6C9CE15660CB}")  # FOLDERID_UserProgramFiles
    start = known_folder("{A77F5D77-2E2B-44C3-A6A2-ABA601054A51}")  # FOLDERID_Programs
    local = known_folder("{F1B32785-6FBA-4FCF-9D55-7B8E7F157091}")  # FOLDERID_LocalAppData
    lnk = start / "pcdeck.lnk"
    return {
        "install_dir": tree_state(programs / "pcdeck"),
        "uninstall": reg_values(r"Software\Microsoft\Windows\CurrentVersion\Uninstall\pcdeck"),
        "run_value": reg_value(r"Software\Microsoft\Windows\CurrentVersion\Run", "pcdeck"),
        "start_menu_lnk": (lnk.stat().st_size, int(lnk.stat().st_mtime)) if lnk.exists() else None,
        # 실제 pcdeck 이 도는 중이면 DB 파일 내용·시각은 계속 바뀐다 — 맨 위 이름 목록만 본다(한계: S5-RESULT)
        "data_dir_top": tree_state(local / "pcdeck", deep=False),
    }


# ------------------------------------------------------------------ 실행 도우미 (강제 종료 없음)

EnumWindowsProc = ctypes.WINFUNCTYPE(wt.BOOL, ctypes.c_void_p, ctypes.c_void_p)


def close_setup_windows_of(pid):
    """그 프로세스의 설치기 창에 WM_CLOSE(제목 표시줄 [X] 와 같음 — 강제 종료 아님)."""
    sent = []

    def cb(hwnd, _l):
        buf = ctypes.create_unicode_buffer(64)
        user32.GetClassNameW(ctypes.c_void_p(hwnd), buf, 64)
        owner = wt.DWORD()
        user32.GetWindowThreadProcessId(hwnd, ctypes.byref(owner))
        if buf.value == "pcdeck-setup" and owner.value == pid:
            user32.PostMessageW(hwnd, 0x0010, 0, 0)
            sent.append(hwnd)
        return True

    user32.EnumWindows(EnumWindowsProc(cb), 0)
    return len(sent)


def run_setup(exe, args, timeout=120, env=None):
    """설치기를 띄워 끝나기를 기다린다. 시간을 넘기면 그 창에 닫기 요청(WM_CLOSE)만 보내고 15초 더 기다린 뒤 None."""
    p = subprocess.Popen([str(exe), *args], env=env, cwd=str(ROOT), stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL)
    try:
        return p.wait(timeout=timeout)
    except subprocess.TimeoutExpired:
        n = close_setup_windows_of(p.pid)
        print(f"  [경고] 설치기가 {timeout}초 안에 끝나지 않음 — 창 {n}개에 닫기 요청", flush=True)
        try:
            p.wait(timeout=15)
        except subprocess.TimeoutExpired:
            print(f"  [경고] 닫기 요청 뒤에도 안 끝남(pid {p.pid}) — 끝내지 않고 둔다(사람이 확인)", flush=True)
        return None


def newest_log_text():
    logs = setup_logs()
    return logs[-1].read_text(encoding="utf-8", errors="replace") if logs else ""


def fnv1a(s):
    h = 0xcbf29ce484222325
    for b in s.encode("utf-8"):
        h ^= b
        h = (h * 0x100000001b3) & 0xFFFFFFFFFFFFFFFF
    return h


def app_key():
    return "test-%016x" % fnv1a(str(DATA).rstrip("\\/").lower())


def app_mutex_exists():
    h = kernel32.OpenMutexW(0x00100000, False, "Local\\pcdeck-" + app_key())
    if h:
        kernel32.CloseHandle(h)
        return True
    return False


def app_window():
    return user32.FindWindowW("pcdeck-main", "pcdeck-main-" + app_key())


def wait_app(timeout=30):
    t0 = time.monotonic()
    while time.monotonic() - t0 < timeout:
        h = app_window()
        if h and app_mutex_exists():
            pid = wt.DWORD()
            user32.GetWindowThreadProcessId(h, ctypes.byref(pid))
            return pid.value
        time.sleep(0.3)
    return None


class ProcWatch:
    """다른 프로세스(설치기가 띄운 앱)의 끝을 지켜본다 — SYNCHRONIZE|QUERY_LIMITED 만(끝낼 권한 없음)."""

    def __init__(self, pid):
        self.h = kernel32.OpenProcess(0x00100000 | 0x1000, False, pid)

    def exit_code(self, timeout_s):
        if not self.h:
            return None
        if kernel32.WaitForSingleObject(self.h, int(timeout_s * 1000)) != 0:
            return None
        code = wt.DWORD()
        kernel32.GetExitCodeProcess(self.h, ctypes.byref(code))
        return code.value

    def close(self):
        if self.h:
            kernel32.CloseHandle(self.h)
            self.h = None


def start_app():
    """설치된 pcdeck 을 시험 모드로 시작(설치기가 띄우는 것과 같은 인자·PCDECK_HOME)."""
    env = dict(os.environ, PCDECK_HOME=str(DATA))
    env.pop("PCDECK_TEST_MODE", None)
    subprocess.Popen([str(INSTALL / "pcdeck.exe"), "--test-mode", "--no-hotkeys"], env=env, cwd=str(ROOT),
                     stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL)
    return wait_app()


def quit_app(timeout=30):
    """시험 앱 정상 종료(quit 명령 — 강제 종료 없음)."""
    if not app_mutex_exists():
        return True
    (DATA / "control").mkdir(parents=True, exist_ok=True)
    (DATA / "control" / "quit.txt").write_text("quit", encoding="utf-8")
    t0 = time.monotonic()
    while time.monotonic() - t0 < timeout:
        if not app_mutex_exists():
            return True
        time.sleep(0.3)
    return False


def events_text():
    p = DATA / "events.log"
    return p.read_text(encoding="utf-8", errors="replace") if p.exists() else ""


def setup_logs():
    if not LOGS.exists():
        return []
    return sorted(LOGS.glob("pcdeck-setup-*.log"), key=lambda p: p.stat().st_mtime)


def wait_continue_log(before, timeout=90):
    """제거 임시 사본의 기록(명령 UninstallContinue + exit=)이 생길 때까지."""
    t0 = time.monotonic()
    while time.monotonic() - t0 < timeout:
        for p in setup_logs():
            if p in before:
                continue
            t = p.read_text(encoding="utf-8", errors="replace")
            if "UninstallContinue" in t and "\nexit=" in t:
                return t
        time.sleep(0.5)
    return None


def lnk_target(lnk):
    ps = f"(New-Object -ComObject WScript.Shell).CreateShortcut('{str(lnk)}').TargetPath"
    out = subprocess.run(["powershell", "-NoProfile", "-NonInteractive", "-Command", ps], capture_output=True, timeout=60)
    return out.stdout.decode("utf-8", "replace").strip() if out.returncode == 0 else None


def manifest():
    return json.loads((INSTALL / "install-manifest.json").read_text(encoding="utf-8"))


def write_claude_settings(hook_exe):
    """가짜 Claude 홈에 사용자 항목 1 + pcdeck 항목(시험 모드 모양) 2."""
    CLAUDE.mkdir(parents=True, exist_ok=True)
    doc = {
        "theme": "dark",
        "hooks": {
            "Stop": [
                {"hooks": [{"type": "command", "command": "echo mine"}]},
                {"hooks": [{"type": "command", "command": str(hook_exe), "args": ["--test-mode", "--event", "Stop"], "timeout": 5}]},
            ],
            "SessionStart": [
                {"hooks": [{"type": "command", "command": str(hook_exe), "args": ["--test-mode", "--event", "SessionStart"], "timeout": 5}]},
            ],
        },
    }
    (CLAUDE / "settings.json").write_text(json.dumps(doc, indent=2), encoding="utf-8")


def claude_hooks():
    return json.loads((CLAUDE / "settings.json").read_text(encoding="utf-8")).get("hooks", {})


def install_snapshot():
    return {n: sha(INSTALL / n) for n in sorted(os.listdir(INSTALL))} if INSTALL.exists() else None


# ------------------------------------------------------------------ 빌드

def build(skip):
    env = dict(os.environ)
    env.pop("CARGO_TARGET_DIR", None)
    if not skip:
        r = subprocess.run(["cargo", "build", "-j", "2", "-p", "pcdeck", "-p", "pcdeck-hook"], cwd=str(REPO), env=env)
        if r.returncode != 0:
            return None
    app = REPO / "target" / "debug" / "pcdeck.exe"
    hook = REPO / "target" / "debug" / "pcdeck-hook.exe"
    env.update({
        "PCDECK_SETUP_APP_EXE": str(app), "PCDECK_SETUP_APP_SHA256": sha(app),
        "PCDECK_SETUP_HOOK_EXE": str(hook), "PCDECK_SETUP_HOOK_SHA256": sha(hook),
    })
    r = subprocess.run(["cargo", "build", "-j", "2", "-p", "pcdeck-setup", "--features", "test-root"], cwd=str(REPO), env=env)
    if r.returncode != 0:
        return None
    DL.mkdir(parents=True, exist_ok=True)
    dst = DL / "pcdeck-setup.exe"
    shutil.copyfile(REPO / "target" / "debug" / "pcdeck-setup.exe", dst)
    data = dst.read_bytes()
    # 다른 작업자의 일반 빌드가 사이에 덮어쓴 경우(담긴 파일 없는 설치기)를 잡는다
    if app.read_bytes() not in data or hook.read_bytes() not in data:
        print("[오류] 복사한 설치기에 앱 파일이 담겨 있지 않음 — 다시 실행", flush=True)
        return None
    return dst, app, hook


# ------------------------------------------------------------------ 카나리 DLL

CANARY_RS = r'''
use std::ffi::c_void;
#[link(name = "kernel32")]
extern "system" {
    fn GetModuleFileNameW(h: *mut c_void, buf: *mut u16, n: u32) -> u32;
    fn CreateFileW(p: *const u16, a: u32, s: u32, sa: *mut c_void, d: u32, f: u32, t: *mut c_void) -> *mut c_void;
    fn CloseHandle(h: *mut c_void) -> i32;
}
#[no_mangle]
pub extern "system" fn DllMain(hinst: *mut c_void, reason: u32, _r: *mut c_void) -> i32 {
    if reason == 1 {
        unsafe {
            let mut buf = [0u16; 1024];
            let n = GetModuleFileNameW(hinst, buf.as_mut_ptr(), 1024) as usize;
            let mut path: Vec<u16> = buf[..n].to_vec();
            path.extend(".loaded".encode_utf16());
            path.push(0);
            let h = CreateFileW(path.as_ptr(), 0x4000_0000, 0, std::ptr::null_mut(), 2, 0x80, std::ptr::null_mut());
            if h as isize != -1 { CloseHandle(h); }
        }
    }
    1
}
'''
# 흔히 동적으로 적재되는 이름(COM 바로 가기·GDI·입력기 등) — 가져오기 표 이름과 함께 카나리로 둔다
DYNAMIC_NAMES = ["windows.storage.dll", "propsys.dll", "profapi.dll", "uxtheme.dll", "dwmapi.dll", "msctf.dll", "textshaping.dll",
                 "kernel.appcore.dll", "cryptbase.dll", "sspicli.dll", "version.dll", "winmm.dll", "userenv.dll", "wldp.dll",
                 "dwrite.dll", "coremessaging.dll", "textinputframework.dll", "shcore.dll", "ntmarta.dll", "imm32.dll"]


def known_dlls():
    out = set()
    try:
        with winreg.OpenKey(winreg.HKEY_LOCAL_MACHINE, r"SYSTEM\CurrentControlSet\Control\Session Manager\KnownDLLs") as k:
            i = 0
            while True:
                try:
                    _n, v, _t = winreg.EnumValue(k, i)
                except OSError:
                    break
                if isinstance(v, str):
                    out.add(v.lower())
                i += 1
    except OSError:
        pass
    return out


def build_canary():
    CANARY.mkdir(parents=True, exist_ok=True)
    src = CANARY / "canary.rs"
    src.write_text(CANARY_RS, encoding="utf-8")
    out = CANARY / "canary.bin"
    r = subprocess.run(["rustc", "--crate-type", "cdylib", "--edition", "2021", "-C", "opt-level=1", "-o", str(out), str(src)],
                       capture_output=True, cwd=str(CANARY))
    if r.returncode != 0 or not out.exists():
        print(r.stderr.decode("utf-8", "replace")[-1500:], flush=True)
        return None
    return out


def place_canaries(folder, names, canary):
    folder.mkdir(parents=True, exist_ok=True)
    for n in names:
        shutil.copyfile(canary, folder / n)


def markers_in(*folders):
    hits = []
    for f in folders:
        if f.exists():
            hits += [p.name for p in f.glob("*.loaded")]
    return hits


# ------------------------------------------------------------------ 본 시험

def main():
    ap = argparse.ArgumentParser()
    ap.add_argument("--max-wait", type=int, default=1800)
    ap.add_argument("--skip-build", action="store_true", help="pcdeck·pcdeck-hook debug 빌드를 건너뜀(설치기는 늘 빌드)")
    ap.add_argument("--shot", help="설치 확인 화면을 이 PNG 경로에 남김(화면에 시험 경로가 보인다 — 저장소 밖 경로만)")
    a = ap.parse_args()
    global CUR, HIGHER, HIGHER2
    try:
        CUR, HIGHER, HIGHER2 = workspace_versions()
    except ValueError as e:
        print(f"준비 실패 — {e}", flush=True)
        return 2
    print(f"버전: 현재 {CUR} · 높은 {HIGHER} · 더 높은 {HIGHER2} · 낮은 {LOWER}", flush=True)
    hygiene.require_free_disk(what="R6 S5 설치기 시험")
    kernel32.SetErrorMode(0x0001 | 0x0002 | 0x8000)  # 자식(카나리 음성 대조)의 적재 오류 대화 상자 끔 — 상속됨

    before = real_state()
    print(f"실제 위치 기록: 설치 폴더 {'있음' if before['install_dir'] is not None else '없음'} · 제거 항목 "
          f"{'있음' if before['uninstall'] is not None else '없음'} · Run 값 {'있음' if before['run_value'] is not None else '없음'} · "
          f"바로 가기 {'있음' if before['start_menu_lnk'] else '없음'}", flush=True)

    hygiene.own(ROOT, alive=app_mutex_exists)
    ROOT.mkdir(parents=True)
    code = 2
    try:
        code = body(a)
    finally:
        if app_mutex_exists():
            ok = quit_app()
            print(f"정리: 시험 앱 정상 종료 요청 → {'끝남' if ok else '안 끝남(지우지 않음)'}", flush=True)
        delete_test_key()
        after = real_state()
        check("실제 사용자 위치 상태 = 시작 때 기록(설치 폴더·제거 항목·Run 값·시작 메뉴 바로 가기·데이터 폴더 맨 위 이름)", after == before,
              json.dumps({k: (before[k] == after[k]) for k in before}, ensure_ascii=False))
        check("시험 HKCU 하위 키 정리됨", reg_values(REG) is None)
        hygiene.release(ROOT)
        bad = [r for r in RESULTS if not r["ok"]]
        print(f"\n결과: 확인 {len([r for r in RESULTS if r['name'] != 'note'])}개 · 실패 {len(bad)}개", flush=True)
        if code == 0 and bad:
            code = 1
    return code


def delete_test_key():
    def rm(sub):
        try:
            with winreg.OpenKey(winreg.HKEY_CURRENT_USER, sub) as k:
                subs = []
                i = 0
                while True:
                    try:
                        subs.append(winreg.EnumKey(k, i))
                    except OSError:
                        break
                    i += 1
            for s in subs:
                rm(sub + "\\" + s)
            winreg.DeleteKey(winreg.HKEY_CURRENT_USER, sub)
        except FileNotFoundError:
            pass
    assert REG.startswith("Software\\pcdeck-test-s5-")
    rm(REG)


def body(a):
    print("[1] 빌드", flush=True)
    built = build(a.skip_build)
    if not built:
        return 2
    setup, app_src, hook_src = built
    check("설치기를 공백·한글이 든 시험 폴더로 복사, 앱·훅 바이트를 담음", True)

    print("[2] 인자 거부(창 없음)", flush=True)
    for args, want in [(["/bogus"], 3), (["/uninstall", "/update", CUR], 3), (["/uninstall-continue", str(ROOT)], 3),
                       (["/update"], 3), (["/test-root", str(TEMP / "elsewhere"), "/test-reg", REG], 3),
                       (["/test-root", str(ROOT), "/test-reg", r"Software\Microsoft\Windows\CurrentVersion"], 3)]:
        rc = run_setup(setup, args, timeout=30)
        shown = [x if not x.startswith(str(TEMP)) else "<시험 경로>" for x in args]
        check(f"인자 {shown} → 종료 코드 {want}", rc == want, f"rc={rc}")
    check("인자 거부 동안 설치 폴더·시험 키 0", not INSTALL.exists() and reg_values(REG) is None)

    ok, waited, idle = winlib.wait_user_idle(60, a.max_wait)
    if not ok:
        print(f"사용자가 PC 를 쓰는 중(유휴 {idle:.0f}초) — 창 시험 미실행", flush=True)
        return 3
    note(f"창 시험 시작: 사용자 유휴 {idle:.0f}초(기다림 {waited:.0f}초)")

    if a.shot:
        shot_install_screen(setup, pathlib.Path(a.shot))

    print("[3] 처음 설치 + [pcdeck 시작]", flush=True)
    rc = run_setup(setup, TEST_ARGS + ["/test-auto-start"])
    check("처음 설치 → 종료 코드 0", rc == 0, f"rc={rc}")
    names = set(os.listdir(INSTALL)) if INSTALL.exists() else set()
    check("설치 폴더 = 파일 여덟만(실행 파일 셋·목록·문서 셋·LICENSE.txt)", names == INSTALL_FILES, sorted(names))
    m = manifest()
    check(f"목록: format 1·version {CUR}·파일 일곱(실행 파일 셋·문서 셋·LICENSE.txt)·pending_old 0", m["format"] == 1 and m["version"] == CUR
          and sorted(f["name"] for f in m["files"]) == ["DISCLAIMER.txt", "LICENSE.txt", "PRIVACY.txt", "TERMS.txt", "pcdeck-hook.exe", "pcdeck-setup.exe", "pcdeck.exe"]
          and m["pending_old"] == [], m)
    lic_path = INSTALL / "LICENSE.txt"
    lic = lic_path.read_bytes() if lic_path.is_file() else b""  # 없으면 빈 바이트 — 아래 check 가 실패를 기록하고 하네스는 계속 돈다
    check("LICENSE.txt = BOM 으로 시작·GPL-3.0 원문(GNU GENERAL PUBLIC LICENSE · Version 3)·홑 LF 0",
          lic.startswith(b"\xef\xbb\xbf") and b"GNU GENERAL PUBLIC LICENSE" in lic and b"Version 3" in lic and lic.replace(b"\r\n", b"").count(b"\n") == 0, len(lic))
    check("목록 해시·크기 = 설치된 파일", all(sha(INSTALL / f["name"]) == f["sha256"] and (INSTALL / f["name"]).stat().st_size == f["size"]
                                         for f in m["files"]))
    check("설치된 앱·훅 = 빌드한 파일(담긴 바이트 그대로)", sha(INSTALL / "pcdeck.exe") == sha(app_src) and sha(INSTALL / "pcdeck-hook.exe") == sha(hook_src))
    check("설치된 설치기 사본 = 실행한 설치기", sha(INSTALL / "pcdeck-setup.exe") == sha(setup))
    u = reg_values(REG + r"\Uninstall\pcdeck") or {}
    today = datetime.date.today().strftime("%Y%m%d")
    expect = {
        "DisplayName": "pcdeck", "DisplayVersion": CUR, "DisplayIcon": f"{INSTALL}\\pcdeck.exe,0", "InstallLocation": str(INSTALL),
        "UninstallString": f"\"{INSTALL}\\pcdeck-setup.exe\" /uninstall", "NoModify": 1, "NoRepair": 1, "InstallDate": today,
    }
    check("제거 항목 값(SPEC §1 표 — 따옴표·공백 경로)", all(u.get(k, (None,))[0] == v for k, v in expect.items()),
          {k: u.get(k, (None,))[0] for k in expect})
    est = u.get("EstimatedSize", (0, 0))
    total = sum((INSTALL / f["name"]).stat().st_size for f in m["files"])  # 설치기는 목록에 오른 파일 전부(문서·LICENSE.txt 포함)의 크기를 더한다
    check("EstimatedSize = DWORD KiB(올림)", est[1] == winreg.REG_DWORD and est[0] == (total + 1023) // 1024, est)
    check("Publisher 없음(이름 미정 — R8)", "Publisher" not in u)
    check("Run 값 = \"<폴더>\\pcdeck.exe\"(체크 상자 기본 켬)", reg_value(REG + r"\Run", "pcdeck") == f"\"{INSTALL}\\pcdeck.exe\"")
    lnk = START_MENU / "pcdeck.lnk"
    check("시작 메뉴 바로 가기 → 설치된 pcdeck.exe", lnk.exists() and (lnk_target(lnk) or "").lower() == str(INSTALL / "pcdeck.exe").lower())
    pid = wait_app()
    check("[pcdeck 시작] → 설치된 pcdeck 이 시험 모드로 실행(공백 경로·절대 경로 시작)", pid is not None)
    sp4(pid)

    print("[4] 같은 버전 다시 설치(실행 중 앱 닫기)", flush=True)
    watch = ProcWatch(pid) if pid else None
    ev_before = len(events_text())
    rc = run_setup(setup, TEST_ARGS + ["/test-auto-start"])
    check("다시 설치 → 종료 코드 0", rc == 0, f"rc={rc}")
    ec = watch.exit_code(20) if watch else None
    if watch:
        watch.close()
    check("실행 중이던 앱이 WM_CLOSE 로 정상 종료(종료 코드 0, 기록 `wm-close → quit`)", ec == 0 and "wm-close → quit" in events_text()[ev_before:],
          f"exit={ec}")
    check(f"다시 설치 뒤 목록 version {CUR}·파일 여덟", manifest()["version"] == CUR and set(os.listdir(INSTALL)) == INSTALL_FILES)
    pid = wait_app()
    check("[pcdeck 시작] → 다시 실행", pid is not None)

    print(f"[5] 높은 버전 /update {HIGHER}(실행 중 앱 WM_CLOSE)", flush=True)
    watch = ProcWatch(pid) if pid else None
    ev_before = len(events_text())
    reg_value_before = reg_value(REG + r"\Run", "pcdeck")
    rc = run_setup(setup, TEST_ARGS + ["/test-version", HIGHER, "/update", HIGHER, "/test-auto"])
    check("업데이트 → 종료 코드 0", rc == 0, f"rc={rc}")
    ec = watch.exit_code(20) if watch else None
    if watch:
        watch.close()
    ev = events_text()[ev_before:]
    check("업데이트: 실행 중 앱이 WM_CLOSE 로 정상 종료(종료 코드 0·`wm-close → quit`·`exit` 기록)", ec == 0 and "wm-close → quit" in ev and " exit" in ev,
          f"exit={ec}")
    check(f"업데이트 뒤 목록 {HIGHER}·제거 항목 DisplayVersion {HIGHER}", manifest()["version"] == HIGHER
          and reg_value(REG + r"\Uninstall\pcdeck", "DisplayVersion") == HIGHER)
    check("업데이트는 Run 값을 그대로 둔다", reg_value(REG + r"\Run", "pcdeck") == reg_value_before)
    check("업데이트 뒤 .pcdeck-old·.pcdeck-new 0", set(os.listdir(INSTALL)) == INSTALL_FILES, sorted(os.listdir(INSTALL)))
    pid = wait_app()
    check("업데이트가 새 pcdeck.exe 를 시작", pid is not None)

    print("[6] 낮은 버전·버전 불일치", flush=True)
    snap = install_snapshot()
    rc = run_setup(setup, TEST_ARGS + ["/test-version", LOWER, "/test-auto"])
    check("낮은 버전 설치 화면 → 종료 코드 4(다운그레이드 거부)", rc == 4, f"rc={rc}")
    rc = run_setup(setup, TEST_ARGS + ["/test-version", LOWER, "/update", LOWER, "/test-auto"])
    check("낮은 버전 /update → 종료 코드 4", rc == 4, f"rc={rc}")
    rc = run_setup(setup, TEST_ARGS + ["/test-version", HIGHER, "/update", HIGHER2, "/test-auto"])
    check("/update 버전 ≠ 설치기 버전 → 종료 코드 3", rc == 3, f"rc={rc}")
    check("거부 동안 설치 폴더·목록·제거 항목 그대로·앱 계속 실행", install_snapshot() == snap and manifest()["version"] == HIGHER
          and reg_value(REG + r"\Uninstall\pcdeck", "DisplayVersion") == HIGHER and app_mutex_exists())

    print("[7] 제거 거부 둘", flush=True)
    installed_setup = INSTALL / "pcdeck-setup.exe"
    hook_exe = INSTALL / "pcdeck-hook.exe"
    CLAUDE.mkdir(parents=True, exist_ok=True)
    (CLAUDE / "settings.json").write_text("{ broken", encoding="utf-8")
    snap = install_snapshot()
    logs_before = setup_logs()
    rc = run_setup(installed_setup, TEST_ARGS + ["/uninstall", "/test-auto"])
    log7 = newest_log_text()
    check("훅 정리 실패(깨진 Claude 설정) → 제거 멈춤, 종료 코드 2(기록: 앱 정리 종료 코드 2 → `stopped cleanup`)",
          rc == 2 and "uninstall cleanup exit=Some(2)" in log7 and "uninstall stopped cleanup" in log7, f"rc={rc} log={log7[-300:]!r}")
    check("훅 정리 실패: 아무것도 안 지움(설치 폴더·제거 항목·Run·바로 가기 그대로)", install_snapshot() == snap
          and reg_value(REG + r"\Uninstall\pcdeck", "DisplayName") == "pcdeck" and reg_value(REG + r"\Run", "pcdeck") is not None
          and (START_MENU / "pcdeck.lnk").exists())
    check("훅 정리 실패: 임시 사본을 띄우지 않음", wait_continue_log(logs_before, timeout=3) is None)
    check("훅 정리 실패: 실행 중이던 앱은 ② 에서 닫힘(명세 순서 ② → ③)", not app_mutex_exists())
    write_claude_settings(hook_exe)
    check("앱 다시 시작(시험 모드)", start_app() is not None)
    orig_manifest = (INSTALL / "install-manifest.json").read_bytes()
    for bad in ["..\\victim.txt", str(ROOT / "victim.txt"), "pcdeck.exe:ads"]:
        (ROOT / "victim.txt").write_text("victim", encoding="utf-8")
        mm = json.loads(orig_manifest)
        mm["files"].append({"name": bad, "sha256": sha(ROOT / "victim.txt"), "size": 6})
        (INSTALL / "install-manifest.json").write_text(json.dumps(mm), encoding="utf-8")
        snap = install_snapshot()
        pid_before = wait_app(5)
        rc = run_setup(installed_setup, TEST_ARGS + ["/uninstall", "/test-auto"])
        shown = "절대 경로" if bad.startswith(str(ROOT)) else bad
        logb = newest_log_text()
        check(f"목록 name {shown!r} → 제거 거부(종료 코드 2, 기록 `manifest bad_name`)·아무것도 안 지움·앱 안 닫음",
              rc == 2 and "uninstall stopped manifest bad_name" in logb and install_snapshot() == snap
              and (ROOT / "victim.txt").exists() and reg_value(REG + r"\Uninstall\pcdeck", "DisplayName") == "pcdeck"
              and pid_before is not None and wait_app(5) == pid_before, f"rc={rc} log={logb[-200:]!r}")
    (INSTALL / "install-manifest.json").write_bytes(orig_manifest)

    print("[8] 제거(실행 중 앱 닫기 포함)", flush=True)
    (INSTALL / "my notes.txt").write_text("사용자 파일", encoding="utf-8")
    with open(hook_exe, "ab") as f:
        f.write(b"tampered after install")
    data_before = sorted(p.name for p in DATA.iterdir())
    pid = wait_app(5)
    watch = ProcWatch(pid) if pid else None
    logs_before = setup_logs()
    rc = run_setup(installed_setup, TEST_ARGS + ["/uninstall", "/test-auto"])
    check("제거(원본) → 종료 코드 0", rc == 0, f"rc={rc}")
    ec = watch.exit_code(20) if watch else None
    if watch:
        watch.close()
    check("제거: 실행 중 앱이 WM_CLOSE 로 정상 종료", ec == 0, f"exit={ec}")
    cont = wait_continue_log(logs_before)
    check("제거 임시 사본 끝(종료 코드 0)", cont is not None and "\nexit=0" in cont, (cont or "")[-300:])
    left = sorted(os.listdir(INSTALL)) if INSTALL.exists() else []
    check("목록 밖 파일·해시 다른 파일만 남음", left == ["my notes.txt", "pcdeck-hook.exe"], left)
    # 앱이 정상 종료하며 스스로 닫는 SQLite 임시 파일(-wal·-shm)은 빼고 본다 — 설치기·정리는 데이터 폴더의 어떤 이름도 지우지 않는다
    gone = sorted(set(data_before) - set(p.name for p in DATA.iterdir())) if DATA.is_dir() else ["<폴더 없음>"]
    check("데이터 폴더 그대로(있던 이름 모두 있음 — SQLite -wal·-shm 제외)", not [g for g in gone if not g.endswith(("-wal", "-shm"))], gone)
    hooks = claude_hooks()
    stop_cmds = [h["command"] for g in hooks.get("Stop", []) for h in g.get("hooks", [])]
    session_cmds = [h.get("command") for g in hooks.get("SessionStart", []) for h in g.get("hooks", [])]
    check("훅 원복: pcdeck 항목만 빠지고 사용자 항목 남음", stop_cmds == ["echo mine"] and session_cmds == [], hooks)
    check("훅 원복 뒤 다른 키 그대로", json.loads((CLAUDE / "settings.json").read_text(encoding="utf-8")).get("theme") == "dark")
    check("시험 키 제거 항목 비움", reg_values(REG + r"\Uninstall\pcdeck") is None)
    check("Run 값(우리 경로) 지움", reg_value(REG + r"\Run", "pcdeck") is None)
    check("시작 메뉴 바로 가기 지움", not (START_MENU / "pcdeck.lnk").exists())
    tmp_dir = ROOT / "tmp"
    check("임시 사본 폴더 = 시험 위치 tmp 의 새 폴더(pcdeck-uninstall-<임의>)",
          tmp_dir.is_dir() and any(p.name.startswith("pcdeck-uninstall-") for p in tmp_dir.iterdir()))
    check("제거 뒤 앱 실행 안 함", not app_mutex_exists())
    for p in setup_logs():
        t = p.read_text(encoding="utf-8", errors="replace")
        if str(ROOT).lower() in t.lower() or os.environ.get("USERNAME", "\0").lower() in t.lower():
            check("설치기 기록에 경로·사용자 이름 없음", False, p.name)
            break
    else:
        check("설치기 기록에 경로·사용자 이름 없음", True)

    print("[9] 두 번째 왕복: 자동 시작 끔 + 남의 Run 값", flush=True)
    (INSTALL / "my notes.txt").unlink()
    hook_exe.unlink()
    rc = run_setup(setup, TEST_ARGS + ["/test-auto", "/test-no-autostart"])
    check("다시 처음 설치(자동 시작 끔) → 0·Run 값 없음", rc == 0 and reg_value(REG + r"\Run", "pcdeck") is None, f"rc={rc}")
    foreign = "\"C:\\Other Place\\pcdeck.exe\""
    with winreg.CreateKey(winreg.HKEY_CURRENT_USER, REG + r"\Run") as k:
        winreg.SetValueEx(k, "pcdeck", 0, winreg.REG_SZ, foreign)
    logs_before = setup_logs()
    rc = run_setup(INSTALL / "pcdeck-setup.exe", TEST_ARGS + ["/uninstall", "/test-auto"])
    cont = wait_continue_log(logs_before)
    check("제거 → 0 + 임시 사본 0", rc == 0 and cont is not None and "\nexit=0" in cont, f"rc={rc}")
    check("남의 경로 Run 값은 그대로", reg_value(REG + r"\Run", "pcdeck") == foreign)
    check("설치 폴더 비면 폴더도 지움", not INSTALL.exists())

    print("[10] 카나리 DLL", flush=True)
    canary_tests(setup)

    print("[11] 매니페스트·로드 플래그·시험 표식", flush=True)
    pe_tests(setup)
    return 0


def sp4(pid):
    """SP-4: 실행 중 exe 이름 바꾸기 — 바꿨다가 바로 되돌린다(같은 폴더, 시험 위치)."""
    exe = INSTALL / "pcdeck.exe"
    tmp = INSTALL / ".sp4-probe.tmp"
    if not pid:
        note("SP-4 미실행(앱이 안 떴음)")
        return
    try:
        os.rename(exe, tmp)
        os.rename(tmp, exe)
        note("SP-4 실측: 실행 중인 pcdeck.exe 이름 바꾸기 = 성공(되돌림 완료)")
        RESULTS.append({"name": "sp4", "ok": True, "detail": "rename_running_exe=ok"})
    except OSError as e:
        note(f"SP-4 실측: 실행 중인 pcdeck.exe 이름 바꾸기 = 실패 winerror={getattr(e, 'winerror', None)}")
        if tmp.exists() and not exe.exists():
            os.rename(tmp, exe)


def shot_install_screen(setup, out):
    """설치 확인 화면을 PrintWindow 로 찍고 창 닫기([X] = WM_CLOSE → 취소 1)."""
    from tests.r1.snap import write_png
    from tests.r7.s7_history import print_window
    p = subprocess.Popen([str(setup), *TEST_ARGS], cwd=str(ROOT))
    hwnd = None
    t0 = time.monotonic()
    while time.monotonic() - t0 < 15 and not hwnd:
        hwnd = user32.FindWindowW("pcdeck-setup", None)
        time.sleep(0.2)
    if not hwnd:
        check("설치 확인 화면이 뜸", False)
        return
    time.sleep(0.8)
    img, _pos = print_window(hwnd)
    if REPO in out.resolve().parents:
        note("화면 캡처 경로가 저장소 안 — 저장하지 않음")
    else:
        write_png(out, *img)
        note(f"화면 캡처 {img[0]}x{img[1]} → {out.name}")
    user32.PostMessageW(hwnd, 0x0010, 0, 0)  # WM_CLOSE = 제목 표시줄 [X]
    try:
        rc = p.wait(timeout=15)
    except subprocess.TimeoutExpired:
        rc = None
    check("설치 확인 화면 [X] → 취소 종료 코드 1·아무것도 안 바뀜", rc == 1 and not INSTALL.exists() and reg_values(REG) is None, f"rc={rc}")


def canary_tests(setup):
    canary = build_canary()
    if canary is None:
        check("카나리 DLL 만들기(rustc cdylib)", False)
        return
    # ① 카나리 자체 동작: 전체 경로로 직접 적재하면 표식이 생긴다
    probe = CANARY / "probe" / "probe-canary.dll"
    place_canaries(probe.parent, [probe.name], canary)
    h = kernel32.LoadLibraryW(str(probe))
    if h:
        kernel32.FreeLibrary(h)
    check("카나리 ① 직접 적재 → 표식 생김(카나리가 동작함)", (probe.parent / (probe.name + ".loaded")).exists())
    imports = sorted(set(build_release.pe_imports(setup.read_bytes())))
    known = known_dlls()
    not_known = [i for i in imports if i not in known]
    note(f"설치기 가져오기 DLL {len(imports)}개 중 KnownDLLs {len(imports) - len(not_known)}개 · KnownDLLs 아님 {len(not_known)}개: "
         f"{', '.join(not_known)}")
    # ② 음성 대조: 링크 플래그가 없는 실행 파일 옆 vcruntime140.dll 카나리 → 잡힘. 대조군 = debug pcdeck-release.exe 사본
    # (R6 S8 수정 2 부터 훅도 0x800 이라 대조군이 될 수 없다 — 서명 도구는 플래그 없이 빌드되고 `build-info` 로 바로 끝난다)
    neg = CANARY / "neg"
    place_canaries(neg, ["vcruntime140.dll"], canary)
    shutil.copyfile(REPO / "target" / "debug" / "pcdeck-release.exe", neg / "pcdeck-release.exe")
    flags = build_release.pe_dependent_load_flags((neg / "pcdeck-release.exe").read_bytes())
    r = subprocess.run([str(neg / "pcdeck-release.exe"), "build-info"], stdin=subprocess.DEVNULL, capture_output=True, timeout=30)
    caught = bool(markers_in(neg)) or (r.returncode & 0xFFFFFFFF) in (0xC0000139, 0xC0000135, 0xC000007B)
    check("카나리 ② 음성 대조: 플래그 없는 실행 파일(DependentLoadFlags=0) 옆 vcruntime140.dll 카나리가 잡힘(적재 또는 적재 실패)",
          flags in (0, None) and caught, f"flags={flags} rc=0x{r.returncode & 0xFFFFFFFF:x} markers={markers_in(neg)}")
    # ③ 시험 설치기 옆(+ .local) 카나리 → 시험 설치·제거 왕복 동안 적재 0
    names = sorted(set(imports) | set(DYNAMIC_NAMES))
    pos = CANARY / "setup"
    place_canaries(pos, names, canary)
    place_canaries(pos / "pcdeck-setup.exe.local", names, canary)
    shutil.copyfile(setup, pos / "pcdeck-setup.exe")
    rc = run_setup(pos / "pcdeck-setup.exe", TEST_ARGS + ["/test-auto", "/test-no-autostart"])
    logs_before = setup_logs()
    rc2 = run_setup(INSTALL / "pcdeck-setup.exe", TEST_ARGS + ["/uninstall", "/test-auto"]) if rc == 0 else None
    wait_continue_log(logs_before)
    check(f"카나리 ③ 시험 설치기 옆·.local 에 카나리 {len(names)}종 → 설치(COM 바로 가기 포함) 0·제거 0, 적재 0",
          rc == 0 and rc2 == 0 and not markers_in(pos, pos / "pcdeck-setup.exe.local"), f"rc={rc} rc2={rc2} markers={markers_in(pos, pos / 'pcdeck-setup.exe.local')}")
    # ④ release 설치기(있으면) — 인자 거부 경로(정적 가져오기 해석까지)만. 운영 위치를 쓰는 동작은 하지 않는다.
    rel = REPO / "target" / "release" / "pcdeck-setup.exe"
    sha_list = REPO / "target" / "release" / "RELEASE-SHA256.txt"
    if rel.exists() and sha_list.exists() and "pcdeck-setup.exe" in sha_list.read_text(encoding="utf-8"):
        rel_imports = sorted(set(build_release.pe_imports(rel.read_bytes())))
        rdir = CANARY / "release"
        rnames = sorted(set(rel_imports) | set(DYNAMIC_NAMES))
        place_canaries(rdir, rnames, canary)
        place_canaries(rdir / "pcdeck-setup.exe.local", rnames, canary)
        shutil.copyfile(rel, rdir / "pcdeck-setup.exe")
        r = subprocess.run([str(rdir / "pcdeck-setup.exe"), "/bogus"], capture_output=True, timeout=30)
        check(f"카나리 ④ release 설치기 옆·.local 카나리 {len(rnames)}종 → /bogus 종료 코드 3·적재 0",
              r.returncode == 3 and not markers_in(rdir, rdir / "pcdeck-setup.exe.local"), f"rc={r.returncode}")
    else:
        note("카나리 ④ 미실행 — build_release.py --setup 산출물 없음")


def pe_tests(setup):
    data = setup.read_bytes()
    check("시험 설치기: DependentLoadFlags 0x800", build_release.pe_dependent_load_flags(data) == 0x800)
    check("시험 설치기: 매니페스트 asInvoker", any(b'level="asInvoker"' in m for m in build_release.pe_manifests(data)))
    check("음성 대조: 시험 설치기에는 시험 표식이 있다(test-root·/test-reg)",
          {m for _n, m in build_release.marker_hits([setup])} >= {"test-root", "/test-reg"})
    rel = REPO / "target" / "release" / "pcdeck-setup.exe"
    if rel.exists():
        rdata = rel.read_bytes()
        check("release 설치기: 시험 표식 0(test-root·/test-reg·NO_PAYLOAD)", build_release.marker_hits([rel]) == [])
        check("release 설치기: PE 검사(0x800·asInvoker·가져오기 허용 목록)", build_release.check_setup_pe(rel) == [],
              build_release.check_setup_pe(rel))
        app = REPO / "target" / "release" / "pcdeck.exe"
        check("release 설치기가 release 앱 바이트를 담음", app.exists() and app.read_bytes() in rdata)
    else:
        note("release 설치기 없음 — release 검사 미실행")


if __name__ == "__main__":
    sys.exit(main())
