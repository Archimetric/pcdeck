'use strict';
/* 격리 보관함 목록 (F-03.8~F-03.11 · F-03.20): 복원 · 영구 삭제 후보 배지 · 분리 표시 · 원장 불일치 상세 · 점검.
   - 자동으로 지우지 않는다. 배지는 표시일 뿐이고, 영구 삭제는 quarantine-purge.js 의 확인 문구 대화에서만 한다.
   - 분리된 드라이브의 항목은 원장 불일치로 세지 않고(F-03.20) "보관함 드라이브가 분리되어 있습니다 — 연결하면 복원할 수 있습니다" 로 따로 보이며
     [복원] 이 꺼진다. 분리 여부는 본체가 목록을 줄 때마다 새로 판정해 준다(volume_attached) — 화면에 고정해 두지 않는다. */
(function (global) {
  const PC = global.PC;
  const M = PC.storModel;
  const T = PC.storText;
  const F = PC.format;
  const h = PC.dom.h;
  const $ = (id) => document.getElementById(id);
  const PAGE = 200;
  const RESTORE_WAIT_MS = 120000;

  let rows = [];
  let hasMore = false;
  const purgeSel = new Set();
  let rootText = null;
  let loaded = false;

  function status(text, kind) {
    const el = $('q-status');
    el.className = 'status ' + (kind || '');
    el.textContent = text || '';
  }

  function ordered() {
    return rows.slice().sort((a, b) => (a.done === b.done ? (b.movedAt || 0) - (a.movedAt || 0) : (a.done ? 1 : -1)));
  }

  function purgeSummary() {
    const picked = rows.filter((r) => purgeSel.has(r.id));
    $('q-sel-summary').textContent = picked.length === 0 ? '' : PC.t('dash.quarantine.sel_summary', { n: picked.length, gb: M.size(M.sumItems(picked.map((r) => ({ size: r.size }))).bytes) });
    $('q-purge-go').disabled = picked.length === 0 || PC.storScan.busy();
  }

  function badges(r) {
    const out = [];
    if (r.candidate) out.push(h('span', { class: 'tag', text: PC.t('dash.quarantine.badge_candidate') }));
    if (!r.attached && !r.done) out.push(h('span', { class: 'tag live', text: PC.t('dash.quarantine.badge_detached') }));
    if (r.mismatch && r.attached) out.push(h('span', { class: 'tag warn', text: PC.t('dash.quarantine.badge_mismatch') }));
    return out;
  }

  function stateCell(r) {
    const lines = [h('span', { text: T.LEDGER_STATE[r.state] || r.state })];
    if (r.attached && r.note && T.LEDGER_NOTE[r.note]) {
      lines.push(h('p', { class: 'warn-line flat' + (r.mismatch || r.removePartial ? ' strong' : ''), text: T.LEDGER_NOTE[r.note] }));
    }
    if (!r.attached && !r.done) lines.push(h('p', { class: 'warn-line strong flat', text: T.DETACHED }));
    if (r.state === 'restored' && r.restorePath) lines.push(h('p', { class: 'muted flat' }, PC.t('dash.quarantine.restored_at'), PC.storItems.pathEl(r.restorePath, r.restoreShort)));
    return lines;
  }

  function actionCell(r) {
    const busy = PC.storScan.busy();
    const out = [];
    if (r.restorable && !r.done) {
      out.push(h('button', { type: 'button', class: 'q-restore', text: PC.t('dash.quarantine.restore'), disabled: busy || !r.attached,
        'aria-label': PC.t('dash.quarantine.restore_aria', { path: r.path }), on: { click: () => restore(r) } }));
    }
    if (r.partialCopy && r.attached) {
      out.push(h('button', { type: 'button', class: 'q-clean', text: PC.t('dash.quarantine.clean_copy'), disabled: busy,
        'aria-label': PC.t('dash.quarantine.clean_copy_aria', { path: r.path }), on: { click: () => PC.quarantinePurge.open([r.id]) } }));
    }
    return out;
  }

  function rowEl(r) {
    const box = r.purgeable
      ? h('input', { type: 'checkbox', class: 'q-pick', 'aria-label': PC.t('dash.quarantine.pick_aria', { path: r.path }), checked: purgeSel.has(r.id),
        on: { change: (ev) => { if (ev.target.checked) purgeSel.add(r.id); else purgeSel.delete(r.id); purgeSummary(); } } })
      : null;
    return h('tr', { data: { ledger: r.id, state: r.state } },
      h('td', {}, box),
      h('td', { text: r.movedAt ? F.dateTime(r.movedAt) : '—' }),
      h('th', { scope: 'row', class: 'path-cell' }, PC.storItems.pathEl(r.path, r.short), badges(r)),
      h('td', { class: 'num', text: M.size(r.size) }),
      h('td', {}, stateCell(r)),
      h('td', {}, actionCell(r)));
  }

  function render() {
    const body = $('q-body');
    PC.dom.fill(body, ordered().map(rowEl));
    if (rows.length === 0) PC.dom.fill(body, h('tr', {}, h('td', { colspan: 6, class: 'muted', text: PC.t('dash.quarantine.empty') })));
    $('q-more').hidden = !hasMore;
    const detached = rows.filter((r) => !r.attached && !r.done).length;
    const mismatch = rows.filter((r) => r.mismatch && r.attached).length;
    $('q-detached').hidden = detached === 0;
    $('q-detached').textContent = detached === 0 ? '' : PC.t('dash.quarantine.detached_count', { note: T.DETACHED, n: detached });
    $('q-mismatch').hidden = mismatch === 0;
    $('q-mismatch').textContent = mismatch === 0 ? '' : PC.t('dash.quarantine.mismatch_count', { n: mismatch });
    $('q-pick-candidates').disabled = !rows.some((r) => r.candidate && r.purgeable);
    purgeSummary();
  }

  async function load(offset, limit) {
    const want = limit || PAGE;
    const r = await PC.bridge.call('quarantine.list', { offset: offset, limit: want }, 20000);
    const list = M.arr(M.first(r, ['rows', 'items', 'entries']) || (Array.isArray(r) ? r : [])).map(M.normLedger);
    hasMore = list.length === want;
    return list;
  }

  /** limit = 처음부터 몇 줄까지 읽을지(없으면 한 쪽). 언어가 바뀌어 다시 읽을 때는 이미 [더 보기] 로 읽어 둔 줄 수만큼 읽는다. */
  async function reload(limit) {
    try {
      rows = await load(0, limit);
      loaded = true;
      const ok = new Set(rows.filter((r) => r.purgeable).map((r) => r.id));
      Array.from(purgeSel).forEach((id) => { if (!ok.has(id)) purgeSel.delete(id); });
      render();
    } catch (e) {
      status(PC.t('dash.quarantine.list_failed', { why: M.errText(e) }), 'failed');
    }
    readRoot();
  }

  async function more() {
    try {
      rows = rows.concat(await load(rows.length));
      render();
    } catch (e) {
      status(PC.t('dash.quarantine.more_failed', { why: M.errText(e) }), 'failed');
    }
  }

  /** 보관함 위치 한 줄(마지막으로 읽은 값을 지금 언어로). null = 읽지 못함 → 빈 줄. */
  function showRoot() {
    $('q-root').textContent = rootText === null ? '' : (rootText === '' ? PC.t('dash.quarantine.root_unset') : PC.t('dash.quarantine.root_line', { path: rootText }));
  }

  async function readRoot() {
    try {
      const d = await PC.bridge.call('quarantine.roots');
      // 본체(payload.rs roots)의 current 는 {value, state, usable, problem_ko} — 경로는 value(가짜 응답 대조 스윕에서 찾음: 예전엔
      // path·mount 만 읽어 위치를 골라도 늘 "아직 고르지 않았습니다" 였다)
      const now = M.first(d, ['current', 'quarantine_root', 'current_root']);
      const text = M.rootValue(now);
      rootText = text;
      showRoot();
    } catch (e) {
      rootText = null;
      showRoot();
    }
  }

  async function restore(r) {
    if (PC.storScan.busy()) return;
    status(PC.t('dash.quarantine.restoring'), 'pending');
    try {
      const res = await PC.bridge.call('quarantine.restore', { ledger_id: r.id }, RESTORE_WAIT_MS);
      // 본체(payload.rs restored)는 restore_path 를 늘 준다(복원한 위치) — 다른 이름이었는지는 renamed 로만 안다(가짜 응답 대조 스윕)
      status(res && res.renamed === true && res.restore_path
        ? PC.t('dash.quarantine.restored_renamed', { path: res.restore_path })
        : PC.t('dash.quarantine.restored_ok'), 'applied');
    } catch (e) {
      if (e && e.code === 'TIMEOUT') {
        status(PC.t('dash.quarantine.restore_slow'), 'pending');
        PC.storScan.track('restore');
        return;
      }
      status(PC.t('dash.quarantine.restore_failed', { why: e && e.code === 'VOLUME_DETACHED' ? T.DETACHED : M.errText(e) }), 'failed');
    }
    reload();
  }

  async function check() {
    if (PC.storScan.busy()) return;
    status(PC.t('dash.quarantine.checking'), 'pending');
    try {
      const res = await PC.bridge.call('quarantine.check', null, RESTORE_WAIT_MS);
      status(M.checkText(res), 'applied');
    } catch (e) {
      status(PC.t('dash.quarantine.check_failed', { why: M.errText(e) }), 'failed');
    }
    reload();
  }

  function pickCandidates() {
    purgeSel.clear();
    rows.filter((r) => r.candidate && r.purgeable).forEach((r) => purgeSel.add(r.id));
    render();
  }

  function start() {
    $('q-more').addEventListener('click', more);
    $('q-check').addEventListener('click', check);
    $('q-pick-candidates').addEventListener('click', pickCandidates);
    $('q-purge-go').addEventListener('click', () => PC.quarantinePurge.open(Array.from(purgeSel)));
    PC.storScan.onChange(() => render());
    // 화면 언어가 바뀌면(SPEC-R13 D-1) 이미 읽은 목록·위치 줄을 지금 언어로 먼저 다시 그린 뒤, 목록을 다시 읽는다 — 짧은 경로 앞머리("프로필\" ↔ "Profile\")는
    // 응답 글자라 코드 칸이 없다(R13 T-F 5). 이미 [더 보기] 로 읽은 줄 수만큼 읽는다(체크한 영구 삭제 후보는 reload 가 그대로 지킨다)
    PC.t.onChange(() => {
      if (loaded) render();
      showRoot();
      if (loaded) reload(Math.max(PAGE, rows.length));
    });
  }

  global.PC.quarantine = {
    start: start, reload: reload, status: status, rows: () => rows,
    rowsById: (ids) => rows.filter((r) => ids.indexOf(r.id) >= 0),
  };
})(window);
