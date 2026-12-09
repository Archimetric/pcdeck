'use strict';
/* 도구 → 시작 프로그램 (R12-T6, F-31 · SPEC-R12 D-1 · M-4 · M-5 · M-9 · H-1).
   명령: tools.startup.list → {preview_token, entries[], sources[]} · tools.startup.set(entry_id, enabled, preview_token) · tools.startup.revert(change_id) ·
   tools.startup.open_location(entry_id). 식별자는 직전 목록이 준 entry_id 만 보낸다(경로·레지스트리 위치를 만들지 않는다).
   표: 이름(말줄임 + [자세히] 로 명령줄) · 게시자 · 메모리(R13 T-C — memory_bytes, 없으면 "—") · 자리 · 상태 · 동작. 동작 칸은 응답 그대로 —
     locked → 자물쇠 글자 + 보호 이유(lock_text) / switchable → 스위치 / 그 밖 → 보기만 이유(view_only_text: "보기만 — 관리자 권한이 필요합니다"·
     "형식을 모름 — 작업 관리자에서 바꾸세요"·"정책으로 등록됨" 등) + [파일 위치 열기](can_open_location 이 거짓이면 비활성 — 네트워크·이동식 경로).
   스위치를 바꾸면 결과 줄이 생기고, 바뀐 행은 [되돌리기] 로 쓰기 전 값으로 돌린다(본체가 지금 값이 우리가 쓴 바이트일 때만 되쓴다). */
(function (global) {
  const PC = global.PC;
  const U = PC.toolsUi;
  const h = PC.dom.h;
  const t = U.t;

  const S = { data: null, results: [], loaded: false, loading: null, busy: false, pane: null };

  const ENTRY = {
    entry_id: 'string', name: 'string', command: '?string', publisher: '?string', publisher_text: '?string', location: 'string', location_text: 'string',
    state: 'string', state_text: 'string', switchable: 'bool', locked: 'bool', lock_text: '?string', view_only_text: '?string', can_open_location: 'bool',
    altered: 'bool', altered_text: '?string', memory_bytes: '?number',
  };

  function check(r) {
    U.need(r, { preview_token: 'string', expires_at_ms: 'number', entries: 'array', sources: 'array' }, 'tools.startup.list');
    r.entries.forEach((e, i) => U.need(e, ENTRY, 'tools.startup.list.entries[' + i + ']'));
    r.sources.forEach((s, i) => U.need(s, { location: 'string', available: 'bool', reason_text: '?string' }, 'tools.startup.list.sources[' + i + ']'));
    return r;
  }

  function msgEl() {
    return S.pane ? S.pane.querySelector('.tl-msg') : null;
  }

  function say(text, failed) {
    U.setMsg(msgEl(), text, failed);
  }

  async function load() {
    if (!S.loading) {
      S.loading = (async () => {
        try {
          S.data = check(await U.call('tools.startup.list', undefined, U.LIST_MS));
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

  function nameOf(id) {
    const e = S.data && S.data.entries.find((x) => x.entry_id === id);
    return e ? e.name : '';
  }

  /** 오류 공통 처리 — 목록이 바뀌었으면(PREVIEW_EXPIRED) 다시 읽고 다시 누르라고 한다. */
  async function failed(e) {
    if (e && e.code === 'PREVIEW_EXPIRED') {
      await load();
      say(t('tools.ui.expired'), true);
    } else {
      say(U.errText(e), true);
      await load();
    }
  }

  async function setEntry(entry, enabled) {
    if (S.busy || !S.data) return;
    S.busy = true;
    say('');
    try {
      const o = await U.call('tools.startup.set', { entry_id: entry.entry_id, enabled: enabled, preview_token: S.data.preview_token });
      const ok = o && o.result === 'ok';
      const why = U.reasonText(o);
      S.results.unshift({
        name: entry.name,
        text: ok ? t(enabled ? 'tools.ui.startup.done_on' : 'tools.ui.startup.done_off', { name: entry.name }) : entry.name + ': ' + U.resultText(o) + (why ? ' — ' + why : ''),
        failed: !ok && !(o && o.changed === false),
        changeId: ok && typeof o.change_id === 'number' ? o.change_id : null,
      });
      S.busy = false;
      await load();
    } catch (e) {
      S.busy = false;
      await failed(e);
    }
  }

  async function revert(res) {
    if (S.busy || res.changeId === null) return;
    S.busy = true;
    say('');
    try {
      const o = await U.call('tools.startup.revert', { change_id: res.changeId });
      const why = U.reasonText(o);
      res.changeId = null;
      res.text = res.name + ': ' + (o && typeof o.original_state_text === 'string' ? o.original_state_text : U.resultText(o)) + (why ? ' — ' + why : '');
      res.failed = !(o && o.result === 'ok');
      S.busy = false;
      await load();
    } catch (e) {
      S.busy = false;
      await failed(e);
    }
  }

  async function openLocation(entry) {
    say('');
    try {
      await U.call('tools.startup.open_location', { entry_id: entry.entry_id });
      say(t('tools.ui.startup.opened'));
    } catch (e) {
      await failed(e);
    }
  }

  function actionCell(e) {
    const kids = [];
    if (e.locked) {
      kids.push(h('span', { class: 'tl-lock', text: t('tools.ui.locked') }), ' ', h('span', { class: 'tl-why', text: e.lock_text || '' }));
    } else if (e.switchable) {
      const box = h('input', { type: 'checkbox', role: 'switch', class: 'tl-switch-box', 'aria-label': t('tools.ui.startup.switch_label', { name: e.name }), disabled: S.busy, data: { id: e.entry_id } });
      box.checked = e.state === 'on';
      box.addEventListener('change', () => setEntry(e, box.checked));
      // 동작 칸은 스위치(체크 상자)만 — 켜짐/꺼짐 글자는 바로 옆 상태 칸에 이미 있다(같은 글자를 두 번 보이지 않는다, R13 T-F 11). 접근성 이름은 aria-label 이 그대로 준다
      kids.push(h('label', { class: 'tl-switch' }, box));
    } else {
      kids.push(h('span', { class: 'tl-why', text: e.view_only_text || t('tools.ui.view_only') }));
    }
    kids.push(' ', h('button', { type: 'button', class: 'tl-mini', text: t('tools.ui.startup.open_location'), disabled: !e.can_open_location,
      on: { click: () => openLocation(e) } }));
    return h('td', {}, kids);
  }

  function row(e) {
    let tr = null;
    const sub = e.command ? h('span', { class: 'tl-sub' }, h('span', { class: 'tl-k', text: t('tools.ui.startup.command') }), h('span', { class: 'tl-mono', text: e.command })) : null;
    tr = h('tr', { data: { id: e.entry_id, location: e.location } },
      h('th', { scope: 'row', class: 'tl-wide' },
        h('span', { class: 'tl-clip', title: e.name }, h('span', { class: 'tl-name', text: e.name }), U.tags([[e.altered_text, 'tl-alt']])),
        sub,
        e.command ? U.detailsButton(() => tr, e.name) : null),
      h('td', {}, U.clip(e.publisher || e.publisher_text || '')),
      // R13 T-C 메모리 칸: 같은 실행 파일로 지금 도는 프로세스 묶음의 커밋(메모리 표시와 같은 표본). 돌고 있지 않으면 "—"(0 이 아니다)
      h('td', { class: 'num', text: typeof e.memory_bytes === 'number' ? U.sizeText(e.memory_bytes) : '—',
        title: typeof e.memory_bytes === 'number' ? t('tools.ui.startup.memory_hint') : t('tools.ui.startup.memory_none') }),
      h('td', { text: e.location_text }),
      h('td', { text: e.state_text }),
      actionCell(e));
    return tr;
  }

  function resultsBox() {
    if (!S.results.length) return null;
    return h('div', { class: 'tl-res', role: 'status' }, S.results.slice(0, 5).map((r) => h('p', {},
      h('span', { class: r.failed ? 'failed' : '', text: r.text }),
      r.changeId !== null ? h('button', { type: 'button', class: 'tl-mini', text: t('tools.ui.undo'), disabled: S.busy, on: { click: () => revert(r) } }) : null)));
  }

  function render() {
    if (!S.pane) return;
    const keepMsg = msgEl() ? [msgEl().textContent, msgEl().classList.contains('failed')] : ['', false];
    const d = S.data;
    const bar = h('div', { class: 'tl-bar' },
      h('span', { class: 'tl-count', text: d ? t('tools.ui.count', { n: d.entries.length }) : (S.loaded ? '' : t('tools.ui.loading')) }),
      h('button', { type: 'button', text: t('tools.ui.reload'), on: { click: () => { say(''); load(); } } }));
    const problems = d ? d.sources.filter((s) => !s.available && s.reason_text).map((s) => h('p', { class: 'tl-note warn',
      text: t('tools.startup.location.' + s.location) + ' — ' + s.reason_text })) : [];
    PC.dom.fill(S.pane, bar, h('p', { class: 'tl-msg', role: 'status' }), resultsBox(), problems,
      d ? (d.entries.length ? U.table([{ key: 'name', wide: true }, { key: 'publisher' }, { key: 'memory', num: true }, { key: 'location' }, { key: 'state' }, { key: 'action' }], d.entries.map(row))
        : h('p', { class: 'tl-note', text: t('tools.ui.empty') })) : null);
    U.setMsg(msgEl(), keepMsg[0], keepMsg[1]);
  }

  function mount(pane) {
    S.pane = pane;
    render();
  }

  /** 하위 화면이 보일 때. 처음이거나 목록 토큰이 곧 만료되면 다시 읽는다(5초 갱신이 이것을 부른다 — 열거를 매번 하지 않는다). */
  function refresh(force) {
    if (S.busy) return Promise.resolve();
    const stale = !S.data || S.data.expires_at_ms - Date.now() < 15000;
    if (force || stale) return load();
    return Promise.resolve();
  }

  /** 언어가 바뀌었다 — 본체가 준 글자(자리·상태·이유)도 옛 언어라 비우고 다시 읽는다. */
  function reset() {
    S.data = null;
    S.loaded = false;
    S.results = [];
  }

  global.PC.toolsStartup = { mount: mount, refresh: refresh, render: render, reset: reset, nameOf: nameOf, state: () => S };
})(window);
