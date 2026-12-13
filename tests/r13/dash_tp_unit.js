'use strict';
/* 대시보드 설정 탭의 새 칸 둘(R13 T-P) — ① "Windows 설정 점검"(설정 키 settings_drift_watch 켬·끔) ② "문서"(면책·개인정보·이용 조건·오픈소스 고지를 읽기 전용 대화상자로)의
   브리지 없는 자기 시험. 앱을 띄우지 않는다(node 만, 외부 패키지 없음). 진짜 index.html 모양(tests/r3/dash_dom_shim.js) 위에서 진짜 settings.js·docs.js 를 돌리고,
   본체 명령(config.get/set · diagnostics.capabilities · docs.get)은 가짜 브리지가 답한다. 문구 표는 본체 소스의 진짜 표(tests/r13/dash_i18n_shim.js).

     node tests/r13/dash_tp_unit.js <저장소 경로> [docs.js 대신 쓸 파일 — 음성 대조군]

   대화상자 규칙(오버레이 클릭 흡수 함정 — 개발 규칙 문서의 오버레이 항목): 열 때 body 에 생기고, 닫으면(단추·Esc) DOM 에서 빠진다 —
   닫힌 뒤 문서에 대화상자 노드·덮개가 하나도 없어야 한다. 종료 코드: 0 = 모두 통과. */
const fs = require('fs');
const path = require('path');
const vm = require('vm');
const { Document, buildFromHtml } = require('../r3/dash_dom_shim.js');
const { tableReply, coreTables, scan } = require('./dash_i18n_shim.js');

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
const read = (f) => fs.readFileSync(path.join(ui, f), 'utf8');
const KEY = 'settings_drift_watch';

/** 진짜 문서 글을 흉내 낸 가짜 응답(언어별) — 마크다운 표기 없는 일반 글. 일부러 마크업 모양 글자를 넣어 "글자로만" 들어가는지 본다. */
const DOC_TEXT = {
  // R13 T-F 13: "숫자. " 로 시작하는 줄(번호 제목)만 굵게 — "3.1415 …"·"• 1. …"·줄 가운데의 "1. " 은 일반 글
  ko: (doc) => '문서 ' + doc + ' 본문\n\n1. 총칙\n• 첫째 <b>굵게</b> 아님\n둘째 줄 1. 가운데\n3.1415 숫자 줄\n10. 열 번째 제목\n마지막',
  en: (doc) => 'Document ' + doc + ' text\n\n1. In one line\n• First <b>not bold</b>\nSecond line 1. middle\n3.1415 a number line\n10. Tenth heading\nLast',
};

function entry(key, value, state) {
  return { key: key, value: value, is_default: state === null, consumer: 'winset_engine', updated_at_ms: 1, state: state, applied_at_ms: state === 'applied' ? 1 : null };
}

function makeWorld(core, opts) {
  const o = opts || {};
  const lang = { now: 'ko' };
  const doc = new Document();
  buildFromHtml(doc, read('index.html'));
  const clock = { t: 1000 };
  const sandbox = { document: doc, setTimeout: (fn, ms) => { clock.t += o.fakeClock ? (ms || 0) : 0; fn(); return 1; }, clearTimeout: () => {} };
  if (o.fakeClock) sandbox.Date = { now: () => clock.t }; // 5초 적용 대기 시험: 기다림(setTimeout)이 가짜 시계를 앞으로 보낸다
  sandbox.console = { log: () => {}, error: () => {}, warn: () => {} };
  sandbox.window = sandbox;
  vm.createContext(sandbox);
  const calls = [];
  const pending = []; // 보류한 docs.get 응답 [{resolve, reject, args}]
  sandbox.PC = {
    format: { clockTime: () => '12:00', dateTime: () => '11월 19일 12:00' },
    main: { show: () => {} },
    bridge: {
      connected: true, on: () => {},
      call: (cmd, args) => {
        if (cmd === 'i18n.table') return Promise.resolve(tableReply(repo, lang.now));
        calls.push({ cmd: cmd, args: args === undefined ? undefined : JSON.parse(JSON.stringify(args)) });
        if (cmd === 'docs.get' && o.holdDocs) return new Promise((resolve, reject) => { pending.push({ resolve: resolve, reject: reject, args: args }); });
        return new Promise((resolve, reject) => {
          const fn = core[cmd];
          if (!fn) return reject({ code: 'UNSUPPORTED_TYPE', message_ko: '지원하지 않는 요청입니다' });
          try { resolve(fn(args, lang.now)); } catch (e) { reject(e); }
        });
      },
    },
  };
  ['dom.js', 'winset-text.js', 'i18n-dom.js', 'settings.js'].forEach((f) => new vm.Script(read(f), { filename: f }).runInContext(sandbox));
  const docsSrc = override ? fs.readFileSync(override, 'utf8') : read('docs.js');
  new vm.Script(docsSrc, { filename: 'docs.js' }).runInContext(sandbox);
  sandbox.PC.settings.start();
  const setLang = async (l) => { lang.now = l; await sandbox.PC.t.load(); await settle(); };
  const dialogs = () => doc.querySelectorAll('dialog');
  return { doc, PC: sandbox.PC, calls, pending, setLang, dialogs, $: (id) => doc.getElementById(id), lang };
}

function baseCore(values) {
  const core = { v: Object.assign({}, values || {}) };
  const dflt = { capture_exclude: '1', presentation_mode: 'off', presentation_apps: '[]', bar_show_disk: '0', calendar_google_enabled: '0', update_check_enabled: '1', bar_shape: 'pill', bar_monitor: 'primary', [KEY]: '1' };
  core['config.get'] = (a) => {
    const keys = a && a.keys ? a.keys : Object.keys(dflt);
    return { entries: keys.map((k) => entry(k, k in core.v ? core.v[k] : dflt[k], k in core.v ? 'applied' : null)) };
  };
  core['config.set'] = (a) => {
    core.v[a.key] = a.value;
    return { entry: entry(a.key, a.value, 'applied') };
  };
  core['diagnostics.capabilities'] = () => ({ capabilities: [], runtime: { safe_mode: { active: false }, safe_mode_this_run: false } });
  core['docs.get'] = (a, lang) => ({ doc: a.doc, lang: a.doc === 'notices' ? 'ko' : lang, text: DOC_TEXT[a.doc === 'notices' ? 'ko' : lang](a.doc) });
  return core;
}

function change(el, checked) {
  if (checked !== undefined) el.checked = checked;
  el.dispatchEvent({ type: 'change', target: el });
}

const text = (w, id) => w.$(id).textContent;

async function main() {
  const html = read('index.html');
  const tables = coreTables(repo);
  const T = (k, l) => (tables[l || 'ko'][k]);
  const stripCode = (src) => src.replace(/\/\*[\s\S]*?\*\//g, '').replace(/\/\/.*$/gm, '').replace(/<!--[\s\S]*?-->/g, '');
  const docsJs = override ? fs.readFileSync(override, 'utf8') : read('docs.js');
  const settingsJs = read('settings.js');

  // 0) 정적: 칸·단추 id, 키 12개, 한글 글자 0(주석 제외), innerHTML 0, 스크립트 순서, 에셋 등록, 대화상자 CSS(덮개 없음)
  check('index.html: 점검 칸의 체크 상자·상태 줄(data-key=' + KEY + ')', /id="in-settings_drift_watch"/.test(html) && /id="st-settings_drift_watch"/.test(html) && html.includes('data-key="' + KEY + '"'));
  check('index.html: 문서 칸의 단추 5개(R-044 라이선스 포함)', ['disclaimer', 'privacy', 'terms', 'notices', 'license'].every((d) => html.includes('id="doc-' + d + '" data-doc="' + d + '"')));
  const dataT = Array.from(html.matchAll(/data-t="(dash\.settings\.(?:drift|docs)_[a-z_]+)"/g)).map((m) => m[1]);
  check('새 칸의 문구 키가 모두 표에 있다(한·영)', dataT.length >= 10 && dataT.every((k) => T(k, 'ko') && T(k, 'en')), dataT);
  ['drift_title', 'drift_label', 'drift_hint', 'docs_title', 'docs_hint', 'docs_disclaimer', 'docs_privacy', 'docs_terms', 'docs_notices', 'docs_license', 'docs_failed', 'docs_body_label']
    .forEach((k) => check('표: dash.settings.' + k + ' 한·영 모두 있고 큰따옴표·역슬래시 없음',
      !!T('dash.settings.' + k, 'ko') && !!T('dash.settings.' + k, 'en') && !/["\\]/.test(T('dash.settings.' + k, 'ko') + T('dash.settings.' + k, 'en'))));
  check('점검 설명 문구 = 지시한 글자', T('dash.settings.drift_hint', 'ko') === 'Windows 업데이트 등으로 pcdeck 이 바꾼 내 계정 설정이 원래대로 돌아가면 막대에 알립니다. 자동으로 다시 적용하지 않습니다.'
    && T('dash.settings.drift_label', 'ko') === '원래대로 돌아간 설정 알림' && T('dash.settings.drift_label', 'en') === 'Notify me when settings change back'
    && !/put back|puts back|되돌려진|되돌려/.test(T('dash.settings.drift_hint', 'en') + T('dash.settings.drift_hint', 'ko') + T('dash.settings.drift_label', 'en') + T('dash.settings.drift_label', 'ko')));
  check('docs.js 에 한글 글자가 없다(전부 문구 표 키 — 주석 제외)', !/[가-힣]/.test(stripCode(docsJs)));
  check('docs.js 는 innerHTML·insertAdjacentHTML·eval 을 쓰지 않는다(textContent 만)', !/innerHTML|insertAdjacentHTML|outerHTML|\beval\(|new Function/.test(docsJs));
  check('index.html: docs.js 는 settings.js 뒤에 한 번', (html.match(/<script src="docs\.js"><\/script>/g) || []).length === 1 && html.indexOf('<script src="docs.js">') > html.indexOf('<script src="settings.js">'));
  const assets = fs.readFileSync(path.join(repo, 'crates', 'pcdeck', 'src', 'dashboard', 'assets.rs'), 'utf8');
  check('assets.rs 에 docs.js 가 실려 있다(실행 파일에 포함)', assets.includes('asset!("/docs.js", JS, "docs.js")'));
  const css = read('style.css');
  const docCss = css.slice(css.indexOf('dialog.doc-dialog'), css.indexOf('dialog.doc-dialog') + 1200);
  check('CSS: 문서 대화상자는 표준 dialog — 화면 전체 덮개(fixed·inset)를 만들지 않는다', css.includes('dialog.doc-dialog') && !/position:\s*fixed|inset:\s*0/.test(docCss), docCss.slice(0, 200));
  check('settings.js 가 ' + KEY + ' 를 설정 키 목록에 가진다', settingsJs.includes("'" + KEY + "'") && settingsJs.includes('in-' + KEY));

  // 1) 점검 칸: 기본 켬 + "기본값: 켬" 흐린 줄, 영어 판, 켬·끔 → config.set
  let core = baseCore();
  let w = makeWorld(core);
  await w.setLang('ko');
  await w.PC.settings.refresh();
  await settle();
  check('점검 칸: 기본 켬(체크됨)', w.$('in-' + KEY).checked === true);
  check('점검 칸: 기본값 줄 = "기본값: 켬"', text(w, 'st-' + KEY) === '기본값: 켬', text(w, 'st-' + KEY));
  check('점검 칸: 제목·라벨·설명이 한국어 표 글자', text(w, 'h-drift-watch') === T('dash.settings.drift_title') && w.$('card-drift-watch').querySelector('.hint').textContent === T('dash.settings.drift_hint'));
  await w.setLang('en');
  await w.PC.settings.refresh();
  await settle();
  check('점검 칸(영어): 기본값 줄 = "Default: on"', text(w, 'st-' + KEY) === 'Default: on', text(w, 'st-' + KEY));
  check('점검 칸(영어): 제목 = ' + T('dash.settings.drift_title', 'en'), text(w, 'h-drift-watch') === T('dash.settings.drift_title', 'en'), text(w, 'h-drift-watch'));
  const sc = scan(w.doc, { englishMode: true });
  check('영어 화면: 키 꼴 글자 0 · 한글 0(새 칸 안)', sc.keyLike.filter((x) => /drift|doc/.test(x.where)).length === 0 && sc.hangul.filter((x) => /drift|doc/.test(x.where)).length === 0, [sc.keyLike, sc.hangul]);
  check('PC.t.missing() 0', (w.PC.t.missing ? w.PC.t.missing() : []).length === 0, w.PC.t.missing && w.PC.t.missing());
  await w.setLang('ko');

  change(w.$('in-' + KEY), false);
  await settle();
  let sets = w.calls.filter((c) => c.cmd === 'config.set' && c.args.key === KEY);
  check('끄면 config.set ' + KEY + '="0" 한 번', sets.length === 1 && sets[0].args.value === '0', sets);
  check('끈 뒤 상태 = "적용됨(시각)" 글자', text(w, 'st-' + KEY).startsWith('적용됨') && w.$('st-' + KEY).className.includes('applied'), text(w, 'st-' + KEY));
  change(w.$('in-' + KEY), true);
  await settle();
  sets = w.calls.filter((c) => c.cmd === 'config.set' && c.args.key === KEY);
  check('켜면 config.set ' + KEY + '="1"', sets.length === 2 && sets[1].args.value === '1', sets);
  // 저장된 끔 값이 화면에 비친다
  core = baseCore({ [KEY]: '0' });
  w = makeWorld(core);
  await w.setLang('ko');
  await w.PC.settings.refresh();
  await settle();
  check('저장된 값 0 → 체크 풀림', w.$('in-' + KEY).checked === false);
  // 저장이 5초 안에 적용되지 않으면 "적용되지 않았습니다 — 진단 열기" (다른 칸과 같은 규칙)
  core = baseCore();
  core['config.set'] = (a) => { core.v[a.key] = a.value; return { entry: entry(a.key, a.value, 'pending') }; };
  core['config.get'] = (a) => ({ entries: (a && a.keys ? a.keys : [KEY]).map((k) => entry(k, core.v[k] || '1', 'pending')) });
  w = makeWorld(core, { fakeClock: true });
  await w.setLang('ko');
  w.$('in-' + KEY).checked = true;
  change(w.$('in-' + KEY), false);
  for (let i = 0; i < 8; i += 1) await settle();
  check('끝내 적용되지 않으면 "적용되지 않았습니다" + 진단 열기 단추', text(w, 'st-' + KEY).startsWith('적용되지 않았습니다') && w.$('st-' + KEY).querySelector('button') !== null, text(w, 'st-' + KEY));

  // 2) 문서 칸(한국어): 단추 5개 라벨
  core = baseCore();
  w = makeWorld(core);
  await w.setLang('ko');
  const LABEL = { disclaimer: '면책', privacy: '개인정보', terms: '이용 조건', notices: '오픈소스 고지', license: '라이선스 (GPL-3.0)' };
  Object.keys(LABEL).forEach((d) => check('문서 단추(ko): ' + d + ' = ' + LABEL[d], text(w, 'doc-' + d) === LABEL[d], text(w, 'doc-' + d)));
  check('문서 칸 제목·안내 글(ko)', text(w, 'h-docs') === '문서' && w.$('card-docs').querySelector('.hint').textContent === T('dash.settings.docs_hint'));
  check('시작 때 대화상자 요소가 문서에 없다', w.dialogs().length === 0);

  // 3) 한 문서 열기: 대화상자 하나(모달) · 제목 = 단추 글자 · docs.get {doc} · 본문은 글자로만
  w.$('doc-privacy').focus();
  w.$('doc-privacy').click();
  check('열면 대화상자가 하나 생긴다(showModal)', w.dialogs().length === 1 && w.dialogs()[0].open === true && w.dialogs()[0].modal === true);
  check('열자마자 docs.get {doc:"privacy"} 를 부른다', w.calls.some((c) => c.cmd === 'docs.get' && c.args.doc === 'privacy' && Object.keys(c.args).length === 1), w.calls);
  check('대화상자 제목 = "개인정보"', w.dialogs()[0].querySelector('h2').textContent === '개인정보', w.dialogs()[0].querySelector('h2').textContent);
  check('대화상자는 aria-modal·aria-labelledby 를 가진다', w.dialogs()[0].getAttribute('aria-modal') === 'true' && w.dialogs()[0].getAttribute('aria-labelledby') === 'doc-dlg-title');
  await settle();
  let body = w.$('doc-text');
  check('본문 = 응답 글 그대로(줄바꿈 포함)', body.textContent === DOC_TEXT.ko('privacy'), body.textContent);
  const strongs = (el) => el.querySelectorAll('strong').map((s) => s.textContent);
  check('번호 제목 줄("1. 총칙"·"10. 열 번째 제목")만 굵게 — 일반 글(3.1415·가운데 "1. "·• 목록)은 그대로 · 마크업 모양 글자는 글자로 남는다',
    JSON.stringify(strongs(body)) === JSON.stringify(['1. 총칙', '10. 열 번째 제목']) && body.textContent.includes('<b>굵게</b>') && body.querySelectorAll('b').length === 0, strongs(body));
  check('마크업 모양 글자(<b>)는 글자로만 — 자식 요소는 번호 제목의 strong 뿐(R13 T-F 13)', body.children.length === 2 && body.children.every((c) => c.localName === 'strong') && body.textContent.includes('<b>굵게</b>'));
  check('본문 칸은 스크롤 영역으로 읽힌다(tabindex 0 · role region · 이름)', body.getAttribute('tabindex') === '0' && body.getAttribute('role') === 'region' && body.getAttribute('aria-label') === T('dash.settings.docs_body_label'));
  check('초점은 [닫기]', w.doc.activeElement === w.$('doc-close') && text(w, 'doc-close') === '닫기');

  // 4) [닫기] → DOM 에서 빠짐, 초점이 연 단추로
  w.$('doc-close').click();
  check('[닫기] → 대화상자가 문서에서 사라진다(껍데기 없음)', w.dialogs().length === 0 && w.doc.querySelectorAll('dialog').length === 0 && w.$('doc-dialog') === null && w.$('doc-text') === null);
  check('닫으면 초점이 연 단추로 돌아간다', w.doc.activeElement === w.$('doc-privacy'));
  check('닫힌 뒤 PC.docs.isOpen() = false · 몸체에 남은 노드 0', w.PC.docs.isOpen() === false && w.doc.body.children.every((c) => c.localName !== 'dialog'));

  // 5) 다섯 가지 길: 다섯 문서 모두(라이선스 포함) · 오픈소스 고지는 언어와 무관한 글 · Esc(cancel) 닫기 · 닫을 때 또 닫아도 무해
  for (const d of Object.keys(LABEL)) {
    w.$('doc-' + d).click();
    await settle();
    check('열기(' + d + '): 제목 = ' + LABEL[d] + ' · 본문 = ' + (d === 'notices' ? '고지(한국어 한 벌)' : '그 문서'), w.dialogs().length === 1 && w.dialogs()[0].querySelector('h2').textContent === LABEL[d]
      && w.$('doc-text').textContent === DOC_TEXT.ko(d), w.$('doc-text').textContent);
    let prevented = false;
    w.dialogs()[0].dispatchEvent({ type: 'cancel', preventDefault() { prevented = true; } });
    check('Esc(' + d + ') → 닫힘(기본 동작은 막고 우리가 DOM 에서 뺀다)', prevented && w.dialogs().length === 0);
  }
  w.PC.docs.close();
  check('닫혀 있을 때 close() 는 무해', w.dialogs().length === 0);

  // 6) 열려 있을 때 다른 문서 → 대화상자는 늘 하나(앞 것은 DOM 에서 빠진다)
  w.$('doc-terms').click();
  w.$('doc-disclaimer').click();
  await settle();
  check('연달아 열어도 대화상자는 하나 — 마지막 문서', w.dialogs().length === 1 && w.dialogs()[0].querySelector('h2').textContent === '면책' && w.PC.docs.state.doc === 'disclaimer');
  w.PC.docs.close();

  // 7) 실패: 오류 문구가 본문에 · 닫기는 그대로
  core = baseCore();
  core['docs.get'] = () => { throw { code: 'INTERNAL', message: '읽지 못했습니다' }; };
  w = makeWorld(core);
  await w.setLang('ko');
  w.$('doc-notices').click();
  await settle();
  check('실패하면 본문에 "문서를 불러오지 못했습니다 — …"', w.$('doc-text').textContent === '문서를 불러오지 못했습니다 — 읽지 못했습니다', w.$('doc-text').textContent);
  w.$('doc-close').click();
  check('실패 뒤에도 [닫기] 로 DOM 에서 빠진다', w.dialogs().length === 0);

  // 8) 늦은 응답: 응답이 오기 전에 닫으면 그 응답은 버린다(대화상자가 다시 생기지 않는다) · 다른 문서로 바꾸면 앞 문서 응답이 뒤 문서 본문을 덮지 않는다
  core = baseCore();
  w = makeWorld(core, { holdDocs: true });
  await w.setLang('ko');
  w.$('doc-privacy').click();
  check('응답 전: 본문 = "불러오는 중…"', w.$('doc-text').textContent === '불러오는 중…', w.$('doc-text').textContent);
  w.$('doc-close').click();
  w.pending[0].resolve(core['docs.get']({ doc: 'privacy' }, 'ko'));
  await settle();
  check('닫은 뒤 늦게 온 응답은 무시한다(대화상자가 다시 생기지 않는다)', w.dialogs().length === 0 && w.$('doc-text') === null);
  w.$('doc-terms').click();
  w.$('doc-notices').click();
  w.pending[2].resolve(core['docs.get']({ doc: 'notices' }, 'ko'));
  w.pending[1].resolve(core['docs.get']({ doc: 'terms' }, 'ko')); // 앞 문서 응답이 나중에 온다
  await settle();
  check('앞 문서의 늦은 응답이 뒤 문서 본문을 덮지 않는다', w.$('doc-text').textContent === DOC_TEXT.ko('notices'), w.$('doc-text').textContent);
  w.PC.docs.close();

  // 9) 영어: 라벨·제목·불러오는 중·실패 문구가 영어, 키 꼴·한글 0, 본문은 영어 판 글
  core = baseCore();
  w = makeWorld(core, { holdDocs: true });
  await w.setLang('en');
  const EN = { disclaimer: 'Disclaimer', privacy: 'Privacy', terms: 'Terms of use', notices: 'Open-source notices', license: 'License (GPL-3.0)' };
  Object.keys(EN).forEach((d) => check('문서 단추(en): ' + d + ' = ' + EN[d], text(w, 'doc-' + d) === EN[d], text(w, 'doc-' + d)));
  w.$('doc-terms').click();
  check('영어 대화상자: 제목 "Terms of use" · 본문 "Loading…"', w.dialogs()[0].querySelector('h2').textContent === 'Terms of use' && w.$('doc-text').textContent === 'Loading…', w.$('doc-text').textContent);
  w.pending[0].resolve(core['docs.get']({ doc: 'terms' }, 'en'));
  await settle();
  check('영어 본문 = 영어 판 글', w.$('doc-text').textContent === DOC_TEXT.en('terms'), w.$('doc-text').textContent);
  check('영어 대화상자의 이름 붙은 영역·단추 글자가 영어', w.$('doc-text').getAttribute('aria-label') === 'Document text' && text(w, 'doc-close') === 'Close');
  const es = scan(w.doc, { englishMode: true });
  check('영어 화면(대화상자 열림): 새 칸·대화상자의 키 꼴 글자 0 · 한글 0', es.keyLike.filter((x) => /drift|doc/.test(x.where)).length === 0 && es.hangul.filter((x) => /drift|doc/.test(x.where)).length === 0, [es.keyLike.slice(0, 3), es.hangul.slice(0, 3)]);
  w.$('doc-close').click();
  core = baseCore();
  core['docs.get'] = () => { throw { code: 'INTERNAL', message: 'read failed' }; };
  w = makeWorld(core);
  await w.setLang('en');
  w.$('doc-privacy').click();
  await settle();
  check('영어 실패 문구 = "Could not load the document — read failed"', w.$('doc-text').textContent === 'Could not load the document — read failed', w.$('doc-text').textContent);
  check('PC.t.missing() 0(영어 흐름 전체)', (w.PC.t.missing ? w.PC.t.missing() : []).length === 0, w.PC.t.missing && w.PC.t.missing());

  console.log('\n통과 ' + passed + ' · 실패 ' + failed);
  process.exit(failed === 0 ? 0 : 1);
}

main().catch((e) => { console.log('FAIL 시험이 예외로 끝남 :: ' + (e && e.stack ? e.stack : e)); process.exit(1); });
