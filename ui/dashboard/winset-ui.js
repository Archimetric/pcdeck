'use strict';
/* "Windows 설정" 탭의 공용 화면 부품 — 대화상자 · 등급 배지 · 위험 사유 글자.
   오버레이 함정(오버레이 클릭 흡수 함정 — 프로젝트 CLAUDE.md 알려진 함정 참고): 대화상자는 **열 때 DOM 에 넣고 닫으면 DOM 에서 뺀다.**
   display:none · inert · 투명한 덮개로 남겨 두지 않는다 — 닫힌 뒤에는 이 파일이 만든 노드가 문서에 하나도 없어야 한다.
   표준 <dialog> + showModal 을 쓰므로 화면 전체를 덮는 래퍼 요소가 없다(배경은 ::backdrop). 한 번에 하나만 열린다.
   Esc·창 닫기(cancel 이벤트)는 대화상자를 그냥 닫지 않고 spec.onDismiss 로 보낸다 — 경고 창에서는 그것이 [취소] 와 같다.
   closeAll() 은 spec.onAbort(없으면 그냥 닫기)로 닫는다 — 기다리는 흐름이 영영 멈추지 않게 취소로 알린다. */
(function (global) {
  const PC = global.PC;
  const h = PC.dom.h;
  const t = (key, params) => PC.wsText.t(key, params);
  let serial = 0;
  let current = null;

  /** spec = { title, body: 노드(들), buttons: [{ key, label, kind, disabled, onClick(handle) }], focus: 처음 초점을 둘 단추 키, onDismiss(handle) }.
      돌려주는 handle = { el, close(), button(key) }. */
  function openDialog(spec) {
    if (current) current.close();
    serial += 1;
    const titleId = 'ws-dlg-title-' + serial;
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
      // 탭을 떠나는 등 사용자가 고르지 않고 닫아야 할 때 — 기다리는 쪽이 있으면 spec.onAbort 가 취소로 알린다(그냥 닫으면 영영 기다린다)
      abort: function () { if (spec.onAbort) spec.onAbort(handle); else handle.close(); },
    };
    const dlg = h('dialog', { class: 'stor-dialog ws-dialog', 'aria-labelledby': titleId, 'aria-modal': 'true' },
      h('h2', { id: titleId, text: spec.title }), h('div', { class: 'dlg-body' }, spec.body), footer);
    spec.buttons.forEach((b) => {
      const el = h('button', { type: 'button', class: b.kind || '', text: b.label, disabled: !!b.disabled,
        on: { click: () => { if (b.onClick) b.onClick(handle); } } });
      buttons[b.key] = el;
      footer.appendChild(el);
    });
    handle.el = dlg;
    const dismiss = (ev) => {
      if (ev && typeof ev.preventDefault === 'function') ev.preventDefault();
      if (spec.onDismiss) spec.onDismiss(handle); else handle.close();
    };
    dlg.addEventListener('cancel', dismiss);
    // 브라우저가 cancel 을 건너뛰고 스스로 닫은 경우(Esc 를 연달아 누르면 생긴다)에도 기다리는 흐름이 멈추지 않게 취소로 알린다
    dlg.addEventListener('close', () => { if (!closed) handle.abort(); });
    document.body.appendChild(dlg);
    if (typeof dlg.showModal === 'function') dlg.showModal();
    else dlg.setAttribute('open', '');
    current = handle;
    // 되돌릴 수 없는 쪽이 아니라 안전한 쪽(기본 = spec.focus, 없으면 첫 단추)에 처음 초점을 둔다 — Enter 가 곧 그 단추다
    const first = buttons[spec.focus] || footer.firstChild;
    if (first && typeof first.focus === 'function') first.focus();
    return handle;
  }

  // 색 클래스만 — 기호(●○▲■)는 두지 않는다: 상태 기호 사전에서 ○ 는 '알 수 없음' 이라 "○ 안전" 이 모순이었다(R13 T-F 10).
  // 등급 배지는 글자(안전/주의/위험 + 위험이면 사유 글자)가 색 말고 하나 더 있는 단서이고 그것으로 충분하다(F-39.4)
  const GRADE = { safe: 'level-unknown', caution: 'level-caution', risk: 'level-danger' };

  /** 등급 배지 — 색에만 기대지 않는다: 글자(안전/주의/위험) + 위험이면 사유 글자 S·I·B. 기호 없이 글자만. */
  function gradeBadge(grade, reasons) {
    const cls = GRADE[grade] || GRADE.safe;
    const letters = grade === 'risk' ? PC.wsModel.reasonLetters(reasons) : [];
    const label = t('winset.grade.' + (GRADE[grade] ? grade : 'safe')) + (letters.length ? ' ' + letters.join('') : '');
    const el = h('span', { class: 'badge ws-grade ' + cls, text: label });
    if (letters.length) el.setAttribute('title', letters.map((l) => t('winset.risk.' + l.toLowerCase())).join(' · '));
    return el;
  }

  /** " · " 로 이은 한 줄(결과 줄·고른 개수 줄)을 마디별 nowrap 조각으로 — 줄이 접혀도 "3개 건너뜀" 처럼 숫자와 단위가 갈라지지 않는다. 글자 내용은 그대로다. */
  function dotted(text) {
    return String(text === undefined || text === null ? '' : text).split(' · ').map((part, i) => [i ? ' · ' : null, h('span', { class: 'ws-nb', text: part })]);
  }

  function isOpen() {
    return current !== null;
  }

  function closeAll() {
    if (current) current.abort();
  }

  global.PC.wsUi = { openDialog: openDialog, gradeBadge: gradeBadge, dotted: dotted, isOpen: isOpen, closeAll: closeAll };
})(window);
