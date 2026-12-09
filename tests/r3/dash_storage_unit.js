'use strict';
/* 저장공간 탭 - 브리지 없는 자기 시험 (dash_storage.py --self-test 가 부른다).
   진짜 대시보드 파일(ui/dashboard/*.js, index.html)을 작은 DOM 흉내(dash_dom_shim.js) 위에서 돌리고, 본체 명령은 가짜 브리지가 대신 답한다.
   보는 것: 미리 체크 규칙 · 분류 표 · 항목 안내 문구 · 미리보기/확인 대화 · 보관함 위치 고르기 · 실행 흐름 · 대화상자가 닫히면 DOM 에서 빠짐 ·
            격리 보관함(분리 표시 · 복원 · 영구 삭제 확인 문구) · 클라우드 카드(루트 0개면 DOM 에 없음, 실험적 2차 확인) · 작업 중 잠금과 그 탈출구.
   이 시험은 진짜 앱이 아니다 - 명령 응답은 D-10 표를 읽고 만든 가정이다(진짜 확인은 앱 쪽 시험 = dash_storage.py 기본 모드). */
const fs = require('fs');
const path = require('path');
const vm = require('vm');
const { Document, buildFromHtml, loadShapes, shapeRecorder, fake, fakeRow } = require('./dash_dom_shim.js');
const { scan } = require('../r13/dash_i18n_shim.js');

const repo = process.argv[2];
const ui = path.join(repo, 'ui', 'dashboard');
const GIB = 1073741824;
let passed = 0;
let failed = 0;
// R3-D10 유형 스윕: 가짜 응답은 본체 응답 모양(tests/r3/payload_shapes.json)을 따른다 — 가짜 브리지가 매 응답을 대조한다
const SHAPES = loadShapes(repo);
const shapes = shapeRecorder(SHAPES);
/** 실제 모양의 가짜 응답(본체에 있는 키는 모두, 없는 키는 없이). */
const real = (cmd, patch, variant) => fake(SHAPES, cmd, patch, variant);
const realRow = (cmd, key, patch) => fakeRow(SHAPES, cmd, key, patch);

function check(name, ok, detail) {
  if (ok) {
    passed += 1;
    console.log('PASS ' + name);
  } else {
    failed += 1;
    console.log('FAIL ' + name + (detail !== undefined ? ' :: ' + String(detail).slice(0, 400) : ''));
  }
}

const read = (f) => fs.readFileSync(path.join(ui, f), 'utf8');

// [R12-T6] 저장공간 새 규칙(썸네일 캐시·충돌 덤프·휴지통)의 글자는 본체 문구 표 키다 — 진짜 표(코어 소스)를 i18n.table 로 준다
// col = 2(한국어) | 3(English) — R13 T-A1b 의 언어 바뀜 시험이 영어 표도 쓴다
function coreTable(col) {
  const dir = path.join(repo, 'crates', 'pcdeck-core', 'src', 'i18n', 'table');
  const out = {};
  fs.readdirSync(dir).filter((f) => f.endsWith('.rs') && f !== 'mod.rs').forEach((f) => {
    const src = fs.readFileSync(path.join(dir, f), 'utf8');
    const re = /\bt\(\s*"([a-z0-9_.]+)"\s*,\s*"((?:[^"\\]|\\.)*)"\s*,\s*"((?:[^"\\]|\\.)*)"\s*,?\s*\)/g;
    let m;
    while ((m = re.exec(src)) !== null) out[m[1]] = m[col || 2].replace(/\\(["\\])/g, '$1');
  });
  return out;
}
const KO = coreTable(2);
const EN = coreTable(3);
const fillKo = (key, p) => KO[key].replace(/\{([a-z0-9_]+)\}/g, (m, k) => (k in p ? String(p[k]) : m));
const fillEn = (key, p) => EN[key].replace(/\{([a-z0-9_]+)\}/g, (m, k) => (k in p ? String(p[k]) : m));
/** [R13 T-A1b] 다음 i18n.table 응답을 그 언어 표로 바꾸고 다시 받는다(설정 탭에서 화면 언어를 바꾼 것처럼) — 구독한 화면이 다시 그린다. */
async function switchLang(w, lang) {
  const L = lang === 'en' ? EN : KO;
  w.handlers['i18n.table'] = () => ({ lang: lang, version: 7, count: Object.keys(L).length, table: Object.assign({}, L) });
  await w.PC.t.load();
  await settle();
}
const settle = async () => { for (let i = 0; i < 10; i += 1) await new Promise((r) => setImmediate(r)); };

function scriptList() {
  const html = read('index.html');
  const out = [];
  const re = /<script src="([^"]+)"/g;
  let m;
  while ((m = re.exec(html)) !== null) out.push(m[1]);
  return out;
}

/** 새 세계: 문서(index.html 모양) + 진짜 JS + 가짜 브리지. handlers[명령] = (args) => 결과 (오류는 throw {code, message_ko}). */
function makeWorld(handlers) {
  const doc = new Document();
  buildFromHtml(doc, read('index.html'));
  const timers = [];
  let tid = 0;
  const sandbox = {
    document: doc, console: console,
    setTimeout: (fn) => { tid += 1; timers.push({ id: tid, fn: fn }); return tid; },
    clearTimeout: (id) => { const i = timers.findIndex((t) => t.id === id); if (i >= 0) timers.splice(i, 1); },
  };
  sandbox.window = sandbox;
  vm.createContext(sandbox);
  const run = (f) => new vm.Script(read(f), { filename: f }).runInContext(sandbox);
  run('format.js');
  run('dom.js');
  const calls = [];
  sandbox.PC.bridge = {
    connected: true, on: () => {},
    call: (cmd, args) => {
      calls.push({ cmd: cmd, args: args });
      return new Promise((resolve, reject) => {
        const fn = handlers[cmd];
        if (!fn) { reject({ code: 'INTERNAL', message_ko: '가짜 브리지에 ' + cmd + ' 가 없습니다' }); return; }
        let v;
        try { v = fn(args); } catch (e) { reject(e); return; }
        shapes.check(cmd, v);
        resolve(v);
      });
    },
  };
  // 위험 경고 창(R9 winset-warn.js)과 문구 표(winset-text.js)는 R12 새 규칙(휴지통·충돌 덤프)의 실행 흐름이 쓴다
  if (!handlers['i18n.table']) handlers['i18n.table'] = () => ({ lang: 'ko', version: 7, count: Object.keys(KO).length, table: Object.assign({}, KO) });
  ['winset-text.js', 'winset-model.js', 'winset-ui.js', 'winset-warn.js'].forEach(run);
  scriptList().filter((f) => /^(storage|quarantine|cloud)/.test(f)).forEach(run);
  const tick = () => { const q = timers.splice(0); q.forEach((t) => t.fn()); };
  const world = { doc: doc, PC: sandbox.PC, calls: calls, handlers: handlers, tick: tick, timers: timers };
  world.$ = (id) => doc.getElementById(id);
  world.text = (id) => (world.$(id) ? world.$(id).textContent : null);
  world.count = (cmd) => calls.filter((c) => c.cmd === cmd).length;
  world.last = (cmd) => calls.filter((c) => c.cmd === cmd).pop();
  world.dialogs = () => doc.querySelectorAll('dialog');
  return world;
}

const err = (code, msg) => ({ code: code, message: msg, message_ko: msg }); // 본체는 message(지금 언어)와 옛 message_ko 를 함께 보낸다(D-2)

// =============== 1. 순수 계산 ===============
async function modelTests() {
  const w = makeWorld({});
  const M = w.PC.storModel;
  await w.PC.t.ready(); // 문구 표(i18n.table)를 받아야 PC.t 가 글자를 찾는다
  const base = { id: 1, category: 'regenerable', proposed_action: 'delete_regenerable', recommended: true, size_bytes: 1 };
  const pre = (patch) => M.preChecked(M.normItem(Object.assign({}, base, patch)));
  check('미리 체크: 추천된 직접 삭제 재생성물은 체크', pre({}) === true);
  check('미리 체크: 격리 이동은 본체가 추천이라고 해도 체크 안 함', pre({ proposed_action: 'quarantine' }) === false);
  check('미리 체크: 추천이 아니면 체크 안 함', pre({ recommended: false }) === false);
  check('미리 체크: 표시만(info_only) 은 체크 안 함', pre({ proposed_action: 'info_only' }) === false);
  check('미리 체크: 시스템 분류는 체크 안 함', pre({ category: 'system_info' }) === false);
  check('미리 체크: 링크 들어 있는 항목은 체크 안 함', pre({ link_inside: true }) === false);
  check('미리 체크: 이미 실행된 항목은 체크 안 함', pre({ executed_action: 'deleted' }) === false);
  check('미리 체크: 확인된 클라우드의 온라인 전용 후보는 체크', pre({ category: 'cloud_local_copy', proposed_action: 'online_only' }) === true);
  check('미리 체크: 실험적 클라우드(trust_level)는 체크 안 함', pre({ category: 'cloud_local_copy', proposed_action: 'online_only', trust_level: 'experimental' }) === false);
  check('미리 체크: 실험적 클라우드(본체 experimental 칸)도 체크 안 함', pre({ category: 'cloud_local_copy', proposed_action: 'online_only', experimental: true }) === false);
  // R13 T-B4a: 화면은 설명 문장 모양을 읽지 않는다 — 문장에 '실험적' 이 있어도 칸이 없으면 실험적으로 보지 않는다(음성 대조군)
  check('[R13 T-B4a] 설명 문장으로 실험적을 짐작하지 않는다', pre({ category: 'cloud_local_copy', proposed_action: 'online_only', recommended: true, explanation: '이 클라우드 앱은 실험적으로 지원합니다' }) === true);
  check('항목: 시스템/표시만/링크는 선택 불가', ['system_info', 'unknown'].every((c) => M.normItem({ id: 2, category: c, proposed_action: 'info_only' }).selectable === false)
    && M.normItem({ id: 3, category: 'large_file', proposed_action: 'quarantine', link_inside: true }).selectable === false);

  const sel = new Map([[5, false]]);
  M.initSelection([M.normItem(Object.assign({}, base, { id: 5 })), M.normItem(Object.assign({}, base, { id: 6 }))], sel);
  check('사용자가 푼 체크는 다시 읽어도 되살리지 않음', sel.get(5) === false && sel.get(6) === true);

  const a = M.normTotals({ category_totals: [{ category: 'unknown', item_count: 2, size_bytes: 9 }] });
  const b = M.normTotals({ totals: { regenerable: { count: 1, bytes: 5 }, work_folder: 7 } });
  check('분류 합계: 어떤 모양이든 7행, 표 순서', a.length === 7 && b.length === 7 && a[6].category === 'unknown' && a[6].count === 2 && a[0].bytes === 0
    && b[0].bytes === 5 && b[2].bytes === 7);
  check('추세 문구', M.trendText({ delta_bytes: -38 * GIB }) === '지난 7일 -38.0 GB' && M.trendText({ delta_bytes: 12 * GIB, days: 7 }) === '지난 7일 +12.0 GB'
    && M.trendText({ delta_bytes: 0 }) === '지난 7일 변화 없음' && M.trendText(null) === null && M.trendText({}) === null, M.trendText({ delta_bytes: -38 * GIB }));
  // [R13 T-F 4] 저장공간 크기 글자는 GB 고정이 아니다 — 작은 값이 "0.0 GB" 로 보이지 않고, 진짜 0 은 "0 B" 로 구분된다
  check('[R13 T-F 4] 크기 글자: B·KB·MB·GB 단위 · 진짜 0 은 "0 B" · 추세도 같은 글자', M.size(0) === '0 B' && M.size(700) === '700 B' && M.size(20 * 1024) === '20.0 KB' && M.size(5 * 1048576) === '5.0 MB'
    && M.size(1000 * 1048576) === '1.0 GB' && M.size(34 * GIB) === '34.0 GB' && M.trendText({ delta_bytes: -512 }) === '지난 7일 -512 B' && !/0\.0 GB/.test(M.size(0) + M.size(1) + M.size(700)),
  [M.size(0), M.size(700), M.size(20 * 1024), M.size(5 * 1048576), M.size(1000 * 1048576), M.trendText({ delta_bytes: -512 })]);
  // [R13 T-F 4] 저장공간 화면 파일에 GB 고정 글자가 없다 — 크기는 모두 M.size(format.js fmtSize) 한 곳
  {
    const files = ['storage-items.js', 'storage-preview.js', 'storage-result.js', 'storage-scan.js', 'storage-root.js', 'quarantine.js', 'quarantine-purge.js', 'cloud.js', 'storage-model.js'];
    const bad = files.filter((f) => /M\.gb\(|fmtGb\(|' GB'/.test(read(f).replace(/\/\*[\s\S]*?\*\//g, '').split('\n').filter((l) => !/^\s*\/\//.test(l)).join('\n')));
    check('[R13 T-F 4] 저장공간·격리 보관함·클라우드 화면 파일에 GB 고정 크기 글자가 없다', bad.length === 0, bad);
  }
  // R3-D8: 시스템 폴더 합계가 마지막으로 잰 값이면 "n시간 전 값" (본체 문구의 시간 + 스캔 시작 뒤 지난 시간)
  // R13 T-B4a: 나이는 본체 숫자 칸(stored_age_hours — 0 = 1시간 안)에서 읽는다(문장 정규식 없음)
  const sys = (h) => M.normItem({ id: 9, category: 'system_info', proposed_action: 'info_only', stored_age_hours: h });
  const H = 3600000;
  check('시스템 저장값 나이: 본체 시간 + 스캔 뒤 지난 시간',
    M.storedAgeHours([sys(5)], 1000, 1000 + 2 * H + 5) === 7
    && M.storedAgeHours([sys(0)], 1000, 1000) === 0
    && M.storedAgeHours([sys(3), sys(9)], null, null) === 9,
    M.storedAgeHours([sys(5)], 1000, 1000 + 2 * H + 5));
  check('시스템 저장값 나이: 새로 잰 값 · 다른 분류의 같은 칸 · 문장만 있는 행은 null(대조군)',
    M.storedAgeHours([sys(null)], 0, 0) === null
    && M.storedAgeHours([M.normItem({ id: 1, category: 'unknown', stored_age_hours: 5 })], 0, 0) === null
    && M.storedAgeHours([M.normItem({ id: 2, category: 'system_info', explanation: 'The size was measured 5 hours ago' })], 0, 0) === null);
  check('시스템 저장값 문구', M.storedAgeText(0) === '1시간 안에 잰 값' && M.storedAgeText(30) === '30시간 전 값' && M.storedAgeText(null) === '');
  check('점검 문구: 0 건 / 불일치', M.checkText({ missing_file: 0, missing_ledger: 0, hash_mismatch: 0 }).indexOf('어긋난 것이 없습니다') >= 0
    && M.checkText({ counts: { missing_file: 2, hash_mismatch: 1 } }).indexOf('3건') >= 0);
  const L = M.normLedger({ id: 1, state: 'failed', note: 'partial_copy', original_path: 'x', size_bytes: 1, moved_at_ms: 1 });
  check('원장: 불완전한 사본은 [이 사본 정리] 길, 복원 불가', L.partialCopy && L.purgeable && !L.restorable && L.mismatch);
  const D = M.normLedger({ id: 2, state: 'source_removed', volume_attached: false, original_path: 'x', size_bytes: 1, moved_at_ms: 1 });
  check('원장: 분리된 드라이브 항목은 비우기 대상이 아님', D.attached === false && D.purgeable === false);
  // R3-D9 짧은 경로
  const sp = M.splitPath('프로필\\프로젝트\\node_modules');
  check('짧은 경로 나누기: 앞부분(구분자까지) + 끝 이름', sp.head === '프로필\\프로젝트\\' && sp.tail === 'node_modules', JSON.stringify(sp));
  check('짧은 경로 나누기: 구분자 없음 · 끝 구분자 · 빈 값', M.splitPath('프로필').head === '' && M.splitPath('프로필').tail === '프로필'
    && M.splitPath('C:\\a\\').tail === 'a\\' && M.splitPath('C:\\a\\').head === 'C:\\' && M.splitPath('C:\\').tail === 'C:\\' && M.splitPath(null).tail === '');
  const ni = M.normItem({ id: 1, display_path: 'C:\\Users\\t\\x\\y', short_path: '프로필\\x\\y' });
  check('항목: path = 전체(툴팁·WinDirStat), short = 본체 short_path', ni.path === 'C:\\Users\\t\\x\\y' && ni.short === '프로필\\x\\y');
  check('항목: short_path 가 없으면 전체 경로로', M.normItem({ id: 1, display_path: 'C:\\x' }).short === 'C:\\x');
  const nl = M.normLedger({ ledger_id: 3, original_path: 'C:\\Users\\t\\a', short_original_path: '프로필\\a', restore_path: 'C:\\Users\\t\\a (1)', short_restore_path: '프로필\\a (1)', state: 'restored' });
  check('원장: short = 본체 short_original_path, restoreShort = short_restore_path', nl.short === '프로필\\a' && nl.restoreShort === '프로필\\a (1)' && nl.path === 'C:\\Users\\t\\a');
  // R3-D9 빈 목록 안내
  const selRow = (p) => M.normItem(Object.assign({ id: 1, category: 'regenerable', proposed_action: 'delete_regenerable', size_bytes: 1 }, p));
  const info = M.normItem({ id: 2, category: 'system_info', proposed_action: 'info_only', size_bytes: 1 });
  check('빈 목록 안내: 고를 항목이 있으면 없음', M.emptyHint([selRow({}), info], true, 'rules') === null);
  check('빈 목록 안내: 정리 직후 규칙 스캔 = "선택할 항목이 없습니다 — 방금 정리한 위치는 비어 있습니다. … [큰 폴더·파일 찾기] …"',
    M.emptyHint([info], true, 'rules') === '선택할 항목이 없습니다 — 방금 정리한 위치는 비어 있습니다. 개발 폴더·큰 파일은 [큰 폴더·파일 찾기] 에서 찾을 수 있습니다', M.emptyHint([info], true, 'rules'));
  check('빈 목록 안내: 정리하지 않았으면 "방금 정리" 없음, 큰 폴더 찾기 결과면 그 단추 안내 없음',
    M.emptyHint([info], false, 'rules').indexOf('방금') < 0 && M.emptyHint([], true, 'profile_large') === '선택할 항목이 없습니다 — 방금 정리한 위치는 비어 있습니다');
  check('빈 목록 안내: 실행 결과를 보고 있으면(실행된 항목 있음) 없음', M.emptyHint([selRow({ executed_action: 'deleted', result: 'ok' })], true, 'rules') === null);
  // 보관함 위치 값(본체 current = {value, …})
  check('보관함 위치 값: 본체 객체의 value · 글자 · 없음', M.rootValue({ value: 'E:\\q', state: 'applied', usable: true, problem_ko: null }) === 'E:\\q'
    && M.rootValue('D:\\q') === 'D:\\q' && M.rootValue(null) === '' && M.rootValue({ value: '', state: 'default', usable: false, problem_ko: null }) === '');
}

// =============== 2. 스캔 -> 항목 -> 미리보기 -> 확인 -> 실행 ===============
// 가짜 프로필·임시 폴더(본체 payload.rs PathLabels 와 같은 규칙으로 짧은 경로를 만든다 — 안쪽 루트 먼저, 조각 단위)
const FAKE_ROOTS = [['C:\\Users\\t\\AppData\\Local\\Temp', '%TEMP%'], ['C:\\Users\\t', '프로필']];
function shortOf(full) {
  const parts = full.split('\\').filter(Boolean);
  for (const [root, label] of FAKE_ROOTS) {
    const rp = root.split('\\');
    if (parts.length >= rp.length && rp.every((c, i) => c.toLowerCase() === parts[i].toLowerCase())) return { label: label, short: [label].concat(parts.slice(rp.length)).join('\\') };
  }
  return { label: null, short: full };
}
/** 본체 payload.rs `items` 의 한 줄과 같은 모양 — 계산 칸(item_id · selectable · experimental · short_path · root_label)도 본체 규칙대로. */
function itemRow(p) {
  const s = shortOf(p.display_path);
  const r = realRow('storage.items', 'items', Object.assign({ last_modified_at_ms: null, rule_id: null, rule_key: null, item_count: null, explanation_ko: null, error_detail: null }, p));
  r.item_id = p.id;
  r.short_path = s.short;
  r.root_label = s.label;
  r.selectable = r.proposed_action !== 'info_only' && !r.executed_action;
  r.experimental = r.proposed_action === 'online_only' && !r.recommended;
  r.link_inside = r.error_detail === 'reparse_inside';
  return r;
}
const ITEMS = [
  { id: 1, category: 'regenerable', display_path: 'C:\\Users\\t\\AppData\\Local\\Temp\\old-a', size_bytes: 3 * GIB, last_modified_at_ms: 1700000000000, proposed_action: 'delete_regenerable', recommended: true, explanation_ko: '임시 파일입니다' },
  { id: 2, category: 'regenerable', display_path: 'C:\\proj\\node_modules', size_bytes: 2 * GIB, last_modified_at_ms: 1700000000000, proposed_action: 'quarantine', recommended: true, explanation_ko: '빌드 산출물' },
  { id: 3, category: 'work_folder', display_path: 'C:\\work\\repo', size_bytes: 5 * GIB, last_modified_at_ms: 1700000000000, proposed_action: 'quarantine', recommended: false, explanation_ko: 'git 작업 폴더' },
  { id: 4, category: 'cloud_local_copy', display_path: 'C:\\Users\\t\\OneDrive', size_bytes: 31 * GIB, proposed_action: 'online_only', recommended: true, explanation_ko: '클라우드에 있는 파일의 이 PC 사본입니다.' },
  // 실험적 클라우드: 본체는 미리 선택하지 않고(recommended false) experimental true 로 준다(payload.rs ItemLine::experimental)
  { id: 5, category: 'cloud_local_copy', display_path: 'C:\\Users\\t\\Dropbox', size_bytes: 4 * GIB, proposed_action: 'online_only', recommended: false, explanation_ko: '클라우드 사본. 이 클라우드 앱은 실험적으로 지원합니다', experimental: true },
  { id: 6, category: 'system_info', display_path: 'C:\\pagefile.sys', size_bytes: 28 * GIB, proposed_action: 'info_only', recommended: false },
  { id: 7, category: 'unknown', display_path: 'C:\\Users\\t\\misc', size_bytes: GIB, proposed_action: 'info_only', recommended: false },
  { id: 8, category: 'large_file', display_path: 'C:\\Users\\t\\linked', size_bytes: GIB, proposed_action: 'info_only', recommended: false, error_detail: 'reparse_inside' },
  { id: 9, category: 'reacquirable', display_path: 'C:\\Users\\t\\.ollama\\models', size_bytes: 8 * GIB, proposed_action: 'quarantine', recommended: false },
].map(itemRow);

/** 7일 변화(본체 trend_value 모양). */
const TREND = (delta) => Object.assign(real('storage.items', {}, 1).disk_trend, { delta_bytes: delta, change_bytes: delta, days: 7, now_free_bytes: 100 * GIB, then_free_bytes: 100 * GIB - delta, now_ts_ms: 2, then_ts_ms: 1 });
/** 보관함 위치(본체 payload.rs roots 의 current 모양 — {value, state, usable, problem_ko}). */
const vaultNow = (v) => ({ value: v || '', state: v ? 'applied' : 'default', usable: !!v, problem: null, problem_ko: null });
/** 실행한 항목 행(본체는 실행 뒤 executed_action · result · selectable 을 바꿔 준다). */
const executedRow = (row, patch) => Object.assign({}, row, patch, { selectable: false });

function flowHandlers(state) {
  return {
    'cloud.roots': () => real('cloud.roots', { roots: state.roots || [] }),
    'storage.status': () => {
      if (state.statusFails > 0) { state.statusFails -= 1; throw err('INTERNAL', '읽기 실패'); }
      const base = real('storage.status', Object.assign({ available: true, windirstat_installed: !!state.wds, windirstat_available: !!state.wds }, state.job || {}));
      return state.last ? Object.assign(base, { last: state.last }) : base;
    },
    'quarantine.list': () => real('quarantine.list', { rows: state.ledger || [], total: (state.ledger || []).length }),
    'quarantine.roots': () => real('quarantine.roots', {
      candidates: [
        realRow('quarantine.roots', 'candidates', { mount: 'C:\\', suggested_path: 'C:\\pcdeck-quarantine', volume_id: 'v1', kind: 'fixed', same_as_profile: true, free_bytes: 100 * GIB, recommended: false, warn_ko: ['이 이동은 공간을 즉시 늘리지 않습니다'], warn_codes: ['same_drive'] }),
        realRow('quarantine.roots', 'candidates', { mount: 'E:\\', suggested_path: 'E:\\pcdeck-quarantine', volume_id: 'v2', kind: 'usb_fixed', same_as_profile: false, free_bytes: 500 * GIB, recommended: false, needs_confirm_removable: true, warn_ko: ['이 드라이브를 분리하면 복원할 수 없습니다. 연결해야 복원됩니다'], warn_codes: ['removable'] }),
      ], current: vaultNow(state.root), quarantine_root: vaultNow(state.root),
    }),
    'storage.items': (a) => {
      if (a.scan_id === 0) return real('storage.items', { disk_trend: TREND(-38 * GIB) }, 1);
      const rows = state.items.slice(a.offset, a.offset + a.limit);
      const totals = state.totals(state.items);
      return real('storage.items', {
        scan: Object.assign(real('storage.items').scan, { id: a.scan_id, scope: state.scope || 'rules', status: 'done', started_at_ms: state.startedAt || 1, finished_at_ms: 2, item_count: state.items.length }),
        items: rows, category_totals: totals, categories: totals.map((t) => ({ category: t.category, bytes: t.size_bytes, count: t.item_count })),
        disk_trend: TREND(-38 * GIB), truncated: false, total_count: state.items.length,
      });
    },
    'storage.scan': (a) => { if (state.busyScan) throw err('BUSY', '다른 정리 작업이 진행 중입니다'); state.job = { job: 'scan', scan_id: 41, bytes_seen: 5 * GIB, item_count: 9, truncated: false, started_at_ms: 1 }; state.lastScan = a; state.scope = a.scope; return { scan_id: 41 }; },
    'storage.cancel': () => { state.cancelled = true; state.job = null; return { was_running: true }; },
    'storage.preview': (a) => state.preview(a),
    'storage.execute': (a) => state.execute(a),
    'config.set': (a) => { state.root = a.value; return { entry: { state: 'applied' } }; },
    'storage.rule_add': () => ({ rule_id: 3 }),
  };
}

/** 본체 payload.rs `preview` 모양의 미리보기(항목 줄도 실제 모양으로). */
/** 본체는 언어 중립 칸(warn·vault_warn — 지금 언어)과 옛 *_ko 를 함께 보낸다(R13 T-B4a). 가짜는 한국어 화면이라 두 칸에 같은 글자를 둔다. */
const mirrorKo = (o, names) => {
  names.forEach((n) => { if (o[n] === undefined && o[n + '_ko'] !== undefined) o[n] = o[n + '_ko']; });
  return o;
};

function previewOf(a, p) {
  return real('storage.preview', Object.assign({ scan_id: a.scan_id, expires_in_ms: 600000 }, mirrorKo(Object.assign({}, p), ['vault_warn']), {
    items: p.items.map((i) => realRow('storage.preview', 'items', mirrorKo(Object.assign({ rule_key: null, item_count: null }, i), ['warn']))),
  }));
}

function totalsOf(items) {
  const by = {};
  items.forEach((i) => { const t = by[i.category] || (by[i.category] = { category: i.category, item_count: 0, size_bytes: 0 }); t.item_count += 1; t.size_bytes += i.size_bytes; });
  return Object.keys(by).map((k) => by[k]);
}

const checkedIds = (w) => w.doc.querySelectorAll('input.stor-check').filter((c) => c.checked).map((c) => c.id.replace('stor-it-', ''));
const rowOf = (w, id) => w.$('stor-item-list').children.find((li) => li.dataset.id === String(id));

async function flowTests() {
  const state = { items: ITEMS.map((i) => Object.assign({}, i)), totals: totalsOf, job: null, ledger: [], roots: [], statusFails: 0 };
  const w = makeWorld(flowHandlers(state));
  w.PC.storage.start();
  w.PC.storage.refresh();
  await settle();

  check('클라우드 루트 0개: 카드가 DOM 에 없다', w.$('cloud-host').children.length === 0 && w.$('cloud-card') === null);
  check('클라우드 루트 0개: 설정에 "감지된 클라우드 없음" 한 줄', w.text('set-cloud-none') === '감지된 클라우드 없음' && w.$('set-cloud-card').hidden === false, w.text('set-cloud-none'));
  check('맨 위 7일 변화 줄 (스캔 전에도)', w.text('stor-trend') === '지난 7일 -38.0 GB', w.text('stor-trend'));
  check('시작 직후 결과 카드 · 미리보기 카드 · 대화상자 없음', w.$('stor-result-card').hidden && w.$('stor-preview-card').hidden && w.dialogs().length === 0);

  // ---- 스캔 ----
  w.$('stor-scan-rules').click();
  await settle();
  check('[스캔] -> storage.scan {scope:rules}', w.count('storage.scan') === 1 && w.last('storage.scan').args.scope === 'rules' && w.last('storage.scan').args.root_path === undefined);
  check('스캔 중: 진행 문구 · [취소] 보임 · 시작 단추 잠김', w.text('stor-progress').indexOf('스캔 중') === 0 && w.$('stor-cancel').hidden === false
    && w.$('stor-scan-rules').disabled && w.$('stor-scan-large').disabled && w.$('stor-scan-folder').disabled, w.text('stor-progress'));
  check('스캔 중: 안내 줄(다른 작업 시작 불가)', w.$('stor-busy').hidden === false && w.text('stor-busy').indexOf('시작할 수 없습니다') > 0);
  state.job = null;
  w.tick();
  await settle();
  check('스캔 끝: 결과 카드, [취소] 숨김, 시작 단추 풀림', w.$('stor-result-card').hidden === false && w.$('stor-cancel').hidden && !w.$('stor-scan-rules').disabled);
  const cats = w.$('stor-cat-body').children.length;
  check('분류 표: 7행 + 쉬운 말 설명', cats === 7 && w.$('stor-cat-body').children.every((tr) => tr.children[3].textContent.length > 10), cats);
  check('분류 표: 시스템이 관리 행에 03 원문 문구', w.$('stor-cat-body').children.find((tr) => tr.dataset.category === 'system_info').textContent.indexOf('PC 가 알아서 관리합니다. 줄이면 메모리 부족이 날 수 있습니다') >= 0);
  check('분류 표: 새로 잰 시스템 값이면 "시간 전 값" 없음(대조군)', w.$('stor-cat-body').children.find((tr) => tr.dataset.category === 'system_info').textContent.indexOf('시간 전 값') < 0);
  const on = checkedIds(w).sort();
  check('미리 체크는 추천된 직접 삭제(1)와 확인된 클라우드(4)뿐', JSON.stringify(on) === JSON.stringify(['1', '4']), on);
  check('격리 이동(2 · 3 · 9)과 실험적 클라우드(5)는 체크 0', ['2', '3', '5', '9'].every((id) => !on.includes(id)));
  check('실험적 클라우드(5): 체크 상자가 아예 없고 "클라우드 카드에서 확인 후 적용" 안내가 붙음(본체가 건너뛰는 항목이므로)',
    rowOf(w, 5).querySelectorAll('input').length === 0 && rowOf(w, 5).textContent.indexOf('실험적 — 아래 클라우드 카드에서 확인 후 적용') >= 0, rowOf(w, 5).textContent);
  check('확인된 클라우드(4)에는 실험적 안내가 없다', rowOf(w, 4).querySelectorAll('input').length === 1 && rowOf(w, 4).textContent.indexOf('실험적 —') < 0);
  check('실험적 클라우드(5)는 선택 목록에 들어갈 수 없다(음성 대조군)', !w.PC.storItems.selected().some((it) => it.id === 5));
  check('시스템(6) · 알 수 없음(7) · 링크(8) 항목은 체크 상자가 없다', ['6', '7', '8'].every((id) => rowOf(w, id) && rowOf(w, id).querySelectorAll('input').length === 0));
  check('작업 폴더(3): .git 안내 문구', rowOf(w, 3).textContent.indexOf('커밋하지 않은 변경이 있는지 pcdeck 은 확인하지 못합니다. 직접 확인하세요') >= 0);
  check('링크 들어 있는 항목(8): 안내', rowOf(w, 8).textContent.indexOf('링크') >= 0 && rowOf(w, 8).textContent.indexOf('선택할 수 없습니다') >= 0);
  check('선택 요약 = 2개 · 34.0 GB', w.text('stor-sel-summary') === '선택 2개 · 총 34.0 GB' && !w.$('stor-preview-btn').disabled, w.text('stor-sel-summary'));
  check('일괄 체크 단추 없음', w.doc.querySelectorAll('button').every((b) => !/전체 선택|모두 선택|모두 체크|전체 체크/.test(b.textContent)));
  check('체크 가능한 모든 상자는 라벨과 연결(aria-describedby)', w.doc.querySelectorAll('input.stor-check').every((c) => c.getAttribute('aria-describedby')));
  // R3-D9: 항목 경로는 루트 기준 짧은 표시(끝 이름이 따로 보이는 조각) — 전체 경로는 title 과 화면 읽기 글자(체크 상자의 이름 = 라벨 글자)
  const ps = (id) => rowOf(w, id).querySelector('span.path-short');
  check('항목 경로(임시 폴더): "%TEMP%\\" + 끝 이름 old-a, title = 전체 경로', ps(1).querySelector('span.path-head').textContent === '%TEMP%\\'
    && ps(1).querySelector('span.path-tail').textContent === 'old-a' && ps(1).getAttribute('title') === 'C:\\Users\\t\\AppData\\Local\\Temp\\old-a', ps(1).textContent);
  check('항목 경로(프로필): "프로필\\.ollama\\" + models · 루트 밖(C:\\pagefile.sys)은 그대로', ps(9).querySelector('span.path-head').textContent === '프로필\\.ollama\\'
    && ps(9).querySelector('span.path-tail').textContent === 'models' && ps(6).querySelector('span.path-head').textContent === 'C:\\' && ps(6).querySelector('span.path-tail').textContent === 'pagefile.sys');
  check('항목 경로: 보이는 조각은 화면 읽기에서 빼고(aria-hidden) 전체 경로를 sr-only 로 — 체크 상자 라벨 안',
    w.$('stor-item-list').querySelectorAll('span.path-short').every((s) => s.querySelector('span.sr-only').textContent === s.getAttribute('title')
      && s.querySelector('span.path-tail').getAttribute('aria-hidden') === 'true')
    && w.$('stor-it-9').parentNode.querySelector('span.sr-only').textContent === 'C:\\Users\\t\\.ollama\\models');
  check('보관함 위치 줄: 아직 고르지 않음(본체 current.value 빈 값)', w.text('q-root').indexOf('아직 고르지 않았습니다') >= 0, w.text('q-root'));

  // ---- 분류 필터 ----
  w.$('stor-cat-body').children.find((tr) => tr.dataset.category === 'work_folder').querySelector('button').click();
  check('분류 이름을 누르면 그 분류만 보임', w.doc.querySelectorAll('li.cand-row').length === 1 && w.$('stor-filter-clear').hidden === false);
  w.$('stor-filter-clear').click();
  check('필터 풀기', w.doc.querySelectorAll('li.cand-row').length === 9);

  // ---- 미리보기 (직접 삭제 1 + 클라우드 4) ----
  state.preview = (a) => previewOf(a, {
    items: a.item_ids.map((id) => id === 1
      ? { item_id: 1, disposition: 'delete_regenerable', reversible: false, same_volume: null, size_bytes: 3 * GIB, warn_ko: ['바로 삭제합니다 — 되돌릴 수 없습니다(프로그램이 다시 만드는 파일입니다).'], warn_codes: ['irreversible'] }
      : { item_id: 4, disposition: 'online_only', reversible: true, same_volume: null, size_bytes: 31 * GIB, warn_ko: ['변경 중인 파일은 내려가지 않을 수 있습니다. 실제로 늘어난 공간은 5분 뒤 다시 재어 알려 드립니다.'], warn_codes: ['cloud_changing'] }),
    totals: { count: 2, bytes: 34 * GIB, irreversible_count: 1, freed_now_bytes: 3 * GIB }, needs_quarantine_root: false, vault_warn_ko: [], token: 'sp1',
  });
  w.$('stor-preview-btn').click();
  await settle();
  check('[정리 미리보기] -> storage.preview {scan_id, item_ids}', JSON.stringify(w.last('storage.preview').args) === JSON.stringify({ scan_id: 41, item_ids: [1, 4] }), JSON.stringify(w.last('storage.preview').args));
  check('미리보기 카드: 처분 · 되돌리기 · 되돌릴 수 없는 수', w.$('stor-preview-card').hidden === false && w.text('stor-preview-body').indexOf('되돌릴 수 없는 항목 1개') >= 0
    && w.text('stor-preview-body').indexOf('바로 삭제') >= 0);
  check('미리보기: 행마다 처분 · 되돌리기 칸', w.$('stor-preview-table').querySelectorAll('tr').length === 3
    && w.text('stor-preview-table').indexOf('되돌릴 수 없음') > 0 && w.text('stor-preview-table').indexOf('다시 내려받을 수 있음') > 0);
  check('미리보기 경로도 짧은 표시(%TEMP%\\old-a, title 전체)', w.$('stor-preview-table').querySelectorAll('span.path-short')
    .some((s) => s.querySelector('span.path-tail').textContent === 'old-a' && s.getAttribute('title') === 'C:\\Users\\t\\AppData\\Local\\Temp\\old-a'));
  check('격리 항목이 없으면 [보관함 위치] 단추 숨김', w.$('stor-prev-root').hidden === true);
  // 미리보기 뒤 체크를 바꾸면 미리보기는 닫힌다
  const box9 = w.$('stor-it-9');
  box9.checked = true;
  box9.dispatchEvent({ type: 'change' });
  check('미리보기를 연 뒤 체크를 바꾸면 미리보기가 닫힘', w.$('stor-preview-card').hidden === true);
  box9.checked = false;
  box9.dispatchEvent({ type: 'change' });
  w.$('stor-preview-btn').click();
  await settle();

  // ---- 확인 대화 ----
  w.$('stor-prev-go').click();
  check('[실행 확인…] -> 대화상자가 DOM 에 생김(1개, 모달)', w.dialogs().length === 1 && w.dialogs()[0].open === true && w.dialogs()[0].parentNode === w.$('stor-dialog-host'));
  const dlg = w.dialogs()[0];
  check('확인 대화: 항목 수 · 총 용량 · 되돌릴 수 없는 항목 수 · 클라우드 안내', dlg.textContent.indexOf('항목 2개') >= 0 && dlg.textContent.indexOf('총 용량 34.0 GB') >= 0
    && dlg.textContent.indexOf('되돌릴 수 없는 항목 1개') >= 0 && dlg.textContent.indexOf('변경 중인 파일은 내려가지 않을 수 있') >= 0, dlg.textContent);
  check('확인 대화에 실험적 클라우드 2차 확인이 없다(그 경로는 도달 불가 · 클라우드 카드에만 있음)', w.$('stor-exp-sure') === null && dlg.textContent.indexOf('실험적') < 0, dlg.textContent);
  const runBtn = dlg.querySelectorAll('button').find((b) => /^실행/.test(b.textContent));
  check('확인 대화: 되돌릴 수 없는 항목이 있으면 [실행] 은 위험 단추', runBtn && runBtn.classList.contains('danger'));
  dlg.querySelectorAll('button').find((b) => b.textContent === '취소').click();
  check('[취소] -> 대화상자가 DOM 에서 빠짐(display:none 이 아니라 제거)', w.dialogs().length === 0 && dlg.isConnected === false && w.$('stor-dialog-host').children.length === 0);
  check('취소하면 storage.execute 를 보내지 않음', w.count('storage.execute') === 0);

  // ---- 실행 ----
  state.execute = (a) => {
    state.job = { job: 'execute', scan_id: 41, bytes_seen: 0, item_count: 1, truncated: false, started_at_ms: 1 };
    state.executeArgs = a;
    return { scan_id: 41 };
  };
  w.$('stor-prev-go').click();
  w.dialogs()[0].querySelectorAll('button').find((b) => /^실행/.test(b.textContent)).click();
  await settle();
  check('[실행] -> storage.execute {token}', JSON.stringify(state.executeArgs) === JSON.stringify({ token: 'sp1' }), JSON.stringify(state.executeArgs));
  check('실행 시작 뒤 대화상자 없음 · 미리보기 카드 닫힘 · 진행 문구', w.dialogs().length === 0 && w.$('stor-preview-card').hidden && w.text('stor-progress').indexOf('정리 실행 중') === 0, w.text('stor-progress'));
  check('실행 중: 두 번째 정리 시작 단추 잠김', w.$('stor-scan-rules').disabled && w.$('stor-preview-btn').disabled);
  state.items[0] = executedRow(state.items[0], { executed_action: 'deleted', result: 'ok', executed_at_ms: 3 });
  state.items[3] = executedRow(state.items[3], { executed_action: 'online_only', result: 'failed', error_detail: 'access_denied', executed_at_ms: 3 });
  state.job = null;
  w.tick();
  await settle();
  check('실행 끝: 결과 카드(완료 1 · 실패 1 · 비운 공간)', w.$('stor-exec-card').hidden === false && w.text('stor-exec-sum').indexOf('처리한 항목 2개 — 완료 1개 · 건너뜀 또는 실패 1개') >= 0
    && w.text('stor-exec-sum').indexOf('바로 삭제한 항목 1개 — 비운 공간 3.0 GB') >= 0, w.text('stor-exec-body'));
  check('실패 항목에 사유 문구', w.text('stor-exec-body').indexOf('권한이 없어 처리하지 못함') >= 0);
  check('실행한 항목은 다시 체크할 수 없다(체크 상자 없음)', rowOf(w, 1).querySelectorAll('input').length === 0 && rowOf(w, 1).textContent.indexOf('결과: 완료') >= 0);
  check('실패 항목 목록 경로도 짧은 표시(프로필\\OneDrive)', w.$('stor-exec-body').querySelectorAll('span.path-short')
    .some((s) => s.querySelector('span.path-head').textContent === '프로필\\' && s.querySelector('span.path-tail').textContent === 'OneDrive'));
  check('실행 결과를 보는 동안에는 빈 목록 안내 없음', w.text('stor-sel-summary').indexOf('방금 정리한') < 0, w.text('stor-sel-summary'));

  // ---- 격리 항목 + 보관함 위치 + 이동식 경고 + 만료 ----
  const b2 = w.$('stor-it-2');
  b2.checked = true;
  b2.dispatchEvent({ type: 'change' });
  let needsRoot = true;
  state.preview = (a) => previewOf(a, {
    items: a.item_ids.map((id) => ({ item_id: id, disposition: 'quarantine', reversible: true, same_volume: needsRoot ? null : false, size_bytes: 2 * GIB, warn_ko: needsRoot ? [] : ['이 드라이브를 분리하면 복원할 수 없습니다. 연결해야 복원됩니다.'], warn_codes: needsRoot ? [] : ['removable'] })),
    totals: { count: a.item_ids.length, bytes: 2 * GIB, irreversible_count: 0, freed_now_bytes: 0 }, needs_quarantine_root: needsRoot,
    vault_warn_ko: needsRoot ? [] : ['이 드라이브를 분리하면 복원할 수 없습니다. 연결해야 복원됩니다.'], vault_warn_codes: needsRoot ? [] : ['removable'], token: 'sp2',
  });
  w.$('stor-preview-btn').click();
  await settle();
  check('보관함 위치 미설정: 오류가 아니라 고르기 안내', w.text('stor-preview-body').indexOf('격리 보관함 위치를 먼저 골라야 합니다') >= 0
    && w.$('stor-prev-go').textContent === '보관함 위치를 고르고 계속' && w.$('stor-prev-root').hidden === false);
  w.$('stor-prev-go').click();
  await settle();
  check('고르기 대화상자: 후보 2개, 아무 것도 미리 고르지 않음', w.dialogs().length === 1 && w.dialogs()[0].querySelectorAll('input').filter((i) => i.type === 'radio').length === 2
    && w.dialogs()[0].querySelectorAll('input').every((i) => !i.checked));
  const rd = w.dialogs()[0];
  const okBtn = rd.querySelectorAll('button').find((b) => b.textContent === '이 위치로 정하기');
  check('고르기: 고르기 전 [이 위치로 정하기] 꺼짐', okBtn.disabled === true);
  const radios = rd.querySelectorAll('input').filter((i) => i.type === 'radio');
  check('고르기: 같은 드라이브 후보에 공간 경고, 이동식 후보에 분리 경고', rd.textContent.indexOf('이 이동은 공간을 즉시 늘리지 않습니다') >= 0 && rd.textContent.indexOf('이 드라이브를 분리하면 복원할 수 없습니다. 연결해야 복원됩니다') >= 0);
  radios[1].checked = true;
  radios[1].dispatchEvent({ type: 'change' });
  check('이동식 후보를 고르면 이해 확인 전까지 [정하기] 꺼짐', okBtn.disabled === true && w.$('stor-root-sure').parentNode.hidden === false);
  const sure = w.$('stor-root-sure');
  sure.checked = true;
  sure.dispatchEvent({ type: 'change' });
  check('이해 확인 뒤 [정하기] 켜짐', okBtn.disabled === false);
  needsRoot = false;
  okBtn.click();
  await settle();
  const cs = w.last('config.set');
  check('config.set quarantine_root + confirm_removable', cs && cs.args.key === 'quarantine_root' && cs.args.value === 'E:\\pcdeck-quarantine' && cs.args.confirm_removable === true, JSON.stringify(cs && cs.args));
  check('위치를 정하면 대화상자가 DOM 에서 빠지고 미리보기를 다시 만든다(4번째 storage.preview)', w.dialogs().length === 0 && w.count('storage.preview') === 4, w.count('storage.preview'));
  check('다시 만든 미리보기: 이동식 경고 · 위치 바꾸기 단추', w.text('stor-preview-body').indexOf('이 드라이브를 분리하면 복원할 수 없습니다') >= 0 && w.$('stor-prev-go').textContent === '실행 확인…');
  w.$('stor-prev-go').click();
  check('확인 대화에도 이동식 경고', w.dialogs().length === 1 && w.dialogs()[0].textContent.indexOf('이 드라이브를 분리하면 복원할 수 없습니다') >= 0);
  state.execute = () => { throw err('PREVIEW_EXPIRED', '미리보기가 만료되었습니다'); };
  w.dialogs()[0].querySelectorAll('button').find((b) => /^실행/.test(b.textContent)).click();
  await settle();
  check('PREVIEW_EXPIRED: 대화상자 닫힘 · 미리보기 닫힘 · 다시 열라는 안내', w.dialogs().length === 0 && w.$('stor-preview-card').hidden && w.text('stor-preview-status').indexOf('다시') > 0, w.text('stor-preview-status'));

  // ---- 작업 중 잠금의 탈출구 ----
  state.items = ITEMS.map((i) => Object.assign({}, i));
  state.busyScan = true;
  w.$('stor-scan-rules').click();
  await settle();
  check('BUSY: 오류 문구를 보이고 단추는 풀려 있다', w.text('stor-scan-status').indexOf('진행 중') >= 0 && !w.$('stor-scan-rules').disabled, w.text('stor-scan-status'));
  state.busyScan = false;
  w.$('stor-scan-rules').click();
  await settle();
  state.statusFails = 3;
  w.tick(); await settle(); w.tick(); await settle(); w.tick(); await settle();
  check('작업 상태를 연달아 못 읽으면 "작업 중" 표시를 스스로 푼다(막다른 길 없음)', !w.$('stor-scan-rules').disabled && w.$('stor-busy').hidden === true && w.text('stor-scan-status').indexOf('읽지 못했습니다') >= 0,
    w.text('stor-scan-status') + '|' + w.$('stor-scan-rules').disabled);
  state.job = null;
  w.$('stor-scan-rules').click();
  await settle();
  w.$('stor-cancel').click();
  await settle();
  const itemsCalls = w.count('storage.items');
  w.tick();
  await settle();
  check('[취소]: storage.cancel -> 끝나면 "스캔을 취소했습니다", 결과를 읽지 않음', w.count('storage.cancel') === 1 && w.text('stor-scan-status') === '스캔을 취소했습니다' && w.count('storage.items') === itemsCalls
    && w.$('stor-result-card').hidden, w.text('stor-scan-status'));

  // ---- 폴더 스캔 · 규칙 저장 · WinDirStat ----
  w.$('stor-scan-folder').click();
  check('[폴더 고르기]: 경로 입력줄이 열림', w.$('stor-folder-row').hidden === false);
  const scansBefore = w.count('storage.scan');
  w.$('stor-folder-go').click();
  await settle();
  check('빈 경로는 스캔을 보내지 않고 안내', w.text('stor-scan-status').indexOf('경로를 적어') > 0 && w.count('storage.scan') === scansBefore, w.text('stor-scan-status'));
  w.$('stor-folder-path').value = '  C:\\Users\\t\\proj  ';
  w.$('stor-folder-go').click();
  await settle();
  check('폴더 스캔: {scope:folder, root_path} (앞뒤 공백 제거)', JSON.stringify(state.lastScan) === JSON.stringify({ scope: 'folder', root_path: 'C:\\Users\\t\\proj' }), JSON.stringify(state.lastScan));
  state.job = { job: 'scan', scan_id: 41, bytes_seen: 1, item_count: 1, truncated: false };
  state.wds = true; // 본체는 상태마다 같은 감지 값을 준다(windirstat_installed · windirstat_available)
  w.tick(); await settle();
  state.job = null;
  w.tick(); await settle();
  check('폴더 스캔 결과: 규칙 저장 줄이 보임(종류 3가지)', w.$('stor-folder-tools').hidden === false && w.$('stor-rule-cat').children.length === 3);
  check('WinDirStat 이 감지되면 버튼이 있다', w.$('stor-tools-wds').children.length === 1 && w.text('stor-tools-wds') === 'WinDirStat 으로 열기', w.text('stor-tools-wds'));
  w.$('stor-rule-cat').value = 'work_folder';
  w.$('stor-rule-save').click();
  await settle();
  check('[이 폴더를 규칙으로 저장] -> storage.rule_add {path, category}', JSON.stringify(w.last('storage.rule_add').args) === JSON.stringify({ path: 'C:\\Users\\t\\proj', category: 'work_folder' }), JSON.stringify(w.last('storage.rule_add').args));
  w.$('stor-scan-rules').click();
  await settle();
  state.wds = false;
  w.tick(); await settle();
  state.job = null;
  w.tick(); await settle();
  check('WinDirStat 이 감지되지 않으면 버튼이 DOM 에 없다', w.$('stor-tools-wds').children.length === 0 && w.doc.querySelectorAll('button').every((b) => b.textContent.indexOf('WinDirStat') < 0));
  check('흐름 끝: 열린 대화상자 0', w.dialogs().length === 0);

  // ---- R3-D9: 정리 직후 다시 [스캔] — 고를 항목이 0개면 "방금 정리한 위치는 비어 있습니다" 안내 ----
  state.items = [ITEMS[5], ITEMS[6]].map((i) => Object.assign({}, i)); // 남은 것은 시스템 · 알 수 없음(표시만)뿐
  w.$('stor-scan-rules').click();
  await settle();
  state.job = null;
  w.tick();
  await settle();
  check('정리 직후 다시 스캔 · 고를 항목 0개: "선택할 항목이 없습니다 — 방금 정리한 위치는 비어 있습니다. … [큰 폴더·파일 찾기] …"',
    w.text('stor-sel-summary') === '선택할 항목이 없습니다 — 방금 정리한 위치는 비어 있습니다. 개발 폴더·큰 파일은 [큰 폴더·파일 찾기] 에서 찾을 수 있습니다'
    && w.$('stor-preview-btn').disabled === true, w.text('stor-sel-summary'));
}

/** 정리를 실행한 적 없는 화면에서 고를 항목 0개 = "방금 정리" 없이 안내(대조군). */
async function emptyHintTests() {
  const state = freshState({ items: [ITEMS[5]].map((i) => Object.assign({}, i)) });
  const w = makeWorld(flowHandlers(state));
  w.PC.storage.start();
  w.PC.storage.refresh();
  await settle();
  w.$('stor-scan-rules').click();
  await settle();
  state.job = null;
  w.tick();
  await settle();
  check('정리한 적 없는 화면 · 고를 항목 0개: "방금 정리" 없이 큰 폴더 찾기 안내(대조군)',
    w.text('stor-sel-summary') === '선택할 항목이 없습니다. 개발 폴더·큰 파일은 [큰 폴더·파일 찾기] 에서 찾을 수 있습니다', w.text('stor-sel-summary'));
}

// =============== 2b. 이 화면이 시작하지 않은 스캔 따라잡기 (결함 1 회귀) ===============
const doneScan = (id) => ({ job: 'scan', scan_id: id, finished_at_ms: 2, outcome: 'done', exec: null, message: null, message_ko: null });
const runningScan = (id) => ({ job: 'scan', scan_id: id, bytes_seen: GIB, item_count: 3, truncated: false, started_at_ms: 1 });
const itemCalls = (w, id) => w.calls.filter((c) => c.cmd === 'storage.items' && c.args.scan_id === id).length;
const freshState = (extra) => Object.assign({ items: ITEMS.map((i) => Object.assign({}, i)), totals: totalsOf, job: null, ledger: [], roots: [], statusFails: 0 }, extra);

async function systemAgeTests() {
  // R3-D8: rules 스캔이 시스템 폴더 합계를 저장값으로 실으면 분류 표의 시스템 행에 "n시간 전 값"
  const items = ITEMS.map((i) => Object.assign({}, i));
  items[5].explanation_ko = 'PC 가 알아서 관리합니다. 크기는 5시간 전에 잰 값입니다(시스템 폴더는 24시간마다 따로 잽니다).';
  items[5].stored_age_hours = 5; // R13 T-B4a: 나이는 본체 숫자 칸에서 읽는다
  const state = freshState({ items: items, last: doneScan(80), scope: 'rules', startedAt: Date.now() });
  const w = makeWorld(flowHandlers(state));
  w.PC.storage.start();
  w.PC.storage.refresh();
  await settle();
  const tr = w.$('stor-cat-body').children.find((r) => r.dataset.category === 'system_info');
  check('분류 표: 저장값으로 실은 시스템 행에 "5시간 전 값"', tr && tr.textContent.indexOf('5시간 전 값') >= 0, tr && tr.textContent);
  const others = w.$('stor-cat-body').children.filter((r) => r.dataset.category !== 'system_info');
  check('분류 표: 다른 분류 행에는 "시간 전 값" 없음', others.every((r) => r.textContent.indexOf('시간 전 값') < 0));
}

async function catchUpTests() {
  // (a) 다리로 시작한 스캔이 진행 중인 것을 보고 -> 끝나면 결과
  let state = freshState({});
  let w = makeWorld(flowHandlers(state));
  w.PC.storage.start();
  w.PC.storage.refresh();
  await settle();
  state.job = runningScan(77);
  state.scope = 'folder';
  await w.PC.storScan.readStatus();
  await settle();
  check('따라잡기: 이 화면이 시작하지 않은 진행 중 스캔을 진행 표시로 채택', w.text('stor-progress').indexOf('스캔 중') === 0 && w.$('stor-cancel').hidden === false
    && w.$('stor-scan-rules').disabled && w.count('storage.scan') === 0, w.text('stor-progress'));
  state.job = null;
  state.last = doneScan(77);
  w.tick();
  await settle();
  check('따라잡기: 끝나면 storage.items {scan_id:77} 로 결과 카드 · 분류 7행', w.$('stor-result-card').hidden === false && w.$('stor-cat-body').children.length === 7 && itemCalls(w, 77) >= 1);
  check('따라잡기: 폴더 스캔(items.scan.scope)이면 폴더 도구 줄이 보임, 경로를 모르니 규칙 저장은 꺼지고 이유를 말함',
    w.$('stor-folder-tools').hidden === false && w.$('stor-rule-save').disabled === true && w.text('stor-tools-status').indexOf('폴더 경로를 알 수 없어') > 0, w.text('stor-tools-status'));
  check('따라잡기: 진행 표시 · 취소 · 작업 중 안내가 풀림', w.text('stor-progress') === '' && w.$('stor-cancel').hidden && w.$('stor-busy').hidden && !w.$('stor-scan-rules').disabled);

  // (b) 너무 빨리 끝나 job 을 못 본 스캔 -> status.last 로 채택, 같은 스캔은 다시 읽지 않음
  state = freshState({ last: doneScan(78), scope: 'rules' });
  w = makeWorld(flowHandlers(state));
  w.PC.storage.start();
  w.PC.storage.refresh();
  await settle();
  check('따라잡기: status.last 의 정상 종료 스캔(78)을 결과로 채택, 폴더 도구 줄은 숨김(rules)', w.$('stor-result-card').hidden === false && itemCalls(w, 78) === 1
    && w.PC.storItems.scanId() === 78 && w.$('stor-folder-tools').hidden === true, itemCalls(w, 78));
  await w.PC.storScan.readStatus();
  await settle();
  check('따라잡기: 같은 스캔을 5초마다 다시 읽지 않음', itemCalls(w, 78) === 1);
  // (c) 더 새 스캔이 끝나면 미리보기를 닫고 그 결과로 바꿈
  state.preview = (a) => previewOf(a, { items: a.item_ids.map((id) => ({ item_id: id, disposition: 'delete_regenerable', reversible: false, same_volume: null, size_bytes: 1, warn_ko: [] })),
    totals: { count: a.item_ids.length, bytes: 1, irreversible_count: a.item_ids.length, freed_now_bytes: 1 }, needs_quarantine_root: false, vault_warn_ko: [], token: 'tk' });
  w.$('stor-preview-btn').click();
  await settle();
  check('따라잡기 준비: 미리보기가 열려 있음', w.$('stor-preview-card').hidden === false);
  state.last = doneScan(79);
  await w.PC.storScan.readStatus();
  await settle();
  check('따라잡기: 더 새 스캔(79)이 끝나면 그 결과로 바꾸고 낡은 미리보기를 닫음', w.PC.storItems.scanId() === 79 && itemCalls(w, 79) === 1 && w.$('stor-preview-card').hidden === true);

  // (d) 취소 · 실패로 끝난 스캔은 채택하지 않는다
  state = freshState({ last: { job: 'scan', scan_id: 90, finished_at_ms: 2, outcome: 'cancelled', exec: null, message: null, message_ko: null } });
  w = makeWorld(flowHandlers(state));
  w.PC.storage.start();
  w.PC.storage.refresh();
  await settle();
  check('따라잡기: 취소로 끝난 마지막 스캔은 결과로 채택하지 않음', w.$('stor-result-card').hidden === true && itemCalls(w, 90) === 0);
  state.job = runningScan(91);
  await w.PC.storScan.readStatus();
  await settle();
  state.job = null;
  state.last = { job: 'scan', scan_id: 91, finished_at_ms: 3, outcome: 'failed', exec: null, message: '디스크를 읽지 못했습니다', message_ko: '디스크를 읽지 못했습니다' };
  w.tick();
  await settle();
  check('따라잡기: 진행 중에 보던 스캔이 실패로 끝나면 결과를 읽지 않고 이유를 말함', w.$('stor-result-card').hidden === true && itemCalls(w, 91) === 0
    && w.text('stor-scan-status').indexOf('끝까지 가지 못했습니다 — 디스크를 읽지 못했습니다') >= 0, w.text('stor-scan-status'));

  // (e) 이 화면이 시작한 폴더 스캔 뒤에 다른 곳의 규칙 스캔을 채택하면 낡은 폴더 경로가 남지 않는다
  state = freshState({});
  w = makeWorld(flowHandlers(state));
  w.PC.storage.start();
  w.PC.storage.refresh();
  await settle();
  w.$('stor-scan-folder').click();
  w.$('stor-folder-path').value = 'C:\\Users\\t\\proj';
  w.$('stor-folder-go').click();
  await settle();
  state.job = null;
  state.last = doneScan(41);
  w.tick();
  await settle();
  check('이 화면이 시작한 폴더 스캔: 도구 줄 + 규칙 저장 켜짐', w.$('stor-folder-tools').hidden === false && w.$('stor-rule-save').disabled === false);
  state.scope = 'rules';
  state.last = doneScan(80);
  await w.PC.storScan.readStatus();
  await settle();
  check('다른 곳의 규칙 스캔(80)을 채택하면 폴더 도구 줄이 숨고 낡은 경로로 규칙을 저장할 수 없음', w.PC.storItems.scanId() === 80 && w.$('stor-folder-tools').hidden === true);
  check('따라잡기 흐름 끝: 열린 대화상자 0', w.dialogs().length === 0);
}

// =============== 3. 격리 보관함 ===============
async function quarantineTests() {
  // 원장 행 모양 = 본체 payload.rs `list` 그대로(`ledger_id`) — R3-D10: 가짜가 `id` 를 줘서 실제와 어긋난 결함을 놓쳤다
  // (본체 행에는 restorable · purgeable 이 늘 있다 — 본체 check::list 규칙대로 적는다)
  const lrow = (p) => {
    const s = shortOf(p.original_path);
    return realRow('quarantine.list', 'rows', Object.assign({
      item_id: p.ledger_id, display_quarantine_path: 'E:\\pcdeck-quarantine\\20261116\\' + p.ledger_id + '\\payload', same_volume: false,
      retention_until_ms: 1702592000000, restored_at_ms: null, restore_path: null, purged_at_ms: null, note: null, detached_ko: null,
      short_original_path: s.short, root_label: s.label, short_restore_path: null,
    }, p));
  };
  const ledger = [
    lrow({ ledger_id: 1, original_path: 'C:\\Users\\t\\프로젝트\\one', is_directory: true, size_bytes: 2 * GIB, state: 'source_removed', moved_at_ms: 1700000000000, volume_attached: true, purge_candidate: true, restorable: true, purgeable: true }),
    lrow({ ledger_id: 2, original_path: 'D:\\gone\\two', is_directory: false, size_bytes: GIB, state: 'source_removed', moved_at_ms: 1700000000001, volume_attached: false, purge_candidate: false, restorable: false, purgeable: false, note: 'hash_mismatch', detached_ko: '보관함 드라이브가 분리되어 있습니다 — 연결하면 복원할 수 있습니다' }),
    lrow({ ledger_id: 3, original_path: 'C:\\a\\three', is_directory: true, size_bytes: GIB, state: 'failed', note: 'partial_copy', moved_at_ms: 1700000000002, volume_attached: true, restorable: false, purgeable: true }),
    lrow({ ledger_id: 4, original_path: 'C:\\a\\four', is_directory: true, size_bytes: GIB, state: 'verified', note: 'source_remove_partial', moved_at_ms: 1700000000003, volume_attached: true, restorable: true, purgeable: false }),
    lrow({ ledger_id: 5, original_path: 'C:\\Users\\t\\five', is_directory: false, size_bytes: GIB, state: 'restored', moved_at_ms: 1700000000004, volume_attached: true, restorable: false, purgeable: false,
      restored_at_ms: 1700000000100, restore_path: 'C:\\Users\\t\\five (복원 1)', short_restore_path: '프로필\\five (복원 1)' }),
    lrow({ ledger_id: 6, original_path: 'C:\\a\\six', is_directory: false, size_bytes: GIB, state: 'source_removed', note: 'hash_mismatch', moved_at_ms: 1700000000005, volume_attached: true, restorable: true, purgeable: true }),
  ];
  const state = { ledger: ledger, items: [], totals: totalsOf, roots: [], job: null, statusFails: 0, root: 'E:\\pcdeck-quarantine' };
  const handlers = flowHandlers(state);
  // 본체 payload.rs `restored`: restore_path 는 늘 복원한 위치이고, 다른 이름이었는지는 renamed 가 말한다
  handlers['quarantine.restore'] = (a) => {
    const row = ledger.find((r) => r.ledger_id === a.ledger_id);
    const renamed = a.ledger_id === 1;
    return real('quarantine.restore', { ledger_id: a.ledger_id, state: 'restored', restore_path: row.original_path + (renamed ? ' (복원 1)' : ''), renamed: renamed, note: null });
  };
  handlers['quarantine.purge_preview'] = (a) => real('quarantine.purge_preview', { count: a.ledger_ids.length, bytes: a.ledger_ids.length * GIB, token: 'pt1', confirm_text: '영구 삭제', confirm_text_ko: '영구 삭제', expires_in_ms: 600000 });
  handlers['quarantine.purge'] = (a) => { if (state.purgeBad) throw err('INVALID_REQUEST', '확인 문구가 맞지 않습니다'); state.purgeArgs = a; return real('quarantine.purge', { purged: 1, partial: 0 }); };
  handlers['quarantine.check'] = () => real('quarantine.check', { missing_file: 1, missing_ledger: 0, hash_mismatch: 2, mismatch_total: 3 });
  const w = makeWorld(handlers);
  w.PC.storage.start();
  w.PC.storage.refresh();
  await settle();
  const row = (id) => w.$('q-body').children.find((tr) => tr.dataset.ledger === String(id));
  const btn = (id, cls) => row(id).querySelectorAll('button').find((b) => b.classList.contains(cls));
  check('보관함: 여섯 행, 지난 기록은 맨 아래', w.$('q-body').children.length === 6 && w.$('q-body').children[5].dataset.ledger === '5', w.$('q-body').children.map((r) => r.dataset.ledger).join(','));
  // 본체의 current 는 객체 {value, …} — 예전 화면은 path·mount 만 읽어 위치를 골라도 "아직 고르지 않았습니다"(대조 스윕에서 찾음)
  check('보관함 위치 줄 = 본체 current.value', w.text('q-root') === '보관함 위치: E:\\pcdeck-quarantine', w.text('q-root'));
  // R3-D9: 원래 경로는 짧게(프로필 기준) — 끝 이름이 따로 보이고 전체 경로는 툴팁·화면 읽기 글자에
  const p1 = row(1).querySelector('span.path-short');
  check('보관함 행 경로: 짧은 표시(프로필\\…) + 끝 이름 조각 + 전체 경로는 title · sr-only',
    p1 && p1.querySelector('span.path-head').textContent === '프로필\\프로젝트\\' && p1.querySelector('span.path-tail').textContent === 'one'
    && p1.getAttribute('title') === 'C:\\Users\\t\\프로젝트\\one' && p1.querySelector('span.sr-only').textContent === 'C:\\Users\\t\\프로젝트\\one'
    && p1.querySelector('span.path-head').getAttribute('aria-hidden') === 'true', p1 && p1.textContent);
  const p2 = row(2).querySelector('span.path-short');
  check('루트 밖(다른 드라이브) 경로는 그대로', p2.querySelector('span.path-head').textContent === 'D:\\gone\\' && p2.querySelector('span.path-tail').textContent === 'two');
  check('복원한 위치도 짧게(전체는 title)', row(5).textContent.indexOf('복원한 위치: ') >= 0
    && row(5).querySelectorAll('span.path-short').some((s) => s.getAttribute('title') === 'C:\\Users\\t\\five (복원 1)' && s.querySelector('span.path-tail').textContent === 'five (복원 1)'));
  check('영구 삭제 후보 배지', row(1).textContent.indexOf('영구 삭제 후보') >= 0 && row(6).textContent.indexOf('영구 삭제 후보') < 0);
  check('분리된 드라이브(2): 03 원문 문구 · [복원] 꺼짐 · 분리됨 배지 · 불일치로 세지 않음', row(2).textContent.indexOf('보관함 드라이브가 분리되어 있습니다 — 연결하면 복원할 수 있습니다') >= 0
    && row(2).querySelectorAll('button').length === 0 && row(2).textContent.indexOf('분리됨') >= 0 && row(2).textContent.indexOf('원장 불일치') < 0
    && !row(2).querySelector('input'));
  check('분리 요약 줄', w.$('q-detached').hidden === false && w.text('q-detached').indexOf('항목 1개') >= 0);
  check('원장 불일치(6): 배지 + 상세 문구, 요약 2건(6 과 불완전 사본 3)', row(6).textContent.indexOf('원장 불일치') >= 0 && row(6).textContent.indexOf('보관함 사본의 내용이 기록과 다릅니다') >= 0
    && w.$('q-mismatch').hidden === false && w.text('q-mismatch').indexOf('2건') >= 0, w.text('q-mismatch'));
  check('불완전한 사본(3): [이 사본 정리] 길, [복원] 없음', !!btn(3, 'q-clean') && !btn(3, 'q-restore'));
  check('원본 일부 남음(4): 안내 + [복원]', row(4).textContent.indexOf('원본 일부가 남아 있습니다') >= 0 && !!btn(4, 'q-restore'));
  check('복원된 기록(5): 단추 없음', row(5).querySelectorAll('button').length === 0);

  btn(1, 'q-restore').click();
  await settle();
  check('[복원] -> quarantine.restore {ledger_id} + 새 이름 안내(renamed)', w.last('quarantine.restore').args.ledger_id === 1 && w.text('q-status').indexOf('덮어쓰지 않고 다른 이름으로 복원했습니다') >= 0, w.text('q-status'));
  // 본체는 원래 자리로 복원해도 restore_path(그 위치)를 준다 — 다른 이름인지는 renamed 로만 판단(대조 스윕에서 찾은 화면 결함)
  btn(4, 'q-restore').click();
  await settle();
  check('[복원] 원래 자리(renamed:false) -> "원래 자리로 복원했습니다"(restore_path 가 있어도 새 이름이라고 하지 않음)',
    w.last('quarantine.restore').args.ledger_id === 4 && w.text('q-status') === '원래 자리로 복원했습니다', w.text('q-status'));

  w.$('q-check').click();
  await settle();
  check('[보관함 점검] -> 건수 문구(자동 변경 없음)', w.text('q-status').indexOf('원장 불일치 3건') >= 0 && w.text('q-status').indexOf('자동으로 고치거나 지우지 않았습니다') >= 0, w.text('q-status'));

  // ---- 영구 삭제 ----
  check('후보가 있으면 [영구 삭제 후보 고르기] 켜짐, 아직 아무것도 고르지 않음', w.$('q-pick-candidates').disabled === false && w.$('q-purge-go').disabled === true);
  w.$('q-pick-candidates').click();
  check('후보 고르기 -> 후보(1)만 체크, [보관함 비우기] 켜짐', w.doc.querySelectorAll('input.q-pick').filter((c) => c.checked).length === 1 && w.$('q-purge-go').disabled === false && w.text('q-sel-summary').indexOf('선택 1개') === 0);
  w.$('q-purge-go').click();
  await settle();
  check('[보관함 비우기] -> purge_preview 후 확인 대화', w.last('quarantine.purge_preview').args.ledger_ids[0] === 1 && w.dialogs().length === 1);
  const pd = w.dialogs()[0];
  const go = pd.querySelectorAll('button').find((b) => b.textContent === '영구 삭제');
  const input = w.$('stor-purge-text');
  check('비우기 대화: 되돌릴 수 없음 · 목록 · 총량 · 문구 입력 전 단추 꺼짐', pd.textContent.indexOf('영구 삭제하면 되돌릴 수 없습니다') >= 0 && pd.textContent.indexOf('총 용량 1.0 GB') >= 0
    && pd.querySelectorAll('span.path-short').some((s) => s.getAttribute('title') === 'C:\\Users\\t\\프로젝트\\one' && s.querySelector('span.path-tail').textContent === 'one') && go.disabled === true);
  input.value = '영구';
  input.dispatchEvent({ type: 'input' });
  check('틀린 문구면 꺼진 채', go.disabled === true);
  input.value = '영구 삭제';
  input.dispatchEvent({ type: 'input' });
  check('"영구 삭제" 를 입력해야 켜짐', go.disabled === false);
  go.click();
  await settle();
  check('quarantine.purge {token, confirm_text:"영구 삭제"}', JSON.stringify(w.last('quarantine.purge').args) === JSON.stringify({ token: 'pt1', confirm_text: '영구 삭제' }), JSON.stringify(w.last('quarantine.purge').args));
  check('비우기 뒤 대화상자가 DOM 에서 빠짐', w.dialogs().length === 0 && w.$('stor-dialog-host').children.length === 0 && w.text('q-status').indexOf('영구 삭제했습니다') === 0, w.text('q-status'));

  // 본체가 문구 불일치를 말하면 대화상자를 열어 둔 채 다시 입력
  state.purgeBad = true;
  btn(3, 'q-clean').click();
  await settle();
  const d2 = w.dialogs()[0];
  w.$('stor-purge-text').value = '영구 삭제';
  w.$('stor-purge-text').dispatchEvent({ type: 'input' });
  d2.querySelectorAll('button').find((b) => b.textContent === '영구 삭제').click();
  await settle();
  check('INVALID_REQUEST(문구 불일치): 대화상자 유지 + 이유 표시', w.dialogs().length === 1 && d2.textContent.indexOf('확인 문구가 맞지 않습니다') >= 0);
  d2.close();
  check('Esc/닫기 -> 대화상자 제거', w.dialogs().length === 0 && d2.isConnected === false);
  check('격리 보관함 흐름 끝: 열린 대화상자 0', w.dialogs().length === 0);
}

// =============== 4. 클라우드 ===============
async function cloudTests() {
  const state = { items: [], totals: totalsOf, ledger: [], roots: [], job: null, statusFails: 0 };
  const handlers = flowHandlers(state);
  handlers['cloud.preview'] = (a) => {
    if (a.path.indexOf('OUTSIDE') >= 0) throw err('NOT_UNDER_ROOT', '루트 밖');
    return real('cloud.preview', { root_id: a.root_id, files_matched: 12, bytes_local: 2 * GIB, skipped_pinned: 3, client_running: true, experimental: a.root_id === 2,
      trust_level: a.root_id === 2 ? 'experimental' : 'verified', warn_ko: ['변경 중인 파일은 내려가지 않을 수 있음'], token: 'ct' + a.root_id, expires_in_ms: 600000 });
  };
  handlers['cloud.apply'] = (a) => {
    if (state.cloudErr) throw state.cloudErr;
    state.applyArgs = a;
    return real('cloud.apply', { action_id: 70 + (a.token === 'ct2' ? 1 : 0), result: 'requested', files_requested: 12, verify_due_at_ms: 300000 });
  };
  // 적용 직후에는 본체가 "아직"(예약 시각 전) 이라고 답한다 - 늘어난 공간은 재어진 뒤에만 보인다(payload.rs cloud_verified 의 세 모양)
  handlers['cloud.verify'] = (a) => (!state.verifyReady ? real('cloud.verify', { result: 'pending', due_at_ms: 300000 }, 0)
    : (a.action_id === 70 ? real('cloud.verify', { verified_freed_bytes: GIB, result: 'verified', message_ko: null }, 2)
      : real('cloud.verify', { verified_freed_bytes: 0, result: 'no_effect', message_ko: '효과 없음' }, 2)));
  const w = makeWorld(handlers);
  w.PC.storage.start();
  await settle();
  check('루트 0개: DOM 에 카드 · 단추 · 입력 없음', w.$('cloud-host').children.length === 0 && w.doc.querySelectorAll('section.cloud-root').length === 0);

  state.roots = [
    { id: 1, provider_key: 'onedrive', display_name: 'OneDrive', display_path: 'C:\\Users\\t\\OneDrive', trust_level: 'verified', client_running: true },
    { id: 2, provider_key: 'other', display_name: 'Dropbox', display_path: 'C:\\Users\\t\\Dropbox', trust_level: 'experimental', client_running: false },
  ];
  await w.PC.cloud.reload();
  await settle();
  check('루트 2개: 카드 1개 + 루트 구역 2개, 설정의 "없음" 줄은 사라짐', !!w.$('cloud-card') && w.doc.querySelectorAll('section.cloud-root').length === 2 && w.$('set-cloud-card').hidden === true);
  check('신뢰 표시: OneDrive 확인됨 · Dropbox 실험적', w.doc.querySelectorAll('section.cloud-root')[0].textContent.indexOf('확인됨') >= 0 && w.doc.querySelectorAll('section.cloud-root')[1].textContent.indexOf('실험적') >= 0);
  check('동기화 앱이 꺼져 있으면 안내', w.doc.querySelectorAll('section.cloud-root')[1].textContent.indexOf('Dropbox 가 꺼져 있어 지금은 공간이 줄지 않습니다 — 켠 뒤 다시 시도하세요') >= 0);
  const sec = (i) => w.doc.querySelectorAll('section.cloud-root')[i];
  const bt = (s, label) => s.querySelectorAll('button').find((b) => b.textContent === label);

  // 루트 밖 경로
  w.$('cloud-path-1').value = 'C:\\OUTSIDE';
  bt(sec(0), '미리보기').click();
  await settle();
  check('NOT_UNDER_ROOT: 쉬운 안내', sec(0).textContent.indexOf('동기화 폴더 안의 경로를 적어 주세요') >= 0);
  w.$('cloud-path-1').value = 'C:\\Users\\t\\OneDrive\\old';
  bt(sec(0), '미리보기').click();
  await settle();
  check('cloud.preview {root_id, path}', JSON.stringify(w.last('cloud.preview').args) === JSON.stringify({ root_id: 1, path: 'C:\\Users\\t\\OneDrive\\old' }), JSON.stringify(w.last('cloud.preview').args));
  check('미리보기: 파일 수 · 로컬 용량 · 항상 유지 건너뜀 · "변경 중인 파일은…" 문구', sec(0).textContent.indexOf('파일 12개 · 이 PC 차지 2.0 GB') >= 0 && sec(0).textContent.indexOf("'항상 유지' 파일 3개는 건너뜁니다") >= 0
    && sec(0).textContent.indexOf('변경 중인 파일은 내려가지 않을 수 있음') >= 0);
  bt(sec(0), '온라인 전용으로 바꾸기').click();
  check('확인 대화(확인된 클라우드: 1단계)', w.dialogs().length === 1);
  w.dialogs()[0].querySelectorAll('button').find((b) => b.textContent === '온라인 전용으로 바꾸기').click();
  await settle();
  check('cloud.apply {token} - 확인됨 클라우드는 confirm_experimental 을 보내지 않음', JSON.stringify(state.applyArgs) === JSON.stringify({ token: 'ct1' }), JSON.stringify(state.applyArgs));
  check('적용 뒤 대화상자 제거 · "요청함" 문구(늘어난 공간을 단정하지 않음)', w.dialogs().length === 0 && w.text('cloud-actions').indexOf('5분 뒤 실제로 늘어난 공간을 재어 알려 드립니다') >= 0
    && w.text('cloud-actions').indexOf('실제로 늘어난 공간 ') < 0, w.text('cloud-actions'));
  state.verifyReady = true;
  await w.PC.cloud.reload();
  await settle();
  check('cloud.verify 결과로만 효과를 말함: "실제로 늘어난 공간 1.0 GB (재어서 확인)"', w.text('cloud-actions').indexOf('실제로 늘어난 공간 1.0 GB (재어서 확인)') >= 0, w.text('cloud-actions'));

  // 실험적 클라우드: 2단계 확인
  w.$('cloud-path-2').value = 'C:\\Users\\t\\Dropbox';
  bt(sec(1), '미리보기').click();
  await settle();
  check('동기화 앱이 꺼져 있으면 [온라인 전용으로 바꾸기] 꺼짐', bt(sec(1), '온라인 전용으로 바꾸기').disabled === true);
  state.roots[1].client_running = true;
  await w.PC.cloud.reload();
  await settle();
  bt(sec(1), '미리보기').click();
  await settle();
  bt(sec(1), '온라인 전용으로 바꾸기').click();
  const first = w.dialogs()[0];
  check('실험적: 1단계 대화에 "계속" 단추', first.querySelectorAll('button').some((b) => b.textContent === '계속') && first.textContent.indexOf('실험적') >= 0);
  first.querySelectorAll('button').find((b) => b.textContent === '계속').click();
  check('실험적: 2단계 대화가 따로 열림(1단계는 제거)', w.dialogs().length === 1 && w.dialogs()[0] !== first && first.isConnected === false && w.dialogs()[0].textContent.indexOf('한 번 더 확인') >= 0);
  w.dialogs()[0].querySelectorAll('button').find((b) => b.textContent === '진행').click();
  await settle();
  check('cloud.apply {token, confirm_experimental:true}', JSON.stringify(state.applyArgs) === JSON.stringify({ token: 'ct2', confirm_experimental: true }), JSON.stringify(state.applyArgs));
  await w.PC.cloud.reload();
  await settle();
  check('재어 보니 0 이면 "효과 없음"', w.text('cloud-actions').indexOf('효과 없음') >= 0, w.text('cloud-actions'));

  // CLIENT_NOT_RUNNING
  w.$('cloud-path-1').value = 'C:\\Users\\t\\OneDrive';
  bt(sec(0), '미리보기').click();
  await settle();
  state.cloudErr = err('CLIENT_NOT_RUNNING', 'OneDrive 가 꺼져 있어 지금은 공간이 줄지 않습니다 — 켠 뒤 다시 시도하세요');
  bt(sec(0), '온라인 전용으로 바꾸기').click();
  w.dialogs()[0].querySelectorAll('button').find((b) => b.textContent === '온라인 전용으로 바꾸기').click();
  await settle();
  check('CLIENT_NOT_RUNNING: 본체 문구 그대로', sec(0).textContent.indexOf('켠 뒤 다시 시도하세요') >= 0 && w.dialogs().length === 0);

  state.roots = [];
  await w.PC.cloud.reload();
  await settle();
  check('루트가 사라지면 카드도 DOM 에서 사라짐', w.$('cloud-host').children.length === 0 && w.$('cloud-card') === null && w.text('set-cloud-none') === '감지된 클라우드 없음');
  check('클라우드 흐름 끝: 열린 대화상자 0', w.dialogs().length === 0);
}

// =============== 4b. [R12-T6] 새 규칙 — 썸네일 캐시(주의) · 충돌 덤프 · 휴지통(위험 I, 경고 창 → confirm_risk → execute(risk_token)) ===============
const R12_ITEMS = [
  { id: 21, category: 'regenerable', display_path: 'C:\\Users\\t\\AppData\\Local\\Microsoft\\Windows\\Explorer\\thumbcache_256.db', size_bytes: GIB / 4, proposed_action: 'delete_regenerable', recommended: true, rule_key: 'thumbcache', explanation_ko: '탐색기가 사진·동영상·문서 미리 보기를 빨리 보이려고 만든 캐시입니다.' },
  { id: 22, category: 'system_info', display_path: 'C:\\Users\\t\\AppData\\Local\\CrashDumps\\app.exe.123.dmp', size_bytes: GIB / 2, proposed_action: 'delete_irreversible', recommended: false, rule_key: 'crashdumps_user', explanation_ko: '프로그램이 비정상 종료될 때 Windows 가 남긴 기록(충돌 덤프)입니다. 되돌릴 수 없습니다.' },
  { id: 23, category: 'system_info', display_path: 'D:\\', size_bytes: 2 * GIB, proposed_action: 'delete_irreversible', recommended: false, rule_key: 'recycle_bin_empty', item_count: 7, explanation_ko: '이 드라이브의 휴지통에 든 지운 파일입니다. 비우면 되돌릴 수 없습니다. 휴지통 항목 7개(스캔 때 확인한 값).' },
  { id: 24, category: 'system_info', display_path: 'C:\\pagefile.sys', size_bytes: 28 * GIB, proposed_action: 'info_only', recommended: false },
].map(itemRow);

async function r12Tests() {
  const M = makeWorld({}).PC.storModel;
  const n = (row) => M.normItem(row);
  check('[R12] 되돌릴 수 없는 항목(delete_irreversible)은 시스템 분류여도 고를 수 있다 · 미리 체크 안 함', n(R12_ITEMS[1]).selectable && n(R12_ITEMS[2]).selectable && !M.preChecked(n(R12_ITEMS[1])) && !M.preChecked(n(R12_ITEMS[2])));
  check('[R12] 그 밖의 시스템 항목(info_only)은 여전히 선택 불가(대조군)', !n(R12_ITEMS[3]).selectable);
  check('[R12] 썸네일 캐시: 본체가 추천이라고 해도 미리 체크 안 함(주의)', n(R12_ITEMS[0]).thumb && !M.preChecked(n(R12_ITEMS[0])));
  check('[R12] 휴지통 판정 = 본체가 준 rule_key · 항목 수 = 본체가 준 item_count(문구를 읽지 않음)', n(R12_ITEMS[2]).recycle && n(R12_ITEMS[2]).recycleItems === 7 && !n(R12_ITEMS[1]).recycle);
  // 추측 제거 대조군: 규칙 이름이 없으면 경로·파일 이름·문구가 휴지통·썸네일처럼 생겨도 그렇게 보지 않는다
  const lookalikeRecycle = n(Object.assign({}, R12_ITEMS[2], { rule_key: null, item_count: null }));
  const lookalikeThumb = n(Object.assign({}, R12_ITEMS[0], { rule_key: null }));
  check('[R12] 대조군: rule_key 가 없으면 드라이브 루트 경로 + "휴지통 항목 7개" 문구여도 휴지통이 아님 · 썸네일 파일 이름이어도 썸네일이 아님',
    !lookalikeRecycle.recycle && lookalikeRecycle.recycleItems === null && !lookalikeThumb.thumb);
  check('[R12] 휴지통인데 item_count 가 없거나 숫자가 아니면 항목 수 null("?" 로 표시) — 문구에서 되살리지 않음',
    n(Object.assign({}, R12_ITEMS[2], { item_count: null })).recycleItems === null && n(Object.assign({}, R12_ITEMS[2], { item_count: '7' })).recycleItems === null
    && n(Object.assign({}, R12_ITEMS[2], { item_count: 0 })).recycleItems === 0);

  const state = { items: R12_ITEMS.map((i) => Object.assign({}, i)), totals: totalsOf, job: null, ledger: [], roots: [], statusFails: 0 };
  const w = makeWorld(flowHandlers(state));
  w.PC.storage.start();
  w.PC.storage.refresh();
  await settle();
  w.$('stor-scan-rules').click();
  await settle();
  state.job = null;
  w.tick();
  await settle();
  check('[R12] 스캔 뒤 미리 체크 0(썸네일·덤프·휴지통 모두)', checkedIds(w).length === 0, checkedIds(w));
  check('[R12] 썸네일 행: "주의 — 미리 고르지 않음" 꼬리표', rowOf(w, 21).textContent.indexOf(KO['tools.ui.storage.caution_tag']) >= 0);
  check('[R12] 덤프·휴지통 행: 체크 상자 + "위험 — 되돌릴 수 없음" · 시스템 관리 안내 줄 없음', [22, 23].every((id) => rowOf(w, id).querySelectorAll('input').length === 1
    && rowOf(w, id).textContent.indexOf(KO['tools.ui.storage.risk_tag']) >= 0 && rowOf(w, id).textContent.indexOf('줄이면 메모리 부족이') < 0));
  check('[R12] 휴지통 행: 드라이브별 크기·항목 수', rowOf(w, 23).textContent.indexOf(fillKo('tools.ui.storage.recycle_drive', { drive: 'D:\\', size: '2.0 GB', n: 7 })) >= 0, rowOf(w, 23).textContent);
  check('[R12] 분류 표의 시스템 행 설명에 "휴지통 비우기와 충돌 덤프만 위험 경고를 거쳐 고를 수 있습니다"', w.$('stor-cat-body').children.find((tr) => tr.dataset.category === 'system_info').textContent.indexOf(KO['tools.ui.storage.system_info_extra']) >= 0);

  ['stor-it-22', 'stor-it-23'].forEach((id) => { const b = w.$(id); b.checked = true; b.dispatchEvent({ type: 'change' }); });
  state.preview = (a) => previewOf(a, {
    items: [
      { item_id: 22, disposition: 'delete_irreversible', reversible: false, same_volume: null, size_bytes: GIB / 2, warn_ko: ['되돌릴 수 없습니다 — 다시 생기지 않는 파일입니다. 실행하려면 경고 창에서 [실행] 을 따로 눌러야 합니다.'] },
      { item_id: 23, disposition: 'delete_irreversible', reversible: false, same_volume: null, size_bytes: 2 * GIB, warn_ko: ['비우기 직전에 이 드라이브 휴지통을 다시 확인해, 그 사이 늘었으면 비우지 않습니다.'] },
    ],
    totals: { count: 2, bytes: 2.5 * GIB, irreversible_count: 2, freed_now_bytes: 2.5 * GIB }, needs_quarantine_root: false, vault_warn_ko: [], token: 'sp9',
  });
  w.$('stor-preview-btn').click();
  await settle();
  check('[R12] 미리보기: 처분 "바로 삭제(되돌릴 수 없음)" · 되돌릴 수 없는 항목 2개', w.text('stor-preview-table').indexOf(KO['tools.ui.storage.action_irreversible']) >= 0 && w.text('stor-preview-body').indexOf('되돌릴 수 없는 항목 2개') >= 0);
  // [R13 T-A1b] 화면 언어가 바뀌면 스캔 결과 표·열린 미리보기가 다시 시작 없이 새 언어로 다시 그려진다(문구 표 키로 말하는 줄) — 본체 storage.* 호출 0, 체크 그대로
  // [R13 T-F 5] 응답 글자(짧은 경로 앞머리·항목 설명)를 새 언어로 받으려고 같은 스캔의 항목을 한 번 다시 읽는다(storage.items — 읽기뿐). 그 밖의 storage.* 는 0
  let callsBefore = w.calls.filter((c) => /^storage\./.test(c.cmd) && c.cmd !== 'storage.items').length;
  await switchLang(w, 'en');
  check('[R13 T-A1b] 언어 바뀜(en) → 항목 행의 꼬리표·휴지통 줄 · 미리보기 처분이 영어로 · 항목 다시 읽기 외 storage.* 호출 0 · 체크 유지',
    rowOf(w, 21).textContent.indexOf(EN['tools.ui.storage.caution_tag']) >= 0 && rowOf(w, 22).textContent.indexOf(EN['tools.ui.storage.risk_tag']) >= 0
    && rowOf(w, 23).textContent.indexOf(fillEn('tools.ui.storage.recycle_drive', { drive: 'D:\\', size: '2.0 GB', n: 7 })) >= 0
    && w.text('stor-preview-table').indexOf(EN['tools.ui.storage.action_irreversible']) >= 0 && w.text('stor-preview-table').indexOf(KO['tools.ui.storage.action_irreversible']) < 0
    && w.calls.filter((c) => /^storage\./.test(c.cmd) && c.cmd !== 'storage.items').length === callsBefore && w.$('stor-it-22').checked && w.$('stor-it-23').checked,
    [rowOf(w, 21).textContent, w.text('stor-preview-table')]);
  check('[R13 T-A1b] 언어 바뀜 뒤 저장공간 화면에 키 꼴 글자 0 · 찾지 못한 키 0', !/\b(?:winset|memory|i18n|tools)\.[a-z0-9_]+(?:\.[a-z0-9_]+)*\b/.test(w.text('panel-storage')) && w.PC.t.missing().length === 0,
    [(w.text('panel-storage') || '').match(/\b(?:winset|memory|i18n|tools)\.[a-z0-9_.]+/), w.PC.t.missing()]);
  await switchLang(w, 'ko');
  check('[R13 T-A1b] 다시 한국어 → 꼬리표·미리보기 처분이 한국어로', rowOf(w, 21).textContent.indexOf(KO['tools.ui.storage.caution_tag']) >= 0 && w.text('stor-preview-table').indexOf(KO['tools.ui.storage.action_irreversible']) >= 0);
  w.handlers['storage.confirm_risk'] = (a) => { state.riskArgs = a; return { risk_token: 'rk1' }; };
  state.execute = (a) => { state.executeArgs = a; state.job = { job: 'execute', scan_id: 41, bytes_seen: 0, item_count: 2, truncated: false, started_at_ms: 1 }; return { scan_id: 41 }; };
  const openWarn = async () => {
    w.$('stor-prev-go').click();
    w.dialogs()[0].querySelectorAll('button').find((b) => /^실행/.test(b.textContent)).click();
    await settle();
  };
  await openWarn();
  let dlg = w.doc.querySelectorAll('dialog')[0];
  check('[R12] 확인 대화 [실행] → 위험 경고 창(R9) · 처음 초점 [취소] · "되돌릴 수 없습니다" · 휴지통·덤프 문구', !!dlg && dlg.textContent.indexOf(KO['winset.warn.title']) >= 0
    && w.doc.activeElement.textContent === KO['winset.warn.button_cancel'] && dlg.textContent.indexOf(KO['winset.warn.irreversible_first_line']) >= 0
    && dlg.textContent.indexOf(KO['tools.ui.storage.warn_recycle']) >= 0 && dlg.textContent.indexOf(KO['tools.ui.storage.warn_dump']) >= 0
    && dlg.textContent.indexOf(fillKo('tools.ui.storage.recycle_name', { drive: 'D:\\' })) >= 0, dlg && dlg.textContent);
  dlg.querySelectorAll('button').find((b) => b.textContent === KO['winset.warn.button_cancel']).click();
  await settle();
  check('[R12] 경고 창 [취소] → confirm_risk 0 · execute 0(IPC 0) · 창 0', w.count('storage.confirm_risk') === 0 && w.count('storage.execute') === 0 && w.doc.querySelectorAll('dialog').length === 0);
  await openWarn();
  w.doc.querySelectorAll('dialog')[0].querySelectorAll('button').find((b) => b.textContent === KO['winset.warn.button_run']).click();
  await settle();
  check('[R12] 경고 창 [실행] → storage.confirm_risk {token} → storage.execute {token, risk_token}', JSON.stringify(state.riskArgs) === '{"token":"sp9"}' && JSON.stringify(state.executeArgs) === JSON.stringify({ token: 'sp9', risk_token: 'rk1' }), JSON.stringify(state.executeArgs));
  // 실행 끝 — storage.status last.exec 의 남은 크기·건너뛴 수가 결과에
  state.items[1] = executedRow(state.items[1], { executed_action: 'deleted', result: 'ok', executed_at_ms: 3 });
  state.items[2] = executedRow(state.items[2], { executed_action: 'deleted', result: 'ok', executed_at_ms: 3 });
  const last = real('storage.status').last || { job: 'execute', scan_id: 41, finished_at_ms: 4, outcome: 'done', exec: null, message: null, message_ko: null };
  state.last = Object.assign({}, last, { job: 'execute', scan_id: 41, outcome: 'done', exec: Object.assign({}, (real('storage.status').last || {}).exec || {}, { ok_count: 2, locked_count: 3, changed_count: 0, failed_count: 0, skipped_count: 0, refused_count: 0, bytes_total: 2.5 * GIB, recycle_remaining_bytes: GIB / 2 }) });
  state.job = null;
  w.tick();
  await settle();
  check('[R12] 결과: 휴지통에 남은 크기(last.exec.recycle_remaining_bytes) · 쓰는 중이라 건너뛴 항목 수(locked_count)', w.text('stor-exec-recycle') === fillKo('tools.ui.storage.recycle_remaining', { size: '512.0 MB' })
    && w.text('stor-exec-locked') === fillKo('tools.ui.storage.locked_skipped', { n: 3 }), w.text('stor-exec-body'));
  callsBefore = w.calls.filter((c) => /^storage\./.test(c.cmd) && c.cmd !== 'storage.items').length;
  const itemReadsBefore = w.count('storage.items');
  await switchLang(w, 'en');
  // [R13 T-F 5] 언어가 바뀌면 같은 스캔의 항목을 한 번 다시 읽는다(짧은 경로 앞머리·설명은 응답 글자라 코드 칸이 없다) — 읽기뿐이고, 쓰는 명령·새 스캔은 0
  check('[R13 T-A1b] 언어 바뀜(en) → 실행 결과의 휴지통·건너뜀 줄이 영어로 · 항목 다시 읽기 1회 외 storage.* 호출 0', w.text('stor-exec-recycle') === fillEn('tools.ui.storage.recycle_remaining', { size: '512.0 MB' })
    && w.text('stor-exec-locked') === fillEn('tools.ui.storage.locked_skipped', { n: 3 }) && w.calls.filter((c) => /^storage\./.test(c.cmd) && c.cmd !== 'storage.items').length === callsBefore
    && w.count('storage.items') === itemReadsBefore + 1, [w.text('stor-exec-body'), w.count('storage.items') - itemReadsBefore]);
  await switchLang(w, 'ko');
  check('[R13 T-A1b] 다시 한국어 → 실행 결과 줄이 한국어로', w.text('stor-exec-recycle') === fillKo('tools.ui.storage.recycle_remaining', { size: '512.0 MB' }), w.text('stor-exec-body'));

  // 휴지통이 미리보기보다 늘었다 → PREVIEW_EXPIRED("휴지통 내용이 바뀌었습니다 — 다시 확인하세요")
  state.items = R12_ITEMS.map((i) => Object.assign({}, i));
  state.last = null;
  w.$('stor-scan-rules').click();
  await settle();
  state.job = null;
  w.tick();
  await settle();
  const b23 = w.$('stor-it-23');
  b23.checked = true;
  b23.dispatchEvent({ type: 'change' });
  w.$('stor-preview-btn').click();
  await settle();
  state.execute = () => { throw err('PREVIEW_EXPIRED', '휴지통 내용이 바뀌었습니다 — 다시 확인하세요'); };
  await openWarn();
  w.doc.querySelectorAll('dialog')[0].querySelectorAll('button').find((b) => b.textContent === KO['winset.warn.button_run']).click();
  await settle();
  check('[R12] 휴지통 PREVIEW_EXPIRED → "휴지통 내용이 바뀌었습니다 — 다시 확인하세요" · 미리보기 닫힘', w.text('stor-preview-status').indexOf(KO['tools.ui.storage.recycle_expired']) === 0 && w.$('stor-preview-card').hidden, w.text('stor-preview-status'));
  check('[R12] 흐름 끝: 열린 대화상자 0', w.doc.querySelectorAll('dialog').length === 0);
}

// =============== 5. 가짜 응답 모양 = 본체 응답 모양 (R3-D10 유형 스윕) ===============
function shapeChecks() {
  const rep = shapes.report();
  if (process.env.PCDECK_SHAPE_DUMP === '1') console.log('SHAPE-DUMP ' + JSON.stringify(rep));
  rep.forEach(([cmd, e]) => {
    if (!e.covered) {
      // 본체 응답 함수 밖 명령(config.set = R1 설정 묶음)은 모양 파일에 없다 — 대조 대상 아님으로만 적는다
      console.log('INFO 모양 대조 대상 아님: ' + cmd + ' (' + e.calls + '회)');
      return;
    }
    check('가짜 응답 모양 = 본체 응답(' + cmd + ', ' + e.calls + '회)', e.bad.length === 0, e.bad.join(' | '));
  });
  const used = new Set(rep.map((r) => r[0]));
  const ui = ['storage.status', 'storage.items', 'storage.scan', 'storage.cancel', 'storage.preview', 'storage.execute', 'storage.rule_add',
    'quarantine.list', 'quarantine.roots', 'quarantine.restore', 'quarantine.purge_preview', 'quarantine.purge', 'quarantine.check',
    'cloud.roots', 'cloud.preview', 'cloud.apply', 'cloud.verify'];
  check('화면이 쓰는 본체 명령 ' + ui.length + '개가 모두 모양 대조를 거침', ui.every((c) => used.has(c) && Array.isArray(SHAPES[c])), ui.filter((c) => !used.has(c)));
}

if (process.argv[3] === '--dump-text') {
  // 고정 문구 사전을 JSON 한 줄로 내보낸다(dash_storage.py 의 정적 대조가 읽는다). R13 T-B3: 글자는 문구 표(한국어)에서 찾아 풀어 낸다 — getter 라 JSON 이 읽을 때 지금 언어로 채운다.
  (async () => {
    const w = makeWorld({});
    await w.PC.t.ready();
    const T = JSON.parse(JSON.stringify(w.PC.storText));
    T.CLOUD_OFF_SAMPLE = w.PC.storText.cloudOff('OneDrive');
    console.log(JSON.stringify(T));
    process.exit(0);
  })();
  return;
}

// =============== [R13 T-B3] 한·영 렌더 ===============
// 영어 화면에 키 꼴 글자 0 · 한글 0(시험 자료 — 가짜 응답의 경로·본체 설명 문구 — 제외) · PC.t.missing() 0 · 언어를 바꿔도 본체 호출 0.
async function langTests() {
  const FIXTURE = /프로필|프로젝트|복원 1|임시 파일입니다|빌드 산출물|git 작업 폴더|클라우드에 있는 파일|클라우드 사본|이 이동은|바로 삭제합니다|변경 중인 파일은 내려가지 않을 수 있습니다/;
  const scanEn = (label, w) => {
    const r = scan(w.doc, { englishMode: true, allowHangul: (txt) => FIXTURE.test(txt) });
    check('[R13 T-B3] 영어: ' + label + ' — 키 꼴 글자 0', r.keyLike.length === 0, r.keyLike.slice(0, 3));
    check('[R13 T-B3] 영어: ' + label + ' — 한글 0(시험 자료 제외)', r.hangul.length === 0, r.hangul.slice(0, 4));
  };
  const lrow = (p) => {
    const s = shortOf(p.original_path);
    return realRow('quarantine.list', 'rows', Object.assign({
      item_id: p.ledger_id, display_quarantine_path: 'E:\\pcdeck-quarantine\\20261116\\' + p.ledger_id + '\\payload', same_volume: false,
      retention_until_ms: 1702592000000, restored_at_ms: null, restore_path: null, purged_at_ms: null, note: null, detached_ko: null,
      short_original_path: s.short, root_label: s.label, short_restore_path: null,
    }, p));
  };
  const ledger = [
    lrow({ ledger_id: 1, original_path: 'C:\\Users\\t\\프로젝트\\one', is_directory: true, size_bytes: 2 * GIB, state: 'source_removed', moved_at_ms: 1700000000000, volume_attached: true, purge_candidate: true, restorable: true, purgeable: true }),
    lrow({ ledger_id: 2, original_path: 'D:\\gone\\two', is_directory: false, size_bytes: GIB, state: 'source_removed', moved_at_ms: 1700000000001, volume_attached: false, purge_candidate: false, restorable: false, purgeable: false, note: 'hash_mismatch' }),
    lrow({ ledger_id: 3, original_path: 'C:\\a\\three', is_directory: true, size_bytes: GIB, state: 'failed', note: 'partial_copy', moved_at_ms: 1700000000002, volume_attached: true, restorable: false, purgeable: true }),
    lrow({ ledger_id: 4, original_path: 'C:\\a\\four', is_directory: true, size_bytes: GIB, state: 'verified', note: 'source_remove_partial', moved_at_ms: 1700000000003, volume_attached: true, restorable: true, purgeable: false }),
    lrow({ ledger_id: 5, original_path: 'C:\\Users\\t\\five', is_directory: false, size_bytes: GIB, state: 'restored', moved_at_ms: 1700000000004, volume_attached: true, restorable: false, purgeable: false,
      restored_at_ms: 1700000000100, restore_path: 'C:\\Users\\t\\five (복원 1)', short_restore_path: '프로필\\five (복원 1)' }),
    lrow({ ledger_id: 6, original_path: 'C:\\a\\six', is_directory: false, size_bytes: GIB, state: 'source_removed', note: 'hash_mismatch', moved_at_ms: 1700000000005, volume_attached: true, restorable: true, purgeable: true }),
  ];
  const state = { items: ITEMS.map((i) => Object.assign({}, i)), totals: totalsOf, job: null, ledger: ledger, statusFails: 0, root: 'E:\\pcdeck-quarantine', wds: true,
    roots: [
      { id: 1, provider_key: 'onedrive', display_name: 'OneDrive', display_path: 'C:\\Users\\t\\OneDrive', trust_level: 'verified', client_running: true },
      { id: 2, provider_key: 'other', display_name: 'Dropbox', display_path: 'C:\\Users\\t\\Dropbox', trust_level: 'experimental', client_running: false },
      { id: 3, provider_key: 'other', display_name: 'MEGA', display_path: 'C:\\Users\\t\\MEGA', trust_level: 'experimental', client_running: true },
    ] };
  const handlers = flowHandlers(state);
  handlers['quarantine.restore'] = (a) => real('quarantine.restore', { ledger_id: a.ledger_id, state: 'restored', restore_path: 'C:\\a\\x (복원 1)', renamed: a.ledger_id === 1, note: null });
  handlers['quarantine.purge_preview'] = (a) => real('quarantine.purge_preview', { count: a.ledger_ids.length, bytes: a.ledger_ids.length * GIB, token: 'pt1', confirm_text: 'Permanent deletion', confirm_text_ko: '영구 삭제', expires_in_ms: 600000 });
  handlers['quarantine.purge'] = (a) => { state.purgeArgs = a; return real('quarantine.purge', { purged: 1, partial: 0 }); };
  handlers['quarantine.check'] = () => real('quarantine.check', { missing_file: 1, missing_ledger: 0, hash_mismatch: 2, mismatch_total: 3 });
  handlers['cloud.preview'] = (a) => real('cloud.preview', { root_id: a.root_id, files_matched: 12, bytes_local: 2 * GIB, skipped_pinned: 3, client_running: true, experimental: a.root_id >= 2,
    trust_level: a.root_id >= 2 ? 'experimental' : 'verified', warn_ko: [], token: 'ct' + a.root_id, expires_in_ms: 600000 });
  const w = makeWorld(handlers);
  w.PC.storage.start();
  w.PC.storage.refresh();
  await settle();
  w.$('stor-scan-rules').click();
  await settle();
  state.job = null;
  w.tick();
  await settle();
  state.preview = (a) => previewOf(a, {
    items: a.item_ids.map((id) => (id === 1
      ? { item_id: 1, disposition: 'delete_regenerable', reversible: false, same_volume: null, size_bytes: 3 * GIB, warn_ko: ['바로 삭제합니다 — 되돌릴 수 없습니다.'] }
      : { item_id: 4, disposition: 'online_only', reversible: true, same_volume: null, size_bytes: 31 * GIB, warn_ko: [] })),
    totals: { count: 2, bytes: 34 * GIB, irreversible_count: 1, freed_now_bytes: 3 * GIB }, needs_quarantine_root: false, vault_warn_ko: [], token: 'sp1',
  });
  w.$('stor-preview-btn').click();
  await settle();
  await w.PC.cloud.reload();
  await settle();
  const nonTable = () => w.calls.filter((c) => c.cmd !== 'i18n.table');
  const callsBefore = nonTable().length;
  await switchLang(w, 'en');
  scanEn('저장공간 탭(추세·스캔·분류 표·항목 목록·미리보기·격리 보관함 표·클라우드 카드)', w);
  scanEn('설정 탭의 클라우드 한 줄', { doc: { documentElement: w.$('panel-settings') } });
  // [R13 T-F 5] 응답 글자(짧은 경로 앞머리 "프로필\" ↔ "Profile\"·항목 설명)는 코드 칸이 없어 언어가 바뀌면 다시 읽는다 — 읽기 명령만, 한 번씩(쓰기·새 스캔·미리보기 0)
  const afterCalls = nonTable().slice(callsBefore).map((c) => c.cmd).sort();
  check('[R13 T-F 5] 영어: 언어를 바꾸면 항목·보관함 목록·위치를 한 번씩 다시 읽고(읽기만) 쓰는 명령·새 스캔은 0',
    JSON.stringify(afterCalls) === JSON.stringify(['quarantine.list', 'quarantine.roots', 'storage.items']), afterCalls);
  check('[R13 T-B3] 영어: 추세 · 분류 · 합계 줄', w.text('stor-trend') === 'Last 7 days: -38.0 GB' && w.text('stor-sel-summary') === 'Selected: 2 · 34.0 GB total'
    && w.$('stor-cat-body').children[0].textContent.indexOf('Recreated by apps') >= 0, [w.text('stor-trend'), w.text('stor-sel-summary')]);
  // 확인 대화 · 보관함 위치 · 영구 삭제 · 클라우드 확인
  w.$('stor-prev-go').click();
  await settle();
  scanEn('정리 확인 대화', w);
  check('[R13 T-B3] 영어: 확인 대화 제목 · 되돌릴 수 없는 항목 줄', w.dialogs().length === 1 && w.dialogs()[0].textContent.indexOf('Run the cleanup?') >= 0 && w.dialogs()[0].textContent.indexOf('Items that cannot be undone: 1') >= 0, w.dialogs().length && w.dialogs()[0].textContent);
  w.dialogs().forEach((d) => d.close());
  const choosing = w.PC.storRoot.choose();
  await settle();
  scanEn('보관함 위치 고르기 대화(이동식 확인 포함)', w);
  w.dialogs().forEach((d) => d.close());
  await choosing;
  w.$('q-pick-candidates').click();
  w.$('q-purge-go').click();
  await settle();
  check('[R13 T-B3] (전제) 비우기 대화가 열렸다', w.dialogs().length === 1, [w.dialogs().length, w.$('q-purge-go').disabled, w.$('q-pick-candidates').disabled, w.text('q-status')]);
  scanEn('보관함 비우기 대화', w);
  const pd = w.dialogs()[0];
  check('[R13 T-B3] 영어: 확인 문구는 본체가 준 영어 문구(confirm_text)를 입력', (() => {
    const go = pd.querySelectorAll('button').find((b) => b.textContent === 'Permanent deletion');
    w.$('stor-purge-text').value = 'Permanent deletion';
    w.$('stor-purge-text').dispatchEvent({ type: 'input' });
    return !!go && go.disabled === false && pd.textContent.indexOf("'Permanent deletion'") >= 0;
  })());
  pd.querySelectorAll('button').find((b) => b.textContent === 'Permanent deletion').click();
  await settle();
  check('[R13 T-B4a] 영어: quarantine.purge confirm_text = 사용자가 입력한 지금 언어 문구(본체가 그 언어 또는 한국어 원문으로 받는다)', state.purgeArgs && state.purgeArgs.confirm_text === 'Permanent deletion', JSON.stringify(state.purgeArgs));
  scanEn('비운 뒤 상태 줄', w);
  w.$('q-check').click();
  await settle();
  check('[R13 T-B3] 영어: 점검 한 줄', w.text('q-status').indexOf('Ledger mismatches: 3') === 0 && w.text('q-status').indexOf('Vault file missing: 1') > 0, w.text('q-status'));
  const sec = (i) => w.doc.querySelectorAll('section.cloud-root')[i];
  sec(2).querySelectorAll('button').find((b) => b.textContent === 'Preview').click();
  await settle();
  sec(2).querySelectorAll('button').find((b) => b.textContent === 'Make online-only').click();
  await settle();
  scanEn('클라우드 확인 대화(실험적 1단계)', w);
  w.dialogs()[0].querySelectorAll('button').find((b) => b.textContent === 'Continue').click();
  await settle();
  scanEn('클라우드 확인 대화(실험적 2단계)', w);
  w.dialogs().forEach((d) => d.close());
  check('[R13 T-B3] 영어: PC.t.missing() 0', w.PC.t.missing().length === 0, w.PC.t.missing());
  await switchLang(w, 'ko');
  check('[R13 T-B3] 다시 한국어 → 추세 · 분류 · 격리 보관함 표', w.text('stor-trend') === '지난 7일 -38.0 GB' && w.$('stor-cat-body').children[0].textContent.indexOf('재생성 가능') >= 0 && w.text('q-root') === '보관함 위치: E:\\pcdeck-quarantine', w.text('q-root'));
}

// =============== [R13 T-F 5] 언어를 바꾸면 응답 글자가 이전 언어로 남지 않는다 ===============
// 본체 응답의 글자 칸(짧은 경로 앞머리 "프로필\" ↔ "Profile\"·항목 설명)은 받은 시점의 언어로 굳는다. 코드 칸이 있으면(경고 `warn_codes`) 코드로 표에서 다시 풀고,
// 없으면(경로 앞머리·설명·보관함 목록) 같은 요청을 한 번 다시 보낸다. 가짜 본체는 지금 언어(lang)로 글자를 만들어 준다.
async function langReloadTests() {
  const lrow = (p) => {
    const s = shortOf(p.original_path);
    return realRow('quarantine.list', 'rows', Object.assign({
      item_id: p.ledger_id, display_quarantine_path: 'E:\\pcdeck-quarantine\\20261116\\' + p.ledger_id + '\\payload', same_volume: false,
      retention_until_ms: 1702592000000, restored_at_ms: null, restore_path: null, purged_at_ms: null, note: null, detached_ko: null,
      short_original_path: s.short, root_label: s.label, short_restore_path: null,
    }, p));
  };
  const state = { items: ITEMS.map((i) => Object.assign({}, i)), totals: totalsOf, job: null, statusFails: 0, root: 'E:\\pcdeck-quarantine', wds: true, roots: [],
    ledger: [lrow({ ledger_id: 1, original_path: 'C:\\Users\\t\\five', is_directory: false, size_bytes: 4096, state: 'source_removed', moved_at_ms: 1700000000000, volume_attached: true, purge_candidate: false, restorable: true, purgeable: true })] };
  const handlers = flowHandlers(state);
  let lang = 'ko';
  const label = () => (lang === 'en' ? 'Profile' : '프로필');
  const relabel = (s) => (typeof s === 'string' ? s.replace(/^(프로필|Profile)(?=\\)/, label()) : s);
  const baseItems = handlers['storage.items'];
  handlers['storage.items'] = (a) => {
    const r = baseItems(a);
    if (a.scan_id === 0) return r;
    r.items.forEach((it) => { it.short_path = relabel(it.short_path); it.explanation = lang === 'en' ? 'Explained in English' : '한국어 설명'; });
    return r;
  };
  const baseList = handlers['quarantine.list'];
  handlers['quarantine.list'] = (a) => {
    const r = baseList(a);
    r.rows.forEach((x) => { x.short_original_path = relabel(x.short_original_path); });
    return r;
  };
  const warnText = () => (lang === 'en' ? EN['storage.warn.irreversible'] : KO['storage.warn.irreversible']);
  state.preview = (a) => previewOf(a, {
    items: a.item_ids.map((id) => (id === 1
      ? { item_id: 1, disposition: 'delete_regenerable', reversible: false, same_volume: null, size_bytes: 3 * GIB, warn: [warnText()], warn_codes: ['irreversible'] }
      : { item_id: 4, disposition: 'online_only', reversible: true, same_volume: null, size_bytes: 0, warn: [], warn_codes: [] })),
    totals: { count: 2, bytes: 3 * GIB, irreversible_count: 1, freed_now_bytes: 0 }, needs_quarantine_root: false, vault_warn: [], vault_warn_codes: [], token: 'sp1',
  });
  const w = makeWorld(handlers);
  const sw = async (l) => { lang = l; await switchLang(w, l); };
  w.PC.storage.start();
  w.PC.storage.refresh();
  await settle();
  w.$('stor-scan-rules').click();
  await settle();
  state.job = null;
  w.tick();
  await settle();
  w.$('stor-preview-btn').click();
  await settle();
  const list = () => w.text('stor-item-list');
  const prev = () => w.text('stor-preview-body');
  const quar = () => w.text('q-body');
  check('[R13 T-F 5] 한국어: 항목 경로 앞머리 "프로필\\"·설명·미리보기 경고·보관함 경로', list().indexOf('프로필\\OneDrive') >= 0 && list().indexOf('한국어 설명') >= 0
    && prev().indexOf(KO['storage.warn.irreversible']) >= 0 && quar().indexOf('프로필\\five') >= 0, [list().slice(0, 200), prev().slice(0, 200)]);
  const sel = w.text('stor-sel-summary');
  const previewCalls = w.count('storage.preview');
  const scanCalls = w.count('storage.scan');
  await sw('en');
  check('[R13 T-F 5] 영어: 항목 경로 앞머리 "Profile\\"·설명이 새 언어로(옛 "프로필\\"·한국어 설명이 남지 않는다)', list().indexOf('Profile\\OneDrive') >= 0 && list().indexOf('Explained in English') >= 0
    && list().indexOf('프로필') < 0 && list().indexOf('한국어 설명') < 0, [list().slice(0, 240)]);
  check('[R13 T-F 5] 영어: 열어 둔 미리보기의 경고 칸이 코드(warn_codes)로 다시 풀려 영어(미리보기를 다시 만들지 않는다 · 토큰 그대로)',
    prev().indexOf(EN['storage.warn.irreversible']) >= 0 && prev().indexOf(KO['storage.warn.irreversible']) < 0 && w.count('storage.preview') === previewCalls, [prev().slice(0, 300), w.count('storage.preview')]);
  check('[R13 T-F 5] 영어: 미리보기의 경로 앞머리도 새 언어', prev().indexOf('Profile\\OneDrive') >= 0 && prev().indexOf('프로필') < 0, prev().slice(0, 300));
  check('[R13 T-F 5] 영어: 격리 보관함 표의 경로 앞머리가 새 언어', quar().indexOf('Profile\\five') >= 0 && quar().indexOf('프로필') < 0, quar().slice(0, 200));
  check('[R13 T-F 5] 영어: 체크·선택 합계는 그대로 · 새 스캔·미리보기 요청 0', w.text('stor-sel-summary').replace(/[^0-9]/g, '') === sel.replace(/[^0-9]/g, '') && w.count('storage.scan') === scanCalls && w.count('storage.execute') === 0
    && w.count('storage.preview') === previewCalls, [sel, w.text('stor-sel-summary')]);
  await sw('ko');
  check('[R13 T-F 5] 다시 한국어: 모두 한국어로 돌아온다', list().indexOf('프로필\\OneDrive') >= 0 && list().indexOf('Profile') < 0 && prev().indexOf(KO['storage.warn.irreversible']) >= 0
    && quar().indexOf('프로필\\five') >= 0 && quar().indexOf('Profile') < 0, [list().slice(0, 200), prev().slice(0, 200)]);
  // 경고 코드 → 표 키 대응(미리보기 경고 · 보관함 경고 · 클라우드 경고): 코드가 표에 있으면 표 문구, 없으면 응답 글자 그대로
  const M = w.PC.storModel;
  check('[R13 T-F 5] 경고 코드 풀기: 표에 있으면 지금 언어 문구 · 모르는 코드·코드 없음은 응답 글자 그대로', M.warnLines(['옛 글자', '그대로'], ['same_drive', 'no_such_code']).join('|') === KO['storage.warn.same_drive'] + '|그대로'
    && M.warnLines(['x'], []).join('|') === 'x' && M.warnByCode('client_not_running', 'cloud.warn.') === KO['cloud.warn.client_not_running'] && M.warnByCode('nope') === null);
}

(async () => {
  try {
    await modelTests();
    await langTests();
    await langReloadTests();
    await flowTests();
    await catchUpTests();
    await emptyHintTests();
    await systemAgeTests();
    await quarantineTests();
    await cloudTests();
    await r12Tests();
  } catch (e) {
    failed += 1;
    console.log('FAIL 시험 중 예외 :: ' + (e && e.stack ? e.stack : e));
  }
  shapeChecks();
  console.log('NODE-RESULT pass=' + passed + ' fail=' + failed);
  process.exit(failed === 0 ? 0 : 1);
})();
