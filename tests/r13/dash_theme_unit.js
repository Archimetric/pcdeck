'use strict';
/* 대시보드 테마·정적 글자·응답 글자 도우미(R13 T-B2 — ui/dashboard/theme.js · theme-choice.js · i18n-dom.js · winset-text.js 의 pick·errorMessage)의
   브리지 없는 자기 시험. 앱을 띄우지 않는다(node 만, 외부 패키지 없음). 진짜 index.html 모양(tests/r3/dash_dom_shim.js) 위에서 진짜 파일을 돌리고,
   본체 명령은 가짜 브리지가 답한다. 문구 표는 본체 소스의 진짜 표(tests/r13/dash_i18n_shim.js).

     node tests/r13/dash_theme_unit.js <저장소 경로>

   종료 코드: 0 = 모두 통과. */
const fs = require('fs');
const path = require('path');
const vm = require('vm');
const { Document, buildFromHtml } = require('../r3/dash_dom_shim.js');
const { tableReply, coreTables, scan } = require('./dash_i18n_shim.js');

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
    console.log('FAIL ' + name + (detail !== undefined ? ' :: ' + String(typeof detail === 'string' ? detail : JSON.stringify(detail)).slice(0, 400) : ''));
  }
}

const settle = async () => { for (let i = 0; i < 20; i += 1) await new Promise((r) => setImmediate(r)); };
const read = (f) => fs.readFileSync(path.join(ui, f), 'utf8');

const themeBody = (theme, chosen, hc, over) => ({ theme: theme, chosen: chosen, high_contrast_on: !!hc, apps_light: theme === 'light', high_contrast_overrides: !!over });

function makeWorld(opts) {
  const o = opts || {};
  const doc = new Document();
  buildFromHtml(doc, read('index.html'));
  const sandbox = { document: doc, setTimeout: (fn) => { fn(); return 1; }, clearTimeout: () => {}, console: { error: () => {}, log: () => {}, warn: () => {} } };
  sandbox.window = sandbox;
  vm.createContext(sandbox);
  const st = { lang: 'ko', chosen: o.chosen || 'dark', theme: o.theme || 'dark', hc: !!o.hc, calls: [], handlers: {}, setFail: null };
  const core = {
    'theme.get': () => themeBody(st.hc ? 'high_contrast' : st.theme, st.chosen, st.hc, st.hc && st.chosen !== 'auto'),
    'config.get': () => ({ entries: [{ key: 'ui_theme', value: st.chosen, is_default: false, consumer: 'theme', state: 'applied', applied_at_ms: 1 }] }),
    'config.set': (a) => {
      if (st.setFail) throw st.setFail;
      st.chosen = a.value;
      if (a.value !== 'auto') st.theme = a.value;
      return { entry: { key: 'ui_theme', value: a.value, is_default: false, consumer: 'theme', state: st.setState || 'applied', applied_at_ms: 2 } };
    },
  };
  sandbox.PC = {
    bridge: {
      connected: o.connected !== false,
      on: (ev, fn) => { (st.handlers[ev] = st.handlers[ev] || []).push(fn); },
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
  ['dom.js', 'winset-text.js', 'i18n-dom.js', 'theme.js', 'theme-choice.js'].forEach((f) => new vm.Script(read(f), { filename: f }).runInContext(sandbox));
  const push = (event, data) => (st.handlers[event] || []).forEach((fn) => fn(data));
  const setLang = async (l) => { st.lang = l; await sandbox.PC.t.load(); await settle(); };
  return { doc, PC: sandbox.PC, st, core, push, setLang, $: (id) => doc.getElementById(id) };
}

async function main() {
  // 1) 정적 규칙 — 색은 data-theme 로 고르고, OS 를 직접 따르지 않는다
  {
    const css = read('style.css');
    const html = read('index.html');
    const src = (n) => html.indexOf('<script src="' + n + '.js">');
    check('index.html 의 기본 테마는 어두운(data-theme="dark" — D-17)', /<html lang="ko" data-theme="dark">/.test(html));
    check('style.css 에 prefers-color-scheme 이 없다(OS 가 아니라 앱이 정한 테마를 따른다)', css.indexOf('prefers-color-scheme') < 0);
    check('style.css 테마 세트 셋: dark(기본 :root 겸용) · light · high_contrast', /:root,\s*:root\[data-theme="dark"\]\s*\{/.test(css) && /:root\[data-theme="light"\]\s*\{/.test(css) && /:root\[data-theme="high_contrast"\]\s*\{/.test(css));
    const hc = css.slice(css.indexOf(':root[data-theme="high_contrast"]'));
    check('고대비 세트는 시스템 색 이름(Canvas·CanvasText·Highlight·LinkText·GrayText)만 쓴다(16진 색 없음)', !/#[0-9a-fA-F]{3,8}\b/.test(hc.slice(0, hc.indexOf('\n}\n'))), hc.slice(0, 120));
    check('버튼: 밝은 테마는 선 없음(btn-line = btn), 누를 수 없는 버튼은 점선 + 흐린 글자(D-10)', /:root\[data-theme="light"\][\s\S]*?--btn-line: var\(--btn\);/.test(css) && /button:disabled \{[^}]*color: var\(--dim\)[^}]*1px dashed var\(--dim\)/.test(css));
    check('새 스크립트 둘(i18n-dom.js·theme.js)과 테마 칸(theme-choice.js)이 index.html 에서 PC.t(winset-text.js) 뒤에 실린다',
      src('winset-text') > 0 && src('i18n-dom') > src('winset-text') && src('theme') > src('i18n-dom') && src('theme-choice') > src('theme'));
  }

  // 2) theme.js — theme.get 으로 시작, theme.changed 로 따라감, 모양이 다르면 무시
  {
    const w = makeWorld({ chosen: 'light', theme: 'light' });
    await settle();
    check('시작 때 theme.get 을 부르고 <html data-theme> 에 지금 테마(light)를 적는다', w.st.calls.some((c) => c.cmd === 'theme.get') && w.doc.documentElement.getAttribute('data-theme') === 'light', w.doc.documentElement.getAttribute('data-theme'));
    w.push('theme.changed', themeBody('dark', 'dark', false, false));
    check('theme.changed(dark) → data-theme=dark', w.doc.documentElement.getAttribute('data-theme') === 'dark' && w.PC.theme.get() === 'dark');
    w.push('theme.changed', themeBody('high_contrast', 'dark', true, true));
    check('theme.changed(high_contrast) → data-theme=high_contrast', w.doc.documentElement.getAttribute('data-theme') === 'high_contrast');
    w.push('theme.changed', { theme: 'sepia' });
    w.push('theme.changed', null);
    check('모르는 테마 이름·빈 알림은 무시(이전 값 그대로)', w.doc.documentElement.getAttribute('data-theme') === 'high_contrast');
    let seen = 0;
    w.PC.theme.onChange(() => { seen += 1; });
    w.push('theme.changed', themeBody('light', 'light', false, false));
    check('구독자에게 알린다', seen === 1);
    const off = makeWorld({ connected: false });
    await settle();
    check('본체와 연결이 없으면 theme.get 을 부르지 않고 기본 어두운 그대로', !off.st.calls.some((c) => c.cmd === 'theme.get') && off.PC.theme.get() === 'dark' && off.doc.documentElement.getAttribute('data-theme') === null);
  }

  // 3) theme-choice.js — 설정 탭 "화면 테마" 칸
  {
    const w = makeWorld({ chosen: 'dark' });
    await w.PC.t.ready();
    await w.PC.themeChoice.refresh();
    await settle();
    const card = w.$('card-theme');
    const btns = card.querySelectorAll('button');
    check('칸 모양: 제목 + 설명 + 세 단추(자동·어둡게·밝게)', card.querySelector('h2').textContent === '화면 테마' && btns.map((b) => b.textContent).join(',') === '자동 (어둡게),어둡게,밝게', btns.map((b) => b.textContent));
    check('저장된 값(dark)이 눌린 상태(aria-pressed)', btns.map((b) => b.getAttribute('aria-pressed')).join(',') === 'false,true,false', btns.map((b) => b.getAttribute('aria-pressed')));
    check('고대비가 꺼져 있으면 안내 줄이 숨어 있다', card.querySelector('.note').hidden === true);
    btns[2].click();
    await settle();
    check('[밝게] → config.set {key:ui_theme, value:light}', w.st.calls.some((c) => c.cmd === 'config.set' && c.args.key === 'ui_theme' && c.args.value === 'light'), w.st.calls);
    check('저장 뒤 theme.get 으로 지금 테마를 다시 받아 바로 바뀐다(다시 시작 없음)', w.doc.documentElement.getAttribute('data-theme') === 'light' && w.PC.theme.get() === 'light');
    check('눌린 단추가 [밝게] 로 + 결과 줄 "적용했습니다."', card.querySelectorAll('button')[2].getAttribute('aria-pressed') === 'true' && card.querySelector('.status').textContent === '적용했습니다.', card.querySelector('.status').textContent);
    w.st.setState = 'pending';
    card.querySelectorAll('button')[0].click();
    await settle();
    check('ack 가 아직이면 "저장했지만 아직 적용되지 않았습니다."', card.querySelector('.status').textContent === '저장했지만 아직 적용되지 않았습니다.' && card.querySelector('.status').className.includes('pending'));
    w.st.setFail = { code: 'INVALID_REQUEST', message: '지원하지 않는 값입니다' };
    card.querySelectorAll('button')[1].click();
    await settle();
    check('저장 실패 → 본체 문구 + 실패 표시, 눌린 단추는 그대로', card.querySelector('.status').textContent === '지원하지 않는 값입니다' && card.querySelector('.status').className.includes('failed')
      && card.querySelectorAll('button')[0].getAttribute('aria-pressed') === 'true');
    // 고대비가 켜져 있으면 고른 테마와 상관없이 고대비 — 안내 한 줄
    const hc = makeWorld({ chosen: 'dark', hc: true });
    await hc.PC.t.ready();
    await hc.PC.themeChoice.refresh();
    await settle();
    check('고대비 켬 + 직접 고른 값(dark) → data-theme=high_contrast, 안내 "Windows 고대비가 켜져 있습니다" 보임', hc.doc.documentElement.getAttribute('data-theme') === 'high_contrast'
      && hc.$('card-theme').querySelector('.note').hidden === false && hc.$('card-theme').querySelector('.note').textContent.indexOf('Windows 고대비가 켜져 있습니다') === 0, hc.$('card-theme').querySelector('.note').textContent);
    // 고대비를 켜고 끄는 알림이 와도 안내 줄이 따라간다
    hc.push('theme.changed', themeBody('dark', 'dark', false, false));
    check('고대비가 꺼지는 알림 → 안내 줄 숨김', hc.$('card-theme').querySelector('.note').hidden === true);
  }

  // 4) 영어 — 테마 칸·탭 이름·정적 글자
  {
    const w = makeWorld({ chosen: 'light', theme: 'light' });
    await w.PC.t.ready();
    await w.PC.themeChoice.refresh();
    await w.setLang('en');
    const card = w.$('card-theme');
    check('영어: 테마 칸 글자 Display theme · Auto (Light) · Dark · Light', card.querySelector('h2').textContent === 'Display theme' && card.querySelectorAll('button').map((b) => b.textContent).join(',') === 'Auto (Light),Dark,Light', card.querySelectorAll('button').map((b) => b.textContent));
    check('영어: <html lang> 이 en 으로', w.doc.documentElement.getAttribute('lang') === 'en');
    check('영어: 문서 제목 "pcdeck dashboard"', w.doc.title === 'pcdeck dashboard', w.doc.title);
    const r = scan(w.doc, { englishMode: true });
    check('영어: 문서 전체 — 키 꼴 0 · 한글 0', r.keyLike.length === 0 && r.hangul.length === 0, [r.keyLike.slice(0, 3), r.hangul.slice(0, 3)]);
    check('영어: 홈 탭 이름 Home · 설정 탭 안내 telemetry 문장', w.$('h-commit').textContent === 'Memory (commit charge)' && w.$('telemetry').textContent === 'Telemetry: off — pcdeck does not send usage information', [w.$('h-commit').textContent, w.$('telemetry').textContent]);
    check('PC.t.missing() 0', w.PC.t.missing().length === 0, w.PC.t.missing());
    await w.setLang('ko');
    check('한국어로 되돌리면 글자와 lang 이 바로 돌아온다', w.$('h-commit').textContent === '메모리 (커밋 차지)' && w.doc.documentElement.getAttribute('lang') === 'ko');
  }

  // 5) i18n-dom.js — data-t 규칙(글자·속성), 표에 없는 키는 키 그대로 + 누락 목록
  {
    const w = makeWorld({});
    await w.PC.t.ready();
    await settle();
    const el = w.doc.createElement('p');
    el.setAttribute('data-t', 'dash.no.such.key');
    el.setAttribute('data-t-aria-label', 'dash.common.close');
    w.doc.body.appendChild(el);
    const n = w.PC.i18nDom.apply(w.doc.body);
    check('apply: data-t 와 data-t-<속성> 을 채운다(표에 없는 키는 키 그대로)', el.textContent === 'dash.no.such.key' && el.getAttribute('aria-label') === '닫기' && n > 100, [el.textContent, el.getAttribute('aria-label'), n]);
    check('표에 없는 키는 PC.t.missing() 에 한 번 적힌다', w.PC.t.missing().indexOf('dash.no.such.key') >= 0);
    const html = read('index.html');
    const keys = new Set();
    const re = /data-t(?:-[a-z-]+)?="([a-z0-9_.]+)"/g;
    let m;
    while ((m = re.exec(html)) !== null) keys.add(m[1]);
    const KO = coreTables(repo).ko;
    const EN = coreTables(repo).en;
    // data-t 요소는 글자만 갖는다(자식 요소가 있으면 textContent 로 지워진다)
    const withKids = [];
    const walkEl = (n) => { if (n.nodeType === 1) { if (n.getAttribute('data-t') && n.children.length > 0) withKids.push(n.id || n.localName); n.children.forEach(walkEl); } };
    walkEl(w.doc.body);
    check('data-t 가 붙은 요소는 자식 요소가 없다(i18n-dom.js 가 글자로 바꿔도 구조가 안 깨진다)', withKids.length === 0, withKids);
    const lost = Array.from(keys).filter((k) => !(k in KO) || !(k in EN));
    check('index.html 의 모든 data-t 키(' + keys.size + '개)가 두 언어 표에 있다', lost.length === 0, lost);
  }

  // 6) 응답 글자 도우미 — errorMessage 순서 · pick · pickList
  {
    const w = makeWorld({});
    await w.PC.t.ready();
    const T = w.PC.t;
    check('errorMessage: 본체가 지금 언어로 푼 message 를 먼저(구체 문구가 코드의 일반 문구에 가려지지 않는다)', T.errorMessage({ code: 'INVALID_REQUEST', message: '예약 시각을 다시 확인해 주세요', message_ko: '예약 시각을 다시 확인해 주세요' }) === '예약 시각을 다시 확인해 주세요');
    check('errorMessage: message 가 없으면(화면이 만든 연결·시간 초과 오류) error.<코드> 키 — 한국어 message_ko 는 쓰지 않는다', T.errorMessage({ code: 'TIMEOUT', message_ko: '응답 없음(옛 칸)' }) === '응답이 없습니다(꺼져 있거나 네트워크 문제)');
    check('errorMessage: 알 수 없는 코드는 코드 그대로, 빈 값은 "알 수 없는 오류"', T.errorMessage({ code: 'XYZ' }) === 'XYZ' && T.errorMessage(null) === '알 수 없는 오류');
    check('pick: 언어 중립 이름 → 옛 _ko → 빈 글자', T.pick({ text: 'a', text_ko: 'b' }, 'text') === 'a' && T.pick({ text_ko: 'b' }, 'text') === 'b' && T.pick({}, 'text') === '' && T.pick(null, 'text') === '');
    check('pickList: 배열 칸만 받는다', T.pickList({ behavior: ['a'] }, 'behavior').length === 1 && T.pickList({ behavior_ko: ['x', 'y'] }, 'behavior').length === 2 && T.pickList({ behavior: 'str' }, 'behavior').length === 0);
    await w.setLang('en');
    check('영어: errorMessage 가 error.<코드> 영어 문구', T.errorMessage({ code: 'TIMEOUT' }) === 'No response (the PC may be off, or there is a network problem)');
  }

  console.log('NODE-RESULT pass=' + passed + ' fail=' + failed);
  process.exit(failed === 0 ? 0 : 1);
}

main().catch((e) => { console.log('FAIL 시험 자체가 예외로 멈춤 :: ' + (e && e.stack ? e.stack : e)); console.log('NODE-RESULT pass=' + passed + ' fail=' + (failed + 1)); process.exit(1); });
