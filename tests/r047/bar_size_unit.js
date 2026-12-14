'use strict';
/* 대시보드 설정 탭 "막대 크기·위치" 칸(R-047 — ui/dashboard/settings.js 의 bar_width_dip·bar_height_dip·bar_center_permille 보기와
   [기본 크기·위치로] 단추)의 브리지 없는 자기 시험. 앱을 띄우지 않는다(node 만, 외부 패키지 없음). 진짜 index.html 모양
   (tests/r3/dash_dom_shim.js) 위에서 진짜 settings.js 를 돌리고, 본체 명령(config.get/set · diagnostics.capabilities)은 가짜 브리지가 답한다.

     node tests/r047/bar_size_unit.js <저장소 경로> [settings.js 대신 쓸 파일 — 음성 대조군]

   종료 코드: 0 = 모두 통과. */
const fs = require('fs');
const path = require('path');
const vm = require('vm');
const { Document, buildFromHtml } = require('../r3/dash_dom_shim.js');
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

const settle = async () => { for (let i = 0; i < 40; i += 1) await new Promise((r) => setImmediate(r)); };
const SIZE_KEYS = ['bar_width_dip', 'bar_height_dip', 'bar_center_permille'];
const DEFAULTS = { bar_width_dip: '360', bar_height_dip: '28', bar_center_permille: '500' };

function entry(key, value, state) {
  return { key: key, value: value, is_default: state === null, consumer: 'bar_window', updated_at_ms: 1, state: state, applied_at_ms: state === 'applied' ? 1 : null };
}

/** 가짜 본체. `ackAfter` = config.set 뒤 몇 번째 config.get 에서 적용됨이 되는가(null = 끝내 안 됨). `withSize` = 크기 키를 아는 본체인가. */
function makeCore(values, opts) {
  const o = Object.assign({ ackAfter: 0, withSize: true }, opts || {});
  const v = Object.assign({ bar_shape: 'pill', bar_monitor: 'primary' }, o.withSize ? DEFAULTS : {}, values || {});
  const state = {};
  Object.keys(v).forEach((k) => { state[k] = SIZE_KEYS.includes(k) && v[k] === DEFAULTS[k] ? null : 'applied'; });
  const core = { v: v, state: state, gets: 0, pendingSince: {} };
  core['config.get'] = (a) => {
    const all = ['capture_exclude', 'presentation_mode', 'presentation_apps', 'bar_show_disk', 'bar_shape', 'bar_monitor'].concat(o.withSize ? SIZE_KEYS : []);
    const keys = a && a.keys ? a.keys : all;
    const dflt = { capture_exclude: '1', presentation_mode: 'off', presentation_apps: '[]', bar_show_disk: '0' };
    core.gets += 1;
    Object.keys(core.pendingSince).forEach((k) => {
      if (o.ackAfter !== null && core.gets - core.pendingSince[k] >= o.ackAfter) {
        core.state[k] = 'applied';
        delete core.pendingSince[k];
      }
    });
    return { entries: keys.map((k) => entry(k, k in core.v ? core.v[k] : dflt[k], k in core.state ? core.state[k] : 'applied')) };
  };
  core['config.set'] = (a) => {
    if (!o.withSize && SIZE_KEYS.includes(a.key)) throw { code: 'INVALID_REQUEST', message_ko: '알 수 없는 설정 키입니다' };
    core.v[a.key] = a.value;
    if (o.ackAfter === 0) {
      core.state[a.key] = 'applied';
    } else {
      core.state[a.key] = 'pending';
      core.pendingSince[a.key] = core.gets;
    }
    return { entry: entry(a.key, a.value, core.state[a.key]) };
  };
  core['diagnostics.capabilities'] = () => ({ capabilities: [], runtime: { safe_mode: { active: false }, safe_mode_this_run: false } });
  return core;
}

function makeWorld(core, opts) {
  const o = opts || {};
  const lang = { now: 'ko' };
  const doc = new Document();
  buildFromHtml(doc, fs.readFileSync(path.join(ui, 'index.html'), 'utf8'));
  const sandbox = { document: doc, setTimeout: (fn) => { fn(); return 1; }, clearTimeout: () => {} };
  if (o.fastClock) {
    // ack 기다림(5초)을 시험 안에서 바로 넘기는 시계 — 부를 때마다 1초씩 간다
    let now = 0;
    sandbox.Date = { now: () => { now += 1000; return now; } };
  }
  const consoleUse = [];
  sandbox.console = { log: (...a) => consoleUse.push(a), error: (...a) => consoleUse.push(a), warn: (...a) => consoleUse.push(a) };
  sandbox.window = sandbox;
  vm.createContext(sandbox);
  const calls = [];
  sandbox.PC = {
    format: { clockTime: () => '12:00', dateTime: () => '12월 14일 12:00' },
    main: { show: () => {} },
    bridge: {
      connected: true, on: () => {},
      call: (cmd, args) => {
        if (cmd === 'i18n.table') return Promise.resolve(tableReply(repo, lang.now));
        calls.push({ cmd: cmd, args: args === undefined ? undefined : JSON.parse(JSON.stringify(args)) });
        return new Promise((resolve, reject) => {
          const fn = core[cmd];
          if (!fn) return reject({ code: 'UNSUPPORTED_TYPE', message_ko: '지원하지 않는 요청입니다' });
          try { resolve(fn(args)); } catch (e) { reject(e); }
        });
      },
    },
  };
  ['dom.js', 'winset-text.js', 'i18n-dom.js'].forEach((f) => new vm.Script(fs.readFileSync(path.join(ui, f), 'utf8'), { filename: f }).runInContext(sandbox));
  const src = override ? fs.readFileSync(override, 'utf8') : fs.readFileSync(path.join(ui, 'settings.js'), 'utf8');
  new vm.Script(src, { filename: 'settings.js' }).runInContext(sandbox);
  sandbox.PC.settings.start();
  const setLang = async (l) => { lang.now = l; await sandbox.PC.t.load(); await settle(); };
  return { doc, PC: sandbox.PC, calls, consoleUse, setLang, $: (id) => doc.getElementById(id) };
}

const sets = (w) => w.calls.filter((c) => c.cmd === 'config.set').map((c) => c.args.key + '=' + c.args.value);

async function main() {
  const html = fs.readFileSync(path.join(ui, 'index.html'), 'utf8');
  const js = fs.readFileSync(path.join(ui, 'settings.js'), 'utf8');
  check('index.html: 크기 칸·지금 값 줄·단추·상태 줄이 있다', ['id="h-bar-size"', 'id="bar-size-now"', 'id="btn-bar-size-reset"', 'id="st-bar_size"'].every((x) => html.includes(x)));
  check('단추에 지금 값 줄이 설명으로 걸려 있다(aria-describedby)', /id="btn-bar-size-reset" aria-describedby="bar-size-now"/.test(html));
  check('settings.js 의 기본값 = 코어 기본값(360·28·500)', /bar_width_dip: '360', bar_height_dip: '28', bar_center_permille: '500'/.test(js));
  {
    const defs = fs.readFileSync(path.join(repo, 'crates', 'pcdeck-core', 'src', 'settings', 'defs.rs'), 'utf8');
    const def = (k, d) => new RegExp('key: ' + k + ',\\s*default: "' + d + '"').test(defs);
    check('코어 DEFS 기본 글자와 같다', def('BAR_WIDTH_KEY', '360') && def('BAR_HEIGHT_KEY', '28') && def('BAR_CENTER_KEY', '500'));
  }

  // 1) 바꾼 값: 지금 값 글자 · 단추 켜짐 · 적용됨
  let core = makeCore({ bar_width_dip: '240', bar_height_dip: '20', bar_center_permille: '731' });
  let w = makeWorld(core);
  await w.PC.settings.refresh();
  await settle();
  check('지금 값 = "지금: 폭 240 · 높이 20 (배율 100% 기준 픽셀) · 가로 위치 73%"',
    w.$('bar-size-now').textContent === '지금: 폭 240 · 높이 20 (배율 100% 기준 픽셀) · 가로 위치 73%', w.$('bar-size-now').textContent);
  check('단추 보임·켜짐, 글자 "기본 크기·위치로"', !w.$('btn-bar-size-reset').hidden && !w.$('btn-bar-size-reset').disabled && w.$('btn-bar-size-reset').textContent === '기본 크기·위치로',
    [w.$('btn-bar-size-reset').hidden, w.$('btn-bar-size-reset').disabled, w.$('btn-bar-size-reset').textContent]);
  check('상태 = 적용됨(글자)', w.$('st-bar_size').textContent.startsWith('적용됨') && w.$('st-bar_size').className.includes('applied'), w.$('st-bar_size').textContent);
  check('안내 글이 끌기 방법을 말한다', /끌면 폭/.test(w.doc.getElementById('h-bar-size').parentNode.textContent), w.doc.getElementById('h-bar-size').parentNode.textContent);

  // 2) [기본 크기·위치로] → 세 키를 기본값으로 저장(한 번씩) → 기본값 표시 · 단추 꺼짐
  w.$('btn-bar-size-reset').click();
  await settle();
  check('되돌리기 = config.set 세 키를 기본값으로', JSON.stringify(sets(w)) === JSON.stringify(['bar_width_dip=360', 'bar_height_dip=28', 'bar_center_permille=500']), sets(w));
  check('되돌린 뒤 지금 값에 "기본값"', w.$('bar-size-now').textContent === '지금: 폭 360 · 높이 28 (배율 100% 기준 픽셀) · 가로 위치 50% · 기본값', w.$('bar-size-now').textContent);
  check('되돌린 뒤 단추 꺼짐(되돌릴 것이 없다)', w.$('btn-bar-size-reset').disabled);
  check('되돌린 뒤 상태 = 적용됨', w.$('st-bar_size').textContent.startsWith('적용됨'), w.$('st-bar_size').textContent);
  check('다른 설정은 건드리지 않는다', !sets(w).some((s) => /^bar_shape|^bar_monitor/.test(s)));

  // 3) 한 키만 다르면 그 키만 저장
  core = makeCore({ bar_center_permille: '120' });
  w = makeWorld(core);
  await w.PC.settings.refresh();
  await settle();
  w.$('btn-bar-size-reset').click();
  await settle();
  check('다른 키만 저장(가로 위치 하나)', JSON.stringify(sets(w)) === JSON.stringify(['bar_center_permille=500']), sets(w));

  // 4) 기본값 그대로: 단추 꺼짐, 상태 = "기본값: 폭 360 · 높이 28 · 가운데"
  w = makeWorld(makeCore());
  await w.PC.settings.refresh();
  await settle();
  check('기본값이면 단추 꺼짐', w.$('btn-bar-size-reset').disabled && !w.$('btn-bar-size-reset').hidden);
  check('기본값 상태 글자', w.$('st-bar_size').textContent === '기본값: 폭 360 · 높이 28 · 가운데', w.$('st-bar_size').textContent);
  w.$('btn-bar-size-reset').click();
  await settle();
  check('꺼진 단추는 아무것도 저장하지 않는다', sets(w).length === 0, sets(w));

  // 5) 적용이 늦게 오면 기다렸다가 적용됨, 끝내 안 오면 "적용되지 않았습니다 — 진단 열기"
  core = makeCore({ bar_height_dip: '22' }, { ackAfter: 2 });
  w = makeWorld(core);
  await w.PC.settings.refresh();
  await settle();
  w.$('btn-bar-size-reset').click();
  await settle();
  check('늦은 ack: 기다린 뒤 적용됨', w.$('st-bar_size').textContent.startsWith('적용됨'), w.$('st-bar_size').textContent);
  core = makeCore({ bar_height_dip: '22' }, { ackAfter: null });
  w = makeWorld(core, { fastClock: true });
  await w.PC.settings.refresh();
  await settle();
  w.$('btn-bar-size-reset').click();
  await settle();
  check('ack 없음: "적용되지 않았습니다 — 진단 열기"', /^적용되지 않았습니다/.test(w.$('st-bar_size').textContent) && w.$('st-bar_size').className.includes('failed'), w.$('st-bar_size').textContent);
  await w.PC.settings.refresh();
  await settle();
  check('ack 없음: 주기 갱신이 안내를 지우지 않는다', /^적용되지 않았습니다/.test(w.$('st-bar_size').textContent), w.$('st-bar_size').textContent);

  // 6) 저장 실패(본체 거부) → 사유 표시
  core = makeCore({ bar_width_dip: '300' });
  core['config.set'] = () => { throw { code: 'INVALID_REQUEST', message_ko: '막대 폭은 80 ~ 900 이어야 합니다' }; };
  w = makeWorld(core);
  await w.PC.settings.refresh();
  await settle();
  w.$('btn-bar-size-reset').click();
  await settle();
  check('저장 실패: 상태 = 저장하지 못함 + 사유', w.$('st-bar_size').className.includes('failed') && w.$('st-bar_size').textContent.length > 0, w.$('st-bar_size').textContent);

  // 7) 크기 키를 모르는 옛 본체: "—", 단추 숨김
  w = makeWorld(makeCore({}, { withSize: false }));
  await w.PC.settings.refresh();
  await settle();
  check('옛 본체: 지금 값 "—"·단추 숨김', w.$('bar-size-now').textContent === '—' && w.$('btn-bar-size-reset').hidden, [w.$('bar-size-now').textContent, w.$('btn-bar-size-reset').hidden]);
  check('콘솔을 쓰지 않음', w.consoleUse.length === 0, w.consoleUse);

  // 8) 영어
  {
    const e = makeWorld(makeCore({ bar_width_dip: '240', bar_height_dip: '20', bar_center_permille: '731' }));
    await e.PC.t.ready();
    await e.setLang('en');
    await e.PC.settings.refresh();
    await settle();
    check('영어: 지금 값', e.$('bar-size-now').textContent === 'Now: width 240 · height 20 (pixels at 100% scaling) · horizontal position 73%', e.$('bar-size-now').textContent);
    check('영어: 칸 이름·단추', e.$('h-bar-size').textContent === 'Bar size and position' && e.$('btn-bar-size-reset').textContent === 'Reset size and position',
      [e.$('h-bar-size').textContent, e.$('btn-bar-size-reset').textContent]);
    const r = scan(e.doc, { englishMode: true });
    check('영어: 설정 탭 — 키 꼴 0 · 한글 0', r.keyLike.length === 0 && r.hangul.length === 0, [r.keyLike.slice(0, 2), r.hangul.slice(0, 3)]);
    check('영어: PC.t.missing() 0', e.PC.t.missing().length === 0, e.PC.t.missing());
  }

  console.log('== bar_size_unit: ' + passed + ' PASS / ' + failed + ' FAIL');
  process.exit(failed === 0 ? 0 : 1);
}

main().catch((e) => { console.log('FAIL 예외 ' + (e && e.stack ? e.stack : e)); process.exit(1); });
