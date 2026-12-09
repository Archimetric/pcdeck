"""R2-T3a 실앱 검증 드라이버 (시험 홈 %TEMP% 아래, --test-mode, 실제 마우스 없음 - 제어 명령·게시 메시지만).

안전 장치:
- 대상은 이 스크립트가 띄운 시험 창 프로그램(pcdeck-fixture-*.exe, 사본 이름이 매번 유일)뿐.
- 적용 전에 미리보기 대상 목록(mode-preview-ready targets)을 읽어, 모든 대상 이름이 pcdeck-fixture- 로 시작하고
  번호(pid)가 이 스크립트가 띄운 시험 프로그램 번호인지 확인한다. 아니면 [취소] 를 누르고 멈춘다.
- 자동 적용(카운트다운)은 미리보기를 거치지 않으므로, 트리거를 걸기 전에 IF-09 modes.preview 로 같은 확인을 한다.
- 시험 프로그램은 정지 파일(<exe>.stop)로 스스로 끝난다. 프로세스를 강제로 끝내지 않는다. pcdeck 는 quit 명령으로 끝낸다.

사용 (저장소 루트에서): python -I tests/r2/t3a_drive.py [main | crash | trigger | all]
    준비: `cargo build --release -p pcdeck` + `cargo test -p pcdeck-core --no-run`(시험 창 프로그램 원본 modes_real-*.exe)
    결과: %TEMP%/pcdeck-r2-t3a-result-<시각>.txt, 시험 홈 %TEMP%/pcdeck-r2-t3a-home-<시각>/

원본: R2-T3a 실행자의 임시 스크립트(scratchpad) — 경로를 저장소·%TEMP% 기준으로 바꾸고(시험 창 사본도 %TEMP% 아래),
공통 부분을 `tests/r2/common.py` 로 옮겼다. R2-T3c: 되돌리기 요약에서 물어보기 항목을 "물어봄" 으로 따로 센다.
"""

import json
import os
import pathlib
import sqlite3
import subprocess
import sys
import time

REPO = pathlib.Path(__file__).resolve().parents[2]
if str(REPO) not in sys.path:
    sys.path.insert(0, str(REPO))
from tests.r2 import common  # noqa: E402
from tests.r2.common import FIXTURE_ARGS, PREFIX, TEMP, pids_of  # noqa: E402

common.setup_utf8()

STAMP = common.stamp()
HOME = TEMP / f"pcdeck-r2-t3a-home-{STAMP}"
EXE = common.release_exe()
OUT = []


def say(*a):
    line = " ".join(str(x) for x in a)
    OUT.append(line)
    print(line, flush=True)


def check(cond, what):
    say(("OK   " if cond else "FAIL ") + what)
    if not cond:
        raise SystemExit(f"중단: {what}")


# ------------------------------------------------------------------ 시험 프로그램 (tests/r2/common.py)

Fixtures = common.Fixtures


# ------------------------------------------------------------------ 앱

class App:
    def __init__(self):
        self.proc = None
        self.pos = 0
        self.last_cmd = 0.0

    @property
    def log_path(self):
        return HOME / "events.log"

    def start(self):
        assert common.under_temp(HOME), "시험 홈은 %TEMP% 아래여야 한다"
        # R-018: 이 실행이 만든 시험 홈 — pcdeck 가 끝난 뒤 프로세스 끝(atexit)에 정리(도는 중이면 경고만). 시험 창 프로그램 사본은 Fixtures 가 맡는다
        common.hygiene.require_free_disk(what="R2 실앱 시험 홈")
        common.hygiene.own(HOME, alive=lambda: self.proc is not None and self.proc.poll() is None)
        HOME.mkdir(parents=True, exist_ok=True)
        env = dict(os.environ, PCDECK_HOME=str(HOME))
        self.pos = self.log_path.stat().st_size if self.log_path.exists() else 0
        self.proc = subprocess.Popen([str(EXE), "--test-mode", "--test-harness", "--no-hotkeys"], env=env,
                                     stdin=subprocess.DEVNULL, stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL)
        say("pcdeck pid", self.proc.pid, "home", HOME)
        self.wait("ready pid=", 20)
        self.wait("mode-engine started", 10)
        time.sleep(1.0)

    def lines(self):
        if not self.log_path.exists():
            return []
        with open(self.log_path, "rb") as f:
            f.seek(self.pos)
            data = f.read()
        return data.decode("utf-8", errors="replace").splitlines()

    def mark(self):
        self.pos = self.log_path.stat().st_size

    def wait(self, needle, timeout, after_mark=True):
        deadline = time.time() + timeout
        while time.time() < deadline:
            for l in self.lines():
                if needle in l:
                    return l
            if self.proc and self.proc.poll() is not None and needle not in ("exit",):
                break
            time.sleep(0.2)
        raise SystemExit(f"기다린 줄이 없음: {needle!r} (pcdeck exit={self.proc.poll() if self.proc else None})")

    def find_all(self, needle):
        return [l for l in self.lines() if needle in l]

    def cmd(self, text, settle=0.8):
        gap = 0.7 - (time.time() - self.last_cmd)
        if gap > 0:
            time.sleep(gap)
        ctrl = HOME / "control"
        ctrl.mkdir(exist_ok=True)
        tmp = ctrl / "command.txt.tmp"
        tmp.write_text(text + "\n", encoding="utf-8")
        os.replace(tmp, ctrl / "command.txt")
        self.last_cmd = time.time()
        time.sleep(settle)

    def req(self, rid, cmd, args):
        body = json.dumps({"v": 1, "id": rid, "cmd": cmd, "args": args}, ensure_ascii=False)
        self.cmd("mode req " + body)
        line = self.wait(f"mode-reply id={rid} ", 20)
        return json.loads(line.split(" json=", 1)[1])

    def dump(self):
        self.mark()
        self.cmd("dump", 1.0)
        return self.lines()

    def quit(self):
        self.cmd("quit", 0.2)
        try:
            code = self.proc.wait(30)
        except subprocess.TimeoutExpired:
            code = None
        say("pcdeck exit", code)
        return code


def wintext(lines, prefix):
    for l in lines:
        if prefix in l and "wintext=" in l:
            return l.split("wintext=", 1)[1]
    return None


item = common.close_item


def preview_targets_ok(line, allowed_pids):
    """mode-preview-ready ... targets=["close_app:<name>[pid,..]", ...] skipped=..."""
    t = line.split(" targets=", 1)[1].split(" skipped=", 1)[0]
    targets = json.loads(t)
    say("  미리보기 대상:", targets)
    for x in targets:
        kind, rest = x.split(":", 1)
        name, pids = rest.split("[", 1)
        pids = [int(p) for p in pids.rstrip("]").split(",") if p]
        if not name.lower().startswith(PREFIX) or not pids or any(p not in allowed_pids for p in pids):
            return False, targets
    return bool(targets), targets


def preview_json_targets_ok(reply, allowed_pids):
    """IF-09 modes.preview 응답의 plan.actions 중 pending 대상이 전부 내가 띄운 시험 창 프로그램인가."""
    ok = reply.get("ok") or {}
    return common.targets_are_fixtures(((ok.get("plan") or {}).get("actions")) or [], allowed_pids)


def db():
    return sqlite3.connect(f"file:{HOME / 'pcdeck.db'}?mode=ro", uri=True)


# ------------------------------------------------------------------ 시나리오

def scenario_main(app, fx):
    say("== 1. 패널 [수업] → 미리보기 → 적용 → 막대 → 되돌리기 (AC-06 실앱 경로 포함)")
    dlg = fx.new_name("dialog", 1)
    ob1 = fx.new_name("obey", 1)
    ob2 = fx.new_name("obey", 2)
    pids = []
    for n in (dlg, ob1, ob2):
        pids += fx.launch(n)
    say("  시험 프로그램:", dlg, ob1, ob2, "pids", pids)
    r = app.req(101, "modes.save", {"preset": {"name": "수업", "kind": "class", "items": [item(dlg), item(ob1), item(ob2, "ask")]}})
    check("ok" in r, f"modes.save 수업 → {r}")
    time.sleep(1.5)
    app.mark()
    app.cmd("panel open", 1.2)
    app.cmd("click panel 수업", 0.5)
    line = app.wait("mode-preview-ready", 15)
    ok, targets = preview_targets_ok(line, pids)
    lines = app.dump()
    say("  미리보기 창:", wintext(lines, "dump mode-card kind=Preview"))
    if not ok:
        app.cmd("click preview 취소")
        check(False, f"미리보기 대상이 시험 프로그램만이 아님: {targets}")
    check(len(targets) == 3, "미리보기 대상 = 시험 프로그램 3개뿐")
    app.mark()
    t0 = time.time()
    app.cmd("click preview 적용", 0.3)
    line = app.wait("mode-applied run=", 40)
    say("  적용 걸린 시간 %.1fs" % (time.time() - t0))
    say(" ", line[line.index("mode-applied"):])
    check("성공 2 · 거부 1 · 실패 0 · 건너뜀 0" in line, "결과 요약 성공 2 · 거부 1")
    check(dlg in line.split("attention=", 1)[1].split(" commit=")[0], "직접 확인 대상 = dialog 시험 프로그램 (AC-06)")
    time.sleep(1.0)
    check(bool(pids_of(dlg)), "저장 묻는 시험 프로그램은 살아 있음(강제 종료 없음)")
    check(not pids_of(ob1) and not pids_of(ob2), "바로 닫히는 시험 프로그램 2개는 닫힘")
    app.cmd("panel open", 0.8)  # 패널은 포인터가 밖에 1.5초 있으면 닫힌다 - 다시 연다
    app.cmd("panel pin", 0.5)
    lines = app.dump()
    bar = wintext(lines, "dump bar ")
    say("  막대:", bar)
    check(bar and "수업 모드 0분" in bar and "직접 확인" in bar and "확인을 기다립니다 (추정)" in bar, "막대 '수업 모드 N분' + 직접 확인")
    say("  결과 말풍선:", wintext(lines, "dump mode-card kind=Bubble"))
    panel = wintext(lines, "dump panel ")
    say("  패널:", panel)
    check(panel and "되돌리기" in panel, "패널 [되돌리기]")
    tray = [l for l in lines if "dump tray-menu" in l]
    say("  트레이:", tray[0] if tray else None)
    check(tray and "모드 되돌리기" in tray[0] and "작업 모드: 수업 모드" in tray[0], "트레이 활성 모드 + 모드 되돌리기")
    app.cmd("click bubble 닫기")
    app.cmd("panel close", 0.5)
    # 발표 모드: 막대·패널의 프로그램 이름이 가려지는지
    app.cmd("presentation toggle", 1.0)
    lines = app.dump()
    bar = wintext(lines, "dump bar ")
    say("  막대(발표 모드):", bar)
    check(bar and dlg not in bar and "●●●" in bar, "발표 모드: 직접 확인 문장의 프로그램 이름 ●●●")
    app.cmd("presentation toggle", 1.0)
    # 되돌리기 (패널 버튼)
    fx.stop(dlg)  # 대화상자가 떠 있는 시험 프로그램은 정지 파일로 스스로 끝낸다
    app.cmd("panel open", 1.0)
    app.mark()
    app.cmd("click panel 되돌리기", 0.3)
    line = app.wait("mode-reverted run=", 40)
    say(" ", line[line.index("mode-reverted"):])
    check("restore_note=Some" in line and "leftover=0" in line, "되돌리기 요약 + restore_note (obey-1 다시 실행)")
    # R2-T3c: 실제로 다시 실행한 obey-1 만 성공, 물어보기로 남긴 obey-2 는 "물어봄", 거부됐던 dialog 는 건너뜀
    check('summary="성공 1 · 거부 0 · 실패 0 · 건너뜀 1 · 물어봄 1"' in line, "되돌리기 요약: 성공 1 · 건너뜀 1 · 물어봄 1 (예전 결함: 성공 2)")
    check("ask_user=[" in line and "ask_user=[]" not in line, "복원 정책 ask 항목이 남음")
    time.sleep(1.5)
    check(bool(pids_of(ob1)), "obey-1 다시 실행됨")
    lines = app.dump()
    say("  결과 말풍선:", wintext(lines, "dump mode-card kind=Bubble"))
    app.cmd("click bubble 닫기", 1.0)
    lines = app.dump()
    ask = wintext(lines, "dump mode-card kind=Bubble")
    say("  다시 실행 묻기:", ask)
    check(ask and "다시 실행할까요" in ask, "ask_user 말풍선 [다시 실행]/[건너뛰기]")
    app.mark()
    app.cmd("click bubble 다시 실행", 0.3)
    line = app.wait("mode-relaunch action=", 15)
    say(" ", line[line.index("mode-relaunch"):])
    time.sleep(1.5)
    check(bool(pids_of(ob2)), "obey-2 [다시 실행] 으로 실행됨 (modes.relaunch)")
    lines = app.dump()
    bar = wintext(lines, "dump bar ")
    say("  막대(되돌린 뒤):", bar)
    check(bar and "모드" not in bar.replace("발표 모드", ""), "막대에서 모드 자리 사라짐")
    app.cmd("click bubble 닫기", 0.5)
    fx.stop_all()


def scenario_crash(app, fx):
    say("== 2. 적용 중 강제 중단 주입 → 재시작 → 복구 말풍선 → 되돌리기 (AC-08 실앱 경로)")
    ob1 = fx.new_name("obey", 3)
    ob2 = fx.new_name("obey", 4)
    pids = fx.launch(ob1) + fx.launch(ob2)
    r = app.req(201, "modes.save", {"preset": {"name": "녹화", "kind": "record", "items": [item(ob1), item(ob2)]}})
    check("ok" in r, f"modes.save 녹화 → {r}")
    time.sleep(1.5)
    app.cmd("mode crashat AfterActionRecorded(1)")
    app.mark()
    app.cmd("panel open", 1.2)
    app.cmd("click panel 녹화", 0.5)
    line = app.wait("mode-preview-ready", 15)
    ok, targets = preview_targets_ok(line, pids)
    if not ok:
        app.cmd("click preview 취소")
        check(False, f"미리보기 대상이 시험 프로그램만이 아님: {targets}")
    app.cmd("click preview 적용", 0.3)
    code = app.proc.wait(30)
    check(code == 87, f"엔진 경계 AfterActionRecorded(1) 에서 pcdeck 가 스스로 끝남 (exit {code})")
    check(not pids_of(ob1) and bool(pids_of(ob2)), "첫 동작(obey-3 닫기)만 끝난 반쯤 적용 상태")
    c = db()
    run = c.execute("SELECT id,state,recovered_at_ms FROM mode_runs ORDER BY id DESC LIMIT 1").fetchone()
    acts = c.execute("SELECT seq,status,reason FROM mode_run_actions WHERE run_id=? ORDER BY seq", (run[0],)).fetchall()
    c.close()
    say("  DB 중단 직후:", run, acts)
    check(run[1] == "applying", "mode_runs.state = applying 로 남음")
    app.start()
    line = app.wait("mode-recovery items=", 15)
    say(" ", line[line.index("mode-recovery"):])
    time.sleep(1.0)
    lines = app.dump()
    rb = wintext(lines, "dump mode-card kind=Bubble")
    say("  복구 말풍선:", rb)
    check(rb and "진행 중이던 모드가 있습니다" in rb and "되돌리기" in rb and "그대로 두기" in rb, "복구 안내 [되돌리기]/[그대로 두기]")
    say("  막대:", wintext(lines, "dump bar "))
    app.mark()
    app.cmd("click bubble 되돌리기", 0.3)
    line = app.wait("mode-reverted run=", 40)
    say(" ", line[line.index("mode-reverted"):])
    time.sleep(1.5)
    c = db()
    run2 = c.execute("SELECT id,state,recovered_at_ms,reverted_at_ms FROM mode_runs WHERE id=?", (run[0],)).fetchone()
    acts = c.execute("SELECT seq,status,reason FROM mode_run_actions WHERE run_id=? ORDER BY seq", (run[0],)).fetchall()
    c.close()
    say("  DB 되돌린 뒤:", run2, acts)
    check(run2[1] == "reverted", "state = reverted")
    check(run2[2] is not None, "recovered_at_ms 기록 (AC-08)")
    check(bool(pids_of(ob1)), "닫혔던 obey-3 다시 실행됨")
    app.cmd("click bubble 닫기", 0.5)
    fx.stop_all()


def scenario_trigger(app, fx):
    say("== 3. 지정 프로그램 시작 트리거: 알림만 + 10초 카운트다운 [취소] / 자동 적용 / 종료 시 해제 (AC-10 실앱 경로)")
    trig = fx.new_name("obey", 9)
    x = fx.new_name("obey", 5)
    y = fx.new_name("obey", 6)
    pids = fx.launch(x) + fx.launch(y)
    ra = app.req(301, "modes.save", {"preset": {"name": "트리거 알림", "kind": "custom", "auto_apply": False,
                                               "triggers": [{"type": "process_started", "param": trig}], "items": [item(x)]}})
    rb = app.req(302, "modes.save", {"preset": {"name": "트리거 자동", "kind": "custom", "auto_apply": True, "countdown_sec": 10,
                                               "triggers": [{"type": "process_started", "param": trig}], "items": [item(y)]}})
    check("ok" in ra and "ok" in rb, f"트리거 모드 2개 저장 {ra} {rb}")
    id_b = rb["ok"]["id"]
    pv = app.req(303, "modes.preview", {"preset_id": id_b})
    ok, names = preview_json_targets_ok(pv, pids)
    say("  자동 모드 미리보기 대상:", names)
    check(ok and names == [y], "자동 적용 모드의 대상 = 시험 프로그램 y 하나뿐 (미리 확인)")
    app.wait("mode-trigger-watch names=", 10)
    time.sleep(3.0)  # 감시가 한 번 돌아 '없음' 을 기록하게
    # (a) 시작 → 카운트다운 → [취소]
    app.mark()
    fx.launch(trig)
    line = app.wait("mode-bubble-shown kind=countdown", 10)
    time.sleep(2.2)
    lines = app.dump()
    cd = wintext(lines, "dump mode-card kind=Bubble")
    say("  카운트다운:", cd)
    check(cd and "초 뒤 트리거 자동 모드를 적용합니다" in cd and "취소" in cd, "10초 카운트다운 말풍선 [취소]")
    app.mark()
    app.cmd("click bubble 취소", 0.3)
    app.wait("mode-countdown-cancelled", 10)
    time.sleep(1.0)
    lines = app.dump()
    nb = wintext(lines, "dump mode-card kind=Bubble")
    say("  알림만:", nb)
    check(nb and "트리거 알림 모드를 켤까요?" in nb and "켜기" in nb and "나중에" in nb, "auto_apply=0 모드는 알림만 [켜기]/[나중에]")
    time.sleep(10.0)  # 원래 카운트다운이 끝났을 시간 + 여유
    check(not app.find_all("mode-apply-start"), "카운트다운 [취소] 뒤 적용되지 않음, 알림만 모드도 적용되지 않음")
    check(bool(pids_of(y)) and bool(pids_of(x)), "x·y 그대로 살아 있음")
    c = db()
    ev = c.execute("SELECT COUNT(*) FROM event_log WHERE kind='countdown_cancelled'").fetchone()[0]
    c.close()
    check(ev >= 1, f"event_log countdown_cancelled 기록 ({ev})")
    app.cmd("click bubble 나중에", 0.5)
    fx.stop(trig)
    time.sleep(3.0)
    # (b) 다시 시작 → 카운트다운 끝까지 → 자동 적용 → 트리거 종료 → 해제 카운트다운 → 자동 해제
    app.mark()
    fx.launch(trig)
    app.wait("mode-bubble-shown kind=countdown", 10)
    line = app.wait("mode-applied run=", 25)
    say(" ", line[line.index("mode-applied"):])
    check("성공 1" in line, "카운트다운 끝 → 자동 적용 (trigger=auto)")
    time.sleep(1.0)
    check(not pids_of(y) and bool(pids_of(x)), "y 만 닫힘 (알림만 모드의 x 는 그대로)")
    c = db()
    run = c.execute("SELECT id,trigger_source,auto_applied,state FROM mode_runs ORDER BY id DESC LIMIT 1").fetchone()
    c.close()
    say("  실행:", run)
    check(run[1] == "auto" and run[3] == "active", "trigger_source=auto, active")
    app.cmd("click bubble 나중에", 0.3)  # 알림만 모드의 말풍선이 떠 있으면 닫는다(없으면 command-error)
    app.cmd("click bubble 닫기", 0.3)
    app.mark()
    fx.stop(trig)
    line = app.wait("mode-release-decision", 10)
    say(" ", line[line.index("mode-release-decision"):])
    app.wait("mode-bubble-shown kind=countdown", 10)
    lines = app.dump()
    say("  해제 카운트다운:", wintext(lines, "dump mode-card kind=Bubble"))
    line = app.wait("mode-reverted run=", 25)
    say(" ", line[line.index("mode-reverted"):])
    time.sleep(1.5)
    check(bool(pids_of(y)), "자동 해제 → y 다시 실행 (F-02.16)")
    fx.stop_all()


def main():
    which = sys.argv[1] if len(sys.argv) > 1 else "all"
    check(EXE.exists(), f"release 실행 파일 {EXE}")
    fx = Fixtures("t3a-" + STAMP)
    app = App()
    try:
        app.start()
        if which in ("main", "all"):
            scenario_main(app, fx)
        if which in ("crash", "all"):
            scenario_crash(app, fx)
        if which in ("trigger", "all"):
            scenario_trigger(app, fx)
        lines = app.dump()
        for l in lines:
            if "dump modes " in l or "dump bar " in l:
                say("  ", l[l.index("dump"):][:600])
        app.quit()
    finally:
        try:
            fx.stop_all()
        except Exception as e:  # noqa
            say("stop_all error", e)
        if app.proc and app.proc.poll() is None:
            say("pcdeck 가 아직 실행 중 — quit 명령을 다시 보냄")
            app.cmd("quit", 0.2)
            try:
                app.proc.wait(20)
            except subprocess.TimeoutExpired:
                say("pcdeck 가 끝나지 않음 pid", app.proc.pid)
        (TEMP / f"pcdeck-r2-t3a-result-{STAMP}.txt").write_text("\n".join(OUT), encoding="utf-8")
        say("home", HOME)


if __name__ == "__main__":
    main()
