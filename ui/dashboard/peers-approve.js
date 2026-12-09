'use strict';
/* 승인 창 본문(PAIRING-SPEC §6.5 · CTO 결정 N-05) — 호스트·조이너가 같은 모양을 쓴다.
   - **세션 확인 값 8글자를 크게**, 이 PC 지문·상대 지문은 작게, 두 화면 대조 문구(필수).
   - 상대 이름은 코드 확인 뒤 hello 로 받은 값(코어가 §21 정규화)만 — textContent 로만 넣는다.
   - 권한 고르기 3칸(보기만 / 깨우기 대행까지 / 제어까지, 기본 보기만 — TD-8·S-05). 기본 초점은 이 고르기('보기만')이고 [연결] 이 아니다.
   - CGNAT·고유 로컬이면 F-05.6 경고, 같은 키를 전에 끊었으면 "<날짜>에 연결을 끊었던 기기". 남은 시간. */
(function (global) {
  const PC = global.PC;
  const h = PC.dom.h;
  const X = PC.peersText;
  const T = X.T;
  let serial = 0;

  /** approval = 코어 approval 칸. 돌려주는 값 = { nodes, focus(초점 둘 요소), perm() — 고른 권한, setLeft(ms) }. */
  function build(approval, sent) {
    serial += 1;
    const name = 'peers-perm-' + serial;
    const def = X.PERM_CHOICES.indexOf(approval.default_perm) >= 0 ? approval.default_perm : 'view';
    const radios = X.PERM_CHOICES.map((p) => h('input', { type: 'radio', name: name, value: p, id: name + '-' + p, checked: p === def,
      disabled: !!sent }));
    const left = h('p', { class: 'hint', id: 'peers-approve-left', text: T.APPROVE_LEFT(X.seconds(approval.remaining_ms)) });
    const nodes = [
      h('p', { class: 'peers-peer' }, h('span', { class: 'muted', text: T.APPROVE_PEER + ': ' }),
        h('strong', { id: 'peers-approve-name', text: approval.peer_name })),
      h('div', { class: 'peers-confirm-box' },
        h('p', { class: 'muted', text: T.APPROVE_CONFIRM_LABEL }),
        h('p', { class: 'peers-confirm', id: 'peers-approve-confirm', 'aria-label': T.APPROVE_CONFIRM_LABEL + ' ' + approval.confirm,
          text: X.fmtConfirm(approval.confirm) })),
      h('p', { class: 'strong-line', text: T.APPROVE_CONFIRM_LEAD }),
      h('p', { class: 'note', id: 'peers-approve-compare', text: T.APPROVE_COMPARE }),
      h('p', { class: 'small peers-fp' },
        h('span', { text: T.APPROVE_MY_FP + ' ' }), h('span', { class: 'mono', id: 'peers-approve-myfp', text: approval.my_fingerprint }),
        h('span', { text: ' · ' + T.APPROVE_PEER_FP + ' ' }), h('span', { class: 'mono', id: 'peers-approve-peerfp', text: approval.peer_fingerprint })),
      approval.shared_address_warning ? h('p', { class: 'note warn', id: 'peers-approve-cgnat', text: T.CGNAT_WARNING }) : null,
      typeof approval.revoked_before_ms === 'number'
        ? h('p', { class: 'note warn', id: 'peers-approve-revoked', text: T.APPROVE_REVOKED_BEFORE(PC.format.dateTime(approval.revoked_before_ms)) })
        : null,
      h('fieldset', { class: 'peers-perm' },
        h('legend', { text: T.APPROVE_PERM_LEGEND }),
        X.PERM_CHOICES.map((p, i) => h('label', { class: 'check', for: name + '-' + p }, radios[i], h('span', { text: X.permLabel(p) })))),
      h('p', { class: 'hint', text: T.APPROVE_PERM_TEXT }),
      sent ? h('p', { class: 'status pending', id: 'peers-approve-sent', role: 'status', text: T.APPROVE_SENT }) : null,
      left,
    ];
    return {
      nodes: nodes,
      focus: radios[X.PERM_CHOICES.indexOf(def)],
      perm: function () {
        const r = radios.filter((x) => x.checked)[0];
        return r ? r.value : 'view';
      },
      setLeft: function (ms) { left.textContent = T.APPROVE_LEFT(X.seconds(ms)); },
    };
  }

  /** 승인 창 단추([거절] 먼저 · [연결] — 기본 초점 없음). 이미 [연결] 을 눌렀으면 [연결] 은 꺼진다. */
  function buttons(sent, onReject, onConnect) {
    return [
      { key: 'reject', label: T.APPROVE_REJECT, onClick: onReject },
      { key: 'connect', label: T.APPROVE_CONNECT, kind: 'primary', disabled: !!sent, onClick: onConnect },
    ];
  }

  global.PC.peersApprove = { build: build, buttons: buttons };
})(window);
