'use strict';
/* "내 기기" 탭(R5-T7a) - 브리지 없는 자기 시험 (dash_peers.py --self-test 가 부른다).
   진짜 대시보드 파일(ui/dashboard/peers*.js, index.html)을 작은 DOM 흉내(tests/r3/dash_dom_shim.js) 위에서 돌리고, 본체 명령은 가짜 브리지가
   답한다. 가짜 응답은 본체 응답 모양(tests/r3/payload_shapes.json — crates/pcdeck-core/tests/storage_payload_shapes.rs 가 실제 처리기를
   test-loopback 두세 인스턴스로 돌려 만든 것)과 매 호출 대조한다(R3-D10 교훈).
   보는 것: 쓸 수 없음 · 새 홈 · 기기 카드 4상태(+확인 중·확인 전) · 깨우기 결과 문구 · 시계 차이 · 권한 낮추기(순위 표) · 메인 · 연결 끊기 ·
            열쇠를 읽을 수 없음 · 같은 공유기 스위치 · 연결 받기 줄 · 호스트(코드 · 틀린 코드 · 잠금 · 숨기기 · 승인 창 · 결과) ·
            조이너(발견 · N-07 · 빈 목록 · 직접 입력 CGNAT · 코드 · 실패 문구 · 승인) · 글자 주입 · 대화상자 DOM 제거 · 코드(I-P1). */
const fs = require('fs');
const path = require('path');
const vm = require('vm');
const { Document, El, buildFromHtml, loadShapes, shapeRecorder, fake } = require('../r3/dash_dom_shim.js');
const { tableReply, scan } = require('../r13/dash_i18n_shim.js');

const repo = process.argv[2];
const ui = path.join(repo, 'ui', 'dashboard');
let passed = 0;
let failed = 0;
const SHAPES = loadShapes(repo);
const shapes = shapeRecorder(SHAPES);

// 흉내에 없는 표준 DOM 하나(Node.contains) — 이 시험 안에서만 더한다
if (!El.prototype.contains) {
  El.prototype.contains = function (n) {
    while (n) { if (n === this) return true; n = n.parentNode; }
    return false;
  };
}

function check(name, ok, detail) {
  if (ok) {
    passed += 1;
    console.log('PASS ' + name);
  } else {
    failed += 1;
    console.log('FAIL ' + name + (detail !== undefined ? ' :: ' + String(typeof detail === 'string' ? detail : JSON.stringify(detail)).slice(0, 400) : ''));
  }
}

const read = (f) => fs.readFileSync(path.join(ui, f), 'utf8');
const settle = async () => { for (let i = 0; i < 16; i += 1) await new Promise((r) => setImmediate(r)); };

function scriptList() {
  const out = [];
  const re = /<script src="([^"]+)"/g;
  let m;
  const html = read('index.html');
  while ((m = re.exec(html)) !== null) out.push(m[1]);
  return out;
}

const err = (code, msg) => ({ code: code, message: msg, message_ko: msg }); // 본체는 message(지금 언어)와 옛 message_ko 를 함께 보낸다(D-2)
const ID = (c) => c.repeat(32);
const JOINER_FAIL = '연결하지 못했습니다. 호스트 PC 에서 [새 코드 만들기] 를 누른 뒤 새 코드를 입력하세요. 호스트 화면에 \'누군가 잘못된 코드를 입력했습니다\' 경고가 없었다면 다른 PC 가 중간에 끼어들었을 수 있습니다.';
const DUP_TEXT = '같은 표시를 가진 PC 가 둘 있습니다 — 다른 PC 가 흉내 내고 있을 수 있습니다. 호스트 PC 의 주소를 직접 입력하세요';
const EMPTY_TEXT = '같은 네트워크에 대기 중인 PC 가 없습니다. 주소를 아는 경우 직접 입력하세요. (호스트 PC 의 방화벽이나 공유기의 기기 격리 설정 때문에 보이지 않을 수도 있습니다)';

// ---------- 실제 모양의 가짜 응답 ----------

function selfOf(patch) {
  return Object.assign({ device_id: ID('a'), fingerprint: 'aaaa aaaa', name: '내 노트북', is_hq: false, key_state: 'ready', replace_offered: false }, patch || {});
}

function device(patch) {
  return Object.assign({
    device_id: ID('b'), fingerprint: 'bbbb bbbb', name: '거실 PC', trust_state: 'trusted', perm_peer_to_me: 'view', perm_me_to_peer: 'view',
    transport: 'lan', is_hq: false, status: 'connected', failures: 0, skew_min: null, last_error: null, paired_at_ms: 1800000000000,
    revoked_at_ms: null, address: '192.168.0.5:46410', allows: { cleanup: false, power: false }, wake: null,
  }, patch || {});
}

function listOf(o) {
  o = o || {};
  return { self: selfOf(o.self), listen: Object.assign({ open: false, port: 46410, lan_enabled: false, error: null }, o.listen || {}), devices: o.devices || [] };
}

function approvalOf(patch) {
  return Object.assign({
    peer_name: '서재 PC', peer_app_version: '0.1.0', peer_device_id: ID('c'), confirm: 'K7QD2MXA', my_fingerprint: 'aaaa aaaa',
    peer_fingerprint: 'cccc cccc', shared_address_warning: false, revoked_before_ms: null, remaining_ms: 58000, default_perm: 'view',
  }, patch || {});
}

function hostOf(patch) {
  return Object.assign({ phase: 'idle', tag: null, tailscale: false, expires_in_ms: null, wrong_count: 0, locked_remaining_ms: null, source: null,
    approval: null, last: null }, patch || {});
}

function joinerOf(patch) {
  return Object.assign({ phase: 'idle', peer: null, approval: null, fail: null, fail_text: null, device_id: null, shared_address_warning: false }, patch || {});
}

function codeOf(code, patch) {
  return Object.assign({ code: code, tag: 'K7QD', expires_in_ms: 120000, tailscale: false }, patch || {});
}

/** 새 세계: 문서(index.html 모양) + 진짜 JS + 가짜 브리지. core = 바꿀 수 있는 가짜 본체 상태. */
function makeWorld(core) {
  const doc = new Document();
  buildFromHtml(doc, read('index.html'));
  const timers = new Map();
  let tid = 0;
  const sandbox = {
    document: doc, console: console, setTimeout: () => 0, clearTimeout: () => {},
    setInterval: (fn) => { tid += 1; timers.set(tid, fn); return tid; },
    clearInterval: (id) => { timers.delete(id); },
  };
  sandbox.window = sandbox;
  vm.createContext(sandbox);
  const run = (f) => new vm.Script(read(f), { filename: f }).runInContext(sandbox);
  run('format.js');
  run('dom.js');
  run('winset-text.js'); // 문구 표(PC.t) — 글자는 코어 표(dash_peers.rs)에 있다(R13 T-B3)
  const calls = [];
  const handlers = {
    'i18n.table': () => tableReply(repo, core.lang || 'ko'),
    'peers.list': () => (core.listError ? (() => { throw core.listError; })() : core.list),
    'pairing.status': () => ({ host: core.host, joiner: core.joiner }),
    'pairing.start_host': (a) => { if (core.startError) throw core.startError; core.host = hostOf({ phase: 'waiting', tag: 'K7QD', tailscale: !!a.tailscale, expires_in_ms: 120000 }); return codeOf(core.code, { tailscale: !!a.tailscale }); },
    'pairing.new_code': () => { core.code = core.nextCode || core.code; core.host = hostOf({ phase: 'waiting', tag: 'K7QD', expires_in_ms: 120000, wrong_count: 0 }); return codeOf(core.code); },
    'pairing.current_code': () => { if (core.host.phase === 'locked' || core.host.phase === 'idle') throw err('LOCAL_REFUSED', '대기 중이 아닙니다'); return codeOf(core.code); },
    'pairing.cancel': (a) => { if (!a || a.role === 'host') core.host = hostOf({ last: { result: 'cancelled', device_id: null } }); return {}; },
    'pairing.discover': () => core.discover,
    'pairing.join': () => { if (core.joinError) throw core.joinError; core.joiner = joinerOf({ phase: 'connecting', peer: '192.168.0.9:46410' }); return core.joiner; },
    'pairing.enter_code': (a) => { if (core.enterError) throw core.enterError; core.entered.push(a.code); return {}; },
    'pairing.approve': () => ({}),
    'pairing.reject': () => ({}),
    'peers.revoke': () => ({ changed: true }),
    'peers.set_permission': () => ({}),
    'peers.set_hq': () => ({}),
    'peers.wake': () => { if (core.wakeError) throw core.wakeError; return { route: 'direct' }; },
    'peers.probe_power': () => ({ powered: core.powered || 'yes', route: 'direct' }),
    'peers.refresh': () => ({ online: false }),
    'peers.replace_key': () => ({ revoked: 2, new_device_id: ID('d') }),
    'peers.set_lan_listen': () => ({}),
    'peers.retry_listen': () => ({}),
  };
  sandbox.PC.bridge = {
    connected: true, on: () => {},
    call: (cmd, args) => {
      calls.push({ cmd: cmd, args: args === undefined ? undefined : JSON.parse(JSON.stringify(args)) });
      return new Promise((resolve, reject) => {
        const fn = handlers[cmd];
        if (!fn) { reject(err('INTERNAL', '가짜 브리지에 ' + cmd + ' 가 없습니다')); return; }
        let v;
        try { v = fn(args); } catch (e) { reject(e); return; }
        if (cmd !== 'i18n.table') shapes.check(cmd, v); // 문구 표 응답은 모양 파일 밖(tests/r13 도우미가 코어 표를 읽어 만든다)
        resolve(v);
      });
    },
  };
  scriptList().filter((f) => /^peers/.test(f)).forEach(run);
  const w = { doc: doc, PC: sandbox.PC, calls: calls, core: core, timers: timers };
  w.$ = (id) => doc.getElementById(id);
  w.text = (id) => (w.$(id) ? w.$(id).textContent : null);
  w.count = (cmd) => calls.filter((c) => c.cmd === cmd).length;
  w.last = (cmd) => calls.filter((c) => c.cmd === cmd).pop();
  w.dialogs = () => doc.querySelectorAll('dialog');
  w.dlgText = () => (w.dialogs()[0] ? w.dialogs()[0].textContent : '');
  w.btn = (label) => { const d = w.dialogs()[0]; return d ? d.querySelectorAll('button').filter((b) => b.textContent === label)[0] || null : null; };
  w.clickBtn = async (label) => { const b = w.btn(label); if (b) b.click(); await settle(); return !!b; };
  w.click = async (id) => { const e = w.$(id); if (e) e.click(); await settle(); return !!e; };
  w.show = async () => { w.$('panel-devices').hidden = false; w.PC.peers.start(); await w.PC.peers.refresh(); await settle(); w.PC.peers.onShow(); await settle(); };
  w.hide = () => { w.$('panel-devices').hidden = true; w.PC.peers.closeDialogs(); };
  w.tick = async () => { Array.from(timers.values()).forEach((fn) => fn()); await settle(); };
  w.refresh = async () => { w.PC.peers.refresh(); await settle(); };
  w.cards = () => doc.querySelectorAll('li.peers-device');
  w.card = (id) => w.cards().filter((c) => c.dataset.deviceId === id)[0] || null;
  w.state = (id) => { const c = w.card(id); const b = c ? c.querySelectorAll('span.peers-state')[0] : null; return b ? { key: b.dataset.state, label: b.textContent } : null; };
  w.allText = () => doc.documentElement.textContent;
  w.focusIs = () => doc.activeElement;
  return w;
}

function newCore(o) {
  return Object.assign({ list: listOf(), host: hostOf(), joiner: joinerOf(), code: '123456', entered: [], discover: { candidates: [], empty_text: EMPTY_TEXT } }, o || {});
}

/** 문서 어디든(글자·속성·data-) 이 값이 있는가 — I-P1. */
function anywhere(w, needle) {
  let hit = w.doc.documentElement.textContent.indexOf(needle) >= 0;
  const walk = (e) => e.children.forEach((c) => {
    Object.keys(c.attrs).forEach((k) => { if (String(c.attrs[k]).indexOf(needle) >= 0) hit = true; });
    Object.keys(c.dataset).forEach((k) => { if (String(c.dataset[k]).indexOf(needle) >= 0) hit = true; });
    if (typeof c.value === 'string' && c.value.indexOf(needle) >= 0) hit = true;
    walk(c);
  });
  walk(w.doc.documentElement);
  return hit;
}

/** 요소가 몇 개인가(태그) — 글자 주입이 요소를 만들지 않았는지. */
function countTag(w, tag) {
  let n = 0;
  const walk = (e) => e.children.forEach((c) => { if (c.localName === tag) n += 1; walk(c); });
  walk(w.doc.documentElement);
  return n;
}

async function main() {
  const W0 = makeWorld(newCore());
  await W0.PC.t.ready(); // 문구 표를 받은 세계의 T 가 기대값(getter — 읽을 때마다 지금 언어)
  const T = W0.PC.peersText.T;

  // =============== 1. 쓸 수 없음 (서비스 없음 — 안전 모드·시작 실패) ===============
  {
    const w = makeWorld(newCore({ listError: err('LOCAL_REFUSED', '내 기기 기능을 쓸 수 없습니다 — 안전 모드이거나 시작하지 못했습니다') }));
    check('(전제) 정적 index.html 에 내 기기 패널이 있고 비어 있다(탭 단추는 머리말 — 정적 검사가 본다)', w.$('panel-devices') !== null && w.$('panel-devices').children.length === 0);
    await w.show();
    check('서비스 없음 → 안내 한 줄(본체 이유 그대로) · 카드 숨김', !w.$('peers-unavailable').hidden && w.text('peers-unavailable').indexOf('안전 모드이거나') >= 0 && w.$('peers-self-card').hidden && w.$('peers-devices-card').hidden, w.text('peers-unavailable'));
    check('서비스 없음 → pairing.status 를 보내지 않는다', w.count('pairing.status') === 0, w.calls.map((c) => c.cmd));
    check('대시보드는 peers.events·peers.set_fast_poll 을 보내지 않는다(알림 대기열 = T7b · 주기 = 본체)', w.count('peers.events') === 0 && w.count('peers.set_fast_poll') === 0);
  }

  // =============== 2. 새 홈 ===============
  {
    const w = makeWorld(newCore({ list: listOf({ self: { device_id: null, fingerprint: null, name: null, key_state: 'not_created' } }) }));
    await w.show();
    check('새 홈: 열쇠 없음 안내 · 기기 없음 · 연결 받기 꺼짐 줄', w.text('peers-key-none') === T.KEY_NOT_CREATED && w.$('peers-devices-empty') !== null && w.text('peers-listen-line') === T.LISTEN_CLOSED);
    check('새 홈: "같은 공유기에서도 연결 받기" 기본 꺼짐 · "Tailscale 주소로 받기" 기본 꺼짐', w.$('peers-lan').checked === false && w.$('peers-tailscale').checked === false);
    // R13 T-F 12: "Off by default. While it is off, …" → 설정 탭과 같은 흐린 "기본값: 끔"/"Default: off" 한 줄 + 설명 한 줄(기본값 문장이 설명에 섞이지 않는다)
    check('같은 공유기 연결 받기: 흐린 "기본값: 끔" 줄(설정 형식) + 설명에 "기본은 꺼짐" 문장 없음', w.text('peers-lan-default') === '기본값: 끔' && w.$('peers-lan-default').classList.contains('default') && w.$('peers-lan-default').classList.contains('status')
      && T.LAN_HINT.indexOf('기본') < 0 && T.LAN_DEFAULT === '기본값: 끔', [w.text('peers-lan-default'), T.LAN_HINT]);
    check('새 홈: [새 기기 추가]·[연결할 기기 찾기] 켜짐', !w.$('peers-host-start').disabled && !w.$('peers-join-open').disabled);
    check('방화벽 안내: 고치는 길(Windows 보안 → 방화벽 및 네트워크 보호) + [다시 시도] 로는 못 고친다', w.text('peers-firewall').indexOf("'방화벽에서 앱 허용'") >= 0 && w.text('peers-firewall').indexOf(T.FIREWALL_RETRY_NOTE) >= 0);
  }

  // =============== 3. 기기 카드 4상태 + 깨우기 · 시계 · 글자 주입 ===============
  {
    const evil = '‮gnp.exe<img src=x onerror=alert(1)>​<b>굵게</b>';
    const devices = [
      device({ device_id: ID('1'), name: '연결된 PC', status: 'connected', is_hq: true, perm_peer_to_me: 'control' }),
      device({ device_id: ID('2'), name: '꺼진 PC', status: 'no_response', failures: 3 }),
      device({ device_id: ID('3'), name: '로그인 대기 PC', status: 'no_response', wake: { route: 'direct', elapsed_ms: 91000, outcome: 'powered_no_session' } }),
      device({ device_id: ID('4'), name: '끊은 PC', status: 'revoked', trust_state: 'revoked', perm_peer_to_me: 'none', perm_me_to_peer: 'none', revoked_at_ms: 1800000500000, address: null }),
      device({ device_id: ID('5'), name: '확인 중 PC', status: 'confirming', trust_state: 'pending' }),
      device({ device_id: ID('6'), name: evil, status: 'unknown', transport: 'manual_address', address: '100.64.1.2:46410', perm_peer_to_me: 'relay' }),
      device({ device_id: ID('7'), name: '시계 PC', status: 'connected', last_error: 'CLOCK_SKEW', skew_min: -12 }),
      device({ device_id: ID('8'), name: '깨우는 중 PC', status: 'no_response', wake: { route: 'relay', elapsed_ms: 12000, outcome: null } }),
      device({ device_id: ID('9'), name: '못 켠 PC', status: 'no_response', wake: { route: 'direct', elapsed_ms: 90000, outcome: 'no_signal' } }),
      device({ device_id: ID('0'), name: '모름 PC', status: 'no_response', wake: { route: 'direct', elapsed_ms: 90000, outcome: 'unknown' } }),
    ];
    const core = newCore({ list: listOf({ devices: devices, listen: { open: true } }) });
    const w = makeWorld(core);
    await w.show();
    check('카드 10개', w.cards().length === 10, w.cards().length);
    const s = (c) => w.state(ID(c));
    check('F-05.15 연결됨', s('1').key === 'connected' && s('1').label === '연결됨');
    check('F-05.15 응답 없음(꺼짐이라 단정하지 않음 안내)', s('2').key === 'no_response' && s('2').label === '응답 없음' && w.card(ID('2')).textContent.indexOf(T.NO_RESPONSE_HINT) >= 0);
    check('F-05.15 켜짐 · 로그인 대기 + F-05.16 문구(깨우기 판정 powered_no_session)', s('3').label === '켜짐 · 로그인 대기' && w.card(ID('3')).textContent.indexOf(T.LOGIN_WAIT_TEXT) >= 0);
    check('F-05.15 연결 해제됨 · 끊은 날 · 동작 단추 없음', s('4').label === '연결 해제됨' && w.card(ID('4')).textContent.indexOf('끊은 날') >= 0 && w.card(ID('4')).querySelectorAll('button').length === 0);
    check('pending → 연결 확인 중(+1분 안내)', s('5').label === '연결 확인 중' && w.card(ID('5')).textContent.indexOf(T.CONFIRMING_HINT) >= 0);
    check('unknown → 확인 전', s('6').label === '확인 전');
    check('HQ 이름표: 메인 배지 + [메인 표시 지우기]', w.card(ID('1')).querySelectorAll('span.hq').length === 1 && w.$('peers-hq-clear-' + ID('1')) !== null);
    check('CLOCK_SKEW → "두 PC 의 시계가 12분 다릅니다 — Windows 시간 동기화를 확인하세요"', w.card(ID('7')).textContent.indexOf('두 PC 의 시계가 12분 다릅니다 — Windows 시간 동기화를 확인하세요') >= 0);
    check('깨우기 진행 중 → 대행 경로 · 지난 초', w.card(ID('8')).textContent.indexOf('깨우는 중') >= 0 && w.card(ID('8')).textContent.indexOf('12초 지남') >= 0);
    check('A8: powered_no_session → "켜졌지만 로그인 대기 — 로그인하면 pcdeck 이 연결됩니다"(성공 아님)', w.card(ID('3')).textContent.indexOf('켜졌지만 로그인 대기 — 로그인하면 pcdeck 이 연결됩니다') >= 0 && w.card(ID('3')).querySelectorAll('p.ok').length === 0);
    check('A8: no_signal → "90초 안에 켜짐을 확인하지 못했습니다"', w.card(ID('9')).textContent.indexOf('90초 안에 켜짐을 확인하지 못했습니다') >= 0);
    check('AC-45: unknown → "알 수 없음"', w.card(ID('0')).textContent.indexOf('알 수 없음') >= 0);
    check('F-05.9 제약 고지가 [깨우기] 옆에(연결 안 된 카드)', w.card(ID('2')).textContent.indexOf(T.WAKE_LIMITS) >= 0 && w.card(ID('1')).textContent.indexOf(T.WAKE_LIMITS) < 0);
    check('직접 입력 주소 기기: 전송·주소 표시', w.card(ID('6')).textContent.indexOf('직접 입력한 주소 100.64.1.2:46410') >= 0);
    // §21 글자 주입: 상대 이름은 글자로만 — 요소 0, 글자는 그대로(정규화는 코어 몫)
    check('§21 글자 주입: 이름의 <img>·<b> 가 요소가 되지 않는다', countTag(w, 'img') === 0 && countTag(w, 'b') === 0);
    const nameEl = w.card(ID('6')).querySelectorAll('strong.peers-name')[0];
    check('§21 이름은 글자 노드 하나로(textContent) — 원문 그대로', nameEl && nameEl.childNodes.length === 1 && nameEl.childNodes[0].nodeType === 3 && nameEl.textContent === evil);
    // 권한 낮추기(N-12 순위 표)
    const X = w.PC.peersText;
    check('N-12: 순위 표 — control 보다 낮은 = view·relay, view 보다 낮은 = 없음(문자열 비교였다면 거꾸로)', JSON.stringify(X.lowerThan('control')) === '["view","relay"]' && X.lowerThan('view').length === 0 && JSON.stringify(X.lowerThan('relay')) === '["view"]' && ('control' < 'view'));
    const sel = w.$('peers-lower-' + ID('1'));
    check('권한 낮추기: 제어까지 기기에 낮은 두 칸만(보기만·깨우기 대행까지) — 올리는 칸 없음', sel && sel.children.length === 2 && sel.children.map((o) => o.value).join(',') === 'view,relay');
    check('보기만 기기는 낮출 칸이 없고 안내만', w.$('peers-lower-' + ID('2')) === null && w.card(ID('2')).textContent.indexOf(T.PERM_LOWEST) >= 0);
    sel.value = 'view';
    sel.dispatchEvent({ type: 'change', target: sel });
    await w.click('peers-lower-go-' + ID('1'));
    check('[낮추기] → peers.set_permission(view)', JSON.stringify(w.last('peers.set_permission').args) === JSON.stringify({ device_id: ID('1'), perm: 'view' }), w.last('peers.set_permission'));
    // 깨우기 · 켜짐 확인 · 상태 다시 확인
    await w.click('peers-wake-' + ID('2'));
    check('[깨우기] → peers.wake(device_id)', w.last('peers.wake') && w.last('peers.wake').args.device_id === ID('2'));
    core.wakeError = err('LOCAL_REFUSED', '깨울 수 있는 PC 가 같은 네트워크에 없습니다');
    await w.click('peers-wake-' + ID('2'));
    check('AC-26: 경로 없음 → 본체 문구 그대로, 성공 표시 없음', w.card(ID('2')).textContent.indexOf('깨울 수 있는 PC 가 같은 네트워크에 없습니다') >= 0 && w.card(ID('2')).textContent.indexOf('연결됨') < 0);
    core.powered = 'yes';
    await w.click('peers-probe-' + ID('2'));
    check('[켜져 있는지 확인] yes → 카드가 "켜짐 · 로그인 대기"', s('2').label === '켜짐 · 로그인 대기' && w.card(ID('2')).textContent.indexOf(T.PROBE_YES) >= 0);
    await w.click('peers-refresh-' + ID('2'));
    check('[상태 다시 확인] → peers.refresh 결과 한 줄', w.last('peers.refresh').args.device_id === ID('2') && w.card(ID('2')).textContent.indexOf(T.REFRESH_OFFLINE) >= 0);
    check('확인 중(pending) 기기에는 [메인으로 표시]·[깨우기] 가 없다', w.$('peers-hq-set-' + ID('5')) === null && w.$('peers-wake-' + ID('5')) === null);
    // 5초 갱신이 초점을 빼앗지 않는다
    w.$('peers-refresh-' + ID('7')).focus();
    await w.refresh();
    check('다시 그려도 초점이 같은 단추에 남는다', w.focusIs() && w.focusIs().id === 'peers-refresh-' + ID('7'));
    // R-045 G10(26): 목록이 같으면 카드를 다시 짓지 않고, 권한 낮추기 칸에 있는 동안은 바뀌어도 다시 짓지 않는다(펼친 목록이 닫히지 않게)
    {
      const sel0 = w.$('peers-lower-' + ID('1'));
      await w.refresh();
      check('(R-045 26) 목록이 같으면 기기 카드를 다시 짓지 않는다', sel0 !== null && w.$('peers-lower-' + ID('1')) === sel0);
      sel0.focus();
      core.list = JSON.parse(JSON.stringify(core.list));
      core.list.devices.filter((d) => d.device_id === ID('7'))[0].name = '시계 PC 2';
      await w.refresh();
      check('(R-045 26) 권한 낮추기 칸에 있는 동안은 목록이 바뀌어도 다시 짓지 않는다', w.$('peers-lower-' + ID('1')) === sel0 && w.card(ID('7')).textContent.indexOf('시계 PC 2') < 0);
      w.doc.activeElement = w.doc.body;
      await w.refresh();
      check('(R-045 26) 칸을 떠난 뒤 갱신에서 바뀐 목록이 보인다', w.card(ID('7')).textContent.indexOf('시계 PC 2') >= 0);
      core.list.devices.filter((d) => d.device_id === ID('7'))[0].name = '시계 PC'; // 아래 시험이 쓰는 이름으로 되돌린다
      await w.refresh();
    }
    // 메인(F-05.11·17)
    await w.click('peers-hq-set-' + ID('7'));
    check('[메인으로 표시] → 확인 대화상자 1개(F-05.17 문구) · 처음 초점 = [취소]', w.dialogs().length === 1 && w.dlgText().indexOf(T.HQ_TEXT) >= 0 && w.focusIs().textContent === '취소');
    await w.clickBtn('취소');
    check('[취소] → 대화상자 DOM 0 · 명령 없음', w.dialogs().length === 0 && w.count('peers.set_hq') === 0);
    await w.click('peers-hq-set-' + ID('7'));
    await w.clickBtn('메인으로 표시');
    check('[메인으로 표시] 확인 → peers.set_hq(device_id) · 대화상자 DOM 0', w.last('peers.set_hq').args.device_id === ID('7') && w.dialogs().length === 0);
    await w.click('peers-hq-clear-' + ID('1'));
    check('[메인 표시 지우기] → peers.set_hq(null)', w.last('peers.set_hq').args.device_id === null);
    // 연결 끊기
    await w.click('peers-revoke-' + ID('7'));
    check('[연결 끊기] → 확인 대화상자(이름은 글자로) · 처음 초점 = [취소]', w.dialogs().length === 1 && w.dlgText().indexOf("'시계 PC' 와의 연결을 끊을까요?") >= 0 && w.focusIs().textContent === '취소');
    await w.clickBtn('취소');
    check('[취소] → peers.revoke 0 · DOM 0', w.count('peers.revoke') === 0 && w.dialogs().length === 0);
    await w.click('peers-revoke-' + ID('6'));
    check('[연결 끊기] 제목의 상대 이름도 요소가 되지 않는다', countTag(w, 'img') === 0 && w.dialogs()[0].querySelectorAll('h2')[0].textContent.indexOf(evil) >= 0);
    await w.clickBtn('연결 끊기');
    check('확인 → peers.revoke(device_id) · DOM 0', w.last('peers.revoke').args.device_id === ID('6') && w.dialogs().length === 0);
  }

  // =============== 4. 열쇠를 읽을 수 없음 · 연결 받기 · 같은 공유기 ===============
  {
    const core = newCore({ list: listOf({ self: { key_state: 'unreadable', replace_offered: true }, listen: { error: 'ports_taken' } }) });
    const w = makeWorld(core);
    await w.show();
    check('§3.1 "기기 열쇠를 읽을 수 없습니다 — …다시 연결해야 합니다" + [새 열쇠 만들기]', w.text('peers-key-unreadable') === T.KEY_UNREADABLE && w.$('peers-key-replace') !== null);
    check('열쇠를 읽을 수 없으면 [새 기기 추가]·[연결할 기기 찾기] 꺼짐', w.$('peers-host-start').disabled && w.$('peers-join-open').disabled);
    await w.click('peers-key-replace');
    check('[새 열쇠 만들기] → "모든 연결 기기를 다시 연결해야 합니다 — 계속할까요?" · 초점 [취소]', w.dlgText().indexOf('모든 연결 기기를 다시 연결해야 합니다 — 계속할까요?') >= 0 && w.focusIs().textContent === '취소');
    await w.clickBtn('새 열쇠 만들기');
    check('확인 → peers.replace_key(confirm:true) · 결과 줄 · DOM 0', JSON.stringify(w.last('peers.replace_key').args) === '{"confirm":true}' && w.text('peers-self-status').indexOf('2대') >= 0 && w.dialogs().length === 0);
    check('포트 실패 → 안내 + [다시 시도]', w.text('peers-listen-line') === T.LISTEN_PORT_FAILED && !w.$('peers-listen-retry').hidden);
    await w.click('peers-listen-retry');
    check('[다시 시도] → peers.retry_listen', w.count('peers.retry_listen') === 1);
    core.list = listOf({ listen: { error: 'no_address' } });
    await w.refresh();
    check('주소 없음 → Tailscale·같은 공유기 안내 · [다시 시도] 없음', w.text('peers-listen-line') === T.LISTEN_NO_ADDRESS && w.$('peers-listen-retry').hidden);
    const lan = w.$('peers-lan');
    lan.checked = true;
    lan.dispatchEvent({ type: 'change', target: lan });
    await settle();
    check('켜려고 하면 먼저 안내(방화벽 [허용] 1회 · 집 네트워크 \'개인\') · 아직 꺼짐 · 명령 0',
      w.dialogs().length === 1 && w.dlgText().indexOf('[허용]') >= 0 && w.dlgText().indexOf(T.LAN_ON_PRIVATE) >= 0 && lan.checked === false && w.count('peers.set_lan_listen') === 0);
    check('§4.6 원문: "집 네트워크를 \'개인\' 으로 바꾸면 카페 같은 공용 망에서는 열리지 않습니다"', T.LAN_ON_PRIVATE === "집 네트워크를 '개인' 으로 바꾸면 카페 같은 공용 망에서는 열리지 않습니다");
    await w.clickBtn('취소');
    check('[취소] → 꺼진 그대로 · DOM 0', lan.checked === false && w.count('peers.set_lan_listen') === 0 && w.dialogs().length === 0);
    lan.checked = true;
    lan.dispatchEvent({ type: 'change', target: lan });
    await settle();
    core.list = listOf({ listen: { open: true, lan_enabled: true } });
    await w.clickBtn('켜기');
    check('[켜기] → peers.set_lan_listen(true) → 본체 값으로 체크됨', JSON.stringify(w.last('peers.set_lan_listen').args) === '{"enabled":true}' && lan.checked === true);
    core.list = listOf({ listen: { open: false, lan_enabled: false } });
    lan.checked = false;
    lan.dispatchEvent({ type: 'change', target: lan });
    await settle();
    check('끄기 → 안내 없이 peers.set_lan_listen(false)', JSON.stringify(w.last('peers.set_lan_listen').args) === '{"enabled":false}' && w.dialogs().length === 0);
  }

  // =============== 5. 호스트: 코드 · 틀린 코드 · 숨기기 · 승인 창 · 결과 ===============
  {
    const core = newCore({ list: listOf({ listen: { open: true } }), code: '123456' });
    const w = makeWorld(core);
    await w.show();
    w.$('peers-tailscale').checked = true;
    await w.click('peers-host-start');
    check('[새 기기 추가] → pairing.start_host(tailscale:true)', JSON.stringify(w.last('pairing.start_host').args) === '{"tailscale":true}');
    check('코드 대화상자 1개: 코드 "123 456" · "이 PC: K7QD" · 남은 초 · Tailscale 표시',
      w.dialogs().length === 1 && w.text('peers-code') === '123 456' && w.text('peers-host-tag') === '이 PC: K7QD' && w.text('peers-host-left') === '120초 남음' && w.dlgText().indexOf(T.HOST_TAILSCALE_ON) >= 0);
    check('대화상자는 body 에 붙는다(탭 패널 안이 아님) · 처음 초점은 [숨기기]', w.dialogs()[0].parentNode === w.doc.body && w.focusIs().textContent === T.HOST_HIDE);
    check('[새 코드 만들기] 는 잠금이 아닐 때도 있다(§6.2 P0a)', w.btn(T.HOST_NEW_CODE) !== null);
    check('I-P1: 코드는 문서 전체에서 한 곳(#peers-code)뿐 — 속성·data- 에도 없다', w.allText().split('123 456').length === 2 && !anywhere(w, '123456'));
    check('진행 중에는 1초 주기가 돈다', w.timers.size === 1);
    core.host = hostOf({ phase: 'waiting', tag: 'K7QD', tailscale: true, expires_in_ms: 95000 });
    await w.tick();
    check('남은 시간은 본체 값(95초)', w.text('peers-host-left') === '95초 남음');
    core.host = hostOf({ phase: 'connected', tag: 'K7QD', tailscale: true, expires_in_ms: 90000, source: '192.168.0.9' });
    await w.tick();
    check('다른 PC 가 연결 → "다른 PC(192.168.0.9)" · 코드는 계속 보임(아직 입력 전)', w.dlgText().indexOf('다른 PC(192.168.0.9)가 연결했습니다') >= 0 && w.text('peers-code') === '123 456');
    // 틀린 코드 → 호스트가 새 코드
    core.code = '654321';
    core.host = hostOf({ phase: 'waiting', tag: 'K7QD', tailscale: true, expires_in_ms: 120000, wrong_count: 1 });
    await w.tick();
    await settle();
    check('틀린 횟수 +1 → 경고 "누군가 잘못된 코드를 입력했습니다 — 다른 PC(192.168.0.9)"(N-06 — 이름 아님) · 1/5', w.text('peers-host-warning') === T.HOST_WRONG('192.168.0.9') && w.text('peers-host-wrong') === '틀린 횟수 1 / 5', w.text('peers-host-warning'));
    check('새 코드를 다시 읽는다(current_code) · 옛 코드는 DOM 에 없다', w.count('pairing.current_code') >= 1 && w.text('peers-code') === '654 321' && w.allText().indexOf('123 456') < 0);
    // 숨기기(Esc) → 다시 보기
    const dlg = w.dialogs()[0];
    dlg.dispatchEvent({ type: 'cancel', preventDefault() {} });
    await settle();
    check('Esc(숨기기) → 대화상자 DOM 0 · 코드가 문서에 없다 · 카드에 대기 줄 + [코드 다시 보기]', w.dialogs().length === 0 && w.allText().indexOf('654 321') < 0 && w.text('peers-host-line').indexOf('K7QD') >= 0 && w.$('peers-host-show') !== null);
    // R-045 G10(26): 1초 폴링이 줄을 다시 그려도 [코드 다시 보기] 단추·줄 요소는 그대로(누르는 중 바뀌면 클릭이 사라진다)
    const showBtn0 = w.$('peers-host-show');
    const line0 = w.$('peers-host-line');
    await w.tick();
    check('(R-045 26) 1초 폴링 뒤에도 [코드 다시 보기] 단추·대기 줄 요소가 같은 것', w.$('peers-host-show') === showBtn0 && w.$('peers-host-line') === line0 && w.text('peers-host-line').indexOf('K7QD') >= 0);
    check('숨긴 동안 폴링이 대화상자를 다시 열지 않는다', w.dialogs().length === 0);
    const before = w.count('pairing.current_code');
    await w.click('peers-host-show');
    check('[코드 다시 보기] → current_code 로 다시 읽어 연다', w.count('pairing.current_code') === before + 1 && w.text('peers-code') === '654 321');
    // 탭을 떠남 → 대화상자만 닫힘, 돌아오면 다시 열림
    w.hide();
    await w.tick();
    check('탭을 떠나면 대화상자 DOM 0 · 코드 DOM 0 · 대기는 그대로(취소 명령 0)', w.dialogs().length === 0 && w.allText().indexOf('654 321') < 0 && w.count('pairing.cancel') === 0);
    await w.show();
    await w.tick();
    check('탭에 돌아오면 다시 열고 코드를 다시 읽는다', w.dialogs().length === 1 && w.text('peers-code') === '654 321');
    // 승인 창
    core.host = hostOf({ phase: 'approval', tag: 'K7QD', tailscale: true, expires_in_ms: 30000, wrong_count: 1, source: '192.168.0.9',
      approval: approvalOf({ peer_name: '서재 PC‮', shared_address_warning: true, revoked_before_ms: 1800000000000 }) });
    await w.tick();
    check('승인 창: 코드가 문서에서 빠진다(I-P1)', w.$('peers-code') === null && w.allText().indexOf('654 321') < 0);
    check('승인 창: 세션 확인 값 크게("K7QD 2MXA") · 이 PC 지문·상대 지문 작게', w.text('peers-approve-confirm') === 'K7QD 2MXA' && w.text('peers-approve-myfp') === 'aaaa aaaa' && w.text('peers-approve-peerfp') === 'cccc cccc');
    check('§6.5 두 화면 대조 문구(원문)', w.text('peers-approve-compare') === T.APPROVE_COMPARE && T.APPROVE_COMPARE.indexOf("상대 PC 가 '연결하지 못했습니다' 화면이라면 [거절] 하세요.") > 0);
    check('F-05.6 CGNAT 경고 · "<날짜>에 연결을 끊었던 기기"', w.text('peers-approve-cgnat') === T.CGNAT_WARNING && w.text('peers-approve-revoked').indexOf('에 연결을 끊었던 기기입니다') > 0);
    const radios = w.dialogs()[0].querySelectorAll('input').filter((i) => i.type === 'radio');
    check('권한 3칸(보기만 / 깨우기 대행까지 / 제어까지) · 기본 보기만', radios.length === 3 && radios.map((r) => r.value).join(',') === 'view,relay,control' && radios[0].checked && !radios[1].checked && !radios[2].checked);
    const labels = w.dialogs()[0].querySelectorAll('label').map((l) => l.textContent).join('|');
    check('권한 이름 = 보기만 | 깨우기 대행까지 | 제어까지', labels === '보기만|깨우기 대행까지|제어까지', labels);
    check('I-P7: [연결] 에 기본 초점 없음 — 초점은 권한 고르기(보기만)', w.focusIs() === radios[0] && w.focusIs() !== w.btn('연결'));
    check('[거절] 이 [연결] 보다 앞', w.dialogs()[0].querySelectorAll('button').map((b) => b.textContent).join(',') === '거절,연결');
    check('상대 이름은 글자로만', w.text('peers-approve-name') === '서재 PC‮' && countTag(w, 'img') === 0);
    core.host = Object.assign({}, core.host, { approval: approvalOf({ remaining_ms: 41000, shared_address_warning: true, revoked_before_ms: 1800000000000 }) });
    radios[2].checked = true;
    radios[0].checked = false;
    await w.tick();
    check('남은 시간만 바뀌고 고른 권한은 그대로(다시 그리지 않음)', w.text('peers-approve-left') === '41초 안에 정하세요' && radios[2].checked && w.dialogs()[0].querySelectorAll('input')[2] === radios[2]);
    await w.clickBtn('연결');
    check('[연결] → pairing.approve(control, host) · "상대 PC 의 [연결] 을 기다리는 중" · [연결] 꺼짐',
      JSON.stringify(w.last('pairing.approve').args) === '{"perm":"control","role":"host"}' && w.text('peers-approve-sent') === T.APPROVE_SENT && w.btn('연결').disabled);
    core.host = hostOf({ phase: 'committing', tag: 'K7QD', expires_in_ms: 20000, wrong_count: 1 });
    await w.tick();
    check('저장 단계', w.dlgText().indexOf(T.HOST_COMMITTING) >= 0);
    core.host = hostOf({ last: { result: 'approved', device_id: ID('c') } });
    const lists = w.count('peers.list');
    await w.tick();
    check('끝(approved) → 대화상자 DOM 0 · "연결했습니다." · 목록 다시 읽음 · 1초 주기 멈춤', w.dialogs().length === 0 && w.text('peers-pair-status') === T.HOST_DONE && w.count('peers.list') > lists && w.timers.size === 0);
    check('I-P1: 끝난 뒤 문서(글자·속성)에 코드가 없다', !anywhere(w, '654') && !anywhere(w, '123 456') && !anywhere(w, '123456'));
    // 대화상자 도우미: [연결] 에 초점을 달라고 해도 주지 않는다(§6.5)
    const probe = w.PC.peersDialog.open({ title: 't', body: [], buttons: [{ key: 'reject', label: '거절' }, { key: 'connect', label: '연결' }], focus: 'connect' });
    check('§6.5: 대화상자 도우미는 [연결] 에 처음 초점을 주지 않는다(요청해도)', w.focusIs() !== probe.button('connect') && w.focusIs() === probe.button('reject'));
    probe.close();
    check('그 대화상자도 닫으면 DOM 0', w.dialogs().length === 0);
  }

  // =============== 6. 호스트: 승인 단계 실패(C-2) · 잠금 · 새 코드 · 만료 · 시작 실패 ===============
  {
    const core = newCore({ list: listOf({ listen: { open: true } }), code: '111222' });
    const w = makeWorld(core);
    await w.show();
    await w.click('peers-host-start');
    core.host = hostOf({ phase: 'approval', tag: 'K7QD', expires_in_ms: 60000, wrong_count: 0, source: '192.168.0.7', approval: approvalOf() });
    await w.tick();
    await w.clickBtn('거절');
    check('[거절] → pairing.reject(host)', JSON.stringify(w.last('pairing.reject').args) === '{"role":"host"}');
    core.code = '333444';
    core.host = hostOf({ phase: 'waiting', tag: 'K7QD', expires_in_ms: 120000, wrong_count: 1 });
    await w.tick();
    await settle();
    check('C-2: 승인 단계에서 끝나 +1 → "코드는 맞았지만 연결이 승인되지 않았습니다" · 새 코드', w.text('peers-host-warning') === T.HOST_NOT_APPROVED('192.168.0.7') && w.text('peers-code') === '333 444', w.text('peers-host-warning'));
    core.host = hostOf({ phase: 'locked', tag: 'K7QD', wrong_count: 5, locked_remaining_ms: 125000 });
    await w.tick();
    check('잠금 → 코드 DOM 0 · "2분 5초 뒤에 풀리거나 [새 코드 만들기]" · [새 코드 만들기] 에 초점', w.$('peers-code') === null && w.text('peers-host-locked') === T.HOST_LOCKED('2분 5초') && w.focusIs().textContent === T.HOST_NEW_CODE);
    core.nextCode = '555666';
    await w.clickBtn(T.HOST_NEW_CODE);
    check('잠금 중 [새 코드 만들기] → new_code → 새 코드 표시(탈출구 1)', w.count('pairing.new_code') === 1 && w.text('peers-code') === '555 666');
    core.host = hostOf({ last: { result: 'expired', device_id: null } });
    await w.tick();
    check('120초 만료 → 대화상자 DOM 0 · 다시 누르라는 안내', w.dialogs().length === 0 && w.text('peers-pair-status') === T.HOST_EXPIRED);
    core.startError = err('LOCAL_REFUSED', "연결을 받을 주소가 없습니다 — '같은 공유기에서도 연결 받기' 를 켜거나 Tailscale 을 켠 뒤 다시 누르세요");
    await w.click('peers-host-start');
    check('시작 실패 → 본체 이유 그대로 · 대화상자 없음', w.dialogs().length === 0 && w.text('peers-pair-status').indexOf('연결을 받을 주소가 없습니다') === 0);
    core.startError = null;
    await w.click('peers-host-start');
    await w.clickBtn(T.HOST_CANCEL);
    check('[대기 끝내기] → pairing.cancel(host) · DOM 0', JSON.stringify(w.last('pairing.cancel').args) === '{"role":"host"}' && w.dialogs().length === 0 && w.text('peers-pair-status') === T.HOST_CANCELLED);
  }

  // =============== 7. 조이너: 발견 · N-07 · 빈 목록 · 직접 입력 · 코드 · 승인 · 실패 ===============
  {
    const core = newCore({
      list: listOf(),
      discover: { candidates: [
        { address: '192.168.0.9:46410', tag: 'K7QD', selectable: true, warning: null },
        { address: '192.168.0.20:46410', tag: 'ZZ22', selectable: false, warning: DUP_TEXT },
        { address: '192.168.0.21:46410', tag: 'ZZ22', selectable: false, warning: DUP_TEXT },
      ], empty_text: EMPTY_TEXT },
    });
    const w = makeWorld(core);
    await w.show();
    await w.click('peers-join-open');
    check('[연결할 기기 찾기] → 대화상자 + pairing.discover', w.dialogs().length === 1 && w.count('pairing.discover') === 1);
    const items = w.dialogs()[0].querySelectorAll('li');
    check('목록 = "대기 중인 PC · 꼬리표" 3줄', items.length === 3 && items[0].textContent.indexOf('대기 중인 PC · K7QD') === 0);
    check('N-07: 같은 꼬리표 두 주소 → 그 항목에 단추가 없다 · 코어 경고 그대로', items[1].querySelectorAll('button').length === 0 && items[2].querySelectorAll('button').length === 0 && items[1].textContent.indexOf(DUP_TEXT) >= 0);
    items[1].click();
    items[1].querySelectorAll('p').forEach((p) => p.click());
    await settle();
    check('N-07: 막힌 항목을 눌러도 pairing.join 0', w.count('pairing.join') === 0);
    check('N-07: 화면 함수도 고를 수 없는 항목을 막는다(join 직전 검사가 코드에 있다)', read('peers-join.js').indexOf("if (!c || c.selectable !== true) return;") >= 0);
    // 직접 입력 CGNAT
    const input = w.$('peers-manual');
    input.value = '100.100.1.2:46410';
    input.dispatchEvent({ type: 'input', target: input });
    check('F-05.6: 100.64/10 → 경고 + 확인 전에는 [이 주소로 연결] 꺼짐', w.text('peers-manual-cgnat') === T.CGNAT_WARNING && w.$('peers-manual-go').disabled === true);
    const ok = w.$('peers-manual-cgnat-ok');
    ok.checked = true;
    ok.dispatchEvent({ type: 'change', target: ok });
    check('확인 체크 → [이 주소로 연결] 켜짐', w.$('peers-manual-go').disabled === false);
    input.value = '192.168.0.9';
    input.dispatchEvent({ type: 'input', target: input });
    check('사설 주소는 경고 없음', w.$('peers-manual-cgnat') === null && w.$('peers-manual-go').disabled === false);
    check('isSharedAddress 경계: 100.63.x 아님 · 100.64.x 맞음 · 100.127.x 맞음 · 100.128.x 아님 · 이름 아님',
      !w.PC.peersText.isSharedAddress('100.63.0.1') && w.PC.peersText.isSharedAddress('100.64.0.1') && w.PC.peersText.isSharedAddress('100.127.255.255:1') && !w.PC.peersText.isSharedAddress('100.128.0.1') && !w.PC.peersText.isSharedAddress('test-pc'));
    // 목록에서 고르기
    await w.click(items[0].querySelectorAll('button')[0].id || '__none');
    items[0].querySelectorAll('button')[0].click();
    await settle();
    check('고를 수 있는 항목 → pairing.join(address)', JSON.stringify(w.last('pairing.join').args) === '{"address":"192.168.0.9:46410"}');
    check('연결하는 중', w.text('peers-join-phase') === T.JOIN_CONNECTING);
    core.joiner = joinerOf({ phase: 'need_code', peer: '192.168.0.9:46410', shared_address_warning: true });
    await w.tick();
    check('need_code → 코드 칸에 초점 · CGNAT 경고(본체가 해석한 주소)', w.focusIs() === w.$('peers-code-input') && w.text('peers-join-cgnat') === T.CGNAT_WARNING);
    w.$('peers-code-input').value = '12a456';
    await w.clickBtn('확인');
    check('형식이 틀리면 보내지 않는다(6자리 숫자)', w.count('pairing.enter_code') === 0 && w.text('peers-join-error') === T.JOIN_CODE_FORMAT);
    core.enterError = err('LOCAL_REFUSED', JOINER_FAIL);
    w.$('peers-code-input').value = '777888';
    await w.clickBtn('확인');
    check('C-1: 최근 실패한 코드 → 본체 거절 문구 그대로 · 입력 칸은 비워짐', w.text('peers-join-error') === JOINER_FAIL && w.$('peers-code-input').value === '');
    core.enterError = null;
    w.$('peers-code-input').value = ' 012 345 ';
    await w.clickBtn('확인');
    check('코드 → pairing.enter_code("012345") · 보낸 뒤 입력 칸 비움(I-P1)', JSON.stringify(w.last('pairing.enter_code').args) === '{"code":"012345"}' && w.$('peers-code-input').value === '');
    core.joiner = joinerOf({ phase: 'checking', peer: '192.168.0.9:46410' });
    await w.tick();
    check('코드 확인 중', w.text('peers-join-phase') === T.JOIN_CHECKING);
    core.joiner = joinerOf({ phase: 'approval', peer: '192.168.0.9:46410', approval: approvalOf({ peer_name: '거실 PC', my_fingerprint: 'cccc cccc', peer_fingerprint: 'aaaa aaaa' }) });
    await w.tick();
    check('조이너 승인 창: 같은 세션 확인 값 · 지문은 반대 자리', w.text('peers-approve-confirm') === 'K7QD 2MXA' && w.text('peers-approve-myfp') === 'cccc cccc' && w.text('peers-approve-peerfp') === 'aaaa aaaa');
    check('조이너 승인 창도 [연결] 에 초점 없음', w.focusIs() !== w.btn('연결') && w.focusIs().type === 'radio');
    await w.clickBtn('연결');
    check('[연결] → pairing.approve(view, joiner)', JSON.stringify(w.last('pairing.approve').args) === '{"perm":"view","role":"joiner"}');
    core.joiner = joinerOf({ phase: 'waiting_peer', peer: '192.168.0.9:46410' });
    await w.tick();
    check('상대 [연결] 기다림', w.text('peers-join-phase') === T.JOIN_WAITING_PEER);
    core.joiner = joinerOf({ phase: 'done', peer: '192.168.0.9:46410', device_id: ID('a') });
    const lists = w.count('peers.list');
    await w.tick();
    check('done → "연결했습니다 — …" · 목록 다시 읽음 · 1초 주기 멈춤', w.text('peers-join-phase') === T.JOIN_DONE && w.count('peers.list') > lists && w.timers.size === 0);
    await w.clickBtn('닫기');
    check('[닫기] → DOM 0', w.dialogs().length === 0);
    // 실패 문구
    await w.click('peers-join-open');
    w.dialogs()[0].querySelectorAll('li')[0].querySelectorAll('button')[0].click();
    await settle();
    core.joiner = joinerOf({ phase: 'failed', peer: '192.168.0.9:46410', fail: 'code', fail_text: JOINER_FAIL });
    await w.tick();
    check('새 조이너 실패 문구 = 본체 fail_text 그대로("[새 코드 만들기] … 끼어들었을 수 있습니다")', w.text('peers-join-fail') === JOINER_FAIL && JOINER_FAIL.indexOf('코드를 다시 확인하세요') < 0);
    await w.clickBtn('다시 찾기');
    check('[다시 찾기] → 고르기 화면 + 발견 다시', w.$('peers-cands') !== null && w.count('pairing.discover') >= 3);
    // 빈 목록 · 취소
    core.discover = { candidates: [], empty_text: EMPTY_TEXT };
    await w.clickBtn('다시 찾기');
    check('빈 목록 → 본체 empty_text 그대로(방화벽·AP 격리 한 줄 포함)', w.text('peers-join-search') === EMPTY_TEXT);
    input.value = '';
    w.$('peers-manual').value = 'test-pc';
    w.$('peers-manual').dispatchEvent({ type: 'input', target: w.$('peers-manual') });
    await w.click('peers-manual-go');
    check('직접 입력(이름) → pairing.join(manual)', JSON.stringify(w.last('pairing.join').args) === '{"manual":"test-pc"}');
    core.joiner = joinerOf({ phase: 'need_code', peer: '192.168.0.9:46410' });
    await w.tick();
    await w.clickBtn('취소');
    check('코드 단계 [취소] → pairing.cancel(joiner) · DOM 0', JSON.stringify(w.last('pairing.cancel').args) === '{"role":"joiner"}' && w.dialogs().length === 0);
    // 본체 취소는 비동기 — 실행 스레드가 알아채기 전 status 는 아직 need_code 다. 닫은 대화상자가 되살아나면 안 된다
    await w.tick();
    check('취소 직후 status 가 아직 need_code 여도 대화상자가 되살아나지 않는다', w.dialogs().length === 0);
    w.PC.peersJoin.onStatus(joinerOf({ phase: 'failed', fail: 'cancelled', fail_text: '취소했습니다' }), false);
    await settle();
    w.PC.peersJoin.onStatus(joinerOf({ phase: 'need_code', peer: '192.168.0.9:46410' }), false);
    await settle();
    check('끝난 단계를 한 번 본 뒤에는 진행 중인 새 연결을 이어 받는다(다시 연 대시보드와 같은 길)', w.dialogs().length === 1 && w.$('peers-code-input') !== null);
    await w.clickBtn('취소');
    core.joiner = joinerOf({ phase: 'failed', fail: 'cancelled', fail_text: '취소했습니다' });
    await w.tick();
    // 탭을 떠나면 대화상자를 닫는다(조이너)
    await w.click('peers-join-open');
    w.hide();
    check('탭을 떠나면 조이너 대화상자 DOM 0', w.dialogs().length === 0);
  }

  // =============== 8. 오버레이 규칙(정적) ===============
  {
    const dlgSrc = read('peers-dialog.js').split('*/').slice(1).join('*/');
    check('대화상자는 닫을 때 removeChild · 숨김·inert·pointer-events 없음', dlgSrc.indexOf('removeChild(dlg)') >= 0 && dlgSrc.indexOf('style.display') < 0 && dlgSrc.indexOf('inert') < 0 && dlgSrc.indexOf('pointer-events') < 0);
    const mine = scriptList().filter((f) => /^peers/.test(f));
    check('대화상자를 만드는 곳은 peers-dialog.js 하나', mine.filter((f) => read(f).indexOf("h('dialog'") >= 0).length === 1, mine);
    check('peers*.js 6개', mine.length === 6, mine);
  }

  // =============== 8b. [R13 T-B3] 한·영 렌더 — 영어 화면에 키 꼴 글자 0 · 한글 0(시험 자료의 기기 이름 제외) · PC.t.missing() 0 · 언어를 바꿔도 본체 호출 0 ===============
  {
    const FIXTURE_NAMES = /거실 PC|내 노트북|서재 PC|시계 PC/;
    const scanEn = (label, w) => {
      const r = scan(w.doc, { englishMode: true, allowHangul: (txt) => FIXTURE_NAMES.test(txt) || txt === EMPTY_TEXT }); // EMPTY_TEXT = 코어가 준 글자(`empty_text` — 지금 한국어만, T-B4 가 두 언어로)
      check('[R13 T-B3] 영어: ' + label + ' — 키 꼴 글자 0', r.keyLike.length === 0, r.keyLike.slice(0, 3));
      check('[R13 T-B3] 영어: ' + label + ' — 한글 0(기기 이름 제외)', r.hangul.length === 0, r.hangul.slice(0, 3));
    };
    const devices = [
      device({ device_id: ID('b'), name: '거실 PC', status: 'connected', wake: null }),
      device({ device_id: ID('c'), name: '서재 PC', status: 'no_response', perm_peer_to_me: 'control', wake: { route: 'relay', outcome: null, elapsed_ms: 5000 } }),
      device({ device_id: ID('d'), name: '시계 PC', status: 'confirming', last_error: 'CLOCK_SKEW', skew_min: 7 }),
      device({ device_id: ID('e'), name: '시계 PC', status: 'revoked', revoked_at_ms: 1800000000000 }),
    ];
    const w = makeWorld(newCore({ list: listOf({ self: { name: '내 노트북', is_hq: true }, listen: { open: true }, devices: devices }) }));
    await w.show();
    const before = w.calls.filter((c) => c.cmd !== 'i18n.table').length;
    w.core.lang = 'en';
    await w.PC.t.load();
    await settle();
    scanEn('내 기기 탭(기기 카드 네 상태 · 이 PC · 연결 받기 · 방화벽 안내)', w);
    check('[R13 T-B3] 영어: 상태 이름 · 단추', w.card(ID('c')).textContent.indexOf('No response') >= 0 && w.card(ID('b')).textContent.indexOf('Connected') >= 0 && w.$('peers-host-start').textContent === 'Add a new device', w.card(ID('c')).textContent);
    check('[R13 T-B3] 영어: 언어를 바꿔도 본체 호출 0(표 받기 제외)', w.calls.filter((c) => c.cmd !== 'i18n.table').length === before, w.calls.slice(before).map((c) => c.cmd));
    // 열린 대화상자(호스트 코드 · 승인 · 조이너 · 끊기 확인)
    await w.click('peers-host-start');
    scanEn('호스트 코드 대화상자', w);
    w.PC.peers.closeDialogs();
    await w.click('peers-join-open');
    scanEn('연결할 기기 찾기 대화상자', w);
    w.PC.peers.closeDialogs();
    await w.click('peers-revoke-' + ID('b'));
    scanEn('연결 끊기 확인 대화상자', w);
    check('[R13 T-B3] 영어: 끊기 제목이 영어 문장 + 이름은 글자로', w.dialogs().length === 1 && w.dlgText().indexOf("Disconnect from '거실 PC'?") >= 0, w.dlgText());
    w.PC.peers.closeDialogs();
    await w.click('peers-self-hq-clear');
    check('[R13 T-B3] 영어: PC.t.missing() 0', w.PC.t.missing().length === 0, w.PC.t.missing());
    w.core.lang = 'ko';
    await w.PC.t.load();
    await settle();
    check('[R13 T-B3] 다시 한국어 → 카드·단추가 한국어로', w.card(ID('c')).textContent.indexOf('응답 없음') >= 0 && w.$('peers-host-start').textContent === '새 기기 추가');
  }

  // =============== 9. 가짜 응답 모양 = 본체 응답 모양 ===============
  {
    const rep = shapes.report();
    if (process.env.PCDECK_SHAPE_DUMP === '1') console.log('SHAPE-DUMP ' + JSON.stringify(rep));
    rep.forEach(([cmd, e]) => check('가짜 응답 모양 = 본체 응답(' + cmd + ', ' + e.calls + '회)', e.covered && e.bad.length === 0, e.covered ? e.bad.join(' | ') : '모양 파일에 없는 명령'));
    const all = ['peers.list', 'pairing.status', 'pairing.start_host', 'pairing.new_code', 'pairing.current_code', 'pairing.cancel', 'pairing.discover', 'pairing.join',
      'pairing.enter_code', 'pairing.approve', 'pairing.reject', 'peers.revoke', 'peers.set_permission', 'peers.set_hq', 'peers.wake', 'peers.probe_power',
      'peers.refresh', 'peers.replace_key', 'peers.set_lan_listen', 'peers.retry_listen'];
    const missing = all.filter((c) => !rep.some((r) => r[0] === c));
    check('화면이 쓰는 내 기기 명령 20개가 모두 모양 대조를 거침', missing.length === 0, missing);
    check('(전제) 모양 파일에 쓰이지 않는 칸 표시: fake 도우미', typeof fake === 'function');
  }

  console.log('NODE-RESULT pass=' + passed + ' fail=' + failed);
  process.exit(failed === 0 ? 0 : 1);
}

main().catch((e) => {
  console.log('FAIL 시험 자체가 예외로 멈춤 :: ' + (e && e.stack ? e.stack : e));
  console.log('NODE-RESULT pass=' + passed + ' fail=' + (failed + 1));
  process.exit(1);
});
