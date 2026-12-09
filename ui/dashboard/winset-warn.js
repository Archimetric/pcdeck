'use strict';
/* 위험 경고 창 (F-24.6 · F-24.7 · AC-74 · 03 §2.3 "위험 경고 창").
   - 위험 항목만 목록(항목마다 체크 상자 기본 켬 · 이름 · 등급 배지 S·I·B 글자 · 잃는 것 한 줄 `warn`). 일반 문구만 있는 행은 만들지 않는다.
   - 체크된 위험 항목에 되돌릴 수 없는(I) 것이 하나라도 있으면 첫 줄에 "되돌릴 수 없습니다"(본체가 준 문구).
   - **기본 선택 = [취소]**: 처음 초점·Enter·Esc·창 닫기 모두 [취소]. [실행] 은 따로 눌러야 하고 체크가 하나도 없으면 비활성.
   - 적용 중 [취소] 는 "묶음 전체 취소 / 위험 항목만 빼고 진행" 을 다시 묻는다(기본 = 전체 취소). 되돌리기(revert)는 위험 항목을 빼고 진행할 수 없어
     (본체가 위험 키 집합 전체를 요구한다) 체크는 잠기고 [취소] 는 곧바로 취소다.
   결과 약속: ask(spec) → { action: 'run', keys } | { action: 'cancel_all' } | { action: 'skip_risk' }. */
(function (global) {
  const PC = global.PC;
  const h = PC.dom.h;
  const t = (key, params) => PC.wsText.t(key, params);

  /** spec = { kind: 'apply'|'revert', locked?: 참이면 체크 잠금 + [취소] 는 곧바로 취소, riskItems: [{key, name, warn, irreversible, risk_reasons}], othersCount, firstLine }. */
  function ask(spec) {
    return new Promise((resolve) => {
      let done = false;
      let handle = null;
      // 체크 잠금: 되돌리기(본체가 위험 키 집합 전체를 요구) · spec.locked(도구 탭 기본 앱·저장공간 새 규칙 — 위험 토큰이 고른 위험 항목 집합 전체에 묶인다, R12-T6)
      const locked = spec.kind === 'revert' || spec.locked === true;
      const finish = (result) => {
        if (done) return;
        done = true;
        if (handle) handle.close();
        resolve(result);
      };

      const first = h('p', { class: 'ws-irrev', role: 'alert', hidden: true });
      const boxes = [];
      const list = h('ul', { class: 'ws-warn-list' });
      spec.riskItems.forEach((it) => {
        const input = h('input', { type: 'checkbox', checked: true, disabled: locked, 'aria-label': it.name });
        input.addEventListener('change', refresh);
        boxes.push({ item: it, input: input });
        list.appendChild(h('li', { class: 'ws-warn-item' },
          h('label', { class: 'check' }, input, h('span', { class: 'ws-warn-name', text: it.name }), PC.wsUi.gradeBadge('risk', it.risk_reasons)),
          h('p', { class: 'ws-warn-loss', text: it.warn || t('winset.ui.warn_missing') })));
      });
      const body = [first, list];
      if (spec.othersCount > 0) body.push(h('p', { class: 'hint', text: t('winset.ui.warn_others', { n: spec.othersCount }) }));

      function checkedItems() {
        return boxes.filter((b) => b.input.checked).map((b) => b.item);
      }

      function refresh() {
        const on = checkedItems();
        const irreversible = on.some((i) => i.irreversible);
        first.hidden = !irreversible;
        first.textContent = irreversible ? (spec.firstLine || t('winset.warn.irreversible_first_line')) : '';
        if (handle) handle.button('run').disabled = on.length === 0;
      }

      /** [취소] · Esc · 창 닫기 — 모두 같은 길. */
      function cancel() {
        if (done) return;
        if (locked) { finish({ action: 'cancel_all' }); return; }
        askCancelKind().then(finish);
      }

      handle = PC.wsUi.openDialog({
        title: t('winset.warn.title'),
        body: body,
        focus: 'cancel',
        buttons: [
          { key: 'cancel', label: t('winset.warn.button_cancel'), onClick: cancel },
          { key: 'run', label: t('winset.warn.button_run'), kind: 'danger', onClick: () => finish({ action: 'run', keys: checkedItems().map((i) => i.key) }) },
        ],
        onDismiss: cancel,
        onAbort: () => finish({ action: 'cancel_all' }),
      });
      refresh();
    });
  }

  /** 묶음 전체를 취소할지, 위험 항목만 빼고 진행할지 — 기본(처음 초점·Esc) = 전체 취소. */
  function askCancelKind() {
    return new Promise((resolve) => {
      let handle = null;
      const pick = (action) => { if (handle) handle.close(); resolve({ action: action }); };
      handle = PC.wsUi.openDialog({
        title: t('winset.warn.title'),
        body: h('p', { text: t('winset.warn.cancel_ask') }),
        focus: 'cancel_all',
        buttons: [
          { key: 'cancel_all', label: t('winset.warn.cancel_all'), onClick: () => pick('cancel_all') },
          { key: 'skip_risk', label: t('winset.warn.skip_risk'), onClick: () => pick('skip_risk') },
        ],
        onDismiss: () => pick('cancel_all'),
        onAbort: () => pick('cancel_all'),
      });
    });
  }

  global.PC.wsWarn = { ask: ask };
})(window);
