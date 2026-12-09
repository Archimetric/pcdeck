'use strict';
/* DOM 만들기 도우미. 화면의 글자는 언제나 textContent 로만 넣는다 — 본체가 준 값(프로그램 이름·오류 문구)이
   마크업으로 해석될 길이 없다. 문자열을 마크업으로 바꾸는 속성은 쓰지 않는다. */
(function (global) {
  /** 발표 모드(F-01.15)에서 프로그램 이름 대신 보이는 글자 (본체 text.rs 의 MASK 와 같다). */
  const MASK = '●●●';

  function append(el, kid) {
    if (kid === null || kid === undefined || kid === false) return;
    if (Array.isArray(kid)) kid.forEach((k) => append(el, k));
    else if (typeof kid === 'string' || typeof kid === 'number') el.appendChild(document.createTextNode(String(kid)));
    else el.appendChild(kid);
  }

  /** h('p', {class: 'hint', text: '...'}, 자식…) — props: class, text, on:{이벤트: 함수}, data:{키: 값}, 그 밖은 속성. */
  function h(tag, props, ...kids) {
    const el = document.createElement(tag);
    if (props) {
      Object.keys(props).forEach((k) => {
        const v = props[k];
        if (v === undefined || v === null || v === false) return;
        if (k === 'class') el.className = v;
        else if (k === 'text') el.textContent = v;
        else if (k === 'on') Object.keys(v).forEach((ev) => el.addEventListener(ev, v[ev]));
        else if (k === 'data') Object.keys(v).forEach((d) => { el.dataset[d] = v[d]; });
        else if (k === 'value' || k === 'checked' || k === 'disabled' || k === 'hidden') el[k] = v;
        else el.setAttribute(k, v === true ? '' : v);
      });
    }
    kids.forEach((kid) => append(el, kid));
    return el;
  }

  /** 자식을 모두 지우고 새로 채운다. */
  function fill(el, ...kids) {
    el.textContent = '';
    kids.forEach((kid) => append(el, kid));
    return el;
  }

  global.PC = global.PC || {};
  global.PC.dom = { h: h, fill: fill, MASK: MASK };
})(window);
