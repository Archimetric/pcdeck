"""R6 S2 앱 실측 — 대시보드 홈 "나의 기록" 카드의 [요약 내보내기](F-17, 03 `[R6 S2]`, AC-41 + AC-40 실앱).

  python -I -X utf8 tests/r6/s2_summary.py [--exe <pcdeck.exe>] [--max-wait 1800]

  (a) 시험 홈에 합성 기록 + 카나리(프로세스 이름·폴더·메모·세션 이름·기기 이름/주소/MAC/OS 빌드·끊김 증상)를 sqlite 로 넣는다(시험이 만든 DB 에만).
  (b) 열기 → 미리보기 대화상자: 전체 JSON 이 보이고(허용 목록 44개 필드, 04 §8.2 와 이름 대조) 카나리 0, 안내문·별칭 칸·바로 아래 "실명을 넣지
      마세요", [저장]/[닫기]. 모달 안 [저장] 단추의 `elementFromPoint` 가 그 단추다.
  (c) [닫기] → 파일 0 · `summary_exported` 0행 · 대화상자 요소가 문서에 0 · 뒤쪽 단추의 `elementFromPoint` 가 그 단추(오버레이 함정 — 전 페이지가 눌리는지).
  (d) 별칭을 한글로 바꾸고 [저장] → **실제 저장 대화상자**("요약 파일 저장", 주인 = 대시보드 창, 기본 파일 이름 `pcdeck-summary-<별칭>-<날짜>.json`)에서
      이 시험이 만든 폴더 경로를 넣고 [저장](IDOK) → 그 위치에 파일 **한 개**, 바이트 = 미리보기에 보인 글자(UTF-8, BOM 없음), 카나리 0,
      `summary_exported` 정확히 1행(report_version=1·window_days=7·size_bytes = 파일 크기, 경로·별칭 없음), events.log 에 경로·별칭 없음,
      그동안 앱 프로세스(와 WebView2 자식)의 외부 소켓 0.
  (e) 같은 토큰으로 다시 저장 → PREVIEW_EXPIRED(1회용), 틀린 토큰 → PREVIEW_EXPIRED, 대화상자가 떠 있는 동안 나의 기록 CSV 내보내기 → BUSY(같은 대화상자 길).
  (f) 저장 대화상자 취소(IDCANCEL) → 화면이 새 미리보기를 받아 [저장] 이 다시 켜지고 파일은 그대로 1개.

창을 띄우는 실앱 시험이라 **사용자가 PC 를 쓰지 않을 때만** 돈다 — 시작 전 `GetLastInputInfo` 유휴 ≥ 60초를 확인하고, 아니면 최대 --max-wait 초(기본
1800) 기다린 뒤에도 쓰는 중이면 미실행(종료 코드 3). 화면 캡처는 `PrintWindow`(우리 창만 — 화면 영역 복사 없음). 저장 대화상자는 캡처하지 않는다
(사용자 폴더 이름이 보인다).
안전: 시험 모드 + %TEMP% 시험 홈(끝나면 정리 — R-018), 저장 폴더도 %TEMP%\\pcdeck-r6s2-out-<시각>(이 시험이 만들고 정리). 운영 모드로 띄우지 않는다.
강제 종료 없음(앱은 quit 명령). 증거(PNG·결과 JSON)는 %TEMP%\\pcdeck-r6s2-evidence-<시각>\\ (남긴다).
"""
import argparse
import ctypes
import datetime
import json
import os
import pathlib
import re
import sqlite3
import sys
import threading
import time

REPO = pathlib.Path(__file__).resolve().parents[2]
if str(REPO) not in sys.path:
    sys.path.insert(0, str(REPO))
from tests.r1 import winlib  # noqa: E402
from tests.r1.winlib import App  # noqa: E402
from tests.r2 import hygiene  # noqa: E402
from tests.r2.common import Dash  # noqa: E402
from tests.r5 import t8_app as t8  # noqa: E402
from tests.r7 import s0_panel as s0  # noqa: E402
from tests.r7.s7_history import dash_hwnd, find_dialog, print_window  # noqa: E402
from tests.r7.s7_save_click import filename_edit  # noqa: E402

winlib.setup_utf8()
winlib.set_dpi_aware()

ARGS = ["--fake-data=normal", "--no-hotkeys", "--test-harness"]
MIN = 60_000
DAY = 86_400_000
CANARIES = ["CANARY", "카나리"]
ALIAS_KO = "내 노트북"
DIALOG_TITLE = "요약 파일 저장"
NOTICE = "이 파일에는 개수와 합계만 들어 있습니다. 경로·프로그램 이름·메모는 들어 있지 않습니다. 어디에도 자동으로 보내지 않습니다."
RESULTS = {"checks": [], "notes": []}
user32 = ctypes.WinDLL("user32", use_last_error=True)
user32.GetWindow.argtypes = [ctypes.c_void_p, ctypes.c_uint]
user32.GetWindow.restype = ctypes.c_void_p
user32.SendMessageW.argtypes = [ctypes.c_void_p, ctypes.c_uint, ctypes.c_size_t, ctypes.c_void_p]
user32.SendMessageW.restype = ctypes.c_ssize_t
user32.GetDlgItem.argtypes = [ctypes.c_void_p, ctypes.c_int]
user32.GetDlgItem.restype = ctypes.c_void_p
user32.PostMessageW.argtypes = [ctypes.c_void_p, ctypes.c_uint, ctypes.c_size_t, ctypes.c_ssize_t]
WM_SETTEXT, WM_GETTEXT, WM_GETTEXTLENGTH, BM_CLICK, WM_COMMAND = 0x000C, 0x000D, 0x000E, 0x00F5, 0x0111


def check(ok, name, detail=""):
    RESULTS["checks"].append({"name": name, "ok": bool(ok), "detail": str(detail)[:600]})
    print(("PASS " if ok else "FAIL ") + name + ((" :: " + str(detail)[:300]) if detail != "" and not ok else ""), flush=True)
    return bool(ok)


def note(t):
    RESULTS["notes"].append(t)
    print("NOTE " + t, flush=True)


def doc_field_names():
    """04 §8.2 표의 필드 이름(소문자·숫자·밑줄) — 허용 목록의 원본."""
    d = (REPO / "docs" / "plan" / "04-metrics.md").read_text(encoding="utf-8")
    start = d.index("### 8.2 요약 내보내기 파일")
    end = d.index("**담지 않는 것**", start)
    names = set()
    for line in d[start:end].splitlines():
        if not line.startswith("|") or line.startswith("|---"):
            continue
        first = line.strip("|").split("|")[0]
        for tok in first.split("`")[1::2]:
            if tok and re.fullmatch(r"[a-z0-9_]+", tok):
                names.add(tok)
    return names


def seed(db_path, now):
    """창 안에 알려진 행과 카나리를 넣는다. 반환: 넣은 카나리 설명."""
    con = sqlite3.connect(str(db_path), timeout=10)
    try:
        con.execute("PRAGMA foreign_keys=OFF")
        rows = []
        ts = now - 3 * DAY
        for i in range(200):
            rows.append((ts + i * 10 * MIN, 500, 1000 if i < 100 else 2000, 4000, 16000, 9000 - i, 10000, 1.5 if i % 2 == 0 else None))
        con.executemany("insert into resource_samples(ts_ms,commit_used_bytes,commit_limit_bytes,avail_phys_bytes,total_phys_bytes,disk_free_bytes,"
                        "disk_total_bytes,page_input_per_sec) values(?,?,?,?,?,?,?,?)", rows)
        con.execute("insert into process_snapshots(ts_ms,exe_name,process_count) values(?,?,1)", (now - MIN, "CANARY-PROC.exe"))
        con.execute("insert into widget_notes(body,created_at_ms,updated_at_ms) values(?,?,?)", ("CANARY-MEMO 카나리 메모", now, now))
        con.execute("insert into claude_sessions(session_id,cwd_label,session_name,status,first_seen_at_ms,last_seen_at_ms) values('CANARY-SID','CANARY-CWD','CANARY-SESSION','idle',1,2)")
        con.execute("insert into mode_presets(name,kind,created_at_ms,updated_at_ms) values('CANARY-PRESET','custom',1,1)")
        con.execute("insert into mode_preset_items(preset_id,seq,item_type,exe_name,display_name,exe_path) values(1,1,'close_app','CANARY-ITEM.exe','CANARY-DISP','C:\\\\CANARY-EXE\\\\a.exe')")
        con.execute("insert into mode_runs(preset_id,preset_name,trigger_source,state,started_at_ms,applied_at_ms,commit_before_bytes,commit_after_bytes)"
                    " values(1,'CANARY-MODE','manual','active',?,?,2147483648,1073741824)", (now - 2 * DAY, now - 2 * DAY))
        con.execute("insert into cleanup_scans(started_at_ms,finished_at_ms,scope,root_path,status) values(?,?,'folder','D:\\\\CANARY-FOLDER','done')", (now - DAY, now - DAY))
        con.execute("insert into cleanup_items(scan_id,path,category,size_bytes,proposed_action,executed_action,executed_at_ms,result)"
                    " values(1,'C:\\\\Users\\\\CANARY-USER\\\\x.tmp','regenerable',2147483648,'delete_regenerable','deleted',?,'ok')", (now - DAY,))
        me = con.execute("select device_id from devices where is_self=1").fetchone()  # 앱이 이미 이 PC 행을 만들었을 수 있다
        if me:
            con.execute("update devices set display_name='CANARY-SELFNAME', os_build='26200.1000' where device_id=?", me)
        else:
            con.execute("insert into devices(device_id,display_name,is_self,public_key,trust_state,os_build) values('selfdev','CANARY-SELFNAME',1,x'01','self','26200.1000')")
        con.execute("insert into devices(device_id,display_name,is_self,public_key,trust_state,os_build,last_address,manual_address,mac_addresses_json)"
                    " values('peerdev','CANARY-DEVNAME',0,x'02','trusted','CANARY-PEER-OSBUILD','10.1.2.3:CANARY-ADDR','CANARY-MANUAL.example','[\"CANARY-MAC\"]')")
        for i, sym in enumerate(["audio", "screen_share", "C:\\\\Users\\\\CANARY-SYMPTOM\\\\a.txt"]):
            con.execute("insert into event_log(ts_ms,level,kind,actor,subject,detail_json) values(?,?,?,?,?,?)",
                        (now - DAY + i * 20 * MIN, "info", "glitch_marker", "user", "CANARY-SONG", json.dumps({"symptom": sym, "source": "button"})))
        con.commit()
    finally:
        con.close()


def app_log(app):
    """앱이 스스로 남긴 기록 줄만 — 시험이 보낸 제어 명령 echo(`command "…"`)와 페이지 평가 결과(`dashboard-eval`)는 시험이 읽은 값이 섞이므로 뺀다."""
    return "\n".join(ln for ln in app.events_lines() if "dashboard-eval" not in ln and not re.search(r'\bcommand "', ln))


def db_rows(db_path, sql, args=()):
    con = sqlite3.connect("file:%s?mode=ro" % str(db_path).replace("\\", "/"), uri=True, timeout=10)
    try:
        return con.execute(sql, args).fetchall()
    finally:
        con.close()


def edit_text(hwnd):
    n = user32.SendMessageW(hwnd, WM_GETTEXTLENGTH, 0, None)
    buf = ctypes.create_unicode_buffer(n + 2)
    user32.SendMessageW(hwnd, WM_GETTEXT, n + 1, ctypes.cast(buf, ctypes.c_void_p))
    return buf.value


class SocketWatch(threading.Thread):
    """앱 프로세스와 WebView2 자식의 소켓을 0.15초마다 본다(읽기 전용 — 패킷 캡처 대체). 루프백 밖 로컬·원격 주소가 있는 소켓만 '외부'로 센다."""

    def __init__(self, pid):
        super().__init__(daemon=True)
        self.pid, self.stop_flag = pid, False
        self.samples, self.outside, self.any_socket = 0, [], 0

    def run(self):
        while not self.stop_flag:
            try:
                kids = t8.descendants(self.pid)
                socks = t8.sockets({self.pid} | set(kids))
                self.samples += 1
                self.any_socket += len(socks)
                for s in t8.outside(socks):
                    kind = (s[0], "app" if s[6] == self.pid else "child", bool(s[3] and not t8.is_loop(s[3])))
                    if kind not in self.outside:
                        self.outside.append(kind)  # 주소 원문은 남기지 않는다 — 종류만
            except OSError:
                pass
            time.sleep(0.15)


def dlg_count(d):
    return d.ev("document.querySelectorAll('dialog').length")


def hit_ok(d, sel):
    """그 요소 한가운데의 `elementFromPoint` 가 그 요소(또는 안쪽)인가."""
    r = d.ev("(function(){var e=document.querySelector(%s);if(!e)return 'none';e.scrollIntoView({block:'center'});var b=e.getBoundingClientRect();"
             "var x=b.left+b.width/2,y=b.top+b.height/2;var t=document.elementFromPoint(x,y);return (t&&(t===e||e.contains(t)))?'ok':"
             "('blocked:'+(t?t.tagName+'#'+t.id+'.'+t.className:'null'))})()" % json.dumps(sel))
    return r == "ok", r


def preview_text(d):
    """미리보기 글상자의 글자. (`Dash.ev` 는 '{' 로 시작하는 글자를 JSON 으로 풀어 버리므로 객체에 담아 받는다.)"""
    r = d.ev("(function(){var e=document.getElementById('sum-json');return JSON.stringify({t:e?e.textContent:null})})()")
    return r.get("t") if isinstance(r, dict) else None


def wait_preview(d, timeout=20):
    t0 = time.monotonic()
    while time.monotonic() - t0 < timeout:
        v = preview_text(d)
        tok = d.ev("PC.summary.state.token")
        if isinstance(v, str) and v.startswith("{") and isinstance(tok, str) and len(tok) == 32:
            return v, tok
        time.sleep(0.3)
    return None, None


def grab(app, evid, name):
    hwnd = dash_hwnd(app)
    if not hwnd:
        return None
    (w, h, data), _ = print_window(hwnd)
    p = evid / name
    s0.write_png(p, w, h, data)
    return str(p)


def run(exe, evid, outdir):
    app = App(exe, "r6s2", ARGS)
    watch = None
    try:
        app.start()
        s0.winlib_wait_bar(app)
        app.command("set capture_exclude=0", settle=1.0)
        db = app.home / "pcdeck.db"
        t0 = time.monotonic()
        while not db.exists() and time.monotonic() - t0 < 10:
            time.sleep(0.2)
        now = int(time.time() * 1000)
        seed(db, now)
        note("합성 기록 + 카나리를 시험 홈 DB 에 넣음(시험이 만든 DB)")
        d = Dash(app)
        n = len(app.events_lines())
        app.command("dashboard open home", settle=0.5)
        check(app.wait_event("dashboard-page-loaded", timeout=30, since=n) is not None, "(b) 대시보드 홈 열림")
        time.sleep(2)
        watch = SocketWatch(app.pid)
        watch.start()
        check(dlg_count(d) == 0, "(b) 열기 전: 문서에 dialog 요소 0")
        check(d.ev("document.getElementById('sum-open').textContent") == "요약 내보내기", "(b) 카드에 [요약 내보내기] 단추")
        check(hit_ok(d, "#sum-open")[0], "(b) [요약 내보내기] 단추가 실제로 눌리는 자리(elementFromPoint)", hit_ok(d, "#sum-open")[1])

        # ---- (b) 열기 + 미리보기 ----
        d.ev("document.getElementById('sum-open').click();1")
        text, token1 = wait_preview(d)
        check(text is not None, "(b) 미리보기 글상자에 JSON 이 나타나고 토큰이 쥐어졌다(32자 16진)")
        if text is None:
            return
        data = json.loads(text)
        names = doc_field_names()
        check(set(data) == names and len(names) == 44, "(b) 파일의 필드 이름 = 04 §8.2 허용 목록 44개", sorted(set(data) ^ names))
        check(not any(c.lower() in text.lower() for c in CANARIES), "(b) 미리보기 전체에 카나리 0")
        check(data.get("alias") == "pc1" and data.get("report_version") == 1, "(b) 기본 별칭 pc1 · report_version 1")
        check(data["window_to_ms"] - data["window_from_ms"] == 7 * DAY, "(b) 창 = 7일")
        check(data.get("os_build") == "26200.1000", "(b) os_build = 이 PC 행의 값(상대 행의 카나리 값은 읽지 않음)", data.get("os_build"))
        check(data.get("glitch_count") == 3 and data["glitch_by_symptom"] == {"audio": 1, "screen_share": 1, "other": 1, "recording": 0, "unspecified": 0},
              "(b) 끊김 증상: 어휘 밖 글자는 other 로 합산", data.get("glitch_by_symptom"))
        check(set(data["guardrails"]) and all(v in (0, 1) for v in data["guardrails"].values()), "(b) 가드레일 값 0/1")
        notice = d.ev("document.getElementById('sum-notice').textContent")
        check(notice == NOTICE, "(b) 안내문 = 03 F-17.3", notice)
        order = d.ev("(function(){var b=document.querySelector('#sum-dialog .dlg-body');return JSON.stringify(Array.prototype.map.call(b.children,function(c){return c.id||c.localName}))})()")
        check(isinstance(order, list) and order[order.index("label") + 1] == "sum-alias-hint"
              and d.ev("document.getElementById('sum-alias-hint').textContent") == "실명을 넣지 마세요", "(b) 별칭 칸 바로 아래 '실명을 넣지 마세요'", order)
        check(d.ev("document.getElementById('sum-save').disabled") is False, "(b) [저장] 켜짐")
        ok_hit, why = hit_ok(d, "#sum-save")
        check(ok_hit, "(b) 모달 안 [저장] 단추가 실제로 눌리는 자리", why)
        RESULTS["png_preview"] = grab(app, evid, "s2-preview-dialog.png")

        # ---- (c) [닫기] ----
        d.ev("document.getElementById('sum-close').click();1")
        time.sleep(0.5)
        check(dlg_count(d) == 0, "(c) [닫기] → 문서에 dialog 요소 0(껍데기가 남지 않는다)")
        check(d.ev("document.querySelectorAll('[inert]').length") == 0, "(c) inert 요소 0")
        ok_hit, why = hit_ok(d, "#hist-export")
        check(ok_hit, "(c) 닫은 뒤 뒤쪽 단추(CSV 내보내기)가 실제로 눌리는 자리(오버레이 함정)", why)
        ok_hit2, why2 = hit_ok(d, "#hist-range-7d")
        check(ok_hit2, "(c) 닫은 뒤 기간 단추도 눌리는 자리", why2)
        check(list(outdir.iterdir()) == [], "(c) [닫기] → 파일 0")
        check(db_rows(db, "select count(*) from event_log where kind='summary_exported'")[0][0] == 0, "(c) [닫기] → summary_exported 0행")
        check("dashboard-summary export" not in app_log(app), "(c) 앱 기록에 저장 흔적 없음")

        # ---- (d) 별칭 바꾸고 저장 — 실제 저장 대화상자 ----
        d.ev("document.getElementById('sum-open').click();1")
        text, tok_a = wait_preview(d)
        check(tok_a is not None and tok_a != token1, "(d) 다시 열면 새 미리보기·새 토큰", (token1, tok_a))
        d.ev("(function(){var a=document.getElementById('sum-alias');a.value=%s;a.dispatchEvent(new Event('input',{bubbles:true}))})();1" % json.dumps(ALIAS_KO))
        t0 = time.monotonic()
        shown, token2 = None, None
        while time.monotonic() - t0 < 20:
            shown, token2 = wait_preview(d, timeout=2)
            if shown and ('"alias": "%s"' % ALIAS_KO) in shown and token2 != tok_a:
                break
            time.sleep(0.3)
        check(shown is not None and ALIAS_KO in shown and token2 != tok_a, "(d) 별칭을 바꾸면 새 미리보기(내용에 새 별칭)·새 토큰", token2)
        check(json.loads(shown)["alias"] == ALIAS_KO, "(d) 미리보기 JSON 의 alias = 입력한 별칭")
        RESULTS["png_alias"] = grab(app, evid, "s2-preview-alias.png")
        check(d.call("summary.export", {"token": tok_a}).get("err", {}).get("code") == "PREVIEW_EXPIRED", "(d) 옛 토큰(별칭 바꾸기 전)으로는 저장할 수 없다 → PREVIEW_EXPIRED")
        n = len(app.events_lines())
        d.ev("document.getElementById('sum-save').click();1")
        dlg = find_dialog(app.pid, DIALOG_TITLE, timeout=20)
        check(dlg is not None, "(d) 실제 저장 대화상자 '%s' 가 뜬다" % DIALOG_TITLE)
        if not dlg:
            return
        owner = user32.GetWindow(dlg["hwnd"], 4)  # GW_OWNER
        check(owner == dash_hwnd(app), "(d) 대화상자 주인 = 대시보드 창", (owner, dash_hwnd(app)))
        ed = filename_edit(dlg["hwnd"])
        check(ed is not None, "(d) 파일 이름 칸을 찾음")
        default = edit_text(ed) if ed else ""
        today = datetime.date.today()
        wanted = {"pcdeck-summary-%s-%s.json" % (ALIAS_KO, (today + datetime.timedelta(days=k)).strftime("%Y%m%d")) for k in (-1, 0, 1)}
        check(default in wanted, "(d) 기본 파일 이름 = pcdeck-summary-<별칭>-<오늘 날짜>.json", default)
        busy = d.call("history.export_csv", {"range": "24h"}, timeout=10)
        check((busy.get("err") or {}).get("code") == "BUSY", "(e) 대화상자가 열린 동안 다른 내보내기 = BUSY(같은 대화상자 길)", busy)
        target = outdir / default
        user32.SendMessageW(ed, WM_SETTEXT, 0, ctypes.c_wchar_p(str(target)))
        time.sleep(0.4)
        ok_btn = user32.GetDlgItem(dlg["hwnd"], 1)
        check(bool(ok_btn), "(d) [저장](IDOK) 단추 찾음")
        user32.SendMessageW(ok_btn, BM_CLICK, 0, None)
        ok, v = d.wait_js("(document.getElementById('sum-status').textContent||'').indexOf('저장했습니다')===0", True, timeout=25)
        status = d.ev("document.getElementById('sum-status').textContent")
        check(ok, "(d) 저장 후 카드 줄 '저장했습니다: …'", status)
        check(default in str(status) and str(outdir) not in str(status), "(d) 화면에는 파일 이름만(경로 없음)", status)
        t0 = time.monotonic()
        while not target.exists() and time.monotonic() - t0 < 10:
            time.sleep(0.3)
        files = sorted(p.name for p in outdir.iterdir())
        check(files == [default], "(d) 사용자가 고른 위치에 파일 정확히 1개(임시 파일 없음)", files)
        raw = target.read_bytes() if target.exists() else b""
        check(raw[:3] != b"\xef\xbb\xbf" and raw.decode("utf-8", errors="replace") == shown, "(d) 저장된 바이트 = 미리보기에 보인 글자(UTF-8, BOM 없음)")
        check(not any(c.lower().encode() in raw.lower() for c in ("canary",)) and "카나리".encode() not in raw, "(d) 저장된 파일에 카나리 0")
        check(str(outdir).encode() not in raw and os.environ.get("USERNAME", "\0").encode() not in raw, "(d) 파일에 저장 경로·사용자 이름 없음")
        saved = json.loads(raw.decode("utf-8")) if raw else {}
        check(saved.get("alias") == ALIAS_KO and set(saved) == names, "(d) 저장된 파일: 별칭 · 필드 이름 = 허용 목록")
        check(dlg_count(d) == 0 and find_dialog(app.pid, DIALOG_TITLE, timeout=1) is None, "(d) 저장 뒤 미리보기·저장 대화상자 모두 닫힘")
        rows = db_rows(db, "select level,actor,subject,detail_json from event_log where kind='summary_exported'")
        check(len(rows) == 1, "(d) summary_exported 정확히 1행", rows)
        if rows:
            level, actor, subject, detail = rows[0]
            dj = json.loads(detail)
            check((level, actor, subject) == ("info", "user", None), "(d) 행: info · user · subject 없음", rows[0][:3])
            check(dj == {"report_version": 1, "window_days": 7, "size_bytes": len(raw)}, "(d) detail_json = report_version·window_days·size_bytes(= 파일 크기)", dj)
            check(str(outdir) not in detail and ALIAS_KO not in detail, "(d) detail_json 에 경로·별칭 없음")
        events = app_log(app)
        check(str(outdir) not in events and ALIAS_KO not in events and default not in events, "(d) events.log 에 경로·별칭·파일 이름 없음")
        check("dashboard-summary export ok" in events, "(d) 앱 기록: 저장 성공 한 줄")
        ok_hit, why = hit_ok(d, "#hist-export")
        check(ok_hit, "(d) 저장 뒤에도 뒤쪽 단추가 눌리는 자리", why)
        RESULTS["png_after_save"] = grab(app, evid, "s2-after-save.png")

        # ---- (e) 1회용 ----
        r = d.call("summary.export", {"token": token2})
        check((r.get("err") or {}).get("code") == "PREVIEW_EXPIRED", "(e) 이미 쓴 토큰으로 다시 저장 → PREVIEW_EXPIRED", r)
        r = d.call("summary.export", {"token": "0" * 32})
        check((r.get("err") or {}).get("code") == "PREVIEW_EXPIRED", "(e) 틀린 토큰 → PREVIEW_EXPIRED", r)
        r = d.call("summary.export", {"token": token2, "path": "C:\\x.json"})
        check((r.get("err") or {}).get("code") == "INVALID_REQUEST", "(e) 저장 경로 인자는 계약에 없다 → INVALID_REQUEST", r)
        r = d.call("summary.preview", {"alias": "a/b"})
        check((r.get("err") or {}).get("code") == "INVALID_REQUEST", "(e) 별칭 규칙 밖 → INVALID_REQUEST", r)
        check(len(list(outdir.iterdir())) == 1, "(e) 위 시도들이 파일을 더 만들지 않았다")

        # ---- (f) 저장 대화상자 취소 ----
        d.ev("document.getElementById('sum-open').click();1")
        text3, tok3 = wait_preview(d)
        check(tok3 is not None, "(f) 다시 열어 미리보기")
        d.ev("document.getElementById('sum-save').click();1")
        dlg = find_dialog(app.pid, DIALOG_TITLE, timeout=20)
        check(dlg is not None, "(f) 저장 대화상자가 다시 뜬다")
        if dlg:
            time.sleep(0.6)
            user32.PostMessageW(dlg["hwnd"], WM_COMMAND, 2, 0)  # IDCANCEL — 이 시험이 띄운 앱의 대화상자만
            ok, v = d.wait_js("document.getElementById('sum-dlg-status').textContent", "저장을 취소했습니다", timeout=20)
            check(ok, "(f) 취소 → '저장을 취소했습니다'", v)
            text4, tok4 = wait_preview(d)
            check(tok4 is not None and tok4 != tok3 and d.ev("document.getElementById('sum-save').disabled") is False,
                  "(f) 취소 뒤 새 미리보기(새 토큰)로 [저장] 이 다시 켜진다", (tok3, tok4))
        check(len(list(outdir.iterdir())) == 1, "(f) 취소해도 파일은 그대로 1개")
        check(len(db_rows(db, "select 1 from event_log where kind='summary_exported'")) == 1, "(f) 취소해도 summary_exported 는 1행 그대로")
        d.ev("document.getElementById('sum-close').click();1")
        time.sleep(0.4)
        check(dlg_count(d) == 0, "(f) 닫기 → dialog 요소 0")
        ok_hit, why = hit_ok(d, "#hist-export")
        check(ok_hit, "(f) 닫은 뒤 뒤쪽 단추가 눌리는 자리", why)

        # ---- 네트워크 ----
        watch.stop_flag = True
        watch.join(timeout=3)
        RESULTS["socket_samples"] = watch.samples
        check(watch.samples >= 30, "(d) 소켓 표본 충분(%d회, 0.15초 간격 — 열기·미리보기·저장·취소 전 구간)" % watch.samples)
        check(not watch.outside, "(d) 그동안 앱 프로세스·WebView2 자식의 외부(루프백 밖) 소켓 0", watch.outside)
        note("관찰된 소켓 총합(루프백 포함) = %d (표본 %d회)" % (watch.any_socket, watch.samples))
        app.command("dashboard close", settle=1.0)
    finally:
        if watch:
            watch.stop_flag = True
        RESULTS["exit"] = app.quit()
        RESULTS["events_tail"] = app.events_text()[-2500:]
        app.cleanup()


def main():
    ap = argparse.ArgumentParser()
    ap.add_argument("--exe", default=str(REPO / "target" / "release" / "pcdeck.exe"))
    ap.add_argument("--max-wait", type=int, default=1800)
    a = ap.parse_args()
    idle_ok, waited, idle = winlib.wait_user_idle(60, a.max_wait, poll_s=5.0)
    if not idle_ok:
        print("NOT-RUN 사용자가 PC 를 쓰는 중(유휴 %.0f초 < 60초, %.0f초 기다림) — 창을 띄우는 실앱 시험은 쉬고 있을 때만 돈다" % (idle, waited), flush=True)
        return 3
    print("유휴 %.0f초 확인(%.0f초 기다림) — 시험 시작" % (idle, waited), flush=True)
    hygiene.require_free_disk(what="R6 S2 요약 내보내기")
    stamp = winlib.stamp()
    temp = pathlib.Path(os.environ["TEMP"]).resolve()
    evid = temp / ("pcdeck-r6s2-evidence-" + stamp)
    evid.mkdir(parents=True)
    outdir = temp / ("pcdeck-r6s2-out-" + stamp)
    hygiene.own(outdir)  # 만들기 전에 등록 — 끝나면(성공·실패 무관) 이 시험이 지운다(R-018)
    outdir.mkdir(parents=True)
    try:
        run(pathlib.Path(a.exe), evid, outdir)
    finally:
        hygiene.release(outdir)
        fails = [c for c in RESULTS["checks"] if not c["ok"]]
        (evid / "s2-result.json").write_text(json.dumps(RESULTS, ensure_ascii=False, indent=1), encoding="utf-8")
        print("evidence: %s" % evid)
        print("== s2_summary: %d PASS / %d FAIL" % (len(RESULTS["checks"]) - len(fails), len(fails)))
    return 1 if [c for c in RESULTS["checks"] if not c["ok"]] else 0


if __name__ == "__main__":
    sys.exit(main())
