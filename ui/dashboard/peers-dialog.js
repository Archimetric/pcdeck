'use strict';
/* "내 기기" 탭의 대화상자 (호스트 코드 · 연결할 기기 찾기 · 승인 창 · 확인).
   오버레이 함정(오버레이 클릭 흡수 함정 — 프로젝트 CLAUDE.md 알려진 함정 참고): 대화상자는 **열 때 DOM 에 넣고 닫으면 DOM 에서 뺀다.**
   display:none · inert · 투명한 덮개로 남겨 두지 않는다 — 닫힌 뒤에는 이 파일이 만든 노드가 문서에 하나도 없어야 한다.
   표준 <dialog> + showModal 이라 화면 전체를 덮는 래퍼가 없다(배경은 ::backdrop). 한 번에 하나만 열린다.
   탭이 숨겨지면 그 안의 대화상자도 안 보이므로 문서 body 에 직접 붙이고, 탭을 떠날 때 main.js 가 닫는다.
   페어링처럼 단계가 바뀌는 대화상자는 닫았다 열지 않고 update() 로 제목·본문·단추를 바꾼다(코드가 든 본문은 그때 DOM 에서 빠진다).
   **초점**: spec.focus 로 정한다. [연결](key 'connect')에는 처음 초점을 두지 않는다(§6.5 — 엔터 실수 방지) — 요청해도 다른 단추로. */
(function (global) {
  const PC = global.PC;
  const h = PC.dom.h;
  let serial = 0;
  let current = null;

  /** spec = { title, body: 노드(들), buttons: [{ key, label, kind, disabled, onClick(handle) }], focus: 단추 key 또는 요소,
      onDismiss() — Esc 로 닫았을 때 }. 돌려주는 handle = { el, close(), update(spec), button(key), isOpen() }. */
  function open(spec) {
    if (current) current.close();
    serial += 1;
    const titleId = 'peers-dlg-title-' + serial;
    const opener = document.activeElement;
    let buttons = {};
    let closed = false;
    const title = h('h2', { id: titleId });
    const bodyBox = h('div', { class: 'dlg-body' });
    const footer = h('div', { class: 'dlg-actions' });
    const dlg = h('dialog', { class: 'stor-dialog peers-dialog', 'aria-labelledby': titleId, 'aria-modal': 'true' }, title, bodyBox, footer);
    let dismiss = null;

    const handle = {
      el: dlg,
      close: function () {
        if (closed) return;
        closed = true;
        if (current === handle) current = null;
        if (dlg.parentNode) dlg.parentNode.removeChild(dlg);
        if (opener && opener.isConnected && typeof opener.focus === 'function') opener.focus();
      },
      isOpen: function () { return !closed; },
      button: function (key) { return buttons[key]; },
      update: function (next) { render(next); },
    };

    function focusOn(target, restoring) {
      let el = typeof target === 'string' ? buttons[target] : target;
      if (el && el === buttons.connect && !restoring) el = null;
      if (!el) {
        el = Object.keys(buttons).map((k) => buttons[k]).filter((b) => b !== buttons.connect && !b.disabled)[0] || null;
      }
      if (el && typeof el.focus === 'function') el.focus();
    }

    function render(s) {
      // 같은 단계를 다시 그릴 때(남은 시간 등) 초점을 잃지 않게 — 초점이 있던 단추의 key · 요소 id 를 기억했다가 되돌린다
      const act = document.activeElement;
      const keep = act && dlg.contains && dlg.contains(act) ? { key: act.dataset ? act.dataset.key : '', id: act.id || '' } : null;
      title.textContent = s.title;
      PC.dom.fill(bodyBox, s.body);
      footer.textContent = '';
      buttons = {};
      (s.buttons || []).forEach((b) => {
        const el = h('button', { type: 'button', class: b.kind || '', text: b.label, disabled: !!b.disabled, data: { key: b.key },
          on: { click: () => { if (b.onClick) b.onClick(handle); } } });
        buttons[b.key] = el;
        footer.appendChild(el);
      });
      dismiss = s.onDismiss || null;
      if (s.focus !== undefined) focusOn(s.focus);
      else if (keep && keep.key && buttons[keep.key]) focusOn(buttons[keep.key], true);
      else if (keep && keep.id) focusOn(document.getElementById(keep.id), true);
    }

    // Esc(cancel) · 닫기(close) — 둘 다 DOM 에서 뺀다
    dlg.addEventListener('cancel', (ev) => {
      if (ev && typeof ev.preventDefault === 'function') ev.preventDefault();
      const f = dismiss;
      handle.close();
      if (f) f();
    });
    dlg.addEventListener('close', () => handle.close());
    render(Object.assign({ focus: null }, spec));
    document.body.appendChild(dlg);
    if (typeof dlg.showModal === 'function') dlg.showModal();
    else dlg.setAttribute('open', '');
    current = handle;
    focusOn(spec.focus === undefined ? null : spec.focus);
    return handle;
  }

  function isOpen() {
    return current !== null;
  }

  function closeAll() {
    if (current) current.close();
  }

  global.PC.peersDialog = { open: open, isOpen: isOpen, closeAll: closeAll };
})(window);
