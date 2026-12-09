'use strict';
/* "Claude Code 연결" 카드의 글 — 상태 이름 · 안내 · 결과 문구 (순수 함수, DOM 없음 — node 자기 시험이 그대로 부른다).
   글자는 문구 표(코어 `crates/pcdeck-core/src/i18n/table/dash_hooks.rs` — 키 `dash.hooks.*`, R13 T-B3)에 두 언어로 있고, 이 파일은 읽을 때마다 지금 언어로 찾아 이어 붙인다.
   여기에는 경로 · 설정 파일 내용이 없다. 본체(claude.hook_status 등)가 준 이벤트 이름 · 개수 · 불리언 · 본체 문구(problem 등)만 이어 붙인다.
   근거: MASTERPLAN-R4 D-8(연결 화면) · DOC-ORACLE A-12(disableAllHooks · allowManagedHooksOnly) · 03 F-04.1~F-04.3 · F-04.5(축소안) · F-04.9. */
(function (global) {
  const PC = global.PC;
  const t = (name, params) => PC.t('dash.hooks.' + name, params);
  const T = {};
  const STR = {
    TITLE: 'title', INTRO: 'intro', SCOPE: 'scope', LEGACY_LABEL: 'legacy_label', LEGACY_HINT: 'legacy_hint', PREVIEW_BTN: 'preview_btn',
    REMOVE_PREVIEW_BTN: 'remove_preview_btn', CONNECT: 'connect', DISCONNECT: 'disconnect', LEGEND: 'legend', TOKEN_NOTE: 'token_note', STALE: 'stale',
    READ_FAILED: 'read_failed', CONFIRM_INSTALL_TITLE: 'confirm_install_title', CONFIRM_REMOVE_TITLE: 'confirm_remove_title', NO_APPROVAL: 'no_approval',
  };
  Object.keys(STR).forEach((name) => {
    Object.defineProperty(T, name, { enumerable: true, get: () => t(STR[name]) });
  });
  Object.defineProperty(T, 'CANCEL', { enumerable: true, get: () => PC.t('dash.common.cancel') });
  Object.defineProperty(T, 'CLOSE', { enumerable: true, get: () => PC.t('dash.common.close') });

  const list = (a) => (Array.isArray(a) ? a : []);
  const num = (n) => (typeof n === 'number' && isFinite(n) ? n : 0);

  /** 카드 맨 위의 한 줄 상태. { kind: 'applied' | 'pending' | 'failed' | '', text } */
  function headline(st) {
    const have = list(st.events_installed).length;
    const total = have + list(st.events_missing).length;
    if (st.state === 'unreadable') return { kind: 'failed', text: t('head_unreadable') };
    if (st.state === 'installed') return { kind: 'applied', text: t('head_installed', { have: have, total: total }) };
    if (st.state === 'partial') {
      return { kind: 'pending', text: t('head_partial', { have: have, total: total, missing: list(st.events_missing).join(', ') }) };
    }
    return { kind: '', text: st.settings_found === false ? t('head_none_nofile') : t('head_none') };
  }

  /** 상태에 딸린 안내들. [{ id, kind: 'warn' | 'info', text }] — 켜진 것만. */
  function notices(st) {
    const out = [];
    const dis = st.disable_all_hooks || {};
    const only = st.allow_managed_hooks_only || {};
    const problem = PC.t.pick(st, 'problem');
    if (st.state === 'unreadable' && problem) {
      out.push({ id: 'problem', kind: 'warn', text: t('n_problem', { why: problem }) });
    }
    if (dis.effective) {
      out.push({ id: 'disable', kind: 'warn', text: dis.managed === true ? t('n_disable_managed') : t('n_disable_file') });
    }
    if (only.managed === true) {
      out.push({ id: 'managed-only', kind: 'warn', text: t('n_managed_only') });
    } else if (only.user === true) {
      out.push({ id: 'managed-only', kind: 'info', text: t('n_managed_only_user') });
    }
    if (st.managed_read === 'unreadable') {
      out.push({ id: 'managed-unreadable', kind: 'warn', text: t('n_managed_unreadable') });
    }
    if (num(st.legacy_count) > 0) {
      out.push({ id: 'legacy', kind: 'info', text: t('n_legacy', { n: num(st.legacy_count), label: T.LEGACY_LABEL }) });
    }
    if (num(st.duplicated_events) > 0) {
      out.push({ id: 'duplicated', kind: 'info', text: t('n_duplicated', { n: num(st.duplicated_events) }) });
    }
    const planned = list(st.planned_events);
    if (planned.length > 0 && planned.indexOf('PreToolUse') < 0) {
      out.push({ id: 'reduced', kind: 'info', text: t('n_reduced') });
    }
    if (st.hook_exe_found === false) {
      out.push({ id: 'exe', kind: 'warn', text: t('n_exe') });
    }
    if (st.temp_left) {
      out.push({ id: 'temp', kind: 'info', text: t('n_temp') });
    }
    return out;
  }

  /** "방금" / "N분 전" / "N시간 전" / "N일 전" — 막대 카드(claude_ui/model.rs ago)와 같은 구간. 기준 시각은 본체가 준 now_ms. */
  function ago(nowMs, atMs) {
    const d = Math.floor(Math.max(0, num(nowMs) - num(atMs)) / 1000);
    if (d < 60) return t('ago_now');
    if (d < 3600) return t('ago_min', { n: Math.floor(d / 60) });
    if (d < 86400) return t('ago_hour', { n: Math.floor(d / 3600) });
    return t('ago_day', { n: Math.floor(d / 86400) });
  }

  /** 연결 카드의 신호 한 줄 (claude.hook_status.signal — 코어 claude::signals 판정, MASTERPLAN-R4 D-5 "설치 후 확인" · D-8).
      { kind: 'applied' | 'warn' | 'info', text } 또는 null(연결 안 됨 · 판정 없음). */
  function signalLine(st) {
    const s = st && st.signal;
    if (!s || typeof s !== 'object') return null;
    const v = s.verdict;
    if (v === 'receiving') return { kind: 'applied', text: t('sig_receiving', { ago: ago(s.now_ms, s.last_hook_ms) }) };
    if (v === 'silent') return { kind: 'warn', text: t('sig_silent', { min: num(s.silent_after_min) }) };
    if (v === 'no_signal_yet') return { kind: 'info', text: t('sig_none_yet') };
    if (v === 'not_receiving') return { kind: 'info', text: t('sig_not_receiving') };
    return null;
  }

  /** 미리보기 요약 줄들 (본체 응답의 개수·이름·갈래). */
  function previewLines(pv) {
    const out = [];
    const added = list(pv.added);
    const already = list(pv.already);
    if (pv.action === 'install') {
      if (pv.original_absent) out.push(t('pv_new_file'));
      if (added.length > 0) out.push(t('pv_added', { n: added.length, names: added.join(', ') }));
      if (already.length > 0) out.push(t('pv_already', { n: already.length, names: already.join(', ') }));
      if (num(pv.legacy_removed) > 0) out.push(t('pv_legacy_removed', { n: num(pv.legacy_removed) }));
      else if (num(pv.legacy_found) > 0) out.push(t('pv_legacy_kept', { n: num(pv.legacy_found) }));
      if (!pv.changes) out.push(t('pv_no_change'));
    } else {
      if (num(pv.removed_handlers) > 0) out.push(t('pv_removed', { n: num(pv.removed_handlers) }));
      if (num(pv.legacy_removed) > 0) out.push(t('pv_legacy_removed_too', { n: num(pv.legacy_removed) }));
      else if (num(pv.legacy_found) > 0) out.push(t('pv_legacy_kept', { n: num(pv.legacy_found) }));
      if (pv.branch === 'byte_identical') out.push(t('pv_byte_identical'));
      else if (pv.branch === 'content_equivalent') out.push(t('pv_content_equivalent'));
      if (!pv.changes) out.push(t('pv_nothing_to_remove'));
    }
    return out;
  }

  /** 연결·해제 결과 한 줄. { kind, text } */
  function resultText(res) {
    const r = res && res.result;
    const dis = res && res.disable_all_hooks_effective ? t('res_disable_tail') : '';
    if (res.action === 'install') {
      if (r === 'installed') return { kind: 'applied', text: t('res_installed', { n: list(res.added).length }) + dis };
      return { kind: '', text: t('res_already') + dis };
    }
    if (r === 'byte_identical') return { kind: 'applied', text: t('res_byte_identical') };
    if (r === 'content_equivalent') return { kind: 'applied', text: t('res_content_equivalent') };
    return { kind: '', text: t('res_nothing') };
  }

  /** 오류 응답 → 보일 글자(PC.t.errorMessage — 본체가 지금 언어로 푼 message → 코드의 문구 키). */
  function errorText(e) {
    return PC.t.errorMessage(e);
  }

  global.PC = global.PC || {};
  global.PC.claudeText = { T: T, headline: headline, notices: notices, signalLine: signalLine, ago: ago, previewLines: previewLines, resultText: resultText, errorText: errorText };
})(window);
