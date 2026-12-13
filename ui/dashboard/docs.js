'use strict';
/* 설정 탭 "문서" 칸 — [면책] [개인정보] [이용 조건] [오픈소스 고지] [라이선스 (GPL-3.0)] 를 읽기 전용 대화상자로 연다 (R13 T-P, R-028 Q6, R-044).
   글은 본체 명령 docs.get 이 준다(앱 실행 파일에 담긴 글 — 지금 화면 언어 판의 일반 글. 네트워크·파일 없음). 이 파일은 글을 그릴 뿐이다.
   오버레이 함정(오버레이 클릭 흡수 함정 — 프로젝트 CLAUDE.md 알려진 함정 참고): 대화상자는 **열 때 DOM 에 넣고 닫으면 DOM 에서 뺀다.**
   display:none · inert · 투명한 덮개로 남겨 두지 않는다 — 닫힌 뒤에는 이 파일이 만든 노드가 문서에 하나도 없어야 한다.
   표준 <dialog> + showModal 이라 화면 전체를 덮는 래퍼가 없다(배경은 ::backdrop). 한 번에 하나만 열린다. 글은 textContent 로만 넣는다. */
(function (global) {
  const PC = global.PC;
  const h = PC.dom.h;
  const t = (key, params) => PC.t('dash.settings.' + key, params);
  const DOCS = ['disclaimer', 'privacy', 'terms', 'notices', 'license'];
  const state = { dlg: null, opener: null, seq: 0, doc: null };

  function close() {
    if (!state.dlg) return;
    state.seq += 1; // 닫은 뒤 늦게 오는 응답은 무시한다
    const dlg = state.dlg;
    const opener = state.opener;
    state.dlg = null;
    state.opener = null;
    state.doc = null;
    if (dlg.parentNode) dlg.parentNode.removeChild(dlg);
    if (opener && opener.isConnected && typeof opener.focus === 'function') opener.focus();
  }

  /** 번호 제목 줄("1. 총칙", "2. 개인정보 …")만 굵게 — 나머지 글은 그대로. 본체가 준 글자는 마크업이 아니라 글자로만 넣는다(textContent·createTextNode — 마크업으로 해석되는 속성은 쓰지 않는다).
      이어지는 일반 줄은 한 덩어리 글자로 묶고 줄바꿈은 그대로 둔다 — 대화상자 본문 글자(textContent)는 본체가 준 글과 한 글자도 다르지 않다. */
  const HEADING = /^\d+\. /;

  function paint(body, text) {
    const kids = [];
    let plain = '';
    text.split('\n').forEach((line, i) => {
      const sep = i > 0 ? '\n' : '';
      if (HEADING.test(line)) {
        kids.push(plain + sep, h('strong', { text: line }));
        plain = '';
      } else {
        plain += sep + line;
      }
    });
    if (plain !== '') kids.push(plain);
    PC.dom.fill(body, kids);
  }

  async function load(doc, body, seq) {
    try {
      const r = await PC.bridge.call('docs.get', { doc: doc });
      if (seq !== state.seq || !state.dlg) return;
      paint(body, r && typeof r.text === 'string' ? r.text : '');
      body.scrollTop = 0;
    } catch (e) {
      if (seq !== state.seq || !state.dlg) return;
      body.textContent = t('docs_failed', { why: PC.t.errorMessage(e) });
    }
  }

  function open(doc) {
    if (DOCS.indexOf(doc) < 0) return;
    if (state.dlg) close();
    const opener = document.activeElement;
    const title = t('docs_' + doc);
    const titleId = 'doc-dlg-title';
    const body = h('div', { class: 'doc-text', id: 'doc-text', tabindex: '0', role: 'region', 'aria-label': t('docs_body_label'), text: PC.t('dash.common.loading') });
    const closeBtn = h('button', { type: 'button', id: 'doc-close', text: PC.t('dash.common.close'), on: { click: close } });
    const dlg = h('dialog', { class: 'stor-dialog doc-dialog', id: 'doc-dialog', 'aria-labelledby': titleId, 'aria-modal': 'true' },
      h('h2', { id: titleId, text: title }),
      h('div', { class: 'dlg-body' }, body),
      h('div', { class: 'dlg-actions' }, closeBtn));
    state.dlg = dlg;
    state.opener = opener;
    state.doc = doc;
    state.seq += 1;
    const seq = state.seq;
    dlg.addEventListener('cancel', (ev) => { ev.preventDefault(); close(); });
    dlg.addEventListener('close', () => { if (state.dlg === dlg) close(); });
    document.body.appendChild(dlg);
    if (typeof dlg.showModal === 'function') dlg.showModal();
    else dlg.setAttribute('open', '');
    closeBtn.focus();
    load(doc, body, seq);
  }

  function isOpen() {
    return state.dlg !== null;
  }

  function start() {
    DOCS.forEach((doc) => {
      const btn = document.getElementById('doc-' + doc);
      if (btn) btn.addEventListener('click', () => open(doc));
    });
  }

  global.PC.docs = { open: open, close: close, isOpen: isOpen, state: state, DOCS: DOCS };
  start();
})(window);
