"""R9 게이트 4·5 실측 — 대시보드 "Windows 설정" 탭 실제 화면 확인 (SPEC-R9 §4 게이트 4·5, 원장 R-024·R-031·R-035).

  cargo build -j 1 -p pcdeck --features test-winset          (저장소 기본 target/ — 새 빌드 폴더 없음)
  python -I -X utf8 tests/r9/s9_winset.py [--exe <pcdeck.exe>] [--idle-wait <초>]

  (a) 탭: 범주 줄 · 항목 13개 · 등급 배지 글자 · 상태 칸이 채워짐(한국어) + 캡처
  (b) 항목 2개(투명 효과·피드백 빈도) 실제 마우스로 고르기 → 미리보기 → [적용] → 결과 줄 + 캡처
  (c) 설정 탭 변경 기록에 묶음이 보임 → [되돌리기] → 결과 + 캡처, 설정 탭에서 다시 원래 상태
  (d) 화면 언어 English → (a) 다시 + 미리보기 + 설정 탭 캡처, 잘린·겹친 요소 DOM 검사, 다시 한국어
  (e) 오버레이: 미리보기를 비운 뒤 · 대화상자([전체 되돌리기] 확인 창)를 [취소] 로 닫은 뒤, 다른 탭 단추와 범주 단추가 실제 마우스로 눌림
      (오버레이 클릭 흡수 함정 정리 문서). 위험 항목이 내장 카탈로그에 없어 경고 창 실제 클릭은 이번 범위 밖 = 미확인.

안전:
- 시험 모드 + %TEMP% 시험 홈(winlib.App — 끝나면 정리, R-018) + 시험 기능 `test-winset` 의 메모리 가짜 뒷단만. 실제 레지스트리·사용자의 데이터 폴더·
  설치된 운영 pcdeck 을 건드리지 않는다. 앱 끝내기는 이 시험이 띄운 앱의 quit 명령뿐(강제 종료 없음).
- 사용자가 PC 를 쓰기 시작하면 멈춘다: 시작 전과 모든 실제 입력·단계 앞뒤에 마지막 입력 시각(GetLastInputInfo)을 본다. 이 하네스가 마지막으로
  넣은 입력의 시각을 기억해 두고, 그 뒤에 생긴 입력(=사용자 입력)이 60초 안이면 즉시 앱을 닫고 "사용자 사용 중 — 중단" 으로 끝낸다.
- 실제 마우스는 누를 지점의 맨 위 창이 이 시험의 대시보드 창일 때만 보낸다. 끝나면 커서를 원위치로.
- 증거(PNG·결과 JSON)는 %TEMP%\\pcdeck-r9s9-evidence-<시각>\\ (남긴다). 화면에는 시험 홈의 가짜 값뿐이다(PrintWindow 로 대시보드 창 하나만 그린다).
"""

import argparse
import ctypes
import ctypes.wintypes as wt
import json
import os
import pathlib
import re
import sys
import time

REPO = pathlib.Path(__file__).resolve().parents[2]
if str(REPO) not in sys.path:
    sys.path.insert(0, str(REPO))
from tests.harness import winmouse  # noqa: E402
from tests.r1 import winlib  # noqa: E402
from tests.r1.winlib import App  # noqa: E402
from tests.r2 import hygiene  # noqa: E402
from tests.r2.common import Dash  # noqa: E402
from tests.r7 import s0_panel as s0  # noqa: E402
from tests.r7 import s7_history as s7  # noqa: E402

winlib.setup_utf8()
winlib.set_dpi_aware()

ARGS = ["--fake-data=normal", "--no-hotkeys", "--test-harness"]
IDLE_MIN_S = 60.0
user32 = winlib.user32
kernel32 = winlib.kernel32
user32.ClientToScreen.argtypes = [wt.HWND, ctypes.POINTER(wt.POINT)]

RESULTS = {"checks": [], "notes": [], "idle_reports": [], "clicks": [], "png": {}, "steps": {}, "overflow": {}, "aborted": None}
STEP = {"cur": "-"}
KEY_TRANSP = "custom_desktop.transparency"
KEY_FEED = "privacy.feedback_frequency"


class UserActive(Exception):
    pass


def check(ok, name, detail=""):
    RESULTS["checks"].append({"step": STEP["cur"], "name": name, "ok": bool(ok), "detail": str(detail)[:900]})
    print(("PASS " if ok else "FAIL ") + "[%s] %s" % (STEP["cur"], name) + ((" :: " + str(detail)[:400]) if detail and not ok else ""), flush=True)
    return bool(ok)


def note(t):
    RESULTS["notes"].append(t)
    print("NOTE " + t, flush=True)


# ------------------------------------------------------------------ 유휴(사용자 입력) 감시

def last_input_tick():
    info = winlib.LASTINPUTINFO()
    info.cbSize = ctypes.sizeof(info)
    user32.GetLastInputInfo(ctypes.byref(info))
    return info.dwTime


def age_s(tick):
    now = kernel32.GetTickCount64() & 0xFFFFFFFF
    return ((now - tick) & 0xFFFFFFFF) / 1000.0


class Guard:
    """하네스 자신의 입력은 유휴 시간을 초기화한다 — 하네스가 마지막으로 넣은 입력의 시각(`mine`)과 다른 값이 보이면 그 뒤에 사용자 입력이 있었다."""

    def __init__(self):
        self.mine = None

    def stamp(self):
        self.mine = last_input_tick()

    def check(self, where):
        li = last_input_tick()
        if self.mine is not None and li == self.mine:
            RESULTS["idle_reports"].append({"where": where, "user_input": False, "since_mine_s": round(age_s(li), 1)})
            return
        idle = age_s(li)
        RESULTS["idle_reports"].append({"where": where, "user_input": True, "user_idle_s": round(idle, 1)})
        if idle < IDLE_MIN_S:
            raise UserActive("%s — 마지막 사용자 입력 %.1f초 전(<%d초)" % (where, idle, IDLE_MIN_S))
        self.mine = li  # 60초 넘게 지난 입력 — 이후 새 입력만 본다


GUARD = Guard()


# ------------------------------------------------------------------ 화면 도우미

def hwnd_of(app):
    w = winlib.find_window([app.pid], "pcdeck-dashboard")
    return w["hwnd"] if w else None


def shot(app, evid, name):
    """대시보드 창 하나만(PrintWindow) 그려 PNG 로."""
    hwnd = hwnd_of(app)
    if not hwnd:
        return None
    img, _ = s7.print_window(hwnd)
    path = evid / name
    s0.write_png(path, *img)
    RESULTS["png"][name] = str(path)
    return str(path)


HELPERS = [
    # 눌러야 할 요소의 위치(가운데 점)·그 점의 맨 위 요소가 그 요소인지(오버레이 DOM 검사)
    "window.H9={rect:function(sel){var e=document.querySelector(sel);if(!e)return null;e.scrollIntoView({block:'center',inline:'center',behavior:'instant'});"
    "var b=e.getBoundingClientRect();var cx=b.left+b.width/2,cy=b.top+b.height/2;var t=document.elementFromPoint(cx,cy);"
    "return JSON.stringify({cx:cx,cy:cy,w:b.width,h:b.height,dpr:window.devicePixelRatio,vw:innerWidth,vh:innerHeight,disabled:!!e.disabled,"
    "hit:!!t&&(t===e||e.contains(t)||(t.tagName==='LABEL'&&t.contains(e))),hitDesc:t?(t.tagName+'.'+(t.className||'')):null})}};1",
    # 표·미리보기·결과 상태
    "window.H9.snap=function(){var q=function(s){return Array.prototype.slice.call(document.querySelectorAll(s))};var R=q('#panel-winset .ws-result')[0];"
    "return JSON.stringify({lang:PC.wsText.lang(),items:PC.winset.items().length,gl:{safe:PC.wsText.t('winset.grade.safe'),caution:PC.wsText.t('winset.grade.caution'),risk:PC.wsText.t('winset.grade.risk')},"
    "cats:q('#panel-winset .ws-cats button').map(function(b){return b.textContent+'|'+b.getAttribute('aria-pressed')}),tags:q('#panel-winset .ws-tags button').length,"
    "rows:q('#panel-winset .ws-row').map(function(r){return{key:r.dataset.key,name:r.querySelector('.ws-name').textContent,grade:r.querySelector('.ws-grade').textContent,"
    "state:r.querySelector('.ws-state').textContent.trim(),st:r.querySelector('.ws-state').getAttribute('data-state'),dim:r.classList.contains('ws-dim'),scope:r.cells[3].textContent,checked:r.querySelector('.ws-check').checked}}),"
    "pv:(q('#panel-winset .ws-pv-body')[0]||{}).innerText||'',pvItems:q('#panel-winset .ws-pv-item').length,counts:(q('#panel-winset .ws-pv-counts')[0]||{}).textContent||'',"
    "applyDisabled:(q('#panel-winset .ws-apply')[0]||{}).disabled,result:R&&!R.hidden?R.innerText:null,resultRows:R&&!R.hidden?R.querySelectorAll('li').length:0,"
    "err:q('#panel-winset .status').map(function(s){return s.textContent}).filter(Boolean),dialogs:q('dialog').length,"
    "leak:(document.getElementById('panel-winset').innerText.match(/\\b(winset|item|i18n)\\.[a-z_]+(\\.[a-z_]+)*/g)||[]),"
    "hangul:(document.getElementById('panel-winset').innerText.match(/[가-힣]+/g)||[])})}",
    # 잘림·겹침(요소의 scrollWidth>clientWidth 등)
    "window.H9.over=function(rs){var out=[];var scanned=0;var clamped=[];var vw=document.documentElement.clientWidth;document.querySelectorAll(rs).forEach(function(r){r.querySelectorAll('*').forEach(function(e){"
    "var cs=getComputedStyle(e);if(cs.display==='none'||cs.display==='inline'||(e.offsetParent===null&&cs.position!=='fixed'))return;"
    # 일부러 한 말줄임(R-035 설명 한 줄): data-ws-clamp 표시 + 말줄임 스타일 + title 에 전체 글이 있는 것만 잘림에서 뺀다 — 따로 세어 보고한다
    "if(e.hasAttribute('data-ws-clamp')&&cs.textOverflow==='ellipsis'&&cs.overflowX==='hidden'&&e.title===e.textContent){clamped.push(e.scrollWidth>e.clientWidth+1?1:0);scanned++;return}"
    "scanned++;var cw=e.clientWidth,sw=e.scrollWidth,ch=e.clientHeight,sh=e.scrollHeight,b=e.getBoundingClientRect(),why=[];"
    "if(cw>0&&sw>cw+1)why.push('sw'+sw+'>cw'+cw+' ox='+cs.overflowX+' tov='+cs.textOverflow);if(ch>0&&sh>ch+1&&/hidden|clip/.test(cs.overflowY))why.push('sh'+sh+'>ch'+ch+' oy='+cs.overflowY);"
    "if(b.width>0&&b.right>vw+1)why.push('right'+Math.round(b.right)+'>vw'+vw);if(why.length)out.push({el:e.tagName+'.'+(e.className||''),txt:(e.children.length?'':e.textContent).trim().slice(0,40),why:why.join(';')})})});"
    "return JSON.stringify({vw:vw,docsw:document.documentElement.scrollWidth,scanned:scanned,clamp_total:clamped.length,clamp_cut:clamped.reduce(function(a,b){return a+b},0),n:out.length,list:out.slice(0,60)})}",
    # 한 화면에 보이는 항목 줄 수(문서 맨 위에서 창 높이 안에 줄 전체가 들어오는 것) — 촘촘함(R-020 C안 · R-035)
    "window.H9.fit=function(){var rows=Array.prototype.slice.call(document.querySelectorAll('#panel-winset .ws-row'));var top=window.scrollY;"
    "var n=rows.filter(function(r){var b=r.getBoundingClientRect();return b.bottom+top<=innerHeight}).length;var hs=rows.map(function(r){return Math.round(r.getBoundingClientRect().height)});"
    "return JSON.stringify({fit:n,total:rows.length,vh:innerHeight,rowH:hs})}",
    # 같은 줄 안에서 서로 겹친 글자 상자(이름 칸 ↔ 배지 ↔ 범위 ↔ 상태)
    "window.H9.collide=function(rs){var out=[];document.querySelectorAll(rs).forEach(function(r){var kids=Array.prototype.slice.call(r.querySelectorAll('td,th')).map(function(c){var b=c.getBoundingClientRect();"
    "var inner=Array.prototype.slice.call(c.querySelectorAll('*')).filter(function(x){return getComputedStyle(x).display!=='inline'||x.children.length===0}).map(function(x){return x.getBoundingClientRect()});"
    "var right=Math.max.apply(null,[b.left].concat(inner.filter(function(i){return i.width>0}).map(function(i){return i.right})));return{l:b.left,r:b.right,cr:right}});"
    "kids.forEach(function(k,i){if(k.cr>k.r+1)out.push({row:r.dataset.key||'',cell:i,spill:Math.round(k.cr-k.r)})})});return JSON.stringify(out)}",
    # 짧은 글자(머리글·배지·범위·상태·단추)가 두 줄 이상으로 접힘 — 잘리지는 않지만 글자 중간에서 끊겨 읽기 어려운 것
    "window.H9.wrap=function(rs){var out=[];document.querySelectorAll(rs).forEach(function(r){r.querySelectorAll('th,td span,td strong,.tag,.badge,button,label,h2,.hint,.status').forEach(function(e){"
    "var cs=getComputedStyle(e);if(cs.display==='none'||e.offsetParent===null)return;var t=e.textContent.trim();if(!t||t.length>14||e.children.length>2)return;"
    "var fs=parseFloat(cs.fontSize),lh=cs.lineHeight==='normal'?fs*1.25:parseFloat(cs.lineHeight),h;"
    "var rg=document.createRange();rg.selectNodeContents(e);h=rg.getBoundingClientRect().height;"
    "if(h/lh>=1.5)out.push({el:e.tagName+'.'+(e.className||''),txt:t,lines:Math.round(h/lh*10)/10})})});return JSON.stringify(out)}",
    # 입력 칸 안내 글자(placeholder)가 칸보다 길어 잘림 — scrollWidth 로는 안 잡히므로 글자 너비를 직접 잰다
    "window.H9.ph=function(rs){var out=[];var c=document.createElement('canvas').getContext('2d');document.querySelectorAll(rs).forEach(function(r){r.querySelectorAll('input[placeholder]').forEach(function(i){"
    "var cs=getComputedStyle(i);if(i.offsetParent===null)return;c.font=cs.fontStyle+' '+cs.fontWeight+' '+cs.fontSize+' '+cs.fontFamily;var w=c.measureText(i.placeholder).width;"
    "var inner=i.clientWidth-parseFloat(cs.paddingLeft)-parseFloat(cs.paddingRight);if(w>inner+1)out.push({ph:i.placeholder,textW:Math.round(w),innerW:Math.round(inner)})})});return JSON.stringify(out)}",
    "window.H9.top=function(){var t=document.elementFromPoint(innerWidth/2,innerHeight/2);return JSON.stringify({top:t?t.tagName+'.'+(t.className||''):null,dialogs:document.querySelectorAll('dialog').length,"
    "wsDlg:document.querySelectorAll('.ws-dialog').length,inert:document.querySelectorAll('[inert]').length,open:document.querySelectorAll('dialog[open]').length})}",
    "window.H9.ready=function(){var p=document.getElementById('panel-winset');return !p.hidden&&PC.winset.items().length>0&&!p.querySelector('.ws-state.muted')&&p.querySelectorAll('.ws-row').length>0}",
]


class RDash(Dash):
    """`Dash.ev` 의 명령 파일 교체(os.replace)가 앱이 그 파일을 읽는 순간과 겹치면 WinError 5 가 난다(2026-11-29 실측 1회) — 짧게 기다렸다 다시 쓴다.
    (tests/harness/appctl.py 는 이 회차의 손댈 범위 밖 — 같은 문제가 다른 하네스에도 있으면 보고만.)"""

    def ev(self, js, timeout=15):
        for attempt in range(8):
            try:
                return super().ev(js, timeout=timeout)
            except PermissionError:
                RESULTS["notes"].append("명령 파일 교체 PermissionError — 재시도 %d" % (attempt + 1))
                time.sleep(0.4)
        raise PermissionError("명령 파일을 8번 시도해도 쓰지 못함")


class Ctx:
    def __init__(self, app, d, evid):
        self.app, self.d, self.evid = app, d, evid
        self.vs = winmouse.virtual_screen()
        self.home_cursor = winmouse.cursor_pos()

    def js(self, code, timeout=15):
        return self.d.ev(code, timeout=timeout)

    def wait(self, code, want=True, timeout=15):
        return self.d.wait_js(code, want, timeout=timeout, interval=0.4)

    def snap(self):
        s = self.js("H9.snap()")
        return s if isinstance(s, dict) else {}

    def over(self, sel):
        o = self.js("H9.over(%s)" % json.dumps(sel))
        return o if isinstance(o, dict) else {}

    def rclick(self, sel, label):
        """실제 마우스로 `sel` 요소의 가운데를 누른다. 누르기 전에 사용자 입력·맨 위 요소(DOM)·맨 위 창(OS)을 확인한다. 반환: 보냈는가."""
        GUARD.check("click-before:" + label)
        hwnd = hwnd_of(self.app)
        r = self.js("H9.rect(%s)" % json.dumps(sel))
        rec = {"label": label, "sel": sel, "sent": False}
        RESULTS["clicks"].append(rec)
        if not isinstance(r, dict):
            rec["why"] = "요소 없음"
            return False
        rec.update({k: r[k] for k in ("hit", "hitDesc", "disabled")})
        if r["disabled"]:
            rec["why"] = "단추가 비활성"
            return False
        if not r["hit"]:
            rec["why"] = "그 점의 맨 위 요소가 다름(오버레이?) " + str(r["hitDesc"])
            return False
        pt = wt.POINT(0, 0)
        user32.ClientToScreen(hwnd, ctypes.byref(pt))
        sx, sy = pt.x + round(r["cx"] * r["dpr"]), pt.y + round(r["cy"] * r["dpr"])
        rec["screen"] = [sx, sy]
        if winmouse.root_hwnd_at(sx, sy) != hwnd:
            winmouse.raise_window(hwnd)
            time.sleep(0.3)
            if winmouse.root_hwnd_at(sx, sy) != hwnd:
                rec["why"] = "OS 기준 그 점의 맨 위 창이 대시보드가 아님"
                return False
        winmouse.move_exact(sx, sy, self.vs)
        GUARD.stamp()
        time.sleep(0.15)
        winmouse.click_left()
        GUARD.stamp()
        rec["sent"] = True
        time.sleep(0.3)
        return True

    def click_ok(self, sel, label, verify_js=None, want=True, timeout=12):
        """눌러서 `verify_js` 가 `want` 가 되는지까지 본다."""
        sent = self.rclick(sel, label)
        if not sent:
            check(False, "실제 클릭 [%s]" % label, RESULTS["clicks"][-1].get("why"))
            return False
        if verify_js is None:
            check(True, "실제 클릭 [%s] 보냄" % label)
            return True
        ok, v = self.wait(verify_js, want, timeout)
        check(ok, "실제 클릭 [%s] → 화면이 바뀜" % label, v)
        return ok

    def tab(self, name):
        return self.click_ok("#tab-" + name, "탭 " + name, "document.getElementById('tab-%s').getAttribute('aria-selected')" % name, "true")

    def shot(self, name, scroll_sel=None):
        """캡처 전에 맨 위(또는 `scroll_sel` 의 맨 위)로 스크롤해 미리보기·결과 칸이 화면에 들어오게 한다."""
        try:
            if scroll_sel:
                self.js("(function(){var e=document.querySelector(%s);if(e)e.scrollIntoView({block:'start',behavior:'instant'});return 1})()" % json.dumps(scroll_sel))
            else:
                self.js("(function(){window.scrollTo({top:0,behavior:'instant'});return 1})()")
            time.sleep(0.5)
            return shot(self.app, self.evid, name)
        except Exception as e:  # noqa: BLE001
            check(False, "캡처 " + name, e)
            return None


BASE = {}


def wait_states(c, want, timeout=20):
    """상태 칸 키→상태 가 `want` 와 같아질 때까지. 반환 (같은가, 마지막 값)."""
    t0 = time.monotonic()
    got = {}
    while time.monotonic() - t0 < timeout:
        got = {r["key"]: r["st"] for r in c.snap().get("rows", [])}
        if got == want:
            return True, got
        time.sleep(0.8)
    return False, got


def wait_ready(c, timeout=25):
    ok, v = c.wait("H9.ready()", True, timeout)
    return ok


# ------------------------------------------------------------------ 단계

def step_a(c, tag, expect_lang):
    """표 읽기 — 범주 줄·13개 항목·등급 배지 글자·상태 칸."""
    ok = wait_ready(c)
    check(ok, "(%s) 표와 상태 칸이 채워짐(읽는 중 표시 없음)" % tag)
    s = c.snap()
    RESULTS["steps"]["snap_" + tag] = s
    rows = s.get("rows", [])
    check(s.get("lang") == expect_lang, "(%s) 화면 언어 = %s" % (tag, expect_lang), s.get("lang"))
    check(s.get("items") == 13 and len(rows) == 13, "(%s) 카탈로그 13개 · 표 줄 13개" % tag, (s.get("items"), len(rows)))
    cats = s.get("cats", [])
    totals = []
    for b in cats[1:]:
        m = re.search(r"(\d+)\s*/\s*(\d+)", b)
        totals.append(int(m.group(2)) if m else -1)
    check(len(cats) >= 2 and sum(totals) == 13, "(%s) 범주 줄: 전체 단추 + 범주 %d개, 항목 수 합 13" % (tag, max(len(cats) - 1, 0)), cats)
    gl = s.get("gl", {})
    grades = {k: 0 for k in gl}
    bad = []
    for r in rows:
        g = next((k for k, v in gl.items() if r["grade"].startswith(v)), None)
        if g is None:
            bad.append(r["grade"])
        else:
            grades[g] += 1
    check(not bad and sum(grades.values()) == 13, "(%s) 등급 배지 글자가 모두 안전/주의/위험 표기 %s" % (tag, gl), (grades, bad))
    check(grades.get("risk", 0) == 0, "(%s) 위험 항목 0개(경고 창 실제 클릭이 범위 밖인 까닭)" % tag, grades)
    states = [r["st"] for r in rows]
    check(all(x for x in states) and all(r["state"] and r["state"] not in ("?",) for r in rows), "(%s) 상태 칸 13개 모두 채워짐" % tag,
          [(r["key"], r["st"], r["state"]) for r in rows if not r["st"] or not r["state"]])
    check(not s.get("leak"), "(%s) 문구 키가 그대로 보이지 않음" % tag, s.get("leak"))
    if expect_lang == "en":
        check(not s.get("hangul"), "(%s) 영어 화면에 한글 없음" % tag, s.get("hangul"))
    return s


def over_check(c, tag, sel):
    """잘림·겹침 검사 결과를 기록한다. 항목이 하나라도 있으면 실패."""
    o = c.over(sel)
    col = c.js("H9.collide(%s)" % json.dumps("#panel-winset .ws-row")) if "#panel-winset" in sel else []
    wrap = c.js("H9.wrap(%s)" % json.dumps(sel))
    wrap = wrap if isinstance(wrap, list) else []
    ph = c.js("H9.ph(%s)" % json.dumps(sel))
    ph = ph if isinstance(ph, list) else []
    RESULTS["overflow"][tag] = {"scan": o, "cell_spill": col, "short_text_wrapped": wrap, "placeholder_clipped": ph}
    check(not ph, "(%s) 입력 칸 안내 글자가 칸 안에 다 들어감 [%d건]" % (tag, len(ph)), json.dumps(ph, ensure_ascii=False))
    check(o.get("n", 1) == 0 and o.get("scanned", 0) > 20 and o.get("docsw", 0) <= o.get("vw", 0) + 1 and not col,
          "(%s) 잘린·넘친 요소 0(검사한 요소 %s개) · 가로 스크롤 없음 · 칸 밖으로 번진 글자 0" % (tag, o.get("scanned")),
          json.dumps({"n": o.get("n"), "scanned": o.get("scanned"), "docsw": o.get("docsw"), "vw": o.get("vw"), "first": (o.get("list") or [])[:5], "spill": col[:5]}, ensure_ascii=False))
    if tag in ("a-ko", "d-en-winset"):
        f = c.js("H9.fit()")
        RESULTS["steps"]["fit_" + tag] = f
        # 13개 중 대부분(10개 이상)이 창 한 화면에 — 설명이 한 줄(말줄임)이라야 한다
        check(isinstance(f, dict) and f.get("total") == 13 and f.get("fit", 0) >= 10, "(%s) 항목 13개 중 10개 이상이 한 화면(창 높이 안)에 들어옴" % tag, f)
        check(o.get("clamp_total", 0) >= 13, "(%s) 설명 말줄임 칸 13개 모두 data-ws-clamp·title(전체 글) 표시 — 잘린 것 %s개는 일부러 한 말줄임" % (tag, o.get("clamp_cut")), (o.get("clamp_total"), o.get("clamp_cut")))
    kinds = sorted({(x["el"], x["txt"]) for x in wrap})
    check(not wrap, "(%s) 짧은 글자(머리글·배지·범위·상태·단추)가 글자 중간에서 줄바꿈되지 않음 [%d건]" % (tag, len(wrap)),
          json.dumps(kinds[:8], ensure_ascii=False))
    return o


def over_control(c):
    """검사기 자체의 대조군: 일부러 좁은 상자에 긴 글자를 넣으면 잡아내는가(잡지 못하면 위 '0건' 은 아무 뜻이 없다)."""
    c.js("(function(){var d=document.createElement('div');d.id='h9-ctl';d.style.cssText='width:40px;overflow:hidden;white-space:nowrap;text-overflow:ellipsis';"
         "d.textContent='아주 긴 글자 아주 긴 글자 아주 긴 글자';document.getElementById('panel-winset').appendChild(d);return 1})()")
    o = c.over("#panel-winset")
    c.js("(function(){var d=document.getElementById('h9-ctl');if(d)d.remove();return 1})()")
    caught = any("h9-ctl" in (x.get("el") or "") or "아주 긴" in (x.get("txt") or "") for x in o.get("list", [])) or any(
        x.get("el", "").startswith("DIV.") and "sw" in x.get("why", "") for x in o.get("list", []))
    check(caught and o.get("n", 0) >= 1, "(검사기 대조군) 일부러 잘리게 만든 상자를 검사기가 잡아냄", json.dumps(o.get("list", [])[:3], ensure_ascii=False))
    gone = c.js("document.getElementById('h9-ctl')===null")
    check(gone is True, "(검사기 대조군) 대조군 요소를 지움")


def pick(c, key, label):
    return c.click_ok('#panel-winset .ws-check[data-key="%s"]' % key, label, "document.querySelector('#panel-winset .ws-check[data-key=\"%s\"]').checked" % key, True)


def sweep(c, tag):
    """(e) 대화상자·미리보기를 닫은 뒤: 다른 탭 단추와 범주 단추가 실제 마우스로 눌리는가."""
    t = c.js("H9.top()")
    RESULTS["steps"]["top_" + tag] = t
    check(isinstance(t, dict) and t["dialogs"] == 0 and t["wsDlg"] == 0 and t["inert"] == 0 and not str(t["top"]).startswith("DIALOG"),
          "(e/%s) 닫은 뒤 문서에 <dialog>·inert 남지 않음, 화면 가운데 맨 위가 대화상자가 아님" % tag, t)
    c.tab("home")
    c.tab("settings")
    c.tab("winset")
    wait_ready(c, 20)
    s = c.snap()
    cats = [x.split("|")[0] for x in s.get("cats", [])]
    n_cat = len(cats) - 1
    for i in range(1, n_cat + 1):
        sel = "#panel-winset .ws-cats button:nth-child(%d)" % (i + 1)
        ok = c.click_ok(sel, "범주 %d (%s)" % (i, cats[i][:12]), "document.querySelector('%s').getAttribute('aria-pressed')" % sel, "true")
        if ok:
            s2 = c.snap()
            m = re.search(r"/\s*(\d+)", cats[i])
            check(m and len(s2.get("rows", [])) == int(m.group(1)), "(e/%s) 범주 %d 누르면 표가 그 범주 항목 수(%s)만 보임" % (tag, i, m.group(1) if m else "?"), len(s2.get("rows", [])))
    c.click_ok("#panel-winset .ws-cats button:nth-child(1)", "범주 전체", "document.querySelectorAll('#panel-winset .ws-row').length", 13)
    c.tab("diagnostics")
    c.tab("winset")


def run(exe, evid, args):
    # 시작 전 사용자 입력 확인 — 앱을 띄우기 전이므로 기다려도 안전하다
    t0 = time.monotonic()
    while True:
        idle = winlib.user_idle_seconds()
        if idle >= IDLE_MIN_S:
            break
        if time.monotonic() - t0 > args.idle_wait:
            RESULTS["aborted"] = "사용자 사용 중 — 중단(시작 전 유휴 %.0f초 < %d초, %d초 기다림)" % (idle, IDLE_MIN_S, args.idle_wait)
            print("ABORT " + RESULTS["aborted"], flush=True)
            return
        time.sleep(3)
    RESULTS["idle_reports"].append({"where": "start", "user_idle_s": round(winlib.user_idle_seconds(), 1)})

    app = App(exe, "r9s9", ARGS)
    ctx = None
    try:
        app.start()
        s0.winlib_wait_bar(app)
        app.command("set capture_exclude=0", settle=1.0)
        d = RDash(app)
        n = len(app.events_lines())
        GUARD.check("before-dashboard-open")
        app.command("dashboard open home", settle=0.5)
        check(app.wait_event("dashboard-page-loaded", timeout=30, since=n) is not None, "대시보드 열림(시험 모드 + 가짜 뒷단)")
        ctx = Ctx(app, d, evid)
        for h in HELPERS:
            d.ev(h)
        check(d.ev("typeof H9.rect+typeof H9.snap+typeof H9.over+typeof H9.collide+typeof H9.wrap+typeof H9.ph+typeof H9.top+typeof H9.ready+typeof H9.fit") == "function" * 9,
              "시험용 DOM 도우미 9개 주입")
        w = winlib.find_window([app.pid], "pcdeck-dashboard")
        RESULTS["steps"]["window"] = {"rect": w["rect"] if w else None, "dpr": d.ev("window.devicePixelRatio"), "viewport": d.ev("innerWidth+'x'+innerHeight")}
        winmouse.raise_window(hwnd_of(app))
        time.sleep(0.5)

        # ---- 한국어로 맞춘다(시험 홈 설정만 바뀐다)
        STEP["cur"] = "setup"
        lang0 = ctx.js("PC.wsText.lang()")
        RESULTS["steps"]["lang_initial"] = lang0
        if lang0 != "ko":
            note("처음 언어 %s — 설정 탭에서 한국어로 맞춤(시험 홈 설정만)" % lang0)
            ctx.tab("settings")
            ctx.click_ok('#card-language .ws-lang[data-value="ko"]', "언어 한국어", "PC.wsText.lang()", "ko")
        ctx.tab("winset")

        # ================= (a)
        STEP["cur"] = "a"
        GUARD.check("a")
        s_a = step_a(ctx, "a-ko", "ko")
        BASE.update({r["key"]: r["st"] for r in s_a.get("rows", [])})
        RESULTS["steps"]["baseline_states"] = dict(BASE)
        over_check(ctx, "a-ko", "#panel-winset")
        over_control(ctx)
        ctx.shot("a-winset-ko.png")

        # ================= (b)
        STEP["cur"] = "b"
        GUARD.check("b")
        rows0 = {r["key"]: r for r in ctx.snap().get("rows", [])}
        RESULTS["steps"]["b_grades"] = {k: (rows0[k]["grade"], rows0[k]["state"]) for k in (KEY_TRANSP, KEY_FEED) if k in rows0}
        check(KEY_TRANSP in rows0 and KEY_FEED in rows0, "(b) 투명 효과·피드백 빈도 항목이 표에 있음", list(rows0))
        g1, g2 = rows0.get(KEY_TRANSP, {}).get("grade"), rows0.get(KEY_FEED, {}).get("grade")
        note("고른 두 항목의 등급: 투명 효과=%s · 피드백 빈도=%s" % (g1, g2))
        pick(ctx, KEY_TRANSP, "투명 효과 체크")
        ok, _ = ctx.wait("document.querySelectorAll('#panel-winset .ws-pv-item').length", 1, 10)
        check(ok, "(b) 하나 고르면 미리보기 칸에 항목 1개")
        pick(ctx, KEY_FEED, "피드백 빈도 체크")
        ok, _ = ctx.wait("document.querySelectorAll('#panel-winset .ws-pv-item').length", 2, 10)
        ok2, _ = ctx.wait("document.querySelector('#panel-winset .ws-apply').disabled", False, 10)
        s = ctx.snap()
        RESULTS["steps"]["b_preview"] = {"pv": s.get("pv"), "counts": s.get("counts")}
        check(ok and ok2, "(b) 둘 고르면 미리보기 2개 · [적용] 활성", (s.get("pvItems"), s.get("applyDisabled")))
        pv = s.get("pv", "")
        check("→" in pv and rows0[KEY_TRANSP]["name"] in pv and rows0[KEY_FEED]["name"] in pv, "(b) 미리보기: 두 이름 · 지금 값 → 바꿀 값", pv[:300])
        check(not s.get("leak"), "(b) 미리보기에 문구 키 노출 없음", s.get("leak"))
        ctx.shot("b-preview-ko.png")
        over_check(ctx, "b-preview-ko", "#panel-winset")
        ctx.click_ok("#panel-winset .ws-apply", "[적용]", "document.querySelector('#panel-winset .ws-result').hidden", False, 20)
        s = ctx.snap()
        RESULTS["steps"]["b_result"] = {"result": s.get("result")}
        check(bool(s.get("result")) and s.get("resultRows") == 2, "(b) 결과 줄 + 행 2개", s.get("result"))
        check(s.get("dialogs") == 0, "(b) 위험 항목이 없어 경고 창 없이 적용됨(대화상자 0)", s.get("dialogs"))
        ok, _ = ctx.wait("JSON.stringify(Array.prototype.map.call(document.querySelectorAll('#panel-winset .ws-state'),function(x){return x.getAttribute('data-state')}).filter(function(x){return x==='applied'}).length)", "2", 15)
        s = ctx.snap()
        after = {r["key"]: r["st"] for r in s.get("rows", [])}
        check(after.get(KEY_TRANSP) == "applied" and after.get(KEY_FEED) == "applied", "(b) 적용 뒤 두 항목의 상태 칸이 '적용됨'으로 다시 읽힘", after)
        ctx.shot("b-result-ko.png")

        # ================= (c)
        STEP["cur"] = "c"
        GUARD.check("c")
        ctx.tab("settings")
        ok, _ = ctx.wait("document.querySelectorAll('#card-winset-history .ws-batch').length>0", True, 15)
        check(ok, "(c) 설정 탭 변경 기록 칸에 묶음이 보임")
        h = ctx.js("JSON.stringify({text:document.getElementById('card-winset-history').innerText,batches:document.querySelectorAll('#card-winset-history .ws-batch').length,"
                   "rows:document.querySelectorAll('#card-winset-history .ws-hist-row').length,revertBtn:document.querySelectorAll('#card-winset-history .ws-revert').length})")
        RESULTS["steps"]["c_history_before"] = h
        check(isinstance(h, dict) and h["rows"] >= 2 and h["revertBtn"] >= 2 and rows0[KEY_TRANSP]["name"] in h["text"], "(c) 기록 행 ≥2 · 되돌리기 단추 ≥2 · 항목 이름", h)
        ctx.shot("c-history-before.png", "#card-winset-history")
        over_check(ctx, "c-history-ko", "#card-winset-history")
        ctx.click_ok("#card-winset-history .ws-batch:first-of-type .ws-revert-batch", "묶음 [되돌리기]",
                     "document.querySelectorAll('#card-winset-history .ws-revert').length", 0, 20)
        h = ctx.js("JSON.stringify({status:(document.querySelector('#card-winset-history .status')||{}).textContent,text:document.getElementById('card-winset-history').innerText,dialogs:document.querySelectorAll('dialog').length})")
        RESULTS["steps"]["c_history_after"] = h
        check(isinstance(h, dict) and h["status"], "(c) 되돌린 결과 줄", h)
        ctx.shot("c-history-reverted.png", "#card-winset-history")
        ctx.tab("winset")
        wait_ready(ctx, 20)
        ok, after = wait_states(ctx, BASE)
        check(ok, "(c) 되돌린 뒤 Windows 설정 탭 상태 칸 13개가 처음(a)과 똑같음(두 항목 %s → %s)" % (BASE.get(KEY_TRANSP), after.get(KEY_TRANSP)), after)

        # ================= (d)
        STEP["cur"] = "d"
        GUARD.check("d")
        ctx.tab("settings")
        ctx.click_ok('#card-language .ws-lang[data-value="en"]', "언어 English", "PC.wsText.lang()", "en", 20)
        ctx.tab("winset")
        ok, v = ctx.wait("PC.wsText.lang()==='en'&&!/[가-힣]/.test(document.querySelector('#panel-winset .ws-cats').textContent)&&H9.ready()", True, 30)
        check(ok, "(d) 영어 화면으로 다시 그려짐(범주 줄에 한글 없음 · 표 읽기 끝)", v)
        step_a(ctx, "d-en", "en")
        over_check(ctx, "d-en-winset", "#panel-winset")
        ctx.shot("d-winset-en.png")
        # 영어 미리보기(가장 긴 문장이 나오는 곳)
        pick(ctx, KEY_TRANSP, "EN 투명 효과 체크")
        pick(ctx, KEY_FEED, "EN 피드백 빈도 체크")
        ok, _ = ctx.wait("document.querySelectorAll('#panel-winset .ws-pv-item').length", 2, 10)
        s = ctx.snap()
        check(ok and not s.get("hangul") and not s.get("leak"), "(d) 영어 미리보기 2개 · 한글/문구 키 없음", (s.get("hangul"), s.get("leak")))
        RESULTS["steps"]["d_preview_en"] = s.get("pv")
        over_check(ctx, "d-en-preview", "#panel-winset")
        ctx.shot("d-preview-en.png")
        ctx.click_ok("#panel-winset .ws-clear", "[선택 지우기] EN", "document.querySelectorAll('#panel-winset .ws-pv-item').length", 0, 10)
        ctx.tab("settings")
        ok, _ = ctx.wait("document.querySelectorAll('#card-winset-history .ws-batch').length>0&&!/[가-힣]/.test(document.getElementById('card-winset-history').innerText)", True, 15)
        hh = ctx.js("document.getElementById('card-winset-history').innerText.match(/[가-힣]+/g)||[]")
        check(ok, "(d) 설정 탭 변경 기록·화면 언어 칸도 영어(한글 없음)", hh)
        over_check(ctx, "d-en-settings", "#card-winset-history,#card-language")
        ctx.shot("d-settings-en.png", "#card-language")
        ctx.click_ok('#card-language .ws-lang[data-value="ko"]', "언어 한국어(복귀)", "PC.wsText.lang()", "ko", 20)
        ctx.tab("winset")
        ok, v = ctx.wait("PC.wsText.lang()==='ko'&&/[가-힣]/.test(document.querySelector('#panel-winset .ws-cats').textContent)&&H9.ready()", True, 30)
        check(ok, "(d) 한국어로 되돌아와 표가 다시 한국어", v)
        step_a(ctx, "d-ko-back", "ko")
        ctx.shot("d-winset-ko-back.png")

        # ================= (e)
        STEP["cur"] = "e"
        GUARD.check("e")
        # 대조군: 화면 전체를 덮는 투명 래퍼가 있으면 이 하네스가 '그 점의 맨 위 요소가 다름' 으로 잡아내는가(안 잡히면 아래 클릭 통과는 뜻이 없다)
        ctx.js("(function(){var d=document.createElement('div');d.id='h9-cover';d.style.cssText='position:fixed;inset:0;z-index:99999;background:transparent';document.body.appendChild(d);return 1})()")
        r = ctx.js("H9.rect('#tab-home')")
        ctx.js("(function(){var d=document.getElementById('h9-cover');if(d)d.remove();return 1})()")
        check(isinstance(r, dict) and r.get("hit") is False,"(e 대조군) 투명 덮개가 있으면 단추 위 맨 위 요소가 다르다고 잡아냄", r)
        r = ctx.js("H9.rect('#tab-home')")
        check(isinstance(r, dict) and r.get("hit") is True, "(e 대조군) 덮개를 치우면 다시 눌릴 수 있다고 나옴", r)
        # ① 미리보기를 비운 뒤
        pick(ctx, KEY_TRANSP, "e 투명 효과 체크")
        ctx.wait("document.querySelectorAll('#panel-winset .ws-pv-item').length", 1, 10)
        ctx.click_ok("#panel-winset .ws-clear", "[선택 지우기]", "document.querySelectorAll('#panel-winset .ws-pv-item').length", 0, 10)
        sweep(ctx, "미리보기 닫은 뒤")
        # ② 대화상자를 [취소] 로 닫은 뒤 — 적용 하나를 남겨 [전체 되돌리기] 가 활성이 되게 한다
        pick(ctx, KEY_TRANSP, "e2 투명 효과 체크")
        ctx.wait("document.querySelector('#panel-winset .ws-apply').disabled", False, 10)
        ctx.click_ok("#panel-winset .ws-apply", "[적용] (e)", "document.querySelector('#panel-winset .ws-result').hidden", False, 20)
        ctx.tab("settings")
        ctx.wait("document.querySelector('#card-winset-history .ws-revert-all')&&!document.querySelector('#card-winset-history .ws-revert-all').disabled", True, 15)
        ctx.click_ok("#card-winset-history .ws-revert-all", "[전체 되돌리기]", "document.querySelectorAll('dialog.ws-dialog[open]').length", 1, 10)
        t = ctx.js("H9.top()")
        RESULTS["steps"]["top_dialog_open"] = t
        ctx.shot("e-dialog-open.png")
        ctx.click_ok("dialog.ws-dialog .dlg-actions button:nth-child(1)", "대화상자 [취소]", "document.querySelectorAll('dialog').length", 0, 10)
        sweep(ctx, "대화상자 닫은 뒤")
        # ③ 대화상자에서 [전체 되돌리기] 를 실제로 눌러 끝까지(시험 홈의 가짜 값 정리)
        ctx.tab("settings")
        ctx.click_ok("#card-winset-history .ws-revert-all", "[전체 되돌리기](2)", "document.querySelectorAll('dialog.ws-dialog[open]').length", 1, 10)
        ctx.click_ok("dialog.ws-dialog .dlg-actions button:nth-child(2)", "대화상자 [전체 되돌리기] 확인", "document.querySelectorAll('dialog').length", 0, 10)
        ok, v = ctx.wait("document.querySelectorAll('#card-winset-history .ws-revert').length", 0, 20)
        check(ok, "(e) 확인 창의 [전체 되돌리기] → 되돌릴 행 0", v)
        ctx.tab("winset")
        ok, after = wait_states(ctx, BASE)
        check(ok, "(e) 전체 되돌린 뒤 상태 칸 13개가 처음(a)과 똑같음", after)
        ctx.shot("e-final.png")
        note("경고 창(위험 항목) 실제 클릭: 미확인(위험 항목 없음 — 내장 카탈로그에 위험 등급 0)")
        GUARD.check("end")
        app.command("dashboard close", settle=1.0)
    except UserActive as e:
        RESULTS["aborted"] = "사용자 사용 중 — 중단: %s" % e
        print("ABORT " + RESULTS["aborted"], flush=True)
    finally:
        if ctx is not None:
            winmouse.restore_cursor(ctx.home_cursor[0], ctx.home_cursor[1], ctx.vs)
        try:
            RESULTS["exit"] = app.quit()
        except Exception as e:  # noqa: BLE001
            RESULTS["exit"] = "quit 실패: %s" % e
        RESULTS["events_tail"] = app.events_text()[-2500:]
        app.cleanup()


def main():
    ap = argparse.ArgumentParser()
    ap.add_argument("--exe", default=str(REPO / "target" / "debug" / "pcdeck.exe"))
    ap.add_argument("--idle-wait", type=int, default=120, help="시작 전 사용자 유휴 60초를 기다릴 최대 시간(앱을 띄우기 전)")
    a = ap.parse_args()
    hygiene.require_free_disk(what="R9 S9 Windows 설정 화면")
    stamp = winlib.stamp()
    evid = pathlib.Path(os.environ["TEMP"]).resolve() / ("pcdeck-r9s9-evidence-" + stamp)
    # R-018: 증거 폴더도 이 실행이 만든 시험 자료다 — 만들기 전에 등록(같은 접두어의 낡은 폴더는 이때 치워진다), 끝에 try/finally 로 정리.
    # 증거 PNG·JSON 을 보려면 PCDECK_KEEP_TEST_DIRS=1 로 돌린다(그러면 남기고 같은 접두어의 최근 5개만 둔다).
    hygiene.own(evid)
    evid.mkdir(parents=True)
    try:
        run(pathlib.Path(a.exe), evid, a)
    finally:
        fails = [c for c in RESULTS["checks"] if not c["ok"]]
        (evid / "s9-result.json").write_text(json.dumps(RESULTS, ensure_ascii=False, indent=1), encoding="utf-8")
        print("evidence: %s (%s)" % (evid, "남김 — PCDECK_KEEP_TEST_DIRS=1" if hygiene.keep() else "끝나면 지워짐 — 보려면 PCDECK_KEEP_TEST_DIRS=1"))
        print("== s9_winset: %d PASS / %d FAIL%s" % (len(RESULTS["checks"]) - len(fails), len(fails), (" / ABORT: " + RESULTS["aborted"]) if RESULTS["aborted"] else ""))
        if not hygiene.keep():  # 남김 모드는 프로세스 끝 청소(atexit)가 표식을 넣고 최근 5개만 둔다
            hygiene.release(evid)
    sys.exit(0 if not fails and not RESULTS["aborted"] else 1)


if __name__ == "__main__":
    main()
