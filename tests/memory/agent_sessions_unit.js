'use strict';
/* 대시보드 홈 "Claude 세션 묶음" 카드(원장 R-042 — ui/dashboard/agent-sessions.js)의 브리지 없는 자기 시험. 앱을 띄우지 않는다(node 만, 외부 패키지 없음).
   진짜 index.html 모양(tests/r3/dash_dom_shim.js) 위에서 진짜 format.js·dom.js·winset-text.js·agent-sessions.js 를 돌리고,
   본체 명령은 가짜 브리지가 답한다. 문구 표는 본체 소스(crates/pcdeck-core/src/i18n/table/*.rs)에서 읽은 진짜 표뿐(옛 화면 보충 표 winset-strings.js 는 R13 T-B3 에서 격리했다).
   가짜 응답은 아래 CONTRACT(코어 crates/pcdeck-core/src/ipc/memory.rs 머리 주석의 응답 모양을 옮긴 것)와 매번 대조한다 —
   Rust 처리기가 만든 모양 파일(tests/r12/tools_payload_shapes.json 같은)은 이 명령에 아직 없다.

     node tests/memory/claude_sessions_unit.js <저장소 경로>

   시험 산출물(파일·폴더)을 만들지 않는다. 종료 코드: 0 = 모두 통과. */
const fs = require('fs');
const path = require('path');
const vm = require('vm');
const { Document, buildFromHtml, mismatches } = require('../r3/dash_dom_shim.js');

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

const settle = async () => { for (let i = 0; i < 40; i += 1) await new Promise((r) => setImmediate(r)); };
const sourceOf = (f) => fs.readFileSync(path.join(ui, f), 'utf8');
const stripComments = (src) => src.replace(/\/\*[\s\S]*?\*\//g, '').replace(/(^|[^:'"\\])\/\/.*$/gm, '$1');

// --- 진짜 문구 표(본체 소스에서) ---------------------------------------------------------------------------------------------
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
// 옛 화면 보충 표(winset-strings.js)는 R13 T-B3 에서 격리했다 — memory.claude.* 는 본체 표(dash_memory.rs)에만 있다
const KO = (k) => CORE.ko[k];
const EN = (k) => CORE.en[k];
// 화면에 키가 그대로 보였는가 — 문구 키 꼴(memory.claude.title · winset.ui.err_unknown …)
const KEYFORM = /\b(?:winset|memory|i18n|tools)\.[a-z0-9_]+(?:\.[a-z0-9_]+)*\b/;

// --- 응답 모양(코어 ipc/memory.rs 머리 주석) ---------------------------------------------------------------------------------
const CONTRACT = {
  ts_ms: 'number', masked: 'bool', claude_process_count: 'number',
  sessions: [{
    pid: 'number', started_ms: null, commit_bytes: null, total_commit_bytes: 'number', descendant_count: 'number', descendant_commit_bytes: 'number',
    descendant_unreadable_count: 'number', unverified_child_count: 'number', nested_claude_count: 'number',
    kinds: [{ name: 'string', source: 'string', process_count: 'number', commit_bytes: 'number', unreadable_count: 'number' }],
  }],
  duplicates: [{ label: 'string', process_count: 'number', session_count: 'number', total_commit_bytes: 'number' }],
};
const BAD = [];
const MIB = 1048576;
const GIB = 1073741824;
const T0 = Date.UTC(2026, 11, 7, 1, 0, 0);

function kind(name, source, n, mib, unreadable) {
  return { name: name, source: source, process_count: n, commit_bytes: mib * MIB, unreadable_count: unreadable || 0 };
}
function session(pid, startedMin, selfMib, kinds, patch) {
  const childMem = kinds.reduce((a, k) => a + k.commit_bytes, 0);
  const s = {
    pid: pid, started_ms: T0 + startedMin * 60000, commit_bytes: selfMib === null ? null : selfMib * MIB, total_commit_bytes: (selfMib || 0) * MIB + childMem,
    descendant_count: kinds.reduce((a, k) => a + k.process_count, 0), descendant_commit_bytes: childMem,
    descendant_unreadable_count: kinds.reduce((a, k) => a + k.unreadable_count, 0), unverified_child_count: 0, nested_claude_count: 0, kinds: kinds,
  };
  return Object.assign(s, patch || {});
}
const INJECT = '<img src=x onerror=alert(1)>';

/** 정상 + 중복: 오래된 세션(11-27 꼴) 둘이 figma·tradingview 를 따로 띄우고, 새 세션 하나는 중복 없음. 응답 순서 = 오래된 순. */
function normal() {
  return {
    ts_ms: T0 + 3600000, masked: false, claude_process_count: 4,
    sessions: [
      session(4100, 0, 420, [kind('figma-console-mcp', 'label', 3, 440), kind('tradingview-mcp', 'label', 2, 210), kind('cmd.exe', 'exe', 1, 4)]),
      session(5200, 10, 380, [kind('figma-console-mcp', 'label', 3, 440), kind('tradingview-mcp', 'label', 1, 105), kind('claude.exe', 'exe', 1, 300)], { nested_claude_count: 1 }),
      session(6300, 50, 2 * 1024, [kind(INJECT, 'label', 1, 12)]),
    ],
    duplicates: [
      { label: 'figma-console-mcp', process_count: 6, session_count: 2, total_commit_bytes: 880 * MIB },
      { label: 'tradingview-mcp', process_count: 3, session_count: 2, total_commit_bytes: 315 * MIB },
    ],
  };
}
function noDup() {
  const r = normal();
  r.sessions = [r.sessions[2]];
  r.claude_process_count = 1;
  r.duplicates = [];
  return r;
}
function unreadable() {
  return {
    ts_ms: T0, masked: false, claude_process_count: 1,
    sessions: [session(7100, null, null, [kind('node.exe', 'exe', 3, 90, 2), kind('playwright-mcp', 'label', 1, 60)], { started_ms: null, unverified_child_count: 1 })],
    duplicates: [],
  };
}
function masked() {
  const r = normal();
  r.masked = true;
  r.sessions.forEach((s) => s.kinds.forEach((k) => { k.name = '●●●'; }));
  r.duplicates.forEach((d) => { d.label = '●●●'; });
  return r;
}
const empty = () => ({ ts_ms: T0, masked: false, claude_process_count: 0, sessions: [], duplicates: [] });

// --- 세계 ---------------------------------------------------------------------------------------------------------------------
function makeWorld(answer, lang) {
  const doc = new Document();
  buildFromHtml(doc, sourceOf('index.html'));
  let clock = T0 + 3600000;
  class FakeDate extends Date {
    constructor(...a) { if (a.length) super(...a); else super(clock); }
    static now() { return clock; }
  }
  const sandbox = {
    document: doc, Date: FakeDate, Math: Math, JSON: JSON, Infinity: Infinity, isFinite: isFinite, String: String, Object: Object, Promise: Promise, Array: Array,
    setTimeout: () => 0, clearTimeout: () => {}, setInterval: () => 0, addEventListener: () => {},
  };
  sandbox.window = sandbox;
  vm.createContext(sandbox);
  const calls = [];
  const state = { answer: answer, safe: false };
  sandbox.PC = {
    // home.js 의 safe() 흉내 — 진짜 home.js 는 diagnostics.capabilities 의 runtime.safe_mode_this_run 을 담는다(아래 정적 검사로 연결을 본다)
    home: { safe: () => state.safe },
    bridge: {
      connected: true,
      on: () => {},
      call: (cmd, args, timeoutMs) => {
        calls.push({ cmd: cmd, args: args, timeoutMs: timeoutMs });
        if (cmd === 'i18n.table') {
          const L = lang === 'en' ? CORE.en : CORE.ko;
          return Promise.resolve({ lang: lang || 'ko', version: 1, table: L });
        }
        if (cmd !== 'memory.claude_sessions') return Promise.reject({ code: 'INTERNAL', message_ko: '가짜 브리지에 ' + cmd + ' 없음' });
        let v;
        try { v = state.answer(); } catch (e) { return Promise.reject(e); }
        if (!state.skipShape) {
          const m = mismatches(v, CONTRACT, cmd);
          if (m.length) BAD.push(m);
        }
        return Promise.resolve(v);
      },
    },
  };
  for (const f of ['format.js', 'names.js', 'dom.js', 'winset-text.js', 'agent-sessions.js']) {
    new vm.Script(sourceOf(f), { filename: f }).runInContext(sandbox);
  }
  const root = doc.getElementById('sess-root');
  const w = {
    doc, sandbox, calls, state, root,
    PC: sandbox.PC,
    cs: sandbox.PC.claudeSessions,
    sent: (cmd) => calls.filter((c) => c.cmd === cmd),
    text: () => root.textContent,
    q: (sel) => root.querySelectorAll(sel),
    advance: (ms) => { clock += ms; },
    open: async () => { sandbox.PC.claudeSessions.start(); await settle(); await sandbox.PC.claudeSessions.refresh(); await settle(); },
    // 다음 i18n.table 응답의 언어(설정 탭에서 화면 언어를 바꾼 것처럼)
    setLang: (l) => { lang = l; },
  };
  return w;
}
// R13 T-B3: 세션마다 <tbody> 하나 = 세션 행(tr.cs-main) + 전체 폭 보조 행(tr.cs-sub — 내역 칩)
const rowsOf = (w) => w.q('tr').filter((r) => r.classList.contains('cs-main'));
const subOf = (r) => r.parentNode.children.find((x) => x.classList.contains('cs-sub'));
const allEls = (el) => { const out = []; const walk = (n) => n.children.forEach((c) => { out.push(c); walk(c); }); walk(el); return out; };

async function main() {
  // 1) 정상 + 중복 있음
  let w = makeWorld(normal);
  await w.open();
  const rows = rowsOf(w);
  check('정상: 명령 memory.claude_sessions 를 인자 없이 1번, 다리 기다림 15초', w.sent('memory.claude_sessions').length === 1 && w.sent('memory.claude_sessions')[0].args === undefined && w.sent('memory.claude_sessions')[0].timeoutMs === 15000, w.calls);
  check('정상: 카드가 홈 패널의 상위 5 카드 다음 자리에 생긴다', (() => { const home = w.doc.getElementById('panel-home'); const kids = home.children; const iTop = kids.findIndex((k) => k.getAttribute('aria-labelledby') === 'h-top'); return kids[iTop + 1] === w.root && w.q('article')[0].getAttribute('aria-labelledby') === 'h-agent-sessions'; })());
  check('정상: 제목·머리글이 문구 표에서(한국어)', w.q('h2')[0].textContent === KO('memory.claude.title') && w.q('th').filter((x) => x.getAttribute('scope') === 'col').map((x) => x.textContent).join('|')
    === ['session', 'self', 'children', 'children_mem', 'total'].map((k) => KO('memory.claude.col.' + k)).join('|'));
  check('정상: 내역은 세션 행 아래 전체 폭 보조 행(5칸 합침) — 표는 5열', rows.every((r) => subOf(r) && subOf(r).children.length === 1 && subOf(r).children[0].getAttribute('colspan') === '5') && w.q('th').filter((x) => x.getAttribute('scope') === 'col').length === 5);
  // R13 T-F 12: 내역 칩이 없는 세션(자식 프로세스 0)은 보조 행 자체가 없다(빈 "내역: 없음" 줄을 세지 않는다)
  {
    const lone = () => Object.assign(normal(), {
      claude_process_count: 2,
      sessions: [session(7100, 0, 300, []), session(7200, 5, 200, [kind('figma-console-mcp', 'label', 2, 100)])],
      duplicates: [],
    });
    const wl = makeWorld(lone);
    await wl.open();
    const lr = rowsOf(wl);
    check('내역 칩이 없는 세션은 보조 행이 없고, 있는 세션은 보조 행이 있다(빈 "내역: 없음" 줄 없음)', lr.length === 2 && !subOf(lr[0]) && !!subOf(lr[1]) && lr[0].parentNode.children.length === 1
      && wl.q('tr').filter((r) => r.classList.contains('cs-sub')).length === 1 && !/없음/.test(lr[0].parentNode.textContent.replace(/중복 없음/g, '')), lr[0].parentNode.textContent);
  }
  check('정상: 세션 칸 = 시각 "MM-DD HH:MM" 한 줄 + PID 한 줄(블록 둘)', (() => { const th = rows[0].children[0]; const sp = th.children.filter((c) => c.classList.contains('cs-when') || c.classList.contains('cs-pid')); return sp.length === 2 && /^\d\d-\d\d \d\d:\d\d$/.test(sp[0].textContent) && sp[0].textContent === w.PC.format.dateTime(T0).slice(5) && /^PID \d+$/.test(sp[1].textContent); })(), rows[0].children[0].textContent);
  check('정상: 세션 3줄, 응답 순서 그대로(오래된 순 — pid 4100·5200·6300)', rows.length === 3 && rows.map((r) => /PID (\d+)/.exec(r.children[0].textContent)[1]).join() === '4100,5200,6300', rows.map((r) => r.textContent));
  check('정상: 행 머리 = <th scope="row">, 시작 시각 표기', rows.every((r) => r.children[0].localName === 'th' && r.children[0].getAttribute('scope') === 'row') && rows[0].children[0].textContent.indexOf(w.PC.format.shortDateTime(T0)) === 0);
  check('정상: 첫 세션 본체 420.0 MB · 자식 6개 · 자식 메모리 654.0 MB · 합계 1.0 GB', rows[0].children[1].textContent === '420.0 MB' && rows[0].children[2].textContent === '6개' && rows[0].children[3].textContent === '654.0 MB' && rows[0].children[4].textContent === '1.0 GB',
    rows[0].children.map((c) => c.textContent));
  check('정상: 내역 꼬리표 = 이름 n개 · 크기 (이름 조각은 강조, 실행 파일 이름은 툴팁)', (() => {
    const tags = subOf(rows[0]).querySelectorAll('span').filter((s) => s.classList.contains('tag'));
    return tags.length === 3 && tags[0].textContent === 'figma-console-mcp 3개 · 440.0 MB' && tags[0].classList.contains('tl-other') && tags[2].textContent === 'cmd.exe 1개 · 4.0 MB'
      && !tags[2].classList.contains('tl-other') && tags[2].getAttribute('title') === KO('memory.claude.kind_exe_title') && tags[0].getAttribute('title') === null;
  })(), subOf(rows[0]).textContent);
  check('정상: 안쪽 claude.exe 가 있는 세션에 꼬리표', rows[1].children[0].textContent.includes(KO('memory.claude.flag_nested').replace('{n}', '1')));
  const dups = w.q('div').filter((d) => d.classList.contains('cs-dups'));
  check('중복 있음: 경고 영역 role="status" 에 한 줄씩 2줄', dups.length === 1 && dups[0].getAttribute('role') === 'status' && dups[0].children.length === 2 && dups[0].children.every((p) => p.classList.contains('warn')));
  check('중복 있음: 문구 "figma-console-mcp 6개 · 880.0 MB — 세션 2곳에서 따로 떠 있음"', dups[0].children[0].textContent === 'figma-console-mcp 6개 · 880.0 MB — 세션 2곳에서 따로 떠 있음', dups[0].children[0].textContent);
  check('정상: 요약 줄 = 세션 3개 · claude.exe 4개 · 합계, 읽은 시각', w.text().includes('세션 3개 · claude.exe 4개 · 합계 ') && w.text().includes(KO('memory.claude.read_at').replace('{time}', w.PC.format.clockTime(T0 + 3600000))));
  check('정상: 확인 못 한 것 없음 + 실행 파일 이름으로 묶은 프로세스 2개(cmd.exe·claude.exe)', w.text().includes(KO('memory.claude.honest_none')) && w.text().includes(KO('memory.claude.exe_named').replace('{n}', '2')));
  check('보기 전용: 카드 안 단추는 [새로 고침] 하나뿐', w.q('button').length === 1 && w.q('button')[0].textContent === KO('memory.claude.reload'));
  check('외부 글자: 마크업처럼 생긴 이름도 글자로만(요소가 생기지 않는다)', w.text().includes(INJECT) && allEls(w.root).every((e) => e.localName !== 'img'));
  check('발표 모드 아님: 발표 모드 꼬리표 없음', !w.text().includes(KO('memory.claude.masked')));

  // 2) 간격 — 5초 갱신이 불러도 60초 안에는 다시 읽지 않는다, [새로 고침] 은 바로, 60초 뒤에는 다시
  await w.cs.refresh(); await w.cs.refresh(); await settle();
  check('간격: 60초 안의 refresh() 는 읽지 않는다', w.sent('memory.claude_sessions').length === 1);
  w.q('button')[0].click(); await settle();
  check('간격: [새로 고침] 은 바로 읽는다', w.sent('memory.claude_sessions').length === 2);
  w.advance(59000); await w.cs.refresh(); await settle();
  check('간격: 59초 뒤에도 읽지 않는다', w.sent('memory.claude_sessions').length === 2);
  w.advance(1000); await w.cs.refresh(); await settle();
  check('간격: 60초가 지나면 읽는다(30초 이상 간격 조건)', w.sent('memory.claude_sessions').length === 3 && w.cs.EVERY_MS >= 30000);
  check('간격: main.js 는 홈 탭 갱신에서만, 홈 갱신(진단 응답)이 끝난 뒤 refresh 를 부르고 시작 때 start 를 부른다',
    /home: \(\) => \{ PC\.home\.refresh\(\)\.catch\(\(\) => \{\}\)\.then\(\(\) => PC\.claudeSessions\.refresh\(\)\);/.test(sourceOf('main.js')) && sourceOf('main.js').includes('PC.claudeSessions.start();')
    && (sourceOf('main.js').match(/PC\.claudeSessions\.refresh\(\)/g) || []).length === 1);

  // 2b) 안전 모드 — 명령 0회, 안내 한 줄, 단추 없음. 안전 모드 값은 home.js 가 이미 받는 진단 응답에서(명령을 늘리지 않는다)
  w = makeWorld(normal);
  w.state.safe = true;
  await w.open();
  await w.cs.refresh(true); await w.cs.refresh(); w.advance(120000); await w.cs.refresh(); await settle();
  check('안전 모드: memory.claude_sessions 를 한 번도 보내지 않는다(새로 고침 강제·60초 뒤 포함)', w.sent('memory.claude_sessions').length === 0, w.calls.map((c) => c.cmd));
  check('안전 모드: 제목 + "안전 모드에서는 측정하지 않습니다." 한 줄 · 단추·표·중복 영역 없음', w.text() === KO('memory.claude.title') + KO('memory.claude.safe_mode') && w.q('button').length === 0 && w.q('table').length === 0, w.text());
  const homeSrc = stripComments(sourceOf('home.js'));
  check('안전 모드: home.js 의 safe() 는 진단 응답의 safe_mode_this_run 을 담은 같은 값(새 명령 0)', /safe: \(\) => safeThisRun/.test(homeSrc) && /safeThisRun = !!dg\.value\.runtime\.safe_mode_this_run/.test(homeSrc)
    && !/memory\./.test(homeSrc));
  w.state.safe = false;
  await w.cs.refresh(); await settle();
  check('안전 모드가 풀린 값이 오면 다시 읽고 표를 그린다', w.sent('memory.claude_sessions').length === 1 && rowsOf(w).length === 3);
  w = makeWorld(normal, 'en');
  w.state.safe = true;
  await w.open();
  check('안전 모드(영어): 안내 문구도 문구 표에서', w.text().includes(EN('memory.claude.safe_mode')) && !/[가-힣]/.test(w.text()));

  // 3) 중복 없음
  w = makeWorld(noDup);
  await w.open();
  const nd = w.q('div').filter((d) => d.classList.contains('cs-dups'));
  check('중복 없음: 경고 대신 "중복 없음" 한 줄(경고 꾸밈 없음)', nd.length === 1 && nd[0].children.length === 1 && nd[0].textContent === KO('memory.claude.dup_none') && !nd[0].children[0].classList.contains('warn'));

  // 4) 읽지 못한 프로세스
  w = makeWorld(unreadable);
  await w.open();
  const ur = rowsOf(w)[0];
  check('읽지 못함: 시작 시각 모름 · 본체 칸 "—" · 꼬리표(본체 못 읽음·자식 2·부모 확인 못 함 1)', ur.children[0].textContent.includes(KO('memory.claude.started_unknown')) && ur.children[1].textContent === '—'
    && ur.children[0].textContent.includes(KO('memory.claude.flag_self_unreadable')) && ur.children[0].textContent.includes(KO('memory.claude.flag_unreadable').replace('{n}', '2'))
    && ur.children[0].textContent.includes(KO('memory.claude.flag_unverified').replace('{n}', '1')), ur.textContent);
  check('읽지 못함: 내역 꼬리표에 못 읽음 수 + 주의 꾸밈', (() => { const tg = subOf(ur).querySelectorAll('span').filter((s) => s.classList.contains('tag')); return tg[0].textContent === 'node.exe 3개 · 90.0 MB · 못 읽음 2' && tg[0].classList.contains('tl-caution'); })(), subOf(ur).textContent);
  check('읽지 못함: "확인 못 한 프로세스 4개" — 메모리 못 읽음 3(본체 1 + 자식 2) · 부모 확인 못 함 1', w.text().includes(KO('memory.claude.honest').replace('{n}', '4').replace('{unreadable}', '3').replace('{unverified}', '1')), w.text());
  check('읽지 못함: 이름을 못 뽑은(source=exe) 프로세스 3개를 밝힌다', w.text().includes(KO('memory.claude.exe_named').replace('{n}', '3')));

  // 5) 발표 모드
  w = makeWorld(masked);
  await w.open();
  check('발표 모드: 받은 가린 이름 그대로 · 원래 이름 0 · 발표 모드 꼬리표', w.text().includes('●●● 3개 · 440.0 MB') && w.text().includes('●●● 6개 · 880.0 MB — 세션 2곳에서 따로 떠 있음')
    && !w.text().includes('figma') && !w.text().includes('tradingview') && w.text().includes(KO('memory.claude.masked')));

  // 6) 세션 0개
  w = makeWorld(empty);
  await w.open();
  check('세션 0개: "실행 중인 Claude Code 세션이 없습니다" · 표·중복 영역 없음', w.text().includes(KO('memory.claude.none')) && w.q('table').length === 0 && w.q('div').filter((d) => d.classList.contains('cs-dups')).length === 0);

  // 7) 응답 오류 — 본체 오류 · 기다림 초과 · 모양 다름 · 앞서 읽은 값은 남김
  w = makeWorld(() => { throw { code: 'INTERNAL', message_ko: '프로세스 목록을 읽지 못했습니다', message: 'process list unreadable' }; });
  await w.open();
  const msg = () => w.q('p').filter((p) => p.classList.contains('tl-msg'))[0];
  check('오류: 실패 줄(role=status, 빨강)에 이유 · 표 없음', msg().getAttribute('role') === 'status' && msg().classList.contains('failed') && msg().textContent.indexOf(KO('memory.claude.read_failed').replace('{why}', '')) === 0 && w.q('table').length === 0, msg().textContent);
  check('오류: 실패 뒤에도 60초 간격(5초마다 두드리지 않는다)', (await w.cs.refresh(), w.sent('memory.claude_sessions').length === 1));
  w.state.answer = () => { throw { code: 'TIMEOUT', message_ko: '응답이 없습니다' }; };
  w.q('button')[0].click(); await settle();
  check('오류: 기다림 초과 = "본체가 아직 답하지 않았습니다"', msg().textContent.includes(KO('memory.claude.no_reply')), msg().textContent);
  w.state.skipShape = true;
  w.state.answer = () => ({ ts_ms: T0, masked: false, claude_process_count: 1, sessions: [{ pid: 1 }], duplicates: [] });
  w.q('button')[0].click(); await settle();
  check('오류: 모양이 다른 응답 = 형식 오류 문구(지어내서 그리지 않는다)', msg().textContent.includes(KO('memory.claude.err_shape')) && w.q('table').length === 0, msg().textContent);
  w.state.skipShape = false;
  w.state.answer = normal;
  w.q('button')[0].click(); await settle();
  check('오류 뒤 성공: 실패 줄이 비고 표가 그려진다', msg().textContent === '' && rowsOf(w).length === 3);
  w.state.answer = () => { throw { code: 'INTERNAL', message_ko: '프로세스 목록을 읽지 못했습니다' }; };
  w.q('button')[0].click(); await settle();
  check('성공 뒤 실패: 앞서 읽은 표는 읽은 시각과 함께 남고 실패를 위에 밝힌다', msg().classList.contains('failed') && rowsOf(w).length === 3 && w.text().includes(KO('memory.claude.read_at').split('{')[0]));

  // 8) 영어
  w = makeWorld(normal, 'en');
  await w.open();
  check('영어: 문구 표 언어가 en 이면 영어 문구(제목·중복 줄·요약)', w.q('h2')[0].textContent === EN('memory.claude.title') && w.text().includes('figma-console-mcp ×6 · 880.0 MB — running separately in 2 sessions') && w.text().includes('3 sessions · 4 claude.exe · total '));
  check('영어: 카드 글자에 한글 0', !/[가-힣]/.test(w.text()), w.text().match(/[가-힣]+/g));
  check('[R13 T-A1b] 영어: 보충 표 없이(본체 표만) 키 꼴 글자 0 · 찾지 못한 키 0', !KEYFORM.test(w.text()) && w.PC.t.missing().length === 0, [w.text().match(KEYFORM), w.PC.t.missing()]);

  // 8b) [R13 T-A1b] 언어가 바뀌면(설정 탭 화면 언어 → 표 다시 받기) 다시 시작 없이 카드가 새 언어로 다시 그려진다 — 본체 측정 명령은 다시 보내지 않는다
  w = makeWorld(normal);
  await w.open();
  check('[R13 T-A1b] 한국어: 보충 표 없이(본체 표만) 키 꼴 글자 0 · 찾지 못한 키 0', !KEYFORM.test(w.text()) && w.PC.t.missing().length === 0 && w.q('h2')[0].textContent === KO('memory.claude.title'), [w.text().match(KEYFORM), w.PC.t.missing()]);
  const before = w.sent('memory.claude_sessions').length;
  w.setLang('en');
  await w.PC.t.load();
  await settle();
  check('[R13 T-A1b] 언어 바뀜 → 카드가 영어로 다시 그려짐(제목·요약) · 측정 명령 추가 0 · 한글 0', w.q('h2')[0].textContent === EN('memory.claude.title') && w.text().includes('3 sessions · 4 claude.exe · total ')
    && w.sent('memory.claude_sessions').length === before && !/[가-힣]/.test(w.text()), [w.q('h2')[0].textContent, w.sent('memory.claude_sessions').length - before]);

  // 9) 정적 검사
  const code = stripComments(sourceOf('agent-sessions.js'));
  check('정적: agent-sessions.js 코드(주석 제외)에 한국어 글자 0 — 문구는 키로만', !/[가-힣]/.test(code));
  const used = new Set();
  const re = /'(memory\.claude\.[a-z0-9_.]*)'/g;
  let m;
  while ((m = re.exec(code)) !== null) used.add(m[1]);
  const expanded = new Set();
  used.forEach((k) => {
    if (k === 'memory.claude_sessions') return;
    if (k === 'memory.claude.col.') ['session', 'self', 'children', 'children_mem', 'total', 'kinds'].forEach((x) => expanded.add(k + x)); // kinds = 보조 행의 이름표
    else expanded.add(k);
  });
  const absent = Array.from(expanded).filter((k) => !(k in CORE.ko));
  check('정적: 화면이 부르는 문구 키 ' + expanded.size + '개가 모두 본체 표에 있다(보충 표 없이)', expanded.size > 20 && absent.length === 0, absent);
  const mine = Object.keys(CORE.ko).filter((k) => k.indexOf('memory.claude.') === 0);
  const unused = mine.filter((k) => !expanded.has(k));
  check('정적: 본체 표의 memory.claude.* ' + mine.length + '줄이 모두 화면에서 쓰인다(죽은 줄 0)', unused.length === 0, unused);
  const ph = (s) => (s.match(/\{[a-z0-9_]+\}/g) || []).sort().join();
  check('정적: memory.claude.* 두 언어 모두 있고 자리 표시자가 같다', mine.every((k) => CORE.ko[k].trim() && typeof CORE.en[k] === 'string' && CORE.en[k].trim() && ph(CORE.ko[k]) === ph(CORE.en[k])));
  check('정적: 옛 화면 보충 표 파일은 없고 index.html 이 싣지 않는다(R13 T-B3) — memory.claude.* 는 본체 표에만',
    !fs.existsSync(path.join(ui, 'winset-strings.js')) && fs.readFileSync(path.join(ui, 'index.html'), 'utf8').indexOf('winset-strings') < 0);
  const sent = new Set();
  const cre = /bridge\.call\(\s*([A-Za-z_'.]+)/g;
  while ((m = cre.exec(code)) !== null) sent.add(m[1]);
  check('정적: 보내는 명령은 memory.claude_sessions 하나뿐(CMD 상수)', sent.size === 1 && sent.has('CMD') && code.includes("const CMD = 'memory.claude_sessions';"), Array.from(sent));
  check('정적: 끄기·종료·작업 집합 줄이기 통로 없음(다른 명령 이름 0)', !/\b(kill|terminate|trim|optimize|close_app)\b/i.test(code));
  const html = sourceOf('index.html');
  const at = (f) => html.indexOf('<script src="' + f + '">');
  check('정적: index.html 이 agent-sessions.js 를 format·dom 뒤, main 앞에 싣는다', at('agent-sessions.js') > at('dom.js') && at('dom.js') > at('format.js') && at('agent-sessions.js') < at('main.js') && at('format.js') > 0);
  check('정적: assets.rs 에 실행 파일 포함 줄이 있다', fs.readFileSync(path.join(repo, 'crates', 'pcdeck', 'src', 'dashboard', 'assets.rs'), 'utf8').includes('asset!("/agent-sessions.js", JS, "agent-sessions.js"),'));
  check('가짜 응답은 모두 응답 모양(CONTRACT)과 같았다(일부러 틀리게 만든 응답 제외)', BAD.length === 0, BAD);
  // 음성 대조군 — 검사가 실제로 나쁜 것을 잡는다
  check('대조군: 모양 검사기는 빠진 키·종류가 다른 값을 잡는다', mismatches({ ts_ms: 1, masked: false, claude_process_count: 1, sessions: [{ pid: 'x' }], duplicates: [] }, CONTRACT, 'x').length > 0 && mismatches(normal(), CONTRACT, 'x').length === 0);
  check('대조군: 키 검사는 표에 없는 키를 잡는다', ['memory.claude.nope_nope'].filter((k) => !(k in CORE.ko)).length === 1);
  console.log('--- 합계 PASS ' + passed + ' / FAIL ' + failed);
  process.exit(failed === 0 ? 0 : 1);
}

main().catch((e) => { console.log('FAIL 시험 자체 오류 :: ' + (e && e.stack ? e.stack : e)); process.exit(1); });
