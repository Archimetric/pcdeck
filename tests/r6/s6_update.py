"""R6 S6 실앱 실측 — 업데이트·버전 화면과 앱 연결(SPEC-R6 §4.4·§4.5·§5·§9 S6 행, 03 `[R6 S6]`).

  python -I -X utf8 tests/r6/s6_update.py [--max-wait 1800] [--skip-build] [--shot <png 경로>]

시험 위치·시험 기능만 쓴다(실제 인터넷 0 · 실제 사용자 폴더·HKCU 제거 항목·`~/.claude` 무접촉 · 운영 모드로 띄우지 않음 · 강제 종료 없음):
  - 시험 기능 빌드: 앱 `cargo build -p pcdeck --features pcdeck-core/test-keys`(앱 Cargo.toml 에 `test-keys` 가 아직 없어 의존 크레이트 기능을 직접 켠다 —
    코어 `update::app_seam`: 시험 데이터 폴더의 `update-test\\` 폴더를 "배포처" 로 삼는 파일 전송자 + 시험 서명 키), 설치기 `--features test-root`(S5 와 같음).
  - 시험 위치: `%TEMP%\\pcdeck-r6-s6 <시각>`(공백 포함 — 설치기·앱이 공백 경로로 시작되는지도 본다) + 시험 HKCU `Software\\pcdeck-test-s6-<시각>`.
    앱은 환경 변수 `PCDECK_TEST_HKCU` 로 그 시험 키의 제거 항목을 읽는다(설치된 버전 판정).
  - 목록 서명: 이 시험이 시험 개인 키(`TEST-KEYS-NOT-FOR-RELEASE.txt` — 시험 전용)로 직접 서명한다(순수 파이썬 ECDSA P-256, 값은 출력하지 않음).

순서:
  1. 빌드 → 설치기를 시험 폴더로 복사 → 시험 입구(`data\\update-test\\`: 서명한 update.json 0.2.0 + 설치 파일 + 덧붙임 인자)를 만든다.
  2. (유휴 ≥ 60초 확인 뒤) 0.1.0 설치 + 앱 시작 → `first_run` 1행 · 대시보드 설정 탭: 텔레메트리 첫 줄·스위치 문구·상태 글(새 버전 0.2.0 + 변경 내용 LF)·버튼·
     버전 두 줄 · 오버레이 클릭 흡수 없음(elementFromPoint) · PrintWindow 캡처.
  3. 배너: 시험 제거 항목 DisplayVersion 을 바꾸면 홈·설정에서만 배너가 보이고 되돌리면 사라진다 · 설치 폴더가 아닌 곳이면 배너 대신 한 줄.
  4. [나중에]·[지금 확인](10초 잠금).
  5. [지금 설치] → 내려받기 → 설치기 `/update 0.2.0`(공백 경로·따옴표 첫 토큰) → 앱 정상 종료 → 파일 교체 → 새 앱 실행.
  6. 새 앱: 설치된 0.2.0 ≠ 실행 중 0.1.0(시험 설치기 버전 표시) → 배너 → [다시 시작] → 정상 종료 → 새 프로세스.
  7. 거부·실패: 해시가 다른 설치 파일 → "내려받은 설치 파일이 목록과 달라 지웠습니다"(설치기 0) · 실행 파일이 아닌 설치 파일 → "설치기를 시작하지 못했습니다"
     (앱 종료 0 · [지금 설치] 다시 → 같은 파일로 재시도, 다시 내려받지 않음).
  8. 스위치 끔 → ack · 상태 글 "업데이트 확인이 꺼져 있습니다".

종료 코드: 0 = 전부 통과 · 1 = 실패 있음 · 2 = 준비 실패 · 3 = 사용자가 PC 를 쓰는 중이라 창 시험 미실행.
증거(PNG·결과 JSON)는 %TEMP%\\pcdeck-r6s6-evidence-<시각>\\ (남긴다 — 화면에 시험 경로가 보이지 않는 설정 탭 캡처).
"""
import argparse
import base64
import ctypes
import datetime
import hashlib
import json
import os
import pathlib
import secrets
import shutil
import sqlite3
import subprocess
import sys
import time
import winreg

REPO = pathlib.Path(__file__).resolve().parents[2]
if str(REPO) not in sys.path:
    sys.path.insert(0, str(REPO))
sys.path.insert(0, str(REPO / "tools"))
from tests.harness.appctl import CommandWriter  # noqa: E402
from tests.r1 import winlib  # noqa: E402
from tests.r2 import hygiene  # noqa: E402
from tests.r2.common import Dash  # noqa: E402
from tests.r6 import s5_setup as s5  # noqa: E402  (설치기 시험 도우미 — 아래에서 시험 위치 전역을 s6 값으로 바꿔 쓴다)
from tests.r7 import s0_panel as s0  # noqa: E402
from tests.r7.s7_history import print_window  # noqa: E402

winlib.setup_utf8()
winlib.set_dpi_aware()

STAMP = datetime.datetime.now().strftime("%Y%m%d-%H%M%S")
TEMP = pathlib.Path(os.environ.get("TEMP", ".")).resolve()
ROOT = TEMP / f"pcdeck-r6-s6 {STAMP}"
REG = f"Software\\pcdeck-test-s6-{STAMP.replace('-', '')}"
EVID = TEMP / f"pcdeck-r6s6-evidence-{STAMP}"
# s5 도우미가 읽는 전역을 이 시험의 위치로 바꾼다(함수는 호출 때 전역을 읽는다)
s5.ROOT, s5.REG = ROOT, REG
s5.INSTALL, s5.START_MENU = ROOT / "Programs" / "pcdeck", ROOT / "StartMenu" / "Programs"
s5.DATA, s5.CLAUDE, s5.LOGS, s5.DL = ROOT / "data", ROOT / "claude", ROOT / "logs", ROOT / "내려받은 파일"
s5.TEST_ARGS = ["/test-root", str(ROOT), "/test-reg", REG]
INSTALL, DATA, DL, LOGS = s5.INSTALL, s5.DATA, s5.DL, s5.LOGS
SEAM = DATA / "update-test"
FILES4 = s5.FILES4
ENV = dict(os.environ, PCDECK_TEST_HKCU=REG)
ENV.pop("PCDECK_HOME", None)
RESULTS = []
user32 = ctypes.WinDLL("user32", use_last_error=True)


def check(name, ok, detail=""):
    RESULTS.append({"name": name, "ok": bool(ok), "detail": str(detail)[:500]})
    print(f"  [{'통과' if ok else '실패'}] {name}" + (f" — {str(detail)[:300]}" if detail and not ok else ""), flush=True)
    return bool(ok)


def note(text):
    RESULTS.append({"name": "note", "ok": True, "detail": text})
    print(f"  · {text}", flush=True)


# ------------------------------------------------------------------ 시험 서명 (순수 파이썬 ECDSA P-256 — 시험 전용 키)

P = 0xFFFFFFFF00000001000000000000000000000000FFFFFFFFFFFFFFFFFFFFFFFF
N = 0xFFFFFFFF00000000FFFFFFFFFFFFFFFFBCE6FAADA7179E84F3B9CAC2FC632551
A = P - 3
G = (0x6B17D1F2E12C4247F8BCE6E563A440F277037D812DEB33A0F4A13945D898C296, 0x4FE342E2FE1A7F9B8EE7EB4A7C0F9E162BCE33576B315ECECBB6406837BF51F5)


def _add(p, q):
    if p is None:
        return q
    if q is None:
        return p
    if p[0] == q[0] and (p[1] + q[1]) % P == 0:
        return None
    if p == q:
        m = (3 * p[0] * p[0] + A) * pow(2 * p[1], -1, P) % P
    else:
        m = (q[1] - p[1]) * pow(q[0] - p[0], -1, P) % P
    x = (m * m - p[0] - q[0]) % P
    return (x, (m * (p[0] - x) - p[1]) % P)


def _mul(k, p):
    r = None
    while k:
        if k & 1:
            r = _add(r, p)
        p = _add(p, p)
        k >>= 1
    return r


def test_key():
    """시험 전용 키 파일(저장소 — 배포물에 없음)의 `test_d`·`test_pub`. 값은 출력하지 않는다."""
    f = REPO / "crates" / "pcdeck-core" / "tests" / "data" / "update_vectors" / "TEST-KEYS-NOT-FOR-RELEASE.txt"
    kv = dict(l.split("=", 1) for l in f.read_text(encoding="utf-8").splitlines() if l and not l.startswith("#") and "=" in l)
    d = int(kv["test_d"].strip(), 16)
    pub = bytes.fromhex(kv["test_pub"].strip())
    q = _mul(d, G)
    assert pub == b"\x04" + q[0].to_bytes(32, "big") + q[1].to_bytes(32, "big"), "시험 키 쌍이 맞지 않음"
    return d


def sign_list(payload_obj):
    """payload 객체 → 서명한 update.json 바이트. 서명 대상 = "pcdeck-update-v1\\n" ‖ payload 원문(UTF-8), SHA-256, ECDSA P-256, P1363 r‖s."""
    payload = json.dumps(payload_obj, ensure_ascii=False, separators=(",", ":")).encode("utf-8")
    z = int.from_bytes(hashlib.sha256(b"pcdeck-update-v1\n" + payload).digest(), "big")
    d = test_key()
    while True:
        k = secrets.randbelow(N - 1) + 1
        r = _mul(k, G)[0] % N
        s = pow(k, -1, N) * (z + r * d) % N
        if r and s:
            break
    sig = r.to_bytes(32, "big") + s.to_bytes(32, "big")
    outer = {"format": 1, "payload": base64.b64encode(payload).decode("ascii"), "signature": base64.b64encode(sig).decode("ascii")}
    return json.dumps(outer, separators=(",", ":")).encode("ascii")


def offer(version, file_name, data, notes, sha_override=None):
    return {
        "version": version, "released_at": "2026-11-20T09:00:00Z", "notes_ko": notes,
        "url": f"https://github.com/pcdeck-test/pcdeck-test/releases/download/v{version}/{file_name}",
        "sha256": sha_override or hashlib.sha256(data).hexdigest(), "size": len(data), "min_os_build": 0,
    }


# ------------------------------------------------------------------ 시험 앱 제어(설치기가 띄운 앱 — winlib.App 이 아니다)

class Ctl:
    """`dashboard eval` 등을 위해 winlib.App 과 같은 모양(command·events_lines·wait_event)만 갖춘 제어 객체 — 데이터 폴더의 control·events.log."""

    def __init__(self):
        self.home = DATA
        self._w = CommandWriter(DATA)

    def command(self, text, settle=0.8):
        (DATA / "control").mkdir(parents=True, exist_ok=True)
        self._w.send(text, settle)

    def events_lines(self):
        p = DATA / "events.log"
        return p.read_text(encoding="utf-8", errors="replace").splitlines() if p.exists() else []

    def wait_event(self, needle, timeout=15, since=0):
        t0 = time.monotonic()
        while time.monotonic() - t0 < timeout:
            for ln in self.events_lines()[since:]:
                if needle in ln:
                    return ln
            time.sleep(0.25)
        return None


def wait_for(pred, timeout=30, interval=0.4):
    t0 = time.monotonic()
    while time.monotonic() - t0 < timeout:
        v = pred()
        if v:
            return v
        time.sleep(interval)
    return None


def reg_set(name, value, sub=None):
    with winreg.OpenKey(winreg.HKEY_CURRENT_USER, (sub or REG + r"\Uninstall\pcdeck"), 0, winreg.KEY_SET_VALUE) as k:
        winreg.SetValueEx(k, name, 0, winreg.REG_SZ, value)


def count_events(needle, since=0):
    return sum(1 for ln in Ctl().events_lines()[since:] if needle in ln)


def db_rows(sql, args=()):
    p = DATA / "pcdeck.db"
    if not p.exists():
        return None
    con = sqlite3.connect(f"file:{p}?mode=ro", uri=True, timeout=10)
    try:
        return con.execute(sql, args).fetchall()
    finally:
        con.close()


def delete_test_key():
    def rm(sub):
        try:
            with winreg.OpenKey(winreg.HKEY_CURRENT_USER, sub) as k:
                subs, i = [], 0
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
    assert REG.startswith("Software\\pcdeck-test-s6-")
    rm(REG)


def installer_cmdline(timeout=20):
    """업데이트 설치기 프로세스(updates\\pcdeck-setup-0.2.0.exe)의 명령줄(PowerShell CIM — 읽기만). 못 잡으면 None."""
    ps = "(Get-CimInstance Win32_Process -Filter \"Name='pcdeck-setup-0.2.0.exe'\" | Select-Object -First 1).CommandLine"
    t0 = time.monotonic()
    while time.monotonic() - t0 < timeout:
        out = subprocess.run(["powershell", "-NoProfile", "-NonInteractive", "-Command", ps], capture_output=True, timeout=60)
        text = out.stdout.decode("utf-8", "replace").strip()
        if text:
            return text
        time.sleep(0.1)
    return None


def find_process_ids(name):
    ps = f"(Get-CimInstance Win32_Process -Filter \"Name='{name}'\" | Select-Object -ExpandProperty ProcessId) -join ','"
    out = subprocess.run(["powershell", "-NoProfile", "-NonInteractive", "-Command", ps], capture_output=True, timeout=60)
    text = out.stdout.decode("utf-8", "replace").strip()
    return [int(x) for x in text.split(",") if x.strip().isdigit()]


# ------------------------------------------------------------------ 빌드

def cargo(args, env=None):
    e = dict(os.environ)
    e.pop("CARGO_TARGET_DIR", None)
    if env:
        e.update(env)
    return subprocess.run(["cargo", *args], cwd=str(REPO), env=e).returncode == 0


def build(skip):
    """시험 기능 빌드. 저장소 기본 target/ 은 다른 작업자의 일반 빌드가 같은 파일(target/debug/pcdeck.exe)을 다시 쓸 수 있어서(S5 와 같은 관찰),
    빌드 직후 곧바로 시험 폴더의 _build 폴더로 복사해 검사하고 그 사본만 설치기에 담는다. 표식이 없으면(덮어쓰임) 최대 3번 다시 빌드한다."""
    stage = ROOT / "_build"
    stage.mkdir(parents=True, exist_ok=True)
    tgt = REPO / "target" / "debug"
    app, hook = stage / "pcdeck.exe", stage / "pcdeck-hook.exe"
    for attempt in (1, 2, 3):
        if not skip:
            if not cargo(["build", "-j", "1", "-p", "pcdeck", "--features", "pcdeck-core/test-keys"]):
                return None
        shutil.copyfile(tgt / "pcdeck.exe", app)
        if b"update-test" in app.read_bytes():
            break
        print(f"[경고] 앱 사본에 시험 입구가 없음(다른 작업자의 일반 빌드가 덮어씀 또는 test-keys 아님) — {attempt}/3", flush=True)
        if skip or attempt == 3:
            print("[오류] 시험 입구가 있는 앱을 만들지 못함", flush=True)
            return None
    if not skip and not cargo(["build", "-j", "1", "-p", "pcdeck-hook"]):
        return None
    shutil.copyfile(tgt / "pcdeck-hook.exe", hook)
    env = {
        "PCDECK_SETUP_APP_EXE": str(app), "PCDECK_SETUP_APP_SHA256": s5.sha(app),
        "PCDECK_SETUP_HOOK_EXE": str(hook), "PCDECK_SETUP_HOOK_SHA256": s5.sha(hook),
    }
    DL.mkdir(parents=True, exist_ok=True)
    dst = DL / "pcdeck-setup.exe"
    for attempt in (1, 2, 3):
        if not cargo(["build", "-j", "1", "-p", "pcdeck-setup", "--features", "test-root"], env):
            return None
        shutil.copyfile(tgt / "pcdeck-setup.exe", dst)
        data = dst.read_bytes()
        if app.read_bytes() in data and hook.read_bytes() in data and b"/test-reg" in data:
            return dst, app, hook
        print(f"[경고] 복사한 설치기에 앱 파일·시험 기능이 없음(다른 작업자의 일반 빌드가 덮어씀) — {attempt}/3", flush=True)
    return None


# ------------------------------------------------------------------ 대시보드 도우미

class Page:
    def __init__(self, ctl):
        self.ctl = ctl
        self.d = Dash(ctl)

    def ev(self, js, timeout=15):
        return self.d.ev(js, timeout=timeout)

    def text(self, el_id):
        return self.ev(f"document.getElementById('{el_id}').textContent")

    def hidden(self, el_id):
        return self.ev(f"document.getElementById('{el_id}').hidden")

    def click(self, el_id):
        return self.ev(f"(function(){{document.getElementById('{el_id}').click();return 1}})()")

    def wait_text(self, el_id, want, timeout=25):
        ok, last = self.d.wait_js(f"document.getElementById('{el_id}').textContent", want, timeout=timeout)
        return ok, last

    def wait_pred(self, js, timeout=25):
        ok, last = self.d.wait_js(js, True, timeout=timeout)
        return ok


def open_settings(ctl, pid, timeout=30):
    ctl.command("settings", settle=2.0)
    hwnd = wait_for(lambda: (winlib.find_window([pid], "pcdeck-dashboard") or {}).get("hwnd"), timeout=timeout)
    pg = Page(ctl)
    ok, _ = pg.d.wait_js("typeof PC !== 'undefined' && !!PC.update && document.getElementById('upd-status') !== null", True, timeout=timeout)
    return pg, hwnd, ok


def shot(hwnd, name):
    """그 창 하나만 PrintWindow 로 그려 PNG 로(화면 영역 복사 아님). 실패는 기록만."""
    try:
        img, _ = print_window(hwnd)
        EVID.mkdir(parents=True, exist_ok=True)
        path = EVID / name
        s0.write_png(path, *img)
        return path
    except Exception as e:  # noqa: BLE001
        note(f"캡처 실패 {name}: {e}")
        return None


# ------------------------------------------------------------------ 본 시험

def main():
    ap = argparse.ArgumentParser()
    ap.add_argument("--max-wait", type=int, default=1800)
    ap.add_argument("--skip-build", action="store_true", help="시험 기능 빌드(앱·훅·설치기)를 건너뜀 — 이미 같은 기능으로 빌드돼 있을 때만")
    ap.add_argument("--shot", help="설정 탭 캡처를 이 PNG 경로에도 남김(저장소 밖 경로만)")
    a = ap.parse_args()
    hygiene.require_free_disk(what="R6 S6 업데이트 실앱 시험")
    before = s5.real_state()
    hygiene.own(ROOT, alive=s5.app_mutex_exists)
    ROOT.mkdir(parents=True)
    code = 2
    try:
        code = body(a)
    finally:
        if s5.app_mutex_exists():
            ok = s5.quit_app()
            print(f"정리: 시험 앱 정상 종료 요청 → {'끝남' if ok else '안 끝남(지우지 않음)'}", flush=True)
        delete_test_key()
        after = s5.real_state()
        check("실제 사용자 위치 상태 = 시작 때 기록(설치 폴더·제거 항목·Run 값·시작 메뉴 바로 가기·데이터 폴더 맨 위 이름)", after == before,
              json.dumps({k: (before[k] == after[k]) for k in before}, ensure_ascii=False))
        check("시험 HKCU 하위 키 정리됨", s5.reg_values(REG) is None)
        hygiene.release(ROOT)
        bad = [r for r in RESULTS if not r["ok"]]
        EVID.mkdir(parents=True, exist_ok=True)
        (EVID / "result.json").write_text(json.dumps(RESULTS, ensure_ascii=False, indent=2), encoding="utf-8")
        print(f"\n결과: 확인 {len([r for r in RESULTS if r['name'] != 'note'])}개 · 실패 {len(bad)}개 · 증거 {EVID}", flush=True)
        if code == 0 and bad:
            code = 1
    return code


def body(a):
    print("[1] 빌드 + 시험 입구", flush=True)
    built = build(a.skip_build)
    if not built:
        return 2
    setup, app_src, hook_src = built
    setup_bytes = setup.read_bytes()
    SEAM.mkdir(parents=True)
    (SEAM / "pcdeck-setup-0.2.0.exe").write_bytes(setup_bytes)
    notes = "첫 줄: 막대 깜박임을 고쳤습니다\n둘째 줄: <b>굵게</b> 가 아니라 글자 그대로\n셋째 줄 \\ 역슬래시"
    (SEAM / "update.json").write_bytes(sign_list(offer("0.2.0", "pcdeck-setup-0.2.0.exe", setup_bytes, notes)))
    (SEAM / "installer-args.txt").write_text("\n".join(["/test-root", str(ROOT), "/test-reg", REG, "/test-version", "0.2.0", "/test-auto"]) + "\n",
                                            encoding="utf-8")
    check("시험 입구: 서명한 update.json(0.2.0)·설치 파일·덧붙임 인자", (SEAM / "update.json").stat().st_size > 200)

    ok, waited, idle = winlib.wait_user_idle(60, a.max_wait)
    if not ok:
        print(f"사용자가 PC 를 쓰는 중(유휴 {idle:.0f}초) — 창 시험 미실행", flush=True)
        return 3
    note(f"창 시험 시작: 사용자 유휴 {idle:.0f}초(기다림 {waited:.0f}초)")

    print("[2] 0.1.0 설치 + 앱 시작 → 설정 탭", flush=True)
    rc = s5.run_setup(setup, s5.TEST_ARGS + ["/test-version", "0.1.0", "/test-auto-start"], env=ENV)
    check("0.1.0 설치 → 종료 코드 0", rc == 0, f"rc={rc}")
    pid1 = s5.wait_app()
    if not check("설치된 앱이 시험 모드로 실행(시험 입구 폴더가 있어 파일 전송자)", pid1 is not None):
        return 2
    ctl = Ctl()
    fr = wait_for(lambda: db_rows("SELECT count(*) FROM event_log WHERE kind='first_run'"), timeout=20)
    check("first_run 정확히 1행(처음 시작)", fr == [(1,)], fr)
    detail = db_rows("SELECT detail_json FROM event_log WHERE kind='first_run'")
    check("first_run 값 = app_version·os_build(식별자 모양)", bool(detail) and '"app_version":"0.1.0"' in detail[0][0] and '"os_build":"' in detail[0][0], detail)
    pg, hwnd, ready = open_settings(ctl, pid1)
    if not check("대시보드 설정 탭이 열리고 업데이트 화면 스크립트가 올라옴", ready and hwnd):
        return 2

    tele = pg.ev("(function(){var p=document.querySelector('#panel-settings p');return p.id+'|'+p.textContent})()")
    check("설정 탭 첫 줄 = 텔레메트리: 꺼짐 — pcdeck 은 사용 정보를 보내지 않습니다", tele == "telemetry|텔레메트리: 꺼짐 — pcdeck 은 사용 정보를 보내지 않습니다", tele)
    check("텔레메트리 줄에 스위치·입력 없음", pg.ev("document.getElementById('telemetry').querySelectorAll('input,button,select').length") == 0)
    sw = pg.ev("(function(){var c=document.getElementById('in-update_check_enabled');return JSON.stringify({checked:c.checked,label:c.parentNode.textContent.trim(),"
               "hint:c.closest('.setting').querySelector('.hint').textContent})})()")
    want_hint = ("켜면 하루 한 번 GitHub 에 연결해 새 버전이 있는지 봅니다. GitHub 는 이 PC 의 IP 주소를, 배포자는 목록을 내려받은 전체 횟수를 볼 수 있습니다. "
                 "pcdeck 의 정보는 보내지 않습니다.")
    check("스위치: '업데이트 확인'·기본 켬·설명 문구(§4.4)", isinstance(sw, dict) and sw["checked"] is True and sw["label"] == "업데이트 확인" and sw["hint"] == want_hint, sw)
    check("버전 두 줄: 실행 중인 버전·설치된 버전(제거 항목 0.1.0)", pg.text("upd-running") == "실행 중인 버전: 0.1.0" and pg.text("upd-installed") == "설치된 버전: 0.1.0",
          (pg.text("upd-running"), pg.text("upd-installed")))
    check("같은 버전·설치 폴더에서 실행 중 → 배너 없음·'설치되지 않은 위치' 줄 없음", pg.hidden("restart-banner") is True and pg.hidden("upd-elsewhere") is True)

    okw, last = pg.wait_text("upd-status", "새 버전 0.2.0 있음", timeout=30)
    check("시작 1초 뒤 첫 확인 → '새 버전 0.2.0 있음'(서명 통과)", okw, last)
    notes_view = pg.ev("(function(){var n=document.getElementById('upd-notes');return JSON.stringify({t:n.textContent,ws:getComputedStyle(n).whiteSpace,kids:n.children.length})})()")
    check("변경 내용: 본체가 준 글자 그대로(LF 유지·마크업 글자도 글자)·white-space pre-line·요소 0",
          isinstance(notes_view, dict) and notes_view["t"] == notes and notes_view["ws"] == "pre-line" and notes_view["kids"] == 0, notes_view)
    check("[지금 설치]·[나중에] 보임", pg.hidden("upd-install") is False and pg.hidden("upd-later") is False)
    # 오버레이 클릭 흡수 함정: 단추 한가운데에서 elementFromPoint 가 그 단추여야 한다
    hit = pg.ev("(function(){var out={};['upd-install','upd-later','upd-check','in-update_check_enabled'].forEach(function(id){var b=document.getElementById(id);b.scrollIntoView({block:'center'});"
                "var r=b.getBoundingClientRect();var e=document.elementFromPoint(r.left+r.width/2,r.top+r.height/2);out[id]=!!e&&(e===b||b.contains(e)||(b.tagName==='INPUT'&&!!e&&!!e.closest('label')&&e.closest('label')===b.closest('label')))});"
                "return JSON.stringify(out)})()")
    check("모든 단추의 elementFromPoint = 그 단추(오버레이가 클릭을 흡수하지 않음)", isinstance(hit, dict) and all(hit.values()), hit)
    check("문서에 대화상자 요소 0", pg.ev("document.querySelectorAll('dialog').length") == 0)
    p1 = shot(hwnd, "settings-update.png")
    if a.shot and p1:
        pathlib.Path(a.shot).write_bytes(p1.read_bytes())

    print("[3] 배너(시험 제거 항목 DisplayVersion 바꾸기)", flush=True)
    reg_set("DisplayVersion", "0.1.5")
    pg.ev("(function(){PC.update.refresh();return 1})()")
    okb = pg.wait_pred("document.getElementById('restart-banner').hidden === false", timeout=15)
    check("설치된 0.1.5 ≠ 실행 중 0.1.0 → 배너가 보이고 문구·[다시 시작]", okb and pg.text("upd-installed") == "설치된 버전: 0.1.5"
          and pg.ev("document.querySelector('#restart-banner .restart-text').textContent") == "다시 시작해야 새 버전이 적용됩니다"
          and pg.text("btn-restart") == "다시 시작")
    b = pg.ev("(function(){var b=document.getElementById('btn-restart');var r=b.getBoundingClientRect();var e=document.elementFromPoint(r.left+r.width/2,r.top+r.height/2);return e===b})()")
    check("배너 [다시 시작] 의 elementFromPoint = 그 단추", b is True)
    shot(hwnd, "banner.png")
    pg.ev("(function(){PC.main.show('modes');return 1})()")
    check("다른 탭(작업 모드)에서는 배너가 숨는다", pg.hidden("restart-banner") is True)
    pg.ev("(function(){PC.main.show('home');return 1})()")
    check("홈 탭에서는 배너가 보인다(홈·설정 둘 다)", pg.hidden("restart-banner") is False)
    pg.ev("(function(){PC.main.show('settings');return 1})()")
    reg_set("DisplayVersion", "0.1.0")
    pg.ev("(function(){PC.update.refresh();return 1})()")
    check("되돌리면 배너가 사라진다", pg.wait_pred("document.getElementById('restart-banner').hidden === true", timeout=15))
    reg_set("InstallLocation", str(ROOT / "elsewhere"))
    reg_set("DisplayVersion", "0.2.0")
    pg.ev("(function(){PC.update.refresh();return 1})()")
    oke = pg.wait_pred("document.getElementById('upd-elsewhere').hidden === false", timeout=15)
    check("설치 폴더가 아닌 곳에서 실행 중 → 배너 대신 설정 탭에 '설치되지 않은 위치에서 실행 중' 한 줄", oke and pg.text("upd-elsewhere") == "설치되지 않은 위치에서 실행 중"
          and pg.hidden("restart-banner") is True)
    reg_set("InstallLocation", str(INSTALL))
    reg_set("DisplayVersion", "0.1.0")
    pg.ev("(function(){PC.update.refresh();return 1})()")
    check("원래대로: 줄·배너 없음", pg.wait_pred("document.getElementById('upd-elsewhere').hidden === true && document.getElementById('restart-banner').hidden === true", timeout=15))

    print("[4] [나중에]·[지금 확인]", flush=True)
    pg.click("upd-later")
    check("[나중에] → '나중에 설치하기로 했습니다 — 새 버전 0.2.0'·설치 단추 숨김", pg.text("upd-status") == "나중에 설치하기로 했습니다 — 새 버전 0.2.0"
          and pg.hidden("upd-install") is True and pg.hidden("upd-later") is True)
    n_req = count_events("dashboard-eval")  # 자리표시용(기록 줄 수만 본다)
    pg.click("upd-check")
    check("[지금 확인] 누르면 곧바로 꺼진다(10초 잠금)", pg.ev("document.getElementById('upd-check').disabled") is True)
    okc = pg.wait_text("upd-status", "새 버전 0.2.0 있음", timeout=20)[0]
    check("확인 뒤 [나중에] 가 풀려 '새 버전 0.2.0 있음' 이 다시 보인다", okc and pg.hidden("upd-install") is False)
    time.sleep(10.5)
    check("10초 뒤 [지금 확인] 이 다시 켜진다", pg.wait_pred("document.getElementById('upd-check').disabled === false", timeout=15))
    del n_req

    print("[5] [지금 설치] → 내려받기 → 설치기 /update → 앱 정상 종료 → 파일 교체 → 새 앱", flush=True)
    watch = s5.ProcWatch(pid1)
    ev0 = len(ctl.events_lines())
    pg.click("upd-install")
    cmdline = installer_cmdline(timeout=30)
    ln = ctl.wait_event("update-install launched", timeout=30, since=ev0)
    check("앱이 설치기를 시작했다(기록 update-install launched version=0.2.0)", bool(ln) and "version=0.2.0" in ln, ln)
    if cmdline:
        want_exe = str(DATA / "updates" / "pcdeck-setup-0.2.0.exe")
        check("설치기 명령줄: 첫 토큰이 따옴표 친 절대 경로(공백 있는 시험 폴더) + /update 0.2.0 + 시험 위치 인자",
              cmdline.startswith('"' + want_exe + '" /update 0.2.0 ') and "/test-root" in cmdline, cmdline.replace(str(ROOT), "<시험 폴더>"))
    else:
        note("설치기 명령줄을 읽지 못함(설치기가 너무 빨리 끝남) — 따옴표 규칙은 단위 시험 + 공백 경로에서 실제로 시작됐다는 사실로 갈음")
    ec = watch.exit_code(60)
    watch.close()
    evt = "\n".join(ctl.events_lines()[ev0:])
    check("옛 앱이 정상 종료(종료 코드 0, 기록 update-install … → quit · exit)", ec == 0 and "→ quit" in evt and " exit" in evt, f"exit={ec}")
    ok_m = wait_for(lambda: (s5.manifest()["version"] == "0.2.0") if (INSTALL / "install-manifest.json").exists() else False, timeout=90)
    check("설치기가 업데이트를 끝냄: 목록 0.2.0·제거 항목 DisplayVersion 0.2.0·.pcdeck-old/new 0", ok_m and s5.reg_value(REG + r"\Uninstall\pcdeck", "DisplayVersion") == "0.2.0"
          and set(os.listdir(INSTALL)) == FILES4, sorted(os.listdir(INSTALL)) if INSTALL.exists() else None)
    pid2 = wait_for(lambda: (lambda p: p if p and p != pid1 else None)(s5.wait_app(timeout=2)), timeout=90)
    check("새 pcdeck 이 실행됨(설치기가 시작 — 다른 프로세스)", pid2 is not None, pid2)
    if not pid2:
        return 2
    got = (DATA / "updates" / "pcdeck-setup-0.2.0.exe")
    check("내려받은 설치 파일 = 목록의 해시(공유 읽기 핸들로 대조한 뒤 이름 바꾸기 — .part 남지 않음)", got.exists() and hashlib.sha256(got.read_bytes()).hexdigest() == hashlib.sha256(setup_bytes).hexdigest()
          and not list((DATA / "updates").glob("*.part")))

    print("[6] 새 앱: 설치된 0.2.0 ≠ 실행 중 0.1.0(시험 설치기 버전 표시) → 배너 → [다시 시작]", flush=True)
    ctl = Ctl()
    pg, hwnd, ready = open_settings(ctl, pid2)
    check("새 앱의 대시보드 설정 탭", ready and hwnd)
    okb = pg.wait_pred("document.getElementById('restart-banner').hidden === false", timeout=20)
    check("재시작 배너가 보인다(설치된 버전 0.2.0 ≠ 실행 중 0.1.0)", okb and pg.text("upd-installed") == "설치된 버전: 0.2.0" and pg.text("upd-running") == "실행 중인 버전: 0.1.0",
          (pg.text("upd-installed"), pg.text("upd-running")))
    shot(hwnd, "banner-after-update.png")
    watch2 = s5.ProcWatch(pid2)
    ev0 = len(ctl.events_lines())
    pg.click("btn-restart")
    ec2 = watch2.exit_code(60)
    watch2.close()
    evt = "\n".join(ctl.events_lines()[ev0:])
    check("[다시 시작] → 앱이 정상 종료(종료 코드 0, 기록 update-restart planned)", ec2 == 0 and "update-restart planned" in evt and " exit" in evt, f"exit={ec2}")
    pid3 = wait_for(lambda: (lambda p: p if p and p != pid2 else None)(s5.wait_app(timeout=2)), timeout=60)
    check("종료 뒤 설치 폴더의 pcdeck.exe 가 다시 시작됨(새 프로세스, 뮤텍스 놓은 뒤)", pid3 is not None and "update-restart started" in "\n".join(ctl.events_lines()[ev0:]), pid3)
    if not pid3:
        return 2
    check("first_run 은 여전히 1행(세 번 시작했어도)", db_rows("SELECT count(*) FROM event_log WHERE kind='first_run'") == [(1,)])
    starts = count_events(" start pid=")
    check("앱 시작 기록 3번(설치 시작 · 업데이트 뒤 · 다시 시작)", starts == 3, starts)

    print("[7] 거부·실패: 해시가 다른 설치 파일 / 실행 파일이 아닌 설치 파일", flush=True)
    ctl = Ctl()
    pg, hwnd, ready = open_settings(ctl, pid3)
    check("다시 시작한 앱의 대시보드", ready and hwnd)
    wait_for(lambda: pg.text("upd-status") not in ("", None), timeout=15)
    # (a) 해시 불일치
    junk = b"MZ-not-the-listed-file" * 1000
    (SEAM / "pcdeck-setup-0.3.0.exe").write_bytes(junk)
    (SEAM / "update.json").write_bytes(sign_list(offer("0.3.0", "pcdeck-setup-0.3.0.exe", junk, "해시가 틀린 목록", sha_override="ab" * 32)))
    procs_before = set(find_process_ids("pcdeck-setup-0.3.0.exe"))
    pg.click("upd-check")
    okn = pg.wait_text("upd-status", "새 버전 0.3.0 있음", timeout=25)[0]
    check("새 목록(0.3.0)이 보인다", okn)
    pg.click("upd-install")
    okh = pg.wait_text("upd-status", "내려받은 설치 파일이 목록과 달라 지웠습니다", timeout=30)[0]
    check("해시 불일치 → '내려받은 설치 파일이 목록과 달라 지웠습니다'(실패 표시)", okh and "failed" in pg.ev("document.getElementById('upd-status').className"))
    check("그 설치 파일이 남아 있지 않다(updates\\ 에 0.3.0 없음·.part 없음)", not (DATA / "updates" / "pcdeck-setup-0.3.0.exe").exists() and not list((DATA / "updates").glob("*.part")))
    rej = db_rows("SELECT json_extract(detail_json,'$.reason'), json_extract(detail_json,'$.offered_version') FROM event_log WHERE kind='update_rejected'")
    check("update_rejected 1행(HASH_MISMATCH, 0.3.0)", rej == [("HASH_MISMATCH", "0.3.0")], rej)
    check("설치기를 띄우지 않았고 앱은 그대로 실행 중", set(find_process_ids("pcdeck-setup-0.3.0.exe")) == procs_before and s5.app_mutex_exists())
    # (b) 실행 파일이 아닌 설치 파일(해시는 맞음) → 설치기 시작 실패, 종료하지 않음, 쥔 파일로 재시도
    time.sleep(10.5)
    notexe = b"this is not an executable file\n" * 500
    (SEAM / "pcdeck-setup-0.4.0.exe").write_bytes(notexe)
    (SEAM / "update.json").write_bytes(sign_list(offer("0.4.0", "pcdeck-setup-0.4.0.exe", notexe, "실행 파일이 아닌 설치 파일")))
    pg.click("upd-check")
    okn = pg.wait_text("upd-status", "새 버전 0.4.0 있음", timeout=25)[0]
    check("새 목록(0.4.0)이 보인다", okn)
    ev0 = len(ctl.events_lines())
    pg.click("upd-install")
    okf = pg.wait_text("upd-status", "설치기를 시작하지 못했습니다", timeout=40)[0]
    check("설치 파일은 받았지만 시작 실패 → 상태에 이유 '설치기를 시작하지 못했습니다'", okf)
    ln = ctl.wait_event("update-install launch-failed", timeout=10, since=ev0)
    check("기록: update-install launch-failed version=0.4.0 win32=… (종료하지 않음)", bool(ln) and "version=0.4.0" in ln and "win32=" in ln and "— 종료하지 않음" in ln, ln)
    check("앱은 종료되지 않았다(같은 프로세스·뮤텍스 유지)", s5.app_mutex_exists() and s5.wait_app(timeout=2) == pid3)
    check("[지금 설치] 가 다시 보인다(쥔 파일로 재시도)", pg.hidden("upd-install") is False)
    kept = DATA / "updates" / "pcdeck-setup-0.4.0.exe"
    check("준비 파일은 updates\\ 에 남아 있다(.part 없음)", kept.exists() and not list((DATA / "updates").glob("*.part")))
    done_before = ctl.events_lines()
    reqs_before = sum(1 for ln in done_before if "dashboard-eval" in ln)  # noqa: F841
    # 목록 파일을 지워 다시 내려받으려 해도 못 받게 — 재시도가 쥔 파일로 가는지(다시 내려받지 않는지) 본다
    (SEAM / "pcdeck-setup-0.4.0.exe").unlink()
    ev1 = len(ctl.events_lines())
    pg.click("upd-install")
    ln2 = ctl.wait_event("update-install launch-failed", timeout=20, since=ev1)
    check("[지금 설치] 다시 → 같은 준비 파일로 다시 시작해 본다(다시 내려받지 않음 — 입구 파일이 없어도 같은 실패)", bool(ln2) and "version=0.4.0" in ln2, ln2)
    check("그래도 앱은 종료되지 않고 상태 글은 같은 이유", s5.app_mutex_exists() and pg.text("upd-status") == "설치기를 시작하지 못했습니다")
    check("설치기(0.4.0)·새 앱 프로세스가 생기지 않았다", not find_process_ids("pcdeck-setup-0.4.0.exe"))

    print("[8] 스위치 끔", flush=True)
    pg.click("in-update_check_enabled")
    okoff = pg.wait_pred("document.getElementById('in-update_check_enabled').checked === false", timeout=10)
    oka = pg.wait_pred("document.getElementById('st-update_check_enabled').textContent.indexOf('적용됨') === 0", timeout=15)
    check("스위치를 끄면 저장 → 본체가 반영하고 ack(적용됨)", okoff and oka, pg.text("st-update_check_enabled"))
    check("기록: setting-ack key=update_check_enabled effective=0", count_events("setting-ack key=update_check_enabled effective=0") >= 1)
    check("꺼지면 상태 글 '업데이트 확인이 꺼져 있습니다'·[지금 확인]·설치 단추 없음", pg.wait_text("upd-status", "업데이트 확인이 꺼져 있습니다", timeout=15)[0]
          and pg.ev("document.getElementById('upd-check').disabled") is True and pg.hidden("upd-install") is True)
    row = db_rows("SELECT value FROM settings WHERE setting_key='update_check_enabled'")
    check("설정 값 0 저장", row == [("0",)], row)
    check("대화상자 요소는 끝까지 0", pg.ev("document.querySelectorAll('dialog').length") == 0)
    return 0


if __name__ == "__main__":
    sys.exit(main())
