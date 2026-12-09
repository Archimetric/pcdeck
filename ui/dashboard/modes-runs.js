'use strict';
/* 작업 모드 — 화면 조각: 복구 안내(F-02.13), 미리보기 + [적용](F-02.3·F-02.4), 최근 실행 기록 + [되돌리기]·[완료로 표시]·
   [다시 실행](F-02.10·F-02.11·F-02.12·F-02.17). 단추는 modes.js 가 넘긴 act(명령, 인자, …) 하나로만 본체에 닿는다 —
   본체는 이 동작들을 막대 패널과 같은 작업 줄에서 하나씩 실행한다(R2-T3c).
   글자는 문구 표(dash.modes.*)의 키다. 본체가 응답에 실어 보낸 문구(결과 줄 text·이유 reason·복원 안내 restore_note)는 PC.t.pick 으로 읽는다
   (언어 중립 이름 → 옛 *_ko, SPEC-R13 D-2 — 본체 응답의 언어 정리는 T-B4). */
(function (global) {
  const PC = global.PC;
  const F = PC.format;
  const I = PC.modesInfo;
  const h = PC.dom.h;
  const t = (key, params) => PC.t('dash.modes.' + key, params);
  const pick = (o, name) => PC.t.pick(o, name);

  const GB = (bytes) => F.fmtGb(bytes) + ' GB';

  function pair(before, after) {
    if (typeof before !== 'number' || typeof after !== 'number') return '—';
    return F.fmtGb(before) + ' → ' + F.fmtGb(after) + ' GB';
  }

  function button(text, cls, onClick, disabled) {
    return h('button', { type: 'button', class: cls, text: text, disabled: !!disabled, on: { click: onClick } });
  }

  /** 복구 안내: 시작할 때 진행 중이던 모드가 있으면 (엔진이 알려 준다). [되돌리기]·[그대로 두기](can_keep 일 때만).
      act(명령, 인자, 동작 이름[, 보일 이름]) — 동작 이름 = revert | keep | mark_done | relaunch (modes.js 가 진행·실패 글자를 그 이름으로 찾는다). */
  function renderRecovery(box, items, act, busy) {
    box.hidden = items.length === 0;
    if (items.length === 0) return;
    PC.dom.fill(
      box,
      h('strong', { text: t('recovery_title') }),
      items.map((r) =>
        h('div', { class: 'recovery-item', data: { run: r.run_id } },
          h('p', {
            text: t('recovery_item', {
              name: r.preset_name, time: F.dateTime(r.started_at_ms), done: r.done_count, interrupted: r.interrupted_count, uncertain: r.uncertain_count,
            }),
          }),
          h('p', { class: 'row' },
            button(t(r.can_keep ? 'btn_revert' : 'btn_revert_resume'), 'recovery-revert',
              () => act('modes.revert', { run_id: r.run_id }, 'revert'), busy),
            r.can_keep
              ? button(t('btn_keep'), 'recovery-keep', () => act('modes.keep', { run_id: r.run_id }, 'keep'), busy)
              : null))
      ),
      h('p', { class: 'hint', text: t('recovery_hint') })
    );
  }

  function actionLine(a) {
    const name = I.targetLabel(a.action_type, a.target);
    const status = I.statusText(a.status);
    // 이유 문구: 본체의 `reason` 은 코드라 문구는 `reason_text`(지금 언어) → 옛 `reason_ko`(R13 T-B4a)
    const reason = typeof a.reason_text === 'string' ? a.reason_text : (typeof a.reason_ko === 'string' ? a.reason_ko : '');
    const why = reason ? ' — ' + reason : '';
    return I.actionText(a.action_type) + ' · ' + name + ' · ' + status + why;
  }

  function summaryBlock(title, s) {
    return [
      h('p', { class: 'run-sum', text: title + ': ' + pick(s, 'text') }),
      h('ul', { class: 'run-items' }, s.items.map((a) => h('li', { text: actionLine(a) }))),
      s.needs_attention.length > 0
        ? h('p', { class: 'note warn', text: t('needs_attention', { names: s.needs_attention.map(I.show).join(', ') }) })
        : null,
      pick(s, 'restore_note') ? h('p', { class: 'hint', text: pick(s, 'restore_note') }) : null,
    ];
  }

  /** 기록 한 줄의 단추: 적용됨 → [되돌리기], 되돌리기 실패 → [다시 되돌리기]·[완료로 표시], 물어본 항목 → [다시 실행]. */
  function runActions(r, act, busy) {
    const out = [];
    if (r.state === 'active') {
      out.push(button(t('btn_revert'), 'run-revert', () => act('modes.revert', { run_id: r.run_id }, 'revert'), busy));
    }
    if (r.state === 'revert_failed') {
      out.push(button(t('btn_revert_again'), 'run-revert', () => act('modes.revert', { run_id: r.run_id }, 'revert'), busy));
      out.push(button(t('btn_mark_done'), 'run-mark-done', () => act('modes.mark_done', { run_id: r.run_id }, 'mark_done'), busy));
    }
    const asked = r.revert ? r.revert.ask_user : [];
    asked.forEach((id) => {
      const it = r.revert.items.find((a) => a.action_id === id);
      const name = it ? I.show(it.target) : t('app_fallback');
      out.push(button(t('btn_relaunch', { name: name }), 'run-relaunch', () => act('modes.relaunch', { action_id: id }, 'relaunch', name), busy));
    });
    return out;
  }

  function runRow(r, act, busy) {
    const detail = h('tr', { hidden: true, class: 'run-detail' }, h('td', { colspan: 7 },
      summaryBlock(t('sum_apply'), r.apply),
      r.revert ? summaryBlock(t('sum_revert'), r.revert) : null,
      r.revert && r.revert.ask_user.length > 0
        ? h('p', { class: 'hint', text: t('ask_hint') })
        : null,
      h('p', {
        class: 'hint',
        text: t('commit_avail', { commit: pair(r.commit_before_bytes, r.commit_after_bytes), avail: pair(r.avail_phys_before_bytes, r.avail_phys_after_bytes) }),
      })
    ));
    const toggle = h('button', { type: 'button', class: 'linklike', 'aria-expanded': 'false', text: t('more') });
    toggle.addEventListener('click', () => {
      detail.hidden = !detail.hidden;
      toggle.setAttribute('aria-expanded', String(!detail.hidden));
      toggle.textContent = detail.hidden ? t('more') : t('less');
    });
    const main = h('tr', { data: { run: r.run_id, state: r.state } },
      h('td', { text: F.dateTime(r.started_at_ms) }),
      h('th', { scope: 'row', text: r.preset_name }),
      h('td', { text: I.stateText(r.state) + ' · ' + I.sourceText(r.trigger_source) }),
      h('td', { text: r.revert ? PC.t('native.modes.revert_line', { s: pick(r.revert, 'text') }) : pick(r.apply, 'text') }),
      h('td', { class: 'num', text: pair(r.commit_before_bytes, r.commit_after_bytes) }),
      h('td', { class: 'run-actions' }, runActions(r, act, busy)),
      h('td', {}, toggle)
    );
    return [main, detail];
  }

  /** 최근 실행 기록 표. */
  function renderRuns(body, runs, act, busy) {
    PC.dom.fill(body);
    if (runs.length === 0) {
      body.appendChild(h('tr', {}, h('td', { colspan: 7, class: 'muted', text: t('runs_empty') })));
      return;
    }
    runs.forEach((r) => runRow(r, act, busy).forEach((tr) => body.appendChild(tr)));
  }

  function planCount(p) {
    return t('plan_counts', {
      close: p.close_count, throttle: p.throttle_count, awake: t(p.keep_awake ? 'awake_on' : 'awake_off'),
      cloud: p.cloud.length > 0 ? p.cloud.map(I.show).join(', ') : t('cloud_same'),
    });
  }

  /** 미리보기: 아무것도 실행하지 않은 계획 (닫을 N·효율 M·전원·동기화·예상 확보 커밋) + [적용](할 일이 있을 때만). */
  function renderPreview(box, data, onApply) {
    const p = data.plan;
    // 경고는 계획에서 지금 언어로 만든다 — 모드에 닫기 항목이 있으면(아직 안 떠 있어도) 한 줄 둔다(F-02.18), 동기화 앱을 끄면 실험적 기능 경고(F-02.9)
    const warnings = [];
    if (p.actions.some((a) => a.action_type === 'close_app')) warnings.push(I.warnUnsaved());
    if (p.cloud.length > 0) warnings.push(t('warn_cloud'));
    const rows = p.actions.map((a) => {
      const protectedHint = a.protect_label ? ' ' + t('protected_tag') : '';
      // 이유 문구(코드 `reason` 이 아니라 `reason_text` → 옛 `reason_ko`)
      const reason = typeof a.reason_text === 'string' ? a.reason_text : (typeof a.reason_ko === 'string' ? a.reason_ko : '');
      const why = reason ? ' — ' + reason + protectedHint : '';
      const mem = typeof a.commit_bytes === 'number' && a.commit_bytes > 0 ? ' · ' + t('commit_part', { gb: GB(a.commit_bytes) }) : '';
      const name = a.action_type === 'set_power_plan' || a.action_type === 'keep_awake'
        ? I.targetLabel(a.action_type, a.target)
        : I.show(a.target);
      return h('li', { text: I.actionText(a.action_type) + ' · ' + name + mem + ' · ' + I.statusText(a.status) + why });
    });
    const hasWork = p.actions.some((a) => a.status === 'pending');
    PC.dom.fill(
      box,
      h('p', { class: 'hint', text: t('preview_hint') }),
      h('p', { class: 'big-sm', text: planCount(p) }),
      h('p', { text: I.powerText(p.power.state) }),
      h('p', { text: t('freed', { gb: GB(p.expected_freed_commit_bytes) }) +
        (typeof data.commit_now_bytes === 'number' ? ' ' + t('freed_now', { gb: GB(data.commit_now_bytes) }) : '') }),
      warnings.map((w) => h('p', { class: 'note warn warn-line', text: w })),
      h('ul', { class: 'run-items' }, rows),
      hasWork
        ? h('p', { class: 'row' },
          h('button', { type: 'button', id: 'btn-preview-apply', class: 'primary', text: t('btn_apply'), on: { click: onApply } }),
          h('span', { id: 'preview-apply-status', class: 'status', 'aria-live': 'polite' }))
        : h('p', { class: 'muted', text: t('nothing_to_run') })
    );
  }

  /** 적용 결과 (F-02.17 + 직접 확인 F-02.6 + 전후 커밋 F-02.10). */
  function applyResult(o) {
    if (o.existing) return [h('p', { class: 'run-sum', text: t('apply_existing') })];
    return [
      summaryBlock(t('applied_title'), o.summary),
      h('p', { class: 'hint', text: t('commit_only', { pair: pair(o.commit_before_bytes, o.commit_after_bytes) }) }),
    ];
  }

  /** 되돌리기·완료로 표시 결과 (F-02.17 — 다시 실행했으면 restore_note, 물어본 항목·복원 못 한 항목 안내). */
  function revertText(o) {
    if (o.in_progress) return t('revert_in_progress');
    if (o.already) return t('revert_already');
    let text = t('reverted_text', { text: pick(o.summary, 'text') });
    if (o.leftover.length > 0) text += ' — ' + t('revert_leftover', { n: o.leftover.length });
    if (o.summary.ask_user.length > 0) text += ' — ' + t('revert_ask');
    if (pick(o.summary, 'restore_note')) text += '. ' + pick(o.summary, 'restore_note');
    return text;
  }

  global.PC.modesRuns = { renderRecovery, renderRuns, renderPreview, applyResult, revertText };
})(window);
