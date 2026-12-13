'use strict';
/* 탭 전환과 5초 갱신. 열 때 보여 줄 탭은 주소 조각(#home | #modes | #optimize | #winset | #tools | #storage | #devices | #settings | #diagnostics) 또는 본체의 navigate 푸시가 정한다. */
(function (global) {
  const PC = global.PC;
  const TABS = ['home', 'modes', 'optimize', 'winset', 'tools', 'storage', 'devices', 'settings', 'diagnostics'];
  const REFRESH_MS = 5000;
  let current = 'home';

  const panels = {
    // 홈·설정 탭 위의 "다시 시작" 배너(R6 S6)는 업데이트 상태(설치된 버전 ≠ 실행 중 버전)를 따라 5초마다 다시 읽는다
    // 홈의 Claude 세션 묶음 카드(R-042)는 이 5초 갱신에서 부르지만 실제 읽기는 처음 1회 + 60초 간격만(agent-sessions.js 가 간격을 지킨다).
    // 홈 갱신이 진단 응답(안전 모드 여부)을 받은 **뒤에** 부른다 — 안전 모드면 그 카드는 명령을 보내지 않는다
    home: () => { PC.home.refresh().catch(() => {}).then(() => PC.claudeSessions.refresh()); PC.update.refresh(); },
    modes: () => PC.modes.refresh(),
    optimize: () => PC.optimize.refresh(),
    storage: () => PC.storage.refresh(),
    // Windows 설정(R9-T4) — 문구 표·카탈로그·상태 읽기. 상태는 표를 먼저 그린 뒤 채운다(F-24.3)
    winset: () => PC.winset.refresh(),
    // 도구(R12-T6) — 하위 화면의 목록은 처음·[다시 읽기]·동작 뒤·토큰 만료 직전에만 읽는다(tools.js)
    tools: () => PC.tools.refresh(),
    // 내 기기(R5-T7a) — 이 PC · 연결 받기 · 기기 카드(5초) + 페어링 진행 중이면 그 상태(1초, peers.js 가 따로 돈다)
    devices: () => PC.peers.refresh(),
    // 설정 탭의 "감지된 클라우드 없음" 한 줄(F-03.13)은 저장공간 쪽 클라우드 읽기와 같은 값에서 나온다
    // "Claude Code 연결" 카드는 Claude 폴더가 있을 때만 생긴다(F-04.1) — 갱신이 그 판단도 한다
    // "일정" 칸(R7 S4)은 캘린더 상태 줄을 5초마다 다시 읽는다(주소는 읽지 않는다 — 응답에 없다)
    // "업데이트" 칸(R6 S6)도 같은 5초 갱신(받는 중·확인 중에는 update.js 가 1초마다 따로 읽는다)
    // 화면 언어·화면 테마(R13 T-B2)·변경 기록 칸(R9-T4)도 같은 5초 갱신
    settings: () => { PC.settings.refresh(); PC.cloud.reload(); PC.claude.refresh(); PC.calendar.refresh(); PC.update.refresh(); PC.wsLang.refresh(); PC.themeChoice.refresh(); PC.wsHistory.refresh(); },
    diagnostics: () => PC.diagnostics.refresh(),
  };

  function show(tab) {
    if (!TABS.includes(tab)) tab = 'home';
    // 설정 탭을 떠나면 그 탭의 확인 대화상자를 닫는다(숨겨진 탭 안에 열린 채 남아 페이지 전체가 눌리지 않는 일이 없게)
    if (tab !== 'settings') PC.claude.closeDialogs();
    // "문서" 칸의 읽기 전용 대화상자(R13 T-P, docs.js)도 같다 — 설정 탭을 떠나면 닫는다(DOM 에서 뺀다)
    if (tab !== 'settings' && PC.docs) PC.docs.close();
    // 내 기기 탭도 같다 — 대화상자만 닫고 대기·연결 시도는 그대로 둔다(돌아오면 상태를 다시 읽어 연다)
    if (tab !== 'devices') PC.peers.closeDialogs();
    // Windows 설정의 경고 창·확인 창(R9-T4)도 그 탭(과 변경 기록이 있는 설정 탭)을 떠나면 닫는다 — 기다리던 흐름은 취소로 끝난다.
    // 같은 대화상자를 도구 탭(R12-T6)과 저장공간 탭의 위험 경고 창도 쓴다 — 그 탭에 머무는 동안(같은 탭 navigate 포함)에는 닫지 않는다
    if (tab !== current && !(tab === 'settings' && current === 'winset') && !(tab === 'winset' && current === 'settings')) PC.wsUi.closeAll();
    // 도구 탭을 떠나면 이 PC 정보 화면의 캡처 제외를 설정 상태로 되돌린다(M-7 ①)
    PC.tools.onTab(tab);
    // 요약 내보내기 미리보기(홈 탭의 대화상자)도 홈을 떠나면 닫는다 — 저장 전이라 파일은 없다
    if (tab !== 'home') PC.summary.close();
    current = tab;
    PC.update.onTab(tab);
    TABS.forEach((t) => {
      const selected = t === tab;
      const btn = document.getElementById('tab-' + t);
      btn.setAttribute('aria-selected', String(selected));
      btn.tabIndex = selected ? 0 : -1;
      document.getElementById('panel-' + t).hidden = !selected;
    });
    panels[tab]();
    if (tab === 'devices') PC.peers.onShow();
  }

  function onTabKey(ev) {
    const i = TABS.indexOf(current);
    let next = -1;
    if (ev.key === 'ArrowRight') next = (i + 1) % TABS.length;
    else if (ev.key === 'ArrowLeft') next = (i + TABS.length - 1) % TABS.length;
    else if (ev.key === 'Home') next = 0;
    else if (ev.key === 'End') next = TABS.length - 1;
    if (next < 0) return;
    ev.preventDefault();
    show(TABS[next]);
    document.getElementById('tab-' + TABS[next]).focus();
  }

  /** 본체와 연결되지 않으면 문구 표를 받을 수 없다 — 이 한 줄만 표 밖에서 두 언어를 직접 갖는다(브라우저 언어로 고른다). */
  function noBridgeText() {
    const ko = /^ko/i.test(String((global.navigator && global.navigator.language) || ''));
    return ko
      ? '이 화면은 pcdeck 본체 안에서만 동작합니다. (본체와 연결되지 않았습니다)' // text-exempt: 본체 없이는 문구 표를 받을 수 없음
      : 'This page only works inside pcdeck. (It is not connected to pcdeck.)';
  }

  function init() {
    TABS.forEach((t) => {
      const btn = document.getElementById('tab-' + t);
      btn.addEventListener('click', () => show(t));
      btn.addEventListener('keydown', onTabKey);
    });
    PC.home.start();
    PC.claudeSessions.start();
    PC.settings.start();
    PC.calendar.start();
    PC.update.start();
    PC.modes.start();
    PC.optimize.start();
    PC.storage.start();
    PC.peers.start();
    PC.winset.start();
    PC.tools.start();
    PC.bridge.on('navigate', (d) => show(d && d.tab));
    // 언어가 바뀌면 지금 보이는 탭을 바로 다시 읽어 그린다(5초 갱신을 기다리지 않는다 — 탭 이름 같은 정적 글자는 i18n-dom.js 가 채운다)
    PC.t.onChange(() => { if (init.done) panels[current](); });
    if (!PC.bridge.connected) {
      const b = document.getElementById('banner');
      b.hidden = false;
      b.textContent = noBridgeText();
    }
    show(location.hash.replace('#', ''));
    init.done = true;
    setInterval(() => {
      if (!document.hidden) panels[current]();
    }, REFRESH_MS);
    // 창을 최소화하면 본체가 웹뷰를 숨긴다(document.hidden — 그동안 위 갱신이 멈춘다). 다시 보이면 5초를 기다리지 않고 지금 탭을 한 번 읽는다
    document.addEventListener('visibilitychange', () => {
      if (!document.hidden) panels[current]();
    });
  }

  global.PC.main = { show: show };
  init();
})(window);
