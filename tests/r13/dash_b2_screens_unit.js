'use strict';
/* 대시보드 1부 화면(R13 T-B2) — 홈(home.js)·진단(diagnostics.js)·일괄 최적화(optimize*.js + 보호 목록 modes-protect.js)의 브리지 없는 자기 시험.
   앱을 띄우지 않는다(node 만, 외부 패키지 없음). 진짜 index.html 모양(tests/r3/dash_dom_shim.js) 위에서 진짜 파일을 돌리고, 본체 명령은 가짜 브리지가 답한다.
   문구 표는 본체 소스의 진짜 표(tests/r13/dash_i18n_shim.js) — 한국어는 이전 화면 글자와 같아야 하고, 영어는 키 꼴 글자·한글(시험 자료 제외)·표 누락이 0 이어야 한다.
   응답 모양은 본체 소스(crates/pcdeck-core/src/ipc/*.rs)에서 손으로 옮긴 것이다(이 화면들은 아직 모양 파일이 없다).

     node tests/r13/dash_b2_screens_unit.js <저장소 경로>

   종료 코드: 0 = 모두 통과. */
const fs = require('fs');
const path = require('path');
const vm = require('vm');
const { Document, El, buildFromHtml } = require('../r3/dash_dom_shim.js');
const { tableReply, scan } = require('./dash_i18n_shim.js');

const repo = process.argv[2] || path.resolve(__dirname, '..', '..');
const ui = path.join(repo, 'ui', 'dashboard');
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

if (!El.prototype.removeAttribute) El.prototype.removeAttribute = function (k) { delete this.attrs[k]; };
if (!Object.getOwnPropertyDescriptor(El.prototype, 'style')) Object.defineProperty(El.prototype, 'style', { get() { return this._style || (this._style = {}); } });
if (!Object.getOwnPropertyDescriptor(El.prototype, 'lastChild')) Object.defineProperty(El.prototype, 'lastChild', { get() { return this.childNodes[this.childNodes.length - 1] || null; } });
const settle = async () => { for (let i = 0; i < 30; i += 1) await new Promise((r) => setImmediate(r)); };
const GIB = 1073741824;
const read = (f) => fs.readFileSync(path.join(ui, f), 'utf8');

function makeWorld(core) {
  const st = { lang: 'ko', calls: [] };
  const doc = new Document();
  buildFromHtml(doc, read('index.html'));
  const sandbox = {
    document: doc, console: console, setTimeout: () => 0, clearTimeout: () => {}, setInterval: () => 0, clearInterval: () => {},
    Date: Date, Math: Math, JSON: JSON, Promise: Promise, Object: Object, String: String, Array: Array, Set: Set, Map: Map, Number: Number, parseInt: parseInt, isFinite: isFinite,
    navigator: { language: 'ko-KR' },
  };
  sandbox.window = sandbox;
  vm.createContext(sandbox);
  sandbox.PC = {
    bridge: {
      connected: true,
      on: (ev, fn) => { (st[ev] = st[ev] || []).push(fn); },
      call: (cmd, args) => {
        if (cmd === 'i18n.table') return Promise.resolve(tableReply(repo, st.lang));
        st.calls.push({ cmd, args: args === undefined ? undefined : JSON.parse(JSON.stringify(args)) });
        return new Promise((resolve, reject) => {
          const fn = core[cmd];
          if (!fn) return reject({ code: 'INTERNAL', message: '가짜 브리지에 ' + cmd + ' 없음' });
          try { resolve(fn(args)); } catch (e) { reject(e); }
        });
      },
    },
  };
  ['format.js', 'names.js', 'dom.js', 'winset-text.js', 'i18n-dom.js', 'home.js', 'modes-info.js', 'modes-protect.js', 'optimize-list.js', 'optimize-info.js', 'optimize.js', 'diagnostics.js', 'update-text.js']
    .forEach((f) => new vm.Script(read(f), { filename: f }).runInContext(sandbox));
  const setLang = async (l) => { st.lang = l; await sandbox.PC.t.load(); await settle(); };
  return { doc, PC: sandbox.PC, st, setLang, $: (id) => doc.getElementById(id), calls: (cmd) => st.calls.filter((c) => c.cmd === cmd) };
}

const overview = (patch) => Object.assign({
  commit_ratio: 0.62, commit_used_bytes: 5 * GIB, commit_limit_bytes: 8 * GIB, level: 'caution', level_ko: '주의', avail_phys_min_5min_bytes: 2 * GIB,
  disk_free_bytes: 100 * GIB, disk_total_bytes: 476 * GIB, open_alert_count: 2,
}, patch || {});

const capabilities = () => ({
  self_sample: { ts_ms: Date.now() - 20000, private_working_set_bytes: 60 * 1048576, total_private_bytes: 70 * 1048576, core_private_bytes: 50 * 1048576, child_private_bytes: 10 * 1048576, dashboard_open: true },
  self_memory_limit_mib: 100,
  capabilities: [{ capability: 'pdh_gpu_util', result: 'ok', code: null }, { capability: 'pdh_net_recv', result: 'unavailable', code: 5 }, { capability: 'capture_exclude', result: 'error', code: 3 }],
  runtime: {
    safe_mode_this_run: false, presentation_active: false, safe_mode: { active: false, crashes_recorded: 1 },
    collector: { ticks: 7, samples_written: 5, process_rows_written: 60, self_samples_written: 4, capability_events_written: 2, read_failures: 1, write_failures: 0, last_tick_micros: 1500, last_sample_micros: 800 },
  },
});

async function main() {
  // =============== 홈 ===============
  {
    const core = {
      'overview.get': () => overview(),
      'processes.top': () => ({ ts_ms: Date.now() - 30000, unreadable_count: 3, groups: [{ exe_name: 'chrome.exe', process_count: 12, commit_bytes: 3 * GIB }, { exe_name: 'code.exe', process_count: 4, commit_bytes: null }] }),
      'diagnostics.capabilities': () => capabilities(),
      'overview.subscribe': () => ({}),
    };
    const w = makeWorld(core);
    await w.PC.t.ready();
    w.PC.home.start();
    await w.PC.home.refresh();
    await settle();
    check('홈(한국어): 커밋 줄·퍼센트·상태 글자("주의")', w.$('commit-line').textContent === '5.0 / 8.0 GB' && w.$('commit-pct').textContent === '62%' && w.$('commit-level').textContent === '주의', [w.$('commit-line').textContent, w.$('commit-level').textContent]);
    check('홈(한국어): 여유 메모리·디스크·갱신 줄', w.$('avail-min').textContent === '여유 메모리 최근 5분 최소 2.0 GB' && w.$('disk-line').textContent === '여유 100 GB / 전체 476 GB' && /^마지막 갱신 \d\d:\d\d:\d\d · 열린 알림 2건$/.test(w.$('home-stamp').textContent),
      [w.$('avail-min').textContent, w.$('disk-line').textContent, w.$('home-stamp').textContent]);
    check('홈(한국어): 상위 프로그램 표 — "12개"·읽지 못한 값 "—"·"읽을 수 없음 3개"·기준 시각 줄', w.$('top-body').children.length === 2 && w.$('top-body').children[0].children[1].textContent === '12개' && w.$('top-body').children[1].children[2].textContent === '—'
      && w.$('top-unreadable').textContent === '읽을 수 없음 3개' && /^\d+초 전 기준 · 표본 간격\(기본 60초\)마다 갱신됩니다\.$/.test(w.$('top-age').textContent), [w.$('top-unreadable').textContent, w.$('top-age').textContent]);
    check('홈(한국어): 정적 글자(data-t) — 카드 제목·표 머리글', w.$('h-commit').textContent === '메모리 (커밋 차지)' && w.$('top-table').querySelector('th').textContent === '프로그램', [w.$('h-commit').textContent]);
    // 언어를 바꾸면 받아 둔 값으로 바로 다시 그린다(본체에 다시 묻지 않는다)
    const asked = w.st.calls.length;
    await w.setLang('en');
    check('홈(영어): 상태 글자 "Caution" · 여유 메모리 "Lowest free (5 min) 2.0 GB" — 다시 묻지 않고', w.$('commit-level').textContent === 'Caution' && w.$('avail-min').textContent === 'Lowest free (5 min) 2.0 GB' && w.st.calls.length === asked,
      [w.$('commit-level').textContent, w.$('avail-min').textContent]);
    check('홈(영어): 디스크 · 갱신 · 표', w.$('disk-line').textContent === '100 GB free of 476 GB' && /^Last updated \d\d:\d\d:\d\d · open alerts: 2$/.test(w.$('home-stamp').textContent) && w.$('top-body').children[0].children[1].textContent === '12'
      && w.$('top-unreadable').textContent === '3 unreadable' && /^Updated (\d+ s ago|just now) · refreshes every 60 s \(default\)$/.test(w.$('top-age').textContent), [w.$('disk-line').textContent, w.$('home-stamp').textContent, w.$('top-age').textContent]);
    check('홈(영어): 정적 글자 — 카드 제목 "Memory (commit charge)" · 표 머리글 "App"', w.$('h-commit').textContent === 'Memory (commit charge)' && w.$('top-table').querySelector('th').textContent === 'App');
    const r = scan(w.doc, { englishMode: true });
    const homeTexts = r.hangul.filter((x) => x.where.indexOf('panel-home') >= 0);
    check('홈(영어): 키 꼴 0 · 홈 탭 한글 0', r.keyLike.length === 0 && homeTexts.length === 0, [r.keyLike.slice(0, 2), homeTexts.slice(0, 3)]);
    // 값을 못 읽을 때
    core['overview.get'] = () => { throw { code: 'BUSY', message: 'busy', message_ko: 'busy' }; };
    await w.PC.home.refresh();
    check('홈(영어): 본체가 바쁘면 "Measuring…"', w.$('commit-line').textContent === 'Measuring…' && w.$('commit-level').textContent === 'Unknown', [w.$('commit-line').textContent, w.$('commit-level').textContent]);
    check('홈: PC.t.missing() 0', w.PC.t.missing().length === 0, w.PC.t.missing());
  }

  // =============== 진단 ===============
  {
    const core = { 'diagnostics.capabilities': () => capabilities() };
    const w = makeWorld(core);
    await w.PC.t.ready();
    await w.PC.diagnostics.refresh();
    check('진단(한국어): 자신의 메모리 줄 "0.059 GB (60.0 MiB) / 상한 0.1 GB (100 MiB)"', w.$('self-line').textContent === '0.059 GB (60.0 MiB) / 상한 0.1 GB (100 MiB)', w.$('self-line').textContent);
    check('진단(한국어): 세부 줄(기록·분류·대시보드 열림)', /^\d+초 전 기록 · 개인 바이트\(커밋\) 기준 본체 50\.0 MiB · 웹뷰 등 자식 10\.0 MiB · 대시보드 열림$/.test(w.$('self-detail').textContent), w.$('self-detail').textContent);
    check('진단(한국어): 측정 능력 표 + 요약', w.$('caps-body').children.length === 3 && w.$('caps-body').children[0].children[0].textContent === 'GPU 사용률' && w.$('caps-body').children[1].children[1].textContent === '읽을 수 없음 — 이 PC 에서 지원하지 않음 (오류 5)'
      && w.$('caps-summary').textContent === '읽지 못하는 항목 2개 — 읽지 못한 값은 0 이 아니라 \'없음\'으로 기록됩니다.', [w.$('caps-body').children[1].children[1].textContent, w.$('caps-summary').textContent]);
    check('진단(한국어): 안전 모드 · 수집기 통계', w.$('diag-safe').textContent === '꺼짐 · 최근 비정상 종료 기록 1번 (3분 안에 3번이면 진입)' && w.$('coll-stats').children[0].textContent === '틱 횟수' && w.$('coll-stats').children[3].textContent === '5회 (프로세스 행 60개)',
      [w.$('diag-safe').textContent, w.$('coll-stats').children[3].textContent]);
    await w.setLang('en');
    check('진단(영어): 상한 줄 "Limit 0.1 GB (100 MiB)" — F-36.6 크기 표기', w.$('self-line').textContent === '0.059 GB (60.0 MiB) / Limit 0.1 GB (100 MiB)', w.$('self-line').textContent);
    check('진단(영어): 능력 표 · 요약 · 안전 모드 · 수집기', w.$('caps-body').children[0].children[0].textContent === 'GPU usage' && w.$('caps-body').children[2].children[1].textContent === 'Read failed (error 3)'
      && w.$('caps-summary').textContent === 'Items that cannot be read: 2 — a value that cannot be read is recorded as \'none\', not as 0.' && w.$('diag-safe').textContent.indexOf('Off · recent unexpected exits recorded: 1') === 0
      && w.$('coll-stats').children[0].textContent === 'Ticks', [w.$('caps-summary').textContent, w.$('diag-safe').textContent]);
    const r = scan(w.doc, { englishMode: true });
    check('진단(영어): 키 꼴 0 · 진단 탭 한글 0 · missing 0', r.keyLike.length === 0 && r.hangul.filter((x) => x.where.indexOf('panel-diagnostics') >= 0).length === 0 && w.PC.t.missing().length === 0, [r.keyLike.slice(0, 2), w.PC.t.missing()]);
  }

  // =============== 일괄 최적화 ===============
  {
    const state = { saved: null };
    const core = {
      'diagnostics.capabilities': () => capabilities(),
      'config.get': () => ({ entries: [{ key: 'protected_extra_json', value: '["Foo.exe"]', is_default: false, consumer: 'modes', state: 'applied', applied_at_ms: 1, applied_by: 'x' }, { key: 'optimize_trim_recheck_sec', value: '300', is_default: true, consumer: 'x', state: 'default', applied_at_ms: null, applied_by: null }] }),
      'config.set': (a) => ({ entry: { key: a.key, value: a.value, is_default: false, consumer: 'modes', state: 'applied', applied_at_ms: 2, applied_by: 'x' } }),
      'optimize.heavy_list': () => ({
        preset_id: 3, items: [{ id: 1, seq: 0, exe_name: 'gone.exe', display_name: null, exe_path: null, custom_args: null, restore_policy: 'relaunch', close_timeout_ms: 8000, enabled: true }],
        candidates: [
          { exe_name: 'chrome.exe', process_count: 12, commit_bytes: 3 * GIB, protected: null, protected_ko: null, in_list: false, checked: false },
          { exe_name: 'zoom.exe', process_count: 2, commit_bytes: GIB, protected: 'protected_camera_in_use', protected_ko: '지금 회의·녹음 중이라 이번에는 건너뜁니다', in_list: false, checked: false },
          { exe_name: 'node.exe', process_count: 5, commit_bytes: GIB, protected: 'protected_child', protected_ko: 'x', in_list: false, checked: false },
        ],
        row_warning_ko: '닫으면 저장하지 않은 작업이 사라질 수 있습니다 — 프로그램이 물어보면 답해야 닫힙니다', browser_note_ko: '브라우저를 닫으면 브라우저 안의 연결·확장도 끊깁니다', empty_ko: '닫을 앱을 먼저 고르세요',
      }),
      'optimize.heavy_save': (a) => { state.saved = a.items; return { preset_id: 3 }; },
      'optimize.protected_list': () => ({
        notice_ko: 'N', builtin: [{ category_ko: 'C1', meeting_or_recording: false, names: ['a.exe', 'b.exe'] }], behavior_ko: ['B1'], relation_ko: 'R1', system: ['s.exe'], user: ['Foo.exe'], user_list_error: false,
      }),
      'optimize.runs': () => ({
        total_phys_bytes: 16 * GIB,
        runs: [
          { run_id: 1, step: 'trim', state: 'completed', started_at_ms: 1800000000000, applied_at_ms: 1800000000000, commit_before_bytes: 6 * GIB, commit_after_bytes: 6 * GIB, avail_phys_before_bytes: 4 * GIB, avail_phys_after_bytes: 6 * GIB, avail_phys_recheck_bytes: 5 * GIB, apply: { text_ko: 'A', items: [], needs_attention: [], restore_note: null, ask_user: [] }, revert: null },
          { run_id: 2, step: 'close', state: 'active', started_at_ms: 1800000000000, applied_at_ms: null, commit_before_bytes: 6 * GIB, commit_after_bytes: 5 * GIB, avail_phys_before_bytes: 4 * GIB, avail_phys_after_bytes: 5 * GIB, avail_phys_recheck_bytes: null, apply: { text_ko: 'B', items: [], needs_attention: [], restore_note: null, ask_user: [] }, revert: { text_ko: 'R', items: [], needs_attention: [], restore_note: null, ask_user: [] } },
        ],
      }),
      'optimize.preview': () => ({ step: 'close', empty: false, items: [{ exe_name: 'gone.exe', will_close: false, reason_ko: 'gone-reason', protect_label: null }], expected_freed_commit_bytes: 0, memory: { commit_bytes: 6 * GIB, in_use_bytes: 12 * GIB } }),
    };
    const w = makeWorld(core);
    await w.PC.t.ready();
    w.PC.optimize.start();
    await w.PC.optimize.refresh();
    await settle();
    const sections = w.$('opt-rows').querySelectorAll('h4').map((h) => h.textContent);
    check('최적화(한국어): 구역 제목 3개(실행 중·목록에 있지만 닫지 않음·건너뜀)', sections.join('|') === '실행 중인 프로그램|목록에 들어 있지만 이번에는 닫지 않는 프로그램|이번에는 건너뛰는 프로그램', sections);
    check('최적화(한국어): 후보 줄 — "12개 · 커밋 3.0 GB"·"지금 보이지 않음"·행 경고(표의 03 원문)', w.$('opt-rows').textContent.indexOf('12개 · 커밋 3.0 GB') >= 0 && w.$('opt-rows').textContent.indexOf('지금 보이지 않음') >= 0
      && w.$('opt-rows').textContent.indexOf('닫으면 저장하지 않은 작업이 사라질 수 있습니다 — 프로그램이 물어보면 답해야 닫힙니다') >= 0, w.$('opt-rows').textContent.slice(0, 200));
    check('최적화(한국어): 건너뛰는 이유 = 보호 근거 코드의 문구(zoom → "지금 회의·녹음 중이라…") — 본체 글자가 아니라 표', w.$('opt-rows').textContent.indexOf('지금 회의·녹음 중이라 이번에는 건너뜁니다') >= 0
      && w.$('opt-hidden').textContent.indexOf('보호 목록에 있어 후보에서 뺀 프로그램 1개') === 0, [w.$('opt-hidden').textContent]);
    check('최적화(한국어): 지금 상태 줄', w.$('opt-now').textContent === '지금 커밋 차지 6.0 GB · 사용 중 메모리 12.0 GB · 저장한 목록을 닫으면 예상 확보 커밋 0.0 GB (닫을 0개, 건너뛸 1개)', w.$('opt-now').textContent);
    check('최적화(한국어): 실행 기록 단계 이름 "① 메모리 내보내기" · "② 앱 닫기" · 5분 뒤 칸', w.$('opt-runs-body').children[0].children[1].textContent === '① 메모리 내보내기' && w.$('opt-runs-body').children[1].children[1].textContent === '② 앱 닫기'
      && w.$('opt-runs-body').children[0].children[5].textContent === '사용 중 11.0 GB · 다시 늘어난 양 1.0 GB', [w.$('opt-runs-body').children[0].children[5].textContent]);
    check('최적화(한국어): 보호 목록 — 내장 항목 · 사용자 항목 "Foo.exe"', w.$('opt-prot-body').textContent.indexOf('내장 보호 항목 (뺄 수 없습니다)') >= 0 && w.$('opt-prot-extra').textContent.indexOf('Foo.exe') >= 0 && w.$('opt-prot-extra').textContent.indexOf('빼기') >= 0);
    check('최적화(한국어): 안내 · 정적 글자(data-t)', w.$('opt-browser-note').textContent === '브라우저를 닫으면 브라우저 안의 연결·확장도 끊깁니다' && w.$('h-opt-pick').textContent === '② 에서 닫을 프로그램 고르기' && w.$('opt-save').textContent === '저장');
    // 언어를 바꾸면(영어) 받아 둔 값으로 글자만 다시 그린다 — 체크·저장 안 한 변경은 그대로
    const chrome = w.$('opt-rows').querySelectorAll('.cand-check')[0];
    chrome.checked = true;
    chrome.dispatchEvent({ type: 'change', target: chrome });
    const nCalls = (cmd) => w.st.calls.filter((c) => c.cmd === cmd).length;
    const before = { list: nCalls('optimize.heavy_list'), prot: nCalls('optimize.protected_list'), save: nCalls('optimize.heavy_save') };
    await w.setLang('en');
    // R13 T-F 5: 후보 줄의 이유 문구·보호 목록의 안내·행동 줄·분류 이름은 응답 글자(코드 칸 없음) — 언어가 바뀌면 본체에서 한 번씩 다시 읽는다(저장·실행은 0)
    check('최적화: 언어가 바뀌면 후보 목록·보호 목록을 새 언어로 다시 읽는다(응답 글자) · 저장 명령은 0', nCalls('optimize.heavy_list') > before.list && nCalls('optimize.protected_list') > before.prot && nCalls('optimize.heavy_save') === before.save,
      [before, nCalls('optimize.heavy_list'), nCalls('optimize.protected_list')]);
    const enSections = w.$('opt-rows').querySelectorAll('h4').map((h) => h.textContent);
    check('최적화(영어): 구역 제목', enSections.join('|') === 'Running apps|Apps on the list that will not be closed this time|Apps skipped this time', enSections);
    check('최적화(영어): 저장하지 않은 체크가 언어를 바꿔도 그대로', w.$('opt-rows').querySelectorAll('.cand-check')[0].checked === true);
    check('최적화(영어): 후보 줄 "12 processes · commit 3.0 GB" · "Not visible now" · 행 경고', w.$('opt-rows').textContent.indexOf('12 processes · 3.0 GB commit') >= 0 && w.$('opt-rows').textContent.indexOf('Not visible now') >= 0
      && w.$('opt-rows').textContent.indexOf('Closing an app loses its unsaved work — if it asks, answer before it closes') >= 0, w.$('opt-rows').textContent.slice(0, 240));
    check('최적화(영어): 건너뛰는 이유(회의 중) · 가린 프로그램 수 · 지금 상태 줄', w.$('opt-rows').textContent.indexOf('In a meeting or recording right now — skipped this time') >= 0 && w.$('opt-hidden').textContent.indexOf('Apps left out of the candidates because they are on the protected list: 1') === 0
      && w.$('opt-now').textContent === 'Commit charge now 6.0 GB · Memory in use 12.0 GB · Closing the saved list is expected to free 0.0 GB of commit (to close: 0, to skip: 1)', [w.$('opt-hidden').textContent, w.$('opt-now').textContent]);
    check('최적화(영어): 보호 목록 제목 · 단추 "Remove"', w.$('opt-prot-body').textContent.indexOf('Built-in protected items (cannot be removed)') >= 0 && w.$('opt-prot-extra').textContent.indexOf('Remove') >= 0);
    // 저장 — 체크한 것만(chrome) + 이미 있던 항목(gone) → 두 개, 결과 줄은 영어
    w.$('opt-save').click();
    await settle();
    check('최적화: 저장은 optimize.heavy_save — 체크한 두 항목(gone.exe + chrome.exe)', state.saved && state.saved.map((i) => i.exe_name).sort().join(',') === 'chrome.exe,gone.exe', state.saved);
    check('최적화(영어): 저장 결과 줄 "Saved — apps to close: 2"', w.$('opt-save-status').textContent === 'Saved — apps to close: 2', w.$('opt-save-status').textContent);
    // 영어 + 단계 이름·보호 목록 서버 글자는 본체 몫(T-B4) — 틀의 한글만 본다
    const r = scan(w.doc, { englishMode: true });
    const optHangul = r.hangul.filter((x) => x.where.indexOf('panel-optimize') >= 0);
    check('최적화(영어): 키 꼴 0 · 일괄 최적화 탭 한글 0 · missing 0', r.keyLike.length === 0 && optHangul.length === 0 && w.PC.t.missing().length === 0, [r.keyLike.slice(0, 2), optHangul.slice(0, 3), w.PC.t.missing()]);
    check('최적화: 실행·되돌리기 명령을 보내지 않는다(읽기·목록 저장만)', w.st.calls.every((c) => ['diagnostics.capabilities', 'config.get', 'config.set', 'optimize.heavy_list', 'optimize.heavy_save', 'optimize.protected_list', 'optimize.runs', 'optimize.preview'].indexOf(c.cmd) >= 0), w.st.calls.map((c) => c.cmd));
  }

  // =============== 업데이트 상태 글·기본값 글(영어 화면에 한국어가 남지 않게) ===============
  {
    const w = makeWorld({});
    await w.PC.t.ready();
    const U = w.PC.updateText;
    check('업데이트 상태 글(한국어): 코어 상수와 같은 글자 · 버전 자리 x.y.z', U.noSource === '배포처가 정해지지 않은 빌드 — 업데이트를 확인하지 않습니다' && U.available === '새 버전 x.y.z 있음' && U.notInstalled === '설치된 버전: 설치 정보 없음 — 직접 실행', [U.noSource, U.available]);
    await w.setLang('en');
    check('업데이트 상태 글(영어): 한글 0 · 같은 키', U.noSource === 'This build has no update source — pcdeck does not check for updates' && U.runningVersion === 'Running version: x.y.z' && U.installedVersion === 'Installed version: x.y.z'
      && Object.keys(U).every((k) => !/[\uac00-\ud7a3]/.test(U[k])), Object.keys(U).map((k) => U[k]));
    check('클라우드 칸 문구(영어)', w.PC.t('dash.storage.cloud_unknown') === 'Could not check the cloud sync folders' && w.PC.t('dash.storage.cloud_none') === 'No cloud sync app detected');
    check('언어 칸 안내에 내부 용어가 없다(문구 표·변경 기록 말하지 않음)', w.PC.t('winset.ui.lang_hint') === 'Auto follows the Windows display language.' && w.PC.t('winset.ui.lang_done') === 'Applied.');
    check('영어 시간 표기: 0초 = just now · N s ago · 홈 표본 줄', w.PC.format.secondsAgo(1000, 1000) === 'just now' && w.PC.format.secondsAgo(1000, 31000) === '30 s ago', [w.PC.format.secondsAgo(1000, 1000), w.PC.format.secondsAgo(1000, 31000)]);
  }

  console.log('NODE-RESULT pass=' + passed + ' fail=' + failed);
  process.exit(failed === 0 ? 0 : 1);
}

main().catch((e) => { console.log('FAIL 시험 자체가 예외로 멈춤 :: ' + (e && e.stack ? e.stack : e)); console.log('NODE-RESULT pass=' + passed + ' fail=' + (failed + 1)); process.exit(1); });
