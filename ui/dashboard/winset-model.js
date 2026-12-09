'use strict';
/* "Windows 설정" 탭의 순수 논리 — 응답 모양 검사 · 거르기 · 고를 수 있는가 · 개수 · 값 표시. DOM 을 만지지 않는다(node 단위 시험 대상).
   응답 모양 검사는 본체 응답 그대로다: 모르는 필드는 무시하고, 필요한 필드가 없거나 종류가 다르면 BAD_SHAPE 오류로 던져 화면이 오류를 보이게 한다. */
(function (global) {
  const PC = global.PC;
  const T = () => PC.wsText;

  function kindOf(v) {
    return Array.isArray(v) ? 'array' : (v === null ? 'null' : typeof v);
  }

  /** obj 에 필요한 필드(이름 → 종류 'string'|'number'|'boolean'|'array'|'object'|'any')가 있는지. 없으면 BAD_SHAPE 를 던진다. */
  function need(obj, fields, what) {
    if (kindOf(obj) !== 'object') throw T().shapeError(what + ' is not an object');
    Object.keys(fields).forEach((name) => {
      const want = fields[name];
      if (!(name in obj) || (want !== 'any' && kindOf(obj[name]) !== want)) throw T().shapeError(what + '.' + name);
    });
    return obj;
  }

  function each(list, fields, what) {
    list.forEach((x, i) => need(x, fields, what + '[' + i + ']'));
  }

  const ITEM = {
    key: 'string', category: 'string', name: 'string', desc: 'string', scope: 'string', tags: 'array', directions: 'array', applied_direction: 'string',
    value: 'object', apply_effect_text: 'string', recommended: 'object', policy_notice: 'object', evidence: 'object', available: 'boolean',
  };
  const DIRECTION = { name: 'string', grade: 'string', irreversible: 'boolean', revert_to: 'any', risk_reasons: 'any', warn: 'any' };
  const PREVIEW_ROW = { key: 'string', direction: 'string', scope: 'string', grade: 'string', name: 'string', current: 'any', target: 'any', blocked: 'any' };
  const RISK_ITEM = { key: 'string', direction: 'string', name: 'string', irreversible: 'boolean', risk_reasons: 'any', warn: 'any' };
  const HISTORY = { id: 'number', batch_id: 'number', key: 'string', direction: 'string', result: 'string', state: 'string', can_revert: 'boolean', can_mark_done: 'boolean', risky_revert: 'boolean' };

  function checkCatalog(r) {
    need(r, { catalog_version: 'number', items: 'array' }, 'winset.catalog');
    each(r.items, ITEM, 'catalog.items');
    r.items.forEach((it, i) => each(it.directions, DIRECTION, 'catalog.items[' + i + '].directions'));
    return r;
  }

  function checkStatus(r) {
    need(r, { statuses: 'array' }, 'winset.status');
    each(r.statuses, { key: 'string', state: 'string' }, 'status.statuses');
    return r;
  }

  function checkPreview(r) {
    need(r, { rows: 'array', risk_items: 'array', has_irreversible: 'boolean', preview_token: 'string', expires_at_ms: 'number' }, 'winset.preview');
    each(r.rows, PREVIEW_ROW, 'preview.rows');
    each(r.risk_items, RISK_ITEM, 'preview.risk_items');
    return r;
  }

  function checkRisk(r) {
    need(r, { risk_token: 'string', confirmed_keys: 'array', excluded_keys: 'array' }, 'winset.confirm_risk');
    return r;
  }

  function checkBatch(r) {
    need(r, { batch_id: 'number', counts: 'object', rows: 'array', result_line: 'string' }, 'winset.apply');
    each(r.rows, { change_id: 'number', key: 'string', result: 'string', state: 'string' }, 'apply.rows');
    return r;
  }

  function checkHistory(r) {
    need(r, { changes: 'array' }, 'winset.history');
    each(r.changes, HISTORY, 'history.changes');
    return r;
  }

  /** 범주 줄 — 이 탭에 나오는 범주(도구 범주 tool_* 는 도구 탭 몫)를 카탈로그 순서대로, 항목 수와 함께. */
  function categories(items) {
    const out = [];
    items.forEach((it) => {
      if (it.category.indexOf('tool_') === 0) return;
      let c = out.find((x) => x.key === it.category);
      if (!c) { c = { key: it.category, total: 0 }; out.push(c); }
      c.total += 1;
    });
    return out;
  }

  function direction(item, name) {
    return item.directions.find((d) => d.name === name) || null;
  }

  /** 항목을 [적용] 했을 때 가는 방향의 등급(카탈로그가 방향별로 정한다 — F-24.5). */
  function applyGrade(item) {
    const d = direction(item, item.applied_direction);
    return d ? d.grade : 'safe';
  }

  function statusOf(statusMap, key) {
    return statusMap[key] || null;
  }

  /** 이 항목을 고를 수 있는가 → { ok, reason(문구 키 또는 이미 풀린 글자) }. 흐리게 보이는 항목은 늘 이유가 있다(F-24.12). */
  function selectable(item, status) {
    if (!item.available) return { ok: false, text: item.unavailable_text || '' };
    if (item.scope === 'machine') return { ok: false, key: 'winset.ui.machine_soon' };
    if (status && status.state === 'unsupported_here') return { ok: false, key: 'winset.status.unsupported_here' };
    return { ok: true };
  }

  /** 검색(이름·설명·꼬리표, 현재 언어) + 범주 + 꼬리표 + 토글. opts = { category, query, tag, appliedOnly, hideRisk, hideUnavailable }. */
  function filterItems(items, statusMap, opts) {
    const q = String(opts.query || '').trim().toLowerCase();
    return items.filter((it) => {
      if (opts.category && it.category !== opts.category) return false;
      if (opts.tag && !it.tags.some((t) => t.key === opts.tag)) return false;
      if (opts.appliedOnly) {
        const st = statusOf(statusMap, it.key);
        if (!st || st.state !== 'applied') return false;
      }
      if (opts.hideRisk && applyGrade(it) === 'risk') return false;
      if (opts.hideUnavailable && !it.available) return false;
      if (!q) return true;
      const hay = [it.name, it.desc].concat(it.tags.map((t) => t.text)).join('\n').toLowerCase();
      return hay.indexOf(q) >= 0;
    });
  }

  /** 항목 목록에 나오는 꼬리표(키 → 글자) — 처음 나온 순서. */
  function tagsOf(items) {
    const out = [];
    items.forEach((it) => it.tags.forEach((t) => { if (!out.some((x) => x.key === t.key)) out.push({ key: t.key, text: t.text }); }));
    return out;
  }

  /** 고른 항목(picks: Map 키 → { number? }) → winset.preview 의 items. 방향은 늘 그 항목의 적용 방향이다. */
  function selectionItems(items, picks) {
    const out = [];
    items.forEach((it) => {
      if (!picks.has(it.key)) return;
      const sel = { key: it.key, direction: it.applied_direction };
      const p = picks.get(it.key);
      if (it.value.kind === 'number' && p && typeof p.number === 'number') sel.number = p.number;
      out.push(sel);
    });
    return out;
  }

  /** 아래 고정 줄의 수: 고른 항목 · 위험 · 관리자 필요(PC 전체 몫이 든 것). */
  function counts(items, picks, preview) {
    const picked = items.filter((it) => picks.has(it.key));
    const admin = picked.filter((it) => it.scope !== 'user').length;
    const risk = preview ? preview.risk_items.length : picked.filter((it) => applyGrade(it) === 'risk').length;
    return { n: picked.length, risk: risk, admin: admin };
  }

  /** 저장된 값 표기({absent}·{dword}·{qword}·{sz}·{spi}·{spi_flags}·{shell}·배열·null). 경로·이름은 응답에 없다. */
  function valueText(v) {
    if (v === null || v === undefined) return T().t('winset.ui.val_unknown');
    if (Array.isArray(v)) return v.map(valueText).join(' + ');
    if (v.absent === true) return T().t('winset.ui.val_absent');
    if ('dword' in v) return String(v.dword);
    if ('qword' in v) return String(v.qword);
    if ('sz' in v) return String(v.sz);
    // 사용자 설정 API 값(SPEC-R9 §5 의 `user_api` — `{spi}`·`{spi_flags}`·`{shell}` 숫자)
    for (const k of ['spi', 'spi_flags', 'shell']) if (k in v) return String(v[k]);
    return T().t('winset.ui.val_unknown');
  }

  const MARKS = { applied: '●', not_applied: '○', partial: '◐', unsupported_here: '⊘', unreadable: '?' };

  function stateMark(state) {
    return MARKS[state] || '?';
  }

  /** 위험 사유 'SI' → ['S','I']. */
  function reasonLetters(reasons) {
    return typeof reasons === 'string' ? reasons.split('') : [];
  }

  global.PC.wsModel = {
    need, checkCatalog, checkStatus, checkPreview, checkRisk, checkBatch, checkHistory, categories, direction, applyGrade, selectable,
    filterItems, tagsOf, selectionItems, counts, valueText, stateMark, reasonLetters,
  };
})(window);
