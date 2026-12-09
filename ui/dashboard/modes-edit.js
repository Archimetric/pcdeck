'use strict';
/* 작업 모드 편집 화면 (F-02.1·F-02.2·F-02.8·F-02.9·F-02.12·F-02.14·F-02.18·F-15.1).
   저장은 modes.save 한 번 — 보호 항목·잘못된 입력은 본체가 거부하고 아무것도 기록하지 않는다(AC-09).
   시작 조건 중 이 화면이 아는 것(메모리 압박·프로그램 시작·예약)만 다시 만들고, 모르는 종류는 지우지 않고 그대로 돌려보낸다.
   글자는 문구 표(dash.edit.* · dash.cand.*)의 키다(R13 T-B2). 언어가 바뀌면 입력 중이던 값을 상태로 읽어 둔 뒤 화면을 같은 상태로 다시 만든다(rebuild). */
(function (global) {
  const PC = global.PC;
  const I = PC.modesInfo;
  const R = PC.modesRows;
  const h = PC.dom.h;
  const $ = (id) => document.getElementById(id);
  const t = (key, params) => PC.t('dash.edit.' + key, params);
  const tc = (key, params) => PC.t('dash.cand.' + key, params);
  const LONG = 20000;
  const EXE_SHAPE = /^[^\\/:*?"<>|\s][^\\/:*?"<>|]*\.exe$/i;
  /** 요일 번호 1~7(월~일) — 글자는 dash.edit.wd1~wd7 */
  const WEEKDAYS = [1, 2, 3, 4, 5, 6, 7];
  /** 본체와 같은 한도: 예약은 한 모드에 8개, 시작 조건(압박·프로그램 시작·예약)은 모두 합쳐 8개(modes/validate.rs). */
  const SCHED_MAX = 8;
  const TRIGGERS_MAX = 8;
  /** 본체의 잘못된 예약 문구(modes/schedule.rs INVALID_KO)와 같은 글자 — 문구 표 dash.edit.sched_invalid. */
  const schedInvalid = () => t('sched_invalid');
  /** 본체 정규형: days=1,3,5;at=10:00;before=10 (요일 오름차순, 공백 없음, before 생략 = 0). 본체는 그 밖의 모양을 거부한다. */
  const SCHED_PARAM = /^days=([1-7](?:,[1-7])*);at=(\d\d):(\d\d)(?:;before=(0|[1-9]\d{0,2}))?$/;

  let ed = null;
  let finish = null;
  let rowSerial = 0;

  const pad2 = (n) => (n < 10 ? '0' : '') + n;

  /** 저장된 예약 param → 화면 한 줄의 값. 본체 문법과 다르면 null(그 트리거는 그대로 보존만 한다). */
  function parseSchedule(param) {
    if (typeof param !== 'string' || param.length > 64) return null;
    const m = SCHED_PARAM.exec(param);
    if (m === null) return null;
    const days = m[1].split(',').map(Number);
    const hh = Number(m[2]);
    const mm = Number(m[3]);
    const before = m[4] === undefined ? 0 : Number(m[4]);
    if (new Set(days).size !== days.length || hh > 23 || mm > 59 || before > 120) return null;
    return { days: days, hh: pad2(hh), mm: pad2(mm), before: String(before) };
  }

  function blankSchedule(src) {
    rowSerial += 1;
    const days = [false, false, false, false, false, false, false];
    if (src) src.days.forEach((d) => { days[d - 1] = true; });
    return { uid: rowSerial, days: days, hh: src ? src.hh : '09', mm: src ? src.mm : '00', before: src ? src.before : '10', els: null };
  }

  /** 화면 한 줄 → 정규형 param. 값이 올바르다고 확인한 뒤에만 부른다. */
  function scheduleParam(r) {
    const days = [];
    r.days.forEach((on, i) => { if (on) days.push(i + 1); });
    return 'days=' + days.join(',') + ';at=' + pad2(Number(r.hh)) + ':' + pad2(Number(r.mm)) + ';before=' + Number(r.before);
  }

  /** 한 줄을 본체와 같은 기준으로 본다. 문제가 있으면 그 이유(글자), 없으면 ''. */
  function scheduleProblem(r) {
    if (!r.days.some((on) => on)) return t('sched_no_day');
    if (!/^\d{1,2}$/.test(r.hh) || Number(r.hh) > 23 || !/^\d{1,2}$/.test(r.mm) || Number(r.mm) > 59) return t('sched_bad_time');
    if (!/^\d{1,3}$/.test(r.before) || Number(r.before) > 120) return t('sched_bad_lead');
    return '';
  }

  function say(text, kind) {
    const box = $('ed-msg');
    box.hidden = !text;
    box.textContent = text || '';
    box.className = 'note ' + (kind || 'warn');
  }

  function newState(preset, kind) {
    const builtin = I.kinds().find((k) => k.kind === kind);
    const procs = preset ? preset.triggers.filter((x) => x.type === 'process_started').map((x) => x.param) : [];
    // 이 화면이 다루지 않는 시작 조건(모르는 종류, 해석하지 못한 예약)은 kept 에 그대로 담아 저장할 때 돌려보낸다
    const sched = [];
    const kept = [];
    (preset ? preset.triggers : []).forEach((trg) => {
      if (trg.type === 'pressure' || trg.type === 'process_started') return;
      const s = trg.type === 'schedule' ? parseSchedule(trg.param) : null;
      if (s !== null) sched.push(blankSchedule(s));
      else kept.push(Object.assign({}, trg));
    });
    return {
      sched: sched,
      kept: kept,
      id: preset ? preset.id : null,
      kind: preset ? preset.kind : (kind || 'custom'),
      name: preset ? preset.name : (builtin ? builtin.name : ''),
      enabled: preset ? preset.enabled : true,
      pressure: preset ? preset.triggers.some((x) => x.type === 'pressure') : false,
      procs: procs.join(', '),
      autoApply: preset ? preset.auto_apply : false,
      countdown: preset ? preset.countdown_sec : 10,
      keepAwake: preset ? preset.keep_awake : false,
      pauseCloud: preset ? preset.pause_cloud : false,
      powerGuid: preset ? preset.power_plan_guid : null,
      preset: preset,
      rows: [],
      hidden: 0,
      protectedKeys: new Set(),
      protNames: null,
      protLoad: null,
      busy: false,
      loadMsg: '',
    };
  }

  function field(label, control, hint) {
    return h('div', { class: 'setting' }, h('label', { class: 'field', for: control.id, text: label }), control,
      hint ? h('p', { class: 'hint', text: hint }) : null);
  }

  function boolSelect(id, value, onChange) {
    const el = h('select', { id: id }, h('option', { value: '0', text: t('off') }), h('option', { value: '1', text: t('on') }));
    el.value = value ? '1' : '0';
    el.addEventListener('change', () => onChange(el.value === '1'));
    return el;
  }

  // ---------- 프로그램 고르기 ----------

  function lockUnchecked() {
    const lock = I.isPresentation();
    document.querySelectorAll('#ed-rows .cand-check').forEach((c) => { c.disabled = lock && !c.checked; });
    $('ed-add-name').disabled = lock;
    $('ed-add-btn').disabled = lock;
  }

  function section(title, hint, rows, el) {
    if (rows.length === 0) return null;
    return h('section', { class: 'cand-section' }, h('h4', { text: title }), hint ? h('p', { class: 'hint', text: hint }) : null,
      h('ul', { class: 'cand-list' }, rows.map(el)));
  }

  function renderRows() {
    const rows = ed.rows;
    const live = rows.filter((r) => r.running && r.skip === null && !r.manual);
    const starters = live.filter((r) => r.starter);
    const rest = live.filter((r) => !r.starter);
    const saved = rows.filter((r) => !r.running && !r.manual || (r.running && r.skip !== null && r.selected));
    const manual = rows.filter((r) => r.manual);
    const skipped = rows.filter((r) => r.skip !== null && !r.selected);
    const el = (r) => R.rowEl(r, lockUnchecked);
    PC.dom.fill(
      $('ed-rows'),
      section(t('sec_starters'), t('sec_starters_hint'), starters, el),
      section(tc('running_title'), t('sec_running_hint'), rest, el),
      section(t('sec_saved'), t('sec_saved_hint'), saved, el),
      section(t('sec_manual'), t('sec_manual_hint'), manual, el),
      section(tc('skipped_title'), tc('skipped_hint'), skipped, R.skippedEl),
      live.length + saved.length + manual.length === 0 && skipped.length === 0
        ? h('p', { class: 'muted', text: tc('none_found') }) : null
    );
    $('ed-hidden').textContent = ed.hidden > 0 ? tc('hidden', { n: ed.hidden }) : '';
    lockUnchecked();
  }

  async function loadCandidates() {
    $('ed-load').textContent = tc('reading');
    try {
      const r = await PC.bridge.call('modes.candidates', { limit: 50 }, LONG);
      const built = R.build(r.candidates, ed.preset, ed.id === null);
      ed.rows = R.merge(built.rows, ed.rows);
      ed.hidden = built.hiddenProtected;
      ed.protectedKeys = built.protectedKeys;
      $('ed-load').textContent = '';
    } catch (e) {
      $('ed-load').textContent = tc('read_failed', { why: I.errText(e) });
    }
    renderRows();
  }

  /** 내장 보호 이름 표 전체를 본체에서 받는다(dashboard.protected_names — 표의 원본은 core 상수 하나). 실패하면 null 로 남고,
      그때는 저장 때 본체가 거르는 것에 맡긴다. */
  async function loadProtectedNames() {
    const cur = ed;
    try {
      const r = await PC.bridge.call('dashboard.protected_names', null, LONG);
      const map = new Map();
      r.names.forEach((n) => map.set(R.key(n.name), n));
      if (ed === cur) cur.protNames = map;
    } catch (e) {
      if (ed === cur) cur.protNames = null;
    }
  }

  /** 직접 추가한 이름이 보호 대상이면 그 이유 문구, 아니면 null. 지금 실행 중인지와 상관없이 표 전체 + 사용자 보호 목록과 견준다. */
  async function protectionOf(raw) {
    const cur = ed;
    const k = R.key(raw);
    await cur.protLoad;
    const hit = cur.protNames ? cur.protNames.get(k) : null;
    if (hit) {
      if (hit.kind === 'builtin') return t('refuse_builtin', { name: raw, label: hit.label });
      return t(hit.kind === 'self' ? 'refuse_self' : 'refuse_system', { name: raw });
    }
    // 표에는 없지만 지금 후보 조회에서 보호로 판정된 프로그램(실행 중인 자식·부모, 마이크·카메라 사용 중 등)
    if (cur.protectedKeys.has(k)) {
      return t('refuse_running', { name: raw });
    }
    try {
      if (await PC.modesProtect.isUserListed(raw)) {
        return t('refuse_user', { name: raw, list: PC.t('dash.protect.title') });
      }
    } catch (e) {
      // 사용자 보호 목록을 읽지 못함 — 저장 때 본체가 다시 거른다
    }
    return null;
  }

  async function addByName() {
    if (ed === null) return;
    const cur = ed;
    const raw = $('ed-add-name').value.trim();
    say('');
    if (!EXE_SHAPE.test(raw)) {
      say(t('add_invalid'));
      return;
    }
    const k = R.key(raw);
    const refused = await protectionOf(raw);
    if (ed !== cur) return;
    if (refused !== null) {
      say(refused);
      return;
    }
    const known = ed.rows.find((r) => r.key === k);
    if (known && known.skip === null) {
      known.selected = true;
    } else if (!known) {
      const r = R.blankRow(raw);
      r.selected = true;
      r.manual = true;
      ed.rows.push(r);
    } else {
      say(raw + ' — ' + known.skip);
      return;
    }
    $('ed-add-name').value = '';
    renderRows();
  }

  // ---------- 예약 (F-15.1) ----------

  function procNames() {
    return ed.procs.split(',').map((s) => s.trim()).filter((s) => s);
  }

  /** 시작 조건 개수(본체 상한 TRIGGERS_MAX 와 견주는 값) — 압박 + 지정 프로그램 + 예약 + 이 화면이 모르는 것. */
  function triggerCount() {
    return (ed.pressure ? 1 : 0) + procNames().length + ed.sched.length + ed.kept.length;
  }

  /** 화면에 적힌 값을 줄 상태로 읽어 둔다(다시 그리기 전에 부른다 — 입력 중이던 글자를 잃지 않게). */
  function collectSchedules() {
    ed.sched.forEach((r) => {
      if (r.els === null) return;
      r.days = r.els.days.map((c) => !!c.checked);
      r.hh = String(r.els.hh.value);
      r.mm = String(r.els.mm.value);
      r.before = String(r.els.before.value);
    });
  }

  function showRowProblem(r, text) {
    const box = r.els.err;
    box.hidden = text === '';
    box.textContent = text === '' ? '' : schedInvalid() + ' — ' + text;
    [].concat(r.els.days, [r.els.hh, r.els.mm, r.els.before]).forEach((c) => {
      if (text === '') c.removeAttribute('aria-invalid');
      else c.setAttribute('aria-invalid', 'true');
    });
  }

  /** 모든 줄을 본체 기준으로 검사하고 줄 옆에 이유를 보인다. 문제가 있는 첫 줄(없으면 null)을 돌려준다. */
  function scheduleProblems() {
    collectSchedules();
    const seen = new Map();
    let first = null;
    ed.sched.forEach((r, i) => {
      let why = scheduleProblem(r);
      if (why === '') {
        const key = scheduleParam(r);
        if (seen.has(key)) why = t('sched_duplicate', { n: seen.get(key) });
        else seen.set(key, i + 1);
      }
      showRowProblem(r, why);
      if (why !== '' && first === null) first = r;
    });
    return first;
  }

  function schedNote() {
    const add = $('ed-sched-add');
    const note = $('ed-sched-note');
    if (!add || !note) return;
    const full = ed.sched.length >= SCHED_MAX;
    const total = !full && triggerCount() >= TRIGGERS_MAX;
    add.disabled = full || total;
    note.textContent = full ? t('sched_full', { max: SCHED_MAX }) : total ? t('sched_total_full', { max: TRIGGERS_MAX }) : '';
  }

  function schedRowEl(r, index) {
    const n = index + 1;
    const dayBoxes = WEEKDAYS.map((w, d) => h('input', { type: 'checkbox', checked: r.days[d], class: 'sched-day-box', 'aria-describedby': 'ed-sch-' + r.uid + '-err' }));
    const num = (cls, label, max, value) => h('input', {
      type: 'number', class: 'sched-num ' + cls, min: '0', max: String(max), step: '1', inputmode: 'numeric', autocomplete: 'off',
      value: value, 'aria-label': label, 'aria-describedby': 'ed-sch-' + r.uid + '-err',
    });
    const hh = num('sched-hh', t('sched_hour_label', { n: n }), 23, r.hh);
    const mm = num('sched-mm', t('sched_min_label', { n: n }), 59, r.mm);
    const before = num('sched-before', t('sched_lead_label', { n: n }), 120, r.before);
    const err = h('p', { class: 'status failed sched-err', id: 'ed-sch-' + r.uid + '-err', role: 'alert', hidden: true });
    r.els = { days: dayBoxes, hh: hh, mm: mm, before: before, err: err };
    return h('li', { class: 'sched-row', data: { uid: r.uid } },
      h('div', { class: 'sched-days', role: 'group', 'aria-label': t('sched_days_label', { n: n }) },
        WEEKDAYS.map((w, d) => h('label', { class: 'sched-day' }, dayBoxes[d], h('span', { text: t('wd' + w) })))),
      h('div', { class: 'sched-time', role: 'group', 'aria-label': t('sched_time_label', { n: n }) },
        hh, h('span', { text: t('sched_hour_unit') }), mm, h('span', { text: t('sched_min_unit') })),
      h('label', { class: 'sched-lead' }, before, h('span', { text: t('sched_lead_text') })),
      h('button', { type: 'button', class: 'sched-del', text: t('sched_delete'), 'aria-label': t('sched_delete_label', { n: n }), on: { click: () => removeSchedule(r) } }),
      err);
  }

  function renderSchedules() {
    const list = $('ed-sched-list');
    if (!list) return;
    PC.dom.fill(list, ed.sched.length === 0 ? h('li', { class: 'hint', text: t('sched_none') }) : ed.sched.map(schedRowEl));
    schedNote();
  }

  /** 이 화면이 해석하지 못해 그대로 두는 시작 조건을 읽기 전용으로 알린다(지우거나 고치는 단추는 없다 — 저장 때 그대로 돌려보낸다). */
  function renderKept() {
    const box = $('ed-sched-kept');
    if (!box) return;
    const bad = ed.kept.filter((x) => x.type === 'schedule').length;
    const other = ed.kept.length - bad;
    PC.dom.fill(box,
      bad > 0 ? h('div', { class: 'note warn sched-kept' },
        h('p', { text: t('kept_bad', { n: bad }) }),
        h('p', { class: 'hint', text: t('kept_bad_hint') })) : null,
      other > 0 ? h('p', { class: 'hint', text: t('kept_other', { n: other }) }) : null);
    box.hidden = bad + other === 0;
  }

  function addSchedule() {
    if (ed === null || ed.sched.length >= SCHED_MAX || triggerCount() >= TRIGGERS_MAX) return;
    collectSchedules();
    const r = blankSchedule(null);
    ed.sched.push(r);
    renderSchedules();
    r.els.days[0].focus();
  }

  function removeSchedule(r) {
    collectSchedules();
    const at = ed.sched.indexOf(r);
    if (at < 0) return;
    ed.sched.splice(at, 1);
    renderSchedules();
    const next = ed.sched[Math.min(at, ed.sched.length - 1)];
    if (next) next.els.days[0].focus();
    else $('ed-sched-add').focus();
  }

  function scheduleGroup() {
    const add = h('button', { type: 'button', id: 'ed-sched-add', text: t('sched_add'), on: { click: addSchedule } });
    return h('div', { class: 'setting sched-group', role: 'group', 'aria-labelledby': 'ed-sched-title' },
      h('h3', { class: 'field sched-title', id: 'ed-sched-title', text: t('sched_title') }),
      h('p', { class: 'hint', text: t('sched_hint') }),
      h('ul', { id: 'ed-sched-list', class: 'sched-list' }),
      h('div', { id: 'ed-sched-kept', hidden: true }),
      h('div', { class: 'row' }, add, h('span', { id: 'ed-sched-note', class: 'hint', 'aria-live': 'polite' })));
  }

  // ---------- 저장 ----------

  function buildPreset() {
    const triggers = [];
    if (ed.pressure) triggers.push({ type: 'pressure' });
    procNames().forEach((p) => triggers.push({ type: 'process_started', param: p }));
    // 예약: 본체 정규형으로 보낸다(저장 전에 scheduleProblems 가 통과한 줄만). 모르는 트리거는 원래 순서 그대로 맨 뒤에.
    ed.sched.forEach((r) => triggers.push({ type: 'schedule', param: scheduleParam(r) }));
    ed.kept.forEach((x) => triggers.push(Object.assign({}, x)));
    const picked = ed.rows.filter((r) => r.selected);
    picked.sort((a, b) => (a.saved ? a.saved.seq : 1e9) - (b.saved ? b.saved.seq : 1e9));
    const items = picked.map((r) => {
      const s = r.saved;
      const shown = PC.names.readableName(r.exe);
      const item = {
        item_type: r.action, exe_name: r.exe, restore_policy: r.action === 'close_app' ? r.restore : (s ? s.restore_policy : 'relaunch'),
        close_timeout_ms: s ? s.close_timeout_ms : 8000, enabled: s ? s.enabled : true,
      };
      if (s && s.display_name) item.display_name = s.display_name;
      else if (shown !== r.exe) item.display_name = shown;
      if (s && s.exe_path) item.exe_path = s.exe_path;
      if (s && s.custom_args) item.custom_args = s.custom_args;
      return item;
    });
    const preset = {
      name: ed.name, kind: ed.kind, enabled: ed.enabled, triggers: triggers, auto_apply: ed.autoApply,
      countdown_sec: ed.countdown, keep_awake: ed.keepAwake, pause_cloud: ed.pauseCloud, items: items,
    };
    if (ed.id !== null) preset.id = ed.id;
    if (ed.powerGuid) preset.power_plan_guid = ed.powerGuid;
    return preset;
  }

  /** 거부 문구에 이름이 나온 행은 목록에서 뺀다(보호 항목이 남아 다시 저장이 막히지 않게). */
  function dropRefused(message) {
    const low = message.toLowerCase();
    const dropped = ed.rows.filter((r) => r.selected && low.includes(r.key));
    dropped.forEach((r) => {
      r.selected = false;
      if (r.manual) ed.rows.splice(ed.rows.indexOf(r), 1);
    });
    if (dropped.length > 0) renderRows();
    return dropped.length;
  }

  async function save() {
    if (ed.busy) return;
    say('');
    ed.name = $('ed-name').value;
    ed.procs = $('ed-procs').value;
    if (ed.name.trim() === '') {
      say(t('name_required'));
      $('ed-name').focus();
      return;
    }
    // 예약은 본체가 거부할 모양을 미리 막는다(본체는 그래도 다시 검사한다 — 거부하면 그 문구를 그대로 보인다)
    const badRow = scheduleProblems();
    if (badRow !== null) {
      say(t('save_sched_failed', { why: schedInvalid() }));
      badRow.els.days[0].focus();
      return;
    }
    if (triggerCount() > TRIGGERS_MAX) {
      say(t('save_triggers_failed', { max: TRIGGERS_MAX }));
      $('ed-procs').focus();
      return;
    }
    ed.busy = true;
    $('ed-save').disabled = true;
    $('ed-status').textContent = PC.t('dash.common.saving');
    try {
      await PC.bridge.call('modes.save', { preset: buildPreset() }, LONG);
      ed.busy = false;
      const name = ed.name;
      leave(t('saved_notice', { name: name }));
      return;
    } catch (e) {
      if (ed === null) return;
      const msg = I.errText(e);
      const n = dropRefused(msg);
      say(t('save_failed', { why: msg }) + ' ' + t(n > 0 ? 'save_failed_dropped' : 'save_failed_nothing'));
    }
    ed.busy = false;
    $('ed-save').disabled = false;
    $('ed-status').textContent = '';
  }

  // ---------- 화면 ----------

  /** 전원 계획 칸 (F-02.8): 이 PC 에 계획이 2개 이상일 때만 선택칸, 아니면 본체의 안내 문구(modes.power_plans). */
  async function loadPowerPlans() {
    const box = $('ed-power-box');
    if (!box) return;
    let r = null;
    try {
      r = await PC.bridge.call('modes.power_plans', null, LONG);
    } catch (e) {
      r = null;
    }
    if (ed === null || !$('ed-power-box')) return;
    const kept = ed.powerGuid
      ? h('p', { class: 'hint', text: t('power_kept') })
      : null;
    if (r === null) {
      PC.dom.fill(box, h('p', { class: 'field', text: t('power_label') }),
        h('p', { class: 'hint', text: t('power_unreadable') }), kept);
      return;
    }
    if (!r.selectable) {
      PC.dom.fill(box, h('p', { class: 'field', text: t('power_label') }), h('p', { class: 'hint', id: 'ed-power-hint', text: PC.t.pick(r, 'message') }), kept);
      return;
    }
    const sel = h('select', { id: 'ed-power' }, h('option', { value: '', text: t('power_unchanged') }),
      r.plans.map((p) => h('option', { value: p.guid, text: (p.name || p.guid) + (p.active ? ' ' + t('power_active') : '') })));
    const known = r.plans.some((p) => p.guid === ed.powerGuid);
    if (ed.powerGuid && !known) {
      sel.appendChild(h('option', { value: ed.powerGuid, text: t('power_missing', { guid: ed.powerGuid }) }));
    }
    sel.value = ed.powerGuid || '';
    sel.addEventListener('change', () => { ed.powerGuid = sel.value || null; });
    PC.dom.fill(box, h('label', { class: 'field', for: 'ed-power', text: t('power_label') }), sel,
      h('p', { class: 'hint', text: t('power_hint') }));
  }

  function settingsCard() {
    const enabled = h('select', { id: 'ed-enabled' }, h('option', { value: '1', text: t('enabled_on') }), h('option', { value: '0', text: t('enabled_off') }));
    enabled.value = ed.enabled ? '1' : '0';
    enabled.addEventListener('change', () => { ed.enabled = enabled.value === '1'; });
    return h('article', { class: 'card', 'aria-labelledby': 'h-ed-set' }, h('h2', { id: 'h-ed-set', text: t('set_title') }),
      h('div', { class: 'setting', id: 'ed-power-box' }, h('p', { class: 'field', text: t('power_label') }),
        h('p', { class: 'hint', text: t('power_loading') })),
      field(t('awake_label'), boolSelect('ed-awake', ed.keepAwake, (v) => { ed.keepAwake = v; }), t('awake_hint')),
      field(t('cloud_label'), boolSelect('ed-cloud', ed.pauseCloud, (v) => { ed.pauseCloud = v; }), t('cloud_hint')),
      field(t('mode_label'), enabled, t('mode_hint')));
  }

  function triggerCard() {
    const pressure = h('input', { type: 'checkbox', id: 'ed-pressure', checked: ed.pressure });
    pressure.addEventListener('change', () => { ed.pressure = pressure.checked; schedNote(); });
    const procs = h('input', { type: 'text', id: 'ed-procs', value: ed.procs, placeholder: 'Zoom.exe', autocomplete: 'off', size: 40 });
    procs.addEventListener('input', () => { ed.procs = procs.value; schedNote(); });
    const auto = boolSelect('ed-auto', ed.autoApply, (v) => { ed.autoApply = v; });
    return h('article', { class: 'card', 'aria-labelledby': 'h-ed-trg' }, h('h2', { id: 'h-ed-trg', text: t('trg_title') }),
      h('p', { class: 'hint', text: t('trg_hint') }),
      h('div', { class: 'setting' }, h('label', { class: 'check', for: 'ed-pressure' }, pressure, h('span', { text: t('trg_pressure') }))),
      field(t('trg_procs_label'), procs, t('trg_procs_hint')),
      scheduleGroup(),
      field(t('auto_label'), auto, t('auto_hint', { sec: ed.countdown })));
  }

  function programCard() {
    const addName = h('input', { type: 'text', id: 'ed-add-name', placeholder: 'notepad.exe', autocomplete: 'off', size: 28 });
    const addBtn = h('button', { type: 'button', id: 'ed-add-btn', text: t('add_btn'), on: { click: addByName } });
    addName.addEventListener('keydown', (ev) => { if (ev.key === 'Enter') addByName(); });
    return h('article', { class: 'card', 'aria-labelledby': 'h-ed-prog' }, h('h2', { id: 'h-ed-prog', text: t('prog_title') }),
      h('p', { class: 'hint', text: t('prog_hint_nocheck') }),
      h('p', { class: 'hint', text: t('prog_hint_unsaved', { warn: I.warnUnsaved() }) }),
      h('p', { class: 'hint', text: t('prog_hint_restore', { note: I.noteRestore() }) }),
      h('p', { class: 'hint', text: t('prog_hint_browser', { warn: I.warnBrowser() }) }),
      h('p', { id: 'ed-load', class: 'muted', 'aria-live': 'polite', text: tc('reading') }),
      h('div', { id: 'ed-rows' }),
      h('p', { id: 'ed-hidden', class: 'hint' }),
      h('div', { class: 'setting' }, h('label', { class: 'field', for: 'ed-add-name', text: t('add_label') }),
        h('p', { class: 'row' }, addName, addBtn),
        h('p', { class: 'hint', text: t('add_hint') })),
      h('p', {}, h('button', { type: 'button', id: 'ed-reload', text: tc('reload'), on: { click: loadCandidates } })));
  }

  /** 편집 화면의 DOM 을 지금 상태(ed)로 만든다. 처음 열 때와 언어가 바뀌었을 때 같은 길 — 값은 모두 ed 에서 온다. */
  function buildView() {
    const first = ed.id === null;
    const name = h('input', { type: 'text', id: 'ed-name', value: ed.name, maxlength: 40, autocomplete: 'off', size: 30 });
    PC.dom.fill(
      $('modes-edit-view'),
      h('div', { class: 'row-between' },
        h('h2', { class: 'edit-title', id: 'ed-title', tabindex: '-1', text: first ? t('title_new') : t('title_edit', { name: ed.name }) }),
        h('button', { type: 'button', id: 'ed-cancel-top', text: t('back'), on: { click: () => leave(null) } })),
      h('div', { id: 'ed-msg', class: 'note warn', role: 'alert', hidden: true }),
      I.isPresentation() ? h('p', { class: 'note warn', text: PC.t('dash.modes.presentation_pick') }) : null,
      h('article', { class: 'card', 'aria-labelledby': 'h-ed-name' }, h('h2', { id: 'h-ed-name', text: t('name_title') }),
        field(t('name_label'), name, first && ed.kind !== 'custom' ? t('name_builtin_hint', { name: ed.name }) : null)),
      programCard(), settingsCard(), triggerCard(),
      h('div', { class: 'row' },
        h('button', { type: 'button', id: 'ed-save', class: 'primary', text: PC.t('dash.common.save'), on: { click: save } }),
        h('button', { type: 'button', id: 'ed-cancel', text: PC.t('dash.common.cancel'), on: { click: () => leave(null) } }),
        h('span', { id: 'ed-status', class: 'status', 'aria-live': 'polite' }))
    );
    renderSchedules();
    renderKept();
    loadPowerPlans();
  }

  /** 편집 화면을 연다. preset = 고칠 모드(없으면 새 모드), kind = 새 내장 모드(class|record|dev). done(message) = 저장 뒤. */
  async function open(preset, kind, done) {
    ed = newState(preset, kind);
    ed.protLoad = loadProtectedNames();
    finish = done;
    buildView();
    $('modes-list-view').hidden = true;
    $('modes-edit-view').hidden = false;
    $('ed-title').focus();
    await loadCandidates();
  }

  /** 언어가 바뀌었을 때: 입력 중이던 값을 상태로 읽어 둔 뒤 같은 상태로 다시 만든다(행·예약·고른 값은 ed 에 있다). 후보는 다시 읽지 않는다. */
  function rebuild() {
    if (ed === null || !$('ed-name')) return;
    ed.name = $('ed-name').value;
    ed.procs = $('ed-procs').value;
    collectSchedules();
    R.refreshTexts(ed.rows);
    buildView();
    $('ed-load').textContent = '';
    renderRows();
  }

  /** 편집 화면을 닫고 목록으로 돌아간다. message = 목록 위에 보일 안내(저장했을 때), 없으면 null. */
  function leave(message) {
    ed = null;
    PC.dom.fill($('modes-edit-view'));
    $('modes-edit-view').hidden = true;
    $('modes-list-view').hidden = false;
    if (finish) finish(message);
  }

  PC.t.onChange(rebuild);

  global.PC.modesEdit = { open: open, close: () => leave(null), isOpen: () => ed !== null };
})(window);
