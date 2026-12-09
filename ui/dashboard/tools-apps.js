'use strict';
/* 도구 → 기본 앱 (R12-T6, F-33 · AC-81 · AC-83 · SPEC-R12 D-2 · D-3 · D-9 · H-1).
   명령: tools.apps.list → {preview_token, apps[], removed[], running_checked, reverted_now, undo_text, close_text, warn_text, store_button_text} ·
   tools.apps.confirm_risk(package_ids, preview_token) → {risk_token} · tools.apps.remove(package_ids, preview_token, risk_token?) · tools.apps.open_store(package_id).
   제거 흐름: 체크 → [고른 앱 제거…] → 미리보기 창(앱 이름 · "되돌리기 = 스토어에서 다시 받기(앱 안 데이터는 돌아오지 않을 수 있음)" · "제거하는 동안 이 앱이 열려 있으면
   닫힙니다" — 본체 문구) → 재설치를 확인하지 않은 앱이 섞이면 **위험 경고 창**(winset-warn.js 재사용, 기본 [취소] — 취소면 본체 호출 0) → confirm_risk →
   remove. 실행 중이면(APP_RUNNING) "먼저 앱을 닫으세요" + [다시 시도]. 제거한 앱은 [스토어에서 다시 받기]. 일괄 체크 단추는 없다(처음에는 하나도 안 켜짐). */
(function (global) {
  const PC = global.PC;
  const U = PC.toolsUi;
  const h = PC.dom.h;
  const t = U.t;

  const S = { data: null, picks: new Set(), results: [], retry: null, loaded: false, loading: null, busy: false, pane: null };

  const APP = {
    package_id: 'string', name: 'string', publisher: 'string', family: 'string', size_bytes: '?number', size_text: '?string', verified: 'bool', verified_text: 'string',
    grade: 'string', grade_text: 'string', unremovable: 'bool', unremovable_text: '?string', running: 'bool', running_text: '?string', altered: 'bool', altered_text: '?string',
  };

  function check(r) {
    U.need(r, { preview_token: 'string', expires_at_ms: 'number', apps: 'array', removed: 'array', running_checked: 'bool', reverted_now: 'number',
      undo_text: 'string', close_text: 'string', warn_text: 'string', store_button_text: 'string' }, 'tools.apps.list');
    r.apps.forEach((a, i) => U.need(a, APP, 'tools.apps.list.apps[' + i + ']'));
    r.removed.forEach((a, i) => U.need(a, { package_id: 'string', family: 'string', can_open_store: 'bool', state_text: 'string' }, 'tools.apps.list.removed[' + i + ']'));
    return r;
  }

  const msgEl = () => (S.pane ? S.pane.querySelector('.tl-msg') : null);
  const say = (text, failed) => U.setMsg(msgEl(), text, failed);

  async function load() {
    if (!S.loading) {
      S.loading = (async () => {
        try {
          S.data = check(await U.call('tools.apps.list', undefined, U.LIST_MS));
          // 목록에서 사라진 앱의 체크는 버린다(새 목록의 식별자만 보낸다)
          const ids = new Set(S.data.apps.filter((a) => !a.unremovable).map((a) => a.package_id));
          Array.from(S.picks).forEach((id) => { if (!ids.has(id)) S.picks.delete(id); });
          S.loaded = true;
          render();
        } catch (e) {
          S.loaded = true;
          render();
          say(t('tools.ui.list_failed', { why: U.errText(e) }), true);
        }
      })().finally(() => { S.loading = null; });
    }
    return S.loading;
  }

  function picked() {
    return S.data ? S.data.apps.filter((a) => S.picks.has(a.package_id)) : [];
  }

  /** 미리보기 창 — 고른 앱 이름 + 되돌리기 문구(AC-83) + 닫힘 문구(D-2). 기본 초점 [취소]. */
  function previewDialog(apps) {
    return U.confirm({
      title: t('tools.ui.apps.preview_title'),
      body: [
        h('p', { text: t('tools.ui.apps.preview_lead') }),
        h('ul', { class: 'tl-acts-list' }, apps.map((a) => h('li', {}, h('span', { class: 'tl-name', text: a.name }), ' ',
          U.tags([[a.verified_text, a.verified ? '' : 'tl-risk'], [a.altered_text, 'tl-alt']])))),
        h('p', { class: 'warn-line flat', text: S.data.undo_text }),
        h('p', { class: 'warn-line flat', text: S.data.close_text }),
      ],
      okLabel: t('tools.ui.apps.go'),
      okKind: apps.some((a) => !a.verified) ? 'danger' : 'primary',
    });
  }

  async function removeFlow() {
    if (S.busy || !S.data) return;
    const apps = picked();
    if (!apps.length) return;
    say('');
    if (!(await previewDialog(apps))) return;
    const risky = apps.filter((a) => !a.verified);
    let riskToken = null;
    if (risky.length) {
      // 위험 I(재설치 미확인) — 경고 창의 [실행] 을 따로 눌러야 한다. 묶음에서 위험 앱만 빼는 길은 없다(체크 잠금 — 본체 토큰이 그 집합 전체에 묶인다)
      const ans = await PC.wsWarn.ask({
        kind: 'apply', locked: true,
        riskItems: risky.map((a) => ({ key: a.package_id, name: a.name, warn: S.data.warn_text, irreversible: true, risk_reasons: 'I' })),
        // 함께 제거되는 확인 앱은 바로 앞 미리보기 창에 이미 보였다(경고 창의 "함께 적용됩니다" 문구는 설정 항목용이라 쓰지 않는다)
        othersCount: 0,
      });
      if (!ans || ans.action !== 'run') return;
    }
    S.busy = true;
    const ids = apps.map((a) => a.package_id);
    const token = S.data.preview_token;
    try {
      if (risky.length) riskToken = U.need(await U.call('tools.apps.confirm_risk', { package_ids: ids, preview_token: token }), { risk_token: 'string' }, 'tools.apps.confirm_risk').risk_token;
    } catch (e) {
      S.busy = false;
      await failed(e);
      return;
    }
    S.busy = false;
    await remove(ids, token, riskToken, apps);
  }

  async function remove(ids, token, riskToken, apps) {
    S.busy = true;
    S.retry = null;
    say('');
    const args = { package_ids: ids, preview_token: token };
    if (riskToken) args.risk_token = riskToken;
    const nameOf = (id) => { const a = apps.find((x) => x.package_id === id); return a ? a.name : id; };
    try {
      const r = U.need(await U.call('tools.apps.remove', args), { items: 'array' }, 'tools.apps.remove');
      const ok = r.items.filter((i) => i && i.result === 'ok').length;
      S.results.unshift({ text: t('tools.ui.apps.done', { ok: ok, other: r.items.length - ok }), failed: ok < r.items.length });
      r.items.filter((i) => i && i.result !== 'ok').forEach((i) => {
        const why = U.reasonText(i);
        S.results.unshift({ text: nameOf(i.package_id) + ': ' + U.resultText(i) + (why ? ' — ' + why : '') + (i.hresult ? ' (' + i.hresult + ')' : ''), failed: true });
      });
      S.picks.clear();
      S.busy = false;
      await load();
    } catch (e) {
      S.busy = false;
      if (e && e.code === 'APP_RUNNING') {
        // 강제 종료 없음(D-2) — 사용자가 앱을 닫고 같은 요청을 다시 보낸다(본체는 실행 중 검사를 위험 토큰보다 먼저 해 토큰이 타지 않는다)
        S.retry = { ids: ids, token: token, riskToken: riskToken, apps: apps };
        render();
        say(t('tools.ui.apps.running_first'), true);
        return;
      }
      await failed(e);
    }
  }

  async function failed(e) {
    if (e && e.code === 'PREVIEW_EXPIRED') {
      await load();
      say(t('tools.ui.expired'), true);
    } else {
      say(U.errText(e), true);
      await load();
    }
  }

  async function openStore(id) {
    say('');
    try {
      await U.call('tools.apps.open_store', { package_id: id });
    } catch (e) {
      await failed(e);
    }
  }

  function row(a) {
    const box = h('input', { type: 'checkbox', class: 'tl-pick', 'aria-label': t('tools.ui.apps.pick_label', { name: a.name }), disabled: a.unremovable || S.busy, data: { id: a.package_id } });
    box.checked = S.picks.has(a.package_id);
    box.addEventListener('change', () => {
      if (box.checked) S.picks.add(a.package_id); else S.picks.delete(a.package_id);
      S.retry = null;
      renderBar();
    });
    return h('tr', { data: { id: a.package_id, grade: a.grade } },
      h('td', {}, box),
      h('th', { scope: 'row', class: 'tl-wide' }, h('span', { class: 'tl-clip', title: a.name }, h('span', { class: 'tl-name', text: a.name }), U.tags([[a.altered_text, 'tl-alt']]))),
      h('td', {}, U.clip(a.publisher)),
      h('td', { class: 'num', text: a.size_bytes !== null ? U.sizeText(a.size_bytes) : (a.size_text || '') }),
      h('td', { text: a.verified_text }),
      h('td', {}, h('span', { class: 'badge ws-grade ' + (a.grade === 'risk' ? 'level-danger' : 'level-caution'), text: a.grade_text })),
      h('td', {}, U.tags([[a.running_text, 'tl-other'], [a.unremovable_text, '']])));
  }

  function removedSection(d) {
    if (!d.removed.length) return null;
    return [
      h('h3', { class: 'tl-h3', text: t('tools.ui.apps.removed_head') }),
      U.table([{ key: 'name', wide: true }, { key: 'state' }, { key: 'action' }], d.removed.map((r) => h('tr', { data: { id: r.package_id } },
        h('th', { scope: 'row', class: 'tl-wide' }, U.clip(r.family)),
        h('td', { text: r.state_text }),
        h('td', {}, r.can_open_store ? h('button', { type: 'button', class: 'tl-mini', text: d.store_button_text, on: { click: () => openStore(r.package_id) } }) : null)))),
    ];
  }

  function renderBar() {
    const bar = S.pane && S.pane.querySelector('.tl-bar');
    if (!bar) return;
    const n = picked().length;
    const d = S.data;
    PC.dom.fill(bar,
      h('span', { class: 'tl-count', text: d ? t('tools.ui.count', { n: d.apps.length }) : (S.loaded ? '' : t('tools.ui.loading')) }),
      h('span', { class: 'tl-count', text: t('tools.ui.apps.selected', { n: n }) }),
      h('button', { type: 'button', class: 'danger', text: t('tools.ui.apps.remove_btn'), disabled: n === 0 || S.busy, on: { click: removeFlow } }),
      S.retry ? h('button', { type: 'button', text: t('tools.ui.apps.retry'), disabled: S.busy, on: { click: () => { const r = S.retry; remove(r.ids, r.token, r.riskToken, r.apps); } } }) : null,
      h('button', { type: 'button', text: t('tools.ui.reload'), on: { click: () => { say(''); S.retry = null; load(); } } }));
  }

  function resultsBox() {
    if (!S.results.length) return null;
    return h('div', { class: 'tl-res', role: 'status' }, S.results.slice(0, 6).map((r) => h('p', {}, h('span', { class: r.failed ? 'failed' : '', text: r.text }))));
  }

  function render() {
    if (!S.pane) return;
    const keep = msgEl() ? [msgEl().textContent, msgEl().classList.contains('failed')] : ['', false];
    const d = S.data;
    PC.dom.fill(S.pane,
      h('div', { class: 'tl-bar' }),
      d && !d.running_checked ? h('p', { class: 'tl-note warn', text: t('tools.ui.apps.running_unchecked') }) : null,
      d && d.reverted_now > 0 ? h('p', { class: 'tl-note', text: t('tools.ui.apps.reverted_now', { n: d.reverted_now }) }) : null,
      h('p', { class: 'tl-msg', role: 'status' }),
      resultsBox(),
      d ? (d.apps.length ? U.table([{ key: 'pick' }, { key: 'name', wide: true }, { key: 'publisher' }, { key: 'size' }, { key: 'verified' }, { key: 'grade' }, { key: 'state' }], d.apps.map(row))
        : h('p', { class: 'tl-note', text: t('tools.ui.empty') })) : null,
      d ? removedSection(d) : null);
    renderBar();
    U.setMsg(msgEl(), keep[0], keep[1]);
  }

  function mount(pane) {
    S.pane = pane;
    render();
  }

  function refresh(force) {
    if (S.busy) return Promise.resolve();
    const stale = !S.data || S.data.expires_at_ms - Date.now() < 15000;
    return force || stale ? load() : Promise.resolve();
  }

  function reset() {
    S.data = null;
    S.loaded = false;
    S.results = [];
    S.retry = null;
    S.picks.clear();
  }

  global.PC.toolsApps = { mount: mount, refresh: refresh, render: render, reset: reset, state: () => S };
})(window);
