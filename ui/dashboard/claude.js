'use strict';
/* 설정 탭의 "Claude Code 연결" 카드 (R4-T4b, MASTERPLAN-R4 D-8 · 03 F-04.1~F-04.3).
   - **Claude 폴더가 없으면 카드는 DOM 에 없다**(F-04.1 · AC-67 — hidden 이 아니라 만들지 않는다). 본체가 `claude_home_found:true` 라고 한
     뒤에만 만들고, false 가 되면 지운다. 읽기에 실패하면(BUSY 등) 있던 카드는 그대로 두고 "읽지 못했습니다" 만 보인다.
   - 흐름: 상태(claude.hook_status, 5초 갱신은 main.js) → [변경 미리보기](claude.hook_preview) → 차이 → [연결](확인 대화 → claude.hook_install(token))
     또는 [연결 해제 미리보기] → [연결 해제](확인 대화 → claude.hook_remove(token)). 토큰 없이는 쓰기 명령을 보낼 길이 없다.
   - 응답 값은 본체가 준 그대로 쓴다(가리거나 고쳐 쓰지 않는다). 글자는 textContent 로만(dom.js h) — 설정 파일 글자가 마크업이 될 길 없음.
   - 대화상자는 닫으면 DOM 에서 뺀다(claude-dialog.js). 탭을 떠날 때도 닫는다(main.js → closeDialogs). */
(function (global) {
  const PC = global.PC;
  const h = PC.dom.h;
  const X = PC.claudeText;
  const T = X.T;
  const $ = (id) => document.getElementById(id);

  let status = null;
  let sig = null;
  let busy = false;
  let readFailed = false;
  let legacyChoice = false;
  /** { action, data(미리보기 응답), stale } 또는 null */
  let pv = null;
  /** { kind, text } 또는 null */
  let result = null;

  const legacyCount = () => (status && typeof status.legacy_count === 'number' ? status.legacy_count : 0);

  // ---------- 카드 뼈대 (있을 때만) ----------

  function ensureCard() {
    if ($('claude-card')) return;
    const panel = $('panel-settings');
    if (!panel) return;
    panel.appendChild(h('article', { class: 'card', id: 'claude-card', 'aria-labelledby': 'h-claude' },
      h('h2', { id: 'h-claude', text: T.TITLE }),
      h('p', { class: 'hint', text: T.INTRO }),
      h('p', { class: 'hint', text: T.SCOPE }),
      h('p', { class: 'status', id: 'claude-headline', 'aria-live': 'polite' }),
      h('p', { class: 'status', id: 'claude-signal' }),
      h('div', { id: 'claude-notices' }),
      h('div', { id: 'claude-actions' }),
      h('div', { id: 'claude-preview' }),
      h('p', { class: 'status', id: 'claude-result', 'aria-live': 'polite' })));
  }

  function removeCard() {
    PC.claudeDialog.closeAll();
    const card = $('claude-card');
    if (card && card.parentNode) card.parentNode.removeChild(card);
    status = null;
    sig = null;
    pv = null;
    result = null;
    busy = false;
  }

  // ---------- 그리기 ----------

  function renderStatus() {
    if (!$('claude-card') || !status) return;
    const hl = X.headline(status);
    const head = $('claude-headline');
    head.className = 'status ' + hl.kind;
    head.textContent = readFailed ? PC.t('dash.hooks.head_read_failed', { text: hl.text, why: T.READ_FAILED }) : hl.text;
    PC.dom.fill($('claude-notices'), X.notices(status).map((n) =>
      h('p', { class: 'note' + (n.kind === 'warn' ? ' warn' : ''), data: { notice: n.id }, text: n.text })));
    renderSignal();
    renderActions();
  }

  /** 신호 한 줄(마지막 신호 · 연결했지만 신호 없음) — 5초 갱신마다 다시 쓴다("N분 전"). 판정이 없으면 빈 줄. */
  function renderSignal() {
    const el = $('claude-signal');
    if (!el || !status) return;
    const line = X.signalLine(status);
    // 색: 받는 중 = applied(정상 색) · 신호 없음 = pending(주의 색) · 그 밖 = 기본
    el.className = 'status ' + (line ? (line.kind === 'warn' ? 'pending' : line.kind === 'applied' ? 'applied' : '') : '');
    el.dataset.verdict = status.signal && status.signal.verdict ? status.signal.verdict : '';
    el.textContent = line ? line.text : '';
  }

  /** 미리보기를 낡게 만드는지 볼 서명 — 신호(시각이 늘 바뀜)는 설정 파일 상태가 아니므로 뺀다. */
  function signature(st) {
    const copy = Object.assign({}, st);
    delete copy.signal;
    return JSON.stringify(copy);
  }

  function renderActions() {
    const el = $('claude-actions');
    if (!el || !status) return;
    const unreadable = status.state === 'unreadable';
    const installDisabled = busy || unreadable || status.hook_exe_found === false || (status.state === 'installed' && legacyCount() === 0);
    const removeDisabled = busy || unreadable || (status.state === 'not_installed' && legacyCount() === 0);
    const kids = [];
    if (legacyCount() > 0) {
      kids.push(h('label', { class: 'check' },
        h('input', { type: 'checkbox', id: 'claude-legacy', checked: legacyChoice, on: { change: (ev) => { legacyChoice = !!ev.target.checked; } } }),
        h('span', { text: T.LEGACY_LABEL })),
      h('p', { class: 'hint', text: T.LEGACY_HINT }));
    }
    kids.push(h('p', { class: 'row' },
      h('button', { type: 'button', id: 'claude-preview-install', text: T.PREVIEW_BTN, disabled: installDisabled, on: { click: () => preview('install') } }),
      h('button', { type: 'button', id: 'claude-preview-remove', text: T.REMOVE_PREVIEW_BTN, disabled: removeDisabled, on: { click: () => preview('remove') } })));
    PC.dom.fill(el, kids);
  }

  function renderPreview() {
    const el = $('claude-preview');
    if (!el) return;
    if (!pv) {
      PC.dom.fill(el);
      return;
    }
    const d = pv.data;
    const install = pv.action === 'install';
    const diff = PC.claudeDiff.render(d.hunks);
    PC.dom.fill(el, h('div', { class: 'cloud-preview', id: 'claude-preview-box', data: { action: pv.action } },
      h('h3', { class: 'sub', text: PC.t(install ? 'dash.hooks.pv_title_install' : 'dash.hooks.pv_title_remove') }),
      h('ul', { class: 'plain-list' }, X.previewLines(Object.assign({ action: pv.action }, d)).map((t) => h('li', { text: t }))),
      d.disable_all_hooks_user ? h('p', { class: 'note warn', text: PC.t('dash.hooks.pv_disable_warn') }) : null,
      diff ? h('p', { class: 'hint', text: T.LEGEND }) : null,
      diff,
      d.token ? h('p', { class: 'hint', text: T.TOKEN_NOTE }) : null,
      pv.stale ? h('p', { class: 'note warn', id: 'claude-stale', text: T.STALE }) : null,
      h('p', { class: 'row' },
        d.token ? h('button', { type: 'button', id: 'claude-confirm', class: install ? 'primary' : 'danger', text: install ? T.CONNECT : T.DISCONNECT,
          disabled: busy || pv.stale, on: { click: confirmStep } }) : null,
        h('button', { type: 'button', id: 'claude-preview-close', text: T.CLOSE, on: { click: closePreview } }))));
  }

  function renderResult() {
    const el = $('claude-result');
    if (!el) return;
    el.className = 'status ' + (result ? result.kind : '');
    el.textContent = result ? result.text : '';
  }

  function closePreview() {
    pv = null;
    renderPreview();
  }

  // ---------- 동작 ----------

  async function preview(action) {
    if (busy) return;
    busy = true;
    result = null;
    renderActions();
    renderResult();
    try {
      const args = { action: action, remove_legacy: legacyChoice && legacyCount() > 0 };
      pv = { action: action, data: await PC.bridge.call('claude.hook_preview', args), stale: false };
    } catch (e) {
      pv = null;
      result = { kind: 'failed', text: PC.t('dash.hooks.pv_failed', { why: X.errorText(e) }) };
    }
    busy = false;
    renderActions();
    renderPreview();
    renderResult();
  }

  /** 확인 대화 — 되돌릴 수 있는 일이지만(되돌림 기록 · [연결 해제]) 사용자 설정 파일을 쓰므로 한 번 더 확인한다. */
  function confirmStep() {
    if (!pv || !pv.data.token || pv.stale || busy) return;
    const d = pv.data;
    const install = pv.action === 'install';
    const body = install
      ? [h('p', { text: PC.t('dash.hooks.confirm_install_body', { n: Array.isArray(d.added) ? d.added.length : 0 }) }),
        h('p', { text: T.NO_APPROVAL }),
        h('p', { class: 'hint', text: PC.t('dash.hooks.confirm_install_hint') })]
      : [h('p', { text: PC.t('dash.hooks.confirm_remove_body', { n: typeof d.removed_handlers === 'number' ? d.removed_handlers : 0 }) }),
        h('p', { class: 'hint', text: PC.t(d.branch === 'byte_identical' ? 'dash.hooks.confirm_remove_hint_identical' : 'dash.hooks.confirm_remove_hint_equiv') })];
    PC.claudeDialog.open({
      title: install ? T.CONFIRM_INSTALL_TITLE : T.CONFIRM_REMOVE_TITLE,
      body: body,
      buttons: [
        { key: 'cancel', label: T.CANCEL, onClick: (dlg) => dlg.close() },
        { key: 'go', label: install ? T.CONNECT : T.DISCONNECT, kind: install ? 'primary' : 'danger', onClick: (dlg) => { dlg.close(); write(); } },
      ],
    });
  }

  async function write() {
    const p = pv;
    if (!p || !p.data.token || busy) return;
    const install = p.action === 'install';
    busy = true;
    renderActions();
    renderPreview();
    try {
      const res = await PC.bridge.call(install ? 'claude.hook_install' : 'claude.hook_remove', { token: p.data.token }, 30000);
      result = X.resultText(res);
    } catch (e) {
      result = { kind: 'failed', text: PC.t(install ? 'dash.hooks.res_install_failed' : 'dash.hooks.res_remove_failed', { why: X.errorText(e) }) };
    }
    // 토큰은 한 번 쓰면(성공이든 실패든) 다시 쓸 수 없다 — 미리보기를 닫고 상태를 새로 읽는다
    pv = null;
    busy = false;
    renderResult();
    renderPreview();
    await refresh(true);
  }

  // ---------- 상태 읽기 ----------

  async function refresh(force) {
    await PC.t.ready().catch(() => {}); // 문구 표를 아직 못 받았으면 받는다(실패해도 그린다 — 키 그대로 보여 누락이 드러난다)
    let st;
    try {
      st = await PC.bridge.call('claude.hook_status');
    } catch (e) {
      readFailed = true;
      renderStatus();
      return;
    }
    const recovered = readFailed;
    readFailed = false;
    if (!st || st.claude_home_found !== true) {
      removeCard();
      return;
    }
    ensureCard();
    const next = signature(st);
    if (next === sig && !force && !recovered) {
      status = st;
      renderSignal();
      return;
    }
    const changed = sig !== null && next !== sig;
    status = st;
    sig = next;
    renderStatus();
    if (pv && !pv.stale && changed && !busy) {
      pv.stale = true;
      renderPreview();
    }
    renderResult();
  }

  /** 화면 언어가 바뀌면(SPEC-R13 D-1) 카드의 고정 글자를 지금 언어로 다시 만든다 — 마지막으로 읽은 상태·미리보기·결과로 다시 그린다, 본체 호출 0. 열린 확인 대화상자는 탭을 떠날 때 닫힌다. */
  function rebuild() {
    const card = $('claude-card');
    if (!card || !status) return;
    if (card.parentNode) card.parentNode.removeChild(card);
    ensureCard();
    renderStatus();
    renderPreview();
    renderResult();
  }
  PC.t.onChange(rebuild);

  global.PC.claude = { refresh: refresh, closeDialogs: () => PC.claudeDialog.closeAll() };
})(window);
