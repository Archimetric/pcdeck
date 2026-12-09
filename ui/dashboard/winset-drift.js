'use strict';
/* "Windows 설정" 탭 맨 위의 "원래대로 돌아간 설정" 줄 (R13 T-C, F-37.2 · SPEC-R13 D-13). 없으면 줄 자체가 숨는다.
   명령: winset.drift_list → {drifts[], count} · winset.drift_dismiss(change_ids) · [다시 적용] = winset.preview({reapply: ids}) → 위험 항목이 있으면
   경고 창(winset-warn.js, 체크 잠김 — 본체가 위험 키 집합 전체를 요구) → winset.confirm_risk → winset.apply. 적용 탭의 [적용] 과 같은 길이다
   (origin='reapply' 묶음). 자동으로 다시 적용하지 않는다 — 이 파일은 사용자가 누른 버튼에서만 명령을 보낸다.
   표: 이름 · 등급 배지 · 발견 시각 · [다시 적용] [무시]. 둘 이상이면 머리에 [모두 다시 적용] [모두 무시]. 글자는 모두 PC.wsText 의 문구 키다. */
(function (global) {
  const PC = global.PC;
  const h = PC.dom.h;
  const M = PC.wsModel;
  const t = (key, params) => PC.wsText.t(key, params);
  let host = null;
  let rows = [];
  let sig = '';
  let busy = false;
  let els = {};
  let onChanged = null;

  const call = (cmd, args) => PC.bridge.call(cmd, args);

  const DRIFT = { id: 'number', key: 'string', name: 'any', grade: 'string', risk_reasons: 'any', detected_at_ms: 'any', can_reapply: 'boolean' };

  function check(r) {
    M.need(r, { drifts: 'array', count: 'number' }, 'winset.drift_list');
    r.drifts.forEach((d, i) => M.need(d, DRIFT, 'winset.drift_list.drifts[' + i + ']'));
    return r.drifts;
  }

  function setStatus(kind, text) {
    if (!els.status) return;
    els.status.className = 'status ' + kind;
    els.status.textContent = text || '';
  }

  /** 틀(언어가 바뀌어 탭을 다시 지을 때마다). el = 탭 맨 위 자리, changed = 적용·무시 뒤 탭의 상태·기록을 다시 읽는 함수. */
  function attach(el, changed) {
    host = el;
    onChanged = changed;
    els = { status: h('p', { class: 'status', role: 'status', 'aria-live': 'polite' }) };
    render();
  }

  function rowEl(d) {
    const when = typeof d.detected_at_ms === 'number' ? PC.format.shortDateTime(d.detected_at_ms) : '';
    const name = d.name || t('winset.ui.drift_unknown_item');
    return h('tr', { data: { id: String(d.id) } },
      h('th', { scope: 'row', class: 'ws-drift-name', text: name }),
      h('td', {}, PC.wsUi.gradeBadge(d.grade, d.risk_reasons)),
      h('td', { class: 'ws-drift-when', text: when ? t('winset.ui.drift_found', { at: when }) : '' }),
      h('td', { class: 'ws-drift-act' },
        h('button', { type: 'button', class: 'tl-mini', text: t('winset.ui.btn_reapply'), disabled: busy || !d.can_reapply,
          'aria-label': t('winset.ui.btn_reapply') + ': ' + name, on: { click: () => reapply([d]) } }),
        ' ',
        h('button', { type: 'button', class: 'tl-mini', text: t('winset.ui.btn_ignore'), disabled: busy,
          'aria-label': t('winset.ui.btn_ignore') + ': ' + name, on: { click: () => dismiss([d]) } })));
  }

  function render() {
    if (!host) return;
    host.hidden = rows.length === 0 && !els.status.textContent;
    if (host.hidden) { PC.dom.fill(host); return; }
    const many = rows.length > 1;
    const head = h('div', { class: 'ws-drift-head' },
      h('strong', { class: 'ws-drift-title', text: t('winset.ui.drift_title', { n: rows.length }) }),
      h('span', { class: 'ws-drift-hint', text: t('winset.ui.drift_hint') }),
      many ? h('span', { class: 'ws-drift-all' },
        h('button', { type: 'button', class: 'tl-mini', text: t('winset.ui.btn_reapply_all'), disabled: busy || !rows.some((d) => d.can_reapply),
          on: { click: () => reapply(rows.filter((d) => d.can_reapply)) } }),
        ' ',
        h('button', { type: 'button', class: 'tl-mini', text: t('winset.ui.btn_ignore_all'), disabled: busy, on: { click: () => dismiss(rows) } })) : null);
    const table = rows.length ? h('table', { class: 'table ws-drift-table' }, h('tbody', null, rows.map(rowEl))) : null;
    PC.dom.fill(host, head, table, els.status);
  }

  /** 목록을 다시 읽는다(탭이 보일 때마다 · 적용·무시 뒤). 바뀐 것이 있을 때만 다시 그린다. */
  async function refresh() {
    if (!host || busy) return;
    try {
      const list = check(await call('winset.drift_list'));
      const next = JSON.stringify(list);
      if (next !== sig) { sig = next; rows = list; render(); }
    } catch (e) {
      setStatus('failed', PC.wsText.errorText(e));
      render();
    }
  }

  async function dismiss(list) {
    if (busy || !list.length) return;
    busy = true;
    render();
    try {
      await call('winset.drift_dismiss', { change_ids: list.map((d) => d.id) });
      setStatus('', t('winset.ui.drift_ignored'));
    } catch (e) {
      setStatus('failed', PC.wsText.errorText(e));
    } finally {
      busy = false;
      sig = '';
      await refresh();
      render();
    }
  }

  /** [다시 적용] — 위 머리말의 흐름. 위험 항목이 있으면 경고 창의 [실행] 없이는 아무것도 보내지 않는다. */
  async function reapply(list) {
    if (busy || !list.length) return;
    busy = true;
    render();
    setStatus('pending', t('winset.ui.reapplying'));
    try {
      const pv = M.checkPreview(await call('winset.preview', { reapply: list.map((d) => d.id) }));
      const args = { preview_token: pv.preview_token };
      if (pv.risk_items.length) {
        const d = await PC.wsWarn.ask({ kind: 'apply', locked: true, riskItems: pv.risk_items, othersCount: Math.max(0, list.length - pv.risk_items.length), firstLine: pv.irreversible_first_line });
        if (d.action !== 'run') { setStatus('', t('winset.ui.cancelled')); return; }
        args.risk_token = M.checkRisk(await call('winset.confirm_risk', { preview_token: pv.preview_token, keys: d.keys })).risk_token;
      }
      const r = M.checkBatch(await call('winset.apply', args));
      setStatus(r.counts.ok > 0 ? '' : 'failed', r.result_line);
      if (onChanged) onChanged();
    } catch (e) {
      setStatus('failed', PC.wsText.errorText(e));
    } finally {
      busy = false;
      sig = '';
      await refresh();
      render();
    }
  }

  global.PC.wsDrift = { attach: attach, refresh: refresh, rows: () => rows, isBusy: () => busy };
})(window);
