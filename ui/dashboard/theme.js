'use strict';
/* 대시보드 테마 (R13 T-B2 · SPEC-R13 D-8 · F-39.2). 지금 테마는 **앱이 정한다** — 설정 ui_theme(자동·어두운·밝은)와 Windows 상태(앱 모드·고대비)로
   앱이 판정한 값(dark | light | high_contrast)을 다리 전용 조회 `theme.get` 으로 받고, 바뀔 때의 알림 `theme.changed` 로 따라간다
   (웹뷰의 prefers-color-scheme 은 쓰지 않는다 — 사용자가 직접 고른 값과 어긋난다). 고대비는 고르는 값이 아니라 Windows 상태라 켜져 있으면
   무엇을 골랐든 high_contrast(D-8).
   적용 = <html data-theme="..."> 속성 하나. 색은 style.css 가 이 속성으로 변수 세트를 고른다(색 원본 = 앱 theme/table.rs, tools/check_theme.py 가 대조).
   본체를 못 읽으면 기본 어두운(D-17) 그대로 둔다. */
(function (global) {
  const PC = global.PC;
  const THEMES = ['dark', 'light', 'high_contrast'];
  const listeners = [];
  let current = 'dark';
  let info = null;

  function get() {
    return current;
  }

  /** theme.get 응답·theme.changed 알림 본문 {theme, chosen, high_contrast_on, apps_light, high_contrast_overrides} 을 적용한다. 모양이 다르면 무시. */
  function apply(data) {
    if (!data || typeof data !== 'object' || THEMES.indexOf(data.theme) < 0) return false;
    const changed = data.theme !== current;
    current = data.theme;
    info = data;
    if (global.document && global.document.documentElement) global.document.documentElement.setAttribute('data-theme', current);
    listeners.slice().forEach((fn) => {
      try {
        fn(current, info, changed);
      } catch (e) {
        if (global.console && global.console.error) global.console.error('PC.theme onChange', e);
      }
    });
    return true;
  }

  /** 본체에서 지금 테마를 다시 읽는다(시작 때·설정 탭을 볼 때). 실패하면 이전 값 그대로 — reject. */
  async function load() {
    const r = await PC.bridge.call('theme.get');
    if (!apply(r)) throw PC.t.shapeError('theme.get');
    return r;
  }

  function onChange(fn) {
    listeners.push(fn);
    return () => {
      const i = listeners.indexOf(fn);
      if (i >= 0) listeners.splice(i, 1);
    };
  }

  function start() {
    PC.bridge.on('theme.changed', apply);
    if (PC.bridge.connected) load().catch(() => {});
  }

  global.PC.theme = { get: get, info: () => info, apply: apply, load: load, onChange: onChange, THEMES: THEMES };
  start();
})(window);
