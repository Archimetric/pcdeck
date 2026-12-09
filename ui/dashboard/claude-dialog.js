'use strict';
/* "Claude Code 연결" 확인 대화상자.
   오버레이 함정(오버레이 클릭 흡수 함정 — 프로젝트 CLAUDE.md 알려진 함정 참고): 대화상자는 **열 때 DOM 에 넣고 닫으면 DOM 에서 뺀다.**
   display:none · inert · 투명한 덮개로 남겨 두지 않는다 — 닫힌 뒤에는 이 파일이 만든 노드가 문서에 하나도 없어야 한다.
   표준 <dialog> + showModal 을 쓰므로 화면 전체를 덮는 래퍼가 없다(배경은 ::backdrop). 한 번에 하나만 열린다.
   저장공간 탭의 대화상자 호스트는 그 탭이 숨겨지면 같이 안 보이므로, 이 대화상자는 문서 body 에 직접 붙인다. */
(function (global) {
  const PC = global.PC;
  const h = PC.dom.h;
  let serial = 0;
  let current = null;

  /** spec = { title, body: 노드(들), buttons: [{ key, label, kind: 'primary'|'danger'|'', onClick(handle) }] }. 돌려주는 handle = { el, close(), button(key) }. */
  function open(spec) {
    if (current) current.close();
    serial += 1;
    const titleId = 'claude-dlg-title-' + serial;
    const opener = document.activeElement;
    const buttons = {};
    let closed = false;
    const footer = h('div', { class: 'dlg-actions' });
    const handle = {
      close: function () {
        if (closed) return;
        closed = true;
        if (current === handle) current = null;
        if (dlg.parentNode) dlg.parentNode.removeChild(dlg);
        if (opener && opener.isConnected && typeof opener.focus === 'function') opener.focus();
      },
      button: function (key) { return buttons[key]; },
    };
    const dlg = h('dialog', { class: 'stor-dialog claude-dialog', 'aria-labelledby': titleId, 'aria-modal': 'true' },
      h('h2', { id: titleId, text: spec.title }), h('div', { class: 'dlg-body' }, spec.body), footer);
    spec.buttons.forEach((b) => {
      const el = h('button', { type: 'button', class: b.kind || '', text: b.label, on: { click: () => { if (b.onClick) b.onClick(handle); } } });
      buttons[b.key] = el;
      footer.appendChild(el);
    });
    handle.el = dlg;
    dlg.addEventListener('close', () => handle.close());
    dlg.addEventListener('cancel', () => handle.close());
    document.body.appendChild(dlg);
    if (typeof dlg.showModal === 'function') dlg.showModal();
    else dlg.setAttribute('open', '');
    current = handle;
    // 되돌릴 수 없는 쪽(연결 · 해제)이 아니라 [취소] 에 처음 초점을 둔다
    const first = buttons.cancel || footer.firstChild;
    if (first && typeof first.focus === 'function') first.focus();
    return handle;
  }

  function isOpen() {
    return current !== null;
  }

  function closeAll() {
    if (current) current.close();
  }

  global.PC.claudeDialog = { open: open, isOpen: isOpen, closeAll: closeAll };
})(window);
