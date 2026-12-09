'use strict';
/* 저장공간 탭의 브리지 없는 자기 시험용 작은 DOM 흉내 (node 만 필요, 외부 패키지 없음).
   진짜 브라우저가 아니다 - 이 탭의 JS 가 쓰는 만큼만 흉내 낸다: 요소 트리 · 속성 · 이벤트 · 대화상자(showModal/close) · 간단한 선택자.
   index.html 은 실제 파일을 읽어 같은 모양의 트리로 만든다(그래서 JS 가 찾는 id 가 index.html 에 없으면 시험이 바로 드러낸다). */
const VOID = new Set(['meta', 'link', 'input', 'br', 'img', 'hr']);

class TextNode {
  constructor(data) { this.nodeType = 3; this.data = String(data); this.parentNode = null; }
  get textContent() { return this.data; }
  set textContent(v) { this.data = String(v); }
}

class El {
  constructor(tag, doc) {
    this.nodeType = 1;
    this.localName = tag.toLowerCase();
    this.tagName = tag.toUpperCase();
    this.ownerDocument = doc;
    this.childNodes = [];
    this.parentNode = null;
    this.attrs = {};
    this.listeners = {};
    // 브라우저의 dataset 처럼 값을 글자로 바꿔 담는다
    this.dataset = new Proxy({}, { set(t, k, v) { t[k] = String(v); return true; } });
    this.hidden = false;
    this.disabled = false;
    this.checked = false;
    this.value = '';
    this.open = false;
    this.className = '';
    this.name = '';
  }
  get id() { return this.attrs.id || ''; }
  set id(v) { this.attrs.id = String(v); }
  get children() { return this.childNodes.filter((n) => n.nodeType === 1); }
  get firstChild() { return this.childNodes[0] || null; }
  get textContent() { return this.childNodes.map((n) => n.textContent).join(''); }
  set textContent(v) {
    this.childNodes.forEach((n) => { n.parentNode = null; });
    this.childNodes = [];
    if (String(v) !== '') this.appendChild(new TextNode(v));
  }
  get isConnected() {
    let n = this;
    while (n.parentNode) n = n.parentNode;
    return n === this.ownerDocument.documentElement;
  }
  get classList() {
    const self = this;
    const list = () => self.className.split(/\s+/).filter(Boolean);
    return {
      contains: (c) => list().includes(c),
      add: (c) => { if (!list().includes(c)) self.className = list().concat([c]).join(' '); },
      remove: (c) => { self.className = list().filter((x) => x !== c).join(' '); },
    };
  }
  appendChild(n) {
    if (n.parentNode) n.parentNode.removeChild(n);
    n.parentNode = this;
    this.childNodes.push(n);
    return n;
  }
  removeChild(n) {
    const i = this.childNodes.indexOf(n);
    if (i >= 0) this.childNodes.splice(i, 1);
    n.parentNode = null;
    return n;
  }
  remove() { if (this.parentNode) this.parentNode.removeChild(this); }
  setAttribute(k, v) {
    this.attrs[k] = String(v);
    if (k === 'class') this.className = String(v);
    if (k === 'hidden') this.hidden = true;
    if (k === 'disabled') this.disabled = true;
    if (k === 'open') this.open = true;
    if (k === 'value') this.value = String(v);
    if (k === 'name') this.name = String(v);
    if (k === 'type') this.type = String(v);
    if (k.startsWith('data-')) this.dataset[k.slice(5)] = String(v);
  }
  getAttribute(k) { return k in this.attrs ? this.attrs[k] : null; }
  hasAttribute(k) { return k in this.attrs; }
  addEventListener(t, fn) { (this.listeners[t] = this.listeners[t] || []).push(fn); }
  dispatchEvent(ev) {
    ev.target = ev.target || this;
    (this.listeners[ev.type] || []).slice().forEach((fn) => fn(ev));
    return true;
  }
  click() {
    if (this.disabled) return;
    this.dispatchEvent({ type: 'click', preventDefault() {} });
  }
  focus() { this.ownerDocument.activeElement = this; }
  scrollIntoView() {}
  showModal() { this.open = true; this.modal = true; }
  close() {
    if (!this.open) return;
    this.open = false;
    this.dispatchEvent({ type: 'close' });
  }
  matches(sel) {
    let m = /^([a-z0-9]+)?(?:#([\w-]+))?((?:\.[\w-]+)*)(:not\(\[disabled\]\))?$/.exec(sel);
    if (!m) return false;
    if (m[1] && this.localName !== m[1]) return false;
    if (m[2] && this.id !== m[2]) return false;
    const cls = m[3] ? m[3].split('.').filter(Boolean) : [];
    if (!cls.every((c) => this.classList.contains(c))) return false;
    if (m[4] && this.disabled) return false;
    return true;
  }
  querySelectorAll(sel) {
    const out = [];
    const walk = (n) => n.children.forEach((c) => { if (c.matches(sel)) out.push(c); walk(c); });
    walk(this);
    return out;
  }
  querySelector(sel) { return this.querySelectorAll(sel)[0] || null; }
}

class Document {
  constructor() {
    this.documentElement = new El('html', this);
    this.body = new El('body', this);
    this.documentElement.appendChild(this.body);
    this.activeElement = this.body;
    this.hidden = false;
  }
  createElement(tag) { return new El(tag, this); }
  createTextNode(t) { return new TextNode(t); }
  getElementById(id) {
    let found = null;
    const walk = (n) => { n.children.forEach((c) => { if (!found && c.id === id) found = c; walk(c); }); };
    walk(this.documentElement);
    return found;
  }
  querySelectorAll(sel) { return this.documentElement.querySelectorAll(sel); }
}

/** index.html 의 <main> 안쪽을 읽어 body 아래에 같은 모양의 트리를 만든다. */
function buildFromHtml(doc, html) {
  const main = html.slice(html.indexOf('<main>'), html.indexOf('</main>') + 7);
  const root = doc.body;
  const stack = [root];
  const re = /<!--[\s\S]*?-->|<\/([a-z0-9]+)\s*>|<([a-z0-9]+)((?:\s+[^<>]*?)?)\s*(\/?)>|([^<]+)/gi;
  let m;
  while ((m = re.exec(main)) !== null) {
    if (m[1]) {
      if (stack.length > 1) stack.pop();
    } else if (m[2]) {
      const tag = m[2].toLowerCase();
      if (tag === 'main') continue;
      const el = doc.createElement(tag);
      const arx = /([\w:-]+)(?:="([^"]*)")?/g;
      let a;
      while ((a = arx.exec(m[3] || '')) !== null) el.setAttribute(a[1], a[2] === undefined ? '' : a[2]);
      if (el.hasAttribute('type')) el.type = el.getAttribute('type');
      stack[stack.length - 1].appendChild(el);
      if (!VOID.has(tag) && !m[4]) stack.push(el);
    } else if (m[5] && m[5].trim() !== '') {
      stack[stack.length - 1].appendChild(new TextNode(m[5].replace(/\s+/g, ' ').trim()));
    }
  }
}

// ---------------------------------------------------------------------------------------------------------------------
// 실제 응답 모양(R3-D10 유형 스윕): 가짜 브리지 응답이 본체 응답과 키 이름·값 종류가 같은지 본다.
// 모양 파일 = tests/r3/payload_shapes.json (crates/pcdeck-core/tests/storage_payload_shapes.rs 가 실제 처리기로 만든다).
// 모양: 객체 = 키별 모양, 배열 = [원소 모양] 또는 [](원소 모양 모름), "number"·"string"·"bool", null = 종류를 따지지 않음.
// ---------------------------------------------------------------------------------------------------------------------

function loadShapes(repo) {
  const fs = require('fs');
  const path = require('path');
  return JSON.parse(fs.readFileSync(path.join(repo, 'tests', 'r3', 'payload_shapes.json'), 'utf8'));
}

const isObj = (v) => v !== null && typeof v === 'object' && !Array.isArray(v);

/** v 가 모양 s 를 따르지 않는 곳의 목록(빈 목록 = 따름). 가짜의 null 은 받아 준다(값이 없는 경우를 흉내 내는 것). */
function mismatches(v, s, at) {
  if (s === null || v === null) return [];
  if (v === undefined) return [at + ': 없음'];
  if (typeof s === 'string') {
    const t = s === 'bool' ? 'boolean' : s;
    return typeof v === t ? [] : [at + ': ' + s + ' 이어야 하는데 ' + (Array.isArray(v) ? 'array' : typeof v)];
  }
  if (Array.isArray(s)) {
    if (!Array.isArray(v)) return [at + ': 배열이어야 하는데 ' + typeof v];
    if (s.length === 0) return [];
    return v.reduce((acc, x, i) => acc.concat(mismatches(x, s[0], at + '[' + i + ']')), []);
  }
  if (!isObj(v)) return [at + ': 객체여야 하는데 ' + (Array.isArray(v) ? 'array' : typeof v)];
  const out = [];
  Object.keys(v).forEach((k) => { if (!(k in s)) out.push(at + '.' + k + ': 본체에 없는 키'); });
  Object.keys(s).forEach((k) => { if (!(k in v)) out.push(at + '.' + k + ': 본체에 있는 키가 빠짐'); else out.push(...mismatches(v[k], s[k], at + '.' + k)); });
  return out;
}

/** 모양 기록기: check(명령, 응답) 을 가짜 브리지가 매번 부르고, report() 가 명령별 결과를 준다. */
function shapeRecorder(shapes) {
  const log = new Map(); // 명령 -> { calls, bad: [] }
  function check(cmd, value) {
    const variants = shapes[cmd];
    const e = log.get(cmd) || { calls: 0, bad: [], covered: Array.isArray(variants) };
    e.calls += 1;
    if (e.covered) {
      const found = variants.map((s) => mismatches(value, s, cmd));
      if (!found.some((m) => m.length === 0)) {
        const best = found.reduce((a, b) => (b.length < a.length ? b : a));
        best.forEach((m) => { if (e.bad.indexOf(m) < 0) e.bad.push(m); });
      }
    }
    log.set(cmd, e);
  }
  return { check: check, report: () => Array.from(log.entries()).sort((a, b) => (a[0] < b[0] ? -1 : 1)) };
}

/** 모양 s 의 기본값(수 0 · 글자 '' · 참거짓 false · 배열 [] · 객체는 키마다). */
function blank(s) {
  if (s === null) return null;
  if (s === 'number') return 0;
  if (s === 'string') return '';
  if (s === 'bool') return false;
  if (Array.isArray(s)) return [];
  const o = {};
  Object.keys(s).forEach((k) => { o[k] = blank(s[k]); });
  return o;
}

/** 실제 모양의 가짜 응답: 명령 cmd(응답 종류 variant)의 기본값 위에 patch 를 얹는다(얕게). */
function fake(shapes, cmd, patch, variant) {
  return Object.assign(blank(shapes[cmd][variant || 0]), patch || {});
}

/** 실제 모양의 가짜 배열 원소: 명령 cmd 의 응답에서 키 key 배열의 원소 하나. */
function fakeRow(shapes, cmd, key, patch) {
  return Object.assign(blank(shapes[cmd][0][key][0]), patch || {});
}

module.exports = { Document, El, TextNode, buildFromHtml, loadShapes, mismatches, shapeRecorder, fake, fakeRow };
