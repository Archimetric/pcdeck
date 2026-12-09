'use strict';
/* 대시보드 "요약 내보내기"(R6 S2 — ui/dashboard/summary.js)의 브리지 없는 자기 시험. 앱을 띄우지 않는다(node 만, 외부 패키지 없음).
   진짜 index.html 모양(tests/r3/dash_dom_shim.js) 위에서 진짜 dom.js·summary.js 를 돌리고, 본체 명령은 가짜 브리지가 답한다 — 답을 **시험이 직접
   내려** 늦게 온 옛 응답·취소·만료 같은 순서를 만든다. 가짜 응답은 본체 응답 모양(tests/r6/s2_payload_shapes.json — crates/pcdeck-core/tests/
   summary_payload_shapes.rs 가 실제 응답 함수로 만든다)과 매번 대조한다.

     node tests/r6/s2_summary_unit.js <저장소 경로>

   종료 코드: 0 = 모두 통과. */
const fs = require('fs');
const path = require('path');
const vm = require('vm');
const { Document, El, buildFromHtml, mismatches } = require('../r3/dash_dom_shim.js');
const { tableReply, scan } = require('../r13/dash_i18n_shim.js');

const repo = process.argv[2] || path.resolve(__dirname, '..', '..');
const ui = path.join(repo, 'ui', 'dashboard');
const SHAPES = JSON.parse(fs.readFileSync(path.join(repo, 'tests', 'r6', 's2_payload_shapes.json'), 'utf8'));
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

// 이 시험에 필요한 만큼의 흉내(공용 흉내 파일은 고치지 않는다): 입력칸의 글자 선택
El.prototype.select = function () {};

const settle = async () => { for (let i = 0; i < 12; i += 1) await new Promise((r) => setImmediate(r)); };
const BAD = [];

function world() {
  const lang = { now: 'ko' };
  const doc = new Document();
  buildFromHtml(doc, fs.readFileSync(path.join(ui, 'index.html'), 'utf8'));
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
  const calls = []; // 시험이 답을 내리는 보류 호출
  sandbox.PC = {
    bridge: {
      connected: true,
      on: () => {},
      call: (cmd, args, timeoutMs) => cmd === 'i18n.table' ? Promise.resolve(tableReply(repo, lang.now)) : new Promise((resolve, reject) => {
        calls.push({ cmd: cmd, args: JSON.parse(JSON.stringify(args)), timeoutMs: timeoutMs, resolve: resolve, reject: reject, done: false });
      }),
    },
  };
  for (const f of ['dom.js', 'winset-text.js', 'i18n-dom.js', 'summary.js']) {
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
  const dialogs = () => doc.querySelectorAll('dialog');
  const setLang = async (l) => { lang.now = l; await sandbox.PC.t.load(); await settle(); };
  return { doc, PC: sandbox.PC, calls, answer, fail, pending, runTimers, timers, $, dialogs, setLang };
}

let seq = 0;
const preview = (alias) => { seq += 1; return { json: '{\n  "alias": "' + alias + '",\n  "n": ' + seq + '\n}\n', token: 'tok' + String(seq).padStart(29, '0') }; };
const saved = (name) => ({ saved: true, canceled: false, file_name: name, size_bytes: 1234 });
const canceledReply = () => ({ saved: false, canceled: true, file_name: null, size_bytes: 0 });

const dlg2 = (x) => x.dialogs()[0];

async function main() {
  // 글자는 본체 소스의 진짜 문구 표(한국어)에서 — 화면 상수가 아니다
  const KO = tableReply(repo, 'ko').table;
  const T = { making: KO['dash.summary.making'], notice: KO['dash.summary.notice'], picking: KO['dash.summary.picking'], canceled: KO['dash.summary.canceled'], regenerated: KO['dash.summary.regenerated'] };
  const boot = async () => { const b = world(); await b.PC.t.ready(); await settle(); return b; };

  // 1) 정적 상태: 단추만 있고 대화상자는 없다(열 때만 만든다)
  {
    const w = await boot();
    check('시작 때 대화상자 요소가 문서에 없다', w.dialogs().length === 0);
    check('[요약 내보내기] 단추가 있다', !!w.$('sum-open') && w.$('sum-open').textContent === '요약 내보내기');
    check('열지 않았으니 본체 명령이 한 건도 가지 않는다', w.calls.length === 0);
  }

  // 2) 열기 → 미리보기 요청(별칭 pc1) · 만드는 동안 [저장] 꺼짐 · 안내문·별칭 칸·실명 안내
  const w = await boot();
  w.$('sum-open').focus();
  w.$('sum-open').click();
  await settle();
  const dlg = () => w.dialogs()[0];
  check('열면 대화상자가 하나 생긴다(showModal)', w.dialogs().length === 1 && dlg().open === true && dlg().modal === true);
  check('미리보기를 요청한다: summary.preview {alias:"pc1"}', w.calls.length === 1 && w.calls[0].cmd === 'summary.preview'
    && JSON.stringify(w.calls[0].args) === '{"alias":"pc1"}', w.calls.map((c) => c.cmd + JSON.stringify(c.args)));
  check('만드는 중에는 [저장] 이 꺼져 있고 글상자에 "내용을 만드는 중…"', w.$('sum-save').disabled === true && w.$('sum-json').textContent === T.making);
  check('안내문(F-17.3)이 보인다', w.$('sum-notice').textContent === T.notice, w.$('sum-notice').textContent);
  check('별칭 칸: 기본 pc1 · 24자 상한 · 자동 완성 끔', w.$('sum-alias').value === 'pc1' && w.$('sum-alias').getAttribute('maxlength') === '24'
    && w.$('sum-alias').getAttribute('autocomplete') === 'off');
  const body = dlg().querySelector('.dlg-body');
  const kids = body.children.map((c) => c.id || c.localName);
  const iLabel = kids.indexOf('label');
  check('별칭 칸 바로 아래가 "실명을 넣지 마세요"(F-17.5)', iLabel >= 0 && kids[iLabel + 1] === 'sum-alias-hint' && w.$('sum-alias-hint').textContent === '실명을 넣지 마세요', kids);
  check('단추 순서: [저장] [닫기]', dlg().querySelector('.dlg-actions').children.map((c) => c.textContent).join(',') === '저장,닫기');
  check('포커스는 별칭 칸', w.doc.activeElement === w.$('sum-alias'));

  // 3) 답이 오면 전체 내용을 그대로 보여 주고 [저장] 이 켜진다
  const p1 = preview('pc1');
  w.answer(w.pending('summary.preview')[0], p1);
  await settle();
  check('미리보기 글상자 = 응답 json 전체 그대로', w.$('sum-json').textContent === p1.json);
  check('[저장] 켜짐', w.$('sum-save').disabled === false);

  // 4) 별칭 바꾸기: 곧바로 [저장] 꺼짐 → 잠깐 뒤 새 미리보기. 옛 응답이 늦게 와도 새 것만 반영
  w.$('sum-alias').value = '내 PC';
  w.$('sum-alias').dispatchEvent({ type: 'input' });
  check('별칭을 바꾸면 곧바로 [저장] 이 꺼진다(옛 미리보기로 저장 못 함)', w.$('sum-save').disabled === true);
  check('아직 새 요청은 안 갔다(잠깐 기다림)', w.pending('summary.preview').length === 0);
  await w.runTimers();
  check('잠깐 뒤 새 미리보기 요청 {alias:"내 PC"}', w.pending('summary.preview').length === 1 && w.pending('summary.preview')[0].args.alias === '내 PC');
  // 한 번 더 바꿔 두 요청을 겹친다
  const slow = w.pending('summary.preview')[0];
  w.$('sum-alias').value = '내 PC2';
  w.$('sum-alias').dispatchEvent({ type: 'input' });
  await w.runTimers();
  const fast = w.pending('summary.preview').filter((c) => c.args.alias === '내 PC2')[0];
  check('겹친 두 번째 요청', !!fast && fast !== slow);
  const pNew = preview('내 PC2');
  w.answer(fast, pNew);
  await settle();
  w.answer(slow, preview('내 PC')); // 늦게 온 옛 응답
  await settle();
  check('늦게 온 옛 응답은 버린다(글상자 = 새 미리보기)', w.$('sum-json').textContent === pNew.json);
  check('[저장] 켜짐(새 토큰)', w.$('sum-save').disabled === false);

  // 5) 저장: 토큰만 보낸다 · 기다리는 동안 [저장] 꺼짐 · 성공하면 대화상자를 DOM 에서 빼고 카드에 결과 줄
  w.$('sum-save').click();
  await settle();
  const ex = w.pending('summary.export')[0];
  check('저장은 summary.export {token} 하나만 — 내용·경로·별칭 없음', !!ex && JSON.stringify(ex.args) === JSON.stringify({ token: pNew.token }), ex && ex.args);
  check('저장 위치를 고르는 시간(30분)을 기다린다', ex && ex.timeoutMs === 30 * 60 * 1000, ex && ex.timeoutMs);
  check('고르는 동안 [저장] 꺼짐 · "저장 위치를 고르는 중…"', w.$('sum-save').disabled === true && w.$('sum-dlg-status').textContent === T.picking);
  w.answer(ex, saved('pcdeck-summary-내 PC2-20261120.json'));
  await settle();
  check('성공하면 대화상자가 문서에서 사라진다(껍데기가 남지 않는다)', w.dialogs().length === 0 && w.doc.querySelectorAll('dialog').length === 0);
  check('카드에 "저장했습니다: <파일 이름>"(경로 없음)', w.$('sum-status').textContent === '저장했습니다: pcdeck-summary-내 PC2-20261120.json'
    && w.$('sum-status').className === 'status applied', w.$('sum-status').textContent);
  check('포커스가 [요약 내보내기] 로 돌아간다', w.doc.activeElement === w.$('sum-open'));

  // 6) 저장 위치 고르기를 취소: 토큰은 소진됐으니 새 미리보기를 받고, 그 뒤 "저장을 취소했습니다"
  w.$('sum-open').click();
  await settle();
  w.answer(w.pending('summary.preview')[0], preview('pc1'));
  await settle();
  w.$('sum-save').click();
  await settle();
  w.answer(w.pending('summary.export')[0], canceledReply());
  await settle();
  check('취소하면 새 미리보기를 다시 요청한다(토큰 1회용)', w.pending('summary.preview').length === 1);
  const pAfterCancel = preview('pc1');
  w.answer(w.pending('summary.preview')[0], pAfterCancel);
  await settle();
  check('취소 뒤: 대화상자 그대로 · "저장을 취소했습니다" · 새 내용 · [저장] 켜짐', w.dialogs().length === 1
    && w.$('sum-dlg-status').textContent === T.canceled && w.$('sum-json').textContent === pAfterCancel.json && w.$('sum-save').disabled === false,
    [w.$('sum-dlg-status').textContent, w.$('sum-save').disabled]);

  // 7) 만료: 새 미리보기를 받고 안내
  w.$('sum-save').click();
  await settle();
  w.fail(w.pending('summary.export')[0], { code: 'PREVIEW_EXPIRED', message: '본체 문구', message_ko: '본체 문구' });
  await settle();
  w.answer(w.pending('summary.preview')[0], preview('pc1'));
  await settle();
  check('만료 응답 → 새 미리보기 + "미리보기가 만료되어 다시 만들었습니다…"', w.$('sum-dlg-status').textContent === T.regenerated && w.$('sum-save').disabled === false, w.$('sum-dlg-status').textContent);

  // 8) 그 밖의 오류: 본체 문구를 그대로 보여 주고 새 미리보기
  w.$('sum-save').click();
  await settle();
  w.fail(w.pending('summary.export')[0], { code: 'INVALID_REQUEST', message: 'pcdeck 데이터 폴더 안에는 저장할 수 없습니다', message_ko: 'pcdeck 데이터 폴더 안에는 저장할 수 없습니다' });
  await settle();
  w.answer(w.pending('summary.preview')[0], preview('pc1'));
  await settle();
  check('오류 → 본체 문구 + 빨강 표시 + 새 미리보기', w.$('sum-dlg-status').textContent === 'pcdeck 데이터 폴더 안에는 저장할 수 없습니다'
    && w.$('sum-dlg-status').className === 'status failed' && w.$('sum-save').disabled === false, [w.$('sum-dlg-status').textContent, w.$('sum-dlg-status').className]);

  // 9) 별칭 규칙 오류: 미리보기 실패 → [저장] 꺼진 채 본체 문구
  w.$('sum-alias').value = 'a/b';
  w.$('sum-alias').dispatchEvent({ type: 'input' });
  await w.runTimers();
  w.fail(w.pending('summary.preview')[0], { code: 'INVALID_REQUEST', message: '별칭은 글자·숫자·-·_·공백만 쓸 수 있고 1~24자여야 합니다', message_ko: '별칭은 글자·숫자·-·_·공백만 쓸 수 있고 1~24자여야 합니다' });
  await settle();
  check('별칭이 규칙 밖이면 본체 문구가 보이고 [저장] 은 꺼져 있다', w.$('sum-dlg-status').textContent.indexOf('별칭은') === 0 && w.$('sum-save').disabled === true);

  // 10) [닫기]: 파일 요청이 한 건도 없다 · 대화상자 사라짐 · 포커스 복귀 · 늦게 온 응답은 무시
  const exportsBefore = w.calls.filter((c) => c.cmd === 'summary.export').length;
  w.$('sum-alias').value = 'pc1';
  w.$('sum-alias').dispatchEvent({ type: 'input' });
  await w.runTimers();
  const late = w.pending('summary.preview')[0];
  w.$('sum-alias').value = 'pc1x'; // 잠깐 기다리는 중인 요청(타이머)이 있는 채로 닫는다
  w.$('sum-alias').dispatchEvent({ type: 'input' });
  check('닫기 전: 기다리는 타이머가 하나 있다', w.timers.some((t) => t.live));
  w.$('sum-close').click();
  await settle();
  check('[닫기] → 대화상자가 문서에서 사라진다', w.dialogs().length === 0);
  check('[닫기] 는 저장 요청을 보내지 않는다(파일이 생기지 않는다)', w.calls.filter((c) => c.cmd === 'summary.export').length === exportsBefore);
  check('포커스가 [요약 내보내기] 로 돌아간다', w.doc.activeElement === w.$('sum-open'));
  check('닫으면 기다리던 타이머가 취소된다', w.timers.every((t) => !t.live));
  w.answer(late, preview('pc1'));
  await settle();
  check('닫은 뒤 늦게 온 미리보기 응답은 무시한다(대화상자가 다시 생기지 않는다)', w.dialogs().length === 0);

  // 11) Esc(cancel 이벤트) → 닫힘. 닫혀 있을 때 close() 는 아무 일도 안 한다. 다시 열면 새 미리보기
  w.$('sum-open').click();
  await settle();
  check('다시 열면 새 미리보기를 요청한다', w.pending('summary.preview').length >= 1 && w.dialogs().length === 1);
  let prevented = false;
  dlg().dispatchEvent({ type: 'cancel', preventDefault() { prevented = true; } });
  check('Esc → 닫힘(기본 동작은 막고 우리가 DOM 에서 뺀다)', prevented && w.dialogs().length === 0);
  w.PC.summary.close();
  check('닫혀 있을 때 close() 는 무해', w.dialogs().length === 0);
  w.$('sum-open').click();
  w.$('sum-open').click();
  await settle();
  check('열려 있을 때 또 눌러도 대화상자는 하나', w.dialogs().length === 1);
  w.PC.summary.close();

  // 12) 명령 이름·인자 전수: 보낸 명령은 계약 둘뿐, export 인자는 token 하나
  const names = Array.from(new Set(w.calls.map((c) => c.cmd))).sort();
  check('보낸 명령은 summary.export · summary.preview 둘뿐', names.join(',') === 'summary.export,summary.preview', names);
  check('모든 export 요청의 인자 키는 token 하나', w.calls.filter((c) => c.cmd === 'summary.export').every((c) => Object.keys(c.args).join() === 'token'));
  check('모든 preview 요청의 인자 키는 alias 하나', w.calls.filter((c) => c.cmd === 'summary.preview').every((c) => Object.keys(c.args).join() === 'alias'));
  check('미리보기 대기 시간은 20초(저장과 다름)', w.calls.filter((c) => c.cmd === 'summary.preview').every((c) => c.timeoutMs === 20000));

  // 14) 한·영 렌더(R13 T-B2): 영어 화면 — 키 꼴 글자 0 · 한글 0 · PC.t.missing() 0, 단추 글자가 영어
  {
    const e = await boot();
    await e.setLang('en');
    check('영어: 정적 단추 "Export summary" (index.html 의 data-t)', e.$('sum-open').textContent === 'Export summary', e.$('sum-open').textContent);
    e.$('sum-open').click();
    await settle();
    e.answer(e.pending('summary.preview')[0], preview('pc1'));
    await settle();
    const r = scan(e.doc, { englishMode: true });
    check('영어: 요약 대화상자 + 홈 카드 — 키 꼴 0', r.keyLike.length === 0, r.keyLike.slice(0, 3));
    check('영어: 요약 대화상자 + 홈 카드 — 한글 0', r.hangul.length === 0, r.hangul.slice(0, 3));
    check('영어: 대화상자 단추 Save · Close', dlg2(e).querySelector('.dlg-actions').children.map((c) => c.textContent).join(',') === 'Save,Close');
    check('PC.t.missing() 0', e.PC.t.missing().length === 0, e.PC.t.missing());
    e.PC.summary.close();
  }

  // 13) 응답 모양 대조
  check('가짜 응답 모양 = tests/r6/s2_payload_shapes.json (실제 본체 응답 모양) — 모든 응답', BAD.length === 0, BAD);
  const wrong = { saved: true, canceled: false, file: 'x', size_bytes: '1' };
  check('음성 대조군: 틀린 키·종류는 모양 대조에 걸린다', mismatches(wrong, SHAPES['summary.export'][0], 'x').length >= 3, mismatches(wrong, SHAPES['summary.export'][0], 'x'));

  console.log('== s2_summary_unit: ' + passed + ' PASS / ' + failed + ' FAIL');
  process.exit(failed === 0 ? 0 : 1);
}

main().catch((e) => { console.log('FAIL 예외 ' + (e && e.stack)); process.exit(1); });
