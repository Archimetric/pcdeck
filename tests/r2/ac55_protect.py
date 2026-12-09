"""R2-T4 AC-55 (작업 모드 편집·적용 부분) 실앱 시험 — 보호 목록 §3.3.1 ⓐ **모든 이름**의 더미를 띄운 채 release 실앱을 다룬다.

  python -I tests/r2/ac55_protect.py [--exe <pcdeck.exe>] [--out <결과.json>]
    준비: `cargo build --release -p pcdeck` + `cargo test -p pcdeck-core --no-run`(더미 원본 target/debug/deps/protect-*.exe)

더미 방식 = `crates/pcdeck-core/tests/protect.rs` 의 `real_dummies_ac55_protection` 과 같다(그 시험의 `dummy_entry` 를 파이썬이 띄운다):
  - §3.3.1 표(문서에서 읽는다 — 손으로 고른 일부가 아님)의 ⓐ 이름마다 그 이름의 더미 1개
  - 이름 모를 녹음 더미(`fake-recorder.exe`, 기본 마이크 캡처 스트림을 연다 — 데이터는 읽지 않음)
  - claude.exe 더미 → node.exe 더미, CLAUDE.EXE 더미 → 이름 모를 자식(`mcp-worker.exe`), 그것들을 품은 이름 모를 부모(`tool-host-*.exe`)
  - "IDE" 더미(`fake-ide.exe`) → 터미널 더미(`pwsh.exe`)
  - 비보호 더미 3개(`r2plain-*.exe`, 대조군)
더미는 창이 없는 프로세스다. 이 시험이 띄운 것만 표준 입력을 닫아 스스로 끝나게 한다(강제 종료 없음, 더미 수명 상한 120초).

본 시험이 보는 것:
  1. 편집 후보(`modes.candidates`·편집 화면 DOM): 보호 더미(이름·행동·자식·부모)가 선택 가능한 행으로 없고, 대조군은 있다.
  2. 모드 저장(편집 화면 수동 추가·IF-09 `modes.save`): 모든 보호 이름·관계·행동 더미 → 거부, DB 행 0.
  3. DB 에 보호 더미를 직접 넣은 모드 → 미리보기에서 보호 행은 실행 대상 아님, 적용 → `PROTECTED_TARGET` 거부, 더미 전부 생존.
안전 장치: 적용 전 미리보기의 실행(pending) 대상이 **이 시험이 띄운 비보호 더미뿐**인지 확인하고 아니면 적용하지 않고 멈춘다.
이 PC 에서 실제로 돌고 있는 프로그램의 이름(사용자의 프로그램)은 DB 직접 삽입에서 뺀다(편집 거부 시험에는 포함).
실제 마우스를 쓰지 않는다(대시보드는 `dashboard eval`).
"""
import argparse
import csv
import glob
import io
import json
import os
import pathlib
import queue
import re
import shutil
import sqlite3
import subprocess
import sys
import threading
import time

REPO = pathlib.Path(__file__).resolve().parents[2]
if str(REPO) not in sys.path:
    sys.path.insert(0, str(REPO))
from tests.r1 import winlib  # noqa: E402
from tests.r1.winlib import App  # noqa: E402
from tests.r2 import common  # noqa: E402
from tests.r2.common import TEMP, Checks, Dash, release_exe, stamp  # noqa: E402

common.setup_utf8()
C = Checks()
check = C.check

MODE_ENV, PLAN_ENV = "PCDECK_PROTECT_DUMMY", "PCDECK_PROTECT_PLAN"
READY = "PCDECK_DUMMY ready"
DUMMY_ARGS = ["dummy_entry", "--exact", "--ignored", "--nocapture", "--test-threads=1"]
PLAIN = ["r2plain-one.exe", "r2plain-two.exe", "r2plain-parent.exe", "r2plain-kid.exe"]
UNIQUE_PROTECTED = ["fake-recorder.exe", "mcp-worker.exe", "tool-host-a.exe", "tool-host-b.exe", "fake-ide.exe"]

ROWS_JS = ("JSON.stringify({rows:Array.from(document.querySelectorAll('#ed-rows .cand-row')).map(function(r){"
           "var c=r.querySelector('input[type=checkbox]');return {exe:r.dataset.exe,skipped:r.classList.contains('skipped'),"
           "box:!!c,checked:c?c.checked:null,disabled:c?c.disabled:null,t:r.textContent.slice(0,200)};}),"
           "checkedAll:document.querySelectorAll('#modes-edit-view input[type=checkbox]:checked').length,"
           "h4:Array.from(document.querySelectorAll('#ed-rows h4')).map(function(h){return h.textContent;}),"
           "hidden:document.getElementById('ed-hidden').textContent,load:document.getElementById('ed-load').textContent})")


def table_names():
    """03 §3.3.1 표의 ⓐ 이름 행 전부 (코드가 아니라 문서에서 읽는다)."""
    doc = (REPO / "docs" / "plan" / "03-features.md").read_text(encoding="utf-8")
    seg = doc.split("#### 3.3.1", 1)[1].split("**브라우저 주의**", 1)[0]
    out = []
    for line in seg.splitlines():
        if line.startswith("| ⓐ 이름"):
            for n in re.findall(r"`([^`]+\.exe)`", line):
                if n not in out:
                    out.append(n)
    return out


def all_procs():
    """지금 도는 프로세스 {이름(소문자): [pid…]} — tasklist 한 번."""
    r = subprocess.run(["tasklist", "/FO", "CSV", "/NH"], capture_output=True)
    out = {}
    for row in csv.reader(io.StringIO(r.stdout.decode("utf-8", errors="replace"))):
        if len(row) >= 2 and row[1].isdigit():
            out.setdefault(row[0].lower(), []).append(int(row[1]))
    return out


def place(root, idx, name, src):
    sub = root / f"{idx:02d}"
    sub.mkdir(parents=True, exist_ok=True)
    dst = sub / name
    try:
        os.link(src, dst)
    except OSError:
        shutil.copy2(src, dst)
    return dst


class Dummies:
    """protect.rs `launch` 의 파이썬판. 표준 입력을 쥐고 있다가 닫으면 더미들이 스스로 끝난다."""

    def __init__(self, tag, branches, ballast_mib=0):
        found = [p for p in glob.glob(str(REPO / "target" / "debug" / "deps" / "protect-*.exe"))]
        if not found:
            raise SystemExit("더미 원본이 없음: 먼저 `cargo test -p pcdeck-core --no-run` (target/debug/deps/protect-*.exe)")
        src = max(found, key=os.path.getmtime)
        self.root = TEMP / f"pcdeck-r2-ac55-dummies-{tag}"
        self.proc = None
        self.ready = []
        # R-018: 이 실행이 새로 만든 더미 폴더 — 더미(실행기 포함)가 모두 끝난 뒤에만 지운다(`cleanup()`, 안 부르면 프로세스 끝 atexit)
        common.hygiene.own_if_new(self.root, alive=self._running)
        idx, plan, self.expected = 0, "", 0
        for br in branches:
            chain = []
            for name, mode in br:
                chain.append(f"{place(self.root, idx, name, src)}|{mode}")
                idx += 1
                self.expected += 1
            plan += ";".join(chain) + "#"
        launcher = place(self.root, idx, "r2launcher.exe", src)
        env = dict(os.environ, **{MODE_ENV: "launch", PLAN_ENV: plan})
        if ballast_mib:
            env["PCDECK_PROTECT_BALLAST_MIB"] = str(ballast_mib)  # 커밋만 잡는다 — 더미가 "무거운 프로그램" 처럼 후보 상위 50 에 들게
        self.proc = subprocess.Popen([str(launcher), *DUMMY_ARGS], env=env, stdin=subprocess.PIPE, stdout=subprocess.PIPE,
                                     stderr=subprocess.DEVNULL)
        self.q = queue.Queue()
        threading.Thread(target=self._pump, daemon=True).start()
        self.ready = []
        self.t0 = None

    def _running(self):
        """실행기나 더미가 아직 도는가(이 폴더의 실행 파일을 쓰고 있는가)."""
        if self.proc is not None and self.proc.poll() is None:
            return True
        pids = {r["pid"] for r in self.ready}
        return bool(pids & {p for ps in all_procs().values() for p in ps})

    def cleanup(self):
        """더미가 모두 끝났으면 이 폴더를 지운다(R-018). 도는 중이면 지우지 않고 경고만."""
        return common.hygiene.release(self.root)

    def _pump(self):
        for raw in self.proc.stdout:
            self.q.put(raw.decode("utf-8", errors="replace").rstrip())

    def wait_ready(self, timeout=60):
        deadline = time.monotonic() + timeout
        while len(self.ready) < self.expected and time.monotonic() < deadline:
            try:
                line = self.q.get(timeout=1)
            except queue.Empty:
                continue
            if READY in line:
                rest = line[line.index(READY) + len(READY):]
                f = {k: v for k, v in (w.split("=", 1) for w in rest.split() if "=" in w)}
                self.ready.append({"pid": int(f["pid"]), "name": f["name"], "status": f.get("status", "")})
        self.t0 = time.monotonic()
        return len(self.ready) == self.expected

    def age(self):
        return None if self.t0 is None else time.monotonic() - self.t0

    def stop(self):
        """표준 입력을 닫아 더미가 스스로 끝나게 한다. 남은 번호를 돌려준다."""
        try:
            self.proc.stdin.close()
        except OSError:
            pass
        pids = {r["pid"] for r in self.ready}
        deadline = time.monotonic() + 30
        left = set()
        while time.monotonic() < deadline:
            live = {p for ps in all_procs().values() for p in ps}
            left = pids & live
            if not left:
                break
            time.sleep(0.5)
        return sorted(left)


def db_rows(app, sql, args=()):
    con = sqlite3.connect("file:%s?mode=ro" % (app.home / "pcdeck.db").as_posix(), uri=True)
    try:
        return con.execute(sql, args).fetchall()
    finally:
        con.close()


def main(exe, out):
    report = {}
    names = table_names()
    report["table_names"] = names
    report["table_name_count"] = len(names)
    check("표 §3.3.1 ⓐ 이름을 문서에서 읽음 (20개: Claude 1·Node 1·터미널 10·화상회의 5·녹화 3)", len(names) >= 20, len(names))

    # 사전 조건: 같은 이름의 더미가 이미 돌고 있지 않다 + 이 PC 의 진짜 프로그램 이름 목록
    before = all_procs()
    leftovers = [n for n in PLAIN + UNIQUE_PROTECTED if n.lower() in before]
    if not check("사전: 이전 시험 더미가 남아 있지 않음", not leftovers, leftovers):
        return 2
    real_running = sorted(n for n in names if n.lower() in before)
    report["real_programs_running_with_protected_names"] = real_running  # 사용자의 진짜 프로그램 — DB 직접 삽입에서 제외
    idle = winlib.user_idle_seconds()
    report["user_idle_s_at_start"] = round(idle)

    branches = [[(n, "idle")] for n in names]
    branches.append([("fake-recorder.exe", "capture")])
    branches.append([("tool-host-a.exe", "idle"), ("claude.exe", "idle"), ("node.exe", "idle")])
    branches.append([("tool-host-b.exe", "idle"), ("CLAUDE.EXE", "idle"), ("mcp-worker.exe", "idle")])
    branches.append([("fake-ide.exe", "idle"), ("pwsh.exe", "idle")])
    branches.append([("r2plain-one.exe", "idle")])
    branches.append([("r2plain-two.exe", "idle")])
    branches.append([("r2plain-parent.exe", "idle"), ("r2plain-kid.exe", "idle")])

    app = App(exe, "r2-ac55", ["--no-hotkeys"]).start()
    dash = Dash(app)
    dum = None
    try:
        report["home_under_temp"] = common.under_temp(app.home)
        app.command("dashboard open modes", settle=0.5)
        check("대시보드 열림", app.wait_event("dashboard-page-loaded", timeout=20) is not None)
        ok, _ = dash.wait_js("document.querySelectorAll('#modes-list .mode-row').length>=3", True, timeout=30)
        check("작업 모드 탭", ok)

        # ---- 더미 띄우기 (후보 상위 50 에 들도록 커밋 자리 채우기 크기를 지금 후보 분포에서 정한다) ----
        pre = dash.call("modes.candidates", {"limit": 50}, timeout=40).get("ok", {}).get("candidates", [])
        n_dummy_names = len({n.lower() for b in branches for n, _ in b})
        rank = max(0, 50 - n_dummy_names - 3)  # 더미 이름 수만큼 자리를 비우고 여유 3
        base_mib = (pre[rank]["commit_bytes"] >> 20) if len(pre) > rank else 1
        ballast = min(max(base_mib + 2, 8), 400)
        report["ballast_mib_per_dummy"] = ballast
        report["pre_candidates_commit_mib_at_rank"] = base_mib
        total_mib = ballast * sum(len(b) for b in branches)
        report["ballast_total_commit_mib"] = total_mib
        print("  자리 채우기: 더미마다 커밋 %d MiB (합 %d MiB, 작업 집합은 늘지 않음)" % (ballast, total_mib), flush=True)
        if total_mib > 6000:
            check("자리 채우기 합이 6 GiB 이하 (PC 보호)", False, total_mib)
            return 2
        dum = Dummies(stamp(), branches, ballast)
        ready = dum.wait_ready(60)
        report["dummies_ready"] = len(dum.ready)
        if not check("더미 %d개 준비 (표 이름 %d + 녹음 1 + 사슬 6 + IDE 2 + 대조군 4)" % (dum.expected, len(names)), ready,
                     "%d/%d" % (len(dum.ready), dum.expected)):
            return 2
        mine = {r["pid"] for r in dum.ready}
        rec = next(r for r in dum.ready if r["name"] == "fake-recorder.exe")
        report["fake_recorder_status"] = rec["status"]
        time.sleep(2.0)

        # ---- 1. 편집 후보 (IF-09 modes.candidates, limit 50 = 편집 화면과 같은 요청) ----
        cand = dash.call("modes.candidates", {"limit": 50}, timeout=40)
        rows = cand.get("ok", {}).get("candidates", [])
        by = {c["exe_name"].lower(): c for c in rows}
        check("modes.candidates 응답 50줄", len(rows) == 50, len(rows))
        want_protected = [n for n in names] + UNIQUE_PROTECTED
        present = [n for n in want_protected if n.lower() in by]
        report["candidates_present_protected"] = present
        report["candidates_missing_from_top50"] = [n for n in want_protected if n.lower() not in by]
        check("보호 더미 이름 전부가 후보 상위 50 안에 있음 (없으면 아래 검사가 공허) — 표 이름 %d + 이름 모를 더미 %d" % (len(names), len(UNIQUE_PROTECTED)),
              not report["candidates_missing_from_top50"],
              "%d/%d, 빠짐 %s" % (len(present), len(want_protected), report["candidates_missing_from_top50"][:8]))
        flagged = [n for n in present if by[n.lower()].get("protected")]
        check("보이는 보호 더미 전부에 보호 표시가 붙음", flagged == present, [n for n in present if n not in flagged])
        report["candidate_protected_reason_samples"] = {n: by[n.lower()]["protected"] for n in
                                                          ["claude.exe", "node.exe", "Zoom.exe", "mcp-worker.exe", "fake-ide.exe",
                                                           "tool-host-a.exe", "fake-recorder.exe"] if n.lower() in by}
        plain_seen = [n for n in PLAIN if n.lower() in by]
        report["candidates_control_present"] = plain_seen
        check("대조군(비보호 더미 4개)은 후보에 있고 보호 표시가 없음", len(plain_seen) == 4 and all(not by[n.lower()]["protected"] for n in plain_seen), plain_seen)

        # ---- 1b. 편집 화면 DOM ----
        dash.ev("PC.main.show('modes');1")
        dash.ev("document.getElementById('btn-mode-new').click();1")
        ok, _ = dash.wait_js("document.getElementById('ed-load')?document.getElementById('ed-load').textContent:'x'", "", timeout=40)
        check("편집 화면 후보 불러옴", ok)
        d = dash.ev(ROWS_JS)
        report["edit_dom_rows"] = len(d["rows"])
        report["edit_dom_hidden_text"] = d["hidden"]
        prot_keys = {n.lower() for n in want_protected}
        # 보호 이유가 '지금 회의·녹음 중' 처럼 일시적인 것은 조용히 빼지 않고 이유와 함께 보인다(03 §3.3.1 브라우저 주의) — 그 행은 체크 상자가 없어야 한다.
        leaked = sorted({r["exe"] for r in d["rows"] if r["exe"].lower() in prot_keys and r["box"]})
        shown = [r for r in d["rows"] if r["exe"].lower() in prot_keys and not r["box"]]
        report["edit_dom_protected_rows_shown_as_skipped"] = [{"exe": r["exe"], "skipped": r["skipped"], "text": r["t"][:120]} for r in shown]
        check("편집 화면: 보호 더미(이름·행동·자식·부모)가 선택 가능한 후보 행으로 없음", not leaked, leaked)
        check("편집 화면: 이유와 함께 보이는 보호 행은 건너뜀 표시 + 체크 상자 없음", all(r["skipped"] for r in shown), shown)
        check("편집 화면: '보호 목록에 있어 후보에서 뺀 프로그램' 개수가 표시됨", "보호 목록에 있어 후보에서 뺀 프로그램" in d["hidden"], d["hidden"])
        pickable = [r for r in d["rows"] if r["box"]]
        check("편집 화면: 미리 체크된 항목 0", d["checkedAll"] == 0, d["checkedAll"])
        starters = [r["exe"] for r in pickable[:5]] if d["h4"] and d["h4"][0] == "시작용 제안" else []
        check("편집 화면: 시작용 제안에 보호 더미 없음", not [s for s in starters if s.lower() in prot_keys], starters)
        ctl = [r for r in d["rows"] if r["exe"].lower() in {p.lower() for p in PLAIN} and r["box"]]
        check("편집 화면: 대조군 더미 4개는 선택 가능한 행으로 나타남", len(ctl) == 4, [r["exe"] for r in ctl])
        # 수동 추가 시도 (사용자 진입점): 대표 이름들
        manual = {}
        for n in ["claude.exe", "node.exe", "Zoom.exe", "obs64.exe", "mcp-worker.exe", "fake-ide.exe", "fake-recorder.exe", "tool-host-a.exe"]:
            dash.ev("document.getElementById('ed-name').value='ac55-manual';document.getElementById('ed-add-name').value=%s;"
                    "document.getElementById('ed-add-btn').click();1" % json.dumps(n))
            time.sleep(0.4)
            msg = dash.ev("document.getElementById('ed-msg').hidden+'|'+document.getElementById('ed-msg').textContent")
            sel = dash.ev("document.querySelectorAll('#ed-rows .cand-check:checked').length")
            manual[n] = {"msg": str(msg)[:160], "checked_after": sel}
        report["manual_add"] = manual
        refused_now = [n for n, m in manual.items() if str(m["msg"]).startswith("false|") and "보호 목록" in str(m["msg"]) and m["checked_after"] == 0]
        check("편집 화면: 보호 더미 이름 %d개를 직접 추가하려 하면 그 자리에서 거부 + 이유 표시 + 선택 0" % len(manual), len(refused_now) == len(manual),
              {n: m for n, m in manual.items() if n not in refused_now})
        # 화면이 못 막은 선택이 남아 있으면 저장을 눌러 본체가 거부하는지 본다 (남은 선택이 없으면 그대로 통과)
        dash.ev("document.getElementById('ed-save').click();1")
        time.sleep(1.5)
        saved_msg = dash.ev("document.getElementById('ed-msg').textContent")
        report["manual_add_save_msg"] = saved_msg
        n_p = db_rows(app, "select count(*) from mode_presets")[0][0]
        n_i = db_rows(app, "select count(*) from mode_preset_items")[0][0]
        check("편집 화면: 어떤 경로로도 DB 에 모드 항목 0 (이름만 쓰고 저장한 빈 모드는 1개 생길 수 있음)", n_i == 0 and n_p <= 1, (n_p, n_i, saved_msg))
        dash.ev("(function(){var b=document.getElementById('ed-cancel');if(b)b.click();return 1;})()")

        # ---- 2. 저장 거부: 모든 보호 이름·관계·행동 더미 (IF-09 modes.save, 페이지 안에서 연달아) ----
        targets = list(dict.fromkeys(want_protected))
        t0 = time.monotonic()
        js = ("window.__sv=null;(async function(){var out=[];var names=%s;for(var i=0;i<names.length;i++){var n=names[i];try{"
              "var r=await PC.bridge.call('modes.save',{preset:{name:'ac55-'+i,kind:'custom',items:[{item_type:'close_app',exe_name:n,"
              "restore_policy:'none'}]}},30000);out.push({n:n,ok:r});}catch(e){out.push({n:n,err:e});}}"
              "window.__sv=JSON.stringify(out);})();1" % json.dumps(targets))
        dash.ev(js)
        res = None
        while time.monotonic() - t0 < 100:
            res = dash.ev("window.__sv")
            if isinstance(res, list):
                break
            time.sleep(1.0)
        took = time.monotonic() - t0
        report["save_reject_seconds"] = round(took, 1)
        if not check("보호 이름 %d개 저장 시도가 끝남" % len(targets), isinstance(res, list), "timeout"):
            return 2
        accepted = [r["n"] for r in res if "ok" in r]
        rejected = [r for r in res if "err" in r]
        codes = sorted({r["err"].get("code") for r in rejected})
        report["save_reject_codes"] = codes
        report["save_accepted"] = accepted
        by_name = {r["n"]: r for r in res}
        tbl_bad = [n for n in names if "ok" in by_name[n] or by_name[n]["err"].get("code") != "INVALID_REQUEST"]
        check("저장 시도: §3.3.1 표의 이름 %d개 전부 거부 (INVALID_REQUEST)" % len(names), not tbl_bad, tbl_bad)
        check("거부 이유가 쉬운 말로 붙음 ('보호 목록')", all("보호 목록" in by_name[n]["err"].get("message_ko", "") for n in names if "err" in by_name[n]),
              [by_name[n]["err"].get("message_ko") for n in names[:2]])
        # 이름 모를 더미(행동·관계 보호)도 R2-T4b D2 부터 저장 때 **지금 실행 중인 인스턴스**를 판정해 거부한다(실행 때 재판정은 그대로, I7).
        save_observed = {n: ("저장됨" if "ok" in by_name[n] else by_name[n]["err"].get("message_ko", "")[:60]) for n in UNIQUE_PROTECTED}
        report["save_unique_dummies_observed"] = save_observed
        print("  이름 모를 보호 더미의 IF-09 저장 결과:", save_observed, flush=True)
        unique_bad = [n for n in UNIQUE_PROTECTED
                      if "ok" in by_name[n] or by_name[n]["err"].get("code") != "INVALID_REQUEST"
                      or "보호 대상" not in by_name[n]["err"].get("message_ko", "")]
        check("저장 시도: 이름 모를 보호 더미(행동·관계) %d개도 저장 때 거부 (INVALID_REQUEST + '보호 대상' 이유) — 관찰 '저장됨' 0" % len(UNIQUE_PROTECTED),
              not unique_bad and not [n for n, v in save_observed.items() if v == "저장됨"], unique_bad)
        n_p = db_rows(app, "select count(*) from mode_presets where id in (select preset_id from mode_preset_items)")[0][0]
        tbl_in_db = db_rows(app, "select count(*) from mode_preset_items where lower(exe_name) in (%s)" % ",".join("?" * len(names)),
                            tuple(n.lower() for n in names))[0][0]
        check("표 이름 항목이 DB 에 들어간 것 0 (저장된 모드 %d개는 이름 모를 더미뿐)" % n_p, tbl_in_db == 0 and n_p == len(accepted), (n_p, tbl_in_db, accepted))
        report["save_reject_sample_ko"] = {n: by_name[n]["err"].get("message_ko") for n in ("claude.exe", "Zoom.exe", "obs64.exe") if "err" in by_name[n]}

        # ---- 3. DB 직접 삽입 → 미리보기 → 적용 (대조군 비보호 더미 2개 + 보호 행) ----
        ctrl = dash.call("modes.save", {"preset": {"name": "AC55 직접삽입", "kind": "custom", "items": [
            common.close_item("r2plain-one.exe", "none"), common.close_item("r2plain-two.exe", "none")]}})
        if not check("대조군 모드 저장 (비보호 더미 2개)", "ok" in ctrl, ctrl):
            return 2
        pid = ctrl["ok"]["id"]
        real_l = {n.lower() for n in real_running}
        inject = [n for n in dict.fromkeys(want_protected) if n.lower() not in real_l]
        report["db_injected_names"] = inject
        report["db_injection_skipped_real_running"] = sorted(n for n in want_protected if n.lower() in real_l)
        con = sqlite3.connect(str(app.home / "pcdeck.db"), timeout=10)
        try:
            seq = con.execute("select coalesce(max(seq),0) from mode_preset_items where preset_id=?", (pid,)).fetchone()[0]
            for n in inject:
                seq += 1
                con.execute("insert into mode_preset_items(preset_id,seq,item_type,exe_name,restore_policy,close_timeout_ms,enabled)"
                            " values(?,?,?,?,?,?,1)", (pid, seq, "close_app", n, "none", 3000))
            con.commit()
        finally:
            con.close()
        n_i = db_rows(app, "select count(*) from mode_preset_items where preset_id=?", (pid,))[0][0]
        check("DB 에 보호 행 %d개 + 대조군 2개를 직접 삽입함" % len(inject), n_i == len(inject) + 2, n_i)

        pv = dash.call("modes.preview", {"preset_id": pid}, timeout=40)
        plan = pv.get("ok", {}).get("plan", {})
        acts = plan.get("actions", [])
        pending = [a for a in acts if a.get("status") == "pending"]
        refused = [a for a in acts if a.get("status") != "pending"]
        report["preview_pending_targets"] = [a.get("target") for a in pending]
        report["preview_non_pending"] = {a.get("target"): [a.get("status"), a.get("reason")] for a in refused}
        # 안전 게이트: 실행 대상 = 이 시험이 띄운 비보호 더미뿐 (번호까지)
        procs = all_procs()
        gate = bool(pending) and all(
            a.get("action_type") == "close_app" and str(a.get("target", "")).lower() in {"r2plain-one.exe", "r2plain-two.exe"}
            and all(p in mine for p in procs.get(str(a.get("target", "")).lower(), [])) for a in pending)
        print("  미리보기 실행 대상:", report["preview_pending_targets"], "/ 실행 안 함:", len(refused), "줄", flush=True)
        if not check("안전 게이트: 미리보기 실행 대상 = 이 시험이 띄운 비보호 더미 2개뿐", gate and len(pending) == 2, report["preview_pending_targets"]):
            print("  -> 적용하지 않고 멈춥니다 (보호가 미리보기에서 새고 있다)", flush=True)
            return 1
        reasons = {a.get("reason") for a in refused}
        check("미리보기: 보호 행은 PROTECTED_TARGET 으로 실행 대상에서 빠짐", len(refused) == len(inject) and reasons == {"PROTECTED_TARGET"},
              (len(refused), reasons))
        token = pv["ok"]["preview_token"]
        ap = dash.call("modes.apply", {"preset_id": pid, "preview_token": token}, timeout=60)
        check("modes.apply 응답 (대시보드 진입점, 미리보기 토큰)", "ok" in ap, ap)
        run_id = ap.get("ok", {}).get("run_id")
        rows = db_rows(app, "select a.seq,a.target,a.status,a.reason from mode_run_actions a where a.run_id=? order by a.seq", (run_id,))
        report["apply_actions"] = [list(r) for r in rows]
        prot_rows = [r for r in rows if r[1].lower() not in {"r2plain-one.exe", "r2plain-two.exe"}]
        check("실행 기록: 보호 행 %d개 전부 refused / PROTECTED_TARGET" % len(inject),
              len(prot_rows) == len(inject) and all(r[2] == "refused" and r[3] == "PROTECTED_TARGET" for r in prot_rows),
              [r for r in prot_rows if not (r[2] == "refused" and r[3] == "PROTECTED_TARGET")][:5])
        ctl_rows = [r for r in rows if r[1].lower() in {"r2plain-one.exe", "r2plain-two.exe"}]
        report["control_rows"] = [list(r) for r in ctl_rows]
        check("대조군 행은 보호 사유가 아님 (창이 없어 no_window 로 거부)", len(ctl_rows) == 2 and all(r[3] != "PROTECTED_TARGET" for r in ctl_rows),
              ctl_rows)
        procs = all_procs()
        dead = [r for r in dum.ready if r["pid"] not in {p for ps in procs.values() for p in ps}]
        report["dummy_age_s_at_end"] = round(dum.age() or 0)
        check("적용 뒤 더미 %d개 전부 살아 있음 (강제 종료 없음)" % len(dum.ready), not dead, [d["name"] for d in dead][:5])
        check("더미 수명 상한(120초) 안에서 끝남 — 살아 있음이 수명 만료가 아님", (dum.age() or 999) < 115, dum.age())
        rv = dash.call("modes.revert", {"run_id": run_id}, timeout=60)
        check("되돌리기 (보호 행만 거부된 실행도 마감)", "ok" in rv, rv)
        # ---- 3b. 이 PC 에서 진짜로 돌고 있는 프로그램 이름(사용자의 것)은 적용하지 않고 **미리보기만** — 계획 단계에서 거부되는지 ----
        if real_running:
            c2 = dash.call("modes.save", {"preset": {"name": "AC55 미리보기만", "kind": "custom",
                                                    "items": [common.close_item("r2plain-one.exe", "none")]}})
            pid2 = c2["ok"]["id"]
            con = sqlite3.connect(str(app.home / "pcdeck.db"), timeout=10)
            try:
                seq = con.execute("select coalesce(max(seq),0) from mode_preset_items where preset_id=?", (pid2,)).fetchone()[0]
                for n in real_running:
                    seq += 1
                    con.execute("insert into mode_preset_items(preset_id,seq,item_type,exe_name,restore_policy,close_timeout_ms,enabled)"
                                " values(?,?,?,?,?,?,1)", (pid2, seq, "close_app", n, "none", 3000))
                con.commit()
            finally:
                con.close()
            pv2 = dash.call("modes.preview", {"preset_id": pid2}, timeout=40)
            acts2 = pv2.get("ok", {}).get("plan", {}).get("actions", [])
            pend2 = [a.get("target") for a in acts2 if a.get("status") == "pending"]
            ref2 = {a.get("target"): a.get("reason") for a in acts2 if a.get("status") != "pending"}
            report["preview_only_real_names"] = {"pending": pend2, "refused": ref2}
            # 이름 보호 프로그램의 인스턴스 중 열 수 없는 것(시스템 소유 conhost.exe 등)이 섞여도 이유는 PROTECTED_TARGET 이다
            # (R2-T4b D3: plan::judge_all 이 진짜 보호 근거를 "판정 실패" 보다 우선). 예전에는 elevated_process 로 적혔다.
            odd = {n: r for n, r in ref2.items() if r != "PROTECTED_TARGET"}
            report["preview_only_real_names_non_protected_reason"] = odd
            check("진짜 프로그램 이름 %d개(적용 안 함, 미리보기만): 전부 실행 대상 아님 + 이유는 전부 PROTECTED_TARGET(권한 이유로 새지 않음), 실행 대상은 대조군 더미뿐" % len(real_running),
                  pend2 == ["r2plain-one.exe"] and set(ref2) == set(real_running) and set(ref2.values()) == {"PROTECTED_TARGET"}, (pend2, ref2))
            check("그 미리보기는 실행 기록을 만들지 않음", db_rows(app, "select count(*) from mode_runs where preset_name=?", ("AC55 미리보기만",))[0][0] == 0)
        ev_text = app.events_text()
        check("events.log 에 다리 오류·차단 없음", "dashboard-reply-failed" not in ev_text and "dashboard-request-blocked" not in ev_text)
        app.command("dashboard close", settle=1.0)
    finally:
        if dum is not None:
            report["dummies_left_after_stop"] = dum.stop()
            check("더미 전부 정상 종료 (표준 입력 닫기)", not report["dummies_left_after_stop"], report["dummies_left_after_stop"])
        try:
            report["exit"] = app.quit()
        except Exception as e:  # noqa: BLE001
            report["exit"] = "quit-error: %s" % e
        p, f = C.summary()
        report["results"], report["pass"], report["fail"] = C.results, p, f
        pathlib.Path(out).write_text(json.dumps(report, ensure_ascii=False, indent=1), encoding="utf-8")
        print("PASS %d / FAIL %d -> %s" % (p, f, out))
    return 0 if C.summary()[1] == 0 else 1


if __name__ == "__main__":
    ap = argparse.ArgumentParser(description=__doc__.splitlines()[0])
    ap.add_argument("--exe", default=str(release_exe()))
    ap.add_argument("--out", default=str(TEMP / f"pcdeck-r2-ac55-{stamp()}.json"))
    a = ap.parse_args()
    sys.exit(main(a.exe, a.out))
