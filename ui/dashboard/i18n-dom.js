'use strict';
/* 정적 화면 글자 채우기 (R13 T-B2 · SPEC-R13 D-1 · F-36.1). index.html 의 글자는 모두 문구 표 키이고, 이 파일이 표를 받은 뒤·언어가 바뀔 때마다 채운다.

   표시:
     data-t="키"                 요소의 글자(textContent)
     data-t-aria-label="키"      속성 aria-label (placeholder·title·alt 도 같은 꼴: data-t-<속성>)
   표를 받기 전에는 비어 있다(받자마자 채운다 — PC.t.onChange 는 처음 받을 때도 부른다). 키가 표에 없으면 키 그대로 보인다(누락이 눈에 띈다).
   `<html lang>` 도 지금 언어를 따른다. 화면 코드가 그린 동적 글자는 건드리지 않는다 — data-t 가 붙은 요소만. */
(function (global) {
  const PC = global.PC;
  const ATTRS = ['aria-label', 'placeholder', 'title', 'alt'];

  /** root 아래(root 자신 포함)의 data-t 를 지금 언어로 채운다. */
  function apply(root) {
    if (!PC.t.isLoaded()) return 0;
    let n = 0;
    const visit = (el) => {
      const key = el.getAttribute ? el.getAttribute('data-t') : null;
      if (key) {
        el.textContent = PC.t(key);
        n += 1;
      }
      ATTRS.forEach((a) => {
        const k = el.getAttribute ? el.getAttribute('data-t-' + a) : null;
        if (k) {
          el.setAttribute(a, PC.t(k));
          n += 1;
        }
      });
      Array.prototype.forEach.call(el.children || [], visit);
    };
    visit(root);
    return n;
  }

  function applyAll() {
    const doc = global.document;
    if (!doc || !PC.t.isLoaded()) return;
    if (doc.documentElement && doc.documentElement.setAttribute) doc.documentElement.setAttribute('lang', PC.t.lang());
    if (doc.body) apply(doc.body);
    doc.title = PC.t('dash.shell.title');
  }

  function start() {
    PC.t.onChange(applyAll);
    // 표를 아직 못 받았으면 받는다(받으면 위 구독이 채운다). 연결이 없으면(PC.bridge.connected 거짓) 받을 수 없다 — main.js 가 안내 줄을 둔다
    PC.t.ready().catch(() => {});
  }

  global.PC.i18nDom = { apply: apply, applyAll: applyAll, start: start };
  start();
})(window);
