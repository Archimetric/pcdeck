'use strict';
/* IF-09 다리 (화면 쪽). 웹 페이지는 DB·파일·네트워크에 직접 접근하지 않고, 본체와는
   window.chrome.webview.postMessage(문자열) 로만 말한다 (03 §5.10 규칙 ①).
   요청 봉투 {"v":1,"id":정수,"cmd":"이름","args":{...}} -> 응답 {"id":..,"ok":{..}} 또는 {"id":..,"error":{"code","message","message_ko"}} (message = 본체가 지금 언어로 푼 문구, message_ko 는 한 판 동안 함께 온다).
   푸시 {"event":"이름","data":{..}} 는 on(event, fn) 으로 받는다. */
(function (global) {
  const TIMEOUT_MS = 8000;
  const wv = global.chrome && global.chrome.webview;
  const pending = new Map();
  const handlers = new Map();
  let nextId = 1;

  /** 본체와 말할 수 없을 때(연결 없음·시간 초과)의 오류 — 화면에 보이는 글자는 코드의 문구 키(error.internal·error.timeout)가 지금 언어로 정한다
      (PC.t.errorMessage). `message` 칸은 일부러 없다(이 화면이 만든 오류라 본체가 언어를 풀어 줄 수 없다) — detail 은 영어 진단용. */
  function failure(code, detail) {
    return { code: code, detail: detail };
  }

  /** 명령을 보내고 ok 내용을 돌려받는다. 실패하면 {code, ...} 로 reject. timeoutMs 는 오래 걸리는 명령(모드)용. */
  function call(cmd, args, timeoutMs) {
    return new Promise((resolve, reject) => {
      if (!wv) {
        reject(failure('INTERNAL', 'the dashboard is not connected to pcdeck'));
        return;
      }
      const id = nextId++;
      const req = { v: 1, id: id, cmd: cmd };
      if (args) req.args = args;
      const timer = setTimeout(() => {
        pending.delete(id);
        reject(failure('TIMEOUT', 'no response'));
      }, timeoutMs || TIMEOUT_MS);
      pending.set(id, { resolve: resolve, reject: reject, timer: timer });
      wv.postMessage(JSON.stringify(req));
    });
  }

  function on(event, fn) {
    if (!handlers.has(event)) handlers.set(event, []);
    handlers.get(event).push(fn);
  }

  function onMessage(e) {
    let msg;
    try {
      msg = JSON.parse(e.data);
    } catch (_) {
      return;
    }
    if (msg === null || typeof msg !== 'object') return;
    if (typeof msg.event === 'string') {
      (handlers.get(msg.event) || []).forEach((fn) => fn(msg.data));
      return;
    }
    if (typeof msg.id === 'number' && pending.has(msg.id)) {
      const p = pending.get(msg.id);
      pending.delete(msg.id);
      clearTimeout(p.timer);
      if (msg.error) p.reject(msg.error);
      else p.resolve(msg.ok);
    }
  }

  if (wv) wv.addEventListener('message', onMessage);

  global.PC = global.PC || {};
  global.PC.bridge = { call: call, on: on, connected: !!wv };
})(window);
