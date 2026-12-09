'use strict';
/* 설정 탭의 "화면 언어" 칸 (F-36.1 · 03 §2.3 "언어" 칸): 자동(Windows 따름) / 한국어 / English — config.set ui_language.
   저장하면 본체가 지금 언어를 바꾸고 실제 언어로 ack 한 뒤 응답한다. 그 다음 i18n.table 을 다시 받으면 새 언어 표라서 "Windows 설정" 탭·변경 기록 칸이 새 언어로
   다시 그려진다(문구 표 이전 전의 다른 탭은 그대로 한국어 — 기존 화면 문구 이전은 R13). 글자는 모두 PC.wsText 의 문구 키다. */
(function (global) {
  const PC = global.PC;
  const h = PC.dom.h;
  const t = (key, params) => PC.wsText.t(key, params);
  const CHOICES = ['auto', 'ko', 'en'];
  let box = null;
  let status = null;
  let saved = 'auto';
  let saving = false;
  let buttons = {};

  function label(choice) {
    return choice === 'auto' ? t('i18n.language.auto', { language: t('i18n.language.' + PC.wsText.lang()) }) : t('i18n.language.' + choice);
  }

  function setStatus(kind, text) {
    if (!status) return;
    status.className = 'status ' + kind;
    status.textContent = text || '';
  }

  function paint() {
    CHOICES.forEach((c) => buttons[c].setAttribute('aria-pressed', String(c === saved)));
  }

  function build() {
    box = document.getElementById('card-language');
    if (!box) return;
    status = h('p', { class: 'status', role: 'status', 'aria-live': 'polite' });
    buttons = {};
    const group = h('div', { class: 'hist-seg', role: 'group', 'aria-label': t('winset.ui.lang_title') });
    CHOICES.forEach((c) => {
      buttons[c] = h('button', { type: 'button', class: 'ws-lang', text: label(c), data: { value: c }, 'aria-pressed': 'false', on: { click: () => choose(c) } });
      group.appendChild(buttons[c]);
    });
    PC.dom.fill(box, h('h2', { text: t('winset.ui.lang_title') }), h('p', { class: 'hint', text: t('winset.ui.lang_hint') }), group, status);
    paint();
  }

  async function read() {
    if (saving) return;
    try {
      await PC.wsText.ensure();
      if (!box) build();
      if (!box) return;
      const r = await PC.bridge.call('config.get', { keys: ['ui_language'] });
      const e = r && Array.isArray(r.entries) ? r.entries[0] : null;
      if (e && CHOICES.indexOf(e.value) >= 0) { saved = e.value; paint(); }
    } catch (e) {
      setStatus('failed', PC.wsText.errorText(e));
    }
  }

  async function choose(value) {
    if (saving || value === saved) return;
    saving = true;
    setStatus('pending', t('winset.ui.lang_saving'));
    try {
      const r = await PC.bridge.call('config.set', { key: 'ui_language', value: value });
      saved = value;
      await PC.wsText.load();
      if (!box || !box.isConnected) build();
      paint();
      setStatus(r && r.entry && r.entry.state === 'applied' ? 'applied' : 'pending', t(r && r.entry && r.entry.state === 'applied' ? 'winset.ui.lang_done' : 'winset.ui.lang_pending'));
    } catch (e) {
      setStatus('failed', PC.wsText.errorText(e));
    } finally {
      saving = false;
    }
  }

  function start() {
    PC.wsText.onChange(() => build());
  }

  global.PC.wsLang = { start: start, refresh: read };
})(window);
