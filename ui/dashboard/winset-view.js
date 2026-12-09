'use strict';
/* "Windows 설정" 탭의 왼쪽 범주 줄 · 위쪽 검색·꼬리표·토글 · 가운데 항목 표 (F-24.12 · 03 §2.3 "Windows 설정").
   촘촘한 한 줄(R-020 C안): 체크 · 이름(+권장 ★ · 정책 안내) · 등급 배지(안전·주의·위험 + 글자) · 범위 · 지금 상태(표시 + 글자). 조건이 맞지 않는 항목은 흐리게 +
   이유 한 줄이고 고를 수 없다. 처음 열면 아무것도 체크돼 있지 않다(F-24.2). 글자는 모두 PC.wsText 의 문구 키다. */
(function (global) {
  const PC = global.PC;
  const h = PC.dom.h;
  const M = PC.wsModel;
  const t = (key, params) => PC.wsText.t(key, params);
  let els = {};

  function seg(label, pressed, onClick) {
    return h('button', { type: 'button', text: label, 'aria-pressed': String(!!pressed), on: { click: onClick } });
  }

  /** 틀(툴바 · 범주 줄 · 표 자리 · 미리보기 자리)을 만든다. 언어가 바뀌면 다시 부른다(필터·고른 항목은 S 에 있다). cb = { onFilter(), onToggle(item, on), onNumber() }. */
  function build(root, S, cb) {
    els = {
      cats: h('nav', { class: 'ws-cats', 'aria-label': t('winset.ui.cats') }),
      tags: h('div', { class: 'ws-tags', role: 'group', 'aria-label': t('winset.ui.tags') }),
      toggles: h('div', { class: 'ws-toggles', role: 'group' }),
      table: h('div', { class: 'ws-table-wrap' }),
      preview: h('aside', { class: 'ws-preview', 'aria-label': t('winset.ui.preview') }),
      cb: cb,
    };
    els.search = h('input', { type: 'text', class: 'ws-search', 'aria-label': t('winset.ui.search'), placeholder: t('winset.ui.search_hint'), value: S.filters.query });
    els.search.addEventListener('input', () => { S.filters.query = els.search.value; cb.onFilter(false); });
    els.error = h('p', { class: 'status failed ws-error', role: 'alert', hidden: true });
    // R13 T-C: 원래대로 돌아간 설정 줄(winset-drift.js 가 채운다 — 없으면 숨김)
    els.drift = h('section', { class: 'ws-drift', 'aria-label': t('winset.ui.drift_label'), hidden: true });
    PC.dom.fill(root, els.drift,
      h('div', { class: 'ws-toolbar' }, els.search, els.tags, els.toggles), els.error,
      h('div', { class: 'ws-layout' }, els.cats, els.table, els.preview));
    return els;
  }

  /** 읽기 오류 한 줄(없으면 숨김). */
  function showError(text) {
    if (!els.error) return;
    els.error.hidden = !text;
    els.error.textContent = text || '';
  }

  /** 표를 다시 그린 뒤 키보드 초점을 그 항목의 체크 상자로 돌려놓는다. */
  function focusCheck(key) {
    const box = Array.from(els.table.querySelectorAll('.ws-check')).find((b) => b.dataset.key === key);
    if (box) box.focus();
  }

  function renderBar(S) {
    const f = S.filters;
    const applied = (key) => S.items.filter((it) => it.category === key && S.statusMap[it.key] && S.statusMap[it.key].state === 'applied').length;
    PC.dom.fill(els.cats,
      seg(t('winset.ui.cat_all'), f.category === null, () => { f.category = null; els.cb.onFilter(true); }),
      M.categories(S.items).map((c) => seg(t('winset.cat.' + c.key) + ' ' + t('winset.ui.cat_count', { applied: S.statusLoaded ? applied(c.key) : '–', total: c.total }),
        f.category === c.key, () => { f.category = c.key; els.cb.onFilter(true); })));
    PC.dom.fill(els.tags,
      seg(t('winset.ui.tag_all'), f.tag === null, () => { f.tag = null; els.cb.onFilter(true); }),
      M.tagsOf(S.items).map((tg) => seg(tg.text, f.tag === tg.key, () => { f.tag = tg.key; els.cb.onFilter(true); })));
    const flip = (name) => () => { f[name] = !f[name]; els.cb.onFilter(true); };
    PC.dom.fill(els.toggles,
      seg(t('winset.ui.only_applied'), f.appliedOnly, flip('appliedOnly')),
      seg(t('winset.ui.hide_risk'), f.hideRisk, flip('hideRisk')),
      seg(t('winset.ui.hide_unavailable'), f.hideUnavailable, flip('hideUnavailable')));
  }

  /** 설명 한 줄(넘치면 말줄임) — 누르면 그 항목만 전체가 펼쳐지고 다시 누르면 접힌다. 펼친 항목은 S.open 에 있어 표를 다시 그려도 유지된다.
      전체 글은 title(마우스를 올리면)·고른 뒤 미리보기 칸에도 나온다. 말줄임은 일부러 한 것이라 data-ws-clamp 로 표시한다(시험 하네스의 잘림 검사가 구분한다). */
  function descToggle(it, S) {
    if (!S.open) S.open = new Set();
    const open = S.open.has(it.key);
    const btn = h('button', { type: 'button', class: 'ws-desc' + (open ? ' ws-desc-open' : ''), text: it.desc, title: it.desc, 'aria-expanded': String(open), 'data-ws-clamp': '1' });
    btn.addEventListener('click', () => {
      const now = !S.open.has(it.key);
      if (now) S.open.add(it.key); else S.open.delete(it.key);
      if (now) btn.classList.add('ws-desc-open'); else btn.classList.remove('ws-desc-open');
      btn.setAttribute('aria-expanded', String(now));
    });
    return btn;
  }

  function nameCell(it, sel, S) {
    const kids = [h('strong', { class: 'ws-name', text: it.name })];
    if (it.recommended.flag) kids.push(h('span', { class: 'ws-star', text: '★', title: it.recommended.reason || '', 'aria-label': t('winset.ui.recommended') }));
    if (it.policy_notice.flag) kids.push(h('span', { class: 'tag ws-policy', text: 'ⓘ ' + t('winset.ui.policy_badge'), title: t('winset.policy_notice') }));
    const cell = h('div', { class: 'ws-cell-name' }, h('div', { class: 'ws-name-line' }, kids), descToggle(it, S));
    if (!sel.ok) cell.appendChild(h('div', { class: 'ws-reason', text: sel.text || t(sel.key) }));
    const pick = S.picks.get(it.key);
    if (pick && it.value.kind === 'number') {
      const v = it.value;
      const input = h('input', { type: 'number', class: 'ws-number', min: v.min, max: v.max, step: v.step, value: pick.number, 'aria-label': it.name + ' (' + v.unit + ')' });
      input.addEventListener('input', () => { pick.number = parseInt(input.value, 10); els.cb.onNumber(); });
      cell.appendChild(h('div', { class: 'ws-numrow' }, input, h('span', { class: 'hint', text: v.unit })));
    }
    return cell;
  }

  function row(it, S) {
    const st = S.statusMap[it.key] || null;
    const sel = M.selectable(it, st);
    const box = h('input', { type: 'checkbox', class: 'ws-check', checked: S.picks.has(it.key) && sel.ok, disabled: !sel.ok, 'aria-label': it.name, data: { key: it.key } });
    box.addEventListener('change', () => els.cb.onToggle(it, box.checked));
    const dir = M.direction(it, it.applied_direction);
    const state = st ? h('span', { class: 'ws-state', 'data-state': st.state, text: M.stateMark(st.state) + ' ' + t('winset.status.' + st.state),
      title: st.machine_unread ? t('winset.blocked.machine_scope') : null })
      : h('span', { class: 'ws-state muted', text: S.statusLoaded ? '?' : t('winset.ui.reading') });
    return h('tr', { class: 'ws-row' + (sel.ok ? '' : ' ws-dim'), data: { key: it.key } },
      h('td', null, box), h('td', { class: 'ws-td-name' }, nameCell(it, sel, S)),
      h('td', null, PC.wsUi.gradeBadge(M.applyGrade(it), dir && dir.risk_reasons)),
      h('td', null, h('span', { class: 'tag', text: t('winset.ui.scope_' + it.scope) })), h('td', null, state));
  }

  function renderTable(S) {
    if (!S.loaded) {
      PC.dom.fill(els.table, h('p', { class: 'muted ws-empty', text: t('winset.ui.loading') }));
      return [];
    }
    const list = M.filterItems(S.items, S.statusMap, S.filters);
    if (!list.length) {
      PC.dom.fill(els.table, h('p', { class: 'muted ws-empty', text: t(S.items.length ? 'winset.ui.no_match' : 'winset.ui.empty_catalog') }));
      return list;
    }
    const head = h('tr', null, ['', 'name', 'grade', 'scope', 'state'].map((c) => h('th', { scope: 'col', text: c ? t('winset.ui.col_' + c) : '' })));
    PC.dom.fill(els.table, h('table', { class: 'table ws-table' }, h('thead', null, head), h('tbody', null, list.map((it) => row(it, S)))));
    return list;
  }

  global.PC.wsView = { build: build, renderBar: renderBar, renderTable: renderTable, showError: showError, focusCheck: focusCheck, previewHost: () => els.preview, driftHost: () => els.drift };
})(window);
