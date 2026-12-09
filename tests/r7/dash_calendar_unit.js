'use strict';
/* 대시보드 설정 탭 "일정" 칸(R7 S4 — ui/dashboard/calendar.js)의 브리지 없는 자기 시험. 앱을 띄우지 않는다(node 만, 외부 패키지 없음).
   진짜 index.html 모양(tests/r3/dash_dom_shim.js) 위에서 진짜 calendar.js 를 돌리고, 본체 명령은 가짜 브리지가 답한다.
   가짜 응답 모양 = crates/pcdeck-core/src/ipc/calendar.rs 의 `status_value`·`handle` 이 만드는 값(손으로 옮긴 표 SHAPES — 응답마다 대조).

     node tests/r7/dash_calendar_unit.js <저장소 경로> [calendar.js 대신 쓸 파일 — 음성 대조군]

   종료 코드: 0 = 모두 통과. 시험 주소는 진짜처럼 보이지 않는 가짜(`example%40example.invalid`). */
const fs = require('fs');
const path = require('path');
const vm = require('vm');
const { Document, El, buildFromHtml } = require('../r3/dash_dom_shim.js');
const { tableReply, scan } = require('../r13/dash_i18n_shim.js');

const repo = process.argv[2] || path.resolve(__dirname, '..', '..');
const override = process.argv[3] || null;
const ui = path.join(repo, 'ui', 'dashboard');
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

const settle = async () => { for (let i = 0; i < 24; i += 1) await new Promise((r) => setImmediate(r)); };
const FAKE = 'https://calendar.google.com/calendar/ical/example%40example.invalid/private-0000/basic.ics';
const REJECT_KO = '구글 캘린더의 iCal 비공개 주소만 넣을 수 있습니다';

// 본체 응답 모양 (crates/pcdeck-core/src/ipc/calendar.rs) — null = 값이 없을 수 있는 칸
const STATUS = { enabled: 'boolean', has_address: 'boolean', state: 'string', status_ko: 'string', minutes_since_success: null, today_count: 'number',
  unsupported_recurrence: 'number', unparsed: 'number', truncated: 'boolean', next_retry_min: null, problem_code: null, reason_ko: null };
const SHAPES = {
  'calendar.status': STATUS,
  'calendar.set_address': { saved: 'boolean', status_ko: 'string' },
  'calendar.clear_address': { cleared: 'boolean' },
  'calendar.refresh': { queued: 'boolean' },
};

function shapeOk(cmd, v) {
  const s = SHAPES[cmd];
  if (!s) return false;
  const keys = Object.keys(s);
  if (keys.length !== Object.keys(v).length) return false;
  return keys.every((k) => k in v && (s[k] === null || typeof v[k] === s[k]));
}

function status(o) {
  return Object.assign({ enabled: false, has_address: false, state: 'off', status_ko: '꺼짐', minutes_since_success: null, today_count: 0,
    unsupported_recurrence: 0, unparsed: 0, truncated: false, next_retry_min: null, problem_code: null, reason_ko: null }, o || {});
}

function makeWorld(core) {
  const lang = { now: 'ko' };
  const doc = new Document();
  buildFromHtml(doc, fs.readFileSync(path.join(ui, 'index.html'), 'utf8'));
  const timers = [];
  const sandbox = { document: doc, setTimeout: (fn, ms) => { timers.push({ fn, ms }); return timers.length; }, clearTimeout: () => {} };
  // 콘솔을 쓰면 시험이 잡는다(주소를 콘솔에 남기지 않는다 — 요구 4)
  const consoleUse = [];
  sandbox.console = { log: (...a) => consoleUse.push(a), error: (...a) => consoleUse.push(a), warn: (...a) => consoleUse.push(a) };
  // 저장소도 같다
  const storageUse = [];
  sandbox.localStorage = { setItem: (...a) => storageUse.push(a), getItem: () => null };
  sandbox.sessionStorage = sandbox.localStorage;
  sandbox.window = sandbox;
  vm.createContext(sandbox);
  const calls = [];
  const badShapes = [];
  sandbox.PC = {
    bridge: {
      connected: true, on: () => {},
      call: (cmd, args) => {
        if (cmd === 'i18n.table') return Promise.resolve(tableReply(repo, lang.now)); // 문구 표(R13) — 시험 명령 목록에는 넣지 않는다
        calls.push({ cmd: cmd, args: args === undefined ? undefined : JSON.parse(JSON.stringify(args)) });
        return new Promise((resolve, reject) => {
          const fn = core[cmd];
          if (!fn) return reject({ code: 'INTERNAL', message: '가짜 브리지에 ', message_ko: '가짜 브리지에 ' + cmd + ' 없음' });
          let v;
          try { v = fn(args); } catch (e) { return reject(e); }
          if (!shapeOk(cmd, v)) badShapes.push(cmd);
          resolve(v);
        });
      },
    },
  };
  ['dom.js', 'winset-text.js', 'i18n-dom.js'].forEach((f) => new vm.Script(fs.readFileSync(path.join(ui, f), 'utf8'), { filename: f }).runInContext(sandbox));
  const src = override ? fs.readFileSync(override, 'utf8') : fs.readFileSync(path.join(ui, 'calendar.js'), 'utf8');
  new vm.Script(src, { filename: 'calendar.js' }).runInContext(sandbox);
  sandbox.PC.calendar.start();
  const setLang = async (l) => { lang.now = l; await sandbox.PC.t.load(); await settle(); };
  return { doc, PC: sandbox.PC, calls, timers, consoleUse, storageUse, badShapes, setLang, $: (id) => doc.getElementById(id) };
}

/** 문서 어디에도(글자·속성·입력 값) 그 글자가 없는가. */
function nowhere(doc, needle) {
  let hit = null;
  const walk = (n) => {
    if (hit) return;
    if (n.nodeType === 3) { if (n.data.includes(needle)) hit = 'text'; return; }
    if (String(n.value || '').includes(needle)) hit = '#' + n.id + '.value';
    Object.keys(n.attrs).forEach((k) => { if (String(n.attrs[k]).includes(needle)) hit = '#' + n.id + '[' + k + ']'; });
    Object.keys(n.dataset).forEach((k) => { if (String(n.dataset[k]).includes(needle)) hit = '#' + n.id + ' data-' + k; });
    n.childNodes.forEach(walk);
  };
  walk(doc.documentElement);
  return hit;
}

async function main() {
  // 1) 꺼짐·주소 없음
  const core = { st: status(), saveErr: null };
  core['calendar.status'] = () => core.st;
  core['calendar.set_address'] = (a) => {
    if (core.saveErr) throw core.saveErr;
    core.got = a.address; // 본체 쪽(가짜)만 받는다
    core.st = status({ has_address: true });
    return { saved: true, status_ko: '저장됨' };
  };
  core['calendar.clear_address'] = () => { core.st = status(); return { cleared: true }; };
  core['calendar.refresh'] = () => ({ queued: core.st.enabled && core.st.has_address });
  let w = makeWorld(core);
  await w.PC.calendar.refresh();
  check('꺼짐: 상태 줄 = "상태: 꺼짐"(본체 문구 그대로)', w.$('cal-status').textContent === '상태: 꺼짐', w.$('cal-status').textContent);
  check('꺼짐: "저장된 주소: 없음"', w.$('cal-saved').textContent === '저장된 주소: 없음');
  check('꺼짐·주소 없음: [지금 새로 고침]·[지우기] 누를 수 없음', w.$('cal-refresh').disabled && w.$('cal-clear').disabled);
  check('입력 칸 = 가려짐·자동 완성 끔·맞춤법 끔', w.$('cal-address').type === 'password'
    && w.$('cal-address').getAttribute('autocomplete') === 'off' && w.$('cal-address').getAttribute('spellcheck') === 'false');

  // 2) 저장: 누르는 즉시 칸이 빔, 주소는 요청 인자로만, 문서·콘솔·저장소에 남지 않음
  w.$('cal-address').value = FAKE;
  w.$('cal-save').click();
  check('[저장] 을 누르는 즉시(응답 전) 칸이 빈다', w.$('cal-address').value === '');
  await settle();
  const sent = w.calls.filter((c) => c.cmd === 'calendar.set_address');
  check('주소는 calendar.set_address 인자로 한 번 간다', sent.length === 1 && sent[0].args.address === FAKE && core.got === FAKE);
  check('저장 결과 = 본체 문구 "저장됨"', w.$('cal-result').textContent === '저장됨', w.$('cal-result').textContent);
  check('저장 뒤 "저장된 주소: 저장됨" — 주소는 다시 보여 주지 않는다', w.$('cal-saved').textContent === '저장된 주소: 저장됨');
  check('문서 어디에도 주소 없음(글자·속성·값)', nowhere(w.doc, 'calendar.google.com') === null && nowhere(w.doc, 'private-0000') === null,
    nowhere(w.doc, 'calendar.google.com'));
  check('콘솔·저장소를 쓰지 않음', w.consoleUse.length === 0 && w.storageUse.length === 0);

  // 3) 거부: 본체 오류 문구를 그대로(textContent)
  core.saveErr = { code: 'INVALID_REQUEST', message: REJECT_KO, message_ko: REJECT_KO };
  w.$('cal-address').value = 'https://evil.example/x.ics';
  w.$('cal-save').click();
  check('거부돼도 칸은 즉시 빈다', w.$('cal-address').value === '');
  await settle();
  check('거부 문구 = 본체 문구', w.$('cal-result').textContent === REJECT_KO && w.$('cal-result').className.includes('failed'));
  check('거부 주소도 문서에 없음', nowhere(w.doc, 'evil.example') === null);
  core.saveErr = null;

  // 4) 켬 + 주소: [지금 새로 고침] → 10초 잠금
  core.st = status({ enabled: true, has_address: true, state: 'connected', status_ko: '연결됨 · 마지막 확인 0분 전 · 오늘 일정 3개', minutes_since_success: 0, today_count: 3 });
  await w.PC.calendar.refresh();
  check('연결됨: 상태 줄 + 적용 색 표시(글자도 함께)', w.$('cal-status').textContent === '상태: 연결됨 · 마지막 확인 0분 전 · 오늘 일정 3개'
    && w.$('cal-status').className.includes('applied'));
  check('켬·주소 있음: [지금 새로 고침] 누를 수 있음', !w.$('cal-refresh').disabled);
  w.$('cal-refresh').click();
  check('[지금 새로 고침] 누른 즉시 비활성', w.$('cal-refresh').disabled);
  await settle();
  check('누른 뒤 5초 갱신이 와도 10초 동안 비활성', w.$('cal-refresh').disabled && w.calls.some((c) => c.cmd === 'calendar.refresh'));
  check('10초 잠금 타이머(10000 ms 이상)', w.timers.some((t) => t.ms >= 10000));

  // 5) 지난번 읽기 중단 → [지금 새로 고침] 강조(글자 문구도 본체가 바꾼다)
  core.st = status({ enabled: true, has_address: true, state: 'interrupted', status_ko: '지난번 일정 읽기가 끝나지 않았습니다 — [지금 새로 고침]을 누르면 다시 시도합니다' });
  w = makeWorld(core);
  await w.PC.calendar.refresh();
  check('interrupted: [지금 새로 고침] 강조 + 누를 수 있음', w.$('cal-refresh').classList.contains('emph') && !w.$('cal-refresh').disabled);
  check('interrupted: 상태 문구 그대로', w.$('cal-status').textContent.includes('지난번 일정 읽기가 끝나지 않았습니다'));

  // 6) 지우기 실패 상태 → 분명히 보임, [지우기] 다시 누를 수 있음
  core.st = status({ enabled: false, has_address: false, state: 'clear_failed', status_ko: '주소를 지우지 못했습니다 — [지우기]를 다시 누르세요' });
  await w.PC.calendar.refresh();
  check('clear_failed: 실패 표시 + [지우기] 누를 수 있음', w.$('cal-status').className.includes('failed') && !w.$('cal-clear').disabled);
  w.$('cal-clear').click();
  await settle();
  check('[지우기] → "주소를 지웠습니다"', w.$('cal-result').textContent === '주소를 지웠습니다');

  // 7) 상태를 못 읽음
  core['calendar.status'] = () => { throw { code: 'LOCAL_REFUSED', message: '이 실행에서는 구글 캘린더를 쓸 수 없습니다', message_ko: '이 실행에서는 구글 캘린더를 쓸 수 없습니다' }; };
  await w.PC.calendar.refresh();
  check('상태 못 읽음: "일정 상태를 읽지 못했습니다 — <본체 문구>"',
    w.$('cal-status').textContent === '일정 상태를 읽지 못했습니다 — 이 실행에서는 구글 캘린더를 쓸 수 없습니다');

  // 한·영 렌더(R13 T-B2): 영어 화면 — 일정 칸 글자 영어 · 키 꼴 0 · 한글 0(본체가 준 status_ko 제외) · missing 0
  {
    const e = makeWorld(core);
    core['calendar.status'] = () => status({ enabled: true, has_address: true, state: 'connected', status_ko: 'ok' });
    await e.PC.t.ready();
    await e.setLang('en');
    await e.PC.calendar.refresh();
    check('영어: 상태 줄 "Status: ok" · "Saved address: saved"', e.$('cal-status').textContent === 'Status: ok' && e.$('cal-saved').textContent === 'Saved address: saved', [e.$('cal-status').textContent, e.$('cal-saved').textContent]);
    check('영어: 일정 카드 정적 글자(Calendar · Save · Clear · Refresh now)', e.$('h-calendar').textContent === 'Calendar' && e.$('cal-save').textContent === 'Save' && e.$('cal-clear').textContent === 'Clear' && e.$('cal-refresh').textContent === 'Refresh now',
      [e.$('h-calendar').textContent, e.$('cal-save').textContent, e.$('cal-clear').textContent, e.$('cal-refresh').textContent]);
    const r = scan(e.doc, { englishMode: true });
    check('영어: 일정 칸 — 키 꼴 0 · 한글 0', r.keyLike.length === 0 && r.hangul.filter((x) => x.where.indexOf('card-calendar') >= 0).length === 0, [r.keyLike.slice(0, 2), r.hangul.slice(0, 2)]);
    check('영어: PC.t.missing() 0', e.PC.t.missing().length === 0, e.PC.t.missing());
    await e.setLang('ko');
    check('한국어로 되돌리면 상태 줄이 바로 다시 그려진다(다시 읽지 않고)', e.$('cal-status').textContent === '상태: ok', e.$('cal-status').textContent);
  }

  check('가짜 응답 모양 = 코어 ipc/calendar.rs 모양', w.badShapes.length === 0, w.badShapes);
  console.log('== dash_calendar_unit: ' + passed + ' PASS / ' + failed + ' FAIL');
  process.exit(failed === 0 ? 0 : 1);
}

if (!El.prototype.getAttribute) throw new Error('DOM 흉내');
main().catch((e) => { console.log('FAIL 예외 ' + (e && e.stack)); process.exit(1); });
