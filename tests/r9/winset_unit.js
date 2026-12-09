'use strict';
/* 대시보드 "Windows 설정" 탭 · 설정 탭의 변경 기록·화면 언어 칸(R9-T4 — ui/dashboard/winset*.js)의 브리지 없는 자기 시험. 앱을 띄우지 않는다(node 만, 외부 패키지 없음).
   진짜 index.html 모양(tests/r3/dash_dom_shim.js) 위에서 진짜 화면 파일을 돌리고, 본체 명령은 가짜 브리지가 답한다. 가짜 응답은 본체 응답 모양
   (tests/r9/winset_payload_shapes.json — crates/pcdeck/src/dashboard/bridge/winset_tests.rs 가 실제 서비스로 만든다)과 매번 대조한다.
   문구 표는 본체 소스(crates/pcdeck-core/src/i18n/table/*.rs)에서 읽은 **진짜 표**를 쓴다 — 화면이 부르는 키가 본체 표에 없으면 드러난다(화면 보충 표는 R13 T-A1b 에서 비웠다).

     node tests/r9/winset_unit.js <저장소 경로>

   종료 코드: 0 = 모두 통과. */
const fs = require('fs');
const path = require('path');
const vm = require('vm');
const { Document, El, buildFromHtml, mismatches } = require('../r3/dash_dom_shim.js');

const repo = process.argv[2] || path.resolve(__dirname, '..', '..');
const ui = path.join(repo, 'ui', 'dashboard');
const SHAPES = JSON.parse(fs.readFileSync(path.join(repo, 'tests', 'r9', 'winset_payload_shapes.json'), 'utf8'));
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
    // 여러 줄로 쓴 줄(rustfmt)은 끝에 쉼표가 붙는다 — t("키", "한국어", "English",) 도 읽는다(다른 노드 시험과 같은 식)
    const re = /\bt\(\s*"([a-z0-9_.]+)"\s*,\s*"((?:[^"\\]|\\.)*)"\s*,\s*"((?:[^"\\]|\\.)*)"\s*,?\s*\)/g;
    let m;
    while ((m = re.exec(src)) !== null) { ko[m[1]] = unescape(m[2]); en[m[1]] = unescape(m[3]); }
  });
  return { ko, en };
}
const CORE = coreTables();

// --- 가짜 응답 ---------------------------------------------------------------------------------------------------------------------
const NAMES = {
  'fake.safe': ['카메라 사용 표시', 'Camera indicator'],
  'fake.caution': ['시작 지연 줄이기', 'Reduce startup delay'],
  'fake.risk': ['원격 지원 켜기', 'Enable remote help'],
  'fake.irrev': ['사용 기록 비우기', 'Wipe usage history'],
  'fake.machine': ['부팅 로고 끄기', 'Hide boot logo'],
  'fake.unavail': ['새 시작 메뉴', 'New Start menu'],
  'fake.number': ['메뉴 지연', 'Menu delay'],
};
const CAT = { 'fake.safe': 'privacy', 'fake.caution': 'perf', 'fake.risk': 'ux', 'fake.irrev': 'privacy', 'fake.machine': 'perf', 'fake.unavail': 'ux', 'fake.number': 'custom_shell' };
const SCOPE = { 'fake.machine': 'machine' };
const dirOf = (name, grade, reasons, warn, revert, irreversible) => ({ name, grade, risk_reasons: reasons || null, irreversible: !!irreversible, warn: warn || null, revert_to: revert || null });

function catalogItem(key, lang) {
  const i = lang === 'en' ? 1 : 0;
  const base = {
    key, category: CAT[key], tags: [{ key: 'winset.tag.' + (CAT[key] === 'perf' ? 'perf' : 'privacy'), text: CAT[key] === 'perf' ? (i ? 'Performance' : '성능') : (i ? 'Privacy' : '개인정보') }],
    scope: SCOPE[key] || 'user', name: NAMES[key][i], desc: (i ? 'Description of ' : '설명: ') + NAMES[key][i], loss: null, revert: i ? 'Turn it off again' : '다시 끄면 됩니다',
    directions: [dirOf('on', 'safe', null, null, 'off'), dirOf('off', 'safe', null, null, 'on')], applied_direction: 'on', value: { kind: 'switch' },
    apply_effect: 'immediate', apply_effect_text: CORE[i ? 'en' : 'ko']['winset.effect.immediate'],
    policy_notice: { flag: false, apps: [] }, recommended: { flag: false, reason: null }, evidence: { title: 'Doc', url: 'x', checked: '2026-11-29' },
    available: true, unavailable_reason: null, unavailable_text: null,
  };
  if (key === 'fake.caution') { base.directions = [dirOf('on', 'caution', null, null, 'off'), dirOf('off', 'caution', null, null, 'on')]; base.recommended = { flag: true, reason: i ? 'Faster boot' : '부팅이 빨라집니다' }; }
  if (key === 'fake.risk') base.directions = [dirOf('on', 'risk', 'S', i ? 'Others on the network can connect' : '네트워크의 다른 사람이 연결할 수 있게 됩니다', 'off'), dirOf('off', 'safe', null, null, 'on')];
  if (key === 'fake.irrev') {
    base.directions = [dirOf('on', 'risk', 'SI', i ? 'Deleted history cannot be recovered' : '지운 기록은 복구할 수 없습니다', null, true), dirOf('off', 'safe', null, null, 'on')];
    base.policy_notice = { flag: true, apps: ['Edge'] };
  }
  if (key === 'fake.unavail') { base.available = false; base.unavailable_reason = 'condition_build'; base.unavailable_text = i ? 'Windows 11 24H2 or later only' : 'Windows 11 24H2 이상만'; }
  if (key === 'fake.number') { base.value = { kind: 'number', min: 0, max: 100, step: 5, unit: 'ms' }; base.applied_direction = 'set'; base.directions = [dirOf('set', 'safe', null, null, 'set')]; }
  return base;
}

const KEYS = Object.keys(NAMES);

function makeWorld(opts) {
  const o = opts || {};
  const doc = new Document();
  buildFromHtml(doc, fs.readFileSync(path.join(ui, 'index.html'), 'utf8'));
  // 탭 단추는 <main> 밖(머리글)이라 흉내 문서에는 없다 — 같은 id 로 하나 만든다(문구 표가 그 글자를 바꾸는지 보려고)
  const tabBtn = doc.createElement('button');
  tabBtn.id = 'tab-winset';
  tabBtn.textContent = 'Windows 설정';
  doc.body.appendChild(tabBtn);
  const timers = new Map();
  let timerId = 0;
  const sandbox = {
    document: doc,
    setTimeout: (fn) => { timerId += 1; timers.set(timerId, fn); return timerId; },
    clearTimeout: (id) => { timers.delete(id); },
    setInterval: () => 1,
    addEventListener: () => {},
    Date: Date, Math: Math, JSON: JSON, Infinity: Infinity, isFinite: isFinite, String: String, Object: Object, Promise: Promise, Array: Array, Set: Set, Map: Map,
    parseInt: parseInt, Number: Number,
  };
  sandbox.window = sandbox;
  vm.createContext(sandbox);
  const state = { lang: o.lang || 'ko', status: {}, history: [], ui_language: 'auto', bad: BAD, calls: [], shown: [], dropKeys: o.dropKeys || [], shapeBreak: null, drifts: o.drifts || [] };
  const core = {};
  const lang = () => state.lang;
  const names = () => (o.keys || KEYS);
  core['i18n.table'] = () => {
    const t = Object.assign({}, CORE[lang()]);
    state.dropKeys.forEach((k) => { delete t[k]; });
    return { lang: lang(), version: 1, count: Object.keys(t).length, table: t };
  };
  core['winset.catalog'] = () => {
    if (state.shapeBreak === 'catalog') return { catalog_version: 1 };
    return { catalog_version: 1, items: names().map((k) => catalogItem(k, lang())) };
  };
  core['winset.status'] = () => ({ statuses: names().map((k) => Object.assign({ key: k, state: 'not_applied', current_direction: null, machine_unread: false, condition_miss: null }, state.status[k] || {})) });
  core['winset.preview'] = (a) => {
    // R13 T-C: `reapply` 형 — 되돌려진 행 id → 그 항목(본체는 그 행의 방향·값으로 미리보기를 만든다)
    const sel = a.reapply ? a.reapply.map((id) => ({ key: state.drifts.find((d) => d.id === id).key })) : a.items;
    const items = sel.map((s) => catalogItem(s.key, lang()));
    const rows = items.map((it) => {
      const d = it.directions.find((x) => x.name === it.applied_direction);
      return {
        key: it.key, direction: d.name, scope: it.scope === 'machine' ? 'machine' : 'user', grade: d.grade, risk_reasons: d.risk_reasons, irreversible: d.irreversible, name: it.name, loss: null,
        warn: d.warn, revert: d.irreversible ? CORE[lang()]['winset.preview.not_revertible'] : it.revert, revertible: !d.irreversible, apply_effect: 'immediate', apply_effect_text: it.apply_effect_text,
        policy_notice: it.policy_notice.flag, policy_notice_apps: it.policy_notice.apps, evidence_title: 'Doc', current: { absent: true }, target: { dword: 1 },
        blocked: it.scope === 'machine' ? 'machine_scope' : null, blocked_text: it.scope === 'machine' ? CORE[lang()]['winset.blocked.machine_scope'] : null,
      };
    });
    const risk = rows.filter((r) => r.grade === 'risk' && !r.blocked).map((r) => ({ key: r.key, direction: r.direction, risk_reasons: r.risk_reasons, irreversible: r.irreversible, name: r.name, warn: r.warn }));
    const any = risk.some((r) => r.irreversible);
    return { rows, risk_items: risk, has_irreversible: any, irreversible_first_line: any ? CORE[lang()]['winset.warn.irreversible_first_line'] : null, needs_elevation: false, restore_point_offer: false, preview_token: (state.lastToken = 'tok-' + (state.calls.length + 1)), expires_at_ms: Date.now() + 300000 };
  };
  core['winset.confirm_risk'] = (a) => ({ risk_token: 'risk-' + a.keys.join('+'), confirmed_keys: a.keys, excluded_keys: [] });
  const batch = (rows) => ({
    batch_id: 9, counts: { ok: rows.length, not_applied: 0, unsupported_here: 0, failed: 0, skipped: 0, declined: 0 },
    rows: rows.map((k, n) => ({ change_id: 100 + n, key: k, direction: 'on', scope: 'user', grade: 'safe', result: 'ok', state: 'applied', error_code: null })),
    result_line: lang() === 'en' ? CORE.en['winset.result_line'].replace('{ok}', rows.length).replace('{not_applied}', 0).replace('{failed}', 0).replace('{skipped}', 0)
      : CORE.ko['winset.result_line'].replace('{ok}', rows.length).replace('{not_applied}', 0).replace('{failed}', 0).replace('{skipped}', 0),
  });
  core['winset.apply'] = (a) => { state.lastApplied = a; return batch((state.previewKeys || ['fake.safe'])); };
  core['winset.revert'] = () => batch(['fake.safe']);
  core['winset.history'] = () => ({ changes: state.history });
  core['winset.mark_revert_done'] = () => ({ marked: true });
  core['winset.drift_list'] = () => ({ count: state.drifts.length, drifts: state.drifts.map((d) => Object.assign({}, d, { name: NAMES[d.key][lang() === 'en' ? 1 : 0] })) });
  core['winset.drift_dismiss'] = (a) => {
    const before = state.drifts.length;
    state.drifts = state.drifts.filter((d) => a.change_ids.indexOf(d.id) < 0);
    return { dismissed: before - state.drifts.length };
  };
  core['config.get'] = () => ({ entries: [{ key: 'ui_language', value: state.ui_language, is_default: true, consumer: 'i18n', updated_at_ms: null, state: 'applied', applied_at_ms: 1, applied_by: 'i18n' }] });
  core['config.set'] = (a) => { state.ui_language = a.value; state.lang = a.value === 'auto' ? 'ko' : a.value; return { entry: { key: 'ui_language', value: a.value, is_default: false, consumer: 'i18n', updated_at_ms: 2, state: 'applied', applied_at_ms: 3, applied_by: 'i18n' } }; };
  Object.assign(core, o.core || {});

  const timersRun = async () => { while (timers.size) { const [id, fn] = timers.entries().next().value; timers.delete(id); fn(); await settle(); } };
  sandbox.PC = {
    main: { show: (tab) => state.shown.push(tab) },
    bridge: {
      connected: true,
      on: () => {},
      call: (cmd, args) => {
        state.calls.push({ cmd, args: args === undefined ? undefined : JSON.parse(JSON.stringify(args)) });
        return new Promise((resolve, reject) => {
          const fn = core[cmd];
          if (!fn) return reject({ code: 'INTERNAL', message_ko: '가짜 브리지에 ' + cmd + ' 없음' });
          let v;
          try { v = fn(args); } catch (e) { return reject(e); }
          const variants = SHAPES[cmd];
          if (variants && !o.noShape && !(v && typeof v.then === 'function')) {
            // 카탈로그는 항목의 value 종류(switch·number)마다 모양이 달라 종류별로 나눠 대조한다
            const parts = cmd === 'winset.catalog' && v && Array.isArray(v.items)
              ? Array.from(new Set(v.items.map((i) => i.value.kind))).map((k) => Object.assign({}, v, { items: v.items.filter((i) => i.value.kind === k) }))
              : [v];
            parts.forEach((part) => {
              const found = variants.map((s) => mismatches(part, s, cmd));
              if (!found.some((m) => m.length === 0)) BAD.push(found.reduce((a, b) => (b.length < a.length ? b : a)).slice(0, 4));
            });
          }
          resolve(v);
        });
      },
    },
  };
  ['format.js', 'dom.js', 'winset-text.js', 'winset-model.js', 'winset-ui.js', 'winset-warn.js', 'winset-view.js', 'winset-preview.js', 'winset-history.js', 'winset-drift.js', 'winset-lang.js', 'winset.js']
    .forEach((f) => new vm.Script(fs.readFileSync(path.join(ui, f), 'utf8'), { filename: f }).runInContext(sandbox));
  const w = { doc, PC: sandbox.PC, core, state, timersRun, $: (id) => doc.getElementById(id), calls: (cmd) => state.calls.filter((c) => c.cmd === cmd) };
  w.open = async () => { sandbox.PC.winset.start(); await sandbox.PC.winset.refresh(); await settle(); };
  w.openSettings = async () => { sandbox.PC.wsLang.refresh(); sandbox.PC.wsHistory.refresh(); await settle(); };
  return w;
}

function walk(node, fn) { if (node.nodeType === 1) { fn(node); node.childNodes.forEach((c) => walk(c, fn)); } }
function find(node, pred) { const out = []; walk(node, (n) => { if (pred(n)) out.push(n); }); return out; }
const byClass = (node, cls) => find(node, (n) => n.classList.contains(cls));
const byTag = (node, tag) => find(node, (n) => n.localName === tag);
const textOf = (n) => n.textContent;
const dialogs = (w) => byTag(w.doc.body, 'dialog');
const rowOf = (w, key) => find(w.$('ws-root'), (n) => n.localName === 'tr' && n.dataset.key === key)[0];
const checkOf = (w, key) => byClass(w.$('ws-root'), 'ws-check').find((b) => b.dataset.key === key);
const btn = (node, label) => byTag(node, 'button').find((b) => textOf(b) === label);
// [R13 T-A1b] 화면에 키가 그대로 보였는가 — 문구 키 꼴(winset.ui.tab · memory.claude.title · i18n.language.ko · tools.ui.…)
const KEYFORM = /\b(?:winset|memory|i18n|tools)\.[a-z0-9_]+(?:\.[a-z0-9_]+)*\b/;
/** 보이는 글자 + 읽기 프로그램·툴팁 글자(title·aria-label·placeholder) — Windows 설정 탭 이름·본문, 설정 탭의 언어 칸·변경 기록 칸. */
function shownText(w) {
  const parts = [];
  ['tab-winset', 'ws-root', 'card-language', 'card-winset-history'].forEach((id) => {
    const n = w.$(id);
    if (!n) return;
    parts.push(n.textContent);
    walk(n, (el) => ['title', 'aria-label', 'placeholder'].forEach((a) => { const v = el.getAttribute(a); if (v) parts.push(v); }));
  });
  return parts.join(' | ');
}

async function pick(w, key, on) {
  const box = checkOf(w, key);
  box.checked = on !== false;
  box.dispatchEvent({ type: 'change' });
  await settle();
  await w.timersRun();
}

function sourceOf(f) { return fs.readFileSync(path.join(ui, f), 'utf8'); }
function stripComments(src) { return src.replace(/\/\*[\s\S]*?\*\//g, '').replace(/(^|[^:'"\\])\/\/.*$/gm, '$1'); }

async function main() {
  const KO = CORE.ko;
  const EN = CORE.en;

  // 1) 처음 열기 — 문구 표 → 카탈로그 → 상태 순, 아무것도 체크돼 있지 않다, 표를 먼저 그린다
  let w = makeWorld();
  await w.open();
  check('처음 열 때 i18n.table·winset.catalog·winset.status 를 읽는다', w.calls('i18n.table').length >= 1 && w.calls('winset.catalog').length >= 1 && w.calls('winset.status').length >= 1, w.state.calls.map((c) => c.cmd));
  const at = (cmd) => w.state.calls.findIndex((x) => x.cmd === cmd);
  check('호출 순서: i18n.table → winset.catalog → winset.status', at('i18n.table') >= 0 && at('i18n.table') < at('winset.catalog') && at('winset.catalog') < at('winset.status'), w.state.calls.map((c) => c.cmd));
  check('탭 이름이 문구 표에서(Windows 설정)', textOf(w.$('tab-winset')) === 'Windows 설정');
  check('항목 행 7개(카탈로그 전부) · 가짜 응답이 본체 모양과 같다', find(w.$('ws-root'), (n) => n.localName === 'tr' && n.dataset.key).length === 7 && BAD.length === 0, BAD);
  check('처음에는 아무것도 체크돼 있지 않다(F-24.2)', byClass(w.$('ws-root'), 'ws-check').every((b) => !b.checked));
  check('범주 줄: 전체 + 범주(성능·사용감·개인정보·꾸미기 · 환경) + 적용 n/전체', textOf(w.$('ws-root')).includes('개인정보 0/2') && textOf(w.$('ws-root')).includes('꾸미기 · 환경 0/1') && textOf(w.$('ws-root')).includes('사용감'));
  const gradeText = (key) => textOf(byClass(rowOf(w, key), 'ws-grade')[0]);
  check('등급 배지는 색만이 아니라 글자: 안전·주의·위험 S·위험 SI', gradeText('fake.safe') === '안전' && gradeText('fake.caution') === '주의' && gradeText('fake.risk') === '위험 S' && gradeText('fake.irrev') === '위험 SI', [gradeText('fake.safe'), gradeText('fake.risk'), gradeText('fake.irrev')]);
  // R13 T-F 10: 등급 배지는 기호 없이 글자만(○ 는 기호 사전에서 '알 수 없음' 이라 "○ 안전" 이 모순) — 위험은 글자 + 사유 글자로 구분된다(F-39.4)
  check('등급 배지(안전·주의·위험)에 기호(data-mark)가 없고 글자만 있다 · 위험은 사유 글자가 붙는다', ['fake.safe', 'fake.caution', 'fake.risk'].every((k) => {
    const b = byClass(rowOf(w, k), 'ws-grade')[0];
    return b.getAttribute('data-mark') === null && textOf(b).length > 0;
  }) && /위험 [SIB]+$/.test(textOf(byClass(rowOf(w, 'fake.risk'), 'ws-grade')[0])), textOf(byClass(rowOf(w, 'fake.risk'), 'ws-grade')[0]));
  check('상태 칸 = 표시 + 글자(○ 안 됨)', textOf(byClass(rowOf(w, 'fake.safe'), 'ws-state')[0]) === '○ 안 됨');
  check('권장 ★ + 이유(툴팁), 정책 안내 ⓘ', byClass(rowOf(w, 'fake.caution'), 'ws-star')[0].getAttribute('title') === '부팅이 빨라집니다' && textOf(byClass(rowOf(w, 'fake.irrev'), 'ws-policy')[0]).includes('ⓘ'));

  // 1b) 상태 읽기가 늦으면 표를 먼저 그리고 상태 칸은 나중에 채운다(F-24.3)
  let release;
  const later = new Promise((r) => { release = r; });
  const w2 = makeWorld({ core: { 'winset.status': () => later } });
  w2.PC.winset.start();
  const opening = w2.PC.winset.refresh();
  await settle();
  check('상태가 늦어도 표는 먼저 그려진다(상태 칸 = "읽는 중…")', find(w2.$('ws-root'), (n) => n.localName === 'tr' && n.dataset.key).length === 7 && textOf(byClass(rowOf(w2, 'fake.safe'), 'ws-state')[0]) === '읽는 중…');
  release({ statuses: KEYS.map((k) => ({ key: k, state: k === 'fake.caution' ? 'applied' : 'not_applied', current_direction: null, machine_unread: false, condition_miss: null })) });
  await opening;
  await settle();
  check('상태가 오면 칸이 채워진다(● 적용됨 / ○ 안 됨) · 범주의 적용 n/전체도 갱신', textOf(byClass(rowOf(w2, 'fake.caution'), 'ws-state')[0]) === '● 적용됨' && textOf(byClass(rowOf(w2, 'fake.safe'), 'ws-state')[0]) === '○ 안 됨' && textOf(w2.$('ws-root')).includes('성능 1/2'));
  btn(w2.$('ws-root'), '적용됨만').click();
  check('[적용됨만] → 적용된 항목만', !!rowOf(w2, 'fake.caution') && !rowOf(w2, 'fake.safe'));

  // 2) 조건 안 맞는 항목: 흐리게 + 이유, 고를 수 없음, 숨기기 토글
  check('조건 밖 항목: 흐리게 + 이유 + 체크 불가', rowOf(w, 'fake.unavail').classList.contains('ws-dim') && checkOf(w, 'fake.unavail').disabled && textOf(rowOf(w, 'fake.unavail')).includes('Windows 11 24H2 이상만'));
  check('PC 배지 항목: 체크 불가 + "관리자 권한이 필요한 항목은 아직 지원하지 않습니다" 안내(개발 용어·약속 없음)', checkOf(w, 'fake.machine').disabled && textOf(rowOf(w, 'fake.machine')).includes(KO['winset.ui.machine_soon']) && textOf(byClass(rowOf(w, 'fake.machine'), 'tag')[0]) === 'PC');
  const dim = checkOf(w, 'fake.unavail');
  dim.click();
  await settle();
  check('흐린 항목을 눌러도 골라지지 않는다 · 미리보기를 부르지 않는다', w.calls('winset.preview').length === 0);
  btn(w.$('ws-root'), '맞지 않는 항목 숨기기').click();
  check('[맞지 않는 항목 숨기기] → 조건 밖 항목이 표에서 빠진다', !rowOf(w, 'fake.unavail') && !!rowOf(w, 'fake.safe') && btn(w.$('ws-root'), '맞지 않는 항목 숨기기').getAttribute('aria-pressed') === 'true');
  btn(w.$('ws-root'), '맞지 않는 항목 숨기기').click();

  // 3) 검색 · 꼬리표 · 범주 · 토글
  const search = byClass(w.$('ws-root'), 'ws-search')[0];
  search.value = '카메라';
  search.dispatchEvent({ type: 'input' });
  check('검색(이름) — 현재 언어의 이름으로 거른다', !!rowOf(w, 'fake.safe') && !rowOf(w, 'fake.risk'));
  search.value = '설명: 시작';
  search.dispatchEvent({ type: 'input' });
  check('검색(설명)', !!rowOf(w, 'fake.caution') && !rowOf(w, 'fake.safe'));
  search.value = '성능';
  search.dispatchEvent({ type: 'input' });
  check('검색(꼬리표 글자)', !!rowOf(w, 'fake.caution') && !!rowOf(w, 'fake.machine') && !rowOf(w, 'fake.safe'));
  search.value = '없는말';
  search.dispatchEvent({ type: 'input' });
  check('맞는 항목이 없으면 안내 한 줄', textOf(w.$('ws-root')).includes('조건에 맞는 항목이 없습니다'));
  search.value = '';
  search.dispatchEvent({ type: 'input' });
  btn(w.$('ws-root'), '개인정보 0/2').click();
  check('범주 고르기 → 그 범주 항목만', !!rowOf(w, 'fake.safe') && !!rowOf(w, 'fake.irrev') && !rowOf(w, 'fake.caution'));
  btn(w.$('ws-root'), '전체').click();
  btn(w.$('ws-root'), '성능').click();
  check('꼬리표 거르기', !!rowOf(w, 'fake.caution') && !rowOf(w, 'fake.safe'));
  btn(w.$('ws-root'), '모든 꼬리표').click();
  btn(w.$('ws-root'), '위험 숨기기').click();
  check('[위험 숨기기] → 위험 등급 항목이 빠진다', !rowOf(w, 'fake.risk') && !rowOf(w, 'fake.irrev') && !!rowOf(w, 'fake.safe'));
  btn(w.$('ws-root'), '위험 숨기기').click();

  // 4) 안전 항목 하나: 미리보기 → [적용] — 경고 창 없음, 확인 토큰 요청 없음
  w.state.calls.length = 0;
  await pick(w, 'fake.safe');
  w.state.previewKeys = ['fake.safe'];
  const pv = w.calls('winset.preview');
  check('항목을 고르면 winset.preview {items:[{key,direction}]}', pv.length === 1 && JSON.stringify(pv[0].args) === '{"items":[{"key":"fake.safe","direction":"on"}]}', pv);
  const pane = textOf(w.$('ws-root'));
  check('미리보기: 지금 값 → 바꿀 값 · 되돌리는 법 · 반영 시점 · 근거 제목', pane.includes('값 없음(Windows 기본) → 1') && pane.includes('다시 끄면 됩니다') && pane.includes('바로 반영됩니다') && pane.includes('Doc'), pane.slice(-400));
  check('아래 고정 줄 "고른 항목 1 · 위험 0 · 관리자 필요 0"', pane.includes('고른 항목 1 · 위험 0 · 관리자 필요 0'));
  const apply = byClass(w.$('ws-root'), 'ws-apply')[0];
  check('[적용] 활성', !apply.disabled);
  apply.click();
  await settle();
  check('위험 항목이 없으면 경고 창 없이 winset.apply {preview_token} 만(확인 토큰 요청 없음)', dialogs(w).length === 0 && w.calls('winset.confirm_risk').length === 0 && w.calls('winset.apply').length === 1 && Object.keys(w.calls('winset.apply')[0].args).join() === 'preview_token' && w.calls('winset.apply')[0].args.preview_token === w.state.lastToken, w.calls('winset.apply'));
  check('결과 한 줄 = 본체가 준 result_line', textOf(byClass(w.$('ws-root'), 'ws-result-line')[0]) === '1개 적용됨 · 0개 적용 안 됨 · 0개 실패 · 0개 건너뜀');
  check('결과 한 줄은 마디(" · ")마다 nowrap 조각 — "0개 건너뜀" 이 갈라지지 않는다(R-035)', byClass(byClass(w.$('ws-root'), 'ws-result-line')[0], 'ws-nb').map(textOf).join('|') === '1개 적용됨|0개 적용 안 됨|0개 실패|0개 건너뜀');
  check('미리보기에 전체 설명 줄(표에서는 한 줄 말줄임)', pane.includes('설명') && pane.includes('설명: 카메라 사용 표시'), pane.slice(-400));
  check('고른 개수 줄도 마디별 nowrap 조각("고른 항목 0"·"위험 0"·"관리자 필요 0")', byClass(byClass(w.$('ws-root'), 'ws-pv-counts')[0], 'ws-nb').length === 3);
  const descBtn = (key) => byClass(rowOf(w, key), 'ws-desc')[0];
  check('설명 칸: 말줄임 표시(data-ws-clamp) · title 에 전체 글 · 처음에는 접힘(aria-expanded=false)', descBtn('fake.caution').getAttribute('data-ws-clamp') === '1' && descBtn('fake.caution').getAttribute('title') === textOf(descBtn('fake.caution')) && descBtn('fake.caution').getAttribute('aria-expanded') === 'false');
  descBtn('fake.caution').click();
  check('설명 칸을 누르면 그 항목만 펼쳐진다(aria-expanded=true · ws-desc-open)', descBtn('fake.caution').getAttribute('aria-expanded') === 'true' && descBtn('fake.caution').classList.contains('ws-desc-open') && !descBtn('fake.safe').classList.contains('ws-desc-open'));
  btn(w.$('ws-root'), '적용됨만').click();
  btn(w.$('ws-root'), '적용됨만').click();
  check('표를 다시 그려도 펼친 항목은 펼쳐진 채(S.open)', descBtn('fake.caution').getAttribute('aria-expanded') === 'true');
  descBtn('fake.caution').click();
  check('다시 누르면 접힌다', descBtn('fake.caution').getAttribute('aria-expanded') === 'false');
  const css = sourceOf('style.css');
  check('CSS: 표 머리글·칸 nowrap, 낱말 중간 줄바꿈(break-all) 없음, 한국어 keep-all', /\.ws-table td, \.ws-table th \{[^}]*white-space: nowrap/.test(css) && /\.ws-table, [^{]*\{ word-break: keep-all/.test(css) && !/\.ws-[^{]*\{[^}]*word-break: break-all/.test(css));
  check('결과 뒤: 고른 항목 비움 · 상태 다시 읽기 · [되돌리기]·[변경 기록 보기]', !checkOf(w, 'fake.safe').checked && w.calls('winset.status').length >= 1 && !!btn(w.$('ws-root'), '되돌리기') && !!btn(w.$('ws-root'), '변경 기록 보기'));
  btn(w.$('ws-root'), '변경 기록 보기').click();
  check('[변경 기록 보기] → 설정 탭으로', w.state.shown.includes('settings'));

  // 5) 위험 경고 창 — 기본 [취소], I 등급 첫 줄, 항목별 체크, [실행] 은 따로
  w = makeWorld();
  await w.open();
  await pick(w, 'fake.safe');
  await pick(w, 'fake.risk');
  await pick(w, 'fake.irrev');
  w.state.previewKeys = ['fake.safe', 'fake.risk', 'fake.irrev'];
  check('위험 2·안전 1 고름 → 줄 "고른 항목 3 · 위험 2 · 관리자 필요 0"', textOf(w.$('ws-root')).includes('고른 항목 3 · 위험 2 · 관리자 필요 0'));
  w.state.calls.length = 0;
  byClass(w.$('ws-root'), 'ws-apply')[0].click();
  await settle();
  let dlg = dialogs(w)[0];
  check('[적용] → 경고 창이 열린다(applied 호출 아직 없음)', !!dlg && w.calls('winset.apply').length === 0 && w.calls('winset.confirm_risk').length === 0);
  check('경고 창 제목 = 본체 문구 표의 winset.warn.title', textOf(byTag(dlg, 'h2')[0]) === KO['winset.warn.title']);
  const cancelBtn = () => btn(dialogs(w)[0], '취소');
  const runBtn = () => btn(dialogs(w)[0], '실행');
  check('기본 선택 = [취소] — 처음 초점이 [취소](Enter 가 곧 취소)', w.doc.activeElement === cancelBtn() && w.doc.activeElement !== runBtn());
  check('위험 항목만 목록(2개) · 안전 항목은 목록에 없음 · 항목별 체크 기본 켬', byClass(dlg, 'ws-warn-item').length === 2 && byTag(dlg, 'input').every((i) => i.checked) && !textOf(dlg).includes('카메라 사용 표시'));
  check('항목마다 잃는 것 한 줄(warn) + 등급 글자(위험 S / 위험 SI)', textOf(dlg).includes('네트워크의 다른 사람이 연결할 수 있게 됩니다') && textOf(dlg).includes('지운 기록은 복구할 수 없습니다') && textOf(dlg).includes('위험 SI'));
  check('I 등급이 있으면 첫 줄 "되돌릴 수 없습니다"(본체 문구) 보임', !byClass(dlg, 'ws-irrev')[0].hidden && textOf(byClass(dlg, 'ws-irrev')[0]) === KO['winset.warn.irreversible_first_line']);
  check('"안전·주의 항목 1개는 함께 적용됩니다" 한 줄', textOf(dlg).includes('안전·주의 항목 1개는 함께 적용됩니다'));
  const boxes = byTag(dlg, 'input');
  boxes[1].checked = false;
  boxes[1].dispatchEvent({ type: 'change' });
  check('I 등급 항목 체크를 풀면 첫 줄이 사라진다', byClass(dlg, 'ws-irrev')[0].hidden && !runBtn().disabled);
  boxes[0].checked = false;
  boxes[0].dispatchEvent({ type: 'change' });
  check('체크가 하나도 없으면 [실행] 비활성', runBtn().disabled);
  boxes[0].checked = true;
  boxes[0].dispatchEvent({ type: 'change' });

  // 5a) [실행] — 체크 해제한 항목은 excluded 로(키 목록에서 빠진다) → confirm_risk → apply(risk_token)
  runBtn().click();
  await settle();
  const cr = w.calls('winset.confirm_risk');
  const ap = w.calls('winset.apply');
  check('[실행] → winset.confirm_risk {preview_token, keys:[체크 남은 위험 항목만]}', cr.length === 1 && JSON.stringify(cr[0].args.keys) === '["fake.risk"]' && typeof cr[0].args.preview_token === 'string', cr);
  const pos = (cmd) => w.state.calls.findIndex((c) => c.cmd === cmd);
  check('그 다음 winset.apply {preview_token, risk_token} — 호출 순서 confirm_risk → apply(같은 미리보기 토큰)', ap.length === 1 && ap[0].args.risk_token === 'risk-fake.risk' && ap[0].args.preview_token === cr[0].args.preview_token && pos('winset.confirm_risk') < pos('winset.apply'), w.state.calls.map((c) => c.cmd));
  check('경고 창이 닫힌 뒤 문서에 대화상자·덮개가 남지 않는다(오버레이 함정)', dialogs(w).length === 0 && find(w.doc.body, (n) => /overlay|scrim|backdrop|modal/.test(n.className)).length === 0);
  const clearBtn = btn(w.$('ws-root'), '선택 해제');
  check('창이 닫힌 뒤 다른 단추가 눌린다([선택 해제] 는 문서에 있고 비활성이 아니다)', !!clearBtn && clearBtn.isConnected && !clearBtn.disabled);

  // 5b) [취소] → 묶음 전체 취소 / 위험 항목만 빼고 진행 — 기본 = 전체 취소
  w = makeWorld();
  await w.open();
  await pick(w, 'fake.safe');
  await pick(w, 'fake.risk');
  w.state.calls.length = 0;
  byClass(w.$('ws-root'), 'ws-apply')[0].click();
  await settle();
  btn(dialogs(w)[0], '취소').click();
  await settle();
  dlg = dialogs(w)[0];
  check('[취소] → "묶음 전체를 취소할까요, 위험 항목만 빼고 진행할까요?" 두 선택지(창은 하나만)', dialogs(w).length === 1 && textOf(dlg).includes(KO['winset.warn.cancel_ask']) && !!btn(dlg, '전체 취소') && !!btn(dlg, '위험 항목만 빼고 진행'));
  check('기본 = 전체 취소(처음 초점)', w.doc.activeElement === btn(dlg, '전체 취소'));
  dlg.dispatchEvent({ type: 'cancel', preventDefault() {} });
  await settle();
  check('Esc(cancel 이벤트) = 전체 취소 → 창 닫힘 · apply·confirm_risk 호출 없음 · 안내 한 줄', dialogs(w).length === 0 && w.calls('winset.apply').length === 0 && w.calls('winset.confirm_risk').length === 0 && textOf(w.$('ws-root')).includes('취소했습니다. 아무것도 바꾸지 않았습니다.'));
  check('전체 취소 뒤에도 고른 항목은 그대로(아무것도 바뀌지 않았다)', checkOf(w, 'fake.safe').checked && checkOf(w, 'fake.risk').checked);
  // Esc 로 첫 창을 닫아도 같다
  byClass(w.$('ws-root'), 'ws-apply')[0].click();
  await settle();
  dialogs(w)[0].dispatchEvent({ type: 'cancel', preventDefault() {} });
  await settle();
  check('첫 경고 창 Esc = [취소] 와 같다(두 선택지 창이 뜬다)', dialogs(w).length === 1 && textOf(dialogs(w)[0]).includes(KO['winset.warn.cancel_ask']));
  btn(dialogs(w)[0], '위험 항목만 빼고 진행').click();
  await settle();
  const pvs = w.calls('winset.preview');
  const last = pvs[pvs.length - 1];
  check('"위험 항목만 빼고 진행" → 위험 항목을 뺀 목록으로 winset.preview 를 다시', JSON.stringify(last.args) === '{"items":[{"key":"fake.safe","direction":"on"}]}', last);
  check('→ 확인 토큰 없이 winset.apply(위험 항목 없음) · confirm_risk 없음 · 위험 항목 체크가 풀림', w.calls('winset.apply').length === 1 && w.calls('winset.apply')[0].args.risk_token === undefined && w.calls('winset.confirm_risk').length === 0 && !checkOf(w, 'fake.risk').checked && dialogs(w).length === 0);

  // 5c) 탭을 떠나면(closeAll) 기다리던 흐름은 취소로 끝나고 단추가 다시 살아난다
  w = makeWorld();
  await w.open();
  await pick(w, 'fake.risk');
  byClass(w.$('ws-root'), 'ws-apply')[0].click();
  await settle();
  w.PC.wsUi.closeAll();
  await settle();
  check('closeAll(탭 떠남) → 창 닫힘 · 적용 호출 없음 · [적용] 다시 활성(멈춰 있지 않다)', dialogs(w).length === 0 && w.calls('winset.apply').length === 0 && !byClass(w.$('ws-root'), 'ws-apply')[0].disabled);

  // 5d) 브라우저가 cancel 을 건너뛰고 대화상자를 스스로 닫아도(close 이벤트만) 기다리는 흐름은 취소로 끝난다
  w = makeWorld();
  await w.open();
  await pick(w, 'fake.risk');
  byClass(w.$('ws-root'), 'ws-apply')[0].click();
  await settle();
  dialogs(w)[0].dispatchEvent({ type: 'close' });
  await settle();
  check('close 이벤트만 와도(브라우저가 스스로 닫음) 취소로 끝난다 — 적용 호출 없음 · [적용] 다시 활성', dialogs(w).length === 0 && w.calls('winset.apply').length === 0 && !byClass(w.$('ws-root'), 'ws-apply')[0].disabled);

  // 5e) 5초 갱신은 표를 다시 그리지 않는다(입력·키보드 초점 유지) — 카탈로그는 60초 안이면 다시 받지 않는다
  w = makeWorld();
  await w.open();
  const rowBefore = rowOf(w, 'fake.safe');
  const catalogCalls = w.calls('winset.catalog').length;
  await w.PC.winset.refresh();
  await settle();
  check('5초 갱신: 같은 상태면 표 행 노드가 그대로 · 카탈로그를 다시 받지 않는다 · 상태만 다시 읽는다', rowOf(w, 'fake.safe') === rowBefore && w.calls('winset.catalog').length === catalogCalls && w.calls('winset.status').length >= 2);
  w.state.status['fake.safe'] = { state: 'applied' };
  await w.PC.winset.refresh();
  await settle();
  check('상태가 바뀌면 그 칸만 새로 그려진다(● 적용됨)', textOf(byClass(rowOf(w, 'fake.safe'), 'ws-state')[0]) === '● 적용됨');

  // 6) 숫자 항목
  w = makeWorld();
  await w.open();
  await pick(w, 'fake.number');
  const num = byClass(rowOf(w, 'fake.number'), 'ws-number')[0];
  check('숫자 항목: 고르면 입력 칸(최소·최대·단위)이 생긴다', !!num && num.getAttribute('min') === '0' && num.getAttribute('max') === '100' && num.getAttribute('step') === '5' && textOf(rowOf(w, 'fake.number')).includes('ms'));
  num.value = '40';
  num.dispatchEvent({ type: 'input' });
  await w.timersRun();
  const lastPv = w.calls('winset.preview').pop();
  check('입력한 숫자가 winset.preview 의 number 로', lastPv.args.items[0].number === 40 && lastPv.args.items[0].direction === 'set', lastPv);

  // 7) 응답 모양 오류 · 문구 누락
  w = makeWorld({ noShape: true });
  w.state.shapeBreak = 'catalog';
  await w.open();
  check('필수 필드가 없는 카탈로그 → 오류 한 줄(표는 안 깨짐)', textOf(w.$('ws-root')).includes('본체 응답 형식이 이 화면과 맞지 않습니다') && find(w.$('ws-root'), (n) => n.localName === 'tr' && n.dataset.key).length === 0);
  w = makeWorld({ noShape: true, core: { 'winset.preview': () => ({ rows: [{ key: 'x' }], risk_items: [], has_irreversible: false, preview_token: 't', expires_at_ms: 1 }) } });
  await w.open();
  await pick(w, 'fake.safe');
  check('필드가 빠진 미리보기 → 오류 한 줄 · [적용] 비활성', textOf(w.$('ws-root')).includes('본체 응답 형식이 이 화면과 맞지 않습니다') && byClass(w.$('ws-root'), 'ws-apply')[0].disabled);
  w = makeWorld({ noShape: true, core: { 'winset.catalog': () => ({ catalog_version: 1, items: KEYS.map((k) => Object.assign(catalogItem(k, 'ko'), { extra_field_from_future: 1 })) }) } });
  await w.open();
  check('모르는 필드는 무시한다', find(w.$('ws-root'), (n) => n.localName === 'tr' && n.dataset.key).length === 7);
  w = makeWorld({ dropKeys: ['winset.status.not_applied', 'winset.grade.safe'] });
  await w.open();
  check('문구 키가 표에 없으면 빈 칸이 아니라 키가 그대로 보인다', textOf(byClass(rowOf(w, 'fake.safe'), 'ws-state')[0]).includes('winset.status.not_applied') && textOf(byClass(rowOf(w, 'fake.safe'), 'ws-grade')[0]) === 'winset.grade.safe' && w.PC.wsText.missing().includes('winset.grade.safe'));
  w = makeWorld({ noShape: true, core: { 'i18n.table': () => ({ lang: 'ko', table: {} }) } });
  await w.open();
  // R13 T-A1b: 보충 표를 비운 뒤로는 문구 표 자체를 못 받으면 화면 안에 문구가 하나도 없다 — 오류 줄은 빈 칸이 아니라 키 그대로 보인다(누락이 드러나는 규칙)
  const shapeLine = byClass(w.$('ws-root'), 'ws-error')[0];
  check('문구 표 응답이 틀리면(version 없음) 오류 한 줄(표가 없으니 키 그대로: winset.ui.err_shape)', !!shapeLine && !shapeLine.hidden && textOf(shapeLine) === 'winset.ui.err_shape', shapeLine && textOf(shapeLine));
  w = makeWorld({ core: { 'winset.status': () => { throw { code: 'LOCAL_REFUSED', message_ko: '이 실행에서는 Windows 설정을 쓸 수 없습니다', message: 'x' }; } } });
  await w.open();
  check('상태 읽기 실패 → 표는 그대로 · 오류 코드의 문구가 한 줄', find(w.$('ws-root'), (n) => n.localName === 'tr' && n.dataset.key).length === 7 && textOf(byClass(w.$('ws-root'), 'ws-error')[0]).length > 0 && !byClass(w.$('ws-root'), 'ws-error')[0].hidden, textOf(byClass(w.$('ws-root'), 'ws-error')[0]));
  w = makeWorld({ core: { 'winset.catalog': () => ({ catalog_version: 1, items: [] }) } });
  await w.open();
  check('항목이 하나도 없으면(이번 판 빈 카탈로그) 안내 한 줄', textOf(w.$('ws-root')).includes('이 버전에서 조정할 수 있는 항목이 아직 없습니다'));

  // 7b) [R13 T-A1b] 공통 이름 PC.t — 보충 표를 비운 뒤에도 본체 표만으로 다 그린다, 옛 이름 PC.wsText 는 같은 함수의 별칭
  w = makeWorld();
  w.state.history = [{ id: 1, batch_id: 1, origin: 'apply', batch_started_ms: 1700000000000, key: 'fake.safe', name: 'n', direction: 'on', scope: 'user', grade: 'safe', warned: false, irreversible: false, result: 'ok', error_code: null, state: 'applied', applied_at_ms: 1700000000000, reverted_at_ms: null, revert_batch_id: null, before: { absent: true }, after: { dword: 1 }, verified: { dword: 1 }, can_revert: true, can_mark_done: false, risky_revert: false }];
  await w.open();
  await w.openSettings();
  const T = w.PC.t;
  check('PC.t 는 함수 + ready·load·onChange·error·lang·isLoaded·missing·shapeError', typeof T === 'function' && ['ready', 'load', 'onChange', 'error', 'lang', 'isLoaded', 'missing', 'shapeError'].every((k) => typeof T[k] === 'function'));
  check('PC.wsText 는 같은 함수의 별칭(ensure = ready, t = PC.t, errorText = error, onChange·load 같음)', w.PC.wsText.ensure === T.ready && w.PC.wsText.errorText === T.error && w.PC.wsText.onChange === T.onChange
    && w.PC.wsText.load === T.load && w.PC.wsText.t('winset.ui.tab') === T('winset.ui.tab') && T('winset.ui.tab') === KO['winset.ui.tab']);
  check('PC.t 자리 표시자: 준 이름은 채우고 없는 이름은 {이름} 그대로', T('winset.ui.cat_count', { applied: 2, total: 5 }) === '2/5' && T('winset.ui.cat_count', { applied: 2 }) === '2/{total}');
  check('PC.t.error 순서: message(구체 문구) → error.<code> 일반 문구 → message_ko → code · errorMessage 는 같은 함수', T.error({ code: 'AUTH_FAILED', message: 'm', message_ko: 'k' }) === 'm'
    && T.error({ code: 'AUTH_FAILED', message: '', message_ko: 'k' }) === KO['error.auth_failed'] && T.error({ code: 'AUTH_FAILED' }) === KO['error.auth_failed'] && T.errorMessage === T.error
    && T.error({ code: 'NO_SUCH_CODE_X', message: 'm', message_ko: 'k' }) === 'm' && T.error({ code: 'NO_SUCH_CODE_X', message_ko: 'k' }) === 'k'
    && T.error({ code: 'NO_SUCH_CODE_X' }) === 'NO_SUCH_CODE_X' && T.error(null) === KO['winset.ui.err_unknown'] && T.error({ code: 'BAD_SHAPE' }) === KO['winset.ui.err_shape']);
  check('보충 표 없이(본체 표만) 그린 Windows 설정 탭·언어 칸·변경 기록 칸(한국어)에 키 꼴 글자 0 · 찾지 못한 키 0',
    !KEYFORM.test(shownText(w)) && T.missing().length === 0, [shownText(w).match(KEYFORM), T.missing()]);
  let heard = [];
  const off = T.onChange((l) => heard.push(l));
  const ready = T.ready();
  check('PC.t.ready() 는 이미 받았으면 바로 끝나는 Promise', !!ready && typeof ready.then === 'function' && (await ready) === 'ko');
  byClass(w.$('card-language'), 'ws-lang')[2].click();
  await settle();
  check('언어를 바꾸면 PC.t.onChange 구독자가 새 언어로 불린다', JSON.stringify(heard) === '["en"]', heard);
  check('같은 화면(영어)에도 키 꼴 글자 0 · 찾지 못한 키 0 · 한글 0', !KEYFORM.test(shownText(w)) && T.missing().length === 0 && !/[가-힣]/.test(shownText(w).split(EN['i18n.language.ko']).join('')),
    [shownText(w).match(KEYFORM), T.missing(), (shownText(w).match(/[가-힣]+/g) || []).slice(0, 5)]);
  off();
  w.state.lang = 'ko';
  w.state.ui_language = 'ko';
  await T.load();
  await settle();
  check('끊은 구독자는 다시 불리지 않는다 · 다시 한국어로 그린다', JSON.stringify(heard) === '["en"]' && textOf(w.$('tab-winset')) === KO['winset.ui.tab'], heard);
  heard = [];
  const boom = T.onChange(() => { throw new Error('일부러'); });
  T.onChange((l) => heard.push(l));
  w.state.lang = 'en';
  await T.load();
  await settle();
  check('한 구독자가 실패해도 나머지 구독자는 불린다', JSON.stringify(heard) === '["en"]' && textOf(w.$('tab-winset')) === EN['winset.ui.tab'], heard);
  boom();
  check('대조군: 키 꼴 검사는 키 그대로 보인 글자를 잡는다', KEYFORM.test('a winset.ui.tab b') && KEYFORM.test('memory.claude.title') && !KEYFORM.test('Windows settings · 3.5 GB'));

  // 8) 언어: 설정 탭 [English] → config.set ui_language → 표를 다시 받아 영어로
  w = makeWorld();
  await w.open();
  await w.openSettings();
  const lang = byClass(w.$('card-language'), 'ws-lang');
  check('언어 칸: 자동(한국어) / 한국어 / English 세 단추, 저장값(auto)이 눌림', lang.length === 3 && textOf(lang[0]) === '자동(한국어)' && textOf(lang[1]) === '한국어' && textOf(lang[2]) === 'English' && lang[0].getAttribute('aria-pressed') === 'true');
  lang[2].click();
  await settle();
  const setCall = w.calls('config.set')[0];
  check('[English] → config.set {key:ui_language, value:en}', JSON.stringify(setCall && setCall.args) === '{"key":"ui_language","value":"en"}');
  check('저장 뒤 i18n.table 을 다시 받는다(새 언어 표)', w.calls('i18n.table').length >= 2);
  check('탭 이름·등급·범주·상태가 영어로', textOf(w.$('tab-winset')) === 'Windows settings' && textOf(byClass(rowOf(w, 'fake.safe'), 'ws-grade')[0]) === 'Safe' && textOf(w.$('ws-root')).includes('Privacy 0/2') && textOf(byClass(rowOf(w, 'fake.safe'), 'ws-state')[0]) === '○ Not applied', textOf(byClass(rowOf(w, 'fake.safe'), 'ws-state')[0]));
  check('언어 칸도 영어로(Auto (English) 아님 — 저장값이 en)', textOf(byTag(w.$('card-language'), 'h2')[0]) === 'Display language' && byClass(w.$('card-language'), 'ws-lang').find((b) => b.dataset.value === 'en').getAttribute('aria-pressed') === 'true');
  const s2 = byClass(w.$('ws-root'), 'ws-search')[0];
  s2.value = 'camera';
  s2.dispatchEvent({ type: 'input' });
  check('영어 검색: 현재 언어의 이름으로 찾는다', !!rowOf(w, 'fake.safe') && !rowOf(w, 'fake.risk'));
  w.state.calls.length = 0;
  s2.value = '';
  s2.dispatchEvent({ type: 'input' });
  await pick(w, 'fake.risk');
  byClass(w.$('ws-root'), 'ws-apply')[0].click();
  await settle();
  check('영어 경고 창: 제목·[Cancel] 기본·[Run]', textOf(byTag(dialogs(w)[0], 'h2')[0]) === EN['winset.warn.title'] && w.doc.activeElement === btn(dialogs(w)[0], 'Cancel') && !!btn(dialogs(w)[0], 'Run'));
  btn(dialogs(w)[0], 'Cancel').click();
  await settle();
  check('영어 [취소] 뒤 두 선택지: Cancel everything / Continue without the high-risk items', !!btn(dialogs(w)[0], 'Cancel everything') && !!btn(dialogs(w)[0], 'Continue without the high-risk items') && w.doc.activeElement === btn(dialogs(w)[0], 'Cancel everything'));
  btn(dialogs(w)[0], 'Cancel everything').click();
  await settle();

  // 9) 변경 기록 + 되돌리기
  const hrow = (id, patch) => Object.assign({ id, batch_id: 5, origin: 'apply', batch_started_ms: 1700000000000, key: 'fake.safe', name: '카메라 사용 표시', direction: 'on', scope: 'user', grade: 'safe', warned: false, irreversible: false, result: 'ok', error_code: null, state: 'applied', applied_at_ms: 1700000000000, reverted_at_ms: null, revert_batch_id: null, before: { absent: true }, after: { dword: 1 }, verified: { dword: 1 }, can_revert: true, can_mark_done: false, risky_revert: false }, patch || {});
  w = makeWorld();
  w.state.history = [hrow(11), hrow(12, { key: 'fake.risk', name: '원격 지원 켜기', direction: 'off', risky_revert: true, state: 'applied' }), hrow(13, { batch_id: 4, state: 'revert_failed', can_revert: true, can_mark_done: true, key: 'fake.caution', name: '시작 지연 줄이기' })];
  await w.open();
  await w.openSettings();
  const hc = w.$('card-winset-history');
  check('변경 기록 칸: 묶음 접이식(2개) · 행마다 이름 · 결과 · 상태 · 전 값 → 바꾼 값', byClass(hc, 'ws-batch').length === 2 && textOf(hc).includes('카메라 사용 표시') && textOf(hc).includes('적용됨') && textOf(hc).includes('값 없음(Windows 기본) → 1') && textOf(hc).includes('되돌리기 실패'));
  check('winset.history 는 limit 50 으로', JSON.stringify(w.calls('winset.history')[0].args) === '{"filter":{"limit":50}}');
  const detailsBefore = byClass(hc, 'ws-batch')[0];
  await w.PC.wsHistory.refresh();
  check('변경 기록 5초 갱신: 같은 기록이면 다시 그리지 않는다(펼친 묶음 유지)', byClass(hc, 'ws-batch')[0] === detailsBefore);
  btn(hc, '완료로 표시').click();
  await settle();
  check('[완료로 표시] → winset.mark_revert_done {change_id:13}', JSON.stringify(w.calls('winset.mark_revert_done')[0].args) === '{"change_id":13}');
  w.state.calls.length = 0;
  byClass(hc, 'ws-revert').find((b) => b.dataset.id === '11').click();
  await settle();
  check('안전한 되돌리기 = 경고 창 없이 winset.revert {change_ids:[id]}', dialogs(w).length === 0 && w.calls('winset.confirm_risk').length === 0 && JSON.stringify(w.calls('winset.revert')[0].args) === '{"change_ids":[11]}', w.state.calls);
  w.state.calls.length = 0;
  byClass(hc, 'ws-revert').find((b) => b.dataset.id === '12').click();
  await settle();
  dlg = dialogs(w)[0];
  check('되돌리는 방향이 위험이면 같은 경고 창(체크 잠김) · 기본 [취소]', !!dlg && byTag(dlg, 'input').every((i) => i.checked && i.disabled) && w.doc.activeElement === btn(dlg, '취소') && textOf(dlg).includes('원격 지원 켜기'));
  btn(dlg, '취소').click();
  await settle();
  check('되돌릴 때 [취소] 는 곧바로 취소(위험만 빼기 없음) · revert 호출 없음', dialogs(w).length === 0 && w.calls('winset.revert').length === 0);
  byClass(hc, 'ws-revert').find((b) => b.dataset.id === '12').click();
  await settle();
  btn(dialogs(w)[0], '실행').click();
  await settle();
  const crv = w.calls('winset.confirm_risk')[0];
  const rv = w.calls('winset.revert')[0];
  check('[실행] → confirm_risk {revert:{change_ids:[12]}, keys:[fake.risk]} → revert {change_ids:[12], risk_token}', crv && JSON.stringify(crv.args) === '{"revert":{"change_ids":[12]},"keys":["fake.risk"]}' && rv && rv.args.risk_token === 'risk-fake.risk' && JSON.stringify(rv.args.change_ids) === '[12]', [crv, rv]);
  w.state.calls.length = 0;
  byClass(hc, 'ws-revert-all')[0].click();
  await settle();
  check('[전체 되돌리기] → 확인 대화(기본 [취소]) — 누르기 전에는 revert 호출 없음', dialogs(w).length === 1 && w.doc.activeElement === btn(dialogs(w)[0], '취소') && w.calls('winset.revert').length === 0);
  btn(dialogs(w)[0], '전체 되돌리기').click();
  await settle();
  const hv = w.calls('winset.history').find((c) => c.args.filter.revertible_only);
  check('확인 → 위험 여부를 가리려 revertible_only 로 받고 → 되돌리는 방향이 위험인 항목의 경고 창(체크 잠김, 기본 [취소])', !!hv && dialogs(w).length === 1 && textOf(byTag(dialogs(w)[0], 'h2')[0]) === KO['winset.warn.title'] && byTag(dialogs(w)[0], 'input').every((i) => i.disabled) && w.doc.activeElement === btn(dialogs(w)[0], '취소') && w.calls('winset.revert').length === 0);
  btn(dialogs(w)[0], '실행').click();
  await settle();
  check('전체 되돌리기 위험 확인 → winset.confirm_risk {revert:{all:true}, keys}', JSON.stringify(w.calls('winset.confirm_risk')[0].args) === '{"revert":{"all":true},"keys":["fake.risk"]}', w.calls('winset.confirm_risk'));
  check('전체 되돌리기 최종 호출', JSON.stringify(w.calls('winset.revert')[0].args) === '{"all":true,"risk_token":"risk-fake.risk"}', w.calls('winset.revert'));
  check('변경 기록 칸 문구 누락 0(키가 그대로 보이지 않는다)', !/winset\.[a-z]+\.[a-z_.]+/.test(textOf(hc)), textOf(hc).slice(0, 200));

  // 9b) 값 표기 — 레지스트리 값 형(없음·dword·qword·sz)과 사용자 설정 API 값(spi·spi_flags·shell), 배열, 읽지 못함
  const vt = w.PC.wsModel.valueText;
  check('값 표기: dword·qword·sz·spi·spi_flags·shell·배열·null·absent', vt({ dword: 7 }) === '7' && vt({ qword: 9 }) === '9' && vt({ sz: 'Dark' }) === 'Dark' && vt({ spi: 31 }) === '31' && vt({ spi_flags: 3 }) === '3'
    && vt({ shell: 1 }) === '1' && vt([{ dword: 1 }, { dword: 2 }]) === '1 + 2' && vt(null) === '읽지 못함' && vt({ absent: true }) === '값 없음(Windows 기본)' && vt({ unknown: 1 }) === '읽지 못함');

  // 9c) R13 T-C 원래대로 돌아간 설정 줄 — 없으면 숨김, 있으면 이름·등급·발견 시각·[다시 적용]·[무시], 두 언어, 위험 항목은 경고 창(체크 잠김)
  const driftRow = (id, key, grade, reasons) => ({ id, key, name: '', direction: 'on', scope: 'user', grade, risk_reasons: reasons || null, detected_at_ms: 1764000000000, after: { dword: 1 }, can_reapply: true });
  w = makeWorld();
  await w.open();
  check('되돌려진 설정이 없으면 줄이 숨는다(winset.drift_list 는 읽는다)', w.calls('winset.drift_list').length >= 1 && byClass(w.$('ws-root'), 'ws-drift')[0].hidden === true);
  w = makeWorld({ drifts: [driftRow(31, 'fake.safe', 'safe'), driftRow(32, 'fake.risk', 'risk', 'S')] });
  await w.open();
  let box = byClass(w.$('ws-root'), 'ws-drift')[0];
  check('되돌려진 설정 2개 → 줄이 보이고 제목·안내·이름 두 개·[모두 다시 적용]·[모두 무시]', !box.hidden && textOf(box).includes('원래대로 돌아간 설정 2개') && textOf(box).includes(KO['winset.ui.drift_hint'])
    && textOf(box).includes('카메라 사용 표시') && textOf(box).includes('원격 지원 켜기') && !!btn(box, '모두 다시 적용…') && !!btn(box, '모두 무시'), textOf(box));
  // R13 T-F 7: 되돌려짐 줄의 발견 시각은 표·목록 줄 안 날짜(올해 "월-일 시:분", 연도가 다르면 연도 포함 — 이 가짜 값은 2025 년)
  check('발견 시각 = 표 줄 날짜 규칙(shortDateTime) — 연도가 다르면 연도 포함', textOf(box).includes(KO['winset.ui.drift_found'].replace('{at}', w.PC.format.shortDateTime(1764000000000))) && /\d{4}-\d\d-\d\d \d\d:\d\d 발견/.test(textOf(box)), textOf(box));
  check('[다시 적용…] 은 확인 창으로 이어지므로 줄임표를 붙인다(R13 T-F 6)', !!btn(box, '다시 적용…') && !btn(box, '다시 적용'));
  check('등급은 글자 배지(색만이 아님)', byClass(box, 'ws-grade').length === 2 && textOf(box).includes(KO['winset.grade.risk']));
  w.state.calls.length = 0;
  byTag(find(box, (n) => n.localName === 'tr' && n.dataset.id === '31')[0], 'button').find((b) => textOf(b) === '무시').click();
  await settle();
  box = byClass(w.$('ws-root'), 'ws-drift')[0];
  check('[무시] → winset.drift_dismiss {change_ids:[31]} → 목록에서 빠짐 · 안내 한 줄', JSON.stringify(w.calls('winset.drift_dismiss')[0].args) === '{"change_ids":[31]}' && !textOf(box).includes('카메라 사용 표시') && textOf(box).includes(KO['winset.ui.drift_ignored']), textOf(box));
  w.state.calls.length = 0;
  w.state.previewKeys = ['fake.risk'];
  btn(box, '다시 적용…').click();
  await settle();
  let dlg2 = dialogs(w)[0];
  check('[다시 적용] → winset.preview {reapply:[32]} → 위험 항목이라 경고 창(체크 잠김) · 아직 적용 없음', JSON.stringify(w.calls('winset.preview')[0].args) === '{"reapply":[32]}' && !!dlg2
    && byTag(dlg2, 'input').every((i) => i.checked && i.disabled) && w.calls('winset.apply').length === 0, w.state.calls);
  btn(dlg2, '취소').click();
  await settle();
  check('경고 창 [취소] → 적용·확인 호출 없음(자동 재적용 0)', dialogs(w).length === 0 && w.calls('winset.apply').length === 0 && w.calls('winset.confirm_risk').length === 0);
  btn(byClass(w.$('ws-root'), 'ws-drift')[0], '다시 적용…').click();
  await settle();
  btn(dialogs(w)[0], '실행').click();
  await settle();
  const dap = w.calls('winset.apply').pop();
  check('[실행] → confirm_risk(preview_token, keys) → apply(preview_token, risk_token) — 적용 탭과 같은 길', !!dap && dap.args.risk_token === 'risk-fake.risk' && JSON.stringify(w.calls('winset.confirm_risk').pop().args.keys) === '["fake.risk"]', w.state.calls);
  w = makeWorld({ lang: 'en', drifts: [driftRow(41, 'fake.safe', 'safe')] });
  await w.open();
  box = byClass(w.$('ws-root'), 'ws-drift')[0];
  check('영어: 제목·버튼·이름이 영어, 하나면 [모두 …] 없음', textOf(box).includes('1 of your settings changed back') && textOf(box).includes('Camera indicator') && !!btn(box, 'Re-apply…') && !!btn(box, 'Ignore') && !btn(box, 'Re-apply all…')
    && !/[가-힣]/.test(textOf(box)), textOf(box));
  check('되돌려진 설정 줄에 문구 키가 그대로 보이지 않는다', !KEYFORM.test(textOf(box)), textOf(box));

  // 10) 문구 키 검사 — 화면 파일이 부르는 키가 모두 본체 표에 있고, 두 언어의 자리 표시자가 같다
  const files = fs.readdirSync(ui).filter((f) => /^winset.*\.js$/.test(f));
  const codeOf = (f) => stripComments(sourceOf(f));
  const literal = /'((?:winset|i18n)\.[a-z0-9_.]*)'/g;
  const used = new Set();
  files.forEach((f) => {
    let m;
    const src = codeOf(f);
    while ((m = literal.exec(src)) !== null) used.add(m[1]);
  });
  const COMMANDS = new Set(['winset.catalog', 'winset.status', 'winset.preview', 'winset.confirm_risk', 'winset.apply', 'winset.history', 'winset.revert', 'winset.mark_revert_done', 'winset.drift_list', 'winset.drift_dismiss', 'i18n.table']);
  const dynamic = {
    'winset.cat.': ['perf', 'gpu', 'power', 'ux', 'service', 'privacy', 'ai', 'custom_desktop', 'custom_shell', 'custom_game', 'custom_system'],
    'winset.ui.scope_': ['user', 'machine', 'mixed'], 'winset.ui.col_': ['name', 'grade', 'scope', 'state'], 'winset.ui.origin_': ['apply', 'revert', 'revert_all', 'reapply'],
    'winset.status.': ['applied', 'not_applied', 'partial', 'unsupported_here', 'unreadable'],
    'winset.result.': ['ok', 'not_applied', 'unsupported_here', 'failed', 'declined', 'skipped', 'protected', 'pending'],
    'winset.state.': ['applied', 'not_applied', 'reverted', 'reverted_by_windows', 'revert_failed', 'irreversible', 'pending'],
    'winset.grade.': ['safe', 'caution', 'risk'], 'winset.risk.': ['s', 'i', 'b'], 'i18n.language.': ['auto', 'ko', 'en'],
  };
  const expanded = new Set();
  used.forEach((k) => {
    if (COMMANDS.has(k)) return;
    if (dynamic[k]) dynamic[k].forEach((x) => expanded.add(k + x));
    else expanded.add(k);
  });
  const absent = Array.from(expanded).filter((k) => !(k in CORE.ko));
  check('화면이 부르는 문구 키 ' + expanded.size + '개가 모두 본체 표에 있다(보충 표 없이)', absent.length === 0, absent);
  const ph = (s) => (s.match(/\{[a-z0-9_]+\}/g) || []).sort().join();
  const bad = Array.from(expanded).filter((k) => k in CORE.ko && (!CORE.ko[k].trim() || !CORE.en[k] || !CORE.en[k].trim() || ph(CORE.ko[k]) !== ph(CORE.en[k])));
  check('그 키들은 본체 표에서 두 언어 모두 비어 있지 않고 자리 표시자가 같다', bad.length === 0, bad);
  // R13 T-B3: 옛 보충 표 파일(winset-strings.js — 114키는 faf216c 에서 본체 표 dash_winset·dash_memory 로 옮기고 T-A1b 에서 비웠다)은 격리했다 — 되살아나지 않게 고정
  check('옛 보충 표 파일은 없다 · 문구 찾기(winset-text.js)는 보충 표를 읽지 않는다', !fs.existsSync(path.join(ui, 'winset-strings.js')) && files.indexOf('winset-strings.js') < 0 && !/wsStrings/.test(codeOf('winset-text.js')), files);
  const hangul = files.filter((f) => /[가-힣]/.test(codeOf(f)));
  check('winset*.js 의 코드에는 한국어 글자가 없다 — 문구는 키로만', hangul.length === 0, hangul);
  const html = fs.readFileSync(path.join(ui, 'index.html'), 'utf8');
  const order = files.map((f) => html.indexOf('<script src="' + f + '">'));
  // R13 T-B2: winset-text.js(PC.t)는 모든 화면이 쓰므로 index.html 에서 dom.js 바로 뒤로 올라갔다(R13 T-B3 에서 옛 보충 표 winset-strings 는 격리)
  const seq = ['winset-text', 'winset-model', 'winset-ui', 'winset-warn', 'winset-view', 'winset-preview', 'winset-history', 'winset-drift', 'winset-lang', 'winset', 'main'].map((n) => html.indexOf('<script src="' + n + '.js">'));
  check('index.html 이 winset*.js ' + files.length + '개를 의존 순서(text → model → ui → warn → view → preview → history → drift → lang → winset → main)로 싣는다', order.every((i) => i > 0) && files.length === 10 && seq.every((i, k) => i > 0 && (k === 0 || i > seq[k - 1])), seq);
  check('보낼 수 있는 명령은 계약의 것뿐(winset.* 11개 + i18n.table + config.get/set ui_language)', (() => {
    const sent = new Set();
    files.forEach((f) => { const re = /(?:call|bridge\.call)\(\s*'([a-z0-9_.]+)'/g; let m; const src = codeOf(f); while ((m = re.exec(src)) !== null) sent.add(m[1]); });
    const allowed = new Set([...COMMANDS, 'config.get', 'config.set']);
    return Array.from(sent).every((c) => allowed.has(c));
  })());
  check('가짜 응답은 모두 본체 응답 모양과 같았다(전 시나리오 — 일부러 틀리게 만든 응답 제외)', BAD.length === 0, BAD);
  // 음성 대조군 — 검사기가 실제로 나쁜 것을 잡는다(항상 통과하는 검사가 아니다)
  check('대조군: 모양 검사기는 필드가 빠진·종류가 다른 응답을 잡는다', mismatches({ statuses: [{ key: 'a' }] }, SHAPES['winset.status'][0], 'x').length > 0
    && mismatches({ statuses: 'x' }, SHAPES['winset.status'][0], 'x').length > 0 && mismatches({ statuses: [] }, SHAPES['winset.status'][0], 'x').length === 0);
  check('대조군: 문구 키 검사는 표에 없는 키를 잡는다', ['winset.ui.nope_nope'].filter((k) => !(k in CORE.ko)).length === 1);
  check('대조군: 한국어 글자 검사는 코드 속 한글을 잡고 주석 속 한글은 놓아 준다', /[가-힣]/.test(stripComments("const a = '가';")) && !/[가-힣]/.test(stripComments('/* 가 */ const a = 1; // 나\nconst b = 2;')));
  console.log('--- 합계 PASS ' + passed + ' / FAIL ' + failed);
  process.exit(failed === 0 ? 0 : 1);
}

main().catch((e) => { console.log('FAIL 예외 :: ' + (e && e.stack ? e.stack : e)); process.exit(2); });
