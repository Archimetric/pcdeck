'use strict';
/* 요약 내보내기 (R6 S2 — F-17, 문구 원본 = 03 [R6 S2] 줄). 홈 "나의 기록" 카드의 [요약 내보내기] → 미리보기 대화상자.
   - 대화상자는 **열 때 DOM 에 넣고 닫으면 DOM 에서 뺀다**(오버레이 클릭 흡수 함정 — display:none · inert · 투명 덮개로 남기지 않는다).
     표준 <dialog> + showModal 이라 화면 전체를 덮는 래퍼 요소가 없다(배경은 ::backdrop). 한 번에 하나만 열린다.
   - 미리보기(summary.preview)가 돌려준 json 전체를 그대로 보여 준다. 저장될 파일의 내용이 이 글자와 같다(본체가 그 바이트열을 쥐고 있다가
     토큰으로 그대로 저장한다) — 화면은 내용도 경로도 보내지 않고 토큰만 보낸다. 저장 위치는 사용자가 Windows 저장 대화상자에서 고른다.
   - 별칭을 바꾸면 새 미리보기를 받는다. 새 미리보기가 올 때까지 [저장] 은 꺼져 있다(미리본 별칭과 저장될 별칭이 달라지는 틈이 없다).
   - 토큰은 1회용이다 — 저장하든 위치 고르기를 취소하든 소진되므로 그 뒤에는 화면이 새 미리보기를 다시 받는다.
   - 글자는 모두 textContent 로만 넣는다(본체가 준 값이 마크업으로 해석될 길 없음). */
(function (global) {
  const PC = global.PC;
  const h = PC.dom.h;
  const $ = (id) => document.getElementById(id);

  /** 글자 = 문구 표(dash.summary.*)의 지금 언어. 대화상자는 열 때마다 새로 만들므로 언어가 바뀐 뒤에 열면 새 언어다(언어는 설정 탭에서만 바뀌고, 홈을 떠나면 닫힌다). */
  const T = (key, params) => PC.t('dash.summary.' + key, params);
  const ALIAS_DEBOUNCE_MS = 350;
  const PREVIEW_TIMEOUT_MS = 20000;
  const SAVE_TIMEOUT_MS = 30 * 60 * 1000; // 사용자가 저장 대화상자에서 고르는 시간

  // 열려 있는 대화상자 하나의 상태. seq = 미리보기 요청 번호(늦게 온 옛 응답을 버린다)
  const state = { dlg: null, el: null, token: null, seq: 0, saving: false, timer: 0 };

  function setStatus(kind, text) {
    if (!state.el) return;
    state.el.status.className = kind ? 'status ' + kind : 'status';
    state.el.status.textContent = text || '';
  }

  function refreshButtons() {
    if (!state.el) return;
    state.el.save.disabled = !state.token || state.saving;
  }

  /** 지금 입력칸의 별칭으로 새 미리보기를 받는다. 성공하면 토큰을 쥐고 [저장] 을 켠다. 반환: 이 요청이 끝까지 유효했는가. */
  async function requestPreview() {
    const seq = ++state.seq;
    state.token = null;
    refreshButtons();
    state.el.json.textContent = T('making');
    try {
      const r = await PC.bridge.call('summary.preview', { alias: state.el.alias.value }, PREVIEW_TIMEOUT_MS);
      if (seq !== state.seq || !state.dlg) return false;
      state.token = r.token;
      state.el.json.textContent = r.json;
      setStatus('', '');
      refreshButtons();
      return true;
    } catch (err) {
      if (seq !== state.seq || !state.dlg) return false;
      state.el.json.textContent = '';
      setStatus('failed', err ? PC.t.errorMessage(err) : T('failed'));
      refreshButtons();
      return false;
    }
  }

  function onAliasInput() {
    // 새 미리보기가 올 때까지 이전 토큰으로는 저장할 수 없다
    state.seq += 1;
    state.token = null;
    refreshButtons();
    clearTimeout(state.timer);
    state.timer = setTimeout(requestPreview, ALIAS_DEBOUNCE_MS);
  }

  async function save() {
    if (!state.dlg || !state.token || state.saving) return;
    const token = state.token;
    state.saving = true;
    state.token = null; // 어떤 결과든 이 토큰은 소진된다
    refreshButtons();
    setStatus('pending', T('picking'));
    let outcome = null;
    let failure = null;
    try {
      outcome = await PC.bridge.call('summary.export', { token: token }, SAVE_TIMEOUT_MS);
    } catch (err) {
      failure = err || {};
    }
    state.saving = false;
    if (!state.dlg) return;
    if (outcome && outcome.saved) {
      const note = $('sum-status');
      if (note) {
        note.className = 'status applied';
        note.textContent = T('saved', { name: outcome.file_name });
      }
      close();
      return;
    }
    // 취소·오류: 토큰이 소진됐으므로 새 미리보기를 받은 뒤 이유를 보여 준다
    const message = outcome ? T('canceled') : failure.code === 'PREVIEW_EXPIRED' ? T('regenerated') : PC.t.errorMessage(failure);
    const kind = outcome ? '' : failure.code === 'PREVIEW_EXPIRED' ? 'pending' : 'failed';
    const seqBefore = state.seq;
    const ok = await requestPreview();
    if (state.dlg && (ok || state.seq === seqBefore + 1)) setStatus(kind, message);
  }

  function close() {
    if (!state.dlg) return;
    clearTimeout(state.timer);
    state.seq += 1;
    state.token = null;
    state.saving = false;
    const dlg = state.dlg;
    const opener = state.opener;
    state.dlg = null;
    state.el = null;
    state.opener = null;
    if (dlg.parentNode) dlg.parentNode.removeChild(dlg);
    if (opener && opener.isConnected && typeof opener.focus === 'function') opener.focus();
  }

  function open() {
    if (state.dlg) return;
    const opener = document.activeElement;
    const alias = h('input', { type: 'text', id: 'sum-alias', value: 'pc1', maxlength: '24', autocomplete: 'off', spellcheck: 'false',
      'aria-describedby': 'sum-alias-hint' });
    const json = h('pre', { class: 'cd-pre sum-json', id: 'sum-json', tabindex: '0', role: 'region', 'aria-label': T('body_label'), text: T('making') });
    const status = h('p', { class: 'status', id: 'sum-dlg-status', role: 'status', 'aria-live': 'polite' });
    const saveBtn = h('button', { type: 'button', class: 'primary', id: 'sum-save', text: PC.t('dash.common.save'), disabled: true, on: { click: save } });
    const closeBtn = h('button', { type: 'button', id: 'sum-close', text: PC.t('dash.common.close'), on: { click: close } });
    const dlg = h('dialog', { class: 'stor-dialog sum-dialog', id: 'sum-dialog', 'aria-labelledby': 'sum-title', 'aria-modal': 'true' },
      h('h2', { id: 'sum-title', text: T('title') }),
      h('div', { class: 'dlg-body' },
        h('p', { class: 'note', id: 'sum-notice', text: T('notice') }),
        h('label', { class: 'sum-field', for: 'sum-alias' }, h('span', { text: T('alias_label') }), alias),
        h('p', { class: 'hint sum-alias-hint', id: 'sum-alias-hint', text: T('alias_hint') }),
        h('h3', { class: 'sub', text: T('body_label') }),
        json,
        status),
      h('div', { class: 'dlg-actions' }, saveBtn, closeBtn));
    state.dlg = dlg;
    state.opener = opener;
    state.el = { alias: alias, json: json, status: status, save: saveBtn, close: closeBtn };
    alias.addEventListener('input', onAliasInput);
    dlg.addEventListener('cancel', (ev) => { ev.preventDefault(); close(); });
    dlg.addEventListener('close', () => { if (state.dlg === dlg) close(); });
    document.body.appendChild(dlg);
    if (typeof dlg.showModal === 'function') dlg.showModal();
    else dlg.setAttribute('open', '');
    alias.focus();
    alias.select();
    requestPreview();
  }

  function isOpen() {
    return state.dlg !== null;
  }

  function start() {
    const btn = $('sum-open');
    if (btn) btn.addEventListener('click', open);
  }

  global.PC.summary = { open: open, close: close, isOpen: isOpen, state: state, T: T };
  start();
})(window);
