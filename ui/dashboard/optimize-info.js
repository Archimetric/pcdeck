'use strict';
/* 일괄 최적화 탭의 읽기 전용 두 조각: 작업 연결 보호 목록 보기(F-18.2)와 실행 기록(F-18.7).
   문구는 본체 응답의 *_ko 를 그대로 쓴다(보호 안내·행동 보호 줄·관계 설명). GB = 2^30 소수 한 자리(format.js).
   이 파일에는 실행·되돌리기 단추가 없다 — 일괄 최적화 실행과 ② 되돌리기는 막대 패널에서만 한다. */
(function (global) {
  const PC = global.PC;
  const F = PC.format;
  const I = PC.modesInfo;
  const h = PC.dom.h;
  const t = (key, params) => PC.t('dash.optimize.' + key, params);
  const pick = (o, name) => PC.t.pick(o, name);
  const $ = (id) => document.getElementById(id);

  let lastProtected = null;

  /** 5분 뒤 값을 기다리는 여유: 설정한 시간 + 1분 (그 뒤에도 값이 없으면 그 전에 종료된 것). */
  const RECHECK_MARGIN_SEC = 60;

  /** 단계 이름 = 문구 표 dash.optimize.step_trim · step_close (① 은 닫지 않고 메모리만 내보내는 단계, ② 는 고른 앱을 닫는 단계). */
  const stepText = (step) => (step === 'trim' || step === 'close' ? t('step_' + step) : step);

  // ---------- 보호 목록 ----------

  function group(title, ...kids) {
    return h('section', { class: 'prot-group' }, h('h3', { class: 'sub', text: title }), kids);
  }

  /** protected_list 응답을 그린다. 사용자가 더한 항목의 편집은 modes-protect.js 의 같은 흐름이 맡는다(index.html 의 opt-prot-*). */
  function renderProtected(data) {
    $('opt-prot-notice').textContent = pick(data, 'notice');
    lastProtected = data;
    PC.dom.fill($('opt-prot-body'),
      data.user_list_error
        ? h('p', { class: 'note warn', role: 'alert', text: PC.t('dash.protect.user_list_unreadable') })
        : null,
      group(t('prot_builtin'),
        h('ul', { class: 'plain-list', id: 'opt-prot-builtin' }, data.builtin.map((b) =>
          h('li', { data: { category: pick(b, 'category') } }, h('strong', { text: pick(b, 'category') }), ' — ', b.names.join(', '))))),
      group(t('prot_behavior'), h('ul', { class: 'plain-list', id: 'opt-prot-behavior' }, PC.t.pickList(data, 'behavior').map((line) => h('li', { text: line })))),
      group(t('prot_relation'), h('p', { id: 'opt-prot-relation', text: pick(data, 'relation') })),
      group(t('prot_system'), h('p', { id: 'opt-prot-system', class: 'hint', text: data.system.join(', ') })));
  }

  // ---------- 실행 기록 ----------

  function gbPair(before, after) {
    if (typeof before !== 'number' || typeof after !== 'number') return '—';
    return F.fmtGb(before) + ' → ' + F.fmtGb(after) + ' GB';
  }

  /** 사용 중 메모리 = 전체 − 가용 (본체 미리보기의 in_use_bytes 와 같은 계산). 전체를 모르면 null. */
  function inUse(total, avail) {
    return typeof total === 'number' && typeof avail === 'number' ? total - avail : null;
  }

  /** ① 의 5분 뒤 칸: 값이 있으면 사용 중 메모리와 다시 늘어난 양, 없으면 기다리는 중이거나 그 전에 종료된 것. */
  function recheckCell(r, ctx) {
    if (r.step !== 'trim') return '—';
    const total = ctx.total;
    if (typeof r.avail_phys_recheck_bytes === 'number') {
      const now = inUse(total, r.avail_phys_recheck_bytes);
      const after = inUse(total, r.avail_phys_after_bytes);
      if (now === null) return t('recheck_no_total');
      const grown = after === null ? null : Math.max(now - after, 0);
      return t('recheck_inuse', { gb: F.fmtGb(now) }) + (grown === null ? '' : ' · ' + t('recheck_grown', { gb: F.fmtGb(grown) }));
    }
    const base = typeof r.applied_at_ms === 'number' ? r.applied_at_ms : r.started_at_ms;
    const waiting = ctx.nowMs - base < (ctx.recheckSec + RECHECK_MARGIN_SEC) * 1000;
    return t(waiting ? 'recheck_waiting' : 'recheck_missing');
  }

  function runRow(r, ctx) {
    const summary = r.revert ? t('revert_line', { s: pick(r.revert, 'text') }) : pick(r.apply, 'text');
    return h('tr', { data: { run: r.run_id, step: r.step, state: r.state } },
      h('td', { text: F.dateTime(r.started_at_ms) }),
      h('th', { scope: 'row', text: stepText(r.step) }),
      h('td', { text: I.stateText(r.state) }),
      h('td', { class: 'num', text: gbPair(r.commit_before_bytes, r.commit_after_bytes) }),
      h('td', { class: 'num', text: gbPair(inUse(ctx.total, r.avail_phys_before_bytes), inUse(ctx.total, r.avail_phys_after_bytes)) }),
      h('td', { text: recheckCell(r, ctx) }),
      h('td', { text: summary }));
  }

  /** optimize.runs 응답의 runs 를 그린다. ctx = { total(전체 물리 메모리 바이트 또는 null), recheckSec, nowMs }. */
  function renderRuns(runs, ctx) {
    const body = $('opt-runs-body');
    PC.dom.fill(body);
    if (runs.length === 0) {
      body.appendChild(h('tr', {}, h('td', { colspan: 7, class: 'muted', text: t('runs_empty') })));
      return;
    }
    runs.forEach((r) => body.appendChild(runRow(r, ctx)));
  }

  // 언어가 바뀌면 받아 둔 값으로 다시 그린다(실행 기록 표는 optimize.js 가 새 언어로 다시 읽어 그린다)
  PC.t.onChange(() => { if (lastProtected && $('opt-prot-body')) renderProtected(lastProtected); });

  global.PC.optInfo = { renderProtected: renderProtected, renderRuns: renderRuns };
})(window);
