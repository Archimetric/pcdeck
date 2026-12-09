'use strict';
/* 알려진 프로그램 이름 사전 (03 §2.2) — 모르는 것은 파일 이름 그대로.
   Rust 쪽 `crates/pcdeck/src/text.rs` 의 KNOWN_NAMES 와 같아야 한다(Rust 시험이 이 파일을 읽어 대조한다 — explorer.exe 만 문구 표 키라 사전에서 뺀다). */
(function (global) {
  const KNOWN = {
    'chrome.exe': 'Chrome',
    'msedge.exe': 'Edge',
    'firefox.exe': 'Firefox',
    'code.exe': 'VS Code',
    'claude.exe': 'Claude',
    'zoom.exe': 'Zoom',
    'ms-teams.exe': 'Teams',
    'teams.exe': 'Teams',
    'obs64.exe': 'OBS',
    'discord.exe': 'Discord',
    'slack.exe': 'Slack',
    'node.exe': 'Node.js',
    'python.exe': 'Python',
    'msmpeng.exe': 'Microsoft Defender',
    'msedgewebview2.exe': 'WebView2',
  };

  /** 발표 모드에서는 본체가 이름을 이미 ●●● 로 바꿔 보낸다 — 사전에 없으니 그대로 나온다.
      explorer.exe 는 Windows 가 언어마다 다르게 부르는 이름이라 문구 표 키(native.name.file_explorer — 앱 화면과 같은 키)에서 지금 언어로 찾는다
      (표를 아직 못 받았으면 파일 이름 그대로). */
  function readableName(exe) {
    const lower = String(exe).toLowerCase();
    if (lower === 'explorer.exe') return global.PC.t && global.PC.t.isLoaded() ? global.PC.t('native.name.file_explorer') : String(exe);
    const hit = KNOWN[lower];
    return hit === undefined ? String(exe) : hit;
  }

  global.PC = global.PC || {};
  global.PC.names = { KNOWN, readableName };
})(window);
