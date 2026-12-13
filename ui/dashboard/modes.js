'use strict';
/* 작업 모드 탭: 모드 목록·미리보기 + [적용]·최근 실행 기록 + [되돌리기]·복구 안내. 편집은 modes-edit.js, 보호 목록은
   modes-protect.js. 적용·되돌리기·그대로 두기·완료로 표시·다시 실행은 본체가 막대 패널과 같은 작업 줄에서 하나씩 실행한다
   (R2-T3c) — 이 화면은 결과를 받아 보여 주고 목록을 다시 읽는다. 적용은 미리보기 토큰이 있을 때만(본체도 그 밖은 거부). */
(function (global) {
  const PC = global.PC;
  const I = PC.modesInfo;
  const R = PC.modesRuns;
  const h = PC.dom.h;
  const t = (key, params) => PC.t('dash.modes.' + key, params);
  const $ = (id) => document.getElementById(id);
  const LONG = 20000;
  /** 되돌리기는 다시 실행·동기화 앱 켜기 대기가 있어 길게 기다린다(본체는 끝까지 실행한다 — 시간이 넘으면 기록에서 본다). */
  const REVERT_MS = 120000;
  const OPEN_STATES = ['applying', 'active', 'reverting'];

  const state = { presets: [], runs: [], busyRun: null, loaded: false };
  let notice = '';
  /** 다음 목록 그리기 때 보일 실패 안내(있으면 notice 대신) */
  let failure = '';
  /** 이 화면이 보낸 동작이 진행 중(단추를 잠근다) */
  let acting = false;
  // 지우기 확인을 띄워 둔 동안은 주기 갱신이 화면을 다시 그리지 않는다
  let confirming = false;

  function setStatus(text, kind) {
    const el = $('modes-list-status');
    el.className = 'status ' + (kind || '');
    el.textContent = text || '';
  }

  function openRunFor(presetId) {
    return state.runs.find((r) => r.preset_id === presetId && OPEN_STATES.includes(r.state)) || null;
  }

  function summary(p) {
    const items = p.items.filter((i) => i.enabled);
    const closes = items.filter((i) => i.item_type === 'close_app').length;
    const throttles = items.length - closes;
    const parts = [t('sum_close', { n: closes }), t('sum_throttle', { n: throttles })];
    if (p.keep_awake) parts.push(t('sum_awake'));
    if (p.pause_cloud) parts.push(t('sum_cloud'));
    p.triggers.forEach((trg) => {
      if (trg.type === 'pressure') parts.push(t('sum_pressure'));
      if (trg.type === 'process_started') parts.push(t('sum_started', { name: I.show(trg.param) }));
    });
    if (p.auto_apply) parts.push(t('sum_auto', { sec: p.countdown_sec }));
    if (!p.enabled) parts.push(t('sum_disabled'));
    return parts.join(' · ');
  }

  function programNames(p) {
    const names = p.items.filter((i) => i.enabled).map((i) => I.show(i.exe_name));
    return names.length > 0 ? t('programs', { names: names.join(', ') }) : t('programs_none');
  }

  function confirmDelete(p, slot) {
    confirming = true;
    PC.dom.fill(slot,
      h('span', { class: 'status failed', role: 'alert', text: t('confirm_delete', { name: p.name }) }),
      h('button', { type: 'button', class: 'danger', text: t('btn_delete'), on: { click: () => doDelete(p) } }),
      h('button', { type: 'button', text: PC.t('dash.common.cancel'), on: { click: () => renderList() } }));
  }

  async function doDelete(p) {
    try {
      await PC.bridge.call('modes.delete', { id: p.id }, LONG);
      notice = t('deleted_notice', { name: p.name });
    } catch (e) {
      setStatus(t('delete_failed', { why: I.errText(e) }), 'failed');
      return;
    }
    await refresh(true);
  }

  async function doPreview(p) {
    const card = $('mode-preview-card');
    card.hidden = false;
    $('mode-preview-title').textContent = t('preview_title', { name: p.name });
    PC.dom.fill($('mode-preview-body'), h('p', { class: 'muted', text: t('preview_loading') }));
    try {
      const data = await PC.bridge.call('modes.preview', { preset_id: p.id }, LONG);
      R.renderPreview($('mode-preview-body'), data, () => doApply(p, data));
    } catch (e) {
      PC.dom.fill($('mode-preview-body'), h('p', { class: 'status failed', text: t('preview_failed', { why: I.errText(e) }) }));
    }
  }

  /** 미리보기의 [적용] — 그 미리보기의 토큰으로(5분, 한 번). 닫기마다 최대 제한 시간만큼 기다리므로 넉넉히 기다린다. */
  async function doApply(p, data) {
    if (acting) return;
    acting = true;
    const btn = $('btn-preview-apply');
    if (btn) btn.disabled = true;
    const st = $('preview-apply-status');
    if (st) st.textContent = t('applying');
    const waitMs = 30000 + 10000 * (data.plan.close_count + data.plan.cloud.length);
    try {
      const o = await PC.bridge.call('modes.apply', { preset_id: p.id, preview_token: data.preview_token }, waitMs);
      PC.dom.fill($('mode-preview-body'), R.applyResult(o));
      $('mode-preview-title').textContent = t('apply_title', { name: p.name });
    } catch (e) {
      if (st) st.textContent = t('apply_failed', { why: I.errText(e) }) + (e && e.code === 'PREVIEW_EXPIRED' ? ' ' + t('preview_expired_tail') : '');
      if (btn) btn.disabled = !(e && e.code !== 'PREVIEW_EXPIRED');
    } finally {
      acting = false;
    }
    await refresh(true);
  }

  /** 기록·복구 안내의 단추 — 결과는 목록 위 상태 줄에. kind = revert | keep | mark_done | relaunch(이때 name = 다시 실행할 프로그램 이름). */
  async function act(cmd, args, kind, name) {
    if (acting) return;
    acting = true;
    setStatus(t('act_busy_' + kind, { name: name }), '');
    renderTables();
    try {
      const o = await PC.bridge.call(cmd, args, cmd === 'modes.revert' ? REVERT_MS : LONG);
      if (cmd === 'modes.relaunch') notice = o.launched ? t('act_relaunched', { name: name, note: I.noteRestore() }) : t('act_already', { name: name });
      else if (cmd === 'modes.keep') notice = t('keep_done', { text: PC.t.pick(o.summary, 'text') });
      else notice = R.revertText(o);
    } catch (e) {
      failure = t('act_fail_' + kind, { name: name, why: I.errText(e) });
    }
    acting = false;
    await refresh(true);
  }

  function renderTables() {
    const busy = acting || state.busyRun !== null;
    R.renderRuns($('runs-body'), state.runs, act, busy);
    R.renderRecovery($('modes-recovery'), state.recovery || [], act, busy);
  }

  function edit(p, kind) {
    PC.modesEdit.open(p, kind, (message) => {
      if (message) notice = message;
      refresh(true);
      const back = $('btn-mode-new');
      if (back) back.focus();
    });
  }

  function presetRow(p, label) {
    const run = openRunFor(p.id);
    const locked = run !== null;
    const why = t('locked_why');
    // data-focus-key = 다시 그린 뒤 초점을 돌려줄 같은 단추를 찾는 열쇠(모드 번호 + 단추 종류)
    const key = (kind) => ({ focusKey: kind + ':' + p.id });
    const actions = h('div', { class: 'mode-actions' },
      h('button', { type: 'button', class: 'edit-btn', data: key('edit'), text: t('btn_edit'), disabled: locked, title: locked ? why : null, on: { click: () => edit(p) } }),
      h('button', { type: 'button', class: 'preview-btn', data: key('preview'), text: t('btn_preview'), disabled: !p.enabled || p.items.length === 0,
        title: p.items.length === 0 ? t('no_programs_title') : null, on: { click: () => doPreview(p) } }),
      h('button', { type: 'button', class: 'delete-btn', data: key('delete'), text: t('btn_delete'), disabled: locked, title: locked ? why : null }));
    actions.lastChild.addEventListener('click', () => confirmDelete(p, actions));
    return h('li', { class: 'mode-row', data: { preset: p.id, kind: p.kind } },
      h('div', { class: 'mode-main' }, h('strong', { class: 'mode-name', text: p.name }), h('span', { class: 'tag', text: label }),
        run ? h('span', { class: 'tag live', text: I.stateText(run.state) }) : null),
      h('p', { class: 'hint', text: summary(p) }), h('p', { class: 'hint', text: programNames(p) }), actions);
  }

  function emptyBuiltin(b) {
    return h('li', { class: 'mode-row empty', data: { kind: b.kind } },
      h('div', { class: 'mode-main' }, h('strong', { class: 'mode-name', text: b.name }), h('span', { class: 'tag', text: t('tag_builtin') })),
      h('p', { class: 'hint', text: b.desc + ' — ' + t('not_made_tail') }),
      h('div', { class: 'mode-actions' }, h('button', { type: 'button', class: 'create-btn', text: t('create_mode', { name: b.name }), on: { click: () => edit(null, b.kind) } })));
  }

  function renderList() {
    confirming = false;
    const shown = new Set();
    const rows = [];
    I.kinds().forEach((b) => {
      const p = state.presets.find((x) => x.kind === b.kind);
      if (p) {
        shown.add(p.id);
        rows.push(presetRow(p, t('tag_builtin')));
      } else {
        rows.push(emptyBuiltin(b));
      }
    });
    state.presets.filter((p) => !shown.has(p.id) && p.kind !== 'optimize').forEach((p) => rows.push(presetRow(p, t('tag_mine'))));
    // 다시 짓기 전 초점이 목록 단추에 있었으면 다시 지은 뒤 같은 단추(같은 열쇠)로 돌려준다
    const list = $('modes-list');
    const act = document.activeElement;
    const focusKey = act && act.dataset ? act.dataset.focusKey || '' : '';
    PC.dom.fill(list, rows);
    if (focusKey && !act.isConnected) {
      const again = Array.prototype.find.call(list.querySelectorAll('button'), (b) => b.dataset.focusKey === focusKey);
      if (again && typeof again.focus === 'function') again.focus();
    }
    renderStatus();
  }

  function renderStatus() {
    if (failure) setStatus(failure, 'failed');
    else if (!acting) setStatus(notice, 'applied');
  }

  async function refresh(force) {
    await PC.t.ready().catch(() => {});
    if (PC.modesEdit.isOpen() || (confirming && !force)) return;
    const [list, runs, diag] = await Promise.allSettled([
      PC.bridge.call('modes.list', null, LONG),
      PC.bridge.call('modes.runs', { limit: 20 }, LONG),
      PC.bridge.call('diagnostics.capabilities'),
    ]);
    if (PC.modesEdit.isOpen()) return;
    if (diag.status === 'fulfilled') I.setPresentation(!!diag.value.runtime.presentation_active);
    $('modes-presentation').hidden = !I.isPresentation();
    if (list.status === 'rejected') {
      if (!state.loaded || force) setStatus(t('list_failed', { why: I.errText(list.reason) }), 'failed');
      return;
    }
    state.loaded = true;
    state.presets = list.value.presets;
    state.runs = runs.status === 'fulfilled' ? runs.value.runs : [];
    state.recovery = runs.status === 'fulfilled' ? runs.value.recovery : [];
    state.busyRun = runs.status === 'fulfilled' ? runs.value.busy_run : null;
    // 주기 갱신에서 받은 값·표시 상태가 지난번과 같으면 목록·표를 다시 짓지 않는다 — 단추가 바뀌면 누르는 중(누름과 뗌 사이)의
    // 클릭이 사라지고 키보드 초점이 튄다. 상태 줄(안내 한 줄을 다음 갱신에서 지우는 것)은 그대로 한다
    const sig = JSON.stringify([state.presets, state.runs, state.recovery, state.busyRun, I.isPresentation(), acting, PC.t.lang()]);
    if (force === true || sig !== state.sig || confirming) {
      state.sig = sig;
      renderList();
      renderTables();
    } else {
      renderStatus();
    }
    $('modes-busy').hidden = state.busyRun === null;
    if (state.busyRun !== null) $('modes-busy').textContent = t('busy');
    PC.modesProtect.refresh();
    notice = '';
    failure = '';
  }

  /** 언어가 바뀌면 받아 둔 값으로 목록·표를 다시 그리고, 이전 언어로 만든 미리보기 카드는 닫는다(다시 누르면 새 언어로 만든다). */
  function repaint() {
    $('mode-preview-card').hidden = true;
    PC.dom.fill($('mode-preview-body'));
    $('mode-preview-title').textContent = '';
    if (!state.loaded) return;
    if (!confirming) renderList();
    renderTables();
    if (state.busyRun !== null) $('modes-busy').textContent = t('busy');
  }

  function start() {
    PC.t.onChange(repaint);
    $('btn-mode-new').addEventListener('click', () => edit(null, 'custom'));
    $('btn-preview-close').addEventListener('click', () => { $('mode-preview-card').hidden = true; });
    PC.modesProtect.start();
  }

  global.PC.modes = { refresh: refresh, start: start };
})(window);
