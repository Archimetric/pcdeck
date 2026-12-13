'use strict';
/* 대시보드 main.js 의 5초 갱신과 페이지 숨김(R-045 G10 18)의 브리지 없는 자기 시험 — 앱을 띄우지 않는다(node 만, 외부 패키지 없음).
   본체는 창이 최소화되면 웹뷰를 숨긴다(ICoreWebView2Controller IsVisible=FALSE → document.hidden). 페이지는
   - 숨어 있는 동안 5초 갱신에서 지금 탭을 다시 읽지 않고,
   - 다시 보이면(visibilitychange) 5초를 기다리지 않고 지금 탭을 한 번 다시 읽어 오래된 화면을 보이지 않는다.
   진짜 index.html 모양(tests/r3/dash_dom_shim.js) 위에서 진짜 main.js 를 돌리고, 다른 화면 모듈(PC.*)은 부른 횟수만 세는 가짜다.

     node tests/r13/dash_main_visibility_unit.js <저장소 경로>

   종료 코드: 0 = 모두 통과. */
const fs = require('fs');
const path = require('path');
const vm = require('vm');
const { Document, buildFromHtml } = require('../r3/dash_dom_shim.js');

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
    console.log('FAIL ' + name + (detail !== undefined ? ' :: ' + JSON.stringify(detail) : ''));
  }
}

// 흉내에 없는 문서 이벤트(addEventListener·dispatchEvent) — 이 시험 안에서만 더한다
if (!Document.prototype.addEventListener) {
  Document.prototype.addEventListener = function (t, fn) { (this.listeners = this.listeners || {})[t] = ((this.listeners || {})[t] || []).concat([fn]); };
  Document.prototype.dispatchEvent = function (ev) { ((this.listeners || {})[ev.type] || []).slice().forEach((fn) => fn(ev)); return true; };
}

function makeWorld(hash) {
  const doc = new Document();
  buildFromHtml(doc, fs.readFileSync(path.join(ui, 'index.html'), 'utf8'));
  // 흉내는 <main> 안쪽만 옮긴다 — 머리말의 탭 단추(tab-*)는 여기서 같은 id 로 더한다(main.js 가 찾는 것만)
  const TABS = ['home', 'modes', 'optimize', 'winset', 'tools', 'storage', 'devices', 'settings', 'diagnostics'];
  TABS.forEach((t) => {
    if (!doc.getElementById('tab-' + t)) { const b = doc.createElement('button'); b.id = 'tab-' + t; doc.body.appendChild(b); }
    if (!doc.getElementById('panel-' + t)) { const p = doc.createElement('section'); p.id = 'panel-' + t; doc.body.appendChild(p); }
  });
  const intervals = [];
  const counts = {};
  // PC.<모듈>.<함수>() 를 부르면 'PC.<모듈>.<함수>' 횟수를 센다. refresh 류는 Promise 를 돌려준다(main.js 가 .then 을 잇는다)
  const mod = (name) => new Proxy({}, {
    get: (_, fn) => {
      if (fn === 'connected') return true;
      return (...args) => {
        const k = name + '.' + String(fn);
        counts[k] = (counts[k] || 0) + 1;
        void args;
        return Promise.resolve();
      };
    },
  });
  const PC = new Proxy({}, { get: (t, name) => { if (!(name in t)) t[name] = mod(String(name)); return t[name]; } });
  const sandbox = {
    document: doc, location: { hash: hash }, navigator: { language: 'ko' }, console: console, PC: PC,
    setTimeout: () => 0, clearTimeout: () => {}, setInterval: (fn) => { intervals.push(fn); return intervals.length; }, clearInterval: () => {},
  };
  sandbox.window = sandbox;
  vm.createContext(sandbox);
  new vm.Script(fs.readFileSync(path.join(ui, 'main.js'), 'utf8'), { filename: 'main.js' }).runInContext(sandbox);
  return { doc: doc, counts: counts, tick: () => intervals.forEach((fn) => fn()) };
}

function main() {
  const w = makeWorld('#modes');
  const n = () => w.counts['modes.refresh'] || 0;
  check('(전제) 처음 보일 탭(#modes)을 한 번 읽는다', n() === 1, w.counts);
  w.tick();
  check('보이는 동안 5초 갱신이 지금 탭을 읽는다', n() === 2, n());
  w.doc.hidden = true;
  w.doc.dispatchEvent({ type: 'visibilitychange' });
  w.tick();
  check('숨은 동안(창 최소화 → 웹뷰 숨김) 5초 갱신·숨김 알림이 지금 탭을 읽지 않는다', n() === 2, n());
  w.doc.hidden = false;
  w.doc.dispatchEvent({ type: 'visibilitychange' });
  check('다시 보이면 5초를 기다리지 않고 지금 탭을 한 번 읽는다(오래된 화면을 보이지 않게)', n() === 3, n());
  check('다른 탭은 읽지 않는다', !w.counts['optimize.refresh'] && !w.counts['peers.refresh'], w.counts);

  console.log('== dash_main_visibility_unit: ' + passed + ' PASS / ' + failed + ' FAIL');
  process.exit(failed === 0 ? 0 : 1);
}

main();
