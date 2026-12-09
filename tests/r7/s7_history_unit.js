'use strict';
/* 대시보드 홈 "나의 기록" 카드(R7 S7 — ui/dashboard/history.js)의 브리지 없는 자기 시험. 앱을 띄우지 않는다(node 만, 외부 패키지 없음).
   진짜 index.html 모양(tests/r3/dash_dom_shim.js — 이 시험에 필요한 SVG 몇 가지만 아래에서 더한다) 위에서 진짜 format.js·dom.js·history.js 를
   돌리고, 본체 명령은 가짜 브리지가 답한다. 가짜 응답은 본체 응답 모양(tests/r7/s7_payload_shapes.json — crates/pcdeck-core/tests/
   history_payload_shapes.rs 가 실제 질의·응답 함수로 만든다)과 매번 대조한다.

     node tests/r7/s7_history_unit.js <저장소 경로>

   시간대: 일광 절약 시간 눈금 검사를 위해 이 시험 프로세스의 TZ 를 America/New_York 로 둔다(2026-11-01 02:00 → 01:00).
   종료 코드: 0 = 모두 통과. */
process.env.TZ = 'America/New_York';
const fs = require('fs');
const path = require('path');
const vm = require('vm');
const { Document, El, buildFromHtml, mismatches } = require('../r3/dash_dom_shim.js');
const { tableReply, scan } = require('../r13/dash_i18n_shim.js');

const repo = process.argv[2] || path.resolve(__dirname, '..', '..');
const ui = path.join(repo, 'ui', 'dashboard');
const SHAPES = JSON.parse(fs.readFileSync(path.join(repo, 'tests', 'r7', 's7_payload_shapes.json'), 'utf8'));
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

// --- 이 시험에 필요한 만큼의 SVG 흉내(공용 흉내 파일은 고치지 않는다) ---------------------------------------------------
const SVG_NS = ['http', '://www.w3.org/2000/svg'].join(''); // 화면 파일이 아니라 시험 파일 — 흉내 이름공간
Object.defineProperty(El.prototype, 'lastChild', { get() { return this.childNodes[this.childNodes.length - 1] || null; } });
Object.defineProperty(El.prototype, 'namespaceURI', { get() { return this._ns || (this.localName === 'svg' ? SVG_NS : 'xhtml'); } });
El.prototype.getBoundingClientRect = function () { return { width: 700, height: 200 }; };
Document.prototype.createElementNS = function (ns, tag) { const e = new El(tag, this); e._ns = ns; return e; };

const BAD = [];
const settle = async () => { for (let i = 0; i < 24; i += 1) await new Promise((r) => setImmediate(r)); };
const MIN = 60000;
const BUCKET = 5 * MIN;
const NOW = Date.UTC(2026, 10, 19, 3, 7);
const TO = Math.floor(NOW / BUCKET) * BUCKET + BUCKET;
const FROM = TO - 24 * 60 * MIN;

function pts(n, from, value) {
  const out = [];
  for (let i = 0; i < n; i += 1) out.push({ t_ms: from + i * BUCKET, n: 5, min: value - 0.05, avg: value, max: value + 0.05 });
  return out;
}

/** 실제 모양의 series 응답 — 칸 0~9, (10~19 기록 없음), 20~29 + 끊김 1·모드 구간 2. */
function series(range, patch) {
  const commit = pts(10, FROM, 0.5).concat(pts(10, FROM + 20 * BUCKET, 0.6));
  const v = {
    range: range, from_ms: FROM, to_ms: TO, now_ms: NOW, bucket_ms: BUCKET, sample_count: 100,
    series: {
      commit: { unit: 'ratio', points: commit },
      avail_phys: { unit: 'bytes', points: pts(20, FROM, 4e9) },
      disk_free: { unit: 'bytes', points: pts(20, FROM, 2e11) },
      cpu: { unit: 'percent', points: [] },
    },
    total_phys_bytes: 17179869184, disk_total_bytes: 5.12e11,
    gaps: [{ from_ms: FROM + 10 * BUCKET, to_ms: FROM + 20 * BUCKET }],
    runs: [
      { run_id: 1, start_ms: FROM + 2 * BUCKET, end_ms: FROM + 6 * BUCKET, name: '수업', state: 'reverted' },
      { run_id: 2, start_ms: NOW - 20 * MIN, end_ms: null, name: '녹화', state: 'active' },
    ],
    runs_truncated: false,
    glitches: [{ t_ms: FROM + 22 * BUCKET, symptom: 'audio' }],
    glitches_truncated: false,
    presentation: false,
  };
  return Object.assign(v, patch || {});
}

function makeWorld(core, opts) {
  const lang = { now: 'ko' };
  const doc = new Document();
  buildFromHtml(doc, fs.readFileSync(path.join(ui, 'index.html'), 'utf8'));
  if (opts && opts.homeHidden) doc.getElementById('panel-home').hidden = true;
  const timers = [];
  const intervals = [];
  const sandbox = {
    document: doc,
    setTimeout: (fn, ms) => { timers.push({ fn, ms }); return timers.length; },
    clearTimeout: () => {},
    setInterval: (fn, ms) => { intervals.push({ fn, ms }); return intervals.length; },
    addEventListener: () => {},
    Date: Date, Math: Math, JSON: JSON, Infinity: Infinity, isFinite: isFinite, String: String, Object: Object, Promise: Promise,
  };
  // R13 T-F 3: opts.ro 면 ResizeObserver 흉내를 준다(호출 함수들을 w.ro 에 모아 시험이 "너비가 바뀌었다" 를 직접 알린다)
  const roCallbacks = [];
  if (opts && opts.ro) sandbox.ResizeObserver = function ResizeObserverFake(cb) { roCallbacks.push(cb); this.observe = () => {}; this.disconnect = () => {}; };
  sandbox.window = sandbox;
  vm.createContext(sandbox);
  const calls = [];
  const bad = BAD;
  const handlers = {};
  sandbox.PC = {
    bridge: {
      connected: true,
      on: (ev, fn) => { (handlers[ev] = handlers[ev] || []).push(fn); },
      call: (cmd, args, timeoutMs) => {
        if (cmd === 'i18n.table') return Promise.resolve(tableReply(repo, lang.now)); // 문구 표(R13) — 시험 명령 목록에는 넣지 않는다
        calls.push({ cmd: cmd, args: args === undefined ? undefined : JSON.parse(JSON.stringify(args)), timeoutMs: timeoutMs });
        return new Promise((resolve, reject) => {
          const fn = core[cmd];
          if (!fn) return reject({ code: 'INTERNAL', message: '가짜 브리지에 ', message_ko: '가짜 브리지에 ' + cmd + ' 없음' });
          let v;
          try { v = fn(args); } catch (e) { return reject(e); }
          const variants = SHAPES[cmd] || [];
          const found = variants.map((s) => mismatches(v, s, cmd));
          if (!found.some((m) => m.length === 0)) bad.push(found.reduce((a, b) => (b.length < a.length ? b : a), ['모양 없음 ' + cmd]));
          resolve(v);
        });
      },
    },
  };
  for (const f of ['format.js', 'dom.js', 'winset-text.js', 'i18n-dom.js', 'history.js']) {
    new vm.Script(fs.readFileSync(path.join(ui, f), 'utf8'), { filename: f }).runInContext(sandbox);
  }
  const runTimers = async () => { while (timers.length) { timers.shift().fn(); await settle(); } };
  const setLang = async (l) => { lang.now = l; await sandbox.PC.t.load(); await settle(); };
  return { doc, PC: sandbox.PC, calls, bad, timers, intervals, handlers, runTimers, setLang, ro: roCallbacks, $: (id) => doc.getElementById(id) };
}

function all(node, tag) {
  const out = [];
  const walk = (n) => { if (n.nodeType === 1) { if (n.localName === tag) out.push(n); n.childNodes.forEach(walk); } };
  walk(node);
  return out;
}

async function main() {
  const core = {};
  core['history.series'] = (a) => series(a.range);
  core['history.export_csv'] = () => ({ saved: true, canceled: false, file_name: 'pcdeck-기록-20261119-24h.csv', sample_rows: 100, event_rows: 1, truncated: false });

  // 1) 처음: 홈이 보이면 한 번 읽고 그린다
  let w = makeWorld(core);
  await w.runTimers();
  const first = w.calls.filter((c) => c.cmd === 'history.series');
  check('처음 열 때 history.series 한 번 {range:24h} (항목 인자 없이 넷 다)', first.length === 1 && JSON.stringify(first[0].args) === '{"range":"24h"}', w.calls);
  const svg = w.$('hist-svg');
  check('SVG 에 점 20개(커밋)', svg.getAttribute('data-points') === '20', svg.getAttribute('data-points'));
  check('기록 없음 칸에서 선이 끊김 = 조각 2개', svg.getAttribute('data-segments') === '2');
  const line = all(svg, 'path').find((p) => String(p.getAttribute('class')).includes('hist-line'));
  check('평균 선 경로에 이동(M) 2번 — 끊긴 곳을 잇지 않는다', line && (line.getAttribute('d').match(/M/g) || []).length === 2, line && line.getAttribute('d'));
  check('처음 그리기 = 선 그리기 움직임 한 번(hist-anim)', line && String(line.getAttribute('class')).includes('hist-anim'));
  check('SVG 요소는 정적 <svg> 의 이름공간으로', line && line.namespaceURI === SVG_NS);
  const titles = all(svg, 'title').map((t) => t.textContent);
  check('점마다·모드 구간·끊김 표시에 <title>', titles.length >= 1 + 20 + 2 + 1 && titles.some((t) => t.startsWith('수업 · ')) && titles.some((t) => t.startsWith('끊김 표시 ')), titles.slice(0, 5));
  check('그래프 이름 = "나의 기록 — 메모리 · 24시간"', titles[0] === '나의 기록 — 메모리 · 24시간', titles[0]);
  check('점 제목 = 시각 · 평균 · 최저 · 최고(퍼센트)', titles.some((t) => / · 평균 50% · 최저 45% · 최고 55%$/.test(t)), titles.find((t) => t.includes('평균')));
  check('모드 구간 띠 2개', all(svg, 'rect').filter((r) => r.parentNode && String(r.parentNode.getAttribute('class')) === 'hist-runs').length === 2);
  const sum = w.$('hist-summary').textContent;
  check('요약 = 최저·평균·최고·표본·기록 없음 구간·끊김 표시(글자)', sum === '최저 45% · 평균 55% · 최고 65% · 표본 100개 · 기록 없음 구간 1곳 · 끊김 표시 1건', sum);
  const runs = w.$('hist-runs').textContent;
  check('모드 목록 = 최근 것부터, 진행 중 표시', runs.indexOf('녹화') < runs.indexOf('수업') && runs.includes('진행 중'), runs);
  check('빈 상태·항목 없음 문구는 숨김', w.$('hist-empty').hidden && w.$('hist-nometric').hidden);
  check('축 이름 = 커밋 차지 비율(%)', w.$('hist-axis').textContent === '커밋 차지 비율(%)');

  // 2) 항목 바꾸기 = 다시 묻지 않고 받은 값으로
  const before = w.calls.length;
  w.$('hist-metric-disk_free').click();
  await settle();
  check('[디스크] — 본체에 다시 묻지 않는다', w.calls.length === before);
  check('[디스크] 눌림·[메모리] 안 눌림(aria-pressed)', w.$('hist-metric-disk_free').getAttribute('aria-pressed') === 'true' && w.$('hist-metric-commit').getAttribute('aria-pressed') === 'false');
  check('디스크 축·값 GB', w.$('hist-axis').textContent === '디스크 여유(GB)' && w.$('hist-summary').textContent.includes(' GB'), w.$('hist-summary').textContent);
  w.$('hist-metric-cpu').click();
  await settle();
  check('[CPU] 값 없음 → "이 기간에 이 항목을 측정한 값이 없습니다." 보임', !w.$('hist-nometric').hidden && w.$('hist-svg').getAttribute('data-points') === '0');

  // 3) 기간 바꾸기 = 그 기간으로 다시 읽기
  w.$('hist-range-7d').click();
  await settle();
  const last = w.calls[w.calls.length - 1];
  check('[7일] → history.series {range:7d}', last.cmd === 'history.series' && last.args.range === '7d', last);
  check('[7일] 눌림', w.$('hist-range-7d').getAttribute('aria-pressed') === 'true' && w.$('hist-range-24h').getAttribute('aria-pressed') === 'false');

  // 4) 60초 갱신은 움직임 없이 다시 그린다
  w.$('hist-metric-commit').click();
  await settle();
  w.intervals[0].fn();
  await settle();
  const line2 = all(w.$('hist-svg'), 'path').find((p) => String(p.getAttribute('class')).startsWith('hist-line'));
  check('60초 갱신 = 움직임 없음', w.intervals[0].ms === 60000 && line2 && line2.getAttribute('class') === 'hist-line', line2 && line2.getAttribute('class'));

  // 5) 발표 모드: 본체가 이름을 가려 보낸다 — 화면은 안내를 보인다
  core['history.series'] = (a) => series(a.range, { presentation: true, runs: [{ run_id: 1, start_ms: FROM, end_ms: FROM + BUCKET, name: '모드', state: 'reverted' }] });
  w = makeWorld(core);
  await w.runTimers();
  check('발표 모드 안내 보임 + 목록 이름 "모드"', !w.$('hist-presentation').hidden && w.$('hist-runs').textContent.includes(' · 모드'), w.$('hist-runs').textContent);

  // 6) 기록 없음
  core['history.series'] = (a) => series(a.range, {
    sample_count: 0, gaps: [{ from_ms: FROM, to_ms: NOW }], runs: [], glitches: [],
    series: { commit: { unit: 'ratio', points: [] }, avail_phys: { unit: 'bytes', points: [] }, disk_free: { unit: 'bytes', points: [] }, cpu: { unit: 'percent', points: [] } },
    total_phys_bytes: null, disk_total_bytes: null,
  });
  w = makeWorld(core);
  await w.runTimers();
  check('기록 없음: 빈 상태 문구 보임', !w.$('hist-empty').hidden && w.$('hist-empty').textContent.startsWith('아직 기록이 없습니다'));
  check('기록 없음: 모드 목록 "이 기간에 작업 모드 실행이 없습니다"', w.$('hist-runs').textContent === '이 기간에 작업 모드 실행이 없습니다');

  // 7) 읽기 실패 = 본체 문구
  core['history.series'] = () => { throw { code: 'LOCAL_REFUSED', message: '이 실행에서는 기록을 읽을 수 없습니다', message_ko: '이 실행에서는 기록을 읽을 수 없습니다' }; };
  w = makeWorld(core);
  await w.runTimers();
  check('읽기 실패: 상태 줄 = 본체 문구', w.$('hist-status').textContent === '이 실행에서는 기록을 읽을 수 없습니다');
  core['history.series'] = (a) => series(a.range);

  // 8) 홈이 숨어 있으면 읽지 않는다(다른 탭 시험·사용자에게 작업 스레드 몫을 더하지 않음)
  w = makeWorld(core, { homeHidden: true });
  await w.runTimers();
  w.intervals[0].fn();
  await settle();
  check('홈 탭이 숨어 있으면 history.series 0번', w.calls.length === 0, w.calls);
  w.$('panel-home').hidden = false;
  (w.handlers.navigate || []).forEach((fn) => fn({ tab: 'home' }));
  await w.runTimers();
  check('navigate(home) 푸시 → 읽는다', w.calls.filter((c) => c.cmd === 'history.series').length === 1);

  // 8b) [R13 T-F 3] 언어를 바꿔도 그래프가 작게 굳지 않는다 — 홈 탭이 숨어 있는 동안(설정 탭에서 언어를 바꾼 직후) 너비가 0 이라 대체 너비(640)로 그려 두었다가
  //     보이게 되어 너비가 잡히면(ResizeObserver) 지금 컨테이너 너비로 다시 그린다. 640 으로 그린 그림이 460 칸에 줄어 들어가면 축 글자가 11px → ~8px 가 된다.
  w = makeWorld(core, { ro: true });
  {
    const svg = w.$('hist-svg');
    let width = 700;
    svg.getBoundingClientRect = () => ({ width: width, height: 200 });
    const vb = () => svg.getAttribute('viewBox');
    await w.runTimers();
    check('처음 그림: viewBox 너비 = 컨테이너 너비(700)', vb() === '0 0 700 200' && w.ro.length === 1, vb());
    // 보이는 채로 언어를 바꾼다 — 지금 컨테이너 너비로 다시 그린다(옛 너비를 재활용하지 않는다)
    width = 520;
    await w.setLang('en');
    check('보이는 채 언어 바뀜(en): 지금 컨테이너 너비(520)로 다시 그림', vb() === '0 0 520 200' && w.$('hist-axis').textContent === 'Commit charge ratio (%)', [vb(), w.$('hist-axis').textContent]);
    // 홈이 숨은 채 언어를 바꾼다(설정 탭) — 너비 0 → 대체 너비, 그림은 보이지 않는 동안만
    w.$('panel-home').hidden = true;
    width = 0;
    await w.setLang('ko');
    check('숨은 채 언어 바뀜(ko): 너비를 못 재면 대체 너비(640)로 그려 둔다', vb() === '0 0 640 200', vb());
    // 숨은 동안 크기가 바뀌었다는 알림(0)은 다시 그리지 않는다
    w.ro.forEach((cb) => cb());
    check('숨은 동안(너비 0)의 ResizeObserver 알림은 무시한다', vb() === '0 0 640 200', vb());
    // 홈이 다시 보이고 너비가 잡힌다(좁은 칸 460) → ResizeObserver 가 지금 너비로 다시 그린다
    w.$('panel-home').hidden = false;
    width = 460;
    w.ro.forEach((cb) => cb());
    check('보이게 되어 너비가 잡히면 ResizeObserver 가 지금 컨테이너 너비(460)로 다시 그린다(640 그림이 줄어 든 채로 남지 않는다)', vb() === '0 0 460 200', vb());
    const kids = svg.childNodes.length;
    w.ro.forEach((cb) => cb());
    check('같은 너비로 또 알려도 다시 그리지 않는다(깜박임·반복 없음)', svg.childNodes.length === kids && vb() === '0 0 460 200');
    width = 800;
    w.ro.forEach((cb) => cb());
    check('창 크기가 바뀌면(800) 다시 그린다', vb() === '0 0 800 200', vb());
  }
  // 처음부터 영어로 켠 경우(R13 T-F 3 확인): 보이는 홈에서 그대로 컨테이너 너비로 그려진다
  w = makeWorld(core, { ro: true });
  {
    const svg = w.$('hist-svg');
    svg.getBoundingClientRect = () => ({ width: 560, height: 200 });
    await w.setLang('en');
    await w.runTimers();
    check('처음부터 영어: viewBox 너비 = 컨테이너 너비(560) · 축 글자 영어', svg.getAttribute('viewBox') === '0 0 560 200' && w.$('hist-axis').textContent === 'Commit charge ratio (%)', [svg.getAttribute('viewBox'), w.$('hist-axis').textContent]);
  }

  // 9) CSV 내보내기: 인자는 기간 하나(경로 없음), 결과 = 파일 이름만
  w = makeWorld(core);
  await w.runTimers();
  w.$('hist-export').click();
  check('누르는 즉시 "저장 위치를 고르는 중…" + 단추 잠김', w.$('hist-export-status').textContent === '저장 위치를 고르는 중…' && w.$('hist-export').disabled);
  await settle();
  const ex = w.calls.filter((c) => c.cmd === 'history.export_csv');
  check('history.export_csv {range} — 경로 인자 없음, 긴 대기', ex.length === 1 && JSON.stringify(ex[0].args) === '{"range":"24h"}' && ex[0].timeoutMs >= 600000, ex);
  check('결과 "저장했습니다: <파일 이름>"', w.$('hist-export-status').textContent === '저장했습니다: pcdeck-기록-20261119-24h.csv' && !w.$('hist-export').disabled);
  core['history.export_csv'] = () => ({ saved: true, canceled: false, file_name: 'a.csv', sample_rows: 3, event_rows: 0, truncated: true });
  w.$('hist-export').click();
  await settle();
  check('잘렸으면 " · 상한을 넘어 오래된 행 일부를 뺐습니다"', w.$('hist-export-status').textContent === '저장했습니다: a.csv · 상한을 넘어 오래된 행 일부를 뺐습니다');
  core['history.export_csv'] = () => ({ saved: false, canceled: true, file_name: null, sample_rows: 0, event_rows: 0, truncated: false });
  w.$('hist-export').click();
  await settle();
  check('취소 → "저장을 취소했습니다"', w.$('hist-export-status').textContent === '저장을 취소했습니다');
  core['history.export_csv'] = () => { throw { code: 'INVALID_REQUEST', message: 'pcdeck 데이터 폴더 안에는 저장할 수 없습니다', message_ko: 'pcdeck 데이터 폴더 안에는 저장할 수 없습니다' }; };
  w.$('hist-export').click();
  await settle();
  check('거부 → 본체 문구 + 실패 표시', w.$('hist-export-status').textContent === 'pcdeck 데이터 폴더 안에는 저장할 수 없습니다' && w.$('hist-export-status').className.includes('failed'));

  // 10) 눈금: 현지 시각 경계(일광 절약 시간 끝 2026-11-01, America/New_York)
  const H = w.PC.history;
  check('시험 TZ 가 일광 절약 시간을 가진다(-240 → -300)', new Date(2026, 9, 31).getTimezoneOffset() === 240 && new Date(2026, 10, 2).getTimezoneOffset() === 300,
    [new Date(2026, 9, 31).getTimezoneOffset(), new Date(2026, 10, 2).getTimezoneOffset()]);
  const wf = new Date(2026, 9, 29, 13, 0).getTime();
  const wk = H.ticks(wf, wf + 7 * 24 * 60 * MIN, '7d');
  check('7일 눈금 = 날마다 현지 0시(일광 절약 시간 끝 날 포함) 7개', wk.length === 7 && wk.every((t) => new Date(t.t).getHours() === 0 && new Date(t.t).getMinutes() === 0),
    wk.map((t) => t.label + '@' + new Date(t.t).getHours()));
  check('7일 눈금 글자 10/30 … 11/5', wk.map((t) => t.label).join(',') === '10/30,10/31,11/1,11/2,11/3,11/4,11/5', wk.map((t) => t.label).join(','));
  const df = new Date(2026, 10, 1, 0, 0).getTime() - 30 * MIN;
  const dd = H.ticks(df, df + 24 * 60 * MIN + 60 * MIN, '24h');
  check('24시간 눈금 = 현지 3시간 정시, 시간 순, 글자 겹침 없음', dd.every((t, i) => new Date(t.t).getHours() % 3 === 0 && (i === 0 || t.t > dd[i - 1].t))
    && new Set(dd.map((t) => t.label)).size === dd.length, dd.map((t) => t.label).join(','));
  const mf = new Date(2026, 9, 20, 9).getTime();
  const mo = H.ticks(mf, mf + 30 * 24 * 60 * MIN, '30d');
  check('30일 눈금 = 5일마다 현지 0시', mo.length === 6 && mo.every((t) => new Date(t.t).getHours() === 0), mo.map((t) => t.label).join(','));
  check('조각 나누기: 한 칸 넘게 비면 끊는다', H.segments([{ t_ms: 0 }, { t_ms: 5 }, { t_ms: 15 }], 5).length === 2);
  check('값 표기: 비율→%, CPU→%, 바이트→GB, 없음→—', H.fmtValue('commit', 0.756) === '76%' && H.fmtValue('cpu', 12.4) === '12%'
    && H.fmtValue('disk_free', 1073741824 * 12.34) === '12.3 GB' && H.fmtValue('cpu', null) === '—');

  // 11) 한·영 렌더(R13 T-B2): 영어 화면 — 키 꼴 0 · 한글 0(시험 자료의 모드 이름 제외) · 축·요약·단추 글자가 영어, 언어를 바꾸면 받아 둔 값으로 다시 그림
  {
    const e = makeWorld(core);
    await e.runTimers();
    const before = e.calls.filter((c) => c.cmd === 'history.series').length;
    await e.setLang('en');
    check('언어를 바꿔도 본체에 다시 묻지 않는다(받아 둔 값으로 글자만 다시 그린다)', e.calls.filter((c) => c.cmd === 'history.series').length === before);
    check('영어: 축 이름 "Commit charge ratio (%)"', e.$('hist-axis').textContent === 'Commit charge ratio (%)', e.$('hist-axis').textContent);
    check('영어: 요약 = Lowest · Average · Highest · samples · gaps · Mark lag', e.$('hist-summary').textContent === 'Lowest 45% · Average 55% · Highest 65% · Samples 100 · Gaps 1 · Lag marks 1', e.$('hist-summary').textContent);
    check('영어: 그래프 이름 "My history — Memory · 24 hours"', all(e.$('hist-svg'), 'title')[0].textContent === 'My history — Memory · 24 hours', all(e.$('hist-svg'), 'title')[0].textContent);
    check('영어: 단추 24 hours · Export CSV (index.html 의 data-t)', e.$('hist-range-24h').textContent === '24 hours' && e.$('hist-export').textContent === 'Export CSV');
    const r = scan(e.doc, { englishMode: true, allowHangul: (t) => /수업|녹화/.test(t) });
    check('영어: 홈 기록 카드 — 키 꼴 0 · 한글 0(모드 이름 자료 제외)', r.keyLike.length === 0 && r.hangul.length === 0, [r.keyLike.slice(0, 2), r.hangul.slice(0, 2)]);
    check('영어: PC.t.missing() 0', e.PC.t.missing().length === 0, e.PC.t.missing());
    core['history.export_csv'] = () => ({ saved: true, canceled: false, file_name: 'a.csv', sample_rows: 3, event_rows: 0, truncated: false });
    e.$('hist-export').click();
    await settle();
    check('영어: 저장 결과 줄 "Saved: <파일 이름>"', e.$('hist-export-status').textContent.startsWith('Saved: '), e.$('hist-export-status').textContent);
  }

  check('가짜 응답 모양 = tests/r7/s7_payload_shapes.json (실제 본체 응답 모양) — 모든 세계의 모든 응답', BAD.length === 0, BAD);
  // 음성 대조군: 모양 대조가 실제로 어긋남을 잡는다(키 이름 하나 틀림·종류 틀림)
  const wrong = series('24h'); wrong.gap_list = wrong.gaps; delete wrong.gaps; wrong.sample_count = '100';
  check('음성 대조군: 틀린 키·종류는 모양 대조에 걸린다', mismatches(wrong, SHAPES['history.series'][0], 'x').length >= 3, mismatches(wrong, SHAPES['history.series'][0], 'x'));
  console.log('== s7_history_unit: ' + passed + ' PASS / ' + failed + ' FAIL');
  process.exit(failed === 0 ? 0 : 1);
}

main().catch((e) => { console.log('FAIL 예외 ' + (e && e.stack)); process.exit(1); });
