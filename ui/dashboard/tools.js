'use strict';
/* "도구" 탭 (R12-T6, F-31~F-34 · SPEC-R12 §4 T6) — 하위 탭 4개를 잇고 탭이 보일 때 필요한 것만 읽는다.
     tools-common.js   문구 · 오류 글자 · 촘촘한 표 · 꼬리표 · 확인 창 · 응답 모양 검사
     tools-startup.js  시작 프로그램           tools-tasks.js   예약 작업
     tools-apps.js     기본 앱                 tools-pcinfo.js  이 PC 정보
   - 주소 조각은 #tools. 하위 탭은 탭 목록(role=tablist) — 화살표·Home·End 로 옮긴다.
   - 목록은 하위 화면을 처음 열 때·[다시 읽기]·동작 뒤·목록 토큰이 곧 만료될 때만 읽는다(5초 갱신이 열거를 매번 하지 않게). 확인 창이 열려 있으면 다시 읽지 않는다.
   - 이 PC 정보 화면이 보이는 동안 본체에 dashboard.capture_view{sensitive:true} 를, 그 화면을 떠나면(다른 하위 탭·다른 탭) {sensitive:false} 를 보낸다(M-7 ①).
     본체가 설정(capture_exclude)이 켜져 있는데 제외가 걸리지 않았다고 답하면 "PC 정보가 화면 공유에 보일 수 있습니다" 를 보인다.
   - 언어가 바뀌면 틀을 다시 짓고 목록을 다시 읽는다(본체가 준 자리·상태·이유 글자도 새 언어로). */
(function (global) {
  const PC = global.PC;
  const h = PC.dom.h;
  const t = (key, params) => PC.wsText.t(key, params);
  const SUBS = ['startup', 'tasks', 'apps', 'pcinfo'];
  const MOD = { startup: () => PC.toolsStartup, tasks: () => PC.toolsTasks, apps: () => PC.toolsApps, pcinfo: () => PC.toolsPc };

  let current = 'startup';
  let tabVisible = false;
  let sensitive = false;
  let built = false;
  const panes = {};
  const buttons = {};

  /** 이 PC 정보 화면이 보이는가를 본체에 알린다(바뀔 때만). 답이 "켜져 있는데 제외 안 됨" 이면 경고 줄. */
  async function notifyCapture() {
    const want = tabVisible && current === 'pcinfo';
    if (want === sensitive) return;
    sensitive = want;
    try {
      const r = await PC.bridge.call('dashboard.capture_view', { sensitive: want });
      if (want && sensitive) PC.toolsPc.setCaptureWarn(!!(r && r.wanted === true && r.excluded !== true));
    } catch (e) {
      // 알리지 못했으면 걸렸다고 말할 수 없다 — 보이는 동안에는 경고 줄을 켠다
      if (want && sensitive) PC.toolsPc.setCaptureWarn(true);
    }
    if (!want) PC.toolsPc.setCaptureWarn(false);
  }

  function build() {
    const root = document.getElementById('tools-root');
    if (!root) return;
    built = true;
    const nav = h('div', { class: 'tl-subtabs', role: 'tablist', 'aria-label': t('tools.ui.sub_label') });
    SUBS.forEach((s) => {
      const b = h('button', { type: 'button', role: 'tab', id: 'tools-sub-' + s, 'aria-controls': 'tools-pane-' + s, 'aria-selected': String(s === current),
        text: t('tools.ui.sub.' + s), data: { sub: s } });
      b.tabIndex = s === current ? 0 : -1;
      b.addEventListener('click', () => show(s));
      b.addEventListener('keydown', onKey);
      buttons[s] = b;
      nav.appendChild(b);
    });
    const kids = [nav];
    SUBS.forEach((s) => {
      panes[s] = h('div', { class: 'tl-pane', role: 'tabpanel', id: 'tools-pane-' + s, 'aria-labelledby': 'tools-sub-' + s, hidden: s !== current });
      kids.push(panes[s]);
    });
    PC.dom.fill(root, kids);
    SUBS.forEach((s) => MOD[s]().mount(panes[s]));
    const tab = document.getElementById('tab-tools');
    if (tab) tab.textContent = t('tools.ui.tab');
  }

  function onKey(ev) {
    const i = SUBS.indexOf(current);
    let next = -1;
    if (ev.key === 'ArrowRight') next = (i + 1) % SUBS.length;
    else if (ev.key === 'ArrowLeft') next = (i + SUBS.length - 1) % SUBS.length;
    else if (ev.key === 'Home') next = 0;
    else if (ev.key === 'End') next = SUBS.length - 1;
    if (next < 0) return;
    if (ev.preventDefault) ev.preventDefault();
    show(SUBS[next]);
    buttons[SUBS[next]].focus();
  }

  /** 하위 탭을 바꾼다. 이 PC 정보를 떠나면 보인 일련번호를 다시 가린다. */
  function show(sub) {
    if (SUBS.indexOf(sub) < 0) sub = 'startup';
    if (!built) build();
    if (current === 'pcinfo' && sub !== 'pcinfo') PC.toolsPc.onHide();
    current = sub;
    SUBS.forEach((s) => {
      const on = s === sub;
      if (buttons[s]) { buttons[s].setAttribute('aria-selected', String(on)); buttons[s].tabIndex = on ? 0 : -1; }
      if (panes[s]) panes[s].hidden = !on;
    });
    notifyCapture();
    return MOD[sub]().refresh(false);
  }

  /** 탭이 보일 때마다(전환 · 5초 주기). */
  async function refresh() {
    try {
      await PC.wsText.ensure();
    } catch (e) {
      // 문구 표를 못 받아도 틀은 짓는다(키 그대로 보여 누락이 드러난다)
    }
    if (!built) build();
    if (PC.wsUi.isOpen()) return;
    await MOD[current]().refresh(false);
  }

  /** 대시보드 탭이 바뀔 때(main.js show) — 도구 탭을 떠나면 이 PC 정보 화면도 보이지 않는 것이다. */
  function onTab(tab) {
    const was = tabVisible;
    tabVisible = tab === 'tools';
    if (was && !tabVisible && current === 'pcinfo') PC.toolsPc.onHide();
    notifyCapture();
  }

  function onLanguage() {
    SUBS.forEach((s) => MOD[s]().reset());
    built = false;
    build();
    if (tabVisible) MOD[current]().refresh(true);
  }

  function start() {
    PC.wsText.onChange(onLanguage);
  }

  global.PC.tools = { start: start, refresh: refresh, show: show, onTab: onTab, current: () => current, sensitive: () => sensitive };
})(window);
