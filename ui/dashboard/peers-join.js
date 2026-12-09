'use strict';
/* [연결할 기기 찾기] — 조이너 쪽 흐름(PAIRING-SPEC §5.1·§5.3·§6.2 P1~P5, §6.8 C-1, N-07).
   - 고르기(이 화면만의 단계 'pick'): pairing.discover 결과 = "대기 중인 PC · 꼬리표" 목록. **같은 꼬리표가 두 주소에서 온 항목
     (selectable:false)에는 누를 수 있는 요소를 만들지 않고** 코어가 준 흉내 경고를 그대로 보인다(N-07 — 화면이 강제, join 직전에도 막음).
     목록이 비면 코어의 empty_text. 아래에 [주소 직접 입력] — 100.64/10 을 적으면 F-05.6 경고 + 확인 체크 뒤에만 [이 주소로 연결].
   - 그 뒤는 pairing.status 의 joiner.phase: connecting → need_code(6자리 입력) → checking → approval(승인 창) → waiting_peer → done | failed.
   - 실패 문구는 코어가 준 fail_text 를 그대로(새 조이너 실패 문구 — 어느 쪽이 틀렸는지 구분하지 않는다). 같은 코드를 다시 넣으면
     코어가 LOCAL_REFUSED + 같은 문구로 거절한다(C-1).
   - 입력한 코드는 보낸 즉시 입력 칸에서 지운다(I-P1 — 코드는 enter_code 요청에만). */
(function (global) {
  const PC = global.PC;
  const h = PC.dom.h;
  const X = PC.peersText;
  const T = X.T;
  const TERMINAL = ['done', 'failed', 'idle'];

  const st = {
    active: false, joined: false, phase: null, searching: false, candidates: null, emptyText: '', manual: '', cgnatOk: false,
    error: null, sent: false, approval: null, view: null, dlg: null, shared: false, failText: '', searchSeq: 0, dismissed: false,
  };

  function call(cmd, args, ms) {
    return PC.bridge.call(cmd, args, ms);
  }

  function errText(e) {
    return e ? PC.t.errorMessage(e) : '';
  }

  // ---------- 고르기 화면 ----------

  function candidateRow(c) {
    const kids = [h('span', { class: 'strong-line', text: T.JOIN_ITEM(c.tag) }), h('span', { class: 'muted small', text: ' ' + c.address })];
    if (c.selectable === true) {
      kids.push(h('button', { type: 'button', class: 'primary', text: T.JOIN_PICK, data: { tag: c.tag }, on: { click: () => pick(c) } }));
    } else {
      // N-07: 고를 수 없다 — 단추 없음, 코어 문구 그대로(코어가 지금 언어로 푼 warning — R13 T-B4a)
      kids.push(h('p', { class: 'note warn', role: 'note', text: c.warning || '' }));
    }
    return h('li', { class: 'peers-cand' + (c.selectable === true ? '' : ' peers-cand-blocked') }, kids);
  }

  function pickBody() {
    const list = h('ul', { class: 'plain-list', id: 'peers-cands' });
    if (st.candidates) st.candidates.forEach((c) => list.appendChild(candidateRow(c)));
    const status = st.searching ? T.JOIN_SEARCHING : (st.candidates && st.candidates.length === 0 ? st.emptyText : '');
    const input = h('input', { type: 'text', id: 'peers-manual', size: '32', autocomplete: 'off', spellcheck: 'false', value: st.manual,
      'aria-describedby': 'peers-manual-hint' });
    const warn = h('p', { class: 'note warn', id: 'peers-manual-cgnat', text: T.CGNAT_WARNING });
    const okBox = h('input', { type: 'checkbox', id: 'peers-manual-cgnat-ok', checked: st.cgnatOk });
    const okLabel = h('label', { class: 'check', for: 'peers-manual-cgnat-ok' }, okBox, h('span', { text: T.CGNAT_CONFIRM }));
    const go = h('button', { type: 'button', id: 'peers-manual-go', text: T.JOIN_MANUAL_GO, on: { click: () => joinManual() } });
    const cg = h('div', { id: 'peers-manual-cgnat-box' });
    function sync() {
      const shared = X.isSharedAddress(st.manual);
      PC.dom.fill(cg, shared ? [warn, okLabel] : []);
      go.disabled = st.manual.trim() === '' || (shared && !st.cgnatOk);
    }
    input.addEventListener('input', () => {
      st.manual = input.value;
      if (!X.isSharedAddress(st.manual)) st.cgnatOk = false;
      okBox.checked = st.cgnatOk;
      sync();
    });
    okBox.addEventListener('change', () => { st.cgnatOk = !!okBox.checked; sync(); });
    sync();
    return [
      h('p', { class: 'status', id: 'peers-join-search', role: 'status', text: status }),
      list,
      h('h3', { class: 'sub', text: T.JOIN_MANUAL_LABEL }),
      h('div', { class: 'row' }, h('label', { for: 'peers-manual', class: 'sr-only', text: T.JOIN_MANUAL_LABEL }), input, go),
      h('p', { class: 'hint', id: 'peers-manual-hint', text: T.JOIN_MANUAL_HINT }),
      cg,
      st.error ? h('p', { class: 'status error', id: 'peers-join-error', role: 'alert', text: st.error }) : null,
    ];
  }

  // ---------- 단계별 ----------

  function errLine() {
    return st.error ? h('p', { class: 'status error', id: 'peers-join-error', role: 'alert', text: st.error }) : null;
  }

  function sharedLine() {
    return st.shared ? h('p', { class: 'note warn', id: 'peers-join-cgnat', text: T.CGNAT_WARNING }) : null;
  }

  function spec(focusChange) {
    const cancelBtn = { key: 'cancel', label: T.JOIN_CANCEL, onClick: cancel };
    const base = { title: T.JOIN_TITLE, onDismiss: cancel };
    switch (st.phase) {
      case 'pick':
        return Object.assign(base, {
          body: pickBody(),
          buttons: [{ key: 'search', label: T.JOIN_SEARCH, disabled: st.searching, onClick: search }, { key: 'close', label: T.CLOSE, onClick: close }],
          focus: focusChange ? 'search' : undefined,
          onDismiss: close,
        });
      case 'connecting':
        return Object.assign(base, { body: [h('p', { class: 'status pending', id: 'peers-join-phase', text: T.JOIN_CONNECTING }), sharedLine(), errLine()],
          buttons: [cancelBtn], focus: focusChange ? 'cancel' : undefined });
      case 'need_code': {
        const input = h('input', { type: 'text', id: 'peers-code-input', inputmode: 'numeric', maxlength: '6', size: '8', autocomplete: 'off',
          spellcheck: 'false', class: 'peers-code-input' });
        input.addEventListener('keydown', (ev) => { if (ev.key === 'Enter') { ev.preventDefault(); enterCode(); } });
        return Object.assign(base, {
          body: [sharedLine(), h('label', { for: 'peers-code-input', class: 'field', text: T.JOIN_CODE_LABEL }), input, errLine()],
          buttons: [{ key: 'enter', label: T.JOIN_CODE_GO, kind: 'primary', onClick: enterCode }, cancelBtn],
          focus: focusChange ? input : undefined,
        });
      }
      case 'checking':
        return Object.assign(base, { body: [h('p', { class: 'status pending', id: 'peers-join-phase', text: T.JOIN_CHECKING }), errLine()],
          buttons: [cancelBtn], focus: focusChange ? 'cancel' : undefined });
      case 'approval':
        st.view = PC.peersApprove.build(st.approval, st.sent);
        return Object.assign(base, {
          title: T.APPROVE_TITLE,
          body: st.view.nodes.concat([errLine()]),
          buttons: PC.peersApprove.buttons(st.sent, reject, () => approve(st.view.perm())),
          focus: focusChange ? st.view.focus : undefined,
        });
      case 'waiting_peer':
        return Object.assign(base, { body: [h('p', { class: 'status pending', id: 'peers-join-phase', text: T.JOIN_WAITING_PEER }), errLine()],
          buttons: [cancelBtn], focus: focusChange ? 'cancel' : undefined });
      case 'done':
        return Object.assign(base, { body: [h('p', { class: 'status applied', id: 'peers-join-phase', role: 'status', text: T.JOIN_DONE })],
          buttons: [{ key: 'close', label: T.CLOSE, onClick: close }], focus: focusChange ? 'close' : undefined, onDismiss: close });
      default: // failed
        return Object.assign(base, {
          body: [h('p', { class: 'note warn', id: 'peers-join-fail', role: 'alert', text: st.failText })],
          buttons: [{ key: 'search', label: T.JOIN_SEARCH, onClick: restart }, { key: 'close', label: T.CLOSE, onClick: close }],
          focus: focusChange ? 'close' : undefined,
          onDismiss: close,
        });
    }
  }

  function render(focusChange) {
    if (!st.active || !PC.peers.visible()) {
      if (st.dlg) { st.dlg.close(); st.dlg = null; }
      PC.peers.renderPairLine();
      return;
    }
    if (st.dlg && st.dlg.isOpen()) st.dlg.update(spec(focusChange));
    else st.dlg = PC.peersDialog.open(spec(true));
    PC.peers.renderPairLine();
  }

  // ---------- 동작 ----------

  function open() {
    if (st.active && st.phase !== 'pick' && TERMINAL.indexOf(st.phase) < 0) { render(true); return; }
    reset();
    st.active = true;
    st.phase = 'pick';
    render(true);
    search();
  }

  function reset() {
    st.joined = false;
    st.phase = null;
    st.searching = false;
    st.candidates = null;
    st.emptyText = '';
    st.cgnatOk = false;
    st.error = null;
    st.sent = false;
    st.approval = null;
    st.view = null;
    st.shared = false;
    st.failText = '';
  }

  function search() {
    st.searching = true;
    st.error = null;
    st.searchSeq += 1;
    const seq = st.searchSeq;
    render(false);
    call('pairing.discover', undefined, 20000).then((v) => {
      if (seq !== st.searchSeq || st.phase !== 'pick') return;
      st.searching = false;
      st.candidates = Array.isArray(v.candidates) ? v.candidates : [];
      st.emptyText = v.empty_text || '';
      render(false);
    }, (e) => {
      if (seq !== st.searchSeq || st.phase !== 'pick') return;
      st.searching = false;
      st.candidates = null;
      st.error = errText(e);
      render(false);
    });
  }

  function joinWith(args) {
    st.error = null;
    st.dismissed = false;
    return call('pairing.join', args, 20000).then((j) => {
      st.joined = true;
      onStatus(j, true);
      PC.peers.kick();
    }, (e) => {
      st.error = errText(e);
      render(false);
    });
  }

  /** 발견 목록의 항목 — 고를 수 없는 항목(N-07)은 여기서도 막는다. */
  function pick(c) {
    if (!c || c.selectable !== true) return;
    joinWith({ address: c.address });
  }

  function joinManual() {
    const v = st.manual.trim();
    if (!v) return;
    if (X.isSharedAddress(v) && !st.cgnatOk) return; // F-05.6 — 확인해야 연결
    joinWith({ manual: v });
  }

  function enterCode() {
    const input = document.getElementById('peers-code-input');
    if (!input) return;
    const code = String(input.value || '').replace(/\s+/g, '');
    input.value = ''; // I-P1 — 보낸 뒤 입력 칸에 남기지 않는다
    if (!/^\d{6}$/.test(code)) {
      st.error = T.JOIN_CODE_FORMAT;
      render(false);
      return;
    }
    st.error = null;
    call('pairing.enter_code', { code: code }, 15000).then(() => { PC.peers.kick(); }, (e) => {
      st.error = errText(e);
      render(false);
    });
  }

  function approve(perm) {
    st.error = null;
    call('pairing.approve', { perm: perm, role: 'joiner' }).then(() => { st.sent = true; render(true); }, (e) => {
      st.error = errText(e);
      render(true);
    });
  }

  function reject() {
    st.error = null;
    call('pairing.reject', { role: 'joiner' }).then(() => { PC.peers.kick(); }, (e) => {
      st.error = errText(e);
      render(true);
    });
  }

  function cancel() {
    if (st.joined && TERMINAL.indexOf(st.phase) < 0) {
      call('pairing.cancel', { role: 'joiner' }).then(() => {}, () => {});
    }
    close();
  }

  function restart() {
    reset();
    st.active = true;
    st.phase = 'pick';
    render(true);
    search();
  }

  function close() {
    // 사용자가 닫은 진행 중 연결: 본체의 취소는 비동기라(실행 스레드가 알아챌 때까지 단계가 그대로) 이미 떠난 status 응답이
    // 대화상자를 되살리지 않게, 끝난 단계(done·failed·idle)를 한 번 볼 때까지 이어 받지 않는다
    const live = st.joined && TERMINAL.indexOf(st.phase) < 0;
    st.active = false;
    st.searchSeq += 1;
    if (st.dlg) { st.dlg.close(); st.dlg = null; }
    reset();
    if (live) st.dismissed = true;
    PC.peers.renderPairLine();
  }

  /** pairing.status 의 joiner 칸(또는 pairing.join 응답). fromJoin = 방금 이 화면이 건 연결의 첫 응답. */
  function onStatus(j, fromJoin) {
    if (!j) return;
    if (st.dismissed && !fromJoin) {
      if (TERMINAL.indexOf(j.phase) >= 0) st.dismissed = false;
      return;
    }
    if (!st.active || st.phase === 'pick') {
      // 이 화면이 건 연결이 아니면, 진행 중인 것만 이어 받는다(다시 연 대시보드). 끝난 옛 결과는 보이지 않는다.
      if (!fromJoin && (TERMINAL.indexOf(j.phase) >= 0 || (st.active && !st.joined))) return;
      st.active = true;
      st.joined = true;
    }
    const prev = st.phase;
    st.phase = j.phase === 'idle' ? 'failed' : j.phase;
    st.shared = !!j.shared_address_warning;
    if (j.phase === 'approval') {
      st.approval = j.approval;
      if (prev !== 'approval') { st.sent = false; st.error = null; }
    }
    if (j.phase === 'failed') {
      if (j.fail === 'cancelled') { close(); return; }
      st.failText = j.fail_text || '';
    }
    if (j.phase === 'done' && prev !== 'done') PC.peers.refresh(true);
    if (prev === st.phase) {
      if (st.phase === 'approval' && st.view && st.approval) st.view.setLeft(st.approval.remaining_ms);
      return; // 같은 단계는 다시 그리지 않는다(입력 중인 코드·고른 권한을 지키려고)
    }
    st.error = null;
    render(true);
  }

  function closeDialog() {
    if (st.dlg) { st.dlg.close(); st.dlg = null; }
  }

  /** 탭에 돌아왔을 때 — 진행 중이면 다시 연다. */
  function reopen() {
    if (st.active) render(true);
  }

  global.PC.peersJoin = {
    open: open, onStatus: onStatus, closeDialog: closeDialog, reopen: reopen,
    active: () => st.active, needsPoll: () => st.active && st.joined && TERMINAL.indexOf(st.phase) < 0, phase: () => st.phase,
  };
})(window);
