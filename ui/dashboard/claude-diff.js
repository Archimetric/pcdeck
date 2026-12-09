'use strict';
/* 변경 미리보기의 차이 표시. 본체(claude.hook_preview)가 준 hunks = [{ op: 'add' | 'del', line, text }] — **우리 조각만** 들어 있다(설정 파일의
   다른 줄은 응답에 없다). 원문 텍스트는 언제나 textContent 로만 넣는다(문자열을 마크업으로 바꾸는 속성은 쓰지 않는다) — 설정 파일 글자가
   마크업으로 해석될 길이 없다. 화면이 값을 가리거나 고치지 않는다: 본체가 준 글자 그대로. 색에만 기대지 않게 줄 앞에 "+" / "−" 를 붙인다. */
(function (global) {
  const PC = global.PC;
  const h = PC.dom.h;
  /** 한 번에 보이는 줄 수 상한(조각 8개 ≈ 100줄 — 이보다 길면 나머지는 줄 수만 알린다). */
  const MAX_LINES = 300;

  function linesOf(text) {
    const all = String(text).split(/\r\n|\r|\n/);
    while (all.length > 0 && all[0].trim() === '') all.shift();
    while (all.length > 0 && all[all.length - 1].trim() === '') all.pop();
    return all;
  }

  /** hunks 를 그릴 노드. 비어 있으면 null. */
  function render(hunks) {
    const list = Array.isArray(hunks) ? hunks : [];
    if (list.length === 0) return null;
    let budget = MAX_LINES;
    let omitted = 0;
    const blocks = [];
    list.forEach((hk) => {
      const op = hk.op === 'del' ? 'del' : 'add';
      const all = linesOf(hk.text);
      const shown = all.slice(0, Math.max(budget, 0));
      budget -= shown.length;
      omitted += all.length - shown.length;
      if (shown.length === 0) return;
      const mark = op === 'add' ? '+ ' : '− ';
      blocks.push(h('div', { class: 'cd-hunk', data: { op: op } },
        h('p', { class: 'cd-head', text: PC.t(op === 'add' ? 'dash.hooks.diff_added' : 'dash.hooks.diff_removed', { line: Number(hk.line) || 1 }) }),
        h('pre', { class: 'cd-pre' }, shown.map((ln) => h('span', { class: 'cd-line cd-' + op, text: mark + ln })))));
    });
    return h('div', { class: 'cd-diff', role: 'group', 'aria-label': PC.t('dash.hooks.diff_label') },
      blocks, omitted > 0 ? h('p', { class: 'hint', text: PC.t('dash.hooks.diff_omitted', { n: omitted }) }) : null);
  }

  global.PC.claudeDiff = { render: render, MAX_LINES: MAX_LINES };
})(window);
