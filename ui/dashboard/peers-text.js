'use strict';
/* "내 기기" 탭(R5-T7a)의 글자와 판정 — 화면 쪽 한 곳.
   - 글자는 문구 표(코어 `crates/pcdeck-core/src/i18n/table/dash_peers.rs` — 키 `dash.peers.*`, R13 T-B3)에 두 언어로 있다. 이 파일의 `T` 는 예전 상수 모양(`T.HOST_LEFT(s)`)을
     그대로 두는 얇은 별칭이다 — 읽을 때마다 지금 언어로 찾는다(getter · 함수). 고정 문구의 원문은 PAIRING-SPEC §6.5(승인 창·권한)·§13(시계·코드 단계 실패)·§11(방화벽)·§3.1(열쇠)·
     §4.6(같은 공유기)·03 F-05.6·F-05.8·F-05.9·F-05.15·F-05.16·F-05.17 이고, 시험이 표의 한국어 열을 원문과 글자 대조한다.
   - 코어가 준 글자(조이너 실패 fail_text · 발견 목록 warning·empty_text · 오류 message)는 여기서 고쳐 쓰지 않고 그대로 보인다.
   - 상대가 준 글자(기기 이름)는 이 파일이 만들지 않는다 — 화면 파일이 textContent 로만 넣는다(§21).
   - 권한 비교는 순위 표로만(N-12 — 문자열 순서는 control < relay < view 라 거꾸로다). */
(function (global) {
  const PC = global.PC;
  const t = (name, params) => PC.t('dash.peers.' + name, params);
  const T = {};

  /** 이름 → 표 키(`dash.peers.<키>`). 값이 글자 하나인 것들. */
  const STR = {
    TAB_TITLE: 'tab_title', UNAVAILABLE_HEAD: 'unavailable_head', READ_FAILED: 'read_failed', OTHER_PC: 'other_pc',
    SELF_TITLE: 'self_title', KEY_NOT_CREATED: 'key_not_created', KEY_UNREADABLE: 'key_unreadable', KEY_REPLACE: 'key_replace',
    KEY_REPLACE_TITLE: 'key_replace_title', KEY_REPLACE_CONFIRM: 'key_replace_confirm', FINGERPRINT: 'fingerprint', PEER_FP: 'peer_fp',
    LISTEN_TITLE: 'listen_title', LISTEN_CLOSED: 'listen_closed', LISTEN_NO_ADDRESS: 'listen_no_address', LISTEN_PORT_FAILED: 'listen_port_failed',
    LISTEN_RETRY: 'listen_retry', LAN_LABEL: 'lan_label', LAN_DEFAULT: 'lan_default', LAN_HINT: 'lan_hint', LAN_ON_TITLE: 'lan_on_title', LAN_ON_FIREWALL: 'lan_on_firewall',
    LAN_ON_PRIVATE: 'lan_on_private', LAN_ON_GO: 'lan_on_go', FIREWALL_SUMMARY: 'firewall_summary', FIREWALL_FIX: 'firewall_fix',
    FIREWALL_RETRY_NOTE: 'firewall_retry_note', FIREWALL_STANDARD_USER: 'firewall_standard_user',
    PAIR_TITLE: 'pair_title', PAIR_HINT: 'pair_hint', TAILSCALE_LABEL: 'tailscale_label', TAILSCALE_HINT: 'tailscale_hint',
    HOST_START: 'host_start', JOIN_OPEN: 'join_open', HOST_SHOW_AGAIN: 'host_show_again',
    HOST_TITLE: 'host_title', HOST_CODE_LABEL: 'host_code_label', HOST_TAILSCALE_ON: 'host_tailscale_on', HOST_COMMITTING: 'host_committing',
    HOST_NEW_CODE: 'host_new_code', HOST_NEW_CODE_HINT: 'host_new_code_hint', HOST_HIDE: 'host_hide', HOST_CANCEL: 'host_cancel',
    HOST_LOCKED_LINE: 'host_locked_line', HOST_DONE: 'host_done', HOST_EXPIRED: 'host_expired', HOST_REJECTED: 'host_rejected',
    HOST_CANCELLED: 'host_cancelled', HOST_ENDED: 'host_ended',
    JOIN_TITLE: 'join_title', JOIN_SEARCH: 'join_search', JOIN_SEARCHING: 'join_searching', JOIN_PICK: 'join_pick',
    JOIN_MANUAL_LABEL: 'join_manual_label', JOIN_MANUAL_HINT: 'join_manual_hint', JOIN_MANUAL_GO: 'join_manual_go',
    CGNAT_WARNING: 'cgnat_warning', CGNAT_CONFIRM: 'cgnat_confirm', JOIN_CONNECTING: 'join_connecting', JOIN_CODE_LABEL: 'join_code_label',
    JOIN_CODE_GO: 'join_code_go', JOIN_CODE_FORMAT: 'join_code_format', JOIN_CHECKING: 'join_checking', JOIN_WAITING_PEER: 'join_waiting_peer',
    JOIN_DONE: 'join_done', JOIN_CANCEL: 'join_cancel', CLOSE: 'close',
    APPROVE_TITLE: 'approve_title', APPROVE_PEER: 'approve_peer', APPROVE_CONFIRM_LABEL: 'approve_confirm_label', APPROVE_CONFIRM_LEAD: 'approve_confirm_lead',
    APPROVE_COMPARE: 'approve_compare', APPROVE_MY_FP: 'approve_my_fp', APPROVE_PEER_FP: 'approve_peer_fp', APPROVE_PERM_LEGEND: 'approve_perm_legend',
    APPROVE_PERM_TEXT: 'approve_perm_text', APPROVE_CONNECT: 'approve_connect', APPROVE_REJECT: 'approve_reject', APPROVE_SENT: 'approve_sent',
    DEVICES_TITLE: 'devices_title', DEVICES_EMPTY: 'devices_empty', STATE_CONNECTED: 'state_connected', STATE_LOGIN_WAIT: 'state_login_wait',
    STATE_NO_RESPONSE: 'state_no_response', STATE_REVOKED: 'state_revoked', STATE_CONFIRMING: 'state_confirming', STATE_UNKNOWN: 'state_unknown',
    NO_RESPONSE_HINT: 'no_response_hint', LOGIN_WAIT_TEXT: 'login_wait_text', CONFIRMING_HINT: 'confirming_hint', UNKNOWN_HINT: 'unknown_hint',
    REVOKED_HINT: 'revoked_hint', HQ_BADGE: 'hq_badge', SELF_HQ: 'self_hq', PERM_PEER_TO_ME: 'perm_peer_to_me', PERM_ME_TO_PEER: 'perm_me_to_peer',
    PERM_LOWER: 'perm_lower', PERM_LOWER_GO: 'perm_lower_go', PERM_LOWEST: 'perm_lowest', REFRESH: 'refresh', REFRESH_ONLINE: 'refresh_online',
    REFRESH_OFFLINE: 'refresh_offline', PROBE: 'probe', PROBE_YES: 'probe_yes', PROBE_NO: 'probe_no', PROBE_UNKNOWN: 'probe_unknown', WAKE: 'wake',
    WAKE_LIMITS: 'wake_limits', WAKE_CONNECTED: 'wake_connected', WAKE_POWERED_NO_SESSION: 'wake_powered_no_session', WAKE_NO_SIGNAL: 'wake_no_signal',
    WAKE_UNKNOWN: 'wake_unknown', REVOKE: 'revoke', REVOKE_BODY: 'revoke_body', REVOKED_DONE: 'revoked_done', HQ_SET: 'hq_set', HQ_SET_SELF: 'hq_set_self',
    HQ_CLEAR: 'hq_clear', HQ_TITLE: 'hq_title', HQ_TEXT: 'hq_text', CANCEL: 'cancel',
    /** 인증 전 이름 꼬리표(§21) — N-06 뒤로 인증 전 이름은 화면 계약에 없다(호스트 경고는 출발 주소). 생기면 이 꼬리표를 붙여서만 보인다. */
    UNVERIFIED_NAME: 'unverified_name',
  };
  Object.keys(STR).forEach((name) => {
    Object.defineProperty(T, name, { enumerable: true, get: () => t(STR[name]) });
  });

  // 자리 표시자가 든 글자 — 예전 상수와 같은 함수 모양
  T.KEY_REPLACED = (n) => t('key_replaced', { n: n });
  T.LISTEN_OPEN = (port) => t('listen_open', { port: port });
  T.FIREWALL_SEE = (name) => t('firewall_see', { name: name });
  T.HOST_TAG = (tag) => t('host_tag', { tag: tag });
  T.HOST_TAG_HINT = (tag) => t('host_tag_hint', { tag: tag });
  T.HOST_LEFT = (s) => t('host_left', { s: s });
  T.HOST_PEER_CONNECTED = (src) => t('host_peer_connected', { addr: src });
  T.HOST_CHECKING = (src) => t('host_checking', { addr: src });
  T.HOST_WRONG = (src) => t('host_wrong', { addr: src });
  T.HOST_NOT_APPROVED = (src) => t('host_not_approved', { addr: src });
  T.HOST_WRONG_COUNT = (n) => t('host_wrong_count', { n: n });
  T.HOST_LOCKED = (s) => t('host_locked', { s: s });
  T.HOST_WAITING_LINE = (tag, s) => t('host_waiting_line', { tag: tag, s: s });
  T.JOIN_ITEM = (tag) => t('join_item', { tag: tag });
  T.APPROVE_REVOKED_BEFORE = (date) => t('approve_revoked_before', { date: date });
  T.APPROVE_LEFT = (s) => t('approve_left', { s: s });
  T.PERM_LOWERED = (p) => t('perm_lowered', { p: p });
  T.PAIRED_AT = (d) => t('paired_at', { d: d });
  T.REVOKED_AT = (d) => t('revoked_at', { d: d });
  T.WAKE_SENT = (route, s) => t(route === 'relay' ? 'wake_sent_relay' : 'wake_sent_direct', { s: s });
  T.CLOCK_SKEW = (n) => t('clock_skew', { n: n });
  T.LAST_ERROR = (code) => t('last_error', { code: code });
  T.REVOKE_TITLE = (name) => t('revoke_title', { name: name });
  T.TRANSPORT = PC.t.lazy('dash.peers.transport.', ['lan', 'manual_address', 'relay']);

  /** 권한 순위 표(N-12). 'none' = 0. */
  const RANK = { none: 0, view: 1, relay: 2, control: 3 };
  const PERM_LABEL = PC.t.lazy('dash.peers.perm.', ['none', 'view', 'relay', 'control']);
  /** 승인 창 고르기 3칸(낮은 순 — 기본 '보기만'). */
  const PERM_CHOICES = ['view', 'relay', 'control'];

  function rank(p) {
    return Object.prototype.hasOwnProperty.call(RANK, p) ? RANK[p] : 0;
  }

  /** p 보다 낮은 고를 수 있는 권한(보기만 이상)들. */
  function lowerThan(p) {
    return PERM_CHOICES.filter((c) => rank(c) < rank(p));
  }

  function permLabel(p) {
    return Object.prototype.hasOwnProperty.call(PERM_LABEL, p) ? PERM_LABEL[p] : String(p);
  }

  /** 코드 '012345' -> '012 345'. */
  function fmtCode(code) {
    const s = String(code || '');
    return s.length === 6 ? s.slice(0, 3) + ' ' + s.slice(3) : s;
  }

  /** 세션 확인 값 'ABCDEFGH' -> 'ABCD EFGH'. */
  function fmtConfirm(c) {
    const s = String(c || '');
    return s.length === 8 ? s.slice(0, 4) + ' ' + s.slice(4) : s;
  }

  function seconds(ms) {
    return Math.max(0, Math.ceil((typeof ms === 'number' ? ms : 0) / 1000));
  }

  function minSec(ms) {
    const s = seconds(ms);
    const m = Math.floor(s / 60);
    return m > 0 ? t('min_sec', { m: m, s: s % 60 }) : t('sec_only', { s: s % 60 });
  }

  /** 직접 입력한 값이 100.64.0.0/10(공유 주소 공간)의 IPv4 인가(F-05.6 — 이름은 본체가 해석한 뒤 경고를 준다). */
  function isSharedAddress(text) {
    const m = /^\s*(\d{1,3})\.(\d{1,3})\.(\d{1,3})\.(\d{1,3})(?::\d{1,5})?\s*$/.exec(String(text || ''));
    if (!m) return false;
    const a = Number(m[1]);
    const b = Number(m[2]);
    if ([m[1], m[2], m[3], m[4]].some((x) => Number(x) > 255)) return false;
    return a === 100 && b >= 64 && b <= 127;
  }

  /**
   * 기기 카드 상태(F-05.15 네 가지 + 코어의 두 가지). 코어 status 5값(connected·no_response·unknown·confirming·revoked)에는
   * "켜짐 · 로그인 대기" 가 없다 — 사양 §11 대로 깨우기 90초 판정(wake.outcome = powered_no_session) 또는 사용자가 누른
   * [켜져 있는지 확인] 결과(powered = yes)가 있을 때만 "응답 없음" 대신 그것을 보인다. 연결되면 연결됨이 이긴다.
   */
  function cardState(d, probed) {
    switch (d.status) {
      case 'connected':
        return { key: 'connected', label: T.STATE_CONNECTED, kind: 'ok' };
      case 'revoked':
        return { key: 'revoked', label: T.STATE_REVOKED, kind: 'off' };
      case 'confirming':
        return { key: 'confirming', label: T.STATE_CONFIRMING, kind: 'pending' };
      case 'no_response': {
        const woke = d.wake && d.wake.outcome === 'powered_no_session';
        if (woke || probed === 'yes') return { key: 'login_wait', label: T.STATE_LOGIN_WAIT, kind: 'pending' };
        return { key: 'no_response', label: T.STATE_NO_RESPONSE, kind: 'muted' };
      }
      default:
        return { key: 'unknown', label: T.STATE_UNKNOWN, kind: 'muted' };
    }
  }

  /** 깨우기 줄(A8 세 문구 + 알 수 없음). 깨우기 기록이 없으면 null. */
  function wakeLine(w) {
    if (!w) return null;
    switch (w.outcome) {
      case null:
      case undefined:
        return { kind: 'pending', text: T.WAKE_SENT(w.route, seconds(w.elapsed_ms)), outcome: 'running' };
      case 'connected':
        return { kind: 'ok', text: T.WAKE_CONNECTED, outcome: 'connected' };
      case 'powered_no_session':
        return { kind: 'pending', text: T.WAKE_POWERED_NO_SESSION, outcome: 'powered_no_session' };
      case 'no_signal':
        return { kind: 'warn', text: T.WAKE_NO_SIGNAL, outcome: 'no_signal' };
      default:
        return { kind: 'muted', text: T.WAKE_UNKNOWN, outcome: 'unknown' };
    }
  }

  /** 상대가 답한 마지막 오류 줄. CLOCK_SKEW 면 "시계 N분 차이"(§13). */
  function errorLine(d) {
    if (!d.last_error) return null;
    if (d.last_error === 'CLOCK_SKEW' && typeof d.skew_min === 'number') {
      return { key: 'clock_skew', text: T.CLOCK_SKEW(Math.abs(d.skew_min)) };
    }
    return { key: 'error', text: T.LAST_ERROR(d.last_error) };
  }

  /** 연결 받기 줄. */
  function listenLine(l) {
    if (!l) return { kind: 'muted', text: '' };
    if (l.open) return { kind: 'ok', text: T.LISTEN_OPEN(l.port), retry: false };
    if (l.error === 'no_address') return { kind: 'warn', text: T.LISTEN_NO_ADDRESS, retry: false };
    if (l.error) return { kind: 'warn', text: T.LISTEN_PORT_FAILED, retry: true };
    return { kind: 'muted', text: T.LISTEN_CLOSED, retry: false };
  }

  global.PC = global.PC || {};
  global.PC.peersText = {
    T: T, RANK: RANK, PERM_CHOICES: PERM_CHOICES, rank: rank, lowerThan: lowerThan, permLabel: permLabel, fmtCode: fmtCode,
    fmtConfirm: fmtConfirm, seconds: seconds, minSec: minSec, isSharedAddress: isSharedAddress, cardState: cardState,
    wakeLine: wakeLine, errorLine: errorLine, listenLine: listenLine,
  };
})(window);
