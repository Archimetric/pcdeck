'use strict';
/* "작업 모드" 탭 편집 화면(R7 S3 예약)의 브리지 없는 자기 시험 — `python -I -X utf8 tests/r2/ac_modes_dash.py --self-test` 가 부른다.
   앱을 띄우지 않는다(node 만, 외부 패키지 없음). 진짜 대시보드 파일(ui/dashboard/modes*.js, index.html)을 작은 DOM 흉내
   (tests/r3/dash_dom_shim.js) 위에서 돌리고, 본체 명령은 가짜 브리지가 답한다.

   가짜 응답 모양: tests/r3/payload_shapes.json 에는 modes.* 칸이 아직 없다(그 파일은 Rust 시험이 만든다 — 이 작업 범위 밖).
   그래서 이 파일이 crates/pcdeck-core/src/ipc/modes.rs 의 `preset_value`·`ModePayload::to_value`·`power_plans_value` 를 읽어
   손으로 옮긴 모양 표(MODES_SHAPES)를 두고, 가짜 응답을 매번 그 표와 대조한다. 표를 Rust 시험이 만드는 파일로 옮기는 일은 CTO 몫.
   가짜 본체의 modes.save 는 본체 규칙(modes/validate.rs 의 트리거 부분 + modes/schedule.rs 의 param 문법)을 화면 코드와 따로
   다시 옮겨 적은 것이다(같은 구현을 공유하면 같은 실수를 같이 하므로).

   인자: <저장소 경로> [modes-edit.js 대신 쓸 파일 — 음성 대조군용] */
const fs = require('fs');
const path = require('path');
const vm = require('vm');
const { Document, El, buildFromHtml, loadShapes, mismatches, shapeRecorder } = require('../r3/dash_dom_shim.js');
const { tableReply, scan } = require('../r13/dash_i18n_shim.js');

const repo = process.argv[2];
const editOverride = process.argv[3] || null;
const ui = path.join(repo, 'ui', 'dashboard');
const realRepo = path.resolve(__dirname, '..', '..');
let passed = 0;
let failed = 0;

// 흉내에 없는 표준 DOM 하나(removeAttribute) — 이 시험 안에서만 더한다
if (!El.prototype.removeAttribute) {
  El.prototype.removeAttribute = function (k) { delete this.attrs[k]; };
}
// (modes.js 의 목록 줄이 쓰는) lastChild
if (!Object.getOwnPropertyDescriptor(El.prototype, 'lastChild')) {
  Object.defineProperty(El.prototype, 'lastChild', { get() { return this.childNodes[this.childNodes.length - 1] || null; } });
}

function check(name, ok, detail) {
  if (ok) {
    passed += 1;
    console.log('PASS ' + name);
  } else {
    failed += 1;
    console.log('FAIL ' + name + (detail !== undefined ? ' :: ' + String(typeof detail === 'string' ? detail : JSON.stringify(detail)).slice(0, 500) : ''));
  }
}

const read = (f) => fs.readFileSync(path.join(ui, f), 'utf8');
const settle = async () => { for (let i = 0; i < 24; i += 1) await new Promise((r) => setImmediate(r)); };
const same = (a, b) => JSON.stringify(a) === JSON.stringify(b);

const SCHED_INVALID = '예약 시각을 다시 확인해 주세요';
const DAYS = ['월', '화', '수', '목', '금', '토', '일'];
const err = (code, msg) => ({ code: code, message: msg, message_ko: msg });

// ---------------------------------------------------------------------------------------------------------------------
// 본체 응답 모양 (crates/pcdeck-core/src/ipc/modes.rs 에서 옮김). null = 종류를 따지지 않음(값이 없을 수 있는 칸).
// ---------------------------------------------------------------------------------------------------------------------
const PRESET_SHAPE = {
  id: 'number', name: 'string', kind: 'string', enabled: 'bool', triggers: [{ type: 'string', param: null }], auto_apply: 'bool',
  countdown_sec: 'number', power_plan_guid: null, keep_awake: 'bool', pause_cloud: 'bool', created_at_ms: 'number', updated_at_ms: 'number',
  items: [{ id: 'number', seq: 'number', item_type: 'string', exe_name: 'string', display_name: null, exe_path: null, custom_args: null,
    restore_policy: 'string', close_timeout_ms: 'number', enabled: 'bool' }],
};
const MODES_SHAPES = {
  'modes.list': [{ presets: [PRESET_SHAPE] }],
  'modes.save': [{ id: 'number' }],
  'modes.delete': [{ id: 'number', existed: 'bool' }],
  'modes.runs': [{ runs: [], recovery: [], busy_run: null }],
  'modes.candidates': [{ candidates: [{ exe_name: 'string', process_count: 'number', commit_bytes: 'number', protected: null, checked: 'bool', warning_ko: 'string' }] }],
  'modes.power_plans': [{ plans: [{ guid: 'string', name: null, active: 'bool' }], selectable: 'bool', message_ko: 'string' }],
  'dashboard.protected_names': [{ names: [{ name: 'string', kind: 'string', label: 'string' }] }],
};
// 이 두 명령의 본체 응답은 칸이 많아(진단 보고·설정 항목) 이 화면이 읽는 칸만 흉내 낸다 — 모양 대조에서 뺀다(보고에 적음).
const NOT_SHAPE_CHECKED = ['diagnostics.capabilities', 'config.get', 'modes.preview'];
const SHAPES = Object.assign({}, loadShapes(repo), MODES_SHAPES);
const shapes = shapeRecorder(SHAPES);

// ---------------------------------------------------------------------------------------------------------------------
// 가짜 본체: modes.save 의 트리거 검사 = 본체 규칙을 화면 코드와 따로 옮김.
// ---------------------------------------------------------------------------------------------------------------------
function coreParseSchedule(param) {
  if (typeof param !== 'string' || param === '' || Buffer.byteLength(param) > 64) return null;
  if (!/^[0-9dayst=,;:befor]*$/.test(param)) return null;
  const parts = param.split(';');
  if (parts.length < 2 || parts.length > 3) return null;
  if (!parts[0].startsWith('days=') || !parts[1].startsWith('at=')) return null;
  if (parts.length === 3 && !parts[2].startsWith('before=')) return null;
  const days = parts[0].slice(5).split(',');
  if (days.some((d) => !/^[1-7]$/.test(d)) || new Set(days).size !== days.length) return null;
  const at = parts[1].slice(3);
  if (!/^\d\d:\d\d$/.test(at) || Number(at.slice(0, 2)) > 23 || Number(at.slice(3)) > 59) return null;
  let before = 0;
  if (parts.length === 3) {
    const b = parts[2].slice(7);
    if (!/^\d+$/.test(b) || b.length > 3 || (b.length > 1 && b[0] === '0')) return null;
    before = Number(b);
    if (before > 120) return null;
  }
  const nd = days.map(Number).sort((a, b) => a - b);
  return { norm: 'days=' + nd.join(',') + ';at=' + at + ';before=' + before };
}

/** 본체의 PresetInput 검사(트리거 + 이름 + 자동 적용 조건만) 와 저장 때 정규화. 잘못이면 {code, message_ko} 를 던진다. */
function coreSave(core, preset) {
  const bad = (m) => { throw err('INVALID_REQUEST', m); };
  Object.keys(preset).forEach((k) => {
    if (['id', 'name', 'kind', 'enabled', 'triggers', 'auto_apply', 'countdown_sec', 'power_plan_guid', 'keep_awake', 'pause_cloud', 'items'].indexOf(k) < 0) bad(k + ' 는 알 수 없는 키입니다');
  });
  const trig = preset.triggers === undefined ? [] : preset.triggers;
  if (!Array.isArray(trig)) bad('triggers 는 배열이어야 합니다');
  trig.forEach((t) => {
    Object.keys(t).forEach((k) => { if (k !== 'type' && k !== 'param') bad(k + ' 는 알 수 없는 키입니다'); });
    if (t.param !== undefined && t.param !== null && typeof t.param !== 'string') bad('param 는 문자열이어야 합니다');
    if (['pressure', 'process_started', 'schedule'].indexOf(t.type) < 0 && !core.permissiveUnknown) bad('트리거 type 은 pressure, process_started, schedule 중 하나입니다');
  });
  if (preset.name.trim() === '' || preset.name !== preset.name.trim()) bad('모드 이름은 앞뒤 공백 없이 1~40자여야 합니다');
  if (trig.length > 8) bad('트리거는 8개까지입니다');
  const seen = new Set();
  const stored = trig.map((t) => {
    if (t.type === 'schedule') {
      const s = coreParseSchedule(t.param);
      // 앞으로의 호환을 흉내 내는 "느슨한 가짜"(보존 시험 전용): 해석하지 못하는 예약도 그대로 담는다. 실제 본체는 거부한다(7번 시험).
      if (s === null && core.permissiveUnknown) return { type: 'schedule', param: t.param };
      if (s === null || seen.has(s.norm) || seen.size >= 8) bad(SCHED_INVALID);
      seen.add(s.norm);
      return { type: 'schedule', param: s.norm };
    }
    if (t.type === 'pressure' && t.param !== undefined && t.param !== null) bad('메모리 압박 트리거에는 값이 없습니다');
    if (t.type === 'process_started' && !/^[^\\/:*?"<>|\s][^\\/:*?"<>|]*\.exe$/i.test(t.param || '')) bad('프로그램 시작 트리거에는 실행 파일 이름(예: Zoom.exe)이 필요합니다');
    return { type: t.type, param: t.param === undefined ? null : t.param };
  });
  if (preset.auto_apply && trig.length === 0) bad('자동 적용은 트리거가 있을 때만 켤 수 있습니다');
  const id = preset.id === undefined ? core.nextId++ : preset.id;
  const row = {
    id: id, name: preset.name, kind: preset.kind, enabled: preset.enabled, triggers: stored, auto_apply: !!preset.auto_apply,
    countdown_sec: preset.countdown_sec, power_plan_guid: preset.power_plan_guid === undefined ? null : preset.power_plan_guid,
    keep_awake: !!preset.keep_awake, pause_cloud: !!preset.pause_cloud, created_at_ms: 1800000000000, updated_at_ms: 1800000000000,
    items: (preset.items || []).map((i, n) => ({
      id: 100 + n, seq: n, item_type: i.item_type, exe_name: i.exe_name, display_name: i.display_name === undefined ? null : i.display_name,
      exe_path: null, custom_args: null, restore_policy: i.restore_policy, close_timeout_ms: i.close_timeout_ms, enabled: i.enabled,
    })),
  };
  const at = core.presets.findIndex((p) => p.id === id);
  if (at >= 0) core.presets[at] = row; else core.presets.push(row);
  return { id: id };
}

function presetOf(patch) {
  return Object.assign({
    id: 1, name: '수업 준비', kind: 'custom', enabled: true, triggers: [], auto_apply: false, countdown_sec: 10, power_plan_guid: null,
    keep_awake: false, pause_cloud: false, created_at_ms: 1800000000000, updated_at_ms: 1800000000000, items: [],
  }, patch || {});
}

function newCore(o) {
  return Object.assign({ presets: [], nextId: 1, permissiveUnknown: false, saveError: null }, o || {});
}

/** 새 세계: 문서(index.html 모양) + 진짜 JS + 가짜 브리지. */
function makeWorld(core) {
  const world = { lang: 'ko' };
  const doc = new Document();
  buildFromHtml(doc, read('index.html'));
  const sandbox = { document: doc, console: console, setTimeout: () => 0, clearTimeout: () => {}, setInterval: () => 0, clearInterval: () => {} };
  sandbox.window = sandbox;
  vm.createContext(sandbox);
  const run = (f) => {
    const src = f === 'modes-edit.js' && editOverride ? fs.readFileSync(editOverride, 'utf8') : read(f);
    new vm.Script(src, { filename: f }).runInContext(sandbox);
  };
  const html = read('index.html');
  const scripts = [];
  const re = /<script src="([^"]+)"/g;
  let m;
  while ((m = re.exec(html)) !== null) scripts.push(m[1]);
  const calls = [];
  const handlers = {
    'modes.list': () => ({ presets: JSON.parse(JSON.stringify(core.presets)) }),
    'modes.runs': () => ({ runs: core.runs || [], recovery: core.recovery || [], busy_run: null }),
    'modes.preview': () => core.preview,
    'modes.candidates': () => ({ candidates: [{ exe_name: 'notepad.exe', process_count: 1, commit_bytes: 1048576, protected: null, checked: false, warning_ko: '닫으면 저장하지 않은 작업이 사라질 수 있습니다' }] }),
    'modes.power_plans': () => ({ plans: [{ guid: '381b4222-f694-41f0-9685-ff5bb260df2e', name: '균형', active: true }], selectable: false, message_ko: '이 PC 에는 전원 계획이 1개뿐입니다' }),
    'modes.save': (a) => { if (core.saveError) throw core.saveError; return coreSave(core, a.preset); },
    'modes.delete': (a) => { core.presets = core.presets.filter((p) => p.id !== a.id); return { id: a.id, existed: true }; },
    'dashboard.protected_names': () => ({ names: [{ name: 'pcdeck.exe', kind: 'self', label: '' }] }),
    'diagnostics.capabilities': () => ({ runtime: { safe_mode_this_run: false, safe_mode: null, collector: null, presentation_active: false } }),
    'config.get': () => ({ entries: [{ key: 'protected_extra_json', value: '[]', is_default: true, consumer: 'modes', state: 'default', applied_at_ms: null, applied_by: null }] }),
  };
  sandbox.PC = sandbox.PC || {};
  sandbox.PC.bridge = {
    connected: true, on: () => {},
    call: (cmd, args) => {
      // 문구 표(R13) — 본체 소스의 진짜 표를 준다. 화면이 보낸 명령 목록(calls)에는 넣지 않는다
      if (cmd === 'i18n.table') return Promise.resolve(tableReply(realRepo, world.lang));
      calls.push({ cmd: cmd, args: args === undefined || args === null ? args : JSON.parse(JSON.stringify(args)) });
      return new Promise((resolve, reject) => {
        const fn = handlers[cmd];
        if (!fn) { reject(err('INTERNAL', '가짜 브리지에 ' + cmd + ' 가 없습니다')); return; }
        let v;
        try { v = fn(args); } catch (e) { reject(e); return; }
        if (NOT_SHAPE_CHECKED.indexOf(cmd) < 0) shapes.check(cmd, v);
        resolve(v);
      });
    },
  };
  scripts.filter((f) => /^(format|names|dom|winset-text|i18n-dom|modes)/.test(f)).forEach(run);
  const w = { doc: doc, PC: sandbox.PC, calls: calls, core: core, done: [] };
  world.lang = 'ko';
  w.setLang = async (lang) => { world.lang = lang; await sandbox.PC.t.load(); await settle(); };
  w.$ = (id) => doc.getElementById(id);
  w.text = (id) => (w.$(id) ? w.$(id).textContent : null);
  w.saves = () => calls.filter((c) => c.cmd === 'modes.save');
  w.lastSave = () => w.saves().pop();
  w.click = async (id) => { const e = w.$(id); if (e) e.click(); await settle(); return !!e; };
  w.openNew = async () => { await w.PC.t.ready(); w.PC.modesEdit.open(null, 'custom', (m) => w.done.push(m)); await settle(); };
  w.openExisting = async (id) => {
    await w.PC.t.ready();
    w.PC.modes.start();
    await w.PC.modes.refresh(true);
    await settle();
    const li = doc.querySelectorAll('.mode-row').filter((r) => String(r.dataset.preset) === String(id))[0];
    const btn = li ? li.querySelectorAll('.edit-btn')[0] : null;
    if (btn) btn.click();
    await settle();
    return !!btn;
  };
  w.rows = () => doc.querySelectorAll('.sched-row');
  w.boxes = (row) => row.querySelectorAll('.sched-day-box');
  w.setRow = (i, v) => {
    const row = w.rows()[i];
    if (v.days) w.boxes(row).forEach((c, k) => { c.checked = v.days.indexOf(k + 1) >= 0; });
    if (v.hh !== undefined) row.querySelectorAll('.sched-hh')[0].value = v.hh;
    if (v.mm !== undefined) row.querySelectorAll('.sched-mm')[0].value = v.mm;
    if (v.before !== undefined) row.querySelectorAll('.sched-before')[0].value = v.before;
  };
  w.addRows = async (n) => { for (let i = 0; i < n; i += 1) await w.click('ed-sched-add'); };
  /** 이름을 채우고 [저장] 을 누른다. */
  w.save = async (name) => { w.$('ed-name').value = name || 'm1'; await w.click('ed-save'); };
  w.err = (i) => { const e = w.rows()[i].querySelectorAll('.sched-err')[0]; return e.hidden ? '' : e.textContent; };
  w.params = () => (w.lastSave() ? w.lastSave().args.preset.triggers.filter((t) => t.type === 'schedule').map((t) => t.param) : null);
  w.inEdit = () => !w.$('modes-edit-view').hidden;
  return w;
}

function walk(el, fn) { el.children.forEach((c) => { fn(c); walk(c, fn); }); }

async function main() {
  // =============== 1. 정적: 화면 파일 규칙 ===============
  {
    const edit = editOverride ? fs.readFileSync(editOverride, 'utf8') : read('modes-edit.js');
    const css = read('style.css');
    const assets = fs.readFileSync(path.join(realRepo, 'crates', 'pcdeck', 'src', 'dashboard', 'assets.rs'), 'utf8');
    const arr = /const BANNED: \[&str; \d+\] = \[([\s\S]*?)\];/.exec(assets);
    const banned = arr ? Array.from(arr[1].matchAll(/"((?:[^"\\]|\\.)*)"/g)).map((x) => x[1].replace(/\\"/g, '"')) : [];
    check('(전제) assets.rs 의 금지 표현 목록을 읽음', banned.length >= 15 && banned.indexOf('fetch(') >= 0 && banned.indexOf('https://') >= 0, banned);
    const hits = (body) => banned.filter((b) => body.indexOf(b) >= 0);
    check('modes-edit.js 에 금지 표현(fetch(·https://·innerHTML·url( 등) 없음', hits(edit).length === 0, hits(edit));
    check('style.css 에 금지 표현 없음', hits(css).length === 0, hits(css));
    check('인라인 스타일·스크립트 없음(modes-edit.js 에 .style·cssText·setAttribute(\'style\' 없음)', !/\.style\b|cssText|setAttribute\(\s*'style'/.test(edit));
    check('이모지 없음(modes-edit.js·style.css)', !/[\u{1F000}-\u{1FFFF}\u{2600}-\u{27BF}\u{2B00}-\u{2BFF}\uFE0F]/u.test(edit + css));
    check('예약 줄 CSS: 누르는 칸 높이 32px 이상(.sched-day·.sched-time·.sched-lead)', /\.sched-day \{[^}]*min-height: 32px/.test(css) && /\.sched-time, \.sched-lead \{[^}]*min-height: 32px/.test(css));
    check('예약 줄 CSS: 숫자 칸에 입력 칸 모양(번호 입력 선택자)', /input\[type="number"\]/.test(css));
    const html = read('index.html');
    check('새 스크립트 파일 없음(modes-edit.js 안에서 끝남 — assets.rs 목록 변경 불필요)', (html.match(/<script src="modes[^"]*"/g) || []).length === 6);
  }

  // =============== 2. 처음 화면 ===============
  {
    const w = makeWorld(newCore());
    await w.openNew();
    check('새 모드: 편집 화면이 열림', w.inEdit() && w.$('ed-sched-add') !== null);
    check('새 모드: 예약 줄 0개 + 안내 한 줄', w.rows().length === 0 && w.text('ed-sched-list').indexOf('예약이 없습니다') >= 0);
    const grp = w.$('ed-sched-title') ? w.$('ed-sched-title').parentNode : null;
    check('예약 묶음에 제목(h3 "예약")과 role=group·aria-labelledby', w.$('ed-sched-title').localName === 'h3' && w.text('ed-sched-title') === '예약' && grp.getAttribute('role') === 'group' && grp.getAttribute('aria-labelledby') === 'ed-sched-title');
    const autoLabel = w.doc.querySelectorAll('label').filter((l) => l.getAttribute('for') === 'ed-auto')[0];
    check('기존 자동 적용 칸의 이름 = "자동 적용"', autoLabel && autoLabel.textContent === '자동 적용');
    const hint = grp.querySelectorAll('.hint')[0].textContent;
    check('한 줄 안내: 알림만 + 이 모드의 자동 적용을 켠 경우에만 저절로 적용(기존 이름 그대로)', hint.indexOf('알림만') >= 0 && hint.indexOf("'" + autoLabel.textContent + "'") >= 0 && hint.indexOf('저절로 적용') >= 0, hint);
    check('(AC-46) 새 편집 화면에 미리 체크된 체크 상자 0', w.$('modes-edit-view').querySelectorAll('input').filter((c) => c.type === 'checkbox' && c.checked).length === 0);
    const editButtons = w.$('modes-edit-view').querySelectorAll('button');
    check('일괄 단추 없음: 단추 글자에 전체·모두·all 없음', editButtons.length >= 5 && editButtons.every((b) => !/전체|모두|all/i.test(b.textContent)), editButtons.map((b) => b.textContent));
    const text = w.$('modes-edit-view').textContent;
    check('이전 단언 뒤집기: 편집 화면에 "예약"·"예약 더하기" 가 보임', text.indexOf('예약') >= 0 && w.$('ed-sched-add').textContent === '예약 더하기');
  }

  // =============== 3. 줄 더하기·모양·접근성 ===============
  {
    const w = makeWorld(newCore());
    await w.openNew();
    await w.click('ed-sched-add');
    check('[예약 더하기] → 한 줄', w.rows().length === 1);
    const row = w.rows()[0];
    const boxes = w.boxes(row);
    const labels = row.querySelectorAll('.sched-day').map((l) => l.textContent);
    check('요일 체크 7개, 월 화 수 목 금 토 일 순서, 처음에는 하나도 체크 안 됨', boxes.length === 7 && same(labels, DAYS) && boxes.every((c) => c.checked === false), labels);
    check('새 줄의 초점은 첫 요일(월) 체크 상자', w.doc.activeElement === boxes[0]);
    check('시각 칸 두 개(시 0~23 · 분 0~59)와 기본값 09:00', row.querySelectorAll('.sched-hh')[0].value === '09' && row.querySelectorAll('.sched-mm')[0].value === '00'
      && row.querySelectorAll('.sched-hh')[0].getAttribute('max') === '23' && row.querySelectorAll('.sched-mm')[0].getAttribute('max') === '59');
    check('"분 전에 알림" 칸: 기본 10, 0~120', row.querySelectorAll('.sched-before')[0].value === '10' && row.querySelectorAll('.sched-before')[0].getAttribute('max') === '120'
      && row.querySelectorAll('.sched-lead')[0].textContent === '분 전에 알림');
    // 접근성: 모든 입력·단추에 이름
    const grp = w.$('ed-sched-title').parentNode;
    const unnamed = [];
    walk(grp, (e) => {
      if (e.localName === 'input') {
        const own = e.getAttribute('aria-label');
        const wrap = e.parentNode && e.parentNode.localName === 'label' ? e.parentNode.textContent : '';
        if (!own && !wrap) unnamed.push(e.className);
      }
      if (e.localName === 'button' && !(e.textContent || e.getAttribute('aria-label'))) unnamed.push('button');
    });
    check('접근성: 예약 묶음의 모든 입력·단추에 이름(aria-label 또는 감싼 label)', unnamed.length === 0, unnamed);
    check('접근성: 지우기 단추의 이름이 보이는 글자("지우기")를 포함', row.querySelectorAll('.sched-del')[0].textContent === '지우기' && row.querySelectorAll('.sched-del')[0].getAttribute('aria-label').indexOf('지우기') >= 0);
    check('접근성: 요일·시각 묶음에 role=group + aria-label', row.querySelectorAll('.sched-days')[0].getAttribute('role') === 'group' && /^예약 1 요일/.test(row.querySelectorAll('.sched-days')[0].getAttribute('aria-label'))
      && row.querySelectorAll('.sched-time')[0].getAttribute('role') === 'group');
    let negTab = false;
    walk(grp, (e) => { if (e.getAttribute('tabindex') === '-1') negTab = true; });
    const order = Array.from(row.childNodes).map((c) => c.className);
    check('접근성: 초점 순서를 건드리는 tabindex 없음(DOM 순서 = 요일 → 시각 → 알림 분 → 지우기)', !negTab
      && same(order, ['sched-days', 'sched-time', 'sched-lead', 'sched-del', 'status failed sched-err']), order);
    const errEl = row.querySelectorAll('.sched-err')[0];
    check('접근성: 오류 줄 role=alert·hidden, 입력의 aria-describedby 가 그 id 를 가리킴', errEl.getAttribute('role') === 'alert' && errEl.hidden === true
      && boxes[0].getAttribute('aria-describedby') === errEl.id && w.$(errEl.id) === errEl);
  }

  // =============== 4. 검사: 본체와 같은 기준, 막고 이유를 줄 옆에 ===============
  {
    const w = makeWorld(newCore());
    await w.openNew();
    await w.click('ed-sched-add');
    await w.save('v1');
    check('요일 0개 → 저장 막힘(modes.save 호출 없음), 줄 옆에 본체 문구', w.saves().length === 0 && w.err(0).indexOf(SCHED_INVALID) === 0 && w.err(0).indexOf('요일') >= 0, w.err(0));
    check('막힌 뒤 편집 화면이 그대로, 위 알림에도 문구, 초점은 그 줄 첫 요일', w.inEdit() && w.text('ed-msg').indexOf(SCHED_INVALID) >= 0 && w.doc.activeElement === w.boxes(w.rows()[0])[0]);
    check('오류 줄: 색만이 아니라 글자로 이유를 말함 + 입력에 aria-invalid', w.boxes(w.rows()[0])[0].getAttribute('aria-invalid') === 'true' && w.err(0).length > SCHED_INVALID.length);
    const bads = [
      ['시 24', { hh: '24' }], ['시 비움', { hh: '' }], ['시 1.5', { hh: '1.5' }], ['시 -1', { hh: '-1' }], ['시 1e1', { hh: '1e1' }], ['시 100', { hh: '100' }],
      ['분 60', { mm: '60' }], ['분 비움', { mm: '' }], ['분 abc', { mm: 'abc' }],
      ['알림 121', { before: '121' }], ['알림 -1', { before: '-1' }], ['알림 비움', { before: '' }], ['알림 1.5', { before: '1.5' }], ['알림 1e1', { before: '1e1' }], ['알림 1000', { before: '1000' }],
    ];
    for (const [name, patch] of bads) {
      const x = makeWorld(newCore());
      await x.openNew();
      await x.click('ed-sched-add');
      x.setRow(0, Object.assign({ days: [1], hh: '10', mm: '00', before: '10' }, patch));
      await x.save('v');
      check('잘못된 값(' + name + ') → 저장 막힘 + 줄 옆 문구', x.saves().length === 0 && x.err(0).indexOf(SCHED_INVALID) === 0, x.err(0));
    }
    const goods = [
      ['0:0 → 00:00, 알림 0', { hh: '0', mm: '0', before: '0' }, 'days=1;at=00:00;before=0'],
      ['23:59, 알림 120', { hh: '23', mm: '59', before: '120' }, 'days=1;at=23:59;before=120'],
      ['한 자리 9:5, 알림 05 → 정규형', { hh: '9', mm: '5', before: '05' }, 'days=1;at=09:05;before=5'],
    ];
    for (const [name, patch, want] of goods) {
      const x = makeWorld(newCore());
      await x.openNew();
      await x.click('ed-sched-add');
      x.setRow(0, Object.assign({ days: [1] }, patch));
      await x.save('v');
      check('경계값(' + name + ') 통과 → 본체에 ' + want, same(x.params(), [want]), x.params());
    }
    // 같은 예약 두 줄
    const d = makeWorld(newCore());
    await d.openNew();
    await d.addRows(3);
    d.setRow(0, { days: [1, 3], hh: '10', mm: '00', before: '10' });
    d.setRow(1, { days: [3, 1], hh: '10', mm: '00', before: '10' });
    d.setRow(2, { days: [1, 3], hh: '10', mm: '00', before: '15' });
    await d.save('dup');
    check('같은 예약 두 줄 → 둘째 줄만 막힘(알림 분이 다른 셋째는 통과), 호출 없음', d.saves().length === 0 && d.err(0) === '' && d.err(1).indexOf(SCHED_INVALID) === 0 && d.err(1).indexOf('같은 예약') >= 0 && d.err(2) === '', [d.err(0), d.err(1), d.err(2)]);
    d.setRow(1, { days: [2] });
    await d.save('dup');
    check('둘째 줄을 고치면 저장됨(막혔던 문구는 편집 화면과 함께 사라짐)', d.saves().length === 1 && d.done.length === 1
      && same(d.params(), ['days=1,3;at=10:00;before=10', 'days=2;at=10:00;before=10', 'days=1,3;at=10:00;before=15']), d.params());
  }

  // =============== 5. 왕복: 예약 둘 저장 → 다시 열기 → 그대로 ===============
  {
    const core = newCore();
    const w = makeWorld(core);
    await w.openNew();
    await w.addRows(2);
    w.setRow(0, { days: [5, 1, 3], hh: '10', mm: '00', before: '10' });
    w.setRow(1, { days: [7, 6], hh: '21', mm: '30', before: '0' });
    w.$('ed-pressure').checked = true;
    w.$('ed-pressure').dispatchEvent({ type: 'change' });
    w.$('ed-procs').value = 'Zoom.exe';
    w.$('ed-procs').dispatchEvent({ type: 'input' });
    await w.save('왕복');
    const want = [{ type: 'pressure' }, { type: 'process_started', param: 'Zoom.exe' },
      { type: 'schedule', param: 'days=1,3,5;at=10:00;before=10' }, { type: 'schedule', param: 'days=6,7;at=21:30;before=0' }];
    check('왕복 ①: 본체에 정규형 param 으로(요일 오름차순·before 명시), 압박·프로그램 시작 뒤에 예약', same(w.lastSave().args.preset.triggers, want), w.lastSave().args.preset.triggers);
    check('왕복 ②: 저장됨 → 목록으로 돌아옴', w.done.length === 1 && !w.inEdit() && core.presets.length === 1, w.done);
    const id = core.presets[0].id;
    await w.openExisting(id);
    check('왕복 ③: 다시 열면 예약 2줄, 요일·시각·알림 분이 그대로', w.rows().length === 2
      && same(w.boxes(w.rows()[0]).map((c) => c.checked), [true, false, true, false, true, false, false])
      && same(w.boxes(w.rows()[1]).map((c) => c.checked), [false, false, false, false, false, true, true])
      && w.rows()[0].querySelectorAll('.sched-hh')[0].value === '10' && w.rows()[1].querySelectorAll('.sched-mm')[0].value === '30' && w.rows()[1].querySelectorAll('.sched-before')[0].value === '0');
    check('왕복 ④: 압박 체크·프로그램 이름도 그대로', w.$('ed-pressure').checked === true && w.$('ed-procs').value === 'Zoom.exe');
    const before = JSON.stringify(core.presets[0].triggers);
    w.$('ed-name').value = '왕복';
    await w.click('ed-save');
    check('왕복 ⑤: 아무것도 안 고치고 다시 저장해도 같은 트리거(바뀐 것 없음)', JSON.stringify(core.presets[0].triggers) === before && same(w.lastSave().args.preset.triggers, want), w.lastSave().args.preset.triggers);
    // 본체가 저장 때 정규화하는 비정규 입력도 읽힘(요일 순서·before 생략)
    core.presets[0].triggers = [{ type: 'schedule', param: 'days=5,1;at=07:05' }];
    await w.openExisting(id);
    check('비정규 param(요일 5,1 · before 생략)도 읽힘 → 월·금, 알림 0', w.rows().length === 1 && same(w.boxes(w.rows()[0]).map((c) => c.checked), [true, false, false, false, true, false, false]) && w.rows()[0].querySelectorAll('.sched-before')[0].value === '0');
    await w.click('ed-save');
    check('다시 저장하면 정규형으로 나감', same(w.params(), ['days=1,5;at=07:05;before=0']), w.params());
  }

  // =============== 6. 모르는 트리거 보존 ===============
  {
    const unknownA = { type: 'future_kind', param: 'x=1' };
    const unknownB = { type: 'future_other', param: null };
    const unreadable = { type: 'schedule', param: 'days=1;at=9:00' };
    const trig = [{ type: 'pressure', param: null }, { type: 'process_started', param: 'Zoom.exe' }, unknownA,
      { type: 'schedule', param: 'days=2,4;at=18:00;before=5' }, unreadable, unknownB];
    const core = newCore({ presets: [presetOf({ id: 7, triggers: trig, auto_apply: true })], nextId: 8, permissiveUnknown: true });
    const w = makeWorld(core);
    await w.openExisting(7);
    check('보존 ①: 아는 예약 1줄만 줄로 보임', w.rows().length === 1);
    check('보존 ②: 읽기 전용 줄 "해석하지 못한 예약 1개"', w.text('ed-sched-kept').indexOf('해석하지 못한 예약 1개') >= 0, w.text('ed-sched-kept'));
    check('보존 ③: 모르는 종류 2개도 알림(고칠 수 없음 · 그대로 남음)', w.text('ed-sched-kept').indexOf('고칠 수 없는 시작 조건 2개') >= 0, w.text('ed-sched-kept'));
    await w.click('ed-save');
    const sent = w.lastSave().args.preset.triggers;
    check('보존 ④: 저장 요청에 모르는 트리거 3개가 하나도 안 빠지고 모양 그대로(param null 포함)',
      sent.length === 6 && same(sent.slice(3), [unknownA, unreadable, unknownB]), sent);
    check('보존 ⑤: 순서 = 아는 것(압박·프로그램·예약) 먼저, 모르는 것은 원래 상대 순서로 뒤에', same(sent.slice(0, 3), [{ type: 'pressure' }, { type: 'process_started', param: 'Zoom.exe' }, { type: 'schedule', param: 'days=2,4;at=18:00;before=5' }]), sent);
    check('보존 ⑥: 가짜 본체(모르는 종류를 받는 쪽)에 3개 모두 남음', core.presets[0].triggers.length === 6 && same(core.presets[0].triggers.slice(3).map((t) => t.type), ['future_kind', 'schedule', 'future_other']), core.presets[0].triggers);
    // 새 줄을 더해도 모르는 것은 맨 뒤
    await w.openExisting(7);
    await w.click('ed-sched-add');
    w.setRow(1, { days: [6], hh: '08', mm: '15', before: '3' });
    await w.click('ed-save');
    const sent2 = w.lastSave().args.preset.triggers;
    check('보존 ⑦: 줄을 더해도 새 예약은 아는 것들 사이에, 모르는 것은 계속 맨 뒤', sent2.length === 7 && sent2[3].param === 'days=6;at=08:15;before=3' && same(sent2.slice(4), [unknownA, unreadable, unknownB]), sent2);
  }

  // =============== 7. 실제 본체처럼 모르는 종류를 거부하는 경우 ===============
  {
    const unreadable = { type: 'schedule', param: 'days=1;at=9:00' };
    const core = newCore({ presets: [presetOf({ id: 3, triggers: [unreadable] })], nextId: 4 });
    const w = makeWorld(core);
    await w.openExisting(3);
    await w.click('ed-save');
    check('해석하지 못한 예약이 그대로 가면 본체가 거부 → 본체 문구를 그대로 보임 + 편집 화면 유지 + 저장 단추 다시 켜짐',
      w.inEdit() && w.text('ed-msg').indexOf('저장하지 못했습니다 — ' + SCHED_INVALID) === 0 && w.$('ed-save').disabled === false, w.text('ed-msg'));
    check('거부 뒤 안내 줄 유지', w.text('ed-sched-kept').indexOf('해석하지 못한 예약 1개') >= 0);
    check('해석하지 못한 예약 줄은 읽기 전용(단추·입력 칸 없음)', w.$('ed-sched-kept').querySelectorAll('button').length === 0 && w.$('ed-sched-kept').querySelectorAll('input').length === 0);
    check('해석하지 못한 예약이 있어도 본체는 저장 전체를 거부하고 모드는 그대로(저장된 것 없음)', core.presets.length === 1 && core.presets[0].triggers.length === 1 && core.presets[0].triggers[0].param === 'days=1;at=9:00');
    // 본체 거부 문구는 클라이언트 검사를 통과해도 그대로 보인다
    const c2 = newCore({ saveError: err('INVALID_REQUEST', SCHED_INVALID) });
    const x = makeWorld(c2);
    await x.openNew();
    await x.click('ed-sched-add');
    x.setRow(0, { days: [1], hh: '10', mm: '00', before: '10' });
    await x.save('거부');
    check('화면 검사 통과 + 본체 거부 → 본체 문구 그대로 + 줄 값 유지 + 저장 단추 다시 켜짐', x.inEdit() && x.text('ed-msg').indexOf(SCHED_INVALID) >= 0 && x.rows().length === 1
      && x.rows()[0].querySelectorAll('.sched-hh')[0].value === '10' && x.$('ed-save').disabled === false, x.text('ed-msg'));
  }

  // =============== 8. 8줄 한도·시작 조건 합계 ===============
  {
    const w = makeWorld(newCore());
    await w.openNew();
    await w.addRows(8);
    check('8줄까지 더해짐 → [예약 더하기] 비활성 + 짧은 안내', w.rows().length === 8 && w.$('ed-sched-add').disabled === true && w.text('ed-sched-note') === '예약은 한 모드에 8개까지입니다.', w.text('ed-sched-note'));
    await w.click('ed-sched-add');
    check('비활성 단추를 눌러도 9줄이 안 됨', w.rows().length === 8);
    const b = w.rows()[1].querySelectorAll('.sched-del')[0];
    b.click();
    await settle();
    check('한 줄 지우면 7줄 + 다시 활성 + 안내 사라짐 + 초점이 그 자리 줄의 첫 요일로', w.rows().length === 7 && w.$('ed-sched-add').disabled === false && w.text('ed-sched-note') === ''
      && w.doc.activeElement === w.boxes(w.rows()[1])[0]);
    check('줄 번호가 다시 매겨짐(aria-label 의 번호)', w.rows().every((r, i) => r.querySelectorAll('.sched-hh')[0].getAttribute('aria-label').indexOf('예약 ' + (i + 1) + ' ') === 0));
    // 7줄 + 압박 = 8 → 더 못 더함(합계 8)
    w.$('ed-pressure').checked = true;
    w.$('ed-pressure').dispatchEvent({ type: 'change' });
    check('시작 조건 합계 8(예약 7 + 압박)이면 [예약 더하기] 비활성 + 합계 안내', w.$('ed-sched-add').disabled === true && w.text('ed-sched-note').indexOf('모두 합쳐 8개') >= 0, w.text('ed-sched-note'));
    w.$('ed-procs').value = 'Zoom.exe';
    w.$('ed-procs').dispatchEvent({ type: 'input' });
    // 이제 합계 9 → 저장 막힘(본체도 같은 이유로 거부한다)
    for (let i = 0; i < 7; i += 1) w.setRow(i, { days: [i + 1], hh: '10', mm: '00', before: '10' });
    await w.save('many');
    check('합계 9 → 본체의 "트리거는 8개까지입니다" 문구로 저장 막힘, 호출 없음', w.saves().length === 0 && w.text('ed-msg').indexOf('트리거는 8개까지입니다') >= 0, w.text('ed-msg'));
    // 정확히 8개 예약은 저장됨
    const x = makeWorld(newCore());
    await x.openNew();
    await x.addRows(8);
    for (let i = 0; i < 8; i += 1) x.setRow(i, { days: [(i % 7) + 1], hh: String(8 + i), mm: '00', before: String(i) });
    await x.save('eight');
    check('예약 8줄(다른 조건 없음)은 그대로 저장됨 — 8개 모두 정규형', x.saves().length === 1 && x.params().length === 8 && x.params()[7] === 'days=1;at=15:00;before=7', x.params());
  }

  // =============== 9. 줄 편집 중 입력 보존 ===============
  {
    const w = makeWorld(newCore());
    await w.openNew();
    await w.addRows(2);
    w.setRow(0, { days: [2, 4], hh: '7', mm: '45', before: '30' });
    w.setRow(1, { days: [5], hh: '6', mm: '15', before: '1' });
    await w.click('ed-sched-add');
    check('줄을 더해도 앞 줄에 적던 값이 남음', w.rows().length === 3 && same(w.boxes(w.rows()[0]).map((c) => c.checked), [false, true, false, true, false, false, false])
      && w.rows()[0].querySelectorAll('.sched-hh')[0].value === '7' && w.rows()[0].querySelectorAll('.sched-before')[0].value === '30');
    w.rows()[0].querySelectorAll('.sched-del')[0].click();
    await settle();
    check('첫 줄을 지우면 나머지 줄의 값은 그대로(둘째 줄이 첫째가 됨), 줄은 2개', w.rows().length === 2 && w.rows()[0].querySelectorAll('.sched-hh')[0].value === '6'
      && same(w.boxes(w.rows()[0]).map((c) => c.checked), [false, false, false, false, true, false, false]) && w.rows()[0].querySelectorAll('.sched-before')[0].value === '1');
    // 줄 비움 → 안내
    w.rows()[0].querySelectorAll('.sched-del')[0].click();
    await settle();
    w.rows()[0].querySelectorAll('.sched-del')[0].click();
    await settle();
    check('모두 지우면 안내 한 줄 + 초점이 [예약 더하기] 로', w.rows().length === 0 && w.doc.activeElement === w.$('ed-sched-add') && w.text('ed-sched-list').indexOf('예약이 없습니다') >= 0);
  }

  // =============== 10. 기존 저장 경로 회귀 ===============
  {
    const w = makeWorld(newCore());
    await w.openNew();
    w.$('ed-pressure').checked = true;
    w.$('ed-pressure').dispatchEvent({ type: 'change' });
    w.$('ed-procs').value = 'Zoom.exe, Teams.exe';
    w.$('ed-procs').dispatchEvent({ type: 'input' });
    await w.save('plain');
    check('예약 없이 압박 + 프로그램 둘 → 예전과 같은 트리거 배열', same(w.lastSave().args.preset.triggers, [{ type: 'pressure' }, { type: 'process_started', param: 'Zoom.exe' }, { type: 'process_started', param: 'Teams.exe' }]), w.lastSave().args.preset.triggers);
    const e = makeWorld(newCore());
    await e.openNew();
    await e.save('   ');
    check('이름이 비면 예전처럼 이름 안내(예약 검사보다 먼저)', e.saves().length === 0 && e.text('ed-msg') === '모드 이름을 적어 주세요.');
  }

  // =============== 11. 가짜 응답 모양 = 본체 응답 모양 ===============
  {
    const rep = shapes.report();
    rep.forEach(([cmd, e]) => check('가짜 응답 모양 = 본체 응답(' + cmd + ', ' + e.calls + '회)', e.covered && e.bad.length === 0, e.covered ? e.bad.join(' | ') : '모양 표에 없는 명령'));
    const used = ['modes.list', 'modes.save', 'modes.candidates', 'modes.power_plans', 'modes.runs', 'dashboard.protected_names'];
    check('이 화면 시험이 쓴 modes.* 명령이 모두 모양 대조를 거침', used.every((c) => rep.some((r) => r[0] === c)), used.filter((c) => !rep.some((r) => r[0] === c)));
    // 대조군: 모양 검사기가 실제로 틀린 가짜를 잡는다
    check('(대조군) 모양 검사기가 키가 빠진 가짜 트리거를 잡음', mismatches({ presets: [Object.assign({}, presetOf(), { triggers: [{ type: 'schedule' }] })] }, MODES_SHAPES['modes.list'][0], 'x').length > 0);
  }

  // =============== 12. 한·영 렌더: 키 꼴 글자 0 · PC.t.missing() 0 · 영어 화면에 한글 0 (R13 T-B2) ===============
  {
    const action = (type, target, status, extra) => Object.assign({ action_id: 1, action_type: type, target: target, status: status, reason_ko: null, commit_bytes: null, protect_label: null }, extra || {});
    const summary = (text, items) => ({ text_ko: text, items: items, needs_attention: [], restore_note: null, ask_user: [] });
    const core = newCore({
      presets: [presetOf({ id: 1, name: 'Focus', kind: 'custom', keep_awake: true, auto_apply: true,
        triggers: [{ type: 'pressure' }, { type: 'process_started', param: 'Zoom.exe' }, { type: 'schedule', param: 'days=1,3;at=09:00;before=10' }, { type: 'future', param: 'x' }],
        items: [{ id: 5, seq: 0, item_type: 'close_app', exe_name: 'notepad.exe', display_name: null, exe_path: null, custom_args: null, restore_policy: 'relaunch', close_timeout_ms: 8000, enabled: true }] })],
      runs: [{ run_id: 7, preset_id: 1, preset_name: 'Focus', state: 'revert_failed', trigger_source: 'manual', started_at_ms: 1800000000000, ended_at_ms: null,
        apply: summary('', [action('close_app', 'notepad.exe', 'done')]), revert: summary('', [action('close_app', 'notepad.exe', 'refused')]),
        commit_before_bytes: 5e9, commit_after_bytes: 4e9, avail_phys_before_bytes: 2e9, avail_phys_after_bytes: 3e9 }],
      recovery: [{ run_id: 8, preset_name: 'Study', started_at_ms: 1800000000000, done_count: 2, interrupted_count: 1, uncertain_count: 0, can_keep: true }],
      preview: { preview_token: 't1', commit_now_bytes: 6e9, warnings: [], plan: { actions: [action('close_app', 'notepad.exe', 'pending', { commit_bytes: 1e9 }), action('set_power_plan', 'guid', 'pending'), action('keep_awake', 'x', 'pending')],
        close_count: 1, throttle_count: 0, keep_awake: true, cloud: ['OneDrive.exe'], power: { state: 'change' }, expected_freed_commit_bytes: 1e9 } },
    });
    const w = makeWorld(core);
    await w.PC.t.ready();
    const keySeen = [];
    for (const lang of ['ko', 'en']) {
      await w.setLang(lang);
      w.PC.modes.start();
      await w.PC.modes.refresh(true);
      await settle();
      await w.click('btn-mode-new');
      // 작업 모드 목록·기록·복구 안내 + 보호 목록 (편집 화면은 열리면 목록 화면을 숨기므로 목록 먼저 본다)
      let r = scan(w.doc, { englishMode: lang === 'en' });
      keySeen.push([lang + ' 편집 화면', r.keyLike.length, r.hangul.length]);
      check(lang + ': 새 모드 편집 화면 — 표시 글자에 키 꼴 0', r.keyLike.length === 0, r.keyLike.slice(0, 3));
      // (전원 계획 칸의 안내 ed-power-hint 는 본체가 준 글자 — 본체 응답의 언어 정리는 T-B4)
      if (lang === 'en') check('en: 새 모드 편집 화면 — 한글 0(정적 글자 전부 영어)', r.hangul.filter((x) => x.where.indexOf('ed-power-hint') < 0).length === 0, r.hangul.slice(0, 3));
      await w.click('ed-cancel');
      w.PC.modesEdit.close();
      await settle();
      r = scan(w.doc, { englishMode: lang === 'en' });
      check(lang + ': 작업 모드 탭 — 키 꼴 0', r.keyLike.length === 0, r.keyLike.slice(0, 3));
      // 한국어 자료(가짜 응답의 Korean *_ko)는 본체 몫(T-B4)이라 영어에서도 올 수 있다 — 여기서는 글자 틀의 한글만 본다
      if (lang === 'en') check('en: 작업 모드 탭 — 틀의 한글 0', r.hangul.filter((x) => !/Focus|notepad|Study/.test(x.text)).length === 0, r.hangul.slice(0, 5));
      // 미리보기 카드
      const row = w.doc.querySelectorAll('.mode-row')[3] || w.doc.querySelectorAll('.mode-row').filter((x) => x.dataset.preset === '1')[0];
      const pv = row ? row.querySelectorAll('.preview-btn')[0] : null;
      if (pv) pv.click();
      await settle();
      r = scan(w.doc, { englishMode: lang === 'en' });
      check(lang + ': 미리보기 카드 — 키 꼴 0 · 적용 단추', r.keyLike.length === 0 && !!w.$('btn-preview-apply'), r.keyLike.slice(0, 3));
      if (lang === 'en') check('en: 미리보기 카드 — 한글 0', w.$('mode-preview-body').textContent.match(/[\uac00-\ud7a3]/) === null, w.$('mode-preview-body').textContent);
      // 편집 화면(기존 모드 — 예약 줄·모르는 시작 조건·전원 계획)
      const opened = await w.openExisting(1);
      r = scan(w.doc, { englishMode: lang === 'en' });
      check(lang + ': 기존 모드 편집 화면(예약 줄 포함) — 키 꼴 0', opened && r.keyLike.length === 0 && w.rows().length === 1, r.keyLike.slice(0, 3));
      if (lang === 'en') check('en: 기존 모드 편집 화면 — 한글 0', r.hangul.filter((x) => !/Focus|notepad|ed-power-hint/.test(x.text + x.where)).length === 0, r.hangul.slice(0, 5));
      w.PC.modesEdit.close();
      await settle();
    }
    check('PC.t.missing() 0 — 두 언어 렌더 뒤 표에 없는 키 없음', w.PC.t.missing().length === 0, w.PC.t.missing());
    // 편집 화면을 연 채 언어를 바꾸면 값(입력 중이던 이름·예약)을 잃지 않고 다시 그린다
    {
      const w2 = makeWorld(newCore());
      await w2.openNew();
      await w2.click('ed-sched-add');
      w2.$('ed-name').value = 'draft';
      w2.setRow(0, { days: [2], hh: '07' });
      await w2.setLang('en');
      check('편집 중 언어 바뀜: 입력한 이름·예약이 그대로(다시 시작 없이)', w2.$('ed-name').value === 'draft' && w2.rows().length === 1 && w2.rows()[0].querySelectorAll('.sched-hh')[0].value === '07'
        && w2.boxes(w2.rows()[0])[1].checked === true, [w2.$('ed-name').value, w2.rows().length]);
      check('편집 중 언어 바뀜: 글자가 영어로 바뀜(저장·취소 단추)', w2.text('ed-save') === 'Save' && w2.text('ed-cancel') === 'Cancel', [w2.text('ed-save'), w2.text('ed-cancel')]);
    }
  }

  // =============== 13. R-045 G10(26): 5초 갱신이 같은 목록을 다시 짓지 않는다 · 바뀌어 다시 지어도 초점이 같은 단추로 ===============
  {
    const w = makeWorld(newCore({ presets: [presetOf({ id: 1, name: 'Focus' }), presetOf({ id: 2, name: 'Study' })] }));
    await w.PC.t.ready();
    w.PC.modes.start();
    await w.PC.modes.refresh(true);
    await settle();
    const rowOf = (id) => w.doc.querySelectorAll('.mode-row').filter((r) => r.dataset.preset === String(id))[0] || null;
    const row1 = rowOf(1);
    await w.PC.modes.refresh();
    await settle();
    check('(R-045 26) 응답이 같으면 목록 줄을 다시 만들지 않는다(누르는 중인 단추가 바뀌지 않게)', row1 !== null && rowOf(1) === row1);
    // 지우기 → 안내 한 줄 → 다음 주기 갱신에서 안내가 지워진다(다시 그리기를 건너뛰어도 예전처럼)
    rowOf(2).querySelectorAll('.delete-btn')[0].click();
    await settle();
    const confirmBtn = rowOf(2).querySelectorAll('button').filter((b) => b.classList.contains('danger'))[0];
    confirmBtn.click();
    await settle();
    check('(R-045 26) 지운 뒤 안내 한 줄', w.text('modes-list-status') === "'Study' 모드를 지웠습니다.", w.text('modes-list-status'));
    await w.PC.modes.refresh();
    await settle();
    check('(R-045 26) 다음 주기 갱신에서 안내가 지워진다', w.text('modes-list-status') === '', w.text('modes-list-status'));
    // 목록이 바뀌어 다시 지을 때: 초점이 있던 [미리보기] 로 돌아간다(키보드 사용자의 자리를 지킨다)
    rowOf(1).querySelectorAll('.preview-btn')[0].focus();
    w.core.presets[0].name = 'Focus 2';
    await w.PC.modes.refresh();
    await settle();
    const act = w.doc.activeElement;
    check('(R-045 26) 다시 지어도 초점이 같은 모드의 [미리보기] 로', rowOf(1) !== row1 && act && act.isConnected && act.classList.contains('preview-btn')
      && act.parentNode && act.parentNode.parentNode === rowOf(1), act && act.className);
  }

  console.log('NODE-RESULT pass=' + passed + ' fail=' + failed);
  process.exit(failed === 0 ? 0 : 1);
}

main().catch((e) => {
  console.log('FAIL 시험 자체가 예외로 멈춤 :: ' + (e && e.stack ? e.stack : e));
  console.log('NODE-RESULT pass=' + passed + ' fail=' + (failed + 1));
  process.exit(1);
});
