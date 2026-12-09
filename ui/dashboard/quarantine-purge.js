'use strict';
/* [보관함 비우기] (F-03.10): 격리 보관함의 항목을 **영구 삭제**한다 — 되돌릴 수 없다.
   목록과 총량을 보여 준 뒤 확인 문구("영구 삭제")를 직접 입력해야 단추가 켜진다. 자동 삭제 없음.
   영구 삭제 미리보기 토큰(quarantine.purge_preview)은 1회용 · 10분이고, 이 대화상자는 닫으면 DOM 에서 빠진다. */
(function (global) {
  const PC = global.PC;
  const M = PC.storModel;
  const T = PC.storText;
  /** 확인 문구(R13 T-B4a): 본체가 미리보기 응답에 지금 언어로 싣는 `confirm_text`(없으면 화면 표의 같은 문구). 사용자는 이 글자를 그대로
      입력하고, 화면은 **입력한 글자**를 보낸다 — 본체가 그 언어의 문구 또는 한국어 원문과 정확히 같은지 다시 본다(공백 정규화만). */
  const phrase = () => PC.t('dash.quarantine.purge_phrase');
  /** 공백 정규화(앞뒤 제거·연속 공백 한 칸) — 본체 `accept_confirm_text` 와 같은 규칙. 대소문자는 바꾸지 않는다. */
  const norm = (s) => String(s).trim().split(/\s+/).join(' ');
  const h = PC.dom.h;
  const SHOW = 10;
  const LONG = 120000;

  async function purge(dlg, token, statusEl, input, expected) {
    dlg.button('go').disabled = true;
    dlg.button('cancel').disabled = true;
    statusEl.className = 'status pending';
    statusEl.textContent = PC.t('dash.quarantine.purging');
    try {
      const r = await PC.bridge.call('quarantine.purge', { token: token, confirm_text: norm(input.value) }, LONG);
      dlg.close();
      PC.quarantine.status(r && typeof r.purged === 'number' ? PC.t('dash.quarantine.purged_n', { n: r.purged }) : PC.t('dash.quarantine.purged'), 'applied');
    } catch (e) {
      if (e && e.code === 'TIMEOUT') {
        dlg.close();
        PC.quarantine.status(PC.t('dash.quarantine.purge_slow'), 'pending');
        PC.storScan.track('purge');
        return;
      }
      if (e && e.code === 'INVALID_REQUEST') {
        // 확인 문구가 맞지 않음 — 대화상자를 열어 둔 채 다시 입력하게 한다(토큰은 아직 쓰이지 않았다)
        statusEl.className = 'status failed';
        statusEl.textContent = M.errText(e);
        dlg.button('cancel').disabled = false;
        dlg.button('go').disabled = norm(input.value) !== expected;
        return;
      }
      dlg.close();
      PC.quarantine.status(PC.t('dash.quarantine.purge_failed', { why: e && e.code === 'PREVIEW_EXPIRED' ? M.errText(e) + PC.t('dash.quarantine.purge_failed_retry') : M.errText(e) }), 'failed');
    }
    PC.quarantine.reload();
  }

  /** ledgerIds = 비울 원장 행 번호들. 미리보기(총량 · 토큰)를 받아 확인 대화를 연다. */
  async function open(ledgerIds) {
    if (ledgerIds.length === 0 || PC.storScan.busy()) return;
    let pre;
    try {
      pre = await PC.bridge.call('quarantine.purge_preview', { ledger_ids: ledgerIds }, 20000);
    } catch (e) {
      PC.quarantine.status(PC.t('dash.quarantine.purge_cant', { why: e && e.code === 'VOLUME_DETACHED' ? T.DETACHED : M.errText(e) }), 'failed');
      return;
    }
    const picked = PC.quarantine.rowsById(ledgerIds);
    const expected = norm(PC.t.pick(pre, 'confirm_text') || phrase());
    const statusEl = h('p', { class: 'status', role: 'status', 'aria-live': 'polite' });
    const input = h('input', { type: 'text', id: 'stor-purge-text', autocomplete: 'off', size: 12, 'aria-describedby': 'stor-purge-help',
      on: { input: () => { dlg.button('go').disabled = norm(input.value) !== expected; } } });
    const body = [
      h('p', { class: 'strong-line', text: PC.t('dash.quarantine.purge_warn_line', { warn: T.PURGE_WARN }) }),
      h('ul', { class: 'plain-list', id: 'stor-purge-sum' },
        h('li', { text: PC.t('dash.quarantine.purge_items', { n: M.num(pre.count, ledgerIds.length) }) }),
        h('li', { text: PC.t('dash.quarantine.purge_bytes', { gb: M.size(M.num(pre.bytes, 0)) }) })),
      h('ul', { class: 'plain-list' }, picked.slice(0, SHOW).map((r) => h('li', { class: 'path-cell' }, PC.storItems.pathEl(r.path, r.short)))),
      picked.length > SHOW ? h('p', { class: 'muted', text: PC.t('dash.quarantine.purge_more', { n: picked.length - SHOW }) }) : null,
      h('p', { id: 'stor-purge-help', text: PC.t('dash.quarantine.purge_help', { phrase: expected }) }),
      h('label', { class: 'sr-only', for: 'stor-purge-text', text: PC.t('dash.quarantine.purge_input') }), input, statusEl,
    ];
    const dlg = PC.storDialog.open({
      title: PC.t('dash.quarantine.purge_title'), body: body,
      buttons: [
        { key: 'cancel', label: PC.t('dash.common.cancel'), onClick: (d) => d.close() },
        { key: 'go', label: phrase(), kind: 'danger', disabled: true, onClick: (d) => purge(d, pre.token, statusEl, input, expected) },
      ],
    });
    input.focus();
  }

  global.PC.quarantinePurge = { open: open };
})(window);
