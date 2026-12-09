"""R2 실앱 시험 공통 도구 - Python 표준 라이브러리만. 64비트 Windows 전용.

- 시험 창 프로그램(`Fixtures`): core 시험 바이너리 `modes_real-*.exe` 의 사본을 `pcdeck-fixture-<동작>-...exe` 이름으로 띄운다.
  이름의 동작(`obey`·`dialog`·`ignore`·`nowindow`)대로 WM_CLOSE 에 반응하고, 정지 파일(`<이름>.stop`)을 보거나 60초가 지나면
  스스로 정상 종료한다. **이 도구는 프로세스를 강제로 끝내지 않는다.**
- 안전 장치: 모드를 적용하기 전에 미리보기 대상이 전부 이 도구가 띄운 시험 창 프로그램인지(`targets_are_fixtures`) 확인한다.
- 대시보드 조작(`Dash`): 시험 모드 제어 명령 `dashboard eval <JS>` 로 페이지의 `PC.bridge.call` 을 부르고 결과를 events.log 에서 읽는다.

경로는 모두 이 파일 위치(저장소)와 %TEMP% 에서 계산한다 - 개인 경로·이름을 적지 않는다.
"""
import csv
import glob
import io
import json
import os
import pathlib
import shutil
import subprocess
import sys
import time

try:
    from tests.r2 import hygiene  # R-018: 시험 임시 폴더 정리 + 디스크 여유 하한
except ImportError:  # 이 파일이 tests 패키지 밖에서 직접 불릴 때(저장소 루트가 sys.path 에 없음)
    sys.path.insert(0, str(pathlib.Path(__file__).resolve().parents[2]))
    from tests.r2 import hygiene

REPO = pathlib.Path(__file__).resolve().parents[2]
TEMP = pathlib.Path(os.environ.get("TEMP", ".")).resolve()
PREFIX = "pcdeck-fixture-"
FIXTURE_ARGS = "fixture_entry --exact --ignored --test-threads=1 -q"
DETACHED = 0x00000008 | 0x00000200  # DETACHED_PROCESS | CREATE_NEW_PROCESS_GROUP
CLOSE_WARNING = "닫으면 저장하지 않은 작업이 사라질 수 있습니다"


def setup_utf8():
    sys.stdout.reconfigure(encoding="utf-8", errors="replace")
    sys.stderr.reconfigure(encoding="utf-8", errors="replace")


def stamp():
    return time.strftime("%Y%m%d-%H%M%S")


def release_exe():
    return REPO / "target" / "release" / "pcdeck.exe"


def under_temp(path):
    """시험 폴더는 %TEMP% 아래만 (운영 폴더·~/.claude 와 겹치지 않게 - 앱도 따로 거부한다)."""
    return str(pathlib.Path(path).resolve()).lower().startswith(str(TEMP).lower())


def pids_of(name):
    """그 실행 파일 이름으로 지금 도는 프로세스 번호들 (tasklist CSV)."""
    r = subprocess.run(["tasklist", "/FO", "CSV", "/NH", "/FI", f"IMAGENAME eq {name}"], capture_output=True)
    text = r.stdout.decode("utf-8", errors="replace")
    out = []
    for row in csv.reader(io.StringIO(text)):
        if len(row) >= 2 and row[0].lower() == name.lower():
            out.append(int(row[1]))
    return out


class Fixtures:
    """시험 창 프로그램. 사본은 %TEMP%\\pcdeck-r2-fixtures-<stamp>\\ 에 둔다. R-018: 이 실행이 새로 만든 폴더면 시험 창 프로그램이
    모두 끝난 뒤에(프로세스 끝의 atexit 또는 `cleanup()`) 정리한다 — 도는 중이면 지우지 않고 경고만(강제 종료 없음)."""

    def __init__(self, tag):
        self.tag = tag
        hygiene.require_free_disk(what="시험 창 프로그램 사본")
        self.dir = TEMP / f"pcdeck-r2-fixtures-{tag}"
        self.names = []
        hygiene.own_if_new(self.dir, alive=lambda: any(pids_of(n) for n in self.names))
        self.dir.mkdir(parents=True, exist_ok=True)
        found = glob.glob(str(REPO / "target" / "debug" / "deps" / "modes_real-*.exe"))
        if not found:
            raise SystemExit("시험 창 프로그램 원본이 없음: 먼저 `cargo test -p pcdeck-core --no-run` (target/debug/deps/modes_real-*.exe)")
        self.base = self.dir / "fixture-base.bin"
        shutil.copy(max(found, key=os.path.getmtime), self.base)
        self.seq = 0
        self.names = []

    def cleanup(self):
        """시험 창 프로그램이 모두 끝났으면 이 폴더를 지운다(R-018). 도는 중이면 지우지 않는다."""
        return hygiene.release(self.dir)

    def new_name(self, mode, n):
        self.seq += 1
        name = f"{PREFIX}{mode}-{n}-r2{self.tag.replace('-', '')}-{self.seq}.exe"
        shutil.copy(self.base, self.dir / name)
        self.names.append(name)
        return name

    def path(self, name):
        return str(self.dir / name)

    def launch(self, name, settle=0.8):
        """고아로 띄운다: 중간 파이썬이 띄우고 곧 끝난다(부모가 터미널이면 관계 보호에 걸린다 - 03 §3.3.1 자식·부모)."""
        exe = self.path(name)
        helper = ("import subprocess,sys;"
                  "subprocess.Popen(sys.argv[1:],creationflags=%d,close_fds=True,"
                  "stdin=subprocess.DEVNULL,stdout=subprocess.DEVNULL,stderr=subprocess.DEVNULL)" % DETACHED)
        subprocess.run([sys.executable, "-I", "-c", helper, exe] + FIXTURE_ARGS.split(" "), check=True)
        deadline = time.time() + 15
        while time.time() < deadline:
            pids = pids_of(name)
            if pids:
                time.sleep(settle)  # 창이 뜰 시간
                return pids
            time.sleep(0.2)
        raise SystemExit(f"시험 프로그램이 뜨지 않음: {name}")

    def stop(self, name):
        """정지 파일을 놓아 스스로 끝나게 한다. 다시 띄울 수 있게 정지 파일은 옆 폴더로 옮긴다(지우지 않음)."""
        stop = self.dir / (name[:-4] + ".stop")
        stop.write_text("stop", encoding="utf-8")
        deadline = time.time() + 10
        while pids_of(name) and time.time() < deadline:
            time.sleep(0.2)
        used = self.dir / "used-stops"
        used.mkdir(exist_ok=True)
        shutil.move(str(stop), str(used / f"{stop.name}.{time.time_ns()}"))
        return not pids_of(name)

    def stop_all(self):
        for n in self.names:
            if pids_of(n):
                self.stop(n)


def close_item(name, policy="relaunch", timeout=8000):
    """modes.save 의 닫기 항목. 다시 실행할 때 시험 프로그램이 같은 인자로 뜨도록 사용자 인자(F-02.12)를 준다."""
    d = {"item_type": "close_app", "exe_name": name, "restore_policy": policy, "close_timeout_ms": timeout}
    if policy in ("relaunch", "ask"):
        d["custom_args"] = FIXTURE_ARGS
    return d


def targets_are_fixtures(actions, allowed_pids):
    """IF-09 미리보기 `plan.actions` 중 실행할(pending) 대상이 전부 이 도구가 띄운 시험 창 프로그램인가.
    응답에는 번호가 없으므로 그 이름으로 지금 도는 프로세스가 모두 허용 번호인지 tasklist 로 본다. 반환 (참/거짓, 이름들)."""
    pend = [a for a in actions if a.get("status") == "pending"]
    names = []
    for a in pend:
        t = str(a.get("target", ""))
        names.append(t)
        if a.get("action_type") != "close_app":
            return False, names
        pids = pids_of(t)
        if not t.lower().startswith(PREFIX) or not pids or any(p not in allowed_pids for p in pids):
            return False, names
    return bool(pend), names


class Dash:
    """열린 대시보드 페이지를 시험 모드 제어 명령 `dashboard eval` 로 다룬다 (winlib.App 하나에 붙는다)."""

    def __init__(self, app):
        self.app = app

    def ev(self, js, timeout=15):
        n = len(self.app.events_lines())
        self.app.command("dashboard eval " + js, settle=0.2)
        ln = self.app.wait_event("dashboard-eval", timeout=timeout, since=n)
        if ln is None:
            return None
        raw = ln.split("result=", 1)[1] if "result=" in ln else ""
        raw = raw.rsplit(" ok=", 1)[0]
        try:
            v = json.loads(raw)
            return json.loads(v) if isinstance(v, str) and v and v[0] in "{[" else v
        except ValueError:
            return raw

    def start_call(self, cmd, args=None, timeout_ms=20000):
        """PC.bridge.call 을 시작만 하고 결과를 담을 window 변수 이름을 돌려준다(`result` 로 읽는다)."""
        key = "__c%d" % time.time_ns()
        a = "null" if args is None else json.dumps(args, ensure_ascii=True)
        self.ev("window.%s=null;window.%s_t0=performance.now();PC.bridge.call(%s,%s,%d).then("
                "function(v){window.%s=JSON.stringify({ok:v,ms:performance.now()-window.%s_t0})},"
                "function(e){window.%s=JSON.stringify({err:e,ms:performance.now()-window.%s_t0})});1"
                % (key, key, json.dumps(cmd), a, timeout_ms, key, key, key, key))
        return key

    def result(self, key, timeout=25):
        t0 = time.monotonic()
        while time.monotonic() - t0 < timeout:
            v = self.ev("window." + key)
            if isinstance(v, dict):
                return v
            time.sleep(0.3)
        return {"err": "timeout"}

    def call(self, cmd, args=None, timeout=25, timeout_ms=20000):
        """결과 = {"ok": …, "ms": 페이지에서 잰 왕복 ms} 또는 {"err": {code, message_ko}, "ms": …}."""
        return self.result(self.start_call(cmd, args, timeout_ms), timeout)

    def wait_js(self, js, want, timeout=30, interval=0.5):
        t0 = time.monotonic()
        last = None
        while time.monotonic() - t0 < timeout:
            last = self.ev(js)
            if last == want:
                return True, last
            time.sleep(interval)
        return False, last


class Checks:
    """PASS/FAIL 한 줄씩 + 결과 JSON."""

    def __init__(self):
        self.results = []

    def check(self, name, ok, detail=""):
        self.results.append({"name": name, "ok": bool(ok), "detail": str(detail)[:800]})
        print(("PASS " if ok else "FAIL ") + name + ((" :: " + str(detail)[:400]) if detail and not ok else ""), flush=True)
        return bool(ok)

    def summary(self):
        p = sum(1 for r in self.results if r["ok"])
        return p, len(self.results) - p


class ModeReq:
    """IF-09 제어 명령 `mode req` 도우미 — 대시보드와 같은 입구(`links::mode_request`)로 보내고 `mode-reply` 응답을 읽는다 (R2-T4).
    앱이 응답 전에 끝나면(시험용 중단 지점) 응답 없음 → `None`."""

    def __init__(self, app, base_id=900):
        self.app = app
        self.n = base_id

    def send(self, cmd, args):
        self.n += 1
        rid = self.n
        n0 = len(self.app.events_lines())
        self.app.command("mode req " + json.dumps({"v": 1, "id": rid, "cmd": cmd, "args": args}, ensure_ascii=False), settle=0.3)
        return rid, n0

    def __call__(self, cmd, args, timeout=40):
        rid, n0 = self.send(cmd, args)
        ln = self.app.wait_event(f"mode-reply id={rid} ", timeout=timeout, since=n0)
        return None if ln is None else json.loads(ln.split(" json=", 1)[1])
