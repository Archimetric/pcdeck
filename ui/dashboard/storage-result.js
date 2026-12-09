'use strict';
/* 정리 실행 결과. 실행이 끝나면(storage.status 가 작업 없음) 같은 스캔의 항목을 다시 읽어(storage.items — 실행 결과는 항목 행에 있다)
   완료 · 건너뜀 · 실패를 센다. 효과는 **끝난 결과로만** 말한다: 바로 삭제로 비운 공간은 완료된 삭제 항목의 크기 합이고,
   격리 이동 · 온라인 전용은 그 자체로 공간이 늘었다고 말하지 않는다(같은 드라이브 격리는 공간을 늘리지 않고, 온라인 전용은 재어 봐야 안다). */
(function (global) {
  const PC = global.PC;
  const M = PC.storModel;
  const T = PC.storText;
  const h = PC.dom.h;
  const $ = (id) => document.getElementById(id);
  const MAX_LISTED = 100;
  let cleaned = false; // 이 화면에서 정리를 실행해 완료된 항목이 1개 이상 있었나(R3-D9 — 다음 스캔의 빈 목록 안내)
  let shown = null; // 지금 보이는 결과 { items, exec } — 화면 언어가 바뀌면 같은 결과를 지금 언어로 다시 그린다
  /** R12 새 규칙 결과 줄의 글자(본체 문구 표 키 — 한국어·영어). */
  const tt = (key, params) => PC.wsText.t(key, params);
  const count = (v) => (typeof v === 'number' && isFinite(v) && v > 0 ? v : 0);

  function clear() {
    shown = null;
    $('stor-exec-card').hidden = true;
    PC.dom.fill($('stor-exec-body'));
  }

  function failureRow(it) {
    const why = it.detail ? ' — ' + (T.DETAIL_LABEL[it.detail] || it.detail) : '';
    return h('li', { class: 'cand-row skipped', data: { id: it.id, result: it.result || 'pending' } },
      PC.storItems.pathEl(it.path, it.short, 'cand-name'),
      h('p', { class: 'cand-desc', text: (T.RESULT_LABEL[it.result] || PC.t('dash.storage.result.pending')) + why }));
  }

  /** [R12-T6] 실행 요약(storage.status last.exec)에서 나오는 줄: 휴지통을 비운 뒤 다시 질의한 남은 크기(M-8), 쓰는 중이라 건너뛴 수(썸네일 캐시 — D-7). */
  function r12Lines(items, exec) {
    if (!exec || typeof exec !== 'object') return [];
    const out = [];
    if (items.some((it) => it.executed && it.recycle)) {
      out.push(h('li', { id: 'stor-exec-recycle', text: tt('tools.ui.storage.recycle_remaining', { size: PC.format.fmtSize(count(exec.recycle_remaining_bytes)) }) }));
    }
    if (count(exec.locked_count) > 0) out.push(h('li', { id: 'stor-exec-locked', text: tt('tools.ui.storage.locked_skipped', { n: count(exec.locked_count) }) }));
    return out;
  }

  function render(items, exec) {
    shown = { items: items, exec: exec };
    const c = M.resultCounts(items);
    const bad = items.filter((it) => it.executed && it.result !== 'ok');
    $('stor-exec-card').hidden = false;
    PC.dom.fill($('stor-exec-body'),
      h('ul', { class: 'plain-list', id: 'stor-exec-sum' },
        h('li', { text: PC.t('dash.storage.exec_sum', { total: c.total, ok: c.ok }) + (c.other > 0 ? PC.t('dash.storage.exec_sum_other', { n: c.other }) : '') }),
        c.deleted > 0 ? h('li', { text: PC.t('dash.storage.exec_deleted', { n: c.deleted, gb: M.size(c.freedBytes) }) }) : null,
        c.quarantined > 0 ? h('li', { text: PC.t('dash.storage.exec_quarantined', { n: c.quarantined }) }) : null,
        c.onlineOnly > 0 ? h('li', { text: PC.t('dash.storage.exec_online', { n: c.onlineOnly }) }) : null,
        r12Lines(items, exec)),
      bad.length > 0 ? h('h3', { class: 'sub', text: PC.t('dash.storage.exec_bad_title') }) : null,
      bad.length > 0 ? h('ul', { class: 'cand-list' }, bad.slice(0, MAX_LISTED).map(failureRow)) : null,
      bad.length > MAX_LISTED ? h('p', { class: 'muted', text: PC.t('dash.storage.exec_more', { n: bad.length - MAX_LISTED }) }) : null);
  }

  /** 실행이 끝난 스캔을 다시 읽고 결과를 그린다. exec = 끝난 직후 storage.status 의 last.exec(없으면 null — 그 줄만 빠진다). */
  async function show(scanId, exec) {
    if (!scanId) return;
    await PC.storItems.loadScan(scanId, PC.storItems.ctx());
    const items = PC.storItems.items();
    if (M.resultCounts(items).ok > 0) cleaned = true;
    render(items, exec || null);
  }

  function start() {
    $('stor-exec-close').addEventListener('click', clear);
    $('stor-exec-vault').addEventListener('click', () => {
      const q = $('q-card');
      if (q && q.scrollIntoView) q.scrollIntoView();
    });
    // 화면 언어가 바뀌면(SPEC-R13 D-1 · F-36.1) 보이는 결과를 지금 언어로 다시 그린다 — 본체 호출 0
    PC.t.onChange(() => { if (shown && !$('stor-exec-card').hidden) render(shown.items, shown.exec); });
    // 실패 줄의 짧은 경로("프로필\" ↔ "Profile\")는 항목 응답의 글자 — 항목을 새 언어로 다시 읽으면(storage-items.js) 그 항목으로 다시 그린다(R13 T-F 5)
    PC.storItems.onReload(() => { if (shown && !$('stor-exec-card').hidden) render(PC.storItems.items(), shown.exec); });
  }

  global.PC.storResult = { start: start, show: show, clear: clear, cleanedRecently: () => cleaned };
})(window);
