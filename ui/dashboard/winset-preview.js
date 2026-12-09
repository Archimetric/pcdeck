'use strict';
/* "Windows 설정" 탭의 오른쪽 칸 — 미리보기 · [적용] 흐름 · 결과 한 줄 (F-24.4 · F-24.6~24.9 · 03 §2.3).
   고른 항목이 바뀔 때마다(0.2초 모았다가) winset.preview 를 부른다: 지금 값 → 바꿀 값 · 줄어드는 기능 · 되돌리는 법 · 반영 시점 · 근거 문서 제목.
   [적용] 흐름: 위험 항목이 없으면 곧바로 winset.apply. 있으면 경고 창(winset-warn.js) → [실행] 만 winset.confirm_risk → winset.apply(risk_token).
   [취소] 는 "묶음 전체 취소 / 위험 항목만 빼고 진행" — 뒤쪽은 위험 항목을 고른 목록에서 빼고 winset.preview 를 다시 받아 그대로 진행한다.
   PC 전체 몫은 이 버전에서 실행하지 않는다 — 그 행은 이유(본체 문구)만 보인다. 이 파일은 항목 키·값을 기록에 남기지 않는다. */
(function (global) {
  const PC = global.PC;
  const h = PC.dom.h;
  const M = PC.wsModel;
  const t = (key, params) => PC.wsText.t(key, params);
  const DEBOUNCE_MS = 200;
  let S = null;
  let ctl = null;
  let els = {};
  let cur = null;
  let seq = 0;
  let timer = null;
  let busy = false;

  const call = (cmd, args) => PC.bridge.call(cmd, args);
  const nameOf = (key) => { const it = S.items.find((x) => x.key === key); return it ? it.name : key; };

  function setStatus(kind, text) {
    els.status.className = 'status ' + kind;
    els.status.textContent = text || '';
  }

  /** 틀을 만든다(언어가 바뀌어 화면을 다시 지을 때마다). state = 탭 상태, controller = { onPicksChanged(), onApplied() }. */
  function attach(host, state, controller) {
    S = state;
    ctl = controller;
    els = {
      result: h('div', { class: 'ws-result', hidden: true, role: 'status' }),
      body: h('div', { class: 'ws-pv-body' }),
      counts: h('p', { class: 'ws-pv-counts' }),
      status: h('p', { class: 'status', role: 'status', 'aria-live': 'polite' }),
    };
    els.apply = h('button', { type: 'button', class: 'primary ws-apply', text: t('winset.ui.btn_apply'), disabled: true, on: { click: () => apply() } });
    els.clear = h('button', { type: 'button', class: 'ws-clear', text: t('winset.ui.btn_clear'), on: { click: () => clearAll() } });
    PC.dom.fill(host, els.result, els.body, els.counts, h('div', { class: 'row' }, els.apply, els.clear), els.status);
    cur = null;
    renderEmpty();
  }

  function renderCounts() {
    const c = M.counts(S.items, S.picks, cur);
    PC.dom.fill(els.counts, PC.wsUi.dotted(t('winset.ui.footer', c)));
    const rows = cur ? cur.rows : [];
    els.apply.disabled = busy || !cur || rows.length === 0 || rows.every((r) => r.blocked);
  }

  function renderEmpty() {
    PC.dom.fill(els.body, h('p', { class: 'muted', text: t('winset.ui.pv_empty') }));
    renderCounts();
  }

  function line(label, text) {
    return h('div', { class: 'ws-pv-line' }, h('span', { class: 'ws-pv-k', text: t(label) }), ' ', text);
  }

  function itemBlock(r) {
    const head = h('div', { class: 'ws-pv-head' }, h('strong', { text: r.name }), ' ', PC.wsUi.gradeBadge(r.grade, r.risk_reasons),
      r.scope === 'machine' ? [' ', h('span', { class: 'tag', text: t('winset.ui.scope_machine') })] : null);
    if (r.blocked) return h('div', { class: 'ws-pv-item ws-dim' }, head, h('div', { class: 'ws-reason', text: r.blocked_text || r.blocked }));
    const kids = [head];
    // 표에서는 설명이 한 줄(말줄임)이라 전체 설명은 여기서 보인다(R-035 촘촘한 표)
    const full = S.items.find((x) => x.key === r.key);
    if (full && full.desc) kids.push(line('winset.ui.pv_about', full.desc));
    kids.push(line('winset.ui.pv_now', M.valueText(r.current) + ' → ' + M.valueText(r.target)));
    if (r.loss) kids.push(line('winset.ui.pv_loss', r.loss));
    kids.push(line('winset.ui.pv_revert', r.revert), line('winset.ui.pv_when', r.apply_effect_text), line('winset.ui.pv_evidence', r.evidence_title));
    if (r.policy_notice) {
      const apps = Array.isArray(r.policy_notice_apps) && r.policy_notice_apps.length ? ' ' + t('winset.policy_notice_apps', { apps: r.policy_notice_apps.join(', ') }) : '';
      kids.push(h('div', { class: 'ws-pv-line', text: 'ⓘ ' + t('winset.policy_notice') + '.' + apps }));
    }
    return h('div', { class: 'ws-pv-item' }, kids);
  }

  function render(resp) {
    cur = resp;
    PC.dom.fill(els.body, resp.rows.map(itemBlock));
    renderCounts();
  }

  /** 고른 항목이 바뀜 — immediate 가 아니면 잠깐 모았다가 미리보기를 다시 받는다. 받기 전에는 [적용] 이 비활성(낡은 토큰으로 적용하지 않는다). */
  function schedule(immediate) {
    if (timer !== null) { clearTimeout(timer); timer = null; }
    cur = null;
    seq += 1;
    if (!M.selectionItems(S.items, S.picks).length) { renderEmpty(); setStatus('', ''); return Promise.resolve(); }
    renderCounts();
    if (immediate) return refresh();
    timer = setTimeout(() => { timer = null; refresh(); }, DEBOUNCE_MS);
    return Promise.resolve();
  }

  async function refresh() {
    const mine = ++seq;
    try {
      const r = M.checkPreview(await call('winset.preview', { items: M.selectionItems(S.items, S.picks) }));
      if (mine !== seq) return;
      render(r);
      setStatus('', '');
    } catch (e) {
      if (mine !== seq) return;
      cur = null;
      renderEmpty();
      setStatus('failed', PC.wsText.errorText(e));
    }
  }

  function clearResult() {
    els.result.hidden = true;
    PC.dom.fill(els.result);
  }

  function clearAll() {
    S.picks.clear();
    clearResult();
    ctl.onPicksChanged();
    schedule(true);
  }

  function showResult(r) {
    S.picks.clear();
    const rows = r.rows.map((x) => h('li', null, nameOf(x.key) + ' — ' + t('winset.result.' + x.result)
      + (x.error_code && x.error_code !== 'ELEVATION_REQUIRED' ? ' (' + x.error_code + ')' : '')
      + (x.error_code === 'ELEVATION_REQUIRED' ? ' — ' + t('winset.blocked.machine_scope') : '')));
    const undo = h('button', { type: 'button', class: 'ws-undo', text: t('winset.ui.btn_undo'), disabled: !(r.counts.ok > 0), on: { click: () => PC.wsHistory.revertBatch(r.batch_id) } });
    const log = h('button', { type: 'button', class: 'ws-open-history', text: t('winset.ui.btn_history'), on: { click: () => PC.main.show('settings') } });
    PC.dom.fill(els.result, h('p', { class: 'ws-result-line' }, PC.wsUi.dotted(r.result_line)), h('ul', { class: 'ws-result-rows' }, rows), h('div', { class: 'row' }, undo, log));
    els.result.hidden = false;
    ctl.onApplied();
    cur = null;
    renderEmpty();
  }

  /** [적용] — 위 머리말의 흐름. 실패하면 이유를 보이고 미리보기를 다시 받는다(토큰 1회용·5분). */
  async function apply() {
    if (!cur || busy) return;
    const pv = cur;
    busy = true;
    renderCounts();
    setStatus('pending', t('winset.ui.applying'));
    try {
      let args = { preview_token: pv.preview_token };
      if (pv.risk_items.length) {
        const total = M.counts(S.items, S.picks, pv).n;
        const d = await PC.wsWarn.ask({ kind: 'apply', riskItems: pv.risk_items, othersCount: Math.max(0, total - pv.risk_items.length), firstLine: pv.irreversible_first_line });
        if (d.action === 'cancel_all') { setStatus('', t('winset.ui.cancelled')); return; }
        if (d.action === 'skip_risk') { await applyWithoutRisk(pv); return; }
        args = { preview_token: pv.preview_token, risk_token: M.checkRisk(await call('winset.confirm_risk', { preview_token: pv.preview_token, keys: d.keys })).risk_token };
      }
      showResult(M.checkBatch(await call('winset.apply', args)));
      setStatus('', '');
    } catch (e) {
      setStatus('failed', PC.wsText.errorText(e));
      schedule(true);
    } finally {
      busy = false;
      renderCounts();
    }
  }

  /** "위험 항목만 빼고 진행": 위험 항목을 고른 목록에서 빼고 미리보기를 다시 받는다. 위험 항목이 하나도 남지 않은 것을 확인한 뒤에만 적용한다. */
  async function applyWithoutRisk(pv) {
    pv.risk_items.forEach((i) => S.picks.delete(i.key));
    ctl.onPicksChanged();
    seq += 1;
    if (!M.selectionItems(S.items, S.picks).length) { cur = null; renderEmpty(); setStatus('', t('winset.ui.nothing_left')); return; }
    const r = M.checkPreview(await call('winset.preview', { items: M.selectionItems(S.items, S.picks) }));
    render(r);
    if (r.risk_items.length) { setStatus('failed', t('winset.ui.risk_remains')); return; }
    showResult(M.checkBatch(await call('winset.apply', { preview_token: r.preview_token })));
    setStatus('', '');
  }

  global.PC.wsPreview = { attach: attach, schedule: schedule, clearResult: clearResult, renderCounts: renderCounts, current: () => cur, isBusy: () => busy };
})(window);
