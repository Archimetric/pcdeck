'use strict';
/* 대시보드 "도구" 탭(R12-T6 — ui/dashboard/tools*.js)의 브리지 없는 자기 시험. 앱을 띄우지 않는다(node 만, 외부 패키지 없음).
   진짜 index.html 모양(tests/r3/dash_dom_shim.js) 위에서 진짜 화면 파일을 돌리고, 본체 명령은 가짜 브리지가 답한다. 가짜 응답은 본체 응답 모양
   (tests/r12/tools_payload_shapes.json — crates/pcdeck/src/dashboard/bridge/tools_tests.rs 가 실제 처리기로 만든다)과 매번 대조한다.
   문구 표는 본체 소스(crates/pcdeck-core/src/i18n/table/*.rs)에서 읽은 **진짜 표**를 쓴다 — 화면이 부르는 키가 표에 없으면 드러난다.

     node tests/r12/tools_unit.js <저장소 경로>

   종료 코드: 0 = 모두 통과. */
const fs = require('fs');
const path = require('path');
const vm = require('vm');
const { Document, buildFromHtml, mismatches } = require('../r3/dash_dom_shim.js');

const repo = process.argv[2] || path.resolve(__dirname, '..', '..');
const ui = path.join(repo, 'ui', 'dashboard');
const SHAPES = JSON.parse(fs.readFileSync(path.join(repo, 'tests', 'r12', 'tools_payload_shapes.json'), 'utf8'));
let passed = 0;
let failed = 0;

function check(name, ok, detail) {
  if (ok) {
    passed += 1;
    console.log('PASS ' + name);
  } else {
    failed += 1;
    console.log('FAIL ' + name + (detail !== undefined ? ' :: ' + String(typeof detail === 'string' ? detail : JSON.stringify(detail)).slice(0, 500) : ''));
  }
}

const BAD = [];
const settle = async () => { for (let i = 0; i < 40; i += 1) await new Promise((r) => setImmediate(r)); };

// --- 진짜 문구 표(본체 소스에서) -------------------------------------------------------------------------------------------------
function unescape(s) {
  return s.replace(/\\(["\\nrt])/g, (m, c) => ({ n: '\n', r: '\r', t: '\t' }[c] || c));
}

function coreTables() {
  const dir = path.join(repo, 'crates', 'pcdeck-core', 'src', 'i18n', 'table');
  const ko = {};
  const en = {};
  fs.readdirSync(dir).filter((f) => f.endsWith('.rs') && f !== 'mod.rs').forEach((f) => {
    const src = fs.readFileSync(path.join(dir, f), 'utf8');
    const re = /\bt\(\s*"([a-z0-9_.]+)"\s*,\s*"((?:[^"\\]|\\.)*)"\s*,\s*"((?:[^"\\]|\\.)*)"\s*,?\s*\)/g;
    let m;
    while ((m = re.exec(src)) !== null) { ko[m[1]] = unescape(m[2]); en[m[1]] = unescape(m[3]); }
  });
  return { ko, en };
}
const CORE = coreTables();
const KO = CORE.ko;
const EN = CORE.en;
const fill = (s, p) => s.replace(/\{([a-z0-9_]+)\}/g, (m, k) => (k in p ? String(p[k]) : m));

// --- 가짜 응답(본체 응답과 같은 키) ------------------------------------------------------------------------------------------------
const INJECT = '<img src=x onerror=alert(1)>';
const RLO = 'exe.mooZ\u202E';

function startupEntry(id, patch, L) {
  return Object.assign({
    entry_id: id, name: 'Tray', command: '"C:\\Program Files\\Vendor\\tray.exe"', publisher: 'Vendor Inc.', publisher_status: 'known', publisher_text: null,
    location: 'hkcu_run', location_text: L['tools.startup.location.hkcu_run'], state: 'on', state_text: L['tools.startup.state.on'], switchable: true,
    locked: false, lock_reason: null, lock_text: null, view_only_reason: null, view_only_text: null, can_open_location: true, altered: false, altered_text: null,
    memory_bytes: null,
  }, patch || {});
}

function startupList(st, L) {
  return {
    preview_token: 'sp-' + st.n.startup, expires_at_ms: Date.now() + 300000,
    entries: [
      startupEntry('e1', { state: st.trayOn ? 'on' : 'off', state_text: L['tools.startup.state.' + (st.trayOn ? 'on' : 'off')], memory_bytes: 52428800 }, L),
      startupEntry('e2', { name: 'Zoom', switchable: false, locked: true, lock_reason: 'protected_video_meeting', lock_text: L['tools.startup.lock.protected_video_meeting'] }, L),
      startupEntry('e3', { name: 'Updater', location: 'hklm_run', location_text: L['tools.startup.location.hklm_run'], switchable: false, view_only_reason: 'machine_scope', view_only_text: L['tools.startup.view_only.machine_scope'] }, L),
      startupEntry('e4', { name: 'Odd', state: 'unknown', state_text: L['tools.startup.state.unknown'], switchable: false, view_only_reason: 'format_unknown', view_only_text: L['tools.startup.view_only.format_unknown'] }, L),
      startupEntry('e5', { name: 'Policy', location: 'hkcu_policy_run', location_text: L['tools.startup.location.hkcu_policy_run'], switchable: false, view_only_reason: 'policy', view_only_text: L['tools.startup.view_only.policy'] }, L),
      startupEntry('e6', { name: INJECT, command: '\\\\host\\share\\x.exe', publisher: null, publisher_status: 'network_or_removable', publisher_text: L['tools.startup.publisher.network_or_removable'], can_open_location: false, altered: true, altered_text: L['tools.startup.altered'] }, L),
      startupEntry('e7', { name: RLO }, L),
    ],
    sources: [{ location: 'hkcu_run', available: true, reason: null, reason_text: null, count: 5 }, { location: 'common_startup_folder', available: false, reason: 'read_failed', reason_text: L['tools.startup.source.read_failed'], count: 0 }],
  };
}

const outcomeStartup = (patch) => Object.assign({ batch_id: 3, change_id: 77, changed: true, error_code: null, now_state: 'off', original_state: null, original_state_text: null, reason: null, reason_text: null, result: 'ok', state: 'applied' }, patch || {});

function task(id, patch, L) {
  return Object.assign({
    task_id: id, name: 'Backup', folder: '\\', author: 'me', author_resource: false, author_resource_text: null, description: 'nightly', state: 'ready', state_text: L['tools.tasks.state.ready'],
    enabled: true, last_run_ms: 1700000000000, next_run_ms: null, last_result: '0x00000000', hidden: false, hidden_text: null, mine: true, other_account: false, other_account_text: null,
    locked: false, lock_reason: null, lock_text: null, view_only_reason: null, view_only_text: null, buttons: ['run', 'stop', 'disable', 'delete'], delete_allowed: true, delete_block: null,
    delete_block_text: null, altered: false, altered_text: null,
  }, patch || {});
}

function tasksList(st, L) {
  return {
    preview_token: 'tp-' + st.n.tasks, expires_at_ms: Date.now() + 300000, truncated: false, folders_failed: 1, unseen_note: L['tools.tasks.unseen_note'], vault_files: 2,
    vault_text: fill(L['tools.tasks.vault_note'], { n: 2 }),
    tasks: [
      task('t1', {}, L),
      task('t2', { name: 'Sync', folder: '\\Mine', buttons: ['run', 'stop', 'disable'], delete_allowed: false, delete_block: 'subfolder', delete_block_text: L['tools.tasks.delete_blocked'] }, L),
      task('t3', { name: 'OtherUser', mine: false, other_account: true, other_account_text: L['tools.tasks.other_account'], buttons: [], delete_allowed: false, view_only_reason: 'not_mine', view_only_text: L['tools.tasks.view_only.not_mine'] }, L),
      task('t4', { name: INJECT, hidden: true, hidden_text: L['tools.tasks.hidden'], author: null, author_resource: true, author_resource_text: L['tools.tasks.author_resource'], altered: true, altered_text: L['tools.tasks.altered'], buttons: [], delete_allowed: false, view_only_reason: 'microsoft_folder', view_only_text: L['tools.tasks.view_only.microsoft_folder'] }, L),
      task('t5', { name: 'ClaudeTask', locked: true, lock_reason: 'protected_claude_code', lock_text: L['tools.startup.lock.protected_claude_code'], buttons: ['run', 'stop', 'disable', 'delete'] }, L),
    ],
    deleted: [{ change_id: 55, name: 'OldJob', state: 'applied' }, { change_id: 56, name: 'Broken', state: 'revert_failed' }],
  };
}

const outcomeTask = (patch) => Object.assign({ batch_id: 4, change_id: 88, error_code: null, error_text: null, now_enabled: false, now_state: 'disabled', original_state: null, original_state_text: null, reason: null, reason_text: null, result: 'ok', state: 'applied', unchanged: false }, patch || {});

function app(id, patch, L) {
  return Object.assign({
    package_id: id, name: 'Calculator', publisher: 'Microsoft', family: 'Vendor.Calc_8wekyb3d8bbwe', version: '1.0.0.0', size_bytes: 52428800, size_text: null, verified: false,
    verified_text: L['tools.apps.verified.no'], grade: 'risk', grade_text: L['tools.apps.grade.risk'], unremovable: false, unremovable_text: null, running: false, running_text: null, altered: false, altered_text: null,
  }, patch || {});
}

function appsList(st, L) {
  return {
    preview_token: 'ap-' + st.n.apps, expires_at_ms: Date.now() + 300000, running_checked: true, reverted_now: 0,
    undo_text: L['tools.apps.undo_note'], close_text: L['tools.apps.close_note'], warn_text: L['warn.tools.apps.remove'], store_button_text: L['tools.apps.store_button'],
    apps: [
      app('a1', {}, L),
      app('a2', { name: 'Weather', verified: true, verified_text: L['tools.apps.verified.yes'], grade: 'caution', grade_text: L['tools.apps.grade.caution'], size_bytes: null, size_text: L['tools.apps.size_unknown'] }, L),
      app('a3', { name: 'Stuck', unremovable: true, unremovable_text: L['tools.apps.unremovable'] }, L),
      app('a4', { name: INJECT, running: true, running_text: L['tools.apps.running'], altered: true, altered_text: L['tools.apps.altered'] }, L),
    ],
    removed: [{ package_id: 'r1', change_id: 9, family: 'Vendor.Old_8wekyb3d8bbwe', can_open_store: true, verified: false, state: 'irreversible', state_text: L['tools.apps.removed.irreversible'] }],
  };
}

function pcinfo(st) {
  return {
    altered: false, cpu: { altered: false, logical_cores: 12, name: 'Fake CPU 9000' }, device_name: st.presentation ? '●●●' : 'MY-PC',
    drives: [{ altered: false, free_bytes: 400 * 1073741824, fs: 'NTFS', letter: 'C:', total_bytes: 1000 * 1073741824 }],
    gpus: [{ altered: false, name: 'Fake GPU', vram_bytes: 8 * 1073741824 }], memory_bytes: Math.round(15.7 * 1073741824),
    os: { altered: false, build: '26200.7', display_version: '25H2', edition: 'Windows 11 Pro' }, serial_masked: 'AB******YZ',
  };
}

function makeWorld(opts) {
  const o = opts || {};
  const doc = new Document();
  buildFromHtml(doc, fs.readFileSync(path.join(ui, 'index.html'), 'utf8'));
  // 탭 단추는 <main> 밖(머리글)이라 흉내 문서에는 없다 — 같은 id 로 하나 만든다(문구 표가 그 글자를 바꾸는지 보려고)
  const tabBtn = doc.createElement('button');
  tabBtn.id = 'tab-tools';
  tabBtn.textContent = '도구';
  doc.body.appendChild(tabBtn);
  const sandbox = { document: doc, setTimeout: () => 1, clearTimeout: () => {}, setInterval: () => 1, addEventListener: () => {} };
  sandbox.window = sandbox;
  vm.createContext(sandbox);
  const st = { lang: o.lang || 'ko', n: { startup: 0, tasks: 0, apps: 0 }, trayOn: true, presentation: false, calls: [], fail: {}, capture: { wanted: true, excluded: true } };
  const L = () => CORE[st.lang];
  const core = {
    'i18n.table': () => ({ lang: st.lang, version: 7, count: Object.keys(L()).length, table: Object.assign({}, L()) }),
    'tools.startup.list': () => { st.n.startup += 1; return startupList(st, L()); },
    'tools.startup.set': (a) => { st.trayOn = a.enabled; return outcomeStartup({ now_state: a.enabled ? 'on' : 'off' }); },
    'tools.startup.revert': () => { st.trayOn = true; return outcomeStartup({ original_state: 'reverted', original_state_text: L()['tools.startup.original_state.reverted'], now_state: 'on', change_id: 78 }); },
    'tools.startup.open_location': () => ({ opened: true }),
    'tools.tasks.list': () => { st.n.tasks += 1; return tasksList(st, L()); },
    'tools.tasks.action': (a) => outcomeTask({ now_enabled: a.action === 'enable', now_state: a.action === 'disable' ? 'disabled' : 'ready' }),
    'tools.tasks.revert_preview': (a) => ({ outcome: null, ready: true, preview: { change_id: a.change_id, preview_token: 'rv-1', expires_at_ms: Date.now() + 300000, name: 'OldJob', name_altered: false,
      confirm_text: L()['tools.tasks.revert_confirm'], actions: [{ kind: 'exec', path: 'C:\\Tools\\old.exe', arguments: '--run ' + INJECT, altered: false }, { kind: 'exec', path: 'C:\\Tools\\second.exe', arguments: '', altered: false }] } }),
    'tools.tasks.revert': () => outcomeTask({ original_state: 'reverted', original_state_text: L()['tools.tasks.original_state.reverted'], now_enabled: true, now_state: 'ready' }),
    'tools.apps.list': () => { st.n.apps += 1; return appsList(st, L()); },
    'tools.apps.confirm_risk': () => ({ risk_token: 'risk-1' }),
    'tools.apps.remove': (a) => ({ batch_id: 5, items: a.package_ids.map((id, n) => ({ package_id: id, change_id: 100 + n, result: 'ok', state: 'irreversible', error_code: null, error_text: null, hresult: null })) }),
    'tools.apps.open_store': () => ({ opened: true }),
    'tools.pcinfo.get': () => pcinfo(st),
    'tools.pcinfo.reveal_serial': () => { if (st.presentation) throw { code: 'LOCAL_REFUSED', message_ko: '발표 모드에서는 보이지 않습니다' }; return { serial: 'ABCDEF12YZ', altered: false }; },
    'dashboard.capture_view': () => Object.assign({}, st.capture),
  };
  sandbox.PC = {
    bridge: {
      connected: true,
      on: () => {},
      call: (cmd, args) => {
        st.calls.push({ cmd, args: args === undefined ? undefined : JSON.parse(JSON.stringify(args)) });
        return new Promise((resolve, reject) => {
          if (st.fail[cmd]) { const e = st.fail[cmd]; if (!e.sticky) delete st.fail[cmd]; return reject(e.err); }
          const fn = core[cmd];
          if (!fn) return reject({ code: 'INTERNAL', message_ko: '가짜 브리지에 ' + cmd + ' 없음' });
          let v;
          try { v = fn(args); } catch (e) { return reject(e); }
          const variants = SHAPES[cmd];
          if (variants) {
            const found = variants.map((s) => mismatches(v, s, cmd));
            if (!found.some((m) => m.length === 0)) BAD.push(found.reduce((a, b) => (b.length < a.length ? b : a)).slice(0, 4));
          } else if (cmd !== 'i18n.table') {
            BAD.push(cmd + ': 모양 파일에 없는 명령');
          }
          resolve(v);
        });
      },
    },
  };
  ['format.js', 'dom.js', 'winset-text.js', 'winset-model.js', 'winset-ui.js', 'winset-warn.js',
    'tools-common.js', 'tools-startup.js', 'tools-tasks.js', 'tools-apps.js', 'tools-pcinfo.js', 'tools.js']
    .forEach((f) => new vm.Script(fs.readFileSync(path.join(ui, f), 'utf8'), { filename: f }).runInContext(sandbox));
  const w = { doc, PC: sandbox.PC, st, core, $: (id) => doc.getElementById(id), calls: (cmd) => st.calls.filter((c) => c.cmd === cmd) };
  w.open = async () => { w.PC.tools.start(); w.PC.tools.onTab('tools'); await w.PC.tools.refresh(); await settle(); };
  w.sub = async (s) => { await w.PC.tools.show(s); await settle(); };
  return w;
}

function walk(node, fn) { if (node.nodeType === 1) { fn(node); node.childNodes.forEach((c) => walk(c, fn)); } }
function find(node, pred) { const out = []; walk(node, (n) => { if (pred(n)) out.push(n); }); return out; }
const byClass = (node, cls) => find(node, (n) => n.classList.contains(cls));
const byTag = (node, tag) => find(node, (n) => n.localName === tag);
const textOf = (n) => (n ? n.textContent : '');
const dialogs = (w) => byTag(w.doc.body, 'dialog');
const pane = (w, s) => w.$('tools-pane-' + s);
const rowOf = (w, s, id) => find(pane(w, s), (n) => n.localName === 'tr' && n.dataset.id === id)[0];
const btn = (node, label) => byTag(node, 'button').find((b) => textOf(b) === label);
const msgOf = (w, s) => textOf(byClass(pane(w, s), 'tl-msg')[0]);

function sourceOf(f) { return fs.readFileSync(path.join(ui, f), 'utf8'); }
function stripComments(src) { return src.replace(/\/\*[\s\S]*?\*\//g, '').replace(/(^|[^:'"\\])\/\/.*$/gm, '$1'); }

async function startupTests() {
  const w = makeWorld();
  await w.open();
  const subs = byTag(w.$('tools-root'), 'button').filter((b) => b.getAttribute('role') === 'tab');
  check('도구 탭: 하위 탭 4개(시작 프로그램·예약 작업·기본 앱·이 PC 정보) — 문구 표의 글자', subs.map(textOf).join('|') === [KO['tools.ui.sub.startup'], KO['tools.ui.sub.tasks'], KO['tools.ui.sub.apps'], KO['tools.ui.sub.pcinfo']].join('|'), subs.map(textOf));
  check('탭 단추 이름 = 문구 표(도구)', textOf(w.$('tab-tools')) === KO['tools.ui.tab']);
  check('처음 열면 시작 프로그램 목록을 한 번 읽는다(i18n.table → tools.startup.list)', w.calls('tools.startup.list').length === 1 && w.st.calls.findIndex((c) => c.cmd === 'i18n.table') < w.st.calls.findIndex((c) => c.cmd === 'tools.startup.list'));
  const p = pane(w, 'startup');
  const heads = byTag(byTag(p, 'thead')[0], 'th').map(textOf);
  check('표 머리글: 이름·게시자·메모리·자리·상태·동작', heads.join('|') === ['name', 'publisher', 'memory', 'location', 'state', 'action'].map((k) => KO['tools.ui.col.' + k]).join('|'), heads);
  // R13 T-C 메모리 칸(D-12): 숫자는 오른쪽 정렬(num)·fmtSize 표기, 돌고 있지 않으면(null) "—"(0 이 아님)
  const memCell = (id) => byTag(rowOf(w, 'startup', id), 'td')[1];
  check('메모리 칸: 값이 있으면 50.0 MB 같은 크기(오른쪽 정렬) · 없으면 "—" · 머리글도 오른쪽 정렬', textOf(memCell('e1')) === w.PC.format.fmtSize(52428800) && memCell('e1').classList.contains('num')
    && textOf(memCell('e2')) === '—' && memCell('e2').getAttribute('title') === KO['tools.ui.startup.memory_none'] && byTag(byTag(p, 'thead')[0], 'th')[2].classList.contains('num'), [textOf(memCell('e1')), textOf(memCell('e2'))]);
  check('스위치는 switchable 행에만(Tray·주입 이름·RLO 행 3개)', byClass(p, 'tl-switch-box').map((b) => b.dataset.id).join() === 'e1,e6,e7', byClass(p, 'tl-switch-box').map((b) => b.dataset.id));
  // R13 T-F 11: 동작 칸은 스위치(체크 상자)만 — 켜짐/꺼짐 글자는 상태 칸에 한 번만(같은 글자를 두 번 보이지 않는다). 접근성 이름(aria-label)은 그대로
  const swCell = (id) => byTag(rowOf(w, 'startup', id), 'td').pop();
  const e1State = textOf(byTag(rowOf(w, 'startup', 'e1'), 'td')[3]);
  check('동작 칸 스위치: 글자 없이 체크 상자만 · 접근성 이름 유지 · 상태 칸에는 글자 한 번', byClass(swCell('e1'), 'tl-switch-box').length === 1 && !textOf(byClass(swCell('e1'), 'tl-switch')[0]).trim()
    && !!byClass(swCell('e1'), 'tl-switch-box')[0].getAttribute('aria-label') && e1State.length > 0 && !textOf(swCell('e1')).includes(e1State), [textOf(swCell('e1')), e1State]);
  check('보호 행: 자물쇠 글자 + 보호 이유(lock_text), 스위치 없음', textOf(rowOf(w, 'startup', 'e2')).includes(KO['tools.ui.locked']) && textOf(rowOf(w, 'startup', 'e2')).includes(KO['tools.startup.lock.protected_video_meeting']) && byClass(rowOf(w, 'startup', 'e2'), 'tl-switch-box').length === 0);
  check('PC 전체 행: "보기만 — 관리자 권한이 필요합니다"', textOf(rowOf(w, 'startup', 'e3')).includes('보기만 — 관리자 권한이 필요합니다'));
  check('형식 모름 행: "형식을 모름 — 작업 관리자에서 바꾸세요"', textOf(rowOf(w, 'startup', 'e4')).includes('형식을 모름 — 작업 관리자에서 바꾸세요'));
  check('정책 행: "정책으로 등록됨"', textOf(rowOf(w, 'startup', 'e5')).includes('정책으로 등록됨'));
  const openBtn = (id) => btn(rowOf(w, 'startup', id), KO['tools.ui.startup.open_location']);
  check('[파일 위치 열기]: can_open_location 거짓이면 비활성(네트워크 경로)', openBtn('e1').disabled === false && openBtn('e6').disabled === true);
  check('주입 이름(<img …>)이 글자 그대로 · img 요소 0 · 꼬리표 "표시할 수 없는 글자가 있었습니다"', textOf(rowOf(w, 'startup', 'e6')).includes(INJECT) && byTag(w.doc.body, 'img').length === 0 && byTag(w.doc.body, 'script').length === 0 && textOf(rowOf(w, 'startup', 'e6')).includes(KO['tools.startup.altered']));
  check('U+202E 가 든 이름도 글자 그대로(textContent — 해석 없음)', textOf(rowOf(w, 'startup', 'e7')).includes(RLO));
  check('게시자 없음: 네트워크·이동식 문구', textOf(rowOf(w, 'startup', 'e6')).includes(KO['tools.startup.publisher.network_or_removable']));
  check('읽지 못한 자리 안내 한 줄', textOf(p).includes(KO['tools.startup.location.common_startup_folder'] + ' — ' + KO['tools.startup.source.read_failed']));
  const detail = btn(rowOf(w, 'startup', 'e1'), KO['tools.ui.details']);
  detail.click();
  check('[자세히] → 그 행만 펼침(tl-open · aria-expanded) — 명령줄이 보인다', rowOf(w, 'startup', 'e1').classList.contains('tl-open') && detail.getAttribute('aria-expanded') === 'true' && textOf(rowOf(w, 'startup', 'e1')).includes('tray.exe'));

  // 스위치 끄기 → 결과 줄 → [되돌리기]
  const box = byClass(p, 'tl-switch-box').find((b) => b.dataset.id === 'e1');
  box.checked = false;
  box.dispatchEvent({ type: 'change' });
  await settle();
  const set = w.calls('tools.startup.set');
  check('스위치 끄기 → tools.startup.set {entry_id, enabled:false, preview_token(직전 목록)}', set.length === 1 && JSON.stringify(set[0].args) === JSON.stringify({ entry_id: 'e1', enabled: false, preview_token: 'sp-1' }), set);
  check('결과 줄 "Tray: 껐습니다" + [되돌리기] · 목록 다시 읽음', textOf(pane(w, 'startup')).includes(fill(KO['tools.ui.startup.done_off'], { name: 'Tray' })) && !!btn(pane(w, 'startup'), KO['tools.ui.undo']) && w.calls('tools.startup.list').length === 2);
  btn(pane(w, 'startup'), KO['tools.ui.undo']).click();
  await settle();
  check('[되돌리기] → tools.startup.revert {change_id} · 결과 줄 = 본체 original_state_text', JSON.stringify(w.calls('tools.startup.revert')[0].args) === '{"change_id":77}' && textOf(pane(w, 'startup')).includes('Tray: ' + KO['tools.startup.original_state.reverted']) && !btn(pane(w, 'startup'), KO['tools.ui.undo']));

  // 오류: 목록 바뀜 · 바쁨 · 시간 초과
  const flip = async (code) => {
    w.st.fail['tools.startup.set'] = { err: { code, message_ko: 'x' } };
    const b = byClass(pane(w, 'startup'), 'tl-switch-box').find((x) => x.dataset.id === 'e1');
    b.checked = !b.checked;
    b.dispatchEvent({ type: 'change' });
    await settle();
  };
  let before = w.calls('tools.startup.list').length;
  await flip('PREVIEW_EXPIRED');
  check('PREVIEW_EXPIRED → 목록을 다시 읽고 "다시 눌러 주세요"', w.calls('tools.startup.list').length === before + 1 && msgOf(w, 'startup') === KO['tools.ui.expired'], msgOf(w, 'startup'));
  await flip('BUSY');
  check('BUSY → 오류 표 문구(지금 다른 작업을 하는 중입니다)', msgOf(w, 'startup') === KO['error.busy'], msgOf(w, 'startup'));
  await flip('TOOLS_TIMEOUT');
  check('TOOLS_TIMEOUT → "아직 끝나지 않았습니다 — …" (오류 표)', msgOf(w, 'startup') === KO['error.tools_timeout'], msgOf(w, 'startup'));
  await flip('TIMEOUT');
  check('다리 기다림 초과(TIMEOUT) → 네트워크 문구가 아니라 "본체가 아직 답하지 않았습니다"', msgOf(w, 'startup') === KO['tools.ui.no_reply'], msgOf(w, 'startup'));
  openBtn('e1').click();
  await settle();
  check('[파일 위치 열기] → tools.startup.open_location {entry_id} 만', JSON.stringify(w.calls('tools.startup.open_location')[0].args) === '{"entry_id":"e1"}' && msgOf(w, 'startup') === KO['tools.ui.startup.opened']);
  before = w.calls('tools.startup.list').length;
  await w.PC.tools.refresh();
  check('5초 갱신은 토큰이 살아 있으면 다시 열거하지 않는다', w.calls('tools.startup.list').length === before);
  w.st.fail['tools.startup.list'] = { err: { code: 'TOOLS_TIMEOUT', message_ko: 'x' } };
  btn(pane(w, 'startup'), KO['tools.ui.reload']).click();
  await settle();
  check('목록 시간 초과 → "목록을 읽지 못했습니다 — 아직 끝나지 않았습니다…"', msgOf(w, 'startup') === fill(KO['tools.ui.list_failed'], { why: KO['error.tools_timeout'] }), msgOf(w, 'startup'));
}

async function tasksTests() {
  const w = makeWorld();
  await w.open();
  await w.sub('tasks');
  const p = pane(w, 'tasks');
  check('예약 작업: 목록 읽음 · "사용자 권한으로 보이지 않는 작업이 있을 수 있습니다" · 읽지 못한 폴더 수', w.calls('tools.tasks.list').length === 1 && textOf(p).includes('사용자 권한으로 보이지 않는 작업이 있을 수 있습니다') && textOf(p).includes(fill(KO['tools.ui.tasks.folders_failed'], { n: 1 })));
  // R13 T-F 7: 예약 작업 표의 마지막·다음 실행은 표 줄 안 날짜(shortDateTime — 올해 "월-일 시:분", 연도가 다르면 연도 포함). 이 가짜 값(2023 년)은 연도 포함
  const lastRun = w.PC.format.shortDateTime(1700000000000);
  check('예약 작업 표 날짜 = shortDateTime(연도가 다르면 연도 포함) · 없으면 "없음" 글자', /^\d{4}-\d\d-\d\d \d\d:\d\d$/.test(lastRun) && textOf(rowOf(w, 'tasks', 't1')).includes(lastRun) && textOf(rowOf(w, 'tasks', 't1')).includes(KO['tools.ui.never']), [lastRun, textOf(rowOf(w, 'tasks', 't1'))]);
  const labels = (id) => byTag(rowOf(w, 'tasks', id), 'button').filter((b) => b.dataset.action).map((b) => b.dataset.action).join(',');
  check('단추는 buttons 대로: 내 작업 = 실행·중지·끄기·삭제', labels('t1') === 'run,stop,disable,delete');
  check('삭제 불가 작업: [삭제] 없음 + M-3 문구', labels('t2') === 'run,stop,disable' && textOf(rowOf(w, 'tasks', 't2')).includes('이 작업은 지우면 다시 등록할 수 없습니다 — 끄기를 쓰세요'));
  check('다른 계정 작업: 단추 없음 · "다른 계정이 만든 작업" 꼬리표 · 보기만 이유', labels('t3') === '' && textOf(rowOf(w, 'tasks', 't3')).includes(KO['tools.tasks.other_account']) && textOf(rowOf(w, 'tasks', 't3')).includes(KO['tools.tasks.view_only.not_mine']));
  check('숨김 · (리소스 문자열) · 표시할 수 없는 글자 꼬리표 + 주입 이름 글자 그대로(img 0)', ['tools.tasks.hidden', 'tools.tasks.author_resource', 'tools.tasks.altered'].every((k) => textOf(rowOf(w, 'tasks', 't4')).includes(KO[k])) && textOf(rowOf(w, 'tasks', 't4')).includes(INJECT) && byTag(w.doc.body, 'img').length === 0);
  check('보호 작업: buttons 가 와도 잠금(자물쇠 + 이유), 단추 0', labels('t5') === '' && textOf(rowOf(w, 'tasks', 't5')).includes(KO['tools.startup.lock.protected_claude_code']));
  check('지운 작업 칸: 보관 안내(L-8) · [되돌리기] 는 applied 행만', textOf(p).includes(fill(KO['tools.tasks.vault_note'], { n: 2 })) && byTag(find(p, (n) => n.dataset && n.dataset.change === '55')[0], 'button').length === 1 && byTag(find(p, (n) => n.dataset && n.dataset.change === '56')[0], 'button').length === 0);

  // [끄기] → 결과 + [되돌리기](토큰 없음)
  btn(rowOf(w, 'tasks', 't1'), KO['tools.ui.tasks.btn.disable']).click();
  await settle();
  check('[끄기] → tools.tasks.action {task_id, action:disable, preview_token}', JSON.stringify(w.calls('tools.tasks.action')[0].args) === JSON.stringify({ task_id: 't1', action: 'disable', preview_token: 'tp-1' }));
  const undo = byClass(pane(w, 'tasks'), 'tl-res').length ? btn(byClass(pane(w, 'tasks'), 'tl-res')[0], KO['tools.ui.undo']) : null;
  check('결과 줄 "Backup: 끄기 — 바꿨습니다" + [되돌리기]', textOf(pane(w, 'tasks')).includes(fill(KO['tools.ui.tasks.done'], { name: 'Backup', action: KO['tools.ui.tasks.btn.disable'], result: KO['tools.ui.result.ok'] })) && !!undo);
  undo.click();
  await settle();
  check('켜기·끄기 되돌리기 = tools.tasks.revert {change_id} (미리보기 토큰 없음)', JSON.stringify(w.calls('tools.tasks.revert')[0].args) === '{"change_id":88}');

  // [삭제] → 확인 창(보관 안내 · 기본 [취소]) → 취소면 본체 호출 0
  const nAct = w.calls('tools.tasks.action').length;
  btn(rowOf(w, 'tasks', 't1'), KO['tools.ui.tasks.btn.delete']).click();
  await settle();
  let dlg = dialogs(w)[0];
  check('[삭제] → 확인 창: 보관 안내(L-8) · 처음 초점 = [취소]', !!dlg && textOf(dlg).includes(fill(KO['tools.tasks.vault_note'], { n: 2 })) && textOf(w.doc.activeElement) === KO['tools.ui.cancel']);
  btn(dlg, KO['tools.ui.cancel']).click();
  await settle();
  check('[취소] → 창이 DOM 에서 빠지고 tools.tasks.action 0', dialogs(w).length === 0 && w.calls('tools.tasks.action').length === nAct);
  btn(rowOf(w, 'tasks', 't1'), KO['tools.ui.tasks.btn.delete']).click();
  await settle();
  btn(dialogs(w)[0], KO['tools.ui.tasks.btn.delete']).click();
  await settle();
  check('[삭제] 확인 → tools.tasks.action {action:delete}', w.calls('tools.tasks.action').length === nAct + 1 && w.calls('tools.tasks.action').pop().args.action === 'delete');

  // 지운 작업 [되돌리기] → 미리보기(모든 Exec 동작) → 확인 → revert(change_id, preview_token)
  const delRow = find(pane(w, 'tasks'), (n) => n.dataset && n.dataset.change === '55')[0];
  byTag(delRow, 'button')[0].click();
  await settle();
  dlg = dialogs(w)[0];
  check('되돌리기 미리보기 창: 본체 확인 문구 · 모든 실행 파일·인자(주입 글자 그대로) · 처음 초점 [취소]', !!dlg && JSON.stringify(w.calls('tools.tasks.revert_preview')[0].args) === '{"change_id":55}' && textOf(dlg).includes(KO['tools.tasks.revert_confirm'])
    && textOf(dlg).includes('C:\\Tools\\old.exe') && textOf(dlg).includes('--run ' + INJECT) && textOf(dlg).includes('C:\\Tools\\second.exe') && byTag(dlg, 'img').length === 0 && textOf(w.doc.activeElement) === KO['tools.ui.cancel']);
  const nRev = w.calls('tools.tasks.revert').length;
  btn(dlg, KO['tools.ui.cancel']).click();
  await settle();
  check('미리보기에서 [취소] → tools.tasks.revert 0', w.calls('tools.tasks.revert').length === nRev);
  byTag(find(pane(w, 'tasks'), (n) => n.dataset && n.dataset.change === '55')[0], 'button')[0].click();
  await settle();
  btn(dialogs(w)[0], KO['tools.ui.undo']).click();
  await settle();
  check('미리보기 확인 → tools.tasks.revert {change_id, preview_token}', JSON.stringify(w.calls('tools.tasks.revert').pop().args) === JSON.stringify({ change_id: 55, preview_token: 'rv-1' }));
}

async function appsTests() {
  const w = makeWorld();
  await w.open();
  await w.sub('apps');
  const p = () => pane(w, 'apps');
  const pickBox = (id) => byClass(p(), 'tl-pick').find((b) => b.dataset.id === id);
  check('기본 앱: 처음에는 아무것도 체크 안 됨 · [고른 앱 제거…] 비활성', byClass(p(), 'tl-pick').every((b) => !b.checked) && btn(p(), KO['tools.ui.apps.remove_btn']).disabled);
  check('제거할 수 없는 앱은 체크 상자 비활성 + 꼬리표', pickBox('a3').disabled && textOf(rowOf(w, 'apps', 'a3')).includes(KO['tools.apps.unremovable']));
  check('표: 확인 안 됨 · 위험 등급 / 재설치 확인됨 · 주의 · 크기를 읽지 못함 / 실행 중 꼬리표', textOf(rowOf(w, 'apps', 'a1')).includes(KO['tools.apps.verified.no']) && textOf(rowOf(w, 'apps', 'a1')).includes(KO['tools.apps.grade.risk'])
    && textOf(rowOf(w, 'apps', 'a2')).includes(KO['tools.apps.verified.yes']) && textOf(rowOf(w, 'apps', 'a2')).includes(KO['tools.apps.size_unknown']) && textOf(rowOf(w, 'apps', 'a4')).includes(KO['tools.apps.running']) && textOf(rowOf(w, 'apps', 'a1')).includes('50.0 MB'));
  check('주입 이름 글자 그대로(img 0)', textOf(rowOf(w, 'apps', 'a4')).includes(INJECT) && byTag(w.doc.body, 'img').length === 0);
  const pick = (id, on) => { const b = pickBox(id); b.checked = on; b.dispatchEvent({ type: 'change' }); };
  pick('a1', true);
  check('하나 고르면 "1개 고름" · [고른 앱 제거…] 활성', textOf(p()).includes(fill(KO['tools.ui.apps.selected'], { n: 1 })) && !btn(p(), KO['tools.ui.apps.remove_btn']).disabled);
  btn(p(), KO['tools.ui.apps.remove_btn']).click();
  await settle();
  let dlg = dialogs(w)[0];
  check('미리보기 창: AC-83 원문 "되돌리기 = 스토어에서 다시 받기(앱 안 데이터는 돌아오지 않을 수 있음)" · 닫힘 문구 · 처음 초점 [취소]', !!dlg && textOf(dlg).includes('되돌리기 = 스토어에서 다시 받기(앱 안 데이터는 돌아오지 않을 수 있음)') && textOf(dlg).includes('제거하는 동안 이 앱이 열려 있으면 닫힙니다') && textOf(w.doc.activeElement) === KO['tools.ui.cancel']);
  btn(dlg, KO['tools.ui.apps.go']).click();
  await settle();
  dlg = dialogs(w)[0];
  check('미확인 앱 → 위험 경고 창(R9 경고 창) · 처음 초점 [취소] · "되돌릴 수 없습니다" 첫 줄 · 항목 문구', !!dlg && textOf(dlg).includes(KO['winset.warn.title']) && textOf(w.doc.activeElement) === KO['winset.warn.button_cancel'] && textOf(dlg).includes(KO['winset.warn.irreversible_first_line']) && textOf(dlg).includes(KO['warn.tools.apps.remove']));
  check('경고 창의 체크는 잠김(위험 토큰이 고른 위험 앱 집합 전체에 묶인다)', byTag(dlg, 'input').every((b) => b.disabled));
  btn(dlg, KO['winset.warn.button_cancel']).click();
  await settle();
  check('경고 창 [취소] → 창 0 · confirm_risk 0 · remove 0(IPC 0)', dialogs(w).length === 0 && w.calls('tools.apps.confirm_risk').length === 0 && w.calls('tools.apps.remove').length === 0);
  btn(p(), KO['tools.ui.apps.remove_btn']).click();
  await settle();
  btn(dialogs(w)[0], KO['tools.ui.apps.go']).click();
  await settle();
  btn(dialogs(w)[0], KO['winset.warn.button_run']).click();
  await settle();
  check('경고 창 [실행] → confirm_risk {package_ids, preview_token} → remove {…, risk_token}', JSON.stringify(w.calls('tools.apps.confirm_risk')[0].args) === JSON.stringify({ package_ids: ['a1'], preview_token: 'ap-1' })
    && JSON.stringify(w.calls('tools.apps.remove')[0].args) === JSON.stringify({ package_ids: ['a1'], preview_token: 'ap-1', risk_token: 'risk-1' }));
  check('결과 줄 "제거 1개 · 제거 안 됨 0개" · 체크 비움 · 목록 다시 읽음', textOf(p()).includes(fill(KO['tools.ui.apps.done'], { ok: 1, other: 0 })) && byClass(p(), 'tl-pick').every((b) => !b.checked) && w.calls('tools.apps.list').length === 2);

  // 확인 앱만: 경고 창 없이 remove(risk_token 없음)
  pick('a2', true);
  btn(p(), KO['tools.ui.apps.remove_btn']).click();
  await settle();
  btn(dialogs(w)[0], KO['tools.ui.apps.go']).click();
  await settle();
  check('재설치 확인 앱만 → 경고 창 없이 remove {package_ids, preview_token}(risk_token 없음)', dialogs(w).length === 0 && w.calls('tools.apps.confirm_risk').length === 1 && !('risk_token' in w.calls('tools.apps.remove').pop().args));

  // APP_RUNNING → "먼저 앱을 닫으세요" + [다시 시도]
  w.st.fail['tools.apps.remove'] = { err: { code: 'APP_RUNNING', message_ko: '실행 중인 앱 1개 — 먼저 앱을 닫으세요' } };
  pick('a2', true);
  btn(p(), KO['tools.ui.apps.remove_btn']).click();
  await settle();
  btn(dialogs(w)[0], KO['tools.ui.apps.go']).click();
  await settle();
  const nRemove = w.calls('tools.apps.remove').length;
  check('APP_RUNNING → "먼저 앱을 닫고 [다시 시도]" + [다시 시도] 단추', msgOf(w, 'apps') === KO['tools.ui.apps.running_first'] && !!btn(p(), KO['tools.ui.apps.retry']), msgOf(w, 'apps'));
  btn(p(), KO['tools.ui.apps.retry']).click();
  await settle();
  check('[다시 시도] → 같은 요청을 다시 보낸다', w.calls('tools.apps.remove').length === nRemove + 1 && JSON.stringify(w.calls('tools.apps.remove').pop().args.package_ids) === '["a2"]' && !btn(p(), KO['tools.ui.apps.retry']));
  w.st.fail['tools.apps.remove'] = { err: { code: 'PREVIEW_EXPIRED', message_ko: 'x' } };
  const nList = w.calls('tools.apps.list').length;
  pick('a2', true);
  btn(p(), KO['tools.ui.apps.remove_btn']).click();
  await settle();
  btn(dialogs(w)[0], KO['tools.ui.apps.go']).click();
  await settle();
  check('제거 PREVIEW_EXPIRED → 목록을 다시 읽고 "다시 눌러 주세요"', w.calls('tools.apps.list').length === nList + 1 && msgOf(w, 'apps') === KO['tools.ui.expired'], msgOf(w, 'apps'));
  btn(find(p(), (n) => n.localName === 'tr' && n.dataset.id === 'r1')[0], KO['tools.apps.store_button']).click();
  await settle();
  check('제거한 앱의 [스토어에서 다시 받기] → tools.apps.open_store {package_id}', JSON.stringify(w.calls('tools.apps.open_store')[0].args) === '{"package_id":"r1"}');
  check('일괄 체크 단추·미리 체크 코드 없음', !/checked:\s*true|\.checked\s*=\s*true/.test(sourceOf('tools-apps.js')));
}

async function pcinfoTests() {
  const w = makeWorld();
  w.st.capture = { wanted: true, excluded: false };
  await w.open();
  await w.sub('pcinfo');
  const p = () => pane(w, 'pcinfo');
  const cv = () => w.calls('dashboard.capture_view').map((c) => c.args.sensitive);
  check('이 PC 정보로 오면 dashboard.capture_view {sensitive:true}', JSON.stringify(cv()) === '[true]', cv());
  check('설정 켜짐인데 제외 안 됨 → "PC 정보가 화면 공유에 보일 수 있습니다"', textOf(p()).includes(KO['tools.ui.pc.capture_warn']));
  check('CPU·논리 코어·GPU·드라이브·Windows 판·빌드·기기 이름', ['Fake CPU 9000', fill(KO['tools.ui.pc.cores'], { n: 12 }), 'Fake GPU', 'Windows 11 Pro 25H2', fill(KO['tools.ui.pc.build'], { build: '26200.7' }), 'MY-PC', 'NTFS'].every((s) => textOf(p()).includes(s)), textOf(p()));
  check('메모리는 출처를 밝혀 "사용 가능 15.7 GB" + 설치된 메모리와 다를 수 있다는 안내(AC-107)', textOf(p()).includes(fill(KO['tools.ui.pc.memory_value'], { gb: '15.7' })) && textOf(p()).includes(KO['tools.ui.pc.memory_hint']));
  check('일련번호는 가린 값 + [보이기]', textOf(p()).includes('AB******YZ') && !!btn(p(), KO['tools.ui.pc.reveal']) && !textOf(p()).includes('ABCDEF12YZ'));
  btn(p(), KO['tools.ui.pc.reveal']).click();
  await settle();
  check('[보이기] → reveal_serial · 원문 · [가리기]', w.calls('tools.pcinfo.reveal_serial').length === 1 && textOf(p()).includes('ABCDEF12YZ') && !!btn(p(), KO['tools.ui.pc.hide']));
  await w.sub('startup');
  check('다른 하위 탭으로 → capture_view {sensitive:false} · 경고 줄 꺼짐', JSON.stringify(cv()) === '[true,false]' && !textOf(p()).includes(KO['tools.ui.pc.capture_warn']));
  await w.sub('pcinfo');
  check('돌아오면 일련번호는 다시 가려져 있다', !textOf(p()).includes('ABCDEF12YZ') && textOf(p()).includes('AB******YZ'));
  w.PC.tools.onTab('home');
  await settle();
  check('도구 탭을 떠나면(다른 탭) capture_view {sensitive:false}', JSON.stringify(cv()) === '[true,false,true,false]', cv());
  w.PC.tools.onTab('tools');
  await settle();
  w.st.presentation = true;
  btn(p(), KO['tools.ui.pc.reveal']).click();
  await settle();
  check('발표 모드 LOCAL_REFUSED → 이 화면의 문구("발표 모드에서는 보이지 않습니다") — 기기 간 거절 문구(상대 PC…) 아님', msgOf(w, 'pcinfo') === KO['tools.ui.pc.presentation_refused'] && !textOf(p()).includes(KO['error.local_refused']), msgOf(w, 'pcinfo'));
  w.st.capture = { wanted: true, excluded: true };
  await w.sub('tasks');
  await w.sub('pcinfo');
  check('제외가 걸렸다고 답하면 경고 줄 없음', !textOf(p()).includes(KO['tools.ui.pc.capture_warn']));
}

async function englishTests() {
  const w = makeWorld();
  await w.open();
  w.st.lang = 'en';
  await w.PC.wsText.load();
  await settle();
  const subs = byTag(w.$('tools-root'), 'button').filter((b) => b.getAttribute('role') === 'tab');
  check('영어 전환: 하위 탭·탭 이름이 영어(문구 표 다시 읽음)', subs.map(textOf).join('|') === 'Startup apps|Scheduled tasks|Built-in apps|About this PC' && textOf(w.$('tab-tools')) === 'Tools', subs.map(textOf));
  check('영어 전환: 목록을 다시 읽어 본체 글자도 영어(View only — needs administrator rights · Locked)', textOf(pane(w, 'startup')).includes('View only — needs administrator rights') && textOf(pane(w, 'startup')).includes('Locked') && !textOf(pane(w, 'startup')).includes('보기만'), textOf(pane(w, 'startup')).slice(0, 300));
  const enHeads = byTag(byTag(pane(w, 'startup'), 'thead')[0], 'th').map(textOf);
  check('영어 전환: 메모리 머리글 "Memory" · 없는 칸 툴팁 영어', enHeads[2] === 'Memory' && byTag(rowOf(w, 'startup', 'e2'), 'td')[1].getAttribute('title') === 'Not running right now', enHeads);
  // [R13 T-A1b] 공통 이름 PC.t(= 옛 PC.wsText) 로 본체 표만 써서 그렸다 — 키가 그대로 보인 곳 0, 찾지 못한 키 0
  const keyForm = /\b(?:winset|memory|i18n|tools)\.[a-z0-9_]+(?:\.[a-z0-9_]+)*\b/;
  check('[R13 T-A1b] 영어 전환 뒤 도구 탭(시작 프로그램)에 키 꼴 글자 0 · PC.t.missing() 0', !keyForm.test(textOf(w.$('tools-root'))) && w.PC.t.missing().length === 0,
    [textOf(w.$('tools-root')).match(keyForm), w.PC.t.missing()]);
  await w.sub('apps');
  const b =byClass(pane(w, 'apps'), 'tl-pick').find((x) => x.dataset.id === 'a1');
  b.checked = true;
  b.dispatchEvent({ type: 'change' });
  btn(pane(w, 'apps'), EN['tools.ui.apps.remove_btn']).click();
  await settle();
  check('영어: 미리보기 창에 AC-83 영어 원문 "Undo = reinstall from Store (data inside the app may not come back)"', textOf(dialogs(w)[0]).includes('Undo = reinstall from Store (data inside the app may not come back)'));
  btn(dialogs(w)[0], 'Cancel').click();
  await settle();
  await w.sub('pcinfo');
  check('영어: 메모리 "15.7 GB usable"', textOf(pane(w, 'pcinfo')).includes('15.7 GB usable'));
}

function staticTests() {
  const files = ['tools-common.js', 'tools-startup.js', 'tools-tasks.js', 'tools-apps.js', 'tools-pcinfo.js', 'tools.js'];
  const used = new Set();
  files.forEach((f) => {
    const src = stripComments(sourceOf(f));
    const re = /'((?:tools|error|warn|winset)\.[a-z0-9_.]+[a-z0-9_])'/g;
    let m;
    while ((m = re.exec(src)) !== null) used.add(m[1]);
  });
  // 동적으로 이어 붙이는 키(접두 + 값) — 화면이 만들 수 있는 값을 모두 펼친다
  const dyn = {
    'tools.ui.col': ['name', 'publisher', 'memory', 'location', 'state', 'action', 'folder', 'last_run', 'next_run', 'result', 'size', 'verified', 'grade', 'pick'],
    'tools.ui.sub': ['startup', 'tasks', 'apps', 'pcinfo'],
    'tools.ui.result': ['ok', 'not_applied', 'failed', 'pending'],
    'tools.ui.tasks.btn': ['run', 'stop', 'enable', 'disable', 'delete'],
    'tools.ui.tasks.deleted': ['applied', 'revert_failed'],
    'tools.startup.location': ['hkcu_run', 'user_startup_folder', 'hkcu_run_once', 'hkcu_policy_run', 'hklm_run', 'hklm_run32', 'common_startup_folder', 'hklm_run_once', 'hklm_policy_run'],
  };
  Object.keys(dyn).forEach((pre) => dyn[pre].forEach((v) => used.add(pre + '.' + v)));
  const prefixes = Object.keys(dyn);
  const cmds = Object.keys(SHAPES);
  const keys = Array.from(used).filter((k) => !prefixes.includes(k) && !cmds.some((c) => k === c || k.startsWith(c + '.')));
  const absent = keys.filter((k) => !(k in KO) || !(k in EN));
  check('도구 화면이 부르는 문구 키 ' + keys.length + '개가 모두 본체 표(한국어·영어)에 있다', absent.length === 0, absent);
  const own = Object.keys(KO).filter((k) => k.startsWith('tools.ui.'));
  const ph = (s) => (s.match(/\{[a-z0-9_]+\}/g) || []).sort().join();
  check('tools.ui.* ' + own.length + '줄: 두 언어 모두 비어 있지 않고 자리 표시자가 같다', own.every((k) => KO[k].trim() && EN[k] && EN[k].trim() && ph(KO[k]) === ph(EN[k])));
  const hangul = files.filter((f) => /[가-힣]/.test(stripComments(sourceOf(f))));
  check('도구 화면 코드에는 한국어 글자가 없다 — 문구는 키로만', hangul.length === 0, hangul);
  const sent = new Set();
  files.forEach((f) => { const re = /call\(\s*'([a-z0-9_.]+)'/g; const src = stripComments(sourceOf(f)); let m; while ((m = re.exec(src)) !== null) sent.add(m[1]); });
  const allowed = new Set(Object.keys(SHAPES).filter((k) => k !== '_about'));
  check('보내는 명령은 계약(모양 파일)의 것뿐 · 계약의 명령은 모두 쓴다', Array.from(sent).every((c) => allowed.has(c)) && Array.from(allowed).every((c) => sent.has(c)), [Array.from(sent), Array.from(allowed)]);
  const bad = files.filter((f) => /innerHTML|outerHTML|insertAdjacentHTML|document\.write|new Function|setAttribute\(\s*'(on|style)/.test(sourceOf(f)));
  check('도구 화면 파일에 마크업 통로 0(textContent·속성 값만)', bad.length === 0, bad);
  const html = sourceOf('index.html');
  const seq = ['winset-warn', 'winset', 'tools-common', 'tools-startup', 'tools-tasks', 'tools-apps', 'tools-pcinfo', 'tools', 'main'].map((n) => html.indexOf('<script src="' + n + '.js">'));
  check('index.html 이 tools*.js 를 의존 순서(winset → common → 하위 4 → tools → main)로 싣는다', seq.every((i, k) => i > 0 && (k === 0 || i > seq[k - 1])), seq);
  check('index.html: CSP 메타 문안 그대로', html.includes('<meta http-equiv="Content-Security-Policy" content="default-src \'none\'; script-src \'self\'; style-src \'self\'; img-src \'self\' data:">'));
  check('가짜 응답은 모두 본체 응답 모양과 같았다', BAD.length === 0, BAD);
  check('대조군: 모양 검사기는 키가 빠진 응답을 잡는다', mismatches({ entries: [] }, SHAPES['tools.startup.list'][0], 'x').length > 0 && mismatches({ opened: 1 }, SHAPES['tools.startup.open_location'][0], 'x').length > 0);
  check('대조군: 문구 키 검사는 표에 없는 키를 잡는다', !('tools.ui.nope_nope' in KO));
}

async function main() {
  await startupTests();
  await tasksTests();
  await appsTests();
  await pcinfoTests();
  await englishTests();
  staticTests();
  console.log('--- 합계 PASS ' + passed + ' / FAIL ' + failed);
  process.exit(failed === 0 ? 0 : 1);
}

main().catch((e) => { console.log('FAIL 예외 :: ' + (e && e.stack ? e.stack : e)); process.exit(2); });
