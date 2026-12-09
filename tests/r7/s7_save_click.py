"""R7 S7 F-11.2 — 실제 저장 대화상자에서 파일 이름을 넣고 [저장] 단추를 눌러 CSV 가 실제로 쓰이는지(시험 경로 덮어쓰기 없이).

  python -I -X utf8 tests/r7/s7_save_click.py [--exe <release pcdeck.exe 절대 경로>]

- 시험 모드 + `%TEMP%` 가짜 홈. 저장 위치도 이 시험이 만든 `%TEMP%` 폴더 안 — 사용자 폴더에 쓰지 않는다.
- 대화상자 조작은 **이 시험이 띄운 앱의 대화상자에만**: 파일 이름 칸(ComboBoxEx32 id 1148 안의 Edit)에 경로를 넣고
  [저장] 단추(id 1 = IDOK)에 BM_CLICK — 사람이 단추를 누르는 것과 같은 단추 동작.
- 대화상자는 캡처하지 않는다(사용자 폴더·파일 이름이 보이므로).
- 사용자가 쉬고 있을 때만(유휴 60초 미만이면 SKIP).
"""
import argparse
import ctypes
import ctypes.wintypes as wt
import pathlib
import sys
import time

REPO = pathlib.Path(__file__).resolve().parents[2]
if str(REPO) not in sys.path:
    sys.path.insert(0, str(REPO))
from tests.r1 import winlib  # noqa: E402
from tests.r1.winlib import App  # noqa: E402
from tests.r2 import common, hygiene  # noqa: E402
from tests.r2.common import Dash  # noqa: E402
from tests.r7 import s0_panel as s0  # noqa: E402
from tests.r7.s7_history import find_dialog  # noqa: E402

ARGS = ["--fake-data=normal", "--no-hotkeys", "--test-harness"]
user32 = ctypes.WinDLL("user32", use_last_error=True)
EnumProc = ctypes.WINFUNCTYPE(wt.BOOL, wt.HWND, wt.LPARAM)
user32.EnumChildWindows.argtypes = [wt.HWND, EnumProc, wt.LPARAM]
user32.GetClassNameW.argtypes = [wt.HWND, wt.LPWSTR, ctypes.c_int]
user32.GetDlgCtrlID.argtypes = [wt.HWND]
user32.GetParent.argtypes = [wt.HWND]
user32.GetParent.restype = wt.HWND
user32.SendMessageW.argtypes = [wt.HWND, ctypes.c_uint, wt.WPARAM, ctypes.c_void_p]
user32.SendMessageW.restype = ctypes.c_ssize_t
user32.GetDlgItem.argtypes = [wt.HWND, ctypes.c_int]
user32.GetDlgItem.restype = wt.HWND
WM_SETTEXT, BM_CLICK = 0x000C, 0x00F5
RESULTS = []


def check(ok, name, detail=""):
    RESULTS.append(bool(ok))
    print(("PASS " if ok else "FAIL ") + name + ((" :: " + str(detail)[:300]) if not ok and detail != "" else ""), flush=True)


def cls(h):
    b = ctypes.create_unicode_buffer(64)
    user32.GetClassNameW(h, b, 64)
    return b.value


def filename_edit(dlg):
    """파일 이름 칸. 옛 대화상자 = id 1148(cmb13) ComboBoxEx32 아래 Edit. Vista 식(IFileSaveDialog, 실측 2026-11-19)
    = FloatNotifySink > ComboBox > Edit(id 1001). 주소 표시줄(ComboBoxEx32 id 41477 > ComboBox > Edit)은 고르지 않는다."""
    found = []

    def cb(h, _):
        if cls(h) == "Edit":
            p = user32.GetParent(h)
            pp = user32.GetParent(p) if p else None
            if p and pp and cls(p) == "ComboBox" and cls(pp) == "FloatNotifySink" and user32.GetDlgCtrlID(h) == 1001:
                found.append(h)
                return False
            for anc in (p, pp):
                if anc and cls(anc) == "ComboBoxEx32" and user32.GetDlgCtrlID(anc) == 1148:
                    found.append(h)
                    return False
        return True

    user32.EnumChildWindows(dlg, EnumProc(cb), 0)
    return found[0] if found else None


def main():
    ap = argparse.ArgumentParser()
    ap.add_argument("--exe", default=str(REPO / "target" / "release" / "pcdeck.exe"))
    a = ap.parse_args()
    idle = winlib.user_idle_seconds()
    if idle < 60:
        print("SKIP 사용자 입력 중(유휴 %.0f초) — 대화상자 시험은 쉬고 있을 때만" % idle)
        return 0
    hygiene.require_free_disk(what="R7 S7 저장 단추 시험")
    outdir = hygiene.TEMP / ("pcdeck-r7s7-saveclick-" + common.stamp())
    hygiene.own(outdir)  # 만들기 전에 등록 — 끝나면(성공·실패 무관) 이 시험이 지운다(R-018)
    outdir.mkdir(parents=True, exist_ok=True)
    target = outdir / "pcdeck-saveclick.csv"
    app = App(pathlib.Path(a.exe), "r7s7save", ARGS)
    try:
        app.start()
        s0.winlib_wait_bar(app)
        d = Dash(app)
        n = len(app.events_lines())
        app.command("dashboard open home", settle=0.5)
        check(app.wait_event("dashboard-page-loaded", timeout=30, since=n) is not None, "대시보드 홈 열림")
        time.sleep(2)
        n = len(app.events_lines())
        d.ev("document.getElementById('hist-export').click();1")
        dlg = find_dialog(app.pid, "기록 CSV 저장", timeout=15)
        check(dlg is not None, "실제 저장 대화상자 '기록 CSV 저장' 이 뜬다")
        if not dlg:
            return 1
        ed = filename_edit(dlg["hwnd"])
        check(ed is not None, "파일 이름 칸을 찾음")
        if not ed:
            tree = []

            def dump(h, _):
                p = user32.GetParent(h)
                tree.append("%s#%d<%s#%d" % (cls(h), user32.GetDlgCtrlID(h), cls(p) if p else "-", user32.GetDlgCtrlID(p) if p else 0))
                return True

            user32.EnumChildWindows(dlg["hwnd"], EnumProc(dump), 0)
            print("TREE(class#id<parent) " + " | ".join(tree[:80]), flush=True)  # 글자(폴더 이름)는 싣지 않는다
            user32.SendMessageW(dlg["hwnd"], 0x0111, 2, None)  # IDCANCEL — 남기지 않는다
            return 1
        user32.SendMessageW(ed, WM_SETTEXT, 0, ctypes.c_wchar_p(str(target)))
        time.sleep(0.4)
        ok_btn = user32.GetDlgItem(dlg["hwnd"], 1)
        check(bool(ok_btn), "[저장] 단추(IDOK) 찾음")
        user32.SendMessageW(ok_btn, BM_CLICK, 0, None)
        ok, v = d.wait_js("(document.getElementById('hist-export-status').textContent||'').indexOf('저장했습니다')===0", True, timeout=20)
        status = d.ev("document.getElementById('hist-export-status').textContent")
        check(ok, "[저장] → 화면 '저장했습니다: …'", status)
        check(target.name in str(status) and str(outdir) not in str(status), "화면에는 파일 이름만(전체 경로 없음)", status)
        t0 = time.monotonic()
        while not target.exists() and time.monotonic() - t0 < 10:
            time.sleep(0.3)
        check(target.exists(), "고른 위치에 파일이 실제로 생김")
        if target.exists():
            raw = target.read_bytes()
            check(raw[:3] == b"\xef\xbb\xbf", "UTF-8 BOM")
            first = raw[3:].split(b"\r\n", 1)[0].decode("utf-8")
            check(first.startswith("time_utc") or "," in first, "머리 줄(CSV 열 이름)", first[:120])
            check(not any(p.name.endswith(".pcdeck-tmp") for p in outdir.iterdir()), "임시 파일이 남지 않음(이름 바꾸기 완료)", [p.name for p in outdir.iterdir()])
        check(find_dialog(app.pid, "기록 CSV 저장", timeout=1) is None, "대화상자 닫힘")
        app.command("dashboard close", settle=1.5)
    finally:
        code = app.quit(timeout=30)
        check(code == 0, "정상 종료 코드 0", code)
        if hasattr(app, "cleanup"):
            app.cleanup()
        hygiene.release(outdir)
    fails = RESULTS.count(False)
    print("== R7 S7 저장 단추: %d PASS / %d FAIL" % (len(RESULTS) - fails, fails), flush=True)
    return 1 if fails else 0


if __name__ == "__main__":
    sys.exit(main())
