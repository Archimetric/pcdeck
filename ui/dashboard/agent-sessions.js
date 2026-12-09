'use strict';
/* 홈 → "Claude 세션 묶음" 카드 (원장 R-042). **보기 전용** — 끄기·종료·작업 집합 줄이기 단추가 없다.
   명령: memory.claude_sessions (인자 없음, 대시보드 전용). 응답 모양·필드 뜻의 SSOT = 코어 ipc/memory.rs 머리 주석.
   - 문구는 문구 키로만 말한다(PC.wsText.t = PC.t — 본체 문구 표 dash_memory.rs, 언어가 바뀌면 PC.t.onChange 로 다시 그린다). 이 파일 코드에는 한국어 글자가 없다.
   - 서버 이름·실행 파일 이름은 다른 프로그램의 명령줄에서 뽑은 신뢰하지 않는 글자다 — textContent·속성 값으로만 넣는다(dom.js 의 h).
   - 발표 모드(masked)면 본체가 이름을 이미 가려 보낸다. 화면은 받은 그대로 보이고 다시 풀지 않는다.
   - 읽지 못한 것(메모리 못 읽음·부모 확인 못 함·이름 못 뽑음)은 지어내지 않고 개수로 밝힌다.
   - 안전 모드(home.js 가 받은 진단 응답 값 PC.home.safe())면 명령을 보내지 않고 안내 한 줄만 보인다.
   - 읽기: 홈 탭이 보이기 시작할 때 1회 + 보이는 동안 EVERY_MS 마다(main.js 의 5초 갱신이 refresh 를 부르고 여기서 간격을 지킨다) + [새로 고침]. */
(function (global) {
  const PC = global.PC;
  const h = PC.dom.h;
  const F = PC.format;
  const t = (key, params) => PC.wsText.t(key, params);
  const CMD = 'memory.claude_sessions';
  /** 본체는 프로세스마다 명령줄 이름 조각을 읽는다 — 기본 다리 기다림(8초)보다 넉넉히. */
  const READ_MS = 15000;
  /** 보이는 동안 다시 읽는 간격(30초 이상 — 원장 R-042 위임 조건). */
  const EVERY_MS = 60000;
  const S = { data: null, error: null, readAt: 0, busy: false, root: null, safe: false };

  const isNum = (v) => typeof v === 'number' && isFinite(v);
  const isNumOrNull = (v) => v === null || isNum(v);
  const isStr = (v) => typeof v === 'string';

  function shapeError(what) {
    return { code: 'BAD_SHAPE', message: 'bad shape: ' + what };
  }

  /** spec = { 키: 검사 함수 }. 필요한 키가 없거나 종류가 다르면 BAD_SHAPE. 모르는 키는 무시한다. */
  function need(o, spec, what) {
    if (o === null || typeof o !== 'object' || Array.isArray(o)) throw shapeError(what);
    Object.keys(spec).forEach((k) => { if (!spec[k](o[k])) throw shapeError(what + '.' + k); });
    return o;
  }

  function check(r) {
    need(r, { ts_ms: isNum, masked: (v) => typeof v === 'boolean', claude_process_count: isNum, sessions: Array.isArray, duplicates: Array.isArray }, CMD);
    r.sessions.forEach((s, i) => {
      const at = CMD + '.sessions[' + i + ']';
      need(s, {
        pid: isNum, started_ms: isNumOrNull, commit_bytes: isNumOrNull, total_commit_bytes: isNum, descendant_count: isNum, descendant_commit_bytes: isNum,
        descendant_unreadable_count: isNum, unverified_child_count: isNum, nested_claude_count: isNum, kinds: Array.isArray,
      }, at);
      s.kinds.forEach((k, j) => need(k, { name: isStr, source: isStr, process_count: isNum, commit_bytes: isNum, unreadable_count: isNum }, at + '.kinds[' + j + ']'));
    });
    r.duplicates.forEach((d, i) => need(d, { label: isStr, process_count: isNum, session_count: isNum, total_commit_bytes: isNum }, CMD + '.duplicates[' + i + ']'));
    return r;
  }

  /** 1000 MB 이상은 GB, 그 아래는 MB 소수 한 자리 — 도구 탭과 같은 표기(format.js fmtSize 한 곳). */
  function size(bytes) {
    return F.fmtSize(isNum(bytes) ? bytes : 0);
  }

  function errText(e) {
    if (!e) return t('memory.claude.err_unknown');
    if (e.code === 'BAD_SHAPE') return t('memory.claude.err_shape');
    if (e.code === 'TIMEOUT') return t('memory.claude.no_reply');
    return PC.wsText.errorText(e);
  }

  /** 꼬리표 묶음 — list = [[글자, 꾸밈 클래스, 툴팁]]. 하나도 없으면 null. */
  function tags(list) {
    const kids = list.filter((x) => x && isStr(x[0]) && x[0] !== '').map((x) => h('span', { class: 'tag' + (x[1] ? ' ' + x[1] : ''), title: x[2] || null, text: x[0] }));
    return kids.length ? h('span', { class: 'tl-tags' }, kids) : null;
  }

  /** 내역 꼬리표 하나. source=label(이름 조각 — MCP 서버 등)은 강조, exe(이름을 못 뽑아 실행 파일 이름으로 묶음)는 기본 꼬리표 + 툴팁. */
  function kindTag(k) {
    let text = t('memory.claude.kind', { name: k.name, n: k.process_count, size: size(k.commit_bytes) });
    if (k.unreadable_count > 0) text += t('memory.claude.kind_unreadable', { n: k.unreadable_count });
    const exe = k.source !== 'label';
    const cls = k.unreadable_count > 0 ? 'tl-caution' : (exe ? '' : 'tl-other');
    return [text, cls, exe ? t('memory.claude.kind_exe_title') : null];
  }

  function sessionRow(s) {
    const flags = [];
    if (s.nested_claude_count > 0) flags.push([t('memory.claude.flag_nested', { n: s.nested_claude_count }), 'tl-other']);
    if (s.commit_bytes === null) flags.push([t('memory.claude.flag_self_unreadable'), 'tl-caution']);
    if (s.descendant_unreadable_count > 0) flags.push([t('memory.claude.flag_unreadable', { n: s.descendant_unreadable_count }), 'tl-caution']);
    if (s.unverified_child_count > 0) flags.push([t('memory.claude.flag_unverified', { n: s.unverified_child_count }), 'tl-caution']);
    // 세션 칸: 시각 한 줄("12-05 03:26") + PID 한 줄 — 좁은 카드에서 가로 스크롤 없이 들어가게(R13 T-B3). 내역(MCP 서버 등)은 아래 전체 폭 보조 행.
    const started = isNum(s.started_ms) ? F.shortDateTime(s.started_ms) : t('memory.claude.started_unknown');
    const main = h('tr', { class: 'cs-main' },
      h('th', { scope: 'row' }, h('span', { class: 'cs-when', text: started }), h('span', { class: 'muted cs-pid', text: t('memory.claude.pid', { pid: s.pid }) }), tags(flags)),
      h('td', { class: 'num', text: s.commit_bytes === null ? '—' : size(s.commit_bytes) }),
      h('td', { class: 'num', text: t('memory.claude.count', { n: s.descendant_count }) }),
      h('td', { class: 'num', text: size(s.descendant_commit_bytes) }),
      h('td', { class: 'num', text: size(s.total_commit_bytes) }));
    // 내역 칩이 하나도 없으면 보조 행 자체를 두지 않는다(빈 "내역: 하위 프로세스 없음" 줄을 세지 않는다 — R13 T-F 12)
    if (s.kinds.length === 0) return [main];
    const sub = h('tr', { class: 'cs-sub' },
      h('td', { colspan: 5 }, h('span', { class: 'muted cs-sub-label', text: t('memory.claude.col.kinds') + ' ' }), tags(s.kinds.map(kindTag))));
    return [main, sub];
  }

  function table(d) {
    const cols = [['session', ''], ['self', 'num'], ['children', 'num'], ['children_mem', 'num'], ['total', 'num']];
    return h('div', { class: 'tl-wrap' },
      h('table', { class: 'table tl-table cs-table' },
        h('thead', {}, h('tr', {}, cols.map((c) => h('th', { scope: 'col', class: c[1] || null, text: t('memory.claude.col.' + c[0]) })))),
        d.sessions.map((s) => h('tbody', { class: 'cs-session' }, sessionRow(s)))));
  }

  /** 중복 서버 경고 — 세션이 하나도 없으면 영역째 없다. 중복이 없으면 "중복 없음" 한 줄. */
  function duplicates(d) {
    if (d.sessions.length === 0) return null;
    const lines = d.duplicates.length
      ? d.duplicates.map((x) => h('p', { class: 'tl-note warn', text: t('memory.claude.dup', { label: x.label, n: x.process_count, size: size(x.total_commit_bytes), sessions: x.session_count }) }))
      : [h('p', { class: 'tl-note', text: t('memory.claude.dup_none') })];
    return h('div', { class: 'cs-dups', role: 'status' }, lines);
  }

  /** 확인하지 못한 것을 세어 밝힌다. 메모리 못 읽음 = 본체(commit_bytes null) + 자손(descendant_unreadable_count — kinds 의 unreadable_count 합과 같다). */
  function honesty(d) {
    let unreadable = 0;
    let unverified = 0;
    let exeNamed = 0;
    d.sessions.forEach((s) => {
      unreadable += s.descendant_unreadable_count + (s.commit_bytes === null ? 1 : 0);
      unverified += s.unverified_child_count;
      s.kinds.forEach((k) => { if (k.source !== 'label') exeNamed += k.process_count; });
    });
    const n = unreadable + unverified;
    return [
      n > 0
        ? h('p', { class: 'tl-note warn', text: t('memory.claude.honest', { n: n, unreadable: unreadable, unverified: unverified }) })
        : h('p', { class: 'tl-note', text: t('memory.claude.honest_none') }),
      exeNamed > 0 ? h('p', { class: 'tl-note', text: t('memory.claude.exe_named', { n: exeNamed }) }) : null,
    ];
  }

  function summary(d) {
    const total = d.sessions.reduce((a, s) => a + Math.max(s.total_commit_bytes, 0), 0);
    return t('memory.claude.summary', { sessions: d.sessions.length, procs: d.claude_process_count, total: size(total) });
  }

  function render() {
    if (!S.root) return;
    if (S.safe) {
      PC.dom.fill(S.root,
        h('article', { class: 'card', id: 'card-agent-sessions', 'aria-labelledby': 'h-agent-sessions' },
          h('h2', { id: 'h-agent-sessions', text: t('memory.claude.title') }),
          h('p', { class: 'muted', text: t('memory.claude.safe_mode') })));
      return;
    }
    const d = S.data;
    PC.dom.fill(S.root,
      h('article', { class: 'card', id: 'card-agent-sessions', 'aria-labelledby': 'h-agent-sessions' },
        h('h2', { id: 'h-agent-sessions', text: t('memory.claude.title') }),
        h('p', { class: 'tl-note', text: t('memory.claude.hint') }),
        h('div', { class: 'tl-bar' },
          d ? h('span', { class: 'tl-count', text: summary(d) }) : null,
          d ? h('span', { class: 'muted', text: t('memory.claude.read_at', { time: F.clockTime(d.ts_ms) }) }) : null,
          d && d.masked ? tags([[t('memory.claude.masked'), 'tl-caution']]) : null,
          S.busy ? h('span', { class: 'tl-count', text: t('memory.claude.loading') }) : null,
          h('button', { type: 'button', id: 'cs-reload', text: t('memory.claude.reload'), disabled: S.busy, on: { click: () => refresh(true) } })),
        h('p', { class: 'tl-msg' + (S.error ? ' failed' : ''), role: 'status', text: S.error ? t('memory.claude.read_failed', { why: errText(S.error) }) : '' }),
        d ? duplicates(d) : null,
        d && d.sessions.length === 0 ? h('p', { class: 'muted', text: t('memory.claude.none') }) : null,
        d && d.sessions.length > 0 ? table(d) : null,
        d && d.sessions.length > 0 ? honesty(d) : null));
  }

  async function load() {
    S.busy = true;
    render();
    try {
      S.data = check(await PC.bridge.call(CMD, undefined, READ_MS));
      S.error = null;
    } catch (e) {
      // 앞서 읽은 값은 그 "읽은 시각" 과 함께 남긴다 — 실패를 지우지 않고 위에 밝힌다
      S.error = e || {};
    }
    S.readAt = Date.now();
    S.busy = false;
    render();
  }

  /** force = [새로 고침]. 아니면 아직 안 읽었거나 EVERY_MS 가 지났을 때만 읽는다(실패 뒤에도 같은 간격 — 5초마다 두드리지 않는다). */
  function refresh(force) {
    if (!S.root || S.busy) return Promise.resolve();
    // 안전 모드(홈이 받은 진단 응답의 runtime.safe_mode_this_run)면 측정하지 않는다 — 명령 0, 안내 한 줄만, 단추 없음
    const safe = !!(PC.home && PC.home.safe && PC.home.safe());
    if (safe !== S.safe) { S.safe = safe; render(); }
    if (safe) return Promise.resolve();
    if (!force && S.readAt > 0 && Date.now() - S.readAt < EVERY_MS) return Promise.resolve();
    return load();
  }

  function start() {
    S.root = document.getElementById('sess-root');
    render();
    PC.wsText.onChange(render);
    PC.wsText.ensure().then(render, () => {});
  }

  global.PC.claudeSessions = { start: start, refresh: refresh, EVERY_MS: EVERY_MS };
})(window);
