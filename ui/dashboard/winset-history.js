'use strict';
/* 설정 탭의 "변경 기록" 칸 (F-24.8 · F-24.11 · 03 §2.3 "설정·기록 (v1.2 보강)"). winset.history 의 묶음 단위 접이식 표:
   시각 · 묶음 종류 · 행마다 이름 · 결과 · 지금 상태 · 전 값 → 바꾼 값 · [되돌리기](항목·묶음) · [완료로 표시](되돌리기 실패한 행). 위에 [전체 되돌리기](확인 대화).
   되돌리는 방향이 위험이면 적용 때와 같은 경고 창(체크 잠김 — 본체가 위험 키 집합 전체를 요구한다)을 거쳐 winset.confirm_risk 의 `revert` 형으로 확인 토큰을 받는다.
   값에는 경로·계정 이름·기기 이름이 없다(F-24.18 — 본체가 담지 않는다). 글자는 모두 PC.wsText 의 문구 키다. */
(function (global) {
  const PC = global.PC;
  const h = PC.dom.h;
  const M = PC.wsModel;
  const t = (key, params) => PC.wsText.t(key, params);
  const SHOWN = 50;
  const FULL = 200;
  let box = null;
  let els = {};
  let rows = [];
  let rowsSig = '';
  let busy = false;

  const call = (cmd, args) => PC.bridge.call(cmd, args);

  function setStatus(kind, text) {
    if (!els.status) return;
    els.status.className = 'status ' + kind;
    els.status.textContent = text || '';
  }

  function build() {
    box = document.getElementById('card-winset-history');
    if (!box) return;
    els = {
      list: h('div', { class: 'ws-hist-list' }),
      status: h('p', { class: 'status', role: 'status', 'aria-live': 'polite' }),
    };
    els.all = h('button', { type: 'button', class: 'ws-revert-all', text: t('winset.ui.btn_revert_all'), on: { click: () => revertAll() } });
    PC.dom.fill(box, h('h2', { text: t('winset.ui.hist_title') }), h('p', { class: 'hint', text: t('winset.ui.hist_hint') }),
      h('div', { class: 'row' }, els.all), els.status, els.list);
  }

  function renderList() {
    if (!rows.length) { PC.dom.fill(els.list, h('p', { class: 'muted ws-empty', text: t('winset.ui.hist_empty') })); els.all.disabled = true; return; }
    const groups = [];
    rows.forEach((r) => {
      let g = groups.find((x) => x.id === r.batch_id);
      if (!g) { g = { id: r.batch_id, rows: [], origin: r.origin, at: r.batch_started_ms }; groups.push(g); }
      g.rows.push(r);
    });
    els.all.disabled = !rows.some((r) => r.can_revert);
    PC.dom.fill(els.list, groups.map((g, i) => group(g, i === 0)));
  }

  function group(g, open) {
    const can = g.rows.some((r) => r.can_revert);
    const head = h('summary', { class: 'ws-batch-head' },
      h('span', { class: 'hist-run-time', text: typeof g.at === 'number' ? PC.format.dateTime(g.at) : '' }), ' ',
      h('strong', { text: t('winset.ui.origin_' + g.origin) }), ' ', h('span', { class: 'muted', text: t('winset.ui.hist_count', { n: g.rows.length }) }));
    const body = h('table', { class: 'table ws-hist-table' }, h('tbody', null, g.rows.map(rowEl)));
    const undo = can ? h('button', { type: 'button', class: 'ws-revert-batch', text: t('winset.ui.btn_revert_batch'), on: { click: () => revert({ batch_id: g.id }, g.rows.filter((r) => r.can_revert)) } }) : null;
    return h('details', { class: 'ws-batch', open: open }, head, body, undo ? h('div', { class: 'row' }, undo) : null);
  }

  function rowEl(r) {
    const btns = [];
    if (r.can_revert) btns.push(h('button', { type: 'button', class: 'ws-revert', text: t('winset.ui.btn_revert'), data: { id: r.id }, on: { click: () => revert({ change_ids: [r.id] }, [r]) } }));
    if (r.can_mark_done) btns.push(h('button', { type: 'button', class: 'ws-mark-done', text: t('winset.ui.btn_mark_done'), data: { id: r.id }, on: { click: () => markDone(r) } }));
    return h('tr', { class: 'ws-hist-row', data: { id: r.id } },
      h('td', { text: r.name || r.key }), h('td', { text: t('winset.result.' + r.result) }), h('td', { text: t('winset.state.' + r.state) }),
      h('td', { class: 'muted', text: M.valueText(r.before) + ' → ' + M.valueText(r.after) }), h('td', null, btns));
  }

  async function load() {
    try {
      await PC.wsText.ensure();
      if (!box) build();
      if (!box) return;
      const got = M.checkHistory(await call('winset.history', { filter: { limit: SHOWN } })).changes;
      // 5초마다 같은 기록을 다시 그리면 펼친 묶음이 접힌다 — 바뀐 것이 있을 때만 그린다
      const sig = JSON.stringify(got);
      if (sig !== rowsSig || !els.list.firstChild) { rows = got; rowsSig = sig; renderList(); }
    } catch (e) {
      if (els.list) PC.dom.fill(els.list);
      setStatus('failed', PC.wsText.errorText(e));
    }
  }

  /** 되돌리는 방향(그 행 방향의 revert_to)의 카탈로그 값 → 경고 창 항목. */
  function riskItemOf(row, items) {
    const it = items.find((x) => x.key === row.key);
    const from = it && M.direction(it, row.direction);
    const back = it && from && from.revert_to ? M.direction(it, from.revert_to) : null;
    return { key: row.key, name: row.name || row.key, warn: back && back.warn, irreversible: !!(back && back.irreversible), risk_reasons: back && back.risk_reasons };
  }

  /** target = { change_ids } | { batch_id } | { all: true }, scope = 되돌릴 행들(위험 여부는 행의 risky_revert). */
  async function revert(target, scope) {
    if (busy) return;
    busy = true;
    setStatus('pending', t('winset.ui.reverting'));
    try {
      let args = target;
      const items = await PC.winset.ensureCatalog();
      const seen = new Set();
      const riskRows = scope.filter((r) => r.can_revert && r.risky_revert && !seen.has(r.key) && seen.add(r.key));
      if (riskRows.length) {
        const d = await PC.wsWarn.ask({ kind: 'revert', riskItems: riskRows.map((r) => riskItemOf(r, items)), othersCount: 0 });
        if (d.action !== 'run') { setStatus('', t('winset.ui.cancelled')); return; }
        const tok = M.checkRisk(await call('winset.confirm_risk', { revert: target, keys: d.keys }));
        args = Object.assign({}, target, { risk_token: tok.risk_token });
      }
      const r = M.checkBatch(await call('winset.revert', args));
      setStatus('', r.result_line);
      await load();
      PC.winset.reloadStatus();
    } catch (e) {
      setStatus('failed', PC.wsText.errorText(e));
    } finally {
      busy = false;
    }
  }

  /** 묶음 하나를 되돌린다(결과 줄의 [되돌리기]) — 그 묶음의 되돌릴 수 있는 행을 본체에서 받아 위험 여부를 가린다. */
  async function revertBatch(batchId) {
    try {
      const all = M.checkHistory(await call('winset.history', { filter: { limit: FULL, revertible_only: true } })).changes;
      await revert({ batch_id: batchId }, all.filter((r) => r.batch_id === batchId));
    } catch (e) {
      setStatus('failed', PC.wsText.errorText(e));
    }
  }

  function revertAll() {
    const handle = PC.wsUi.openDialog({
      title: t('winset.ui.revert_all_title'),
      body: h('p', { text: t('winset.ui.revert_all_ask') }),
      focus: 'cancel',
      buttons: [
        { key: 'cancel', label: t('winset.warn.button_cancel'), onClick: (hd) => hd.close() },
        { key: 'go', label: t('winset.ui.btn_revert_all'), kind: 'danger', onClick: async (hd) => {
          hd.close();
          try {
            const all = M.checkHistory(await call('winset.history', { filter: { limit: FULL, revertible_only: true } })).changes;
            await revert({ all: true }, all);
          } catch (e) { setStatus('failed', PC.wsText.errorText(e)); }
        } },
      ],
    });
    return handle;
  }

  async function markDone(r) {
    try {
      await call('winset.mark_revert_done', { change_id: r.id });
      await load();
    } catch (e) {
      setStatus('failed', PC.wsText.errorText(e));
    }
  }

  function start() {
    PC.wsText.onChange(() => { rowsSig = ''; build(); load(); });
  }

  global.PC.wsHistory = { start: start, refresh: load, revertBatch: revertBatch, revertAll: revertAll };
})(window);
