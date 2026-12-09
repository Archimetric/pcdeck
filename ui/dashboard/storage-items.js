'use strict';
/* 스캔 결과: 분류 표 7종(쉬운 말 설명) + 항목 목록 + 체크 상태 (F-03.2 · F-03.3 · F-03.5 · F-03.21).
   미리 체크는 **본체가 추천(recommended)한 직접 삭제 재생성물 · 실험적이 아닌 클라우드의 온라인 전용 항목뿐**이다(storage-model.js 의
   preChecked). 격리 이동 규칙 · 사용자 규칙 · 실험적 클라우드 · 표시만 항목은 어떤 경우에도 체크하지 않는다. 일괄 체크 단추는 없다.
   항목은 스캔이 끝나면 한 번에 다 읽어 오고(미리 체크할 항목을 빠짐없이 알려고), 화면에는 100개씩 보여 준다. */
(function (global) {
  const PC = global.PC;
  const M = PC.storModel;
  const T = PC.storText;
  const F = PC.format;
  const h = PC.dom.h;
  const $ = (id) => document.getElementById(id);
  const PAGE = 500;
  const MAX_ITEMS = 50000;
  const SHOW_STEP = 100;
  const LONG = 20000;
  /** R12 새 규칙(썸네일 캐시·충돌 덤프·휴지통)의 글자는 본체 문구 표 키로(winset-text.js 가 받아 둔 표 — 한국어·영어). */
  const tt = (key, params) => PC.wsText.t(key, params);

  /** 문구 표를 아직 못 받았으면 받는다(실패해도 화면은 그린다 — 키 그대로 보여 누락이 드러난다). */
  async function ensureText() {
    try { await PC.wsText.ensure(); } catch (e) { /* 위 설명대로 */ }
  }

  /** [R12-T6] 새 규칙 줄: 썸네일 캐시 = 주의(미리 고르지 않음), 충돌 덤프·휴지통 = 위험(되돌릴 수 없음), 휴지통은 드라이브별 크기·항목 수. */
  function r12Line(it) {
    if (!it.irreversible && !it.thumb) return null;
    return h('p', { class: 'stor-r12' },
      it.thumb ? h('span', { class: 'tag tl-caution', text: tt('tools.ui.storage.caution_tag') }) : null,
      it.irreversible ? h('span', { class: 'tag tl-risk', text: tt('tools.ui.storage.risk_tag') }) : null,
      it.recycle ? h('span', { class: 'stor-recycle', text: tt('tools.ui.storage.recycle_drive',
        { drive: it.path, size: F.fmtSize(it.size), n: it.recycleItems === null ? '?' : it.recycleItems }) }) : null);
  }

  function fresh() {
    return { scanId: null, items: [], totals: [], sel: new Map(), filter: null, shown: SHOW_STEP, truncated: false, ctx: {}, startedMs: null, ready: false };
  }
  let st = fresh();

  const catMeta = (key) => T.CATEGORIES.find((c) => c.key === key) || { key: key, label: key, desc: '' };

  function selection() {
    return M.sumItems(M.selectedItems(st.items, st.sel));
  }

  /** 경로 한 칸(R3-D9): 보이는 글자는 짧은 경로 — 앞부분은 말줄임으로 줄고 끝 이름은 늘 보인다(style.css .path-short).
      전체 경로는 툴팁(title)과 화면 읽기 프로그램용 글자(sr-only)에 — 보이는 두 조각은 읽기에서 뺀다(같은 말을 두 번 읽지 않게).
      다른 조각(미리보기 · 결과 · 격리 보관함 · 비우기 대화)도 이것을 쓴다. */
  function pathEl(full, short, extraClass) {
    const f = full || '';
    const parts = M.splitPath(short || f);
    return h('span', { class: 'path-short' + (extraClass ? ' ' + extraClass : ''), title: f, data: { full: f } },
      parts.head ? h('span', { class: 'path-head', 'aria-hidden': 'true', text: parts.head }) : null,
      h('span', { class: 'path-tail', 'aria-hidden': 'true', text: parts.tail }),
      h('span', { class: 'sr-only', text: f }));
  }

  function refreshSummary() {
    const s = selection();
    const empty = s.count === 0 && st.scanId !== null
      ? M.emptyHint(st.items, PC.storResult.cleanedRecently(), st.ctx.scope) : null;
    $('stor-sel-summary').textContent = s.count === 0 ? (empty || PC.t('dash.storage.sel_none')) : PC.t('dash.storage.sel_summary', { n: s.count, gb: M.size(s.bytes) });
    $('stor-preview-btn').disabled = s.count === 0 || PC.storScan.busy();
  }

  function setFilter(key) {
    st.filter = st.filter === key ? null : key;
    st.shown = SHOW_STEP;
    render();
  }

  function renderCategories() {
    // 시스템 폴더 합계가 마지막으로 잰 값이면(R3-D8) 시스템 행 크기 옆에 "n시간 전 값"
    const age = M.storedAgeText(M.storedAgeHours(st.items, st.startedMs, Date.now()));
    PC.dom.fill($('stor-cat-body'), st.totals.map((t) => {
      const meta = catMeta(t.category);
      const on = st.filter === t.category;
      const stale = t.category === 'system_info' && age !== '';
      return h('tr', { data: { category: t.category } },
        h('th', { scope: 'row' }, h('button', { type: 'button', class: 'linklike', 'aria-pressed': String(on), text: meta.label,
          on: { click: () => setFilter(t.category) } })),
        h('td', { class: 'num', text: PC.t('dash.storage.n_items', { n: t.count }) }),
        h('td', { class: 'num' }, M.size(t.bytes), stale ? h('span', { class: 'muted stor-sys-age', text: ' · ' + age }) : null),
        h('td', { class: 'cat-desc', text: meta.desc + (t.category === 'system_info' ? ' ' + tt('tools.ui.storage.system_info_extra') : '') }));
    }));
  }

  function resultLine(it) {
    if (!it.executed) return null;
    const label = T.RESULT_LABEL[it.result] || PC.t('dash.storage.result.pending');
    const why = it.detail ? ' — ' + (T.DETAIL_LABEL[it.detail] || it.detail) : '';
    return h('p', { class: 'warn-line' + (it.result === 'ok' ? '' : ' strong'), text: PC.t('dash.storage.result_line', { label: label }) + why });
  }

  function itemEl(it) {
    const id = 'stor-it-' + it.id;
    const nameEl = pathEl(it.path, it.short, 'cand-name');
    const sizeEl = h('span', { class: 'cand-meta', text: M.size(it.size) });
    let head;
    if (it.selectable && !it.executed) {
      const box = h('input', { type: 'checkbox', id: id, class: 'stor-check', checked: st.sel.get(it.id) === true, 'aria-describedby': id + '-d',
        on: { change: (ev) => { st.sel.set(it.id, ev.target.checked); PC.storPreview.close(); refreshSummary(); } } });
      head = h('label', { class: 'cand-main', for: id }, box, nameEl, sizeEl);
    } else {
      head = h('div', { class: 'cand-main' }, nameEl, sizeEl);
    }
    const meta = [catMeta(it.category).label, it.modified ? PC.t('dash.storage.last_modified', { when: F.dateTime(it.modified) }) : null, T.ACTION_LABEL[it.action] || (it.irreversible ? tt('tools.ui.storage.action_irreversible') : null)]
      .filter(Boolean).join(' · ');
    return h('li', { class: 'cand-row' + (it.selectable ? '' : ' skipped'), data: { id: it.id, category: it.category, action: it.action } },
      head,
      h('p', { class: 'cand-desc', id: id + '-d', text: meta + (it.explanation ? ' — ' + it.explanation : '') }),
      it.linkInside ? h('p', { class: 'warn-line strong', text: T.LINK_INSIDE }) : null,
      it.experimental && it.action === 'online_only' && !it.executed ? h('p', { class: 'warn-line strong', text: T.EXPERIMENTAL_ITEM }) : null,
      it.category === 'work_folder' ? h('p', { class: 'warn-line strong', text: T.GIT_UNKNOWN }) : null,
      it.category === 'system_info' && !it.irreversible ? h('p', { class: 'warn-line', text: T.SYSTEM_INFO }) : null,
      r12Line(it),
      resultLine(it),
      PC.storScan.windirstat() ? h('p', { class: 'cand-controls' }, h('button', { type: 'button', class: 'linklike',
        'aria-label': PC.t('dash.storage.wds_open_aria', { path: it.path }), text: PC.t('dash.storage.wds_open'), on: { click: () => PC.storTools.openWinDirStat(it.path) } })) : null);
  }

  function visibleItems() {
    return st.items.filter((it) => st.filter === null || it.category === st.filter).sort((a, b) => b.size - a.size);
  }

  function render() {
    $('stor-result-card').hidden = false;
    renderCategories();
    const list = visibleItems();
    const shown = list.slice(0, st.shown);
    $('stor-list-title').textContent = st.filter === null ? PC.t('dash.storage.list_title') : PC.t('dash.storage.list_title_cat', { cat: catMeta(st.filter).label });
    $('stor-filter-clear').hidden = st.filter === null;
    PC.dom.fill($('stor-item-list'), shown.map(itemEl),
      list.length === 0 ? h('li', { class: 'muted', text: st.items.length === 0 ? T.NO_ITEMS : PC.t('dash.storage.list_empty_cat') }) : null);
    $('stor-more').hidden = list.length <= st.shown;
    $('stor-more').textContent = PC.t('dash.storage.list_more', { n: list.length - st.shown });
    $('stor-trunc-note').hidden = !st.truncated;
    $('stor-trunc-note').textContent = st.truncated ? T.TRUNCATED : '';
    refreshSummary();
  }

  /** 한 스캔의 항목을 끝까지 읽는다(500개씩). 읽는 도중 stillMine() 이 거짓이 되면(다른 스캔으로 바뀜 · 새 읽기가 시작됨) 늦게 온 응답을 버리고 null.
      onFirst(r) = 첫 쪽 응답을 받았을 때 한 번(분류 합계·스캔 정보). */
  async function readPages(scanId, stillMine, onFirst) {
    let offset = 0;
    let all = [];
    for (;;) {
      const r = await PC.bridge.call('storage.items', { scan_id: scanId, offset: offset, limit: PAGE }, LONG);
      if (!stillMine()) return null;
      if (offset === 0 && onFirst) onFirst(r);
      const rows = M.arr(r.items).map(M.normItem);
      all = all.concat(rows);
      if (rows.length < PAGE || all.length >= MAX_ITEMS) break;
      offset += PAGE;
    }
    return all;
  }

  /** 스캔 결과를 본체에서 모두 읽어 와 그린다. ctx = { scope, rootPath } (이 화면이 시작한 스캔이면). */
  async function loadScan(scanId, ctx) {
    st = fresh();
    const mine = st; // 읽는 도중 다른 스캔으로 바뀌면(clear · 새 loadScan) 늦게 온 응답은 버린다
    st.scanId = scanId;
    st.ctx = { scope: ctx && ctx.scope, rootPath: ctx && ctx.rootPath };
    $('stor-result-card').hidden = false;
    $('stor-result-note').textContent = PC.t('dash.storage.loading_scan');
    try {
      const all = await readPages(scanId, () => st === mine, (r) => {
        // 스캔 종류는 본체가 아는 값(scan.scope)이 우선이다 — 다른 곳에서 시작한 스캔도 폴더 스캔이면 도구 줄이 나온다.
        // 폴더 경로는 본체가 알려 주지 않으므로 이 화면이 시작한 스캔일 때만 안다.
        const sc = r.scan && typeof r.scan.scope === 'string' ? r.scan.scope : st.ctx.scope;
        st.ctx = { scope: sc, rootPath: sc === 'folder' ? (st.ctx.rootPath || null) : null };
        st.totals = M.normTotals(r);
        st.truncated = r.truncated === true;
        st.startedMs = r.scan && typeof r.scan.started_at_ms === 'number' ? r.scan.started_at_ms : null;
        if (PC.storage) PC.storage.setTrend(r.disk_trend);
      });
      if (all === null) return;
      await ensureText();
      if (st !== mine) return;
      st.items = all;
      st.ready = true;
      M.initSelection(all, st.sel);
      $('stor-result-note').textContent = '';
      render();
      PC.storTools.show(st.ctx);
    } catch (e) {
      if (st !== mine) return;
      $('stor-result-note').textContent = PC.t('dash.storage.load_failed', { why: M.errText(e) });
    }
  }

  let reloadSeq = 0;
  const reloadListeners = [];

  /** 화면 언어가 바뀌었을 때(R13 T-F 5): 항목의 글자 칸(설명 `explanation`·짧은 경로 앞머리 "프로필\" ↔ "Profile\")은 응답을 받은 시점의 언어로 굳어 있고
      코드 칸이 없으므로, 같은 스캔의 항목을 **다시 읽어** 글자만 바꾼다(체크·필터·몇 개까지 보였는지는 그대로 — 새 스캔이 아니다). 읽는 중에 다른 스캔으로 바뀌면 버린다.
      다 읽으면 항목 목록을 쓰는 다른 조각(미리보기·실행 결과)에 알린다(onReload). 읽지 못하면 이전 글자를 그대로 둔다(오류를 화면에 얹지 않는다). */
  async function reloadText() {
    const mine = st;
    if (!mine.ready || mine.scanId === null) return;
    reloadSeq += 1;
    const seq = reloadSeq;
    try {
      const all = await readPages(mine.scanId, () => st === mine && seq === reloadSeq, null);
      if (all === null) return;
      mine.items = all;
      render();
      reloadListeners.forEach((fn) => fn());
    } catch (e) {
      // 이전 언어의 글자가 남는다 — 다음에 언어를 바꾸거나 새로 스캔하면 맞는다
    }
  }

  function clear() {
    st = fresh();
    $('stor-result-card').hidden = true;
    PC.dom.fill($('stor-cat-body'));
    PC.dom.fill($('stor-item-list'));
    $('stor-result-note').textContent = '';
    PC.storTools.show({});
  }

  function start() {
    $('stor-filter-clear').addEventListener('click', () => { st.filter = null; st.shown = SHOW_STEP; render(); });
    $('stor-more').addEventListener('click', () => { st.shown += SHOW_STEP; render(); });
    $('stor-preview-btn').addEventListener('click', () => PC.storPreview.open());
    PC.storScan.onChange(() => { if (st.scanId !== null) refreshSummary(); });
    // 화면 언어가 바뀌면(SPEC-R13 D-1 · F-36.1) 다 읽어 온 결과만 지금 언어로 다시 그린다 — 읽는 중이면 끝날 때 새 표로 그려진다. 체크·필터는 그대로.
    // 항목의 설명·짧은 경로는 응답 글자라 즉시 다시 그린 뒤 같은 스캔을 다시 읽어 바꾼다(reloadText)
    PC.t.onChange(() => { if (st.ready) { render(); reloadText(); } });
  }

  global.PC.storItems = {
    start: start, loadScan: loadScan, clear: clear, reloadText: reloadText, onReload: (fn) => { reloadListeners.push(fn); }, scanId: () => st.scanId, items: () => st.items, selected: () => M.selectedItems(st.items, st.sel),
    selection: selection, ctx: () => st.ctx, rerender: () => { if (st.scanId !== null) render(); }, pathEl: pathEl,
  };
})(window);
