'use strict';
/* "Claude Code 연결" 카드 - 브리지 없는 자기 시험 (dash_claude.py --self-test 가 부른다).
   진짜 대시보드 파일(ui/dashboard/claude*.js, index.html)을 작은 DOM 흉내(tests/r3/dash_dom_shim.js) 위에서 돌리고, 본체 명령은 가짜 브리지가 답한다.
   보는 것: Claude 폴더 없음 → 카드 DOM 없음 · 상태별 문구 · 미리보기 차이(원문 글자는 글자로만) · 확인 대화(열고 닫으면 DOM 에서 빠짐) ·
            쓰기 명령은 토큰과 함께만 · 결과 문구(바이트 동일 / 내용 동치) · 오류 · 낡은 미리보기 · 탭을 떠나면 대화상자 닫힘.
   이 시험은 진짜 앱이 아니다 - 응답 모양은 crates/pcdeck-core/src/ipc/claude.rs 머리말 표를 읽고 만든 가정이다(진짜 확인 = dash_claude.py 앱 모드). */
const fs = require('fs');
const path = require('path');
const vm = require('vm');
const { Document, buildFromHtml, loadShapes, shapeRecorder } = require('../r3/dash_dom_shim.js');
const { tableReply, scan } = require('../r13/dash_i18n_shim.js');

const repo = process.argv[2];
const ui = path.join(repo, 'ui', 'dashboard');
let passed = 0;
let failed = 0;
// R3-D10 유형 스윕: 가짜 응답은 본체 응답 모양(tests/r3/payload_shapes.json — ipc/claude.rs 응답 함수로 만든 것)을 따른다
const SHAPES = loadShapes(repo);
const shapes = shapeRecorder(SHAPES);
/** 브리지를 통째로 바꾼 구간도 응답 모양을 대조한다. */
const recorded = (cmd, v) => { shapes.check(cmd, v); return v; };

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
const settle = async () => { for (let i = 0; i < 12; i += 1) await new Promise((r) => setImmediate(r)); };
const EVENTS = ['SessionStart', 'UserPromptSubmit', 'PreToolUse', 'PermissionRequest', 'Notification', 'Stop', 'StopFailure', 'SessionEnd'];

function scriptList() {
  const out = [];
  const re = /<script src="([^"]+)"/g;
  let m;
  const html = read('index.html');
  while ((m = re.exec(html)) !== null) out.push(m[1]);
  return out;
}

/** 본체가 줄 `claude.hook_status` 응답(ipc/claude.rs status_value 모양 — signal 은 앱이 넣는 판정, 없으면 null). */
function statusOf(patch) {
  return Object.assign({
    signal: null, claude_home_found: true, settings_found: true, state: 'not_installed', problem_code: null, problem: null, problem_ko: null,
    events_installed: [], events_missing: EVENTS.slice(), planned_events: EVENTS.slice(), legacy_count: 0, duplicated_events: 0,
    disable_all_hooks: { user: null, managed: null, effective: false }, allow_managed_hooks_only: { user: null, managed: null },
    managed_read: 'not_configured', temp_left: false, hook_exe: 'C:\\fake\\pcdeck-hook.exe', hook_exe_found: true, byte_restore_ready: false,
  }, patch || {});
}

const INSTALLED = { state: 'installed', events_installed: EVENTS.slice(), events_missing: [] };

function previewOf(patch) {
  return Object.assign({
    action: 'install', changes: true, original_absent: false, added: EVENTS.slice(), already: [], legacy_found: 0, legacy_removed: 0,
    removed_handlers: 0, branch: null, hunks: [{ op: 'add', line: 3, text: ',\n    "Stop": [\n      {"hooks": [{"type": "command", "command": "C:\\\\fake\\\\pcdeck-hook.exe"}]}\n    ]' }],
    disable_all_hooks_user: null, token: 'hk1-100',
  }, patch || {});
}

/** 새 세계: 문서(index.html 모양) + 진짜 JS + 가짜 브리지. handlers[명령] = (args) => 결과 (오류는 throw {code, message_ko}). */
function makeWorld(handlers) {
  const doc = new Document();
  buildFromHtml(doc, read('index.html'));
  const sandbox = { document: doc, console: console, setTimeout: () => 0, clearTimeout: () => {} };
  sandbox.window = sandbox;
  vm.createContext(sandbox);
  const run = (f) => new vm.Script(read(f), { filename: f }).runInContext(sandbox);
  run('format.js');
  run('dom.js');
  run('winset-text.js'); // 문구 표(PC.t) — 글자는 코어 표(dash_hooks.rs)에 있다(R13 T-B3)
  const calls = [];
  const lang = { now: 'ko' };
  sandbox.PC.bridge = {
    connected: true, on: () => {},
    call: (cmd, args) => {
      if (cmd === 'i18n.table') return Promise.resolve(tableReply(repo, lang.now));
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
  scriptList().filter((f) => /^claude/.test(f)).forEach(run);
  const w = { doc: doc, PC: sandbox.PC, calls: calls, lang: lang };
  w.$ = (id) => doc.getElementById(id);
  w.text = (id) => (w.$(id) ? w.$(id).textContent : null);
  w.count = (cmd) => calls.filter((c) => c.cmd === cmd).length;
  w.last = (cmd) => calls.filter((c) => c.cmd === cmd).pop();
  w.dialogs = () => doc.querySelectorAll('dialog');
  w.click = async (id) => { w.$(id).click(); await settle(); };
  w.refresh = async (force) => { await w.PC.claude.refresh(force); await settle(); };
  w.claudeIds = () => {
    const ids = [];
    const walk = (n) => n.children.forEach((c) => { if (/claude/i.test(c.id)) ids.push(c.id); walk(c); });
    walk(doc.documentElement);
    return ids;
  };
  w.notice = (id) => doc.querySelectorAll('p.note').filter((p) => p.dataset.notice === id)[0] || null;
  return w;
}

const err = (code, msg) => ({ code: code, message: msg, message_ko: msg }); // 본체는 message(지금 언어)와 옛 message_ko 를 함께 보낸다(D-2)

async function main() {
  // =============== 1. Claude 폴더 없음 = 카드 DOM 없음 (F-04.1 · AC-67) ===============
  {
    const handlers = { 'claude.hook_status': () => statusOf({ claude_home_found: false, settings_found: false, state: 'unavailable', events_missing: [] }), 'claude.hook_preview': () => previewOf() };
    const w = makeWorld(handlers);
    check('(전제) 정적 index.html 에 Claude 카드·요소 id 가 없다', w.claudeIds().length === 0, w.claudeIds());
    await w.refresh();
    check('F-04.1: claude_home_found:false → 카드가 DOM 에 없다(hidden 이 아니라 부재)', w.$('claude-card') === null && w.claudeIds().length === 0, w.claudeIds());
    check('F-04.1: 설정 탭 자식 수가 그대로(카드가 숨은 채로 붙어 있지 않다)', w.$('panel-settings').children.every((c) => !/claude/i.test(c.id)));
    check('F-04.1: 열린 대화상자도 없다', w.dialogs().length === 0);
    // 폴더가 생기면 카드가 나타난다(재시작 없이 다음 갱신에)
    handlers['claude.hook_status'] = () => statusOf();
    await w.refresh();
    check('폴더가 생긴 뒤 갱신하면 카드가 나타난다', w.$('claude-card') !== null && w.$('panel-settings').children.some((c) => c.id === 'claude-card'));
    // 폴더가 사라지면 카드가 다시 지워진다(열려 있던 대화상자도)
    await w.click('claude-preview-install');
    await w.click('claude-confirm');
    check('(전제) 확인 대화상자가 열려 있다', w.dialogs().length === 1, w.dialogs().length);
    handlers['claude.hook_status'] = () => statusOf({ claude_home_found: false, settings_found: false, state: 'unavailable', events_missing: [] });
    await w.refresh();
    check('폴더가 사라지면 카드와 대화상자가 함께 DOM 에서 빠진다', w.$('claude-card') === null && w.dialogs().length === 0 && w.claudeIds().length === 0, w.claudeIds());
  }

  // =============== 2. 읽기 실패 ===============
  {
    const w = makeWorld({ 'claude.hook_status': () => { throw err('BUSY', '잠시 후 다시 시도하세요'); } });
    await w.refresh();
    check('읽기 실패(BUSY)이고 카드가 원래 없으면 만들지 않는다', w.$('claude-card') === null);
    let fail = false;
    w.PC.bridge.call = (cmd) => (cmd === 'i18n.table' ? Promise.resolve(tableReply(repo, w.lang.now)) : fail ? Promise.reject(err('BUSY', 'x')) : Promise.resolve(recorded(cmd, statusOf())));
    await w.refresh();
    fail = true;
    await w.refresh();
    check('읽기 실패이고 카드가 있으면 그대로 두고 "상태를 읽지 못했습니다" 를 덧붙인다', w.$('claude-card') !== null && w.text('claude-headline').indexOf('상태를 읽지 못했습니다') >= 0, w.text('claude-headline'));
    fail = false;
    await w.refresh();
    check('다시 읽히면 그 덧붙임이 사라진다(같은 상태여도)', w.text('claude-headline') === '연결 안 됨', w.text('claude-headline'));
  }

  // =============== 3. 연결 안 됨 → 미리보기 → 확인 → 연결 → 연결됨 ===============
  {
    let st = statusOf();
    const sent = [];
    const w = makeWorld({
      'claude.hook_status': () => st,
      'claude.hook_preview': (a) => { sent.push(a); return previewOf({ action: a.action }); },
      'claude.hook_install': (a) => { sent.push(a); st = statusOf(INSTALLED); return { action: 'install', result: 'installed', added: EVENTS.slice(), removed_handlers: 0, legacy_removed: 0, record: 'undo-1.json', disable_all_hooks_effective: false }; },
    });
    await w.refresh();
    check('카드는 설정 탭 안에 있다', w.$('claude-card') && w.$('claude-card').parentNode === w.$('panel-settings'));
    check('상태: 연결 안 됨', w.text('claude-headline') === '연결 안 됨', w.text('claude-headline'));
    check('안내: pcdeck 은 상태 표시만 한다 · 승인·거부는 Claude Code 에서(F-04.9)', w.text('claude-card').indexOf('승인·거부는 언제나 Claude Code 에서 직접 하세요') >= 0);
    check('버튼: [변경 미리보기] 켜짐 · [연결 해제 미리보기] 꺼짐(뺄 것 없음)', w.$('claude-preview-install').disabled === false && w.$('claude-preview-remove').disabled === true);
    check('PreToolUse 가 계획에 있으면 축소안 안내가 없다', w.notice('reduced') === null);
    await w.click('claude-preview-install');
    check('[변경 미리보기] → claude.hook_preview(action=install, remove_legacy=false)', sent.length === 1 && sent[0].action === 'install' && sent[0].remove_legacy === false, JSON.stringify(sent));
    check('차이: 더해진 줄이 "+ " 로 시작하는 span 으로 보인다', w.doc.querySelectorAll('span.cd-add').length >= 3 && w.doc.querySelectorAll('span.cd-add').every((s) => s.textContent.startsWith('+ ')));
    check('미리보기: 이벤트 8개 추가 문구와 토큰 안내', w.text('claude-preview').indexOf('pcdeck 항목 8개를 더합니다') >= 0 && w.text('claude-preview').indexOf('10분') >= 0);
    check('[연결] 버튼이 보인다(토큰이 있을 때만)', w.$('claude-confirm') !== null && w.$('claude-confirm').textContent === '연결');
    check('미리보기만으로는 쓰기 명령을 보내지 않는다', w.count('claude.hook_install') === 0 && w.count('claude.hook_remove') === 0);
    await w.click('claude-confirm');
    check('[연결] → 확인 대화상자가 1개 열리고 body 에 붙는다', w.dialogs().length === 1 && w.dialogs()[0].parentNode === w.doc.body && w.dialogs()[0].open === true);
    check('대화 문구: 기존 훅은 그대로 · 승인·거부 안내', w.dialogs()[0].textContent.indexOf('기존 훅과 다른 설정은 그대로 둡니다') >= 0 && w.dialogs()[0].textContent.indexOf('승인·거부는 언제나 Claude Code 에서 직접 하세요') >= 0);
    check('처음 초점은 [취소]', w.doc.activeElement && w.doc.activeElement.textContent === '취소');
    w.dialogs()[0].querySelectorAll('button').filter((b) => b.textContent === '취소')[0].click();
    await settle();
    check('[취소] → 대화상자가 DOM 에서 빠지고 body 에 아무것도 안 남는다 · 쓰기 명령 0', w.dialogs().length === 0 && w.doc.body.children.every((c) => c.localName !== 'dialog') && w.count('claude.hook_install') === 0);
    check('[취소] 뒤에도 미리보기는 남는다(다시 [연결] 가능)', w.$('claude-confirm') !== null);
    await w.click('claude-confirm');
    w.dialogs()[0].querySelectorAll('button').filter((b) => b.textContent === '연결')[0].click();
    await settle();
    check('대화상자 [연결] → claude.hook_install 은 미리보기 토큰 하나만 보낸다', w.count('claude.hook_install') === 1 && JSON.stringify(w.last('claude.hook_install').args) === '{"token":"hk1-100"}', JSON.stringify(w.last('claude.hook_install')));
    check('연결 뒤 대화상자는 DOM 에 없다', w.dialogs().length === 0);
    check('결과 문구: 연결했습니다 + 항목 8개', w.text('claude-result').indexOf('연결했습니다 — pcdeck 항목 8개') >= 0 && w.$('claude-result').className.indexOf('applied') >= 0, w.text('claude-result'));
    check('미리보기 영역이 비워진다(토큰은 한 번만)', w.$('claude-confirm') === null && w.text('claude-preview') === '');
    check('상태가 다시 읽혀 "연결됨 — pcdeck 항목 8/8"', w.text('claude-headline') === '연결됨 — pcdeck 항목 8/8', w.text('claude-headline'));
    check('연결됨이고 이전 위치 항목 없음 → [변경 미리보기] 꺼짐, [연결 해제 미리보기] 켜짐', w.$('claude-preview-install').disabled === true && w.$('claude-preview-remove').disabled === false);
  }

  // =============== 4. 차이의 원문 글자는 글자로만 · 화면이 가리거나 고치지 않는다 ===============
  {
    const evil = '<script>window.__pwned=1</script><img src=x onerror=alert(1)>';
    const shaped = 'sk-ant-FAKE-0123456789abcdefghijklmnop';
    const w = makeWorld({
      'claude.hook_status': () => statusOf(),
      'claude.hook_preview': () => previewOf({ hunks: [{ op: 'add', line: 1, text: '"command": "' + evil + '"' }, { op: 'del', line: 9, text: '"token": "' + shaped + '"' }] }),
    });
    await w.refresh();
    await w.click('claude-preview-install');
    const added = w.doc.querySelectorAll('span.cd-add')[0];
    const del = w.doc.querySelectorAll('span.cd-del')[0];
    check('원문 글자가 그대로 글자로 보인다(script · img 태그 요소가 생기지 않는다)', added.textContent === '+ "command": "' + evil + '"' && w.doc.querySelectorAll('script').length === 0 && w.doc.querySelectorAll('img').length === 0, added.textContent);
    check('빠질 줄은 "− " 로 시작한다', del.textContent.startsWith('− '), del.textContent);
    check('화면은 값을 가리지 않는다 — 본체가 준 글자 그대로(가리는 일은 본체 몫)', del.textContent === '− "token": "' + shaped + '"', del.textContent);
    check('요소 수: 차이 블록 2개(더함 · 뺌)', w.doc.querySelectorAll('div.cd-hunk').length === 2);
    // 긴 차이는 줄 수 상한 뒤를 알린다
    const w2 = makeWorld({ 'claude.hook_status': () => statusOf(), 'claude.hook_preview': () => previewOf({ hunks: [{ op: 'add', line: 1, text: new Array(401).join('x\n') }] }) });
    await w2.refresh();
    await w2.click('claude-preview-install');
    check('300줄 상한: 나머지 100줄은 줄 수만 알린다', w2.doc.querySelectorAll('span.cd-add').length === 300 && w2.text('claude-preview').indexOf('이하 100줄') >= 0, w2.doc.querySelectorAll('span.cd-add').length);
  }

  // =============== 5. 해제: 바이트 동일 / 내용 동치 ===============
  for (const branch of ['byte_identical', 'content_equivalent']) {
    let st = statusOf(Object.assign({ byte_restore_ready: branch === 'byte_identical' }, INSTALLED));
    const w = makeWorld({
      'claude.hook_status': () => st,
      'claude.hook_preview': (a) => previewOf({ action: 'remove', added: [], removed_handlers: 8, branch: branch, hunks: [{ op: 'del', line: 5, text: '"Stop": []' }], token: 'hk2-200' }),
      'claude.hook_remove': () => { st = statusOf(); return { action: 'remove', result: branch, added: [], removed_handlers: 8, legacy_removed: 0, record: 'undo-2.json', disable_all_hooks_effective: false }; },
    });
    await w.refresh();
    await w.click('claude-preview-remove');
    const pvText = w.text('claude-preview');
    check('해제 미리보기(' + branch + '): 빼는 개수와 갈래 문구', pvText.indexOf('pcdeck 항목 8개를 뺍니다') >= 0 &&
      (branch === 'byte_identical' ? pvText.indexOf('바이트 동일') >= 0 && pvText.indexOf('내용 동치') < 0 : pvText.indexOf('내용 동치') >= 0 && pvText.indexOf('바이트 동일') < 0), pvText);
    check('해제 확인 버튼은 [연결 해제]', w.$('claude-confirm').textContent === '연결 해제' && w.$('claude-confirm').className.indexOf('danger') >= 0);
    await w.click('claude-confirm');
    check('해제 확인 대화상자 1개', w.dialogs().length === 1 && w.dialogs()[0].querySelector('h2').textContent === 'pcdeck 연결을 해제할까요?');
    w.dialogs()[0].querySelectorAll('button').filter((b) => b.textContent === '연결 해제')[0].click();
    await settle();
    check('해제(' + branch + '): claude.hook_remove 는 토큰만 보내고 대화상자가 DOM 에서 빠진다', w.count('claude.hook_remove') === 1 && JSON.stringify(w.last('claude.hook_remove').args) === '{"token":"hk2-200"}' && w.dialogs().length === 0);
    const r = w.text('claude-result');
    check('해제 결과(' + branch + ')가 두 갈래를 구분해서 말한다', branch === 'byte_identical' ? r.indexOf('바이트 동일') >= 0 && r.indexOf('내용 동치') < 0 : r.indexOf('내용 동치') >= 0 && r.indexOf('바이트 동일') < 0, r);
    check('해제 뒤 상태: 연결 안 됨', w.text('claude-headline') === '연결 안 됨', w.text('claude-headline'));
  }

  // =============== 6. 상태별 안내 ===============
  {
    const w = makeWorld({});
    const st = (patch) => { w.PC.bridge.call = (cmd) => Promise.resolve(cmd === 'i18n.table' ? tableReply(repo, w.lang.now) : recorded(cmd, statusOf(patch))); return w.refresh(false); };
    await st({ state: 'partial', events_installed: EVENTS.slice(0, 5), events_missing: EVENTS.slice(5) });
    check('일부만 연결됨: 5/8 과 빠진 이벤트 이름', w.text('claude-headline').indexOf('일부만 연결됨 — 5/8') >= 0 && w.text('claude-headline').indexOf('SessionEnd') >= 0, w.text('claude-headline'));
    check('일부만 연결됨: 두 미리보기 버튼 모두 켜짐', w.$('claude-preview-install').disabled === false && w.$('claude-preview-remove').disabled === false);
    await st({ settings_found: false });
    check('설정 파일이 아직 없으면 그 사실을 한 줄로', w.text('claude-headline').indexOf('설정 파일이 아직 없습니다') >= 0, w.text('claude-headline'));
    await st({ legacy_count: 2 });
    check('이전 위치 항목: 안내 + 체크 상자(기본 해제)', w.notice('legacy') !== null && w.text('claude-notices').indexOf('이전 위치의 pcdeck 항목 2개') >= 0 && w.$('claude-legacy') && w.$('claude-legacy').checked === false);
    check('이전 위치 항목만 있어도 [연결 해제 미리보기] 가 켜진다', w.$('claude-preview-remove').disabled === false);
    await st({ state: 'installed', events_installed: EVENTS.slice(), events_missing: [], legacy_count: 1 });
    check('연결됨 + 이전 위치 항목 → [변경 미리보기] 가 켜진다(정리하려고)', w.$('claude-preview-install').disabled === false);
    await st({ disable_all_hooks: { user: true, managed: null, effective: true } });
    check('disableAllHooks(설정 파일): 경고 안내 — 값을 바꾸지 않는다는 말 포함', w.notice('disable') && w.notice('disable').className.indexOf('warn') >= 0 && w.notice('disable').textContent.indexOf('pcdeck 은 이 값을 바꾸지 않습니다') >= 0 && w.notice('disable').textContent.indexOf('설정 파일') >= 0, w.text('claude-notices'));
    await st({ disable_all_hooks: { user: false, managed: true, effective: true } });
    check('disableAllHooks(관리 정책): "관리 정책" 이 원인으로 나온다', w.notice('disable') && w.notice('disable').textContent.indexOf('관리 정책') >= 0);
    await st({ allow_managed_hooks_only: { user: null, managed: true } });
    check('allowManagedHooksOnly(관리 정책): 사용자 훅 미실행 경고', w.notice('managed-only') && w.notice('managed-only').className.indexOf('warn') >= 0 && w.notice('managed-only').textContent.indexOf('실행되지 않습니다') >= 0);
    await st({ allow_managed_hooks_only: { user: true, managed: null } });
    check('allowManagedHooksOnly(설정 파일만): 경고가 아니라 확인 안내', w.notice('managed-only') && w.notice('managed-only').className.indexOf('warn') < 0);
    await st({ managed_read: 'unreadable' });
    check('관리 정책 파일을 읽지 못하면 그 사실을 알린다', w.notice('managed-unreadable') !== null);
    await st({ planned_events: EVENTS.filter((e) => e !== 'PreToolUse') });
    check('축소안(PreToolUse 미등록): 한 줄 안내', w.notice('reduced') !== null && w.notice('reduced').textContent.indexOf('PreToolUse') >= 0 && w.notice('reduced').textContent.indexOf('축소안') >= 0);
    await st({ hook_exe_found: false });
    check('중계기를 못 찾으면 경고 + [변경 미리보기] 꺼짐', w.notice('exe') !== null && w.$('claude-preview-install').disabled === true);
    await st({ duplicated_events: 3 });
    check('중복 항목 안내', w.notice('duplicated') !== null && w.notice('duplicated').textContent.indexOf('3곳') >= 0);
    await st({ temp_left: true });
    check('남은 임시 파일 안내(지우지 않는다는 말 포함)', w.notice('temp') !== null && w.notice('temp').textContent.indexOf('지우지 않습니다') >= 0);
    await st({ state: 'unreadable', problem_code: 'json_syntax', problem_ko: '설정 파일이 올바른 JSON 이 아니라 손대지 않았습니다' });
    check('읽을 수 없음: 본체가 준 이유를 그대로 + 두 버튼 꺼짐', w.text('claude-headline').indexOf('설정 파일을 읽을 수 없음') >= 0 && w.notice('problem') !== null &&
      w.notice('problem').textContent.indexOf('올바른 JSON 이 아니라') >= 0 && w.$('claude-preview-install').disabled === true && w.$('claude-preview-remove').disabled === true);
  }

  // =============== 7. 이전 위치 항목 선택은 미리보기 요청에 실린다 ===============
  {
    const sent = [];
    const w = makeWorld({
      'claude.hook_status': () => statusOf({ legacy_count: 1 }),
      'claude.hook_preview': (a) => { sent.push(a); return previewOf({ legacy_found: 1, legacy_removed: a.remove_legacy ? 1 : 0, hunks: [{ op: 'del', line: 4, text: '{"command": "C:\\\\old\\\\pcdeck-hook.exe"}' }] }); },
    });
    await w.refresh();
    await w.click('claude-preview-install');
    check('체크 안 함 → remove_legacy=false · "그대로 둡니다"', sent[0].remove_legacy === false && w.text('claude-preview').indexOf('이전 위치의 pcdeck 항목 1개는 그대로 둡니다') >= 0, JSON.stringify(sent));
    const box = w.$('claude-legacy');
    box.checked = true;
    box.dispatchEvent({ type: 'change', target: box });
    await w.click('claude-preview-install');
    check('체크함 → remove_legacy=true · "지웁니다"', sent[1].remove_legacy === true && w.text('claude-preview').indexOf('이전 위치의 pcdeck 항목 1개를 지웁니다') >= 0, JSON.stringify(sent));
    // 다시 그려도(상태 갱신) 고른 값이 유지된다
    await w.refresh(true);
    check('상태가 다시 그려져도 체크 선택이 유지된다', w.$('claude-legacy').checked === true);
  }

  // =============== 8. 바뀔 것 없음 · 토큰 없음 · 낡은 미리보기 · 오류 ===============
  {
    let st = statusOf();
    const w = makeWorld({
      'claude.hook_status': () => st,
      'claude.hook_preview': () => previewOf({ changes: false, added: [], already: EVENTS.slice(), hunks: [], token: null }),
    });
    await w.refresh();
    await w.click('claude-preview-install');
    check('바뀔 것이 없으면 토큰 없음 → [연결] 버튼이 없다', w.$('claude-confirm') === null && w.text('claude-preview').indexOf('바뀔 것이 없습니다') >= 0 && w.doc.querySelectorAll('div.cd-hunk').length === 0);
    check('[닫기] 로 미리보기를 닫는다', (() => { w.$('claude-preview-close').click(); return w.text('claude-preview') === ''; })());
  }
  {
    let st = statusOf();
    let next = 'hk1-1';
    const w = makeWorld({
      'claude.hook_status': () => st,
      'claude.hook_preview': () => previewOf({ token: next }),
      'claude.hook_install': () => { throw err('PREVIEW_EXPIRED', '미리보기 뒤에 Claude Code 설정 파일이 바뀌었습니다. 다시 미리보기를 받아 주세요'); },
    });
    await w.refresh();
    await w.click('claude-preview-install');
    st = statusOf({ legacy_count: 1 }); // 그 사이 설정 파일이 바뀜
    await w.refresh();
    check('미리보기를 연 채 상태가 바뀌면 "낡음" 안내 + [연결] 꺼짐', w.$('claude-stale') !== null && w.$('claude-confirm').disabled === true);
    await w.click('claude-confirm');
    check('낡은 미리보기의 [연결] 은 아무 것도 보내지 않는다', w.dialogs().length === 0 && w.count('claude.hook_install') === 0);
    await w.click('claude-preview-install');
    check('다시 [변경 미리보기] 를 누르면 낡음 표시가 사라진다', w.$('claude-stale') === null && w.$('claude-confirm').disabled === false);
    await w.click('claude-confirm');
    w.dialogs()[0].querySelectorAll('button').filter((b) => b.textContent === '연결')[0].click();
    await settle();
    check('PREVIEW_EXPIRED: 본체 문구를 그대로 보이고 미리보기를 닫는다(토큰은 소모됨)', w.text('claude-result').indexOf('연결하지 못했습니다 — 미리보기 뒤에 Claude Code 설정 파일이 바뀌었습니다') >= 0 &&
      w.$('claude-result').className.indexOf('failed') >= 0 && w.$('claude-confirm') === null, w.text('claude-result'));
    check('오류 뒤에도 대화상자는 DOM 에 없다 · 상태를 다시 읽었다', w.dialogs().length === 0 && w.count('claude.hook_status') >= 3);
  }
  {
    const w = makeWorld({
      'claude.hook_status': () => statusOf(),
      'claude.hook_preview': () => { throw err('INVALID_REQUEST', 'Claude Code 설정 파일이 읽기 전용이라 손대지 않았습니다'); },
    });
    await w.refresh();
    await w.click('claude-preview-install');
    check('미리보기 오류: 본체 문구를 그대로 보인다', w.text('claude-result').indexOf('미리보기를 만들지 못했습니다 — Claude Code 설정 파일이 읽기 전용이라 손대지 않았습니다') >= 0 && w.$('claude-result').className.indexOf('failed') >= 0, w.text('claude-result'));
    check('미리보기 오류 뒤 버튼이 다시 켜진다(래치 없음)', w.$('claude-preview-install').disabled === false);
  }

  // =============== 9. 연결 결과 문구: already · disableAllHooks 덧붙임 ===============
  {
    let st = statusOf();
    const w = makeWorld({
      'claude.hook_status': () => st,
      'claude.hook_preview': () => previewOf(),
      'claude.hook_install': () => ({ action: 'install', result: 'installed', added: EVENTS.slice(0, 7), removed_handlers: 0, legacy_removed: 0, record: 'r', disable_all_hooks_effective: true }),
    });
    await w.refresh();
    await w.click('claude-preview-install');
    await w.click('claude-confirm');
    w.dialogs()[0].querySelectorAll('button').filter((b) => b.textContent === '연결')[0].click();
    await settle();
    check('연결했는데 disableAllHooks 가 켜져 있으면 결과에 그 말이 붙는다', w.text('claude-result').indexOf('pcdeck 항목 7개') >= 0 && w.text('claude-result').indexOf('disableAllHooks') >= 0, w.text('claude-result'));
  }

  // =============== 10. 탭을 떠나면 열린 대화상자를 닫는다 ===============
  {
    const w = makeWorld({ 'claude.hook_status': () => statusOf(), 'claude.hook_preview': () => previewOf() });
    await w.refresh();
    await w.click('claude-preview-install');
    await w.click('claude-confirm');
    check('(전제) 대화상자가 열려 있다', w.dialogs().length === 1);
    w.PC.claude.closeDialogs();
    check('closeDialogs → DOM 에서 빠진다(숨겨진 탭 안에 열린 채 남지 않는다)', w.dialogs().length === 0 && w.doc.body.children.every((c) => c.localName !== 'dialog'));
    check('열려 있는 동안 두 번째 대화상자를 열어도 하나만 남는다(구조)', (() => {
      w.PC.claudeDialog.open({ title: 'a', body: [], buttons: [] });
      w.PC.claudeDialog.open({ title: 'b', body: [], buttons: [] });
      const n = w.dialogs().length;
      w.PC.claudeDialog.closeAll();
      return n === 1 && w.dialogs().length === 0;
    })());
  }

  // =============== 11. 쓰는 명령은 4개뿐 ===============
  {
    const used = new Set();
    const w = makeWorld({
      'claude.hook_status': () => statusOf(), 'claude.hook_preview': () => previewOf(),
      'claude.hook_install': () => ({ action: 'install', result: 'installed', added: [], removed_handlers: 0, legacy_removed: 0, record: 'r', disable_all_hooks_effective: false }),
      'claude.hook_remove': () => ({ action: 'remove', result: 'nothing_to_remove', added: [], removed_handlers: 0, legacy_removed: 0, record: null, disable_all_hooks_effective: false }),
    });
    await w.refresh();
    await w.click('claude-preview-install');
    await w.click('claude-confirm');
    w.dialogs()[0].querySelectorAll('button').filter((b) => b.textContent === '연결')[0].click();
    await settle();
    w.calls.forEach((c) => used.add(c.cmd));
    check('화면이 보낸 명령 ⊆ 4개 (claude.hook_status·preview·install·remove)', [...used].every((c) => ['claude.hook_status', 'claude.hook_preview', 'claude.hook_install', 'claude.hook_remove'].includes(c)), [...used]);
    check('"이미 …" 결과(nothing_to_remove 류)가 문구로 나온다', (() => { const r = w.PC.claudeText.resultText({ action: 'remove', result: 'nothing_to_remove' }); return r.text.indexOf('바꾼 것이 없습니다') >= 0; })());
  }

  // =============== 12. 신호 한 줄 (R4-T5a — claude.hook_status.signal, D-5 "연결했지만 신호 없음") ===============
  {
    const M = 60000;
    const now = 1000 * M;
    let sig = null;
    let st = () => statusOf(Object.assign({}, INSTALLED, { signal: sig }));
    const w = makeWorld({ 'claude.hook_status': () => st(), 'claude.hook_preview': () => previewOf() });
    await w.refresh();
    check('signal:null(판정 없음) → 신호 줄은 비어 있다', w.$('claude-signal') !== null && w.text('claude-signal') === '', w.text('claude-signal'));
    sig = { verdict: 'receiving', last_hook_ms: now - 3 * M, silent_since_ms: null, silent_after_min: 5, now_ms: now };
    await w.refresh();
    check('receiving → "마지막 신호: 3분 전"(본체 now_ms 기준) · 정상 색', w.text('claude-signal') === '마지막 신호: 3분 전' && w.$('claude-signal').className.indexOf('applied') >= 0, w.text('claude-signal'));
    check('판정 값이 data-verdict 로 남는다(앱 시험이 읽음)', w.$('claude-signal').dataset.verdict === 'receiving');
    // 신호만 바뀌는 5초 갱신은 줄을 새로 쓰지만 미리보기를 낡게 만들지 않는다
    await w.click('claude-preview-remove');
    sig = Object.assign({}, sig, { last_hook_ms: now - 10 * 1000, now_ms: now + 1000 });
    await w.refresh();
    check('신호 시각만 바뀐 갱신: 줄은 "방금" 으로, 미리보기는 낡지 않음', w.text('claude-signal') === '마지막 신호: 방금' && w.$('claude-stale') === null && w.$('claude-confirm') !== null && w.$('claude-confirm').disabled === false, w.text('claude-signal'));
    sig = { verdict: 'silent', last_hook_ms: null, silent_since_ms: now - 6 * M, silent_after_min: 5, now_ms: now };
    await w.refresh();
    const t = w.text('claude-signal');
    check('silent → D-5 문구 "연결했지만 신호가 없습니다 — … disableAllHooks, 관리자 정책" + 5분 · 주의 색',
      t.indexOf('연결했지만 신호가 없습니다') === 0 && t.indexOf('disableAllHooks, 관리자 정책') >= 0 && t.indexOf('5분') >= 0 && w.$('claude-signal').className.indexOf('pending') >= 0, t);
    sig = { verdict: 'no_signal_yet', last_hook_ms: null, silent_since_ms: null, silent_after_min: 5, now_ms: now };
    await w.refresh();
    check('no_signal_yet → "아직 신호가 없습니다"', w.text('claude-signal').indexOf('아직 신호가 없습니다') === 0, w.text('claude-signal'));
    sig = { verdict: 'not_receiving', last_hook_ms: now - M, silent_since_ms: null, silent_after_min: 5, now_ms: now };
    await w.refresh();
    check('not_receiving → 신호를 받지 않는다는 안내(칩 꺼짐) · [연결 해제] 길은 그대로', w.text('claude-signal').indexOf('신호를 받고 있지 않습니다') >= 0 && w.$('claude-preview-remove').disabled === false, w.text('claude-signal'));
    sig = { verdict: 'not_connected', last_hook_ms: null, silent_since_ms: null, silent_after_min: 5, now_ms: now };
    await w.refresh();
    check('not_connected → 줄 없음', w.text('claude-signal') === '');
    const ago = w.PC.claudeText.ago;
    check('ago 구간 = 막대 카드(model.rs ago)와 같음', ago(100000, 95000) === '방금' && ago(10000000, 10000000 - 3 * M) === '3분 전' && ago(1e8, 1e8 - 2 * 3600000) === '2시간 전' && ago(1e9, 1e9 - 3 * 86400000) === '3일 전' && ago(0, 5000) === '방금');
  }

  // =============== 12b. [R13 T-B3] 한·영 렌더 — 영어 화면에 키 꼴 글자 0 · 한글 0(본체가 준 글자 제외) · PC.t.missing() 0 · 언어를 바꿔도 본체 호출 0 ===============
  {
    const PROBLEM = '설정 파일의 JSON 이 깨져 있습니다'; // 본체가 준 글자(언어 중립 `problem` 이 없을 때의 옛 `problem_ko` — R13 T-B4a)
    const scanEn = (label, w) => {
      const r = scan(w.doc, { englishMode: true, allowHangul: (txt) => txt.indexOf(PROBLEM) >= 0 });
      check('[R13 T-B3] 영어: ' + label + ' — 키 꼴 글자 0', r.keyLike.length === 0, r.keyLike.slice(0, 3));
      check('[R13 T-B3] 영어: ' + label + ' — 한글 0(본체가 준 글자 제외)', r.hangul.length === 0, r.hangul.slice(0, 3));
    };
    const all = {
      state: 'partial', events_installed: EVENTS.slice(0, 5), events_missing: EVENTS.slice(5), planned_events: EVENTS.filter((x) => x !== 'PreToolUse'), legacy_count: 2, duplicated_events: 1,
      disable_all_hooks: { user: true, managed: false, effective: true }, allow_managed_hooks_only: { user: true, managed: null }, managed_read: 'unreadable', temp_left: true, hook_exe_found: false,
      signal: { verdict: 'silent', last_hook_ms: null, silent_since_ms: 1, silent_after_min: 5, now_ms: 100000 },
    };
    let st = statusOf(all);
    const handlers = { 'claude.hook_status': () => st, 'claude.hook_preview': (a) => previewOf(a.action === 'remove' ? { action: 'remove', removed_handlers: 5, branch: 'content_equivalent', added: [], hunks: [{ op: 'del', line: 4, text: '"Stop": []' }] } : { legacy_found: 2, disable_all_hooks_user: true }),
      'claude.hook_install': () => ({ result: 'installed', action: 'install', added: EVENTS.slice(), disable_all_hooks_effective: true }), 'claude.hook_remove': () => ({ action: 'remove', result: 'content_equivalent', added: [], removed_handlers: 5, legacy_removed: 0, record: 'undo-3.json', disable_all_hooks_effective: false }) };
    const w = makeWorld(handlers);
    await w.refresh();
    const before = w.calls.filter((c) => c.cmd !== 'i18n.table').length;
    w.lang.now = 'en';
    await w.PC.t.load();
    await settle();
    scanEn('카드 · 모든 안내(관리 정책·이전 위치·중복·축소안·중계기 없음·임시 파일·신호 없음)', w);
    check('[R13 T-B3] 영어: 제목 · 단추 · 상태 줄', w.text('h-claude') === 'Claude Code connection' && w.$('claude-preview-install').textContent === 'Preview the changes' && w.text('claude-headline').indexOf('Only partly connected') === 0, w.text('claude-headline'));
    check('[R13 T-B3] 영어: 언어를 바꿔도 본체 호출 0(표 받기 제외)', w.calls.filter((c) => c.cmd !== 'i18n.table').length === before);
    st = statusOf(Object.assign({}, all, { hook_exe_found: true })); // 중계기가 있어야 [변경 미리보기] 가 켜진다
    await w.refresh(true);
    await w.click('claude-preview-install');
    scanEn('연결 미리보기(차이 표시 포함)', w);
    check('[R13 T-B3] 영어: 미리보기 제목 · 차이 머리 · 접근성 이름', w.text('claude-preview-box').indexOf('Preview of the changes — connect') >= 0 && w.text('claude-preview-box').indexOf('Added — near line 3 of the settings file') >= 0
      && w.doc.querySelectorAll('div').some((d) => d.attrs && d.attrs['aria-label'] === 'Changes'), w.text('claude-preview-box'));
    await w.click('claude-confirm');
    scanEn('연결 확인 대화상자', w);
    w.PC.claude.closeDialogs();
    await w.click('claude-preview-close');
    st = statusOf(INSTALLED);
    await w.refresh(true);
    await w.click('claude-preview-remove');
    scanEn('해제 미리보기', w);
    await w.click('claude-confirm');
    scanEn('해제 확인 대화상자', w);
    w.dialogs()[0].querySelectorAll('button').filter((b) => b.textContent === 'Disconnect')[0].click();
    await settle();
    check('[R13 T-B3] 영어: 결과 한 줄(내용 동치)', w.text('claude-result').indexOf('Disconnected — only the pcdeck entries were removed') === 0, w.text('claude-result'));
    scanEn('결과 줄', w);
    st = statusOf({ state: 'unreadable', problem_ko: PROBLEM });
    await w.refresh(true);
    scanEn('읽을 수 없음 + 본체 이유', w);
    check('[R13 T-B3] 영어: PC.t.missing() 0', w.PC.t.missing().length === 0, w.PC.t.missing());
    w.lang.now = 'ko';
    await w.PC.t.load();
    await settle();
    check('[R13 T-B3] 다시 한국어 → 카드가 한국어로(제목·상태)', w.text('h-claude') === 'Claude Code 연결' && w.text('claude-headline').indexOf('설정 파일을 읽을 수 없음') === 0, w.text('claude-headline'));
  }

  // =============== 13. 가짜 응답 모양 = 본체 응답 모양 (R3-D10 유형 스윕) ===============
  {
    const rep = shapes.report();
    if (process.env.PCDECK_SHAPE_DUMP === '1') console.log('SHAPE-DUMP ' + JSON.stringify(rep));
    rep.forEach(([cmd, e]) => check('가짜 응답 모양 = 본체 응답(' + cmd + ', ' + e.calls + '회)', e.covered && e.bad.length === 0, e.covered ? e.bad.join(' | ') : '모양 파일에 없는 명령'));
    const all = ['claude.hook_status', 'claude.hook_preview', 'claude.hook_install', 'claude.hook_remove'];
    check('Claude 명령 4개가 모두 모양 대조를 거침', all.every((c) => rep.some((r) => r[0] === c)), rep.map((r) => r[0]));
  }

  console.log('NODE-RESULT pass=' + passed + ' fail=' + failed);
  process.exit(failed === 0 ? 0 : 1);
}

main().catch((e) => {
  console.log('FAIL 시험 자체가 예외로 멈춤 :: ' + (e && e.stack ? e.stack : e));
  console.log('NODE-RESULT pass=' + passed + ' fail=' + (failed + 1));
  process.exit(1);
});
