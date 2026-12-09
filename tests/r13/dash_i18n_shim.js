'use strict';
/* 대시보드 화면 시험이 함께 쓰는 문구 표 도우미 (R13 T-B2). 앱을 띄우지 않는다(node 만, 외부 패키지 없음).

   - coreTables(repo): 본체 소스(crates/pcdeck-core/src/i18n/table/*.rs)의 **진짜 표**를 읽는다 — 화면이 부르는 키가 표에 없으면 드러난다.
   - tableReply(repo, lang): 가짜 브리지가 `i18n.table` 에 줄 응답(언어 한 벌 + 판 번호 — mod.rs 의 TABLE_VERSION).
   - scan(doc): 화면에 보이는 글자(글자 노드 + aria-label·placeholder·title)를 모아 **키 꼴**(`dash.…`·`native.…`)과 한글(영어 화면에서)을 찾는다.
     "한·영 렌더 후 표시 글자에 키 꼴 0 · PC.t.missing() 0" 시험의 공통 부품(기존 tests/r9/winset_unit.js·tests/r3/dash_storage_unit.js 방식). */
const fs = require('fs');
const path = require('path');

function unescapeRust(s) {
  return s.replace(/\\(["\\nrt])/g, (m, c) => ({ n: '\n', r: '\r', t: '\t' }[c] || c));
}

const cache = new Map();

function coreTables(repo) {
  if (cache.has(repo)) return cache.get(repo);
  const dir = path.join(repo, 'crates', 'pcdeck-core', 'src', 'i18n', 'table');
  const ko = {};
  const en = {};
  fs.readdirSync(dir).filter((f) => f.endsWith('.rs') && f !== 'mod.rs').forEach((f) => {
    const src = fs.readFileSync(path.join(dir, f), 'utf8');
    const re = /\bt\(\s*"([a-z0-9_.]+)"\s*,\s*"((?:[^"\\]|\\.)*)"\s*,\s*"((?:[^"\\]|\\.)*)"\s*,?\s*\)/g;
    let m;
    while ((m = re.exec(src)) !== null) { ko[m[1]] = unescapeRust(m[2]); en[m[1]] = unescapeRust(m[3]); }
  });
  const mod = fs.readFileSync(path.join(dir, 'mod.rs'), 'utf8');
  const v = /pub const TABLE_VERSION: i64 = (\d+);/.exec(mod);
  const out = { ko: ko, en: en, version: v ? Number(v[1]) : 1 };
  cache.set(repo, out);
  return out;
}

/** `i18n.table` 응답 — 본체와 같은 모양 {lang, version, count, table}. */
function tableReply(repo, lang) {
  const c = coreTables(repo);
  const t = lang === 'en' ? c.en : c.ko;
  return { lang: lang === 'en' ? 'en' : 'ko', version: c.version, count: Object.keys(t).length, table: Object.assign({}, t) };
}

const KEY_LIKE = /\b(?:dash|native|winset|tools|memory|error|i18n|item|notify)\.[a-z0-9_]+(?:\.[a-z0-9_]+)*\b/;
const HANGUL = /[\u3131-\u318e\uac00-\ud7a3]/;
const ATTRS = ['aria-label', 'placeholder', 'title', 'alt'];

/** 문서의 보이는 글자 목록: [{where, text}] — 글자 노드와 접근성 속성. 숨긴(hidden) 요소 안도 포함한다(언어가 바뀌면 보일 글자이므로). */
function visibleTexts(doc) {
  const out = [];
  const walk = (n, path) => {
    if (n.nodeType === 3) {
      if (String(n.data).trim() !== '') out.push({ where: path, text: String(n.data) });
      return;
    }
    if (n.nodeType !== 1) return;
    const here = path + '/' + n.localName + (n.id ? '#' + n.id : '');
    ATTRS.forEach((a) => { const v = n.getAttribute ? n.getAttribute(a) : null; if (v) out.push({ where: here + '@' + a, text: String(v) }); });
    n.childNodes.forEach((c) => walk(c, here));
  };
  walk(doc.documentElement, '');
  return out;
}

/** 키 꼴 글자 · (englishMode 일 때) 한글이 든 글자를 찾는다. allowHangul = 시험 자료(가짜 응답의 한국어 이름)를 걸러내는 함수(글자 → 참이면 허용). */
function scan(doc, opts) {
  const o = opts || {};
  const keyLike = [];
  const hangul = [];
  visibleTexts(doc).forEach((t) => {
    if (KEY_LIKE.test(t.text)) keyLike.push(t);
    if (o.englishMode && HANGUL.test(t.text) && !(o.allowHangul && o.allowHangul(t.text, t.where))) hangul.push(t);
  });
  return { keyLike: keyLike, hangul: hangul };
}

module.exports = { coreTables, tableReply, visibleTexts, scan, KEY_LIKE, HANGUL };
