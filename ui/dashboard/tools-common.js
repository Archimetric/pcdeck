'use strict';
/* "도구" 탭(R12-T6)의 공용 부품 — 문구 · 오류 글자 · 촘촘한 표 · 꼬리표 · 확인 창 · 응답 모양 검사.
   - 문구는 본체 문구 표(i18n.table — winset-text.js 가 받아 둔다)의 키로만 말한다. 이 탭의 화면 코드에는 한국어·영어 글자를 직접 쓰지 않는다.
   - 열거된 글자(시작 항목 이름·명령줄·게시자, 작업 이름·폴더·만든 이·설명, 앱 이름·게시자)는 **다른 프로그램이 정한 신뢰하지 않는 글자**다(SPEC-R12 H-1).
     본체가 정규화해 보내지만 화면도 textContent · 속성 값으로만 넣는다(dom.js 의 h · fill). 마크업으로 바꾸는 속성은 쓰지 않는다(tools/check_ui_dom.py).
   - 확인 창은 Windows 설정 탭의 대화상자(winset-ui.js — 열 때 DOM 에 넣고 닫으면 뺀다)를 그대로 쓴다. 기본 초점 = [취소]. */
(function (global) {
  const PC = global.PC;
  const h = PC.dom.h;
  const F = PC.format;
  const t = (key, params) => PC.wsText.t(key, params);
  /** 목록은 본체가 10초에 끊고(TOOLS_TIMEOUT), 동작은 30초에 끊는다 — 다리 기다림은 그보다 조금 길게. */
  const LIST_MS = 15000;
  const ACT_MS = 40000;

  function call(cmd, args, ms) {
    return PC.bridge.call(cmd, args, ms || ACT_MS);
  }

  function shapeError(what) {
    return { code: 'BAD_SHAPE', message: 'bad shape: ' + what };
  }

  const TYPES = {
    string: (v) => typeof v === 'string',
    number: (v) => typeof v === 'number' && isFinite(v),
    bool: (v) => typeof v === 'boolean',
    array: (v) => Array.isArray(v),
    object: (v) => v !== null && typeof v === 'object' && !Array.isArray(v),
  };

  /** 응답 모양 검사: spec = { 키: '종류' | '?종류'(null 허용) }. 모르는 키는 무시하고, 필요한 키가 없거나 종류가 다르면 BAD_SHAPE 를 던진다. */
  function need(o, spec, what) {
    if (!TYPES.object(o)) throw shapeError(what);
    Object.keys(spec).forEach((k) => {
      const want = spec[k];
      const nullable = want.charAt(0) === '?';
      const type = nullable ? want.slice(1) : want;
      const v = o[k];
      if (v === null && nullable) return;
      if (v === undefined || v === null || !TYPES[type](v)) throw shapeError(what + '.' + k);
    });
    return o;
  }

  /** 오류 응답 → 보일 글자. 다리 쪽 기다림 초과(TIMEOUT)는 네트워크 문구가 아니라 "아직 답하지 않았습니다". */
  function errText(e) {
    if (!e) return t('tools.ui.err_unknown');
    if (e.code === 'BAD_SHAPE') return t('tools.ui.err_shape');
    if (e.code === 'TIMEOUT') return t('tools.ui.no_reply');
    return PC.wsText.errorText(e);
  }

  /** 한 줄 말줄임 글자(전체는 툴팁). 행이 펼쳐지면(tl-open) 접히지 않고 다 보인다. */
  function clip(text, cls) {
    const s = text === null || text === undefined ? '' : String(text);
    return h('span', { class: 'tl-clip' + (cls ? ' ' + cls : ''), title: s, text: s });
  }

  /** 꼬리표 묶음 — list = [[글자, 꾸밈 클래스], …], 글자가 비면 건너뛴다. 하나도 없으면 null. */
  function tags(list) {
    const kids = list.filter((x) => x && typeof x[0] === 'string' && x[0] !== '').map((x) => h('span', { class: 'tag' + (x[1] ? ' ' + x[1] : ''), text: x[0] }));
    return kids.length ? h('span', { class: 'tl-tags' }, kids) : null;
  }

  function timeText(ms) {
    // 예약 작업 표의 마지막·다음 실행 칸 = 표 줄 안 날짜(올해 "12-05 03:26", 연도가 다르면 연도 포함 — format.js 날짜 규칙 ②)
    return typeof ms === 'number' && ms > 0 ? F.shortDateTime(ms) : t('tools.ui.never');
  }

  function sizeText(bytes) {
    if (typeof bytes !== 'number' || !isFinite(bytes)) return '';
    return F.fmtSize(bytes);
  }

  /** 촘촘한 표. cols = [{ key, wide }] — 머리글 = 문구 키 tools.ui.col.<key>(줄바꿈 없음). rows = <tr> 들. */
  function table(cols, rows, extraClass) {
    return h('div', { class: 'tl-wrap' },
      h('table', { class: 'table tl-table' + (extraClass ? ' ' + extraClass : '') },
        h('thead', {}, h('tr', {}, cols.map((c) => h('th', { scope: 'col', class: c.wide ? 'tl-wide' : (c.num ? 'num' : null), text: t('tools.ui.col.' + c.key) })))),
        h('tbody', {}, rows)));
  }

  /** 행 펼침 단추 — 누르면 그 행의 말줄임이 풀리고 숨은 줄(tl-sub)이 보인다. */
  function detailsButton(getRow, label) {
    const b = h('button', { type: 'button', class: 'tl-mini linklike', 'aria-expanded': 'false', text: t('tools.ui.details'), 'aria-label': t('tools.ui.details') + ': ' + label });
    b.addEventListener('click', () => {
      const tr = getRow();
      if (!tr) return;
      const open = !tr.classList.contains('tl-open');
      if (open) tr.classList.add('tl-open'); else tr.classList.remove('tl-open');
      b.setAttribute('aria-expanded', String(open));
    });
    return b;
  }

  /** 한 줄 안내(실패면 굵은 빨강). 빈 글자면 줄이 숨는다(CSS :empty). */
  function setMsg(el, text, failed) {
    if (!el) return;
    el.className = 'tl-msg' + (failed ? ' failed' : '');
    el.textContent = text || '';
  }

  /** 결과 행(result·unchanged)의 글자. */
  function resultText(o) {
    if (!o) return t('tools.ui.result.pending');
    if (o.unchanged === true || o.changed === false) return t('tools.ui.result.unchanged');
    return t('tools.ui.result.' + (['ok', 'not_applied', 'failed'].indexOf(o.result) >= 0 ? o.result : 'pending'));
  }

  /** 결과 행의 이유 글자(본체 reason_text → error_text → 오류 코드 문구 순). 없으면 ''. */
  function reasonText(o) {
    if (!o) return '';
    if (typeof o.reason_text === 'string' && o.reason_text) return o.reason_text;
    if (typeof o.error_text === 'string' && o.error_text) return o.error_text;
    if (typeof o.error_code === 'string' && o.error_code) return PC.wsText.errorText({ code: o.error_code });
    return '';
  }

  /** 확인 창 — spec = { title, body, okLabel, okKind }. 기본 초점·Esc·창 닫기 = [취소]. 결과 = 참(확인)/거짓(취소). */
  function confirm(spec) {
    return new Promise((resolve) => {
      let handle = null;
      let done = false;
      const finish = (v) => { if (done) return; done = true; if (handle) handle.close(); resolve(v); };
      handle = PC.wsUi.openDialog({
        title: spec.title,
        body: spec.body,
        focus: 'cancel',
        buttons: [
          { key: 'cancel', label: t('tools.ui.cancel'), onClick: () => finish(false) },
          { key: 'ok', label: spec.okLabel, kind: spec.okKind || 'primary', onClick: () => finish(true) },
        ],
        onDismiss: () => finish(false),
        onAbort: () => finish(false),
      });
    });
  }

  global.PC.toolsUi = {
    t: t, call: call, need: need, shapeError: shapeError, errText: errText, clip: clip, tags: tags, timeText: timeText, sizeText: sizeText,
    table: table, detailsButton: detailsButton, setMsg: setMsg, resultText: resultText, reasonText: reasonText, confirm: confirm, LIST_MS: LIST_MS, ACT_MS: ACT_MS,
  };
})(window);
