'use strict';
/* 대시보드 "내 기기" 탭 (R5-T7a — MASTERPLAN-R5 R5-T7a 행, PAIRING-SPEC §6.5·§11·§13·§21, 03 F-05.5~F-05.17).
   - 화면 상태는 peers.list(이 PC · 연결 받기 · 기기 목록, 5초 갱신은 main.js)와 pairing.status(페어링 진행 중에는 1초)로만 만든다.
     peers.events 는 막대·패널 알림 대기열이라(꺼내면 비워짐 — T7b) 대시보드는 보내지 않는다(본체도 거부).
   - **한 번에 하나**: 같은 조회는 앞의 응답이 오기 전에 다시 보내지 않는다 — 본체의 대시보드 작업 슬롯은 수가 정해져 있어
     (발견은 약 6초 걸림) 폴링이 쌓이면 슬롯이 찬다. 내 기기 명령끼리는 서로 기다리지 않는다(R5-T7c — 서비스 자리 잠금은 꺼낼 때만).
   - 상대가 준 글자(기기 이름·승인 창의 이름)는 textContent / dom.h({text}) 로만 넣는다(§21). 이 파일·peers-*.js 에 마크업 문자열 API 0.
   - 대화상자는 peers-dialog.js(닫으면 DOM 에서 뺀다). 탭을 떠나면 main.js 가 closeDialogs() — 대기·연결 시도는 그대로 두고,
     돌아오면 상태를 다시 읽어 연다.
   - 카드 상태 4가지(F-05.15)와 코어 상태의 대응은 peers-text.js cardState. */
(function (global) {
  const PC = global.PC;
  const h = PC.dom.h;
  const X = PC.peersText;
  const T = X.T;
  const $ = (id) => document.getElementById(id);
  const STATUS_EVERY_MS = 1000;

  const st = {
    list: null, unavailable: null, readFailed: false, listBusy: false, statusBusy: false, timer: null, started: false,
    probes: {}, msgs: {}, busy: {}, lowerSel: {}, pairMsg: { text: '', kind: '' }, selfMsg: { text: '', kind: '' },
  };

  function call(cmd, args, ms) {
    return PC.bridge.call(cmd, args, ms);
  }

  function errText(e) {
    return e ? PC.t.errorMessage(e) : '';
  }

  function visible() {
    const p = $('panel-devices');
    return !!p && !p.hidden;
  }

  // ---------- 뼈대 ----------

  function ensureSkeleton() {
    const panel = $('panel-devices');
    if (!panel || $('peers-self-card')) return;
    panel.appendChild(h('p', { class: 'note warn', id: 'peers-unavailable', role: 'status', hidden: true }));
    panel.appendChild(h('p', { class: 'note', id: 'peers-read-failed', role: 'status', hidden: true, text: T.READ_FAILED }));
    panel.appendChild(h('article', { class: 'card', id: 'peers-self-card', 'aria-labelledby': 'h-peers-self' },
      h('h2', { id: 'h-peers-self', text: T.SELF_TITLE }),
      h('div', { id: 'peers-self' }),
      h('p', { class: 'status', id: 'peers-self-status', 'aria-live': 'polite' })));
    panel.appendChild(h('article', { class: 'card', id: 'peers-pair-card', 'aria-labelledby': 'h-peers-pair' },
      h('h2', { id: 'h-peers-pair', text: T.PAIR_TITLE }),
      h('p', { class: 'hint', text: T.PAIR_HINT }),
      h('label', { class: 'check' }, h('input', { type: 'checkbox', id: 'peers-tailscale' }), h('span', { text: T.TAILSCALE_LABEL })),
      h('p', { class: 'hint', text: T.TAILSCALE_HINT }),
      h('p', { class: 'row' },
        h('button', { type: 'button', id: 'peers-host-start', class: 'primary', text: T.HOST_START, on: { click: startHost } }),
        h('button', { type: 'button', id: 'peers-join-open', text: T.JOIN_OPEN, on: { click: () => PC.peersJoin.open() } })),
      h('p', { class: 'row', id: 'peers-pair-line' }),
      h('p', { class: 'status', id: 'peers-pair-status', 'aria-live': 'polite' })));
    panel.appendChild(h('article', { class: 'card', id: 'peers-devices-card', 'aria-labelledby': 'h-peers-devices' },
      h('h2', { id: 'h-peers-devices', text: T.DEVICES_TITLE }),
      h('ul', { class: 'peers-devices', id: 'peers-devices' })));
    panel.appendChild(h('article', { class: 'card', id: 'peers-listen-card', 'aria-labelledby': 'h-peers-listen' },
      h('h2', { id: 'h-peers-listen', text: T.LISTEN_TITLE }),
      h('p', { class: 'row' }, h('span', { class: 'status', id: 'peers-listen-line' }),
        h('button', { type: 'button', id: 'peers-listen-retry', text: T.LISTEN_RETRY, hidden: true, on: { click: retryListen } })),
      h('label', { class: 'check' }, h('input', { type: 'checkbox', id: 'peers-lan', on: { change: onLanChange } }), h('span', { text: T.LAN_LABEL })),
      h('p', { class: 'status default', id: 'peers-lan-default', text: T.LAN_DEFAULT }),
      h('p', { class: 'hint', text: T.LAN_HINT }),
      h('p', { class: 'status', id: 'peers-lan-status', 'aria-live': 'polite' }),
      h('details', { class: 'peers-firewall', id: 'peers-firewall' },
        h('summary', { text: T.FIREWALL_SUMMARY }),
        h('p', { text: T.FIREWALL_SEE(T.OTHER_PC) }),
        h('p', { class: 'note', text: T.FIREWALL_FIX }),
        h('p', { class: 'hint', text: T.FIREWALL_RETRY_NOTE }),
        h('p', { class: 'hint', text: T.FIREWALL_STANDARD_USER }))));
  }

  // ---------- 그리기 ----------

  function setLine(el, text, kind) {
    if (!el) return;
    el.className = 'status' + (kind ? ' ' + kind : '');
    el.textContent = text || '';
  }

  function keyState() {
    return st.list && st.list.self ? st.list.self.key_state : 'not_created';
  }

  function renderSelf() {
    const s = st.list.self || {};
    const kids = [
      h('p', { class: 'row' }, h('strong', { id: 'peers-self-name', text: s.name || '' }),
        s.is_hq ? h('span', { class: 'badge hq', id: 'peers-self-hq', text: T.HQ_BADGE }) : null),
    ];
    if (s.fingerprint) kids.push(h('p', { class: 'small' }, h('span', { text: T.FINGERPRINT + ' ' }), h('span', { class: 'mono', id: 'peers-self-fp', text: s.fingerprint })));
    if (s.key_state === 'not_created') kids.push(h('p', { class: 'hint', id: 'peers-key-none', text: T.KEY_NOT_CREATED }));
    if (s.key_state === 'unreadable') {
      kids.push(h('p', { class: 'note warn', id: 'peers-key-unreadable', role: 'alert', text: T.KEY_UNREADABLE }));
      if (s.replace_offered) kids.push(h('p', {}, h('button', { type: 'button', id: 'peers-key-replace', class: 'danger', text: T.KEY_REPLACE, on: { click: replaceKey } })));
    }
    if (s.key_state === 'ready' && s.device_id) {
      kids.push(h('p', { class: 'row' }, s.is_hq
        ? h('button', { type: 'button', id: 'peers-self-hq-clear', text: T.HQ_CLEAR, on: { click: () => setHq(null) } })
        : h('button', { type: 'button', id: 'peers-self-hq-set', text: T.HQ_SET_SELF, on: { click: () => confirmHq(s.device_id) } })));
    }
    keepFocus(() => PC.dom.fill($('peers-self'), kids));
    setLine($('peers-self-status'), st.selfMsg.text, st.selfMsg.kind);
  }

  function renderListen() {
    const l = st.list.listen || {};
    const line = X.listenLine(l);
    setLine($('peers-listen-line'), line.text, line.kind);
    $('peers-listen-retry').hidden = !line.retry;
    const lan = $('peers-lan');
    if (lan && !st.busy.lan) lan.checked = !!l.lan_enabled;
  }

  function renderPairLine() {
    const el = $('peers-pair-line');
    if (!el) return;
    const line = PC.peersHost.line();
    const showBtn = PC.peersHost.active() && (PC.peersHost.hidden() || !PC.peersDialog.isOpen());
    // 줄·단추 모양이 그대로면 글자만 고친다 — 1초 폴링마다 [코드 다시 보기] 를 새로 만들면 누르는 중(누름과 뗌 사이)의 클릭이 사라진다
    const lineEl = $('peers-host-line');
    const btnEl = $('peers-host-show');
    const intact = el.children.length === (line ? 1 : 0) + (showBtn ? 1 : 0)
      && (!line || (lineEl !== null && lineEl.parentNode === el)) && (!showBtn || (btnEl !== null && btnEl.parentNode === el));
    if (intact) {
      if (line && lineEl.textContent !== line) lineEl.textContent = line;
    } else {
      keepFocus(() => PC.dom.fill(el, line ? h('span', { class: 'status pending', id: 'peers-host-line', text: line }) : null,
        showBtn ? h('button', { type: 'button', id: 'peers-host-show', text: T.HOST_SHOW_AGAIN, on: { click: () => PC.peersHost.reopen() } }) : null));
    }
    const unreadable = keyState() === 'unreadable';
    const start = $('peers-host-start');
    if (start) start.disabled = unreadable || PC.peersHost.active();
    const join = $('peers-join-open');
    if (join) join.disabled = unreadable || PC.peersJoin.active();
  }

  function setPairMessage(text, kind) {
    st.pairMsg = { text: text || '', kind: kind || '' };
    setLine($('peers-pair-status'), st.pairMsg.text, st.pairMsg.kind);
  }

  /** 다시 그려도 초점이 있던 요소(id)로 돌아간다(5초 갱신이 키보드 사용자의 자리를 빼앗지 않게). */
  function keepFocus(fn) {
    const act = document.activeElement;
    const id = act && act.id ? act.id : '';
    fn();
    if (id && document.activeElement !== act) {
      const again = $(id);
      if (again && typeof again.focus === 'function') again.focus();
    }
  }

  function btn(id, label, onClick, kind, disabled) {
    return h('button', { type: 'button', id: id, class: kind || '', text: label, disabled: !!disabled, on: { click: onClick } });
  }

  function deviceItem(d) {
    const id = d.device_id;
    const state = X.cardState(d, st.probes[id]);
    const busy = !!st.busy[id];
    const revoked = d.status === 'revoked';
    const kids = [];
    kids.push(h('div', { class: 'row-between' },
      h('p', { class: 'row' }, h('strong', { class: 'peers-name', text: d.name }), d.is_hq ? h('span', { class: 'badge hq', text: T.HQ_BADGE }) : null),
      h('span', { class: 'badge peers-state state-' + state.kind, data: { state: state.key }, text: state.label })));
    const transport = T.TRANSPORT[d.transport] || '';
    kids.push(h('p', { class: 'small muted' }, h('span', { text: T.PEER_FP + ' ' }), h('span', { class: 'mono', text: d.fingerprint }),
      transport ? h('span', { text: ' · ' + transport + (d.transport === 'manual_address' && d.address ? ' ' + d.address : '') }) : null));
    const hint = { no_response: T.NO_RESPONSE_HINT, login_wait: T.LOGIN_WAIT_TEXT, confirming: T.CONFIRMING_HINT, unknown: T.UNKNOWN_HINT,
      revoked: T.REVOKED_HINT }[state.key];
    if (hint) kids.push(h('p', { class: 'hint peers-state-hint', data: { hint: state.key }, text: hint }));
    const err = X.errorLine(d);
    if (err && !revoked) kids.push(h('p', { class: 'note warn', data: { error: err.key }, text: err.text }));
    if (!revoked) {
      kids.push(h('p', { class: 'small' }, T.PERM_PEER_TO_ME + ': ', h('strong', { text: X.permLabel(d.perm_peer_to_me) }),
        ' · ' + T.PERM_ME_TO_PEER + ': ', h('strong', { text: X.permLabel(d.perm_me_to_peer) })));
    }
    if (typeof d.paired_at_ms === 'number' && !revoked) kids.push(h('p', { class: 'small muted', text: T.PAIRED_AT(PC.format.dateTime(d.paired_at_ms)) }));
    if (typeof d.revoked_at_ms === 'number' && revoked) kids.push(h('p', { class: 'small muted', text: T.REVOKED_AT(PC.format.dateTime(d.revoked_at_ms)) }));
    const wl = X.wakeLine(d.wake);
    if (wl && !revoked) kids.push(h('p', { class: 'status ' + wl.kind, data: { wake: wl.outcome }, text: wl.text }));
    const msg = st.msgs[id];
    if (msg) kids.push(h('p', { class: 'status ' + (msg.kind || ''), role: 'status', text: msg.text }));
    if (!revoked) {
      const acts = [btn('peers-refresh-' + id, T.REFRESH, () => refreshDevice(id), '', busy)];
      if (d.status !== 'connected' && d.status !== 'confirming') {
        if (d.status === 'no_response') acts.push(btn('peers-probe-' + id, T.PROBE, () => probe(id), '', busy));
        acts.push(btn('peers-wake-' + id, T.WAKE, () => wake(id), '', busy));
      }
      if (d.trust_state === 'trusted') {
        acts.push(d.is_hq ? btn('peers-hq-clear-' + id, T.HQ_CLEAR, () => setHq(null), '', busy)
          : btn('peers-hq-set-' + id, T.HQ_SET, () => confirmHq(id), '', busy));
      }
      acts.push(btn('peers-revoke-' + id, T.REVOKE, () => confirmRevoke(id, d.name), 'danger', busy));
      kids.push(h('p', { class: 'row' }, acts));
      if (d.status !== 'connected' && d.status !== 'confirming') kids.push(h('p', { class: 'hint', data: { limits: 'wake' }, text: T.WAKE_LIMITS }));
      const lower = d.trust_state === 'trusted' ? X.lowerThan(d.perm_peer_to_me) : [];
      if (d.trust_state === 'trusted') {
        if (lower.length) {
          if (lower.indexOf(st.lowerSel[id]) < 0) st.lowerSel[id] = lower[lower.length - 1];
          const sel = h('select', { id: 'peers-lower-' + id, disabled: busy, on: { change: (ev) => { st.lowerSel[id] = ev.target.value; } } },
            lower.map((p) => h('option', { value: p, text: X.permLabel(p), selected: st.lowerSel[id] === p })));
          sel.value = st.lowerSel[id];
          kids.push(h('p', { class: 'row' }, h('label', { for: 'peers-lower-' + id, class: 'inline', text: T.PERM_LOWER }), sel,
            btn('peers-lower-go-' + id, T.PERM_LOWER_GO, () => lowerPerm(id), '', busy)));
        } else {
          kids.push(h('p', { class: 'hint', text: T.PERM_LOWEST }));
        }
      }
    }
    return h('li', { class: 'peers-device', data: { deviceId: id, status: d.status } }, kids);
  }

  function renderDevices() {
    const list = $('peers-devices');
    const devices = Array.isArray(st.list.devices) ? st.list.devices : [];
    devices.forEach((d) => { if (d.status === 'connected') delete st.probes[d.device_id]; });
    // 같은 목록 요소에 같은 값을 그렸으면 다시 짓지 않는다(5초 갱신이 펼친 권한 낮추기 목록을 닫지 않게). 사용자가 권한 낮추기 칸에
    // 있으면 바뀌었어도 이번에는 건너뛴다 — 칸을 떠난 뒤 다음 갱신에서 그린다. 뼈대를 다시 만들면(언어 바뀜) 목록 요소가 달라 다시 그린다
    const sig = JSON.stringify([devices, st.busy, st.msgs, st.probes, st.lowerSel, PC.t.lang()]);
    if (list === st.devicesEl && sig === st.devicesSig) return;
    const act = document.activeElement;
    if (list === st.devicesEl && act && act.localName === 'select' && /^peers-lower-/.test(act.id || '')) return;
    st.devicesEl = list;
    st.devicesSig = sig;
    keepFocus(() => {
      if (devices.length === 0) PC.dom.fill(list, h('li', { class: 'muted', id: 'peers-devices-empty', text: T.DEVICES_EMPTY }));
      else PC.dom.fill(list, devices.map(deviceItem));
    });
  }

  function renderAll() {
    ensureSkeleton();
    const un = $('peers-unavailable');
    const failed = $('peers-read-failed');
    const cards = ['peers-self-card', 'peers-pair-card', 'peers-devices-card', 'peers-listen-card'];
    if (st.unavailable) {
      un.hidden = false;
      un.textContent = T.UNAVAILABLE_HEAD + ' — ' + st.unavailable;
      failed.hidden = true;
      cards.forEach((c) => { $(c).hidden = true; });
      return;
    }
    un.hidden = true;
    failed.hidden = !st.readFailed;
    if (!st.list) return;
    cards.forEach((c) => { $(c).hidden = false; });
    renderSelf();
    renderListen();
    renderPairLine();
    setLine($('peers-pair-status'), st.pairMsg.text, st.pairMsg.kind);
    renderDevices();
  }

  // ---------- 읽기 ----------

  function loadList() {
    if (st.listBusy) return Promise.resolve();
    st.listBusy = true;
    return call('peers.list').then((v) => {
      st.listBusy = false;
      st.list = v;
      st.unavailable = null;
      st.readFailed = false;
      renderAll();
    }, (e) => {
      st.listBusy = false;
      if (e && e.code === 'LOCAL_REFUSED') {
        st.unavailable = errText(e);
        PC.peersDialog.closeAll();
      } else {
        st.readFailed = true;
      }
      renderAll();
    });
  }

  function pollStatus() {
    if (st.statusBusy || st.unavailable) return Promise.resolve();
    st.statusBusy = true;
    return call('pairing.status').then((v) => {
      st.statusBusy = false;
      PC.peersHost.onStatus(v.host);
      PC.peersJoin.onStatus(v.joiner, false);
      schedule();
    }, () => {
      st.statusBusy = false;
      schedule();
    });
  }

  /** 페어링이 진행 중인 동안만 1초마다 pairing.status(탭을 떠나도 — 남은 시간·승인 60초가 흐르므로). */
  function schedule() {
    const need = PC.peersHost.active() || PC.peersJoin.needsPoll();
    if (need && st.timer === null) st.timer = setInterval(pollStatus, STATUS_EVERY_MS);
    else if (!need && st.timer !== null) { clearInterval(st.timer); st.timer = null; }
    renderPairLine();
  }

  function kick() {
    pollStatus();
    schedule();
  }

  /** main.js 의 5초 갱신·탭 열기. */
  function refresh(force) {
    if (!visible() && !force) return;
    ensureSkeleton();
    // 목록이 "쓸 수 없음" 이면 상태는 묻지 않는다(순서대로). 문구 표를 아직 못 받았으면 먼저 받는다(실패해도 그린다)
    return PC.t.ready().catch(() => {}).then(() => loadList()).then(() => pollStatus());
  }

  // ---------- 동작 ----------

  function startHost() {
    setPairMessage('', '');
    PC.peersHost.start(!!($('peers-tailscale') && $('peers-tailscale').checked)).then(() => renderPairLine());
  }

  function withCard(id, p, ok) {
    st.busy[id] = true;
    delete st.msgs[id];
    renderAll();
    return p.then((v) => {
      st.busy[id] = false;
      const m = ok(v);
      if (m) st.msgs[id] = m;
      return loadList();
    }, (e) => {
      st.busy[id] = false;
      st.msgs[id] = { kind: 'error', text: errText(e) };
      renderAll();
    });
  }

  function refreshDevice(id) {
    return withCard(id, call('peers.refresh', { device_id: id }, 15000), (v) =>
      ({ kind: v.online ? 'applied' : 'pending', text: v.online ? T.REFRESH_ONLINE : T.REFRESH_OFFLINE }));
  }

  function probe(id) {
    return withCard(id, call('peers.probe_power', { device_id: id }, 15000), (v) => {
      st.probes[id] = v.powered;
      return { kind: v.powered === 'yes' ? 'pending' : '', text: v.powered === 'yes' ? T.PROBE_YES : v.powered === 'no' ? T.PROBE_NO : T.PROBE_UNKNOWN };
    });
  }

  function wake(id) {
    return withCard(id, call('peers.wake', { device_id: id }, 20000), () => null);
  }

  function lowerPerm(id) {
    const perm = st.lowerSel[id];
    if (!perm) return Promise.resolve();
    return withCard(id, call('peers.set_permission', { device_id: id, perm: perm }), () => ({ kind: 'applied', text: T.PERM_LOWERED(X.permLabel(perm)) }));
  }

  function confirmHq(id) {
    PC.peersDialog.open({
      title: T.HQ_TITLE,
      body: [h('p', { id: 'peers-hq-text', text: T.HQ_TEXT })],
      buttons: [
        { key: 'cancel', label: T.CANCEL, onClick: (d) => d.close() },
        { key: 'hq', label: T.HQ_SET, kind: 'primary', onClick: (d) => { d.close(); setHq(id); } },
      ],
      focus: 'cancel',
    });
  }

  function setHq(id) {
    st.selfMsg = { text: '', kind: '' };
    return call('peers.set_hq', { device_id: id }).then(() => loadList(), (e) => {
      st.selfMsg = { text: errText(e), kind: 'error' };
      renderAll();
    });
  }

  function confirmRevoke(id, name) {
    PC.peersDialog.open({
      title: T.REVOKE_TITLE(name),
      body: [h('p', { text: T.REVOKE_BODY })],
      buttons: [
        { key: 'cancel', label: T.CANCEL, onClick: (d) => d.close() },
        { key: 'revoke', label: T.REVOKE, kind: 'danger', onClick: (d) => {
          d.close();
          withCard(id, call('peers.revoke', { device_id: id }, 15000), () => ({ kind: 'applied', text: T.REVOKED_DONE }));
        } },
      ],
      focus: 'cancel',
    });
  }

  function replaceKey() {
    PC.peersDialog.open({
      title: T.KEY_REPLACE_TITLE,
      body: [h('p', { class: 'note warn', text: T.KEY_REPLACE_CONFIRM })],
      buttons: [
        { key: 'cancel', label: T.CANCEL, onClick: (d) => d.close() },
        { key: 'replace', label: T.KEY_REPLACE, kind: 'danger', onClick: (d) => {
          d.close();
          call('peers.replace_key', { confirm: true }, 15000).then((v) => {
            st.selfMsg = { text: T.KEY_REPLACED(v.revoked), kind: 'applied' };
            loadList();
          }, (e) => {
            st.selfMsg = { text: errText(e), kind: 'error' };
            renderAll();
          });
        } },
      ],
      focus: 'cancel',
    });
  }

  function retryListen() {
    call('peers.retry_listen').then(() => loadList(), (e) => setLine($('peers-lan-status'), errText(e), 'error'));
  }

  function setLan(on) {
    st.busy.lan = true;
    call('peers.set_lan_listen', { enabled: on }).then(() => {
      st.busy.lan = false;
      setLine($('peers-lan-status'), '', '');
      loadList();
    }, (e) => {
      st.busy.lan = false;
      setLine($('peers-lan-status'), errText(e), 'error');
      loadList();
    });
  }

  function onLanChange() {
    const box = $('peers-lan');
    if (!box.checked) { setLan(false); return; }
    box.checked = false; // 안내를 보고 [켜기] 를 누를 때만 켠다
    PC.peersDialog.open({
      title: T.LAN_ON_TITLE,
      body: [h('p', { class: 'note', id: 'peers-lan-firewall', text: T.LAN_ON_FIREWALL }), h('p', { class: 'note', id: 'peers-lan-private', text: T.LAN_ON_PRIVATE })],
      buttons: [
        { key: 'cancel', label: T.CANCEL, onClick: (d) => d.close() },
        { key: 'on', label: T.LAN_ON_GO, kind: 'primary', onClick: (d) => { d.close(); setLan(true); } },
      ],
      focus: 'cancel',
    });
  }

  /** 탭을 떠날 때(main.js) — 대화상자만 닫는다(대기·연결 시도는 그대로). */
  function closeDialogs() {
    PC.peersHost.closeDialog();
    PC.peersJoin.closeDialog();
    PC.peersDialog.closeAll();
  }

  /** 화면 언어가 바뀌면(SPEC-R13 D-1) 뼈대의 고정 글자를 지금 언어로 다시 만든다 — 마지막으로 읽은 목록으로 다시 그린다, 본체 호출 0. 열린 대화상자는 탭을 떠날 때 닫힌다. */
  const SKELETON_IDS = ['peers-unavailable', 'peers-read-failed', 'peers-self-card', 'peers-pair-card', 'peers-devices-card', 'peers-listen-card'];
  function rebuild() {
    if (!$('peers-self-card')) return;
    const tailscale = $('peers-tailscale') ? $('peers-tailscale').checked : false;
    SKELETON_IDS.forEach((id) => { const el = $(id); if (el && el.parentNode) el.parentNode.removeChild(el); });
    renderAll();
    if ($('peers-tailscale')) $('peers-tailscale').checked = tailscale;
  }

  function start() {
    if (st.started) return;
    st.started = true;
    ensureSkeleton();
    PC.t.onChange(rebuild);
  }

  global.PC.peers = {
    start: start, refresh: refresh, visible: visible, kick: kick, closeDialogs: closeDialogs, renderPairLine: renderPairLine,
    setPairMessage: setPairMessage, onShow: () => PC.peersJoin.reopen(),
  };
})(window);
