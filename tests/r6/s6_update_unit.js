'use strict';
/* 대시보드 "업데이트"(R6 S6 — ui/dashboard/update.js·update-text.js·설정 탭 칸·재시작 배너)의 브리지 없는 자기 시험. 앱을 띄우지 않는다(node 만, 외부 패키지 없음).
   진짜 index.html 모양(tests/r3/dash_dom_shim.js) 위에서 진짜 format.js·dom.js·update-text.js·update.js 를 돌리고, 본체 명령은 가짜 브리지가 답한다 —
   답을 **시험이 직접 내려** 늦게 온 옛 응답·실패·10초 잠금 같은 순서를 만든다. 가짜 응답은 본체 응답 모양(tests/r6/s6_payload_shapes.json —
   crates/pcdeck-core/tests/update_payload_shapes.rs 가 실제 응답 함수로 만든다)과 매번 대조한다.

     node tests/r6/s6_update_unit.js <저장소 경로>

   종료 코드: 0 = 모두 통과. */
const fs = require('fs');
const path = require('path');
const vm = require('vm');
const { Document, buildFromHtml, mismatches, fake } = require('../r3/dash_dom_shim.js');
const { tableReply } = require('../r13/dash_i18n_shim.js');

const repo = process.argv[2] || path.resolve(__dirname, '..', '..');
const ui = path.join(repo, 'ui', 'dashboard');
const SHAPES = JSON.parse(fs.readFileSync(path.join(repo, 'tests', 'r6', 's6_payload_shapes.json'), 'utf8'));
const HTML = fs.readFileSync(path.join(ui, 'index.html'), 'utf8');
const CSS = fs.readFileSync(path.join(ui, 'style.css'), 'utf8');
let passed = 0;
let failed = 0;

function check(name, ok, detail) {
  if (ok) {
    passed += 1;
    console.log('PASS ' + name);
  } else {
    failed += 1;
    console.log('FAIL ' + name + (detail !== undefined ? ' :: ' + String(typeof detail === 'string' ? detail : JSON.stringify(detail)).slice(0, 400) : ''));
  }
}

const settle = async () => { for (let i = 0; i < 12; i += 1) await new Promise((r) => setImmediate(r)); };
const BAD = [];

function world() {
  const doc = new Document();
  buildFromHtml(doc, HTML);
  const timers = [];
  const sandbox = {
    document: doc,
    setTimeout: (fn, ms) => { timers.push({ fn, ms, live: true }); return timers.length; },
    clearTimeout: (id) => { if (timers[id - 1]) timers[id - 1].live = false; },
    setInterval: () => 0,
    addEventListener: () => {},
    Date: Date, Math: Math, JSON: JSON, String: String, Object: Object, Promise: Promise,
  };
  sandbox.window = sandbox;
  vm.createContext(sandbox);
  const calls = [];
  sandbox.PC = {
    bridge: {
      connected: true,
      on: () => {},
      call: (cmd, args, timeoutMs) => cmd === 'i18n.table' ? Promise.resolve(tableReply(repo, 'ko')) : new Promise((resolve, reject) => {
        calls.push({ cmd: cmd, args: args === undefined ? undefined : JSON.parse(JSON.stringify(args)), timeoutMs: timeoutMs, resolve: resolve, reject: reject, done: false });
      }),
    },
  };
  for (const f of ['format.js', 'dom.js', 'winset-text.js', 'i18n-dom.js', 'update-text.js', 'update.js']) {
    new vm.Script(fs.readFileSync(path.join(ui, f), 'utf8'), { filename: f }).runInContext(sandbox);
  }
  const answer = (c, value) => {
    const variants = SHAPES[c.cmd] || [];
    const found = variants.map((s) => mismatches(value, s, c.cmd));
    if (!found.some((m) => m.length === 0)) BAD.push(found.reduce((a, b) => (b.length < a.length ? b : a), ['모양 없음 ' + c.cmd]));
    c.done = true;
    c.resolve(value);
  };
  const fail = (c, err) => { c.done = true; c.reject(err); };
  const pending = (cmd) => calls.filter((c) => c.cmd === cmd && !c.done);
  const runTimers = async () => {
    for (const t of timers.splice(0)) if (t.live) { t.fn(); await settle(); }
  };
  const $ = (id) => doc.getElementById(id);
  return { doc, PC: sandbox.PC, calls, answer, fail, pending, runTimers, timers, $, dialogs: () => doc.querySelectorAll('dialog') };
}

/** 본체 모양의 상태 응답(기본 = 최신·설치 폴더에서 실행 중). 언어 중립 칸(notes·reason·notice·message — R13 T-B4a)은 null 로 두고 옛 *_ko 로 글자를 준다(pick 의 대체 경로를 함께 본다). */
const st = (patch) => fake(SHAPES, 'update.status', Object.assign({
  enabled: true, source_set: true, state: 'idle', current: '0.1.0', offered: null, notes: null, notes_ko: null, last_check_ms: null, reason: null, reason_ko: null,
  notice: null, notice_ko: null, can_install: false, installed: '0.1.0', placement: 'here', restart_needed: false,
}, patch), 0);
const avail = (patch) => st(Object.assign({ state: 'available', offered: '0.2.0', notes_ko: '첫 줄\n둘째 줄', can_install: true, last_check_ms: 1795134600000 }, patch));
/** 화면 시작(단추 연결 + 처음 상태 읽기)을 하고 첫 상태 응답을 내려 준다. */
async function boot(w, status) {
  w.PC.update.start();
  await settle();
  w.answer(w.pending('update.status')[0], status);
  await settle();
}
const reply = (patch) => fake(SHAPES, 'update.check', patch, 0);
const shapeOk = (cmd, v) => (SHAPES[cmd] || []).some((s) => mismatches(v, s, cmd).length === 0);

/** 표를 받아 둔 세계(R13 — 상태 글이 문구 표에서 온다). */
async function W() { const w = world(); await w.PC.t.ready(); return w; }

async function main() {
  const TX = (await W()).PC.updateText;
  const vis = (w, id) => w.$(id).hidden === false;

  // 1) 정적 문구: 텔레메트리 첫 줄·스위치 이름·설명(§4.4)·단추 이름
  {
    const w = await W();
    await w.PC.t.ready(); // 문구 표(R13) — index.html 의 고정 글자(data-t)는 표를 받은 뒤 채워진다
    await settle();
    const settingsHtml = HTML.split('id="panel-settings"')[1];
    const firstP = settingsHtml.split('<p')[1];
    check('설정 탭 첫 줄 = "텔레메트리: 꺼짐 — pcdeck 은 사용 정보를 보내지 않습니다"(스위치 없음)', firstP.includes('data-t="dash.settings.telemetry"') && w.$('telemetry').textContent === '텔레메트리: 꺼짐 — pcdeck 은 사용 정보를 보내지 않습니다');
    const tele = settingsHtml.slice(settingsHtml.indexOf('id="telemetry"'), settingsHtml.indexOf('</p>', settingsHtml.indexOf('id="telemetry"')));
    check('텔레메트리 줄에 입력·스위치가 없다', !/<input|<button|<select/.test(tele));
    check('업데이트 칸은 텔레메트리 줄 아래·다른 카드(화면 가리기)보다 위', settingsHtml.indexOf('id="card-update"') > settingsHtml.indexOf('id="telemetry"') && settingsHtml.indexOf('id="card-update"') < settingsHtml.indexOf('id="h-screen"'));
    const sw = w.$('in-update_check_enabled');
    check('스위치 "업데이트 확인"(체크 상자, 설정 키 update_check_enabled)', !!sw && sw.type === 'checkbox' && sw.parentNode.textContent.trim() === '업데이트 확인');
    const hint = w.$('card-update').querySelector('.hint');
    check('스위치 설명 = SPEC-R6 §4.4 원문', hint.textContent === '켜면 하루 한 번 GitHub 에 연결해 새 버전이 있는지 봅니다. GitHub 는 이 PC 의 IP 주소를, 배포자는 목록을 내려받은 전체 횟수를 볼 수 있습니다. pcdeck 의 정보는 보내지 않습니다.', hint.textContent);
    check('단추 이름: 지금 확인 · 지금 설치 · 나중에 · 다시 시작', w.$('upd-check').textContent === '지금 확인' && w.$('upd-install').textContent === '지금 설치' && w.$('upd-later').textContent === '나중에' && w.$('btn-restart').textContent === '다시 시작');
    check('배너 문구 = "다시 시작해야 새 버전이 적용됩니다"', w.$('restart-banner').querySelector('.restart-text').textContent === '다시 시작해야 새 버전이 적용됩니다');
    check('처음에는 배너·설치 단추·나중에 단추가 숨어 있다', w.$('restart-banner').hidden === true && w.$('upd-install').hidden === true && w.$('upd-later').hidden === true);
    check('대화상자 요소가 문서에 없다(대화상자를 쓰지 않는다)', w.dialogs().length === 0 && !/<dialog/.test(HTML.split('id="card-update"')[1].split('</article>')[0]));
    check('변경 내용 칸은 CSS white-space: pre-line', /\.upd-notes\s*\{[^}]*white-space:\s*pre-line/.test(CSS));
  }

  // 2) 상태 글 — 상태마다 한 줄
  {
    const w = await W();
    const U = w.PC.update;
    const line = (s) => U.statusLine(s, null);
    check('배포처 없음이 가장 먼저(켜짐이어도)', line(st({ source_set: false })).text === '배포처가 정해지지 않은 빌드 — 업데이트를 확인하지 않습니다');
    check('배포처 없음은 꺼짐보다 먼저', line(st({ source_set: false, enabled: false })).text === TX.noSource);
    check('꺼짐', line(st({ enabled: false })).text === '업데이트 확인이 꺼져 있습니다');
    check('확인 전', line(st({})).text === '아직 확인하지 않았습니다');
    check('확인 중', line(st({ state: 'checking' })).text === '확인 중…' && line(st({ state: 'checking' })).kind === 'pending');
    const ok = line(st({ last_check_ms: 1795134600000 }));
    check('최신 (마지막 확인 HH:MM)', /^최신 버전입니다 \(마지막 확인 \d{1,2}:\d{2}[^)]*\)$/.test(ok.text) && ok.kind === 'applied', ok.text);
    check('새 버전 x.y.z 있음', line(avail({})).text === '새 버전 0.2.0 있음');
    check('내려받는 중', line(avail({ state: 'downloading', can_install: false })).text === '새 버전 0.2.0 내려받는 중…');
    check('설치 파일 준비됨', line(avail({ state: 'ready' })).text === '설치 파일이 준비되었습니다');
    check('실패: 본체의 사유 글 그대로', line(st({ state: 'failed', reason_ko: '업데이트 확인 서버에 연결하지 못했습니다' })).text === '업데이트 확인 서버에 연결하지 못했습니다' && line(st({ state: 'failed', reason_ko: 'x' })).kind === 'failed');
    check('[나중에] 뒤', U.statusLine(avail({}), '0.2.0').text === '나중에 설치하기로 했습니다 — 새 버전 0.2.0');
    check('[나중에] 는 다른 버전에는 적용되지 않는다', U.statusLine(avail({ offered: '0.3.0' }), '0.2.0').text === '새 버전 0.3.0 있음');
  }

  // 3) 렌더: 변경 내용(textContent + pre-line)·단추·버전 두 줄·배너
  {
    const w = await W();
    const U = w.PC.update;
    // 변경 내용은 글자로만 — 마크업 모양 글자도 요소가 되지 않는다. LF 는 남는다
    const hostile = '<img src=x onerror=alert(1)>\n<b>굵게</b>\n둘째 줄 \\ 역슬래시';
    U.render(avail({ notes_ko: hostile }));
    check('변경 내용: 본체가 준 글자 그대로(textContent), LF 유지', w.$('upd-notes').textContent === hostile && w.$('upd-notes-wrap').hidden === false);
    check('변경 내용 안에 요소가 하나도 없다(마크업으로 해석되지 않음)', w.$('upd-notes').children.length === 0 && w.$('upd-notes').childNodes.every((n) => n.nodeType === 3));
    check('"변경 내용" 제목 줄', w.$('upd-notes-label').textContent === '변경 내용');
    check('새 버전이면 [지금 설치]·[나중에] 가 보인다, [지금 확인] 은 켜짐', vis(w, 'upd-install') && vis(w, 'upd-later') && w.$('upd-check').disabled === false);
    U.render(avail({ state: 'downloading', can_install: false }));
    check('받는 중: 변경 내용은 보이고 설치 단추는 없다, [지금 확인] 꺼짐, 1초 뒤 다시 읽기 예약', w.$('upd-notes-wrap').hidden === false && w.$('upd-install').hidden === true && w.$('upd-check').disabled === true && w.timers.some((t) => t.live && t.ms === 1000));
    U.render(avail({ state: 'ready' }));
    check('준비됨: [지금 설치] 는 보이고 [나중에] 는 없다', vis(w, 'upd-install') && w.$('upd-later').hidden === true && w.$('upd-check').disabled === true);
    // 설치기 시작 실패(본체가 failed + 사유 + can_install)
    U.render(avail({ state: 'failed', reason_ko: '설치기를 시작하지 못했습니다' }));
    check('설치기 시작 실패: 이유가 보이고 [지금 설치] 로 다시 시도할 수 있다, 변경 내용도 남는다', w.$('upd-status').textContent === '설치기를 시작하지 못했습니다' && w.$('upd-status').className.includes('failed') && vis(w, 'upd-install') && w.$('upd-later').hidden === true && w.$('upd-notes-wrap').hidden === false);
    U.render(st({ state: 'failed', reason_ko: '내려받은 설치 파일이 목록과 달라 지웠습니다', offered: null, can_install: false }));
    check('내려받기 실패(제안 없음): 설치 단추·변경 내용 없음', w.$('upd-install').hidden === true && w.$('upd-notes-wrap').hidden === true);
    U.render(st({ state: 'failed', reason_ko: 'x', notice_ko: '업데이트 확인이 계속 실패합니다 — 배포 페이지에서 새 설치 파일을 직접 받으세요' }));
    check('연속 실패 안내(본체 글자)가 보인다', w.$('upd-notice').hidden === false && w.$('upd-notice').textContent.startsWith('업데이트 확인이 계속 실패합니다'));
    U.render(st({}));
    check('안내는 평소에 숨어 있다', w.$('upd-notice').hidden === true);
    U.render(st({ source_set: false }));
    check('배포처 없음: [지금 확인] 꺼짐·설치 단추 없음', w.$('upd-check').disabled === true && w.$('upd-install').hidden === true && w.$('upd-status').textContent === TX.noSource);
    U.render(st({ enabled: false }));
    check('꺼짐: [지금 확인] 꺼짐', w.$('upd-check').disabled === true);

    // 버전 두 줄
    U.render(st({ current: '0.1.0', installed: '0.2.0' }));
    check('버전 두 줄: 실행 중인 버전·설치된 버전', w.$('upd-running').textContent === '실행 중인 버전: 0.1.0' && w.$('upd-installed').textContent === '설치된 버전: 0.2.0');
    U.render(st({ installed: null, placement: 'none' }));
    check('설치 정보 없음 — 직접 실행', w.$('upd-installed').textContent === '설치된 버전: 설치 정보 없음 — 직접 실행' && w.$('upd-elsewhere').hidden === true);
    U.render(st({ installed: '0.2.0', placement: 'elsewhere' }));
    check('설치 폴더가 아닌 곳: 설정 탭에 "설치되지 않은 위치에서 실행 중" 한 줄', w.$('upd-elsewhere').hidden === false && w.$('upd-elsewhere').textContent === '설치되지 않은 위치에서 실행 중');
    U.render(st({ placement: 'here' }));
    check('설치 폴더에서 실행 중이면 그 줄은 없다', w.$('upd-elsewhere').hidden === true);

    // 배너: 홈·설정에서만, restart_needed 일 때만
    U.render(st({ installed: '0.2.0', restart_needed: true }));
    check('배너: 홈 탭(처음 탭)에서 보인다', w.$('restart-banner').hidden === false);
    U.onTab('modes');
    check('배너: 다른 탭(작업 모드)에서는 숨는다', w.$('restart-banner').hidden === true);
    U.onTab('settings');
    check('배너: 설정 탭에서 보인다', w.$('restart-banner').hidden === false);
    U.onTab('devices');
    check('배너: 내 기기 탭에서는 숨는다', w.$('restart-banner').hidden === true);
    U.onTab('home');
    U.render(st({ installed: '0.1.0', restart_needed: false }));
    check('배너: 같은 버전이면 없다(해제)', w.$('restart-banner').hidden === true);
    check('순수 판정 bannerVisible: 탭·플래그', U.bannerVisible(st({ restart_needed: true }), 'home') && U.bannerVisible(st({ restart_needed: true }), 'settings') && !U.bannerVisible(st({ restart_needed: true }), 'storage') && !U.bannerVisible(st({ restart_needed: false }), 'home') && !U.bannerVisible(null, 'home'));
  }

  // 4) 상태 읽기: 시작 때 update.status 를 부른다 · 응답을 그린다 · 실패(안전 모드 등)면 이유를 보이고 배너·단추를 숨긴다
  {
    const w = await W();
    w.PC.update.start();
    await settle();
    check('start() 가 update.status 를 요청한다(인자 없음)', w.pending('update.status').length === 1 && w.pending('update.status')[0].args === undefined);
    w.answer(w.pending('update.status')[0], avail({ installed: '0.2.0', restart_needed: true }));
    await settle();
    check('응답이 그려진다: 새 버전·배너', w.$('upd-status').textContent === '새 버전 0.2.0 있음' && w.$('restart-banner').hidden === false);
    w.PC.update.refresh();
    await settle();
    w.fail(w.pending('update.status')[0], { code: 'LOCAL_REFUSED', message: '이 실행에서는 업데이트를 쓸 수 없습니다', message_ko: '이 실행에서는 업데이트를 쓸 수 없습니다' });
    await settle();
    check('본체가 거부(안전 모드)하면 이유가 보이고 배너·설치 단추·[지금 확인] 이 사라진다', w.$('upd-status').textContent === '이 실행에서는 업데이트를 쓸 수 없습니다' && w.$('restart-banner').hidden === true && w.$('upd-install').hidden === true && w.$('upd-check').disabled === true);
    // 늦게 온 옛 응답은 버린다
    w.PC.update.refresh();
    w.PC.update.refresh();
    await settle();
    const [old, fresh] = w.pending('update.status');
    w.answer(fresh, st({ last_check_ms: null }));
    await settle();
    w.answer(old, avail({}));
    await settle();
    check('옛 응답이 새 응답을 덮지 않는다', w.$('upd-status').textContent === '아직 확인하지 않았습니다', w.$('upd-status').textContent);
  }

  // 5) [지금 확인] — 요청·10초 잠금·메시지
  {
    const w = await W();
    await boot(w, st({ last_check_ms: 1 }));
    check('[지금 확인] 이 켜져 있다', w.$('upd-check').disabled === false);
    w.$('upd-check').click();
    await settle();
    check('누르면 update.check 를 보낸다(인자 없음)', w.pending('update.check').length === 1 && w.pending('update.check')[0].args === undefined);
    check('누르자마자 꺼진다(10초 잠금)', w.$('upd-check').disabled === true);
    w.answer(w.pending('update.check')[0], reply({ result: 'started', message: null, message_ko: null }));
    await settle();
    check('확인 뒤 상태를 다시 읽는다', w.pending('update.status').length === 1);
    w.answer(w.pending('update.status')[0], st({ state: 'checking' }));
    await settle();
    check('확인 중에는 1초마다 상태를 읽는다(예약)', w.timers.some((t) => t.live && t.ms === 1000));
    check('잠금이 풀리기 전에는 상태를 다시 그려도 꺼져 있다', w.$('upd-check').disabled === true);
    // 10초 뒤: 타이머(CHECK_LOCK_MS + 50)가 다시 그리면 켜진다(시계를 건너뛰어 흉내)
    const realNow = Date.now;
    Date.now = () => realNow() + 10100;
    w.PC.update.render(st({ last_check_ms: 2 }));
    check('10초가 지나면 다시 켜진다', w.$('upd-check').disabled === false);
    Date.now = realNow;
    // 너무 빨리 누름 → 본체 메시지를 보여 준다
    const w2 = await W();
    await boot(w2, st({ last_check_ms: 1 }));
    w2.$('upd-check').click();
    await settle();
    w2.answer(w2.pending('update.check')[0], reply({ result: 'too_soon', message: null, message_ko: '방금 확인했습니다 — 잠시 뒤에 다시 눌러 주세요' }));
    await settle();
    check('too_soon 이면 본체 메시지가 보인다', w2.$('upd-result').textContent === '방금 확인했습니다 — 잠시 뒤에 다시 눌러 주세요');
    // 실패
    const w3 = await W();
    await boot(w3, st({}));
    w3.$('upd-check').click();
    await settle();
    w3.fail(w3.pending('update.check')[0], { code: 'LOCAL_REFUSED', message: '이 실행에서는 업데이트를 쓸 수 없습니다', message_ko: '이 실행에서는 업데이트를 쓸 수 없습니다' });
    await settle();
    check('명령 오류면 이유가 보인다', w3.$('upd-result').textContent === '이 실행에서는 업데이트를 쓸 수 없습니다' && w3.$('upd-result').className.includes('failed'));
  }

  // 6) [지금 설치]·[나중에]
  {
    const w = await W();
    await boot(w, avail({}));
    w.$('upd-install').click();
    await settle();
    const c = w.pending('update.install')[0];
    check('[지금 설치] → update.install {version:"0.2.0"} (인자는 version 하나 — 경로·주소 없음)', !!c && JSON.stringify(c.args) === '{"version":"0.2.0"}', c && c.args);
    check('보내는 동안 [지금 설치] 가 꺼진다(두 번 눌림 방지)', w.$('upd-install').disabled === true);
    w.answer(c, fake(SHAPES, 'update.install', { result: 'started', message: null, message_ko: null }, 0));
    await settle();
    check('시작되면 오류 글 없이 상태를 다시 읽는다', w.$('upd-result').textContent === '' && w.pending('update.status').length === 1 && w.$('upd-install').disabled === false);
    w.answer(w.pending('update.status')[0], avail({ state: 'downloading', can_install: false }));
    await settle();
    check('받는 중으로 바뀐다', w.$('upd-status').textContent === '새 버전 0.2.0 내려받는 중…');
    // 설치기 시작 실패 응답 → 이유가 보인다
    const w2 = await W();
    await boot(w2, avail({ state: 'ready' }));
    w2.$('upd-install').click();
    await settle();
    w2.answer(w2.pending('update.install')[0], fake(SHAPES, 'update.install', { result: 'launch_failed', message: null, message_ko: '설치기를 시작하지 못했습니다' }, 2));
    await settle();
    check('launch_failed → 이유가 실패 모양으로 보인다', w2.$('upd-result').textContent === '설치기를 시작하지 못했습니다' && w2.$('upd-result').className.includes('failed'));
    // 제안이 바뀐 경우
    const w3 = await W();
    await boot(w3, avail({}));
    w3.$('upd-install').click();
    await settle();
    w3.answer(w3.pending('update.install')[0], fake(SHAPES, 'update.install', { result: 'not_offered', message: null, message_ko: '지금 제안 중인 버전이 아닙니다 — [지금 확인] 으로 다시 확인해 주세요' }, 1));
    await settle();
    check('not_offered → 본체 메시지', w3.$('upd-result').textContent.startsWith('지금 제안 중인 버전이 아닙니다'));
    // [나중에]
    const w4 = await W();
    await boot(w4, avail({}));
    w4.$('upd-later').click();
    check('[나중에]: 단추·변경 내용이 숨고 상태 글이 바뀐다(본체 명령 없음)', w4.$('upd-install').hidden === true && w4.$('upd-later').hidden === true && w4.$('upd-notes-wrap').hidden === true && w4.$('upd-status').textContent === '나중에 설치하기로 했습니다 — 새 버전 0.2.0' && w4.calls.filter((c) => c.cmd !== 'update.status').length === 0);
    w4.PC.update.render(avail({}));
    check('[나중에] 는 상태를 다시 읽어도 유지된다', w4.$('upd-install').hidden === true);
    w4.$('upd-check').click();
    await settle();
    w4.answer(w4.pending('update.check')[0], reply({ result: 'started', message: null, message_ko: null }));
    await settle();
    w4.answer(w4.pending('update.status')[0], avail({}));
    await settle();
    check('[지금 확인] 이 [나중에] 를 풀어 다시 보여 준다', w4.$('upd-install').hidden === false && w4.$('upd-status').textContent === '새 버전 0.2.0 있음');
  }

  // 7) [다시 시작]
  {
    const w = await W();
    await boot(w, st({ installed: '0.2.0', restart_needed: true }));
    w.$('btn-restart').click();
    await settle();
    const c = w.pending('update.restart')[0];
    check('[다시 시작] → update.restart (인자 없음)', !!c && c.args === undefined);
    check('누르면 꺼진다', w.$('btn-restart').disabled === true);
    w.answer(c, fake(SHAPES, 'update.restart', { result: 'restarting', message: null, message_ko: null }, 0));
    await settle();
    check('restarting 이면 앱이 곧 끝난다 — 단추는 꺼진 채, 오류 글 없음', w.$('btn-restart').disabled === true && w.$('restart-result').textContent === '');
    const w2 = await W();
    await boot(w2, st({ installed: '0.2.0', restart_needed: true }));
    w2.$('btn-restart').click();
    await settle();
    w2.answer(w2.pending('update.restart')[0], fake(SHAPES, 'update.restart', { result: 'not_possible', message: null, message_ko: '다시 시작할 수 없습니다 — 설치된 위치에서 실행 중이 아니거나 설치 폴더에서 pcdeck.exe 를 찾지 못했습니다' }, 1));
    await settle();
    check('not_possible → 이유가 보이고 다시 누를 수 있다', w2.$('restart-result').textContent.startsWith('다시 시작할 수 없습니다') && w2.$('btn-restart').disabled === false);
    const w3 = await W();
    await boot(w3, st({ installed: '0.2.0', restart_needed: true }));
    w3.$('btn-restart').click();
    await settle();
    w3.fail(w3.pending('update.restart')[0], { code: 'LOCAL_REFUSED', message: '이 실행에서는 업데이트를 쓸 수 없습니다', message_ko: '이 실행에서는 업데이트를 쓸 수 없습니다' });
    await settle();
    check('명령 오류 → 이유가 보이고 다시 누를 수 있다', w3.$('restart-result').textContent === '이 실행에서는 업데이트를 쓸 수 없습니다' && w3.$('btn-restart').disabled === false);
  }

  // 8) 계약: 보내는 명령은 업데이트 4개뿐 · 인자 키 · 대화상자 0
  {
    const w = await W();
    await boot(w, avail({ installed: '0.2.0', restart_needed: true }));
    for (const id of ['upd-check', 'upd-install', 'upd-later', 'btn-restart']) { w.$(id).click(); await settle(); }
    const names = Array.from(new Set(w.calls.map((c) => c.cmd))).sort();
    check('보낸 명령은 update.check · update.install · update.restart 뿐(status 는 읽기)', names.every((n) => ['update.check', 'update.install', 'update.restart', 'update.status'].includes(n)), names);
    check('install 인자 키는 version 하나', w.calls.filter((c) => c.cmd === 'update.install').every((c) => Object.keys(c.args).join() === 'version'));
    check('그 밖 명령은 인자가 없다', w.calls.filter((c) => c.cmd !== 'update.install').every((c) => c.args === undefined));
    check('대화상자가 한 번도 생기지 않았다', w.dialogs().length === 0);
  }

  // 9) 화면 파일의 문구가 본체 상수와 같은지는 Rust 시험(assets)이 본다 — 여기서는 update-text.js 가 설정 안내 줄을 만들지 않는다는 것만
  {
    const js = fs.readFileSync(path.join(ui, 'update.js'), 'utf8') + fs.readFileSync(path.join(ui, 'update-text.js'), 'utf8');
    check('update.js 에 innerHTML·fetch·eval·dialog 가 없다', !/innerHTML|outerHTML|insertAdjacentHTML|fetch\(|eval\(|new Function|<dialog|showModal/.test(js));
    check('응답 글자를 넣는 곳은 textContent 뿐', (js.match(/textContent/g) || []).length >= 6);
  }

  // 10) 응답 모양 대조
  check('가짜 응답 모양 = tests/r6/s6_payload_shapes.json (실제 본체 응답 모양) — 모든 응답', BAD.length === 0, BAD);
  const wrong = { result: 1, message: 'x' };
  check('음성 대조군: 틀린 키·종류는 모양 대조에 걸린다', !shapeOk('update.check', wrong) && mismatches(wrong, SHAPES['update.check'][0], 'x').length >= 2);
  check('음성 대조군: 본체에 없는 키가 있는 상태 응답은 걸린다', !shapeOk('update.status', Object.assign(st({}), { url: 'https://x.invalid/a.exe' })));

  console.log('== s6_update_unit: ' + passed + ' PASS / ' + failed + ' FAIL');
  process.exit(failed === 0 ? 0 : 1);
}

main().catch((e) => { console.log('FAIL 예외 ' + (e && e.stack)); process.exit(1); });
