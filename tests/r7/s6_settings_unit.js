'use strict';
/* 대시보드 설정 탭 "막대 모양" 칸(R7 S6 — ui/dashboard/settings.js 의 막대 모양 라디오·모니터 고르기)의 브리지 없는 자기 시험.
   앱을 띄우지 않는다(node 만, 외부 패키지 없음). 진짜 index.html 모양(tests/r3/dash_dom_shim.js) 위에서 진짜 settings.js 를 돌리고,
   본체 명령(config.get/set · diagnostics.capabilities · bar.monitors)은 가짜 브리지가 답한다.

     node tests/r7/s6_settings_unit.js <저장소 경로> [settings.js 대신 쓸 파일 — 음성 대조군]

   bar.monitors 는 다리 전용 명령(crates/pcdeck/src/dashboard/monitors.rs, 03 §5.10)이다 — 가짜 응답 키는 그 파일의 키와 대조한다.
   명령이 실패하면(다리가 모르는 옛 본체 등) "목록을 못 읽음" 길(주 모니터만).
   종료 코드: 0 = 모두 통과. */
const fs = require('fs');
const path = require('path');
const vm = require('vm');
const { Document, buildFromHtml } = require('../r3/dash_dom_shim.js');
const { tableReply, coreTables, scan } = require('../r13/dash_i18n_shim.js');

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
const D = (n) => '\\\\.\\DISPLAY' + n; // \\.\DISPLAYn

// 03 F-13·F-14 `[R7 S6]` 문구 (화면 = 03 글자 그대로)
const S = {
  pill: '알약',
  strip: '띠(화면 위 한 줄)',
  shapeHint: '띠를 고르면 최대화한 창이 막대 아래에서 시작합니다. 화면 위쪽 한 줄(배율 100%에서 28픽셀)을 차지합니다.',
  monitorLabel: '막대를 표시할 모니터',
  primary: '주 모니터',
  hideVirtual: '가상 디스플레이 숨기기',
  hideHint: '원격 데스크톱·화면 공유·가상 모니터 프로그램이 만든 디스플레이를 목록에서 숨깁니다.',
  fellBack: '고른 모니터가 지금 연결되어 있지 않아 주 모니터에 표시합니다. 다시 연결되면 그 모니터로 돌아갑니다.',
  listFailed: '모니터 목록을 읽지 못했습니다 — 주 모니터만 고를 수 있습니다.',
  notConnected: ' · 연결 안 됨',
  primarySuffix: ' · 주 모니터',
  virtualSuffix: ' · 가상',
};

function entry(key, value, state) {
  return { key: key, value: value, is_default: state === null, consumer: 'bar_window', updated_at_ms: 1, state: state, applied_at_ms: state === 'applied' ? 1 : null };
}

function makeWorld(core) {
  const lang = { now: 'ko' };
  const doc = new Document();
  buildFromHtml(doc, fs.readFileSync(path.join(ui, 'index.html'), 'utf8'));
  const sandbox = { document: doc, setTimeout: (fn) => { fn(); return 1; }, clearTimeout: () => {} };
  const consoleUse = [];
  sandbox.console = { log: (...a) => consoleUse.push(a), error: (...a) => consoleUse.push(a), warn: (...a) => consoleUse.push(a) };
  sandbox.window = sandbox;
  vm.createContext(sandbox);
  const calls = [];
  sandbox.PC = {
    format: { clockTime: () => '12:00', dateTime: () => '11월 19일 12:00' },
    main: { show: () => {} },
    bridge: {
      connected: true, on: () => {},
      call: (cmd, args) => {
        if (cmd === 'i18n.table') return Promise.resolve(tableReply(repo, lang.now)); // 문구 표(R13) — 시험 명령 목록에는 넣지 않는다
        calls.push({ cmd: cmd, args: args === undefined ? undefined : JSON.parse(JSON.stringify(args)) });
        return new Promise((resolve, reject) => {
          const fn = core[cmd];
          // 가짜 다리에 없는 명령 = UNSUPPORTED_TYPE 거부(명령 실패 길)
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

function baseCore(values) {
  const v = Object.assign({ bar_shape: 'pill', bar_monitor: 'primary' }, values || {});
  const core = { v: v };
  core['config.get'] = (a) => {
    const all = ['capture_exclude', 'presentation_mode', 'presentation_apps', 'bar_show_disk', 'calendar_google_enabled', 'bar_shape', 'bar_monitor'];
    const keys = a && a.keys ? a.keys : all;
    const dflt = { capture_exclude: '1', presentation_mode: 'off', presentation_apps: '[]', bar_show_disk: '0', calendar_google_enabled: '0' };
    return { entries: keys.map((k) => entry(k, k in core.v ? core.v[k] : dflt[k], 'applied')) };
  };
  core['config.set'] = (a) => {
    core.v[a.key] = a.value;
    return { entry: entry(a.key, a.value, 'applied') };
  };
  core['diagnostics.capabilities'] = () => ({ capabilities: [], runtime: { safe_mode: { active: false }, safe_mode_this_run: false } });
  return core;
}

const options = (sel) => sel.children.map((o) => ({ value: o.value || o.getAttribute('value'), text: o.textContent }));
function change(el, checked) {
  if (checked !== undefined) el.checked = checked;
  el.dispatchEvent({ type: 'change', target: el });
}

async function main() {
  const html = fs.readFileSync(path.join(ui, 'index.html'), 'utf8');
  const js = fs.readFileSync(path.join(ui, 'settings.js'), 'utf8');
  const doc03 = fs.readFileSync(path.join(repo, 'docs', 'plan', '03-features.md'), 'utf8');
  const s6 = doc03.split('`[R7 S6]`').slice(1).join(' ');

  // 0) 문구 = 03 `[R7 S6]` 줄 글자 그대로, 화면(html/js)에도 그 글자
  // (R13) 화면 글자는 문구 표(본체 소스 코어 표)에 있고, index.html 은 키(data-t)만 가진다 — 표의 한국어 문구 = 03 글자
  const KO_TABLE = Object.values(coreTables(repo).ko);
  for (const [k, t] of Object.entries(S)) {
    const parts = t.split(' · ').map((x) => x.trim()).filter(Boolean);
    const onScreen = KO_TABLE.some((v) => v === t.trim() || parts.indexOf(v) >= 0);
    check('문구 03·화면(문구 표) 일치: ' + k, s6.includes(t.trim()) && onScreen, t);
  }
  const stripCode = (src) => src.replace(/\/\*[\s\S]*?\*\//g, '').replace(/\/\/.*$/gm, '').replace(/<!--[\s\S]*?-->/g, '');
  check('index.html·settings.js 에 한글 글자가 없다(전부 문구 표 키 — 주석 제외)', !/[가-힣]/.test(stripCode(html)) && !/[가-힣]/.test(stripCode(js)));
  check('settings.js 는 innerHTML·insertAdjacentHTML 을 쓰지 않는다(textContent 만)', !/innerHTML|insertAdjacentHTML|outerHTML/.test(js));
  check('"가상 디스플레이 숨기기" 기본 켬(checked 속성)', /id="bar-hide-virtual" checked/.test(html));

  // 1) bar.monitors 가 실패할 때: 주 모니터만 + 안내, 알약이 골라져 있음
  let core = baseCore();
  let w = makeWorld(core);
  w.$('bar-hide-virtual').checked = true; // shim 은 boolean 속성 checked 를 옮기지 않는다 — 위에서 HTML 로 따로 확인
  await w.PC.settings.refresh();
  await settle();
  check('목록 못 읽음: 선택지 = "주 모니터" 하나', JSON.stringify(options(w.$('in-bar_monitor'))) === JSON.stringify([{ value: 'primary', text: S.primary }]),
    options(w.$('in-bar_monitor')));
  check('목록 못 읽음: 안내 = ' + S.listFailed, w.$('bar-monitor-note').textContent === S.listFailed, w.$('bar-monitor-note').textContent);
  check('저장된 모양 pill → "알약" 칸 골라짐', w.$('in-bar_shape-pill').checked && !w.$('in-bar_shape-strip').checked);
  check('저장된 모양 상태 = 적용됨(글자)', w.$('st-bar_shape').textContent.startsWith('적용됨'), w.$('st-bar_shape').textContent);
  await w.PC.settings.refresh();
  await w.PC.settings.refresh();
  await settle();
  check('본체가 bar.monitors 를 모르면(UNSUPPORTED_TYPE) 한 번만 묻는다(5초 갱신마다 다시 묻지 않음)',
    w.calls.filter((c) => c.cmd === 'bar.monitors').length === 1 && w.$('bar-monitor-note').textContent === S.listFailed,
    w.calls.filter((c) => c.cmd === 'bar.monitors').length);

  // 2) 띠 고르기 → config.set bar_shape=strip → ack 표시
  change(w.$('in-bar_shape-strip'), true);
  await settle();
  const setShape = w.calls.filter((c) => c.cmd === 'config.set' && c.args.key === 'bar_shape');
  check('띠 고르면 config.set bar_shape=strip 한 번', setShape.length === 1 && setShape[0].args.value === 'strip', setShape);
  check('띠 저장 뒤 "적용됨"(색만이 아니라 글자)', w.$('st-bar_shape').textContent.startsWith('적용됨') && w.$('st-bar_shape').className.includes('applied'));

  // 3) 목록이 있을 때: 가상 숨김 켬 → 가상 빠짐, 끔 → 보임(" · 가상")
  core = baseCore();
  core['bar.monitors'] = () => ({
    monitors: [
      { id: D(1), number: 1, width: 1920, height: 1080, primary: true, virtual: false },
      { id: D(2), number: 2, width: 2560, height: 1440, primary: false, virtual: false },
      { id: D(5), number: 5, width: 1920, height: 1080, primary: false, virtual: true },
    ],
    current: D(1), chosen: 'primary', fell_back: false,
  });
  // 가짜 다리 응답 모양 = 실제 다리(crates/pcdeck/src/dashboard/monitors.rs 의 entry()·value() 가 싣는 키)
  {
    const rs = fs.readFileSync(path.join(repo, 'crates', 'pcdeck', 'src', 'dashboard', 'monitors.rs'), 'utf8');
    const keysIn = (fn) => {
      const body = rs.slice(rs.indexOf('fn ' + fn + '('), rs.indexOf('\n}\n', rs.indexOf('fn ' + fn + '(')));
      return Array.from(body.matchAll(/\("([a-z_]+)", /g)).map((m) => m[1]).sort();
    };
    const fakeBody = core['bar.monitors']();
    check('가짜 응답 키 = 실제 다리 value() 키', JSON.stringify(Object.keys(fakeBody).sort()) === JSON.stringify(keysIn('value')), keysIn('value'));
    check('가짜 모니터 항목 키 = 실제 다리 entry() 키', JSON.stringify(Object.keys(fakeBody.monitors[0]).sort()) === JSON.stringify(keysIn('entry')), keysIn('entry'));
  }
  w = makeWorld(core);
  w.$('bar-hide-virtual').checked = true;
  await w.PC.settings.refresh();
  await settle();
  let opts = options(w.$('in-bar_monitor'));
  check('목록: 주 모니터 + 디스플레이 1·2 (가상 5 숨김)', JSON.stringify(opts.map((o) => o.text)) === JSON.stringify([
    S.primary, '디스플레이 1 · 1920×1080' + S.primarySuffix, '디스플레이 2 · 2560×1440']), opts);
  check('목록: 값 = 장치 이름', opts[2].value === D(2));
  check('목록 있음·고른 것 있음: 안내 없음', w.$('bar-monitor-note').textContent === '');
  change(w.$('bar-hide-virtual'), false);
  opts = options(w.$('in-bar_monitor'));
  check('가상 숨기기 끔 → "디스플레이 5 · 1920×1080 · 가상" 보임', opts.some((o) => o.text === '디스플레이 5 · 1920×1080' + S.virtualSuffix), opts);

  // R-045 G10(14): 5초 갱신은 모니터 고르기 칸을 값이 바뀔 때만, 그리고 사용자가 그 칸에 있지 않을 때만 다시 그린다
  // (선택지를 지우고 다시 만들면 펼쳐 둔 목록이 닫히거나 강조가 저장값으로 되돌아간다)
  {
    const sel = w.$('in-bar_monitor');
    const before = sel.children.slice();
    await w.PC.settings.refresh();
    await settle();
    check('(R-045 14) 목록·저장값이 같으면 선택지 요소를 다시 만들지 않는다', sel.children.length === before.length && sel.children.every((o, i) => o === before[i]), options(sel));
    const orig = core['bar.monitors'];
    core['bar.monitors'] = () => {
      const r = orig();
      r.monitors.push({ id: D(3), number: 3, width: 1280, height: 1024, primary: false, virtual: false });
      return r;
    };
    sel.focus();
    await w.PC.settings.refresh();
    await settle();
    check('(R-045 14) 사용자가 고르기 칸에 있는 동안은 목록이 바뀌어도 다시 그리지 않는다', sel.children.length === before.length && sel.children.every((o, i) => o === before[i]), options(sel));
    w.doc.activeElement = w.doc.body;
    await w.PC.settings.refresh();
    await settle();
    check('(R-045 14) 칸을 떠난 뒤 갱신에서 바뀐 목록이 보인다', options(sel).some((o) => o.value === D(3)) && sel.value === 'primary', options(sel));
    core['bar.monitors'] = orig;
    await w.PC.settings.refresh();
    await settle();
  }

  // 4) 모니터 고르기 → config.set bar_monitor=\\.\DISPLAY2
  w.$('in-bar_monitor').value = D(2);
  change(w.$('in-bar_monitor'));
  await settle();
  const setMon = w.calls.filter((c) => c.cmd === 'config.set' && c.args.key === 'bar_monitor');
  check('고르면 config.set bar_monitor = 장치 이름', setMon.length === 1 && setMon[0].args.value === D(2), setMon);
  check('모니터 저장 뒤 "적용됨"', w.$('st-bar_monitor').textContent.startsWith('적용됨'), w.$('st-bar_monitor').textContent);

  // 5) 저장된 모니터가 지금 없음 → "디스플레이 7 · 연결 안 됨" + 주 모니터에 표시 안내
  core.v.bar_monitor = D(7);
  w = makeWorld(core);
  w.$('bar-hide-virtual').checked = true;
  await w.PC.settings.refresh();
  await settle();
  opts = options(w.$('in-bar_monitor'));
  check('없는 모니터: "디스플레이 7 · 연결 안 됨" 이 골라져 있음', opts.some((o) => o.value === D(7) && o.text === '디스플레이 7' + S.notConnected) && w.$('in-bar_monitor').value === D(7), opts);
  check('없는 모니터: 안내 = ' + S.fellBack, w.$('bar-monitor-note').textContent === S.fellBack, w.$('bar-monitor-note').textContent);

  // 6) 가상 모니터를 고른 상태면 숨기기가 켜져 있어도 남는다
  core.v.bar_monitor = D(5);
  w = makeWorld(core);
  w.$('bar-hide-virtual').checked = true;
  await w.PC.settings.refresh();
  await settle();
  opts = options(w.$('in-bar_monitor'));
  check('고른 가상 모니터는 숨기기 켬에도 남음', opts.some((o) => o.value === D(5)) && w.$('bar-monitor-note').textContent === '', opts);

  // 7) 접근성: 라디오 묶음 이름·안내 연결, 고르기 칸 라벨
  const rg = w.$('in-bar_shape');
  check('라디오 묶음 role=radiogroup + 이름(h-bar) + 안내 연결', rg.getAttribute('role') === 'radiogroup' && rg.getAttribute('aria-labelledby') === 'h-bar'
    && rg.getAttribute('aria-describedby') === 'bar-shape-hint' && w.$('bar-shape-hint') !== null);
  check('모니터 고르기 칸에 라벨(for=in-bar_monitor)', /<label class="field" for="in-bar_monitor"[^>]*data-t="dash.settings.monitor_label"/.test(html));
  check('콘솔을 쓰지 않음', w.consoleUse.length === 0, w.consoleUse);

  // 8) 한·영 렌더(R13 T-B2): 영어 화면 — 설정 탭 전체 글자 영어 · 키 꼴 0 · 한글 0 · missing 0, 모니터 라벨도 영어
  {
    const ecore = baseCore({ bar_monitor: D(9) });
    ecore['bar.monitors'] = () => ({ monitors: [{ id: D(1), number: 1, width: 1920, height: 1080, primary: true, virtual: false }, { id: D(5), number: 5, width: 1920, height: 1080, primary: false, virtual: true }], current: D(1), chosen: D(9), fell_back: true });
    const e = makeWorld(ecore);
    await e.PC.t.ready();
    await e.setLang('en');
    await e.PC.settings.refresh();
    await settle();
    const opt = options(e.$('in-bar_monitor')).map((o) => o.text);
    check('영어: 저장된 모니터가 없으면 "Display 9 · Not connected" + 안내', opt.indexOf('Primary monitor') === 0 && opt.some((x) => x === 'Display 9 · Not connected') && opt.some((x) => x === 'Display 1 · 1920×1080 · Primary monitor'), opt);
    check('영어: 안내 줄이 영어(고른 모니터 연결 안 됨)', /^The chosen monitor is not connected now/.test(e.$('bar-monitor-note').textContent), e.$('bar-monitor-note').textContent);
    check('영어: 정적 글자(Presentation mode · Bar shape · Safe mode)', e.$('h-screen').textContent === 'Hide from screen sharing and recording' && e.$('h-bar').textContent === 'Bar shape' && e.$('h-safe').textContent === 'Safe mode',
      [e.$('h-screen').textContent, e.$('h-bar').textContent, e.$('h-safe').textContent]);
    check('영어: 안전 모드 줄 "Off" · 단추 "Turn off safe mode"', e.$('safe-status').textContent === 'Off' && e.$('btn-safe-clear').textContent === 'Turn off safe mode', [e.$('safe-status').textContent, e.$('btn-safe-clear').textContent]);
    const r = scan(e.doc, { englishMode: true });
    check('영어: 설정 탭 — 키 꼴 0 · 한글 0', r.keyLike.length === 0 && r.hangul.length === 0, [r.keyLike.slice(0, 2), r.hangul.slice(0, 3)]);
    check('영어: PC.t.missing() 0', e.PC.t.missing().length === 0, e.PC.t.missing());
    const same = baseCore();
    const k = makeWorld(same);
    await k.PC.t.ready();
    await k.PC.settings.refresh();
    check('한국어: 안전 모드 줄 "꺼짐"', k.$('safe-status').textContent === '꺼짐', k.$('safe-status').textContent);
  }

  console.log('== s6_settings_unit: ' + passed + ' PASS / ' + failed + ' FAIL');
  process.exit(failed === 0 ? 0 : 1);
}

main().catch((e) => { console.log('FAIL 예외 ' + (e && e.stack ? e.stack : e)); process.exit(1); });
