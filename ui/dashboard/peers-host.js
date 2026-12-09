'use strict';
/* [새 기기 추가] — 호스트 쪽 흐름(PAIRING-SPEC §6.2 P0·P0a·P2~P5·P3a, §6.8 C-2, N-06).
   단계는 pairing.status 의 host.phase 를 따른다(peers.js 가 진행 중에는 1초마다 읽어 onStatus 로 넘긴다):
     waiting·connected·checking → 코드 대화상자(코드 · "이 PC: 꼬리표" · 남은 시간 · [새 코드 만들기] · [숨기기] · [대기 끝내기])
     approval → 승인 창(peers-approve.js)   committing → "저장하는 중"   locked → 잠김 안내 + [새 코드 만들기]   idle → 결과 한 줄
   **코드(I-P1)**: 코드는 start_host·new_code·current_code 응답에서만 오고 이 대화상자의 #peers-code 한 곳에만 넣는다(dataset·다른 노드·
   기록 없음). 대화상자를 숨기거나 닫으면 변수도 비우고, 다시 볼 때 current_code 로 다시 읽는다. 승인 창으로 바뀌면 코드 노드는 DOM 에서 빠진다.
   틀린 횟수가 늘면 호스트가 코드를 바꿨으므로 current_code 로 다시 읽고, 경고는 출발 주소로만 쓴다(N-06 — 인증 전 이름 없음). */
(function (global) {
  const PC = global.PC;
  const h = PC.dom.h;
  const X = PC.peersText;
  const T = X.T;
  const CODE_PHASES = ['waiting', 'connected', 'checking'];
  const SESSION_PHASES = ['connected', 'checking', 'approval', 'committing'];

  const st = {
    active: false, phase: null, code: null, tag: '', tailscale: false, left: 0, lockedLeft: 0, wrong: 0, source: '',
    warning: null, error: null, hidden: false, sent: false, approval: null, view: null, dlg: null, group: null, reading: false,
  };

  function call(cmd, args, ms) {
    return PC.bridge.call(cmd, args, ms);
  }

  function group(phase) {
    if (CODE_PHASES.indexOf(phase) >= 0) return 'code';
    return phase;
  }

  // ---------- 그리기 ----------

  function codeBody() {
    const lines = [];
    if (st.code) {
      lines.push(h('p', { class: 'muted', text: T.HOST_CODE_LABEL }));
      lines.push(h('p', { class: 'peers-code', id: 'peers-code', text: X.fmtCode(st.code) }));
    }
    lines.push(h('p', { class: 'strong-line', id: 'peers-host-tag', text: T.HOST_TAG(st.tag) }));
    lines.push(h('p', { class: 'hint', text: T.HOST_TAG_HINT(st.tag) }));
    lines.push(h('p', { class: 'status', id: 'peers-host-left', text: T.HOST_LEFT(X.seconds(st.left)) }));
    if (st.tailscale) lines.push(h('p', { class: 'hint', text: T.HOST_TAILSCALE_ON }));
    if (st.phase === 'connected') lines.push(h('p', { class: 'status pending', id: 'peers-host-phase', text: T.HOST_PEER_CONNECTED(st.source) }));
    if (st.phase === 'checking') lines.push(h('p', { class: 'status pending', id: 'peers-host-phase', text: T.HOST_CHECKING(st.source) }));
    if (st.warning) lines.push(h('p', { class: 'note warn', id: 'peers-host-warning', role: 'alert', text: st.warning }));
    if (st.wrong > 0) lines.push(h('p', { class: 'hint', id: 'peers-host-wrong', text: T.HOST_WRONG_COUNT(st.wrong) }));
    lines.push(h('p', { class: 'hint', text: T.HOST_NEW_CODE_HINT }));
    if (st.error) lines.push(h('p', { class: 'status error', id: 'peers-host-error', text: st.error }));
    return lines;
  }

  function spec(focusChange) {
    const g = group(st.phase);
    const base = { title: T.HOST_TITLE, onDismiss: hide };
    if (g === 'approval' && st.approval) {
      st.view = PC.peersApprove.build(st.approval, st.sent);
      return Object.assign(base, {
        title: T.APPROVE_TITLE,
        body: st.view.nodes.concat(st.error ? [h('p', { class: 'status error', id: 'peers-host-error', text: st.error })] : []),
        buttons: PC.peersApprove.buttons(st.sent, reject, () => approve(st.view.perm())),
        focus: focusChange ? st.view.focus : undefined,
      });
    }
    st.view = null;
    if (g === 'committing') {
      return Object.assign(base, { body: [h('p', { class: 'status pending', text: T.HOST_COMMITTING })], buttons: [], focus: focusChange ? null : undefined });
    }
    if (g === 'locked') {
      return Object.assign(base, {
        body: [
          h('p', { class: 'note warn', id: 'peers-host-locked', role: 'alert', text: T.HOST_LOCKED(X.minSec(st.lockedLeft)) }),
          st.wrong > 0 ? h('p', { class: 'hint', text: T.HOST_WRONG_COUNT(st.wrong) }) : null,
          st.error ? h('p', { class: 'status error', id: 'peers-host-error', text: st.error }) : null,
        ],
        buttons: [{ key: 'new_code', label: T.HOST_NEW_CODE, kind: 'primary', onClick: newCode }, { key: 'hide', label: T.CLOSE, onClick: hide }],
        focus: focusChange ? 'new_code' : undefined,
      });
    }
    return Object.assign(base, {
      body: codeBody(),
      buttons: [
        { key: 'new_code', label: T.HOST_NEW_CODE, onClick: newCode },
        { key: 'hide', label: T.HOST_HIDE, onClick: hide },
        { key: 'cancel', label: T.HOST_CANCEL, kind: 'danger', onClick: cancel },
      ],
      focus: focusChange ? 'hide' : undefined,
    });
  }

  /** 대시보드가 이 탭을 보이고 있고 사용자가 숨기지 않았으면 대화상자를 열거나 바꾼다. */
  function render(forceFocus) {
    const g = group(st.phase);
    const changed = forceFocus || g !== st.group;
    st.group = g;
    if (!st.active || st.hidden || !PC.peers.visible()) {
      if (st.dlg) { st.dlg.close(); st.dlg = null; }
      PC.peers.renderPairLine();
      return;
    }
    if (st.dlg && st.dlg.isOpen()) {
      // 승인 창을 다시 그리면 고른 권한이 초기화되므로, 남은 시간만 바꾼다
      if (!changed && g === 'approval' && st.view) {
        st.view.setLeft(st.approval.remaining_ms);
      } else {
        st.dlg.update(spec(changed));
      }
    } else {
      st.dlg = PC.peersDialog.open(spec(true));
    }
    PC.peers.renderPairLine();
  }

  // ---------- 동작 ----------

  function setCode(v) {
    st.code = v.code;
    st.tag = v.tag;
    st.tailscale = !!v.tailscale;
    st.left = v.expires_in_ms;
  }

  function start(tailscale) {
    st.error = null;
    return call('pairing.start_host', { tailscale: !!tailscale }, 15000).then((v) => {
      st.active = true;
      st.phase = 'waiting';
      st.wrong = 0;
      st.warning = null;
      st.hidden = false;
      st.sent = false;
      st.source = '';
      setCode(v);
      render(true);
      PC.peers.setPairMessage('', '');
      PC.peers.kick();
    }, (e) => {
      PC.peers.setPairMessage(PC.t.errorMessage(e), 'error');
    });
  }

  function readCode() {
    if (st.reading) return;
    st.reading = true;
    call('pairing.current_code').then((v) => {
      st.reading = false;
      // 그사이 단계가 바뀌었거나 숨겼거나 탭을 떠났다 — 코드를 들고 있지 않는다
      if (CODE_PHASES.indexOf(st.phase) < 0 || st.hidden || !PC.peers.visible()) return;
      setCode(v);
      render(false);
    }, () => { st.reading = false; });
  }

  function newCode() {
    st.error = null;
    call('pairing.new_code', undefined, 15000).then((v) => {
      st.phase = 'waiting';
      st.warning = null;
      setCode(v);
      st.hidden = false;
      render(true);
      PC.peers.kick();
    }, (e) => {
      st.error = PC.t.errorMessage(e);
      render(true);
    });
  }

  function hide() {
    st.hidden = true;
    st.code = null; // 숨긴 동안 코드를 들고 있지 않는다(다시 볼 때 current_code)
    if (st.dlg) { st.dlg.close(); st.dlg = null; }
    st.group = null;
    PC.peers.renderPairLine();
  }

  function reopen() {
    if (!st.active) return;
    st.hidden = false;
    st.group = null;
    if (CODE_PHASES.indexOf(st.phase) >= 0) readCode();
    render(true);
  }

  function cancel() {
    st.error = null;
    call('pairing.cancel', { role: 'host' }).then(() => finish({ result: 'cancelled' }), (e) => {
      st.error = PC.t.errorMessage(e);
      render(true);
    });
  }

  function approve(perm) {
    st.error = null;
    call('pairing.approve', { perm: perm, role: 'host' }).then(() => {
      st.sent = true;
      render(true);
    }, (e) => {
      st.error = PC.t.errorMessage(e);
      render(true);
    });
  }

  function reject() {
    st.error = null;
    call('pairing.reject', { role: 'host' }).then(() => { PC.peers.kick(); }, (e) => {
      st.error = PC.t.errorMessage(e);
      render(true);
    });
  }

  function finish(last) {
    const r = last && last.result;
    const text = r === 'approved' ? T.HOST_DONE : r === 'expired' ? T.HOST_EXPIRED : r === 'rejected' ? T.HOST_REJECTED
      : r === 'cancelled' ? T.HOST_CANCELLED : T.HOST_ENDED;
    st.active = false;
    st.phase = 'idle';
    st.code = null;
    st.approval = null;
    st.view = null;
    st.group = null;
    if (st.dlg) { st.dlg.close(); st.dlg = null; }
    PC.peers.setPairMessage(text, r === 'approved' ? 'applied' : '');
    PC.peers.renderPairLine();
    PC.peers.refresh(true);
  }

  /** pairing.status 의 host 칸 하나. */
  function onStatus(host) {
    if (!host) return;
    const prev = st.phase;
    if (host.phase === 'idle') {
      if (st.active) finish(host.last);
      return;
    }
    st.active = true;
    st.phase = host.phase;
    st.tag = host.tag || st.tag;
    st.tailscale = !!host.tailscale;
    if (typeof host.expires_in_ms === 'number') st.left = host.expires_in_ms;
    st.lockedLeft = typeof host.locked_remaining_ms === 'number' ? host.locked_remaining_ms : 0;
    if (host.source) st.source = host.source;
    let reread = false;
    if (typeof host.wrong_count === 'number') {
      if (host.wrong_count > st.wrong) {
        const src = host.source || st.source || '?';
        st.warning = SESSION_PHASES.indexOf(prev) >= 2 ? T.HOST_NOT_APPROVED(src) : T.HOST_WRONG(src);
        reread = true;
        st.code = null; // 폐기된 옛 코드를 새 코드가 올 때까지 보이지 않는다
      }
      st.wrong = host.wrong_count;
    }
    if (host.phase === 'approval') {
      st.code = null; // 승인 창에는 코드가 없다(I-P1)
      st.approval = host.approval;
      if (prev !== 'approval') { st.sent = false; st.hidden = false; st.error = null; }
    } else {
      st.approval = null;
    }
    if (host.phase === 'locked') st.code = null;
    if (CODE_PHASES.indexOf(host.phase) >= 0 && !st.hidden && PC.peers.visible()) {
      if (!st.code || reread || CODE_PHASES.indexOf(prev) < 0) readCode();
    }
    render(false);
  }

  /** 카드에 보일 한 줄(대화상자를 숨겼을 때). */
  function line() {
    if (!st.active) return null;
    if (st.phase === 'locked') return T.HOST_LOCKED_LINE;
    return T.HOST_WAITING_LINE(st.tag, X.seconds(st.left));
  }

  /** 탭을 떠날 때(main.js) — 대화상자만 닫고 대기는 그대로. 돌아오면 상태를 다시 읽어 연다. */
  function closeDialog() {
    if (st.dlg) { st.dlg.close(); st.dlg = null; }
    st.code = null;
    st.group = null;
  }

  global.PC.peersHost = {
    start: start, onStatus: onStatus, reopen: reopen, hide: hide, closeDialog: closeDialog, line: line,
    active: () => st.active, hidden: () => st.hidden, phase: () => st.phase,
  };
})(window);
