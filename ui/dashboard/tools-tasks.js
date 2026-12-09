'use strict';
/* 도구 → 예약 작업 (R12-T6, F-32 · SPEC-R12 D-4 · D-5 · M-1 · M-2 · M-3 · L-6 · L-8 · H-1 ⑤).
   명령: tools.tasks.list → {preview_token, tasks[], deleted[], truncated, folders_failed, unseen_note, vault_files, vault_text} ·
   tools.tasks.action(task_id, action, preview_token) · tools.tasks.revert_preview(change_id) · tools.tasks.revert(change_id, preview_token?).
   - 단추는 응답의 buttons 그대로만 그린다([삭제] 는 buttons 에 delete 가 있고 delete_allowed 일 때만). 판정(내 계정·권한·폴더·재등록 가능)은 본체 몫.
     버튼이 있는데 [삭제] 가 없는 작업은 M-3 문구(delete_block_text — "이 작업은 지우면 다시 등록할 수 없습니다 — 끄기를 쓰세요"), 버튼이 없으면 보기만 이유.
   - 꼬리표: 숨김 · 다른 계정이 만든 작업 · (리소스 문자열) · 표시할 수 없는 글자가 있었습니다.
   - [삭제] 확인 창에 보관 안내(L-8 — 본체 vault_text). [켜기]·[끄기] 결과에는 [되돌리기](반대 동작, 토큰 없음).
   - 지운 작업의 [되돌리기] = revert_preview 로 받은 **모든 동작의 실행 파일·인자**를 보인 확인 창 → revert(change_id, preview_token) (M-1).
   - "사용자 권한으로 보이지 않는 작업이 있을 수 있습니다" 한 줄(본체 unseen_note)을 늘 보인다. */
(function (global) {
  const PC = global.PC;
  const U = PC.toolsUi;
  const h = PC.dom.h;
  const t = U.t;
  const ACTIONS = ['run', 'stop', 'enable', 'disable', 'delete'];

  const S = { data: null, results: [], loaded: false, loading: null, busy: false, pane: null };

  const TASK = {
    task_id: 'string', name: 'string', folder: 'string', author: '?string', author_resource_text: '?string', description: '?string', state_text: 'string',
    enabled: 'bool', last_run_ms: '?number', next_run_ms: '?number', last_result: '?string', hidden_text: '?string', other_account_text: '?string',
    locked: 'bool', lock_text: '?string', view_only_text: '?string', buttons: 'array', delete_allowed: 'bool', delete_block_text: '?string',
    altered_text: '?string',
  };

  function check(r) {
    U.need(r, { preview_token: 'string', expires_at_ms: 'number', tasks: 'array', deleted: 'array', truncated: 'bool', folders_failed: 'number',
      unseen_note: 'string', vault_files: 'number', vault_text: 'string' }, 'tools.tasks.list');
    r.tasks.forEach((x, i) => U.need(x, TASK, 'tools.tasks.list.tasks[' + i + ']'));
    r.deleted.forEach((x, i) => U.need(x, { change_id: 'number', name: 'string', state: 'string' }, 'tools.tasks.list.deleted[' + i + ']'));
    return r;
  }

  const msgEl = () => (S.pane ? S.pane.querySelector('.tl-msg') : null);
  const say = (text, failed) => U.setMsg(msgEl(), text, failed);

  async function load() {
    if (!S.loading) {
      S.loading = (async () => {
        try {
          S.data = check(await U.call('tools.tasks.list', undefined, U.LIST_MS));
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

  async function failed(e) {
    if (e && e.code === 'PREVIEW_EXPIRED') {
      await load();
      say(t('tools.ui.expired'), true);
    } else {
      say(U.errText(e), true);
      await load();
    }
  }

  function outcomeLine(name, actionLabel, o) {
    const why = U.reasonText(o);
    return t('tools.ui.tasks.done', { name: name, action: actionLabel, result: U.resultText(o) }) + (why ? ' — ' + why : '');
  }

  async function act(task, action) {
    if (S.busy || !S.data) return;
    if (action === 'delete') {
      const ok = await U.confirm({
        title: t('tools.ui.tasks.delete_title'),
        body: [h('p', { text: t('tools.ui.tasks.delete_body', { name: task.name }) }), h('p', { class: 'tl-note', text: S.data.vault_text })],
        okLabel: t('tools.ui.tasks.btn.delete'),
        okKind: 'danger',
      });
      if (!ok) return;
    }
    S.busy = true;
    say('');
    const label = t('tools.ui.tasks.btn.' + action);
    try {
      const o = await U.call('tools.tasks.action', { task_id: task.task_id, action: action, preview_token: S.data.preview_token });
      const ok = o && o.result === 'ok';
      S.results.unshift({
        name: task.name,
        text: outcomeLine(task.name, label, o),
        failed: !ok && !(o && o.unchanged === true),
        // 켜기·끄기만 되돌릴 것이 있다(실행·중지는 기록만, 삭제는 아래 '지운 작업' 에서)
        changeId: ok && (action === 'enable' || action === 'disable') && typeof o.change_id === 'number' ? o.change_id : null,
      });
      S.busy = false;
      await load();
    } catch (e) {
      S.busy = false;
      await failed(e);
    }
  }

  async function revertToggle(res) {
    if (S.busy || res.changeId === null) return;
    S.busy = true;
    say('');
    try {
      const o = await U.call('tools.tasks.revert', { change_id: res.changeId });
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

  function actionItem(a) {
    if (a && a.kind === 'exec') {
      return h('li', {},
        h('div', {}, h('span', { class: 'tl-k', text: t('tools.ui.tasks.action_path') }), h('span', { class: 'tl-mono', text: a.path || '' })),
        h('div', {}, h('span', { class: 'tl-k', text: t('tools.ui.tasks.action_args') }), h('span', { class: 'tl-mono', text: a.arguments || '' })),
        a.altered ? U.tags([[t('tools.ui.pc.altered'), 'tl-alt']]) : null);
    }
    return h('li', { text: t('tools.ui.tasks.action_other', { type: a && typeof a.type === 'number' ? a.type : '?' }) });
  }

  /** 지운 작업 되돌리기 — 미리보기(모든 Exec 동작)를 보인 뒤에만 다시 등록한다(M-1). */
  async function revertDeleted(row) {
    if (S.busy) return;
    S.busy = true;
    say('');
    let r;
    try {
      r = U.need(await U.call('tools.tasks.revert_preview', { change_id: row.change_id }), { ready: 'bool' }, 'tools.tasks.revert_preview');
    } catch (e) {
      S.busy = false;
      await failed(e);
      return;
    }
    S.busy = false;
    if (!r.ready || !r.preview) {
      S.results.unshift({ name: row.name, text: row.name + ': ' + U.resultText(r.outcome) + (U.reasonText(r.outcome) ? ' — ' + U.reasonText(r.outcome) : ''), failed: true, changeId: null });
      await load();
      return;
    }
    const p = r.preview;
    const ok = await U.confirm({
      title: t('tools.ui.tasks.revert_title'),
      body: [
        h('p', { class: 'strong-line', text: p.confirm_text || '' }),
        h('p', {}, h('span', { class: 'tl-k', text: t('tools.ui.col.name') }), h('span', { text: p.name || '' }), p.name_altered ? U.tags([[t('tools.ui.pc.altered'), 'tl-alt']]) : null),
        h('ul', { class: 'tl-acts-list' }, (Array.isArray(p.actions) ? p.actions : []).map(actionItem)),
      ],
      okLabel: t('tools.ui.undo'),
      okKind: 'primary',
    });
    if (!ok) return;
    S.busy = true;
    try {
      const o = await U.call('tools.tasks.revert', { change_id: p.change_id, preview_token: p.preview_token });
      const why = U.reasonText(o);
      S.results.unshift({ name: p.name, text: (p.name || row.name) + ': ' + (o && typeof o.original_state_text === 'string' ? o.original_state_text : U.resultText(o)) + (why ? ' — ' + why : ''),
        failed: !(o && o.result === 'ok'), changeId: null });
      S.busy = false;
      await load();
    } catch (e) {
      S.busy = false;
      await failed(e);
    }
  }

  function actionCell(x) {
    if (x.locked) return h('td', {}, h('span', { class: 'tl-lock', text: t('tools.ui.locked') }), ' ', h('span', { class: 'tl-why', text: x.lock_text || '' }));
    const shown = x.buttons.filter((b) => ACTIONS.indexOf(b) >= 0 && (b !== 'delete' || x.delete_allowed));
    if (!shown.length) return h('td', {}, h('span', { class: 'tl-why', text: x.view_only_text || t('tools.ui.view_only') }));
    return h('td', {},
      h('span', { class: 'tl-acts' }, shown.map((b) => h('button', { type: 'button', class: b === 'delete' ? 'danger' : '', text: t('tools.ui.tasks.btn.' + b),
        disabled: S.busy, data: { action: b }, on: { click: () => act(x, b) } }))),
      x.delete_block_text ? h('div', { class: 'tl-why tl-block', text: x.delete_block_text }) : null);
  }

  function row(x) {
    let tr = null;
    const tagList = U.tags([[x.hidden_text, ''], [x.other_account_text, 'tl-other'], [x.author_resource_text, ''], [x.altered_text, 'tl-alt']]);
    const subs = [
      x.author ? h('span', { class: 'tl-sub' }, h('span', { class: 'tl-k', text: t('tools.ui.tasks.author') }), h('span', { text: x.author })) : null,
      x.description ? h('span', { class: 'tl-sub' }, h('span', { class: 'tl-k', text: t('tools.ui.tasks.description') }), h('span', { text: x.description })) : null,
    ].filter(Boolean);
    tr = h('tr', { data: { id: x.task_id } },
      h('th', { scope: 'row', class: 'tl-wide' },
        h('span', { class: 'tl-clip', title: x.name }, h('span', { class: 'tl-name', text: x.name }), tagList),
        subs,
        subs.length ? U.detailsButton(() => tr, x.name) : null),
      h('td', {}, U.clip(x.folder)),
      h('td', { text: x.state_text }),
      h('td', { text: U.timeText(x.last_run_ms) }),
      h('td', { text: U.timeText(x.next_run_ms) }),
      h('td', { class: 'tl-mono', text: x.last_result || '' }),
      actionCell(x));
    return tr;
  }

  function deletedSection(d) {
    if (!d.deleted.length) return null;
    return [
      h('h3', { class: 'tl-h3', text: t('tools.ui.tasks.deleted_head') }),
      h('p', { class: 'tl-note', text: d.vault_text }),
      U.table([{ key: 'name', wide: true }, { key: 'state' }, { key: 'action' }], d.deleted.map((x) => h('tr', { data: { change: String(x.change_id) } },
        h('th', { scope: 'row', class: 'tl-wide' }, U.clip(x.name)),
        h('td', { text: t('tools.ui.tasks.deleted.' + (x.state === 'revert_failed' ? 'revert_failed' : 'applied')) }),
        h('td', {}, x.state === 'applied' ? h('button', { type: 'button', class: 'tl-mini', text: t('tools.ui.undo'), disabled: S.busy, on: { click: () => revertDeleted(x) } }) : null)))),
    ];
  }

  function resultsBox() {
    if (!S.results.length) return null;
    return h('div', { class: 'tl-res', role: 'status' }, S.results.slice(0, 5).map((r) => h('p', {},
      h('span', { class: r.failed ? 'failed' : '', text: r.text }),
      r.changeId !== null ? h('button', { type: 'button', class: 'tl-mini', text: t('tools.ui.undo'), disabled: S.busy, on: { click: () => revertToggle(r) } }) : null)));
  }

  function render() {
    if (!S.pane) return;
    const keep = msgEl() ? [msgEl().textContent, msgEl().classList.contains('failed')] : ['', false];
    const d = S.data;
    PC.dom.fill(S.pane,
      h('div', { class: 'tl-bar' },
        h('span', { class: 'tl-count', text: d ? t('tools.ui.count', { n: d.tasks.length }) : (S.loaded ? '' : t('tools.ui.loading')) }),
        h('button', { type: 'button', text: t('tools.ui.reload'), on: { click: () => { say(''); load(); } } })),
      d ? h('p', { class: 'tl-note', text: d.unseen_note }) : null,
      d && d.truncated ? h('p', { class: 'tl-note warn', text: t('tools.ui.tasks.truncated') }) : null,
      d && d.folders_failed > 0 ? h('p', { class: 'tl-note warn', text: t('tools.ui.tasks.folders_failed', { n: d.folders_failed }) }) : null,
      h('p', { class: 'tl-msg', role: 'status' }),
      resultsBox(),
      d ? (d.tasks.length ? U.table([{ key: 'name', wide: true }, { key: 'folder' }, { key: 'state' }, { key: 'last_run' }, { key: 'next_run' }, { key: 'result' }, { key: 'action' }], d.tasks.map(row))
        : h('p', { class: 'tl-note', text: t('tools.ui.empty') })) : null,
      d ? deletedSection(d) : null);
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
  }

  global.PC.toolsTasks = { mount: mount, refresh: refresh, render: render, reset: reset, state: () => S };
})(window);
