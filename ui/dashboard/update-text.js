'use strict';
/* 업데이트 화면의 문구(R6 S6). 원본 = 03 `[R6 S6]` 줄 = 코어 `ipc/update.rs` 의 `text` — 시험(코어 `update_doc_strings`·앱 `assets` 시험)이 세 곳을 글자 단위로 대조한다.
   `x.y.z` 는 버전 자리표시자(화면이 실제 버전으로 바꾼다). 고정 글자(텔레메트리 줄·스위치 이름·설명·단추·배너)는 index.html 에 있고, 본체가 보내는 사유·메시지
   (`reason`·`message`·`notice` — 본체가 지금 언어로 푼 글자, 옛 `*_ko` 는 PC.t.pick 의 대체)는 본체 글자 그대로 보여 준다. */
(function (global) {
  const PC = global.PC;
  // 글자 = 문구 표(dash.update.*, R13 T-B2 — 영어 화면에 한국어가 남지 않게). 화면 코드는 예전처럼 T.noSource 로 읽고, 읽을 때마다 지금 언어로 찾는다.
  // 버전 자리는 예전처럼 x.y.z 로 돌려주고 update.js 가 실제 버전으로 바꾼다.
  const KEYS = {
    noSource: 'no_source', off: 'off', never: 'never', checking: 'checking', upToDate: 'up_to_date', lastCheck: 'last_check', available: 'available',
    notesLabel: 'notes_label', downloading: 'downloading', ready: 'ready', later: 'later', runningVersion: 'running_version',
    installedVersion: 'installed_version', notInstalled: 'not_installed', elsewhere: 'elsewhere',
  };
  const T = {};
  Object.keys(KEYS).forEach((name) => {
    Object.defineProperty(T, name, { enumerable: true, get: () => PC.t('dash.update.' + KEYS[name], { version: 'x.y.z' }) });
  });
  global.PC.updateText = T;
})(window);
