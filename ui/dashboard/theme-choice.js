'use strict';
/* 설정 탭의 "화면 테마" 칸 (F-39.2 · SPEC-R13 D-8): 자동(Windows 앱 모드 따름) / 어둡게 / 밝게 — config.set ui_theme. 화면 언어 칸(winset-lang.js)과 같은 모양.
   저장하면 앱이 지금 테마를 다시 판정해 ack 하고(어떤 값이든 고대비가 켜져 있으면 고대비), 바뀐 테마는 `theme.changed` 알림으로 오며 theme.js 가
   <html data-theme> 을 바꾼다 — 다시 시작이 필요 없다. 고대비는 고르는 값이 아니라 Windows 상태라 이 칸에 선택지가 없고, 켜져 있으면 안내 한 줄만 보인다.
   글자는 모두 PC.t 의 문구 키다. */
(function (global) {
  const PC = global.PC;
  const h = PC.dom.h;
  const t = (key, params) => PC.t(key, params);
  const CHOICES = ['auto', 'dark', 'light'];
  let box = null;
  let status = null;
  let notice = null;
  let saved = 'dark';
  let saving = false;
  let buttons = {};

  function setStatus(kind, text) {
    if (!status) return;
    status.className = 'status ' + kind;
    status.textContent = text || '';
  }

  /** 자동 단추 글자 — 지금 자동이 고르는 테마를 함께 보인다("자동 (어둡게)" — 화면 언어 칸의 "자동(한국어)" 와 같은 꼴). 고대비는 고르는 값이 아니라 여기 넣지 않는다. */
  function autoLabel() {
    const info = PC.theme.info();
    return t('dash.theme.auto_with', { theme: t('dash.theme.' + (info && info.apps_light ? 'light' : 'dark')) });
  }

  function paint() {
    if (buttons.auto) buttons.auto.textContent = autoLabel();
    CHOICES.forEach((c) => { if (buttons[c]) buttons[c].setAttribute('aria-pressed', String(c === saved)); });
    const info = PC.theme.info();
    if (notice) notice.hidden = !(info && info.high_contrast_overrides);
  }

  function build() {
    box = document.getElementById('card-theme');
    if (!box) return;
    status = h('p', { class: 'status', role: 'status', 'aria-live': 'polite' });
    notice = h('p', { class: 'note warn', role: 'status', text: t('dash.theme.hc_notice'), hidden: true });
    buttons = {};
    const group = h('div', { class: 'hist-seg', role: 'group', 'aria-label': t('dash.theme.title') });
    CHOICES.forEach((c) => {
      buttons[c] = h('button', { type: 'button', class: 'ws-theme', text: c === 'auto' ? autoLabel() : t('dash.theme.' + c), data: { value: c }, 'aria-pressed': 'false', on: { click: () => choose(c) } });
      group.appendChild(buttons[c]);
    });
    PC.dom.fill(box, h('h2', { text: t('dash.theme.title') }), h('p', { class: 'hint', text: t('dash.theme.hint') }), group, notice, status);
    paint();
  }

  async function read() {
    if (saving) return;
    try {
      await PC.t.ready();
      if (!box || !box.isConnected) build();
      if (!box) return;
      const r = await PC.bridge.call('config.get', { keys: ['ui_theme'] });
      const e = r && Array.isArray(r.entries) ? r.entries[0] : null;
      if (e && CHOICES.indexOf(e.value) >= 0) saved = e.value;
      await PC.theme.load().catch(() => {});
      paint();
    } catch (e) {
      setStatus('failed', PC.t.errorMessage(e));
    }
  }

  async function choose(value) {
    if (saving || value === saved) return;
    saving = true;
    setStatus('pending', t('dash.theme.saving'));
    try {
      const r = await PC.bridge.call('config.set', { key: 'ui_theme', value: value });
      saved = value;
      await PC.theme.load().catch(() => {});
      paint();
      const applied = !!(r && r.entry && r.entry.state === 'applied');
      setStatus(applied ? 'applied' : 'pending', t(applied ? 'dash.theme.done' : 'dash.theme.pending'));
    } catch (e) {
      setStatus('failed', PC.t.errorMessage(e));
    } finally {
      saving = false;
    }
  }

  function start() {
    PC.t.onChange(() => build());
    // 고대비 켬·끔이 따로 일어나도(theme.changed) 안내 줄을 맞춘다
    PC.theme.onChange(() => paint());
  }

  global.PC.themeChoice = { start: start, refresh: read };
  start();
})(window);
