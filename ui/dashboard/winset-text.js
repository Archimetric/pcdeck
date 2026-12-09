'use strict';
/* 대시보드 문구 찾기 — 모든 대시보드 화면이 쓰는 공통 이름 `PC.t` (SPEC-R13 D-1 · F-36 · IF-13). 화면 코드에는 한국어·영어 글자를 직접 쓰지 않고
   **문구 키**로만 말한다.

   표는 본체 하나뿐이다: `i18n.table`(지금 언어의 키 → 문구 전체와 판 번호, 코어 `crates/pcdeck-core/src/i18n/table/*.rs`). 화면 보충 표
   (winset-strings.js)는 R13 T-A1b 에서 비웠다 — 새 키는 코어 `i18n/table/dash_*.rs` 에 넣는다. 표에 없는 키는 **빈 칸이 아니라 키 그대로**
   보인다(누락이 눈에 띈다 — 그리고 `PC.t.missing()` 에 한 번 적힌다).

   쓰는 법:
     PC.t('winset.ui.tab')                       키 → 지금 언어 문구
     PC.t('winset.ui.cat_count', { applied: 1 }) 자리 표시자 {이름} 채우기(표에 없는 이름은 {이름} 그대로)
     PC.t.error(err)                             오류 응답 → 보일 글자: 응답 message(본체가 지금 언어로 푼 구체 문구) → error.<code> 일반 문구 → message_ko → code
     PC.t.ready()                                표를 아직 못 받았으면 받는다(동시에 여러 곳이 불러도 요청 하나). Promise<lang>
     PC.t.load()                                 표를 다시 받는다(언어를 바꾼 뒤 — winset-lang.js). 언어·판이 바뀌었으면 구독자에게 알린다
     PC.t.onChange(fn)                           언어가 바뀌면(처음 받을 때 포함) fn(lang). 끊는 함수를 돌려준다
     PC.t.errorMessage(err)                      PC.t.error 의 별칭(같은 함수 — T-B4b 가 둘을 하나로 합쳤다)
     PC.t.pick(응답, '이름')                      응답의 글자 칸 — '이름' → 옛 '이름_ko' 순서(D-2 이행 기간)
     PC.t.has(키)                                키가 지금 표에 있는가(누락 목록에 적지 않는다 — 응답의 언어 중립 코드 → 표 키 대응에 쓴다, R13 T-F 5)
     PC.t.lazy('접두어.', ['코드', …])            코드 → 문구 getter 객체(옛 사전 `T.XXX_LABEL[코드]` 모양 유지 — 읽을 때마다 지금 언어)
     PC.t.lang() · PC.t.isLoaded() · PC.t.missing() · PC.t.shapeError(what)

   옛 이름 `PC.wsText`(ensure·t·errorText·load·onChange·shapeError·lang·isLoaded·missing)는 같은 함수의 별칭으로 남는다 — 지금 쓰는 화면은
   그대로 돈다. 새 코드는 `PC.t` 를 쓴다. 본체 응답이 이 판의 표와 같은 판인지는 `version` 으로 본다. */
(function (global) {
  const PC = global.PC;
  const MIN_VERSION = 1;
  const own = Object.prototype.hasOwnProperty;
  let table = {};
  let lang = 'ko';
  let version = 0;
  let loaded = false;
  const missing = [];
  const listeners = [];

  function lookup(key) {
    return own.call(table, key) ? table[key] : undefined;
  }

  /** 키 → 지금 언어 문구. 표에 없으면 키 그대로(그리고 누락 목록에 한 번 적는다 — 표를 받은 뒤의 누락만: 받기 전에 그린 틀은
      받자마자 다시 그려지므로 누락이 아니다). params = { 이름: 값 }. */
  function t(key, params) {
    const s = lookup(key);
    if (typeof s !== 'string') {
      if (loaded && missing.indexOf(key) < 0) missing.push(key);
      return String(key);
    }
    if (!params) return s;
    return s.replace(/\{([a-z0-9_]+)\}/g, (m, name) => (own.call(params, name) ? String(params[name]) : m));
  }

  /** 오류 응답({code, message, message_ko}) → 보일 글자 — 화면 전체가 쓰는 하나뿐인 함수(옛 `errorText`·`errorMessage` 는 별칭).
      순서: 본체가 **지금 언어로** 푼 구체 문구 `message`(SPEC-R13 D-2 — 어느 필드가 틀렸는지 같은 말이 일반 문구에 가려지지 않게) → 코드의 일반 문구
      `error.<code>`(화면이 만든 연결·시간 초과 오류처럼 `message` 가 없을 때) → 옛 `message_ko`(한 판 동안 함께 온다) → 코드. 화면이 응답 모양을 못 알아본
      경우(BAD_SHAPE)는 화면 쪽 문구. 화면이 오류를 만들 때는 `message` 에 코드 글자를 넣지 않는다(그러면 그 글자가 그대로 보인다). */
  function errorText(err) {
    if (!err) return t('winset.ui.err_unknown');
    if (err.code === 'BAD_SHAPE') return t('winset.ui.err_shape');
    if (typeof err.message === 'string' && err.message) return err.message;
    const known = lookup('error.' + String(err.code || '').toLowerCase());
    if (typeof known === 'string') return known;
    if (typeof err.message_ko === 'string' && err.message_ko) return err.message_ko;
    return err.code ? String(err.code) : t('winset.ui.err_unknown');
  }

  /** 본체 응답 객체의 글자 칸: 언어 중립 이름 `name` → 옛 `name_ko`(SPEC-R13 D-2 — 한 판 동안 둘이 함께 온다, 화면 이전이 끝나면 T-B4 가 `_ko` 를 뺀다).
      둘 다 없으면 ''. 화면은 `_ko` 이름을 직접 쓰지 않고 이 함수로 읽는다 — 응답이 바뀌어도 화면 코드는 그대로다. */
  function pick(obj, name) {
    if (!obj || typeof obj !== 'object') return '';
    if (typeof obj[name] === 'string') return obj[name];
    return typeof obj[name + '_ko'] === 'string' ? obj[name + '_ko'] : '';
  }

  /** pick 의 배열판 — 응답의 목록 칸: `name` → 옛 `name_ko`. 둘 다 배열이 아니면 [] . */
  function pickList(obj, name) {
    if (!obj || typeof obj !== 'object') return [];
    if (Array.isArray(obj[name])) return obj[name];
    return Array.isArray(obj[name + '_ko']) ? obj[name + '_ko'] : [];
  }

  /** 키가 지금 표에 있는가(없을 때 키 그대로 보이는 t() 와 달리 누락 목록에도 적지 않는다 — 코드 → 키 대응을 "있으면 쓴다" 로 쓸 때). */
  function has(key) {
    return typeof lookup(key) === 'string';
  }

  function shapeError(what) {
    return { code: 'BAD_SHAPE', message: 'bad shape: ' + what };
  }

  /** 언어 바뀜 구독. 끊는 함수를 돌려준다. */
  function onChange(fn) {
    listeners.push(fn);
    return () => {
      const i = listeners.indexOf(fn);
      if (i >= 0) listeners.splice(i, 1);
    };
  }

  /** 구독자에게 알린다 — 한 화면이 다시 그리다 실패해도 나머지 화면은 다시 그린다(실패는 콘솔에만). */
  function notify() {
    listeners.slice().forEach((fn) => {
      try {
        fn(lang);
      } catch (e) {
        if (global.console && global.console.error) global.console.error('PC.t onChange', e);
      }
    });
  }

  /** 표를 받아 둔다. 언어가 바뀌었거나 처음이면 구독자에게 알린다. 응답 모양이 다르면 reject({code:'BAD_SHAPE'}). */
  async function load() {
    const r = await PC.bridge.call('i18n.table');
    if (!r || typeof r !== 'object' || typeof r.lang !== 'string' || typeof r.version !== 'number'
      || !r.table || typeof r.table !== 'object' || Array.isArray(r.table)) throw shapeError('i18n.table');
    if (r.version < MIN_VERSION) throw shapeError('i18n.table version ' + r.version);
    const changed = !loaded || r.lang !== lang || r.version !== version;
    table = r.table;
    lang = r.lang;
    version = r.version;
    loaded = true;
    if (changed) notify();
    return lang;
  }

  let loading = null;

  /** 아직 못 받았으면 받는다(동시에 여러 곳이 불러도 요청은 하나). 이미 받았으면 바로 끝난다. */
  function ensure() {
    if (loaded) return Promise.resolve(lang);
    if (!loading) loading = load().finally(() => { loading = null; });
    return loading;
  }

  /** 이름 → 문구 getter 객체(R13 T-B3). `lazy('dash.storage.cat.', ['regenerable', …])` → `{ regenerable: <getter> }` — 읽을 때마다 지금 언어로 찾는다.
      names 가 배열이면 이름 = 키 꼴, 객체면 { 이름: '키 꼴' }. 화면 코드의 옛 사전 모양(`T.RESULT_LABEL[code]`)을 그대로 두려고 쓴다. 표에 없는 코드는 속성이 없다(undefined). */
  function lazy(prefix, names, params) {
    const map = Array.isArray(names) ? names.reduce((o, n) => { o[n] = n; return o; }, {}) : names;
    const out = {};
    Object.keys(map).forEach((name) => {
      Object.defineProperty(out, name, { enumerable: true, get: () => t(prefix + map[name], params) });
    });
    return out;
  }

  const getLang = () => lang;
  const isLoaded = () => loaded;
  const missingList = () => missing.slice();

  // 공통 이름: PC.t(key, params) + 도우미
  const api = (key, params) => t(key, params);
  api.error = errorText;
  api.errorMessage = errorText; // 별칭 — 대시보드 1부 화면(T-B2)이 쓰는 이름
  api.ready = ensure;
  api.load = load;
  api.onChange = onChange;
  api.lang = getLang;
  api.isLoaded = isLoaded;
  api.missing = missingList;
  api.shapeError = shapeError;
  api.pick = pick;
  api.pickList = pickList;
  api.has = has;
  api.lazy = lazy;
  PC.t = api;

  // 옛 이름(별칭) — 같은 함수다
  PC.wsText = {
    ensure: ensure,
    t: t,
    errorText: errorText,
    load: load,
    onChange: onChange,
    shapeError: shapeError,
    lang: getLang,
    isLoaded: isLoaded,
    missing: missingList,
  };
})(window);
