'use strict';
/* 업데이트 (R6 S6 — SPEC-R6 §4.4·§4.5·§5, 문구 원본 = 03 [R6 S6] 줄). 설정 탭의 "업데이트" 칸과 홈·설정 탭 위 "다시 시작" 배너.
   - 값은 모두 본체 명령 update.status / update.check / update.install / update.restart. 화면은 파일·네트워크·레지스트리에 닿지 않는다.
   - 본체가 보낸 글자(변경 내용 notes·사유·메시지)는 textContent 로만 넣고, 변경 내용은 CSS white-space: pre-line 으로 줄바꿈만 보인다(마크업으로 해석될 길 없음).
   - [지금 확인]은 누른 뒤 10초 동안 누를 수 없다(R-16). 새 버전이 있으면 [지금 설치]/[나중에]. [지금 설치] 는 내려받기를 시작하고, 본체가 대조를 마치면 설치기를
     띄운 뒤 스스로 종료한다(그동안 이 화면은 1초마다 상태만 읽는다). [나중에]는 이 화면 안에서만 숨긴다(본체 상태는 그대로 — [지금 확인]이 다시 보여 준다).
   - 대화상자 없음(오버레이 클릭 흡수 함정 무관). 배너는 홈·설정 탭에서만 보인다. */
(function (global) {
  const PC = global.PC;
  const F = PC.format;
  const T = PC.updateText;
  const $ = (id) => document.getElementById(id);
  const CHECK_LOCK_MS = 10000;
  const POLL_MS = 1000;
  const BANNER_TABS = ['home', 'settings'];

  let last = null; // 마지막 update.status 응답
  let tab = 'home';
  let dismissed = null; // [나중에]를 누른 제안 버전
  let lockedUntil = 0;
  let unlockTimer = null;
  let pollTimer = null;
  let seq = 0; // 늦게 온 옛 응답을 버린다

  const fill = (tpl, v) => tpl.replace('x.y.z', v);
  const message = (e) => PC.t.errorMessage(e);

  /** 상태 글 한 줄(종류 + 글자). 순서: 배포처 없음 → 꺼짐 → 상태. */
  function statusLine(s, dismissedVersion) {
    if (!s.source_set) return { kind: '', text: T.noSource };
    if (!s.enabled) return { kind: '', text: T.off };
    switch (s.state) {
      case 'checking': return { kind: 'pending', text: T.checking };
      case 'downloading': return { kind: 'pending', text: fill(T.downloading, s.offered) };
      case 'available':
        return dismissedVersion === s.offered
          ? { kind: '', text: fill(T.later, s.offered) }
          : { kind: 'applied', text: fill(T.available, s.offered) };
      case 'ready': return { kind: 'applied', text: T.ready };
      case 'failed': return { kind: 'failed', text: PC.t.pick(s, 'reason') };
      default:
        return s.last_check_ms === null
          ? { kind: '', text: T.never }
          : { kind: 'applied', text: T.upToDate + ' (' + T.lastCheck + ' ' + F.clockTime(s.last_check_ms) + ')' };
    }
  }

  /** 변경 내용을 보일 때인가 — 새 버전이 있고 [나중에]로 숨기지 않았을 때(받는 중·준비됨·설치기 시작 실패 포함). */
  function showNotes(s) {
    return !!(s.offered && PC.t.pick(s, 'notes') && s.source_set && s.enabled && dismissed !== s.offered &&
      (s.state === 'available' || s.state === 'downloading' || s.state === 'ready' || (s.state === 'failed' && s.can_install)));
  }

  function bannerVisible(s, currentTab) {
    return !!(s && s.restart_needed && BANNER_TABS.includes(currentTab));
  }

  function setText(id, text) {
    $(id).textContent = text;
  }

  function render(s) {
    last = s;
    const line = statusLine(s, dismissed);
    const st = $('upd-status');
    st.className = line.kind ? 'status ' + line.kind : 'status';
    st.textContent = line.text;
    // 연속 실패 안내(본체 글자 — 링크 글자만, 자동 열기 없음)
    setText('upd-notice', PC.t.pick(s, 'notice'));
    $('upd-notice').hidden = !PC.t.pick(s, 'notice');
    // 변경 내용: textContent + pre-line
    const notes = showNotes(s);
    $('upd-notes-wrap').hidden = !notes;
    setText('upd-notes-label', T.notesLabel);
    setText('upd-notes', notes ? PC.t.pick(s, 'notes') : '');
    // 단추
    const busy = s.state === 'checking' || s.state === 'downloading' || s.state === 'ready';
    $('upd-check').disabled = !s.enabled || !s.source_set || busy || Date.now() < lockedUntil;
    const canInstall = !!(s.can_install && s.source_set && s.enabled && dismissed !== s.offered);
    $('upd-install').hidden = !canInstall;
    $('upd-later').hidden = !(canInstall && s.state === 'available');
    // 버전 두 줄 + 설치되지 않은 위치 한 줄
    setText('upd-running', fill(T.runningVersion, s.current));
    setText('upd-installed', s.installed ? fill(T.installedVersion, s.installed) : T.notInstalled);
    $('upd-elsewhere').hidden = s.placement !== 'elsewhere';
    setText('upd-elsewhere', T.elsewhere);
    // 배너
    $('restart-banner').hidden = !bannerVisible(s, tab);
    // 받는 중·확인 중에는 1초마다 상태만 읽는다
    clearTimeout(pollTimer);
    pollTimer = null;
    if (s.state === 'checking' || s.state === 'downloading') pollTimer = setTimeout(refresh, POLL_MS);
  }

  function renderUnavailable(e) {
    last = null;
    const st = $('upd-status');
    st.className = 'status failed';
    st.textContent = message(e);
    $('upd-notice').hidden = true;
    $('upd-notes-wrap').hidden = true;
    $('upd-check').disabled = true;
    $('upd-install').hidden = true;
    $('upd-later').hidden = true;
    $('upd-elsewhere').hidden = true;
    $('restart-banner').hidden = true;
  }

  async function refresh() {
    const mine = ++seq;
    try {
      const s = await PC.bridge.call('update.status');
      if (mine === seq) render(s);
    } catch (e) {
      if (mine === seq) renderUnavailable(e);
    }
  }

  function showResult(kind, text) {
    const el = $('upd-result');
    el.className = kind ? 'status ' + kind : 'status';
    el.textContent = text || '';
  }

  async function checkNow() {
    dismissed = null;
    showResult('', '');
    lockedUntil = Date.now() + CHECK_LOCK_MS;
    $('upd-check').disabled = true;
    clearTimeout(unlockTimer);
    unlockTimer = setTimeout(() => { if (last) render(last); }, CHECK_LOCK_MS + 50);
    try {
      const r = await PC.bridge.call('update.check');
      if (r.result !== 'started') showResult('', PC.t.pick(r, 'message'));
    } catch (e) {
      showResult('failed', message(e));
    }
    await refresh();
  }

  async function installNow() {
    if (!last || !last.offered) return;
    $('upd-install').disabled = true;
    showResult('', '');
    try {
      const r = await PC.bridge.call('update.install', { version: last.offered });
      if (r.result !== 'started' && r.result !== 'launching') showResult(r.result === 'launch_failed' ? 'failed' : '', PC.t.pick(r, 'message'));
    } catch (e) {
      showResult('failed', message(e));
    }
    $('upd-install').disabled = false;
    await refresh();
  }

  function later() {
    if (!last) return;
    dismissed = last.offered;
    showResult('', '');
    render(last);
  }

  async function restart() {
    $('btn-restart').disabled = true;
    setText('restart-result', '');
    try {
      const r = await PC.bridge.call('update.restart');
      if (r.result !== 'restarting') {
        setText('restart-result', PC.t.pick(r, 'message'));
        $('btn-restart').disabled = false;
      }
    } catch (e) {
      setText('restart-result', message(e));
      $('btn-restart').disabled = false;
    }
  }

  /** 탭이 바뀔 때(main.js): 배너는 홈·설정 탭에서만 보인다. */
  function onTab(t) {
    tab = t;
    if (last) $('restart-banner').hidden = !bannerVisible(last, tab);
  }

  function start() {
    $('upd-check').addEventListener('click', checkNow);
    $('upd-install').addEventListener('click', installNow);
    $('upd-later').addEventListener('click', later);
    $('btn-restart').addEventListener('click', restart);
    refresh();
  }

  global.PC.update = {
    start: start,
    refresh: refresh,
    render: render,
    onTab: onTab,
    // 시험용(순수 판정)
    statusLine: statusLine,
    showNotes: showNotes,
    bannerVisible: bannerVisible,
  };
})(window);
