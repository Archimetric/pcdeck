'use strict';
/* 일괄 최적화 ② 목록 고르기 (F-18.8, F-02.18, 결재 F-D19 "제안 목록만, 체크는 직접").
   규칙:
   - 어떤 행도 미리 체크하지 않는다. 체크된 행은 사용자가 직접 고른 것이거나 이미 저장돼 있던 것(in_list)뿐이다.
   - 한꺼번에 체크해 주는 일괄 단추는 만들지 않는다.
   - 보호 목록에 속한 프로그램은 후보에 나타나지 않는다(이름 없이 개수만). 단, 회의·녹음 중이라 이번에만 빠지는 프로그램은
     본체가 준 이유 문구(protected_ko)와 함께 보여 준다(조용히 빠지지 않는다 — 03 §3.3.1 브라우저 주의).
   - 화면의 안내 문구(행 경고·브라우저 안내·빈 목록·건너뜀 이유)는 본체 응답의 *_ko 를 그대로 쓴다.
   저장은 optimize.heavy_save 한 번 — 보호 항목은 본체가 거부하고 아무것도 기록하지 않는다. 이 화면은 실행하지 않는다. */
(function (global) {
  const PC = global.PC;
  const F = PC.format;
  const I = PC.modesInfo;
  const h = PC.dom.h;
  const t = (key, params) => PC.t('dash.optimize.' + key, params);
  const tc = (key, params) => PC.t('dash.cand.' + key, params);
  const $ = (id) => document.getElementById(id);
  const LONG = 20000;

  const key = (exe) => String(exe).toLowerCase();

  let rows = [];
  let lastData = null;
  let lastPreview = null;
  let hiddenCount = 0;
  let lines = new Map();
  let touched = new Map();
  let loaded = false;
  let saving = false;
  let serial = 0;
  let afterSave = null;

  function setStatus(text, kind) {
    const el = $('opt-save-status');
    el.className = 'status ' + (kind || '');
    el.textContent = text || '';
  }

  /** heavy_list 응답에서 행을 만든다. 보호 후보는 "이번에만 빠지는" 종류(회의·녹음·소리)만 이유와 함께 남기고 나머지는 개수만 센다. */
  function build(data) {
    const savedBy = new Map(data.items.map((it) => [key(it.exe_name), it]));
    const out = [];
    const seen = new Set();
    let hidden = 0;
    data.candidates.forEach((c) => {
      const k = key(c.exe_name);
      seen.add(k);
      const saved = savedBy.get(k) || null;
      const temporary = c.protected ? I.skipReason(c.protected) !== null : false;
      if (c.protected && !temporary && !saved) {
        hidden += 1;
        return;
      }
      out.push({
        key: k, exe: c.exe_name, count: c.process_count, commit: c.commit_bytes, running: true,
        why: c.protected ? I.protectLabel(c.protected) : null, saved: saved, selected: c.in_list === true,
      });
    });
    data.items.forEach((it) => {
      if (seen.has(key(it.exe_name))) return;
      out.push({ key: key(it.exe_name), exe: it.exe_name, count: 0, commit: 0, running: false, why: null, saved: it, selected: savedBy.has(key(it.exe_name)) });
    });
    return { rows: out, hidden: hidden };
  }

  function lockUnchecked() {
    const lock = I.isPresentation();
    document.querySelectorAll('#opt-rows .cand-check').forEach((c) => { c.disabled = lock && !c.checked; });
  }

  function rowEl(r) {
    serial += 1;
    const id = 'opt-cand-' + serial;
    const check = h('input', { type: 'checkbox', id: id, class: 'cand-check', checked: r.selected, 'aria-describedby': id + '-d' });
    check.addEventListener('change', () => {
      r.selected = check.checked;
      touched.set(r.key, r.selected);
      setStatus('');
      lockUnchecked();
    });
    const meta = r.running ? PC.t(r.count === 1 ? 'dash.cand.meta_one' : 'dash.cand.meta', { n: r.count, gb: F.fmtGb(r.commit) }) : t('row_not_visible');
    const line = lines.get(r.key);
    // 목록에 든 행이 이번에 닫히지 않는 이유: 보호 근거(본체 문구) → 미리보기 줄의 이유
    const lineReason = line ? (line.protect_label ? I.protectLabel(line.protect_label) : (typeof line.reason_text === 'string' ? line.reason_text : (line.reason_ko || ''))) : '';
    const note = r.saved ? (r.why || (!r.running && lineReason ? lineReason : null)) : null;
    return h('li', { class: 'cand-row', data: { exe: r.exe } },
      h('label', { class: 'cand-main', for: id }, check, h('span', { class: 'cand-name', text: I.show(r.exe) }),
        h('span', { class: 'cand-meta', text: meta })),
      h('p', { class: 'cand-desc', id: id + '-d', text: I.describe(r.exe, r.count) }),
      h('p', { class: 'warn-line', text: PC.t('native.optimize.row_warning') }),
      I.isBrowser(r.exe) ? h('p', { class: 'warn-line', text: I.warnBrowser() }) : null,
      note ? h('p', { class: 'warn-line strong', text: note }) : null);
  }

  function skippedEl(r) {
    return h('li', { class: 'cand-row skipped', data: { exe: r.exe } },
      h('span', { class: 'cand-name', text: I.show(r.exe) }),
      h('p', { class: 'cand-desc', text: r.why }));
  }

  function section(title, hint, list, el) {
    if (list.length === 0) return null;
    return h('section', { class: 'cand-section' }, h('h4', { text: title }), hint ? h('p', { class: 'hint', text: hint }) : null,
      h('ul', { class: 'cand-list' }, list.map(el)));
  }

  function renderRows() {
    const live = rows.filter((r) => r.running && !r.why);
    const listed = rows.filter((r) => r.saved && (!r.running || r.why));
    const skipped = rows.filter((r) => !r.saved && r.why);
    PC.dom.fill($('opt-rows'),
      section(tc('running_title'), t('sec_running_hint'), live, rowEl),
      section(t('sec_listed'), t('sec_listed_hint'), listed, rowEl),
      section(tc('skipped_title'), tc('skipped_hint'), skipped, skippedEl),
      live.length + listed.length + skipped.length === 0
        ? h('p', { class: 'muted', text: tc('none_found') }) : null);
    $('opt-hidden').textContent = hiddenCount > 0 ? tc('hidden', { n: hiddenCount }) : '';
    lockUnchecked();
  }

  /** 본체 응답으로 화면을 다시 그린다. 저장하지 않은 체크 변경(touched)은 다시 읽어도 남긴다. notice = 저장 직후 안내. */
  function render(data, preview, notice) {
    lastData = data;
    lastPreview = preview;
    const built = build(data);
    rows = built.rows;
    hiddenCount = built.hidden;
    rows.forEach((r) => { if (touched.has(r.key)) r.selected = touched.get(r.key); });
    lines = new Map();
    if (preview && Array.isArray(preview.items)) preview.items.forEach((l) => lines.set(key(l.exe_name), l));
    loaded = true;
    $('opt-load').textContent = '';
    const empty = $('opt-empty');
    empty.hidden = data.items.length > 0;
    empty.textContent = data.items.length > 0 ? '' : PC.t('native.optimize.empty_list');
    $('opt-browser-note').textContent = I.warnBrowser();
    $('opt-save').disabled = saving;
    renderRows();
    setStatus(notice || '', notice ? 'applied' : '');
  }

  /** 지금 상태 한 줄 — 메모리와 저장한 목록을 닫을 때의 예상 확보 커밋(미리보기, 아무것도 실행하지 않은 계산). */
  function renderNow(preview) {
    const el = $('opt-now');
    if (!preview || !preview.memory) {
      el.textContent = '';
      return;
    }
    const m = preview.memory;
    const parts = [];
    if (typeof m.commit_bytes === 'number') parts.push(t('now_commit', { gb: F.fmtGb(m.commit_bytes) }));
    if (typeof m.in_use_bytes === 'number') parts.push(t('now_inuse', { gb: F.fmtGb(m.in_use_bytes) }));
    if (!preview.empty && Array.isArray(preview.items)) {
      const closing = preview.items.filter((l) => l.will_close).length;
      parts.push(t('now_freed', { gb: F.fmtGb(preview.expected_freed_commit_bytes), close: closing, skip: preview.items.length - closing }));
    }
    el.textContent = parts.join(' · ');
  }

  function toItem(r) {
    const s = r.saved;
    const shown = PC.names.readableName(r.exe);
    const item = {
      exe_name: r.exe, restore_policy: s ? s.restore_policy : 'relaunch', close_timeout_ms: s ? s.close_timeout_ms : 8000,
      enabled: s ? s.enabled : true,
    };
    if (s && s.display_name) item.display_name = s.display_name;
    else if (shown !== r.exe) item.display_name = shown;
    if (s && s.exe_path) item.exe_path = s.exe_path;
    if (s && s.custom_args) item.custom_args = s.custom_args;
    return item;
  }

  /** 거부 문구에 이름이 나온 행은 체크를 푼다(보호 항목이 남아 다시 저장이 막히지 않게). */
  function dropRefused(message) {
    const low = message.toLowerCase();
    const dropped = rows.filter((r) => r.selected && low.includes(r.key));
    dropped.forEach((r) => {
      r.selected = false;
      touched.set(r.key, false);
    });
    if (dropped.length > 0) renderRows();
    return dropped.length;
  }

  async function save() {
    if (saving || !loaded) return;
    saving = true;
    $('opt-save').disabled = true;
    setStatus(PC.t('dash.common.saving'));
    const items = rows.filter((r) => r.selected).map(toItem);
    let saved = false;
    try {
      await PC.bridge.call('optimize.heavy_save', { items: items }, LONG);
      saved = true;
    } catch (e) {
      const msg = I.errText(e);
      const n = dropRefused(msg);
      setStatus(t('save_failed', { why: msg }) + ' ' + t(n > 0 ? 'save_failed_unchecked' : 'save_failed_nothing'), 'failed');
    }
    if (saved) {
      touched = new Map();
      const notice = t('saved_notice', { n: items.length });
      // 저장한 목록을 본체에서 다시 읽어 화면을 맞춘다(저장 중에는 주기 갱신이 끼어들지 않는다)
      if (afterSave) await afterSave(notice);
      else setStatus(notice, 'applied');
    }
    saving = false;
    $('opt-save').disabled = false;
  }

  function start(onSaved, onReload) {
    afterSave = onSaved;
    $('opt-save').addEventListener('click', save);
    $('opt-reload').addEventListener('click', onReload);
  }

  function failed(message) {
    $('opt-load').textContent = message;
    if (!loaded) $('opt-save').disabled = true;
  }

  global.PC.optList = {
    start: start, render: render, renderNow: renderNow, rerender: () => { if (loaded) renderRows(); }, failed: failed,
    isDirty: () => touched.size > 0, isBusy: () => saving,
  };

  // 언어가 바뀌면 받아 둔 값으로 다시 그린다(저장하지 않은 체크는 그대로 — touched)
  PC.t.onChange(() => { if (loaded && lastData) { render(lastData, lastPreview, ''); renderNow(lastPreview); } });
})(window);
