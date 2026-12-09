"""R4-T6 실제 Claude Code 형식 수용 확인 (제품 소유자 승인 2026-11-16 "지금 해도 됨").

- 사용자 설정 파일(~/.claude/settings.json)은 고치지 않는다: 시험 모드 pcdeck 가 **가짜 Claude 홈**에 연결(병합)한 결과를
  임시 파일로 복사해 `claude -p ... --settings <임시 파일>` 로만 넘긴다(DOC-ORACLE A-13 — 그 세션만 hooks 키가 대체될 수 있음).
- 빈 임시 작업 폴더에서 짧은 프롬프트 1회. 중계기는 시험 홈(PCDECK_HOME)의 파이프로 보낸다.
- 확인: 이벤트 도착(claude_events 출처·이벤트 이름·상태), 중계기 출력 0(Claude 쪽 오류 표시 없음), 실제 설정 해시 전후 동일.
- 출력에는 값·경로를 쓰지 않는다(이벤트 이름·건수·해시 일치 여부만). 시험 폴더는 끝나면 정리(R-018).
"""

import hashlib
import json
import os
import pathlib
import sqlite3
import subprocess
import sys
import time

REPO = pathlib.Path(__file__).resolve().parents[2]
sys.path.insert(0, str(REPO))
from tests.r1.winlib import App  # noqa: E402
from tests.r2 import common  # noqa: E402
from tests.r2.common import TEMP, Dash  # noqa: E402

common.setup_utf8()


def real_settings_hash():
    p = pathlib.Path(os.environ["USERPROFILE"]) / ".claude" / "settings.json"
    return hashlib.sha256(p.read_bytes()).hexdigest() if p.exists() else "absent"


def main():
    exe = REPO / "target" / "release" / "pcdeck.exe"
    run_id = "%s-%d" % (common.stamp(), os.getpid())
    base = TEMP / ("pcdeck-r4-t6-" + run_id)
    common.hygiene.require_free_disk(what="R4-T6 실제 Claude 확인")
    common.hygiene.own(base)
    claude_home = base / "claude-home"
    work = base / "work"
    claude_home.mkdir(parents=True)
    work.mkdir(parents=True)
    before = real_settings_hash()
    app = None
    out = {}
    try:
        app = App(exe, "r4-t6-real", ["--test-harness", "--no-hotkeys", "--claude-home=" + str(claude_home)], own_home=False)
        common.hygiene.own(app.home)
        app.env.pop("CLAUDE_CONFIG_DIR", None)
        app.start()
        dash = Dash(app)
        app.command("dashboard open settings", settle=0.5)
        app.wait_event("dashboard-page-loaded", timeout=20)
        pv = dash.call("claude.hook_preview", {"action": "install"}, timeout=30).get("ok", {})
        tok = pv.get("token")
        inst = dash.call("claude.hook_install", {"token": tok}, timeout=30)
        out["install_ok"] = "ok" in inst
        merged = (claude_home / "settings.json").read_text(encoding="utf-8")
        obj = json.loads(merged)
        out["hook_events"] = sorted(obj.get("hooks", {}).keys())
        out["onFailure_present"] = "onFailure" in merged
        session_settings = base / "session-settings.json"
        session_settings.write_text(merged, encoding="utf-8")

        env = dict(os.environ, PCDECK_HOME=str(app.home), PCDECK_TEST_MODE="1")
        env.pop("CLAUDE_CONFIG_DIR", None)
        t0 = time.time()
        r = subprocess.run(["claude", "-p", "Reply with exactly: OK", "--settings", str(session_settings)],
                           cwd=str(work), env=env, capture_output=True, encoding="utf-8", errors="replace", timeout=240)
        out["claude_exit"] = r.returncode
        out["claude_secs"] = round(time.time() - t0, 1)
        out["claude_stdout_is_ok"] = r.stdout.strip().rstrip(".") == "OK"
        out["claude_stderr_len"] = len(r.stderr.strip())
        out["claude_stderr_mentions_hook"] = "hook" in r.stderr.lower()
        time.sleep(3)

        st = dash.call("claude.hook_status", timeout=30).get("ok", {})
        out["status_signal"] = (st.get("signal") or {}).get("verdict")
        app.command("dashboard close", settle=1.0)
    finally:
        if app is not None:
            out["app_exit"] = app.quit()
            # 앱이 끝난 뒤(잠금 없음) 시험 DB 를 읽기 전용으로 — 이벤트 이름·출처·상태만
            rows = []
            for db in app.home.rglob("*.db"):
                try:
                    con = sqlite3.connect("file:%s?mode=ro" % db.as_posix(), uri=True)
                    try:
                        if con.execute("select count(*) from sqlite_master where name='claude_events'").fetchone()[0]:
                            rows = con.execute("select source, event_name, status_after from claude_events order by id").fetchall()
                            out["sessions"] = con.execute("select count(*) from claude_sessions").fetchone()[0]
                    finally:
                        con.close()
                except sqlite3.Error as e:
                    out.setdefault("db_errors", []).append(type(e).__name__)
            out["events"] = [list(x) for x in rows]
            common.hygiene.release(app.home)
        out["real_settings_unchanged"] = real_settings_hash() == before
        common.hygiene.release(base)
    print(json.dumps(out, ensure_ascii=False, indent=1))


if __name__ == "__main__":
    main()
