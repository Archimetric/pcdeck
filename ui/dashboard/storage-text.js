'use strict';
/* 저장공간 탭 글자의 **읽는 곳** (R13 T-B3). 글자 자체는 문구 표(코어 `crates/pcdeck-core/src/i18n/table/dash_storage_view.rs`·`dash_quarantine.rs` — 원본이 두 언어로)에 있고,
   이 파일은 예전 사전 모양(`T.SAME_DRIVE`·`T.RESULT_LABEL[코드]`·`T.CATEGORIES`)을 그대로 두어 화면 코드가 바뀌지 않게 하는 얇은 별칭이다 —
   읽을 때마다 지금 언어로 찾는다(getter). 화면 코드에는 한국어·영어 글자가 없다.
   - 본체 응답에 글자 칸이 있으면 화면은 그것을 쓴다(`PC.t.pick`). 여기 있는 문구는 03(F-03.x · IF-05)에만 있어 응답에 실리지 않는 원문이거나, 응답이 비었을 때의 대체 문구다.
   - 코드값(분류 · 처분 · 결과 · 원장 상태 · 메모)의 이름도 표에 있다(`dash.storage.cat.*`·`action.*`·`result.*`·`detail.*`·`dash.quarantine.state.*`·`note.*`). */
(function (global) {
  const PC = global.PC;
  const t = (key, params) => PC.t(key, params);
  const lazy = PC.t.lazy;
  const T = {};

  // ---- 03 원문 · 화면 설명 문구 — 이름 → 표 키 ----
  const STR = {
    SAME_DRIVE: 'dash.storage.m.same_drive',
    REMOVABLE: 'dash.storage.m.removable',
    GIT_UNKNOWN: 'dash.storage.m.git_unknown',
    SYSTEM_INFO: 'dash.storage.m.system_info',
    DETACHED: 'dash.quarantine.detached',
    CLOUD_CHANGING: 'dash.storage.m.cloud_changing',
    NO_EFFECT: 'dash.storage.m.no_effect',
    PURGE_CONFIRM: 'dash.quarantine.purge_phrase',
    PURGE_WARN: 'dash.quarantine.purge_warn',
    LARGE_SCAN_NOTE: 'dash.storage.m.large_scan_note',
    LINK_INSIDE: 'dash.storage.m.link_inside',
    EXPERIMENTAL_ITEM: 'dash.storage.m.experimental_item',
    SCAN_CANCELLED: 'dash.storage.m.scan_cancelled',
    SCAN_FAILED: 'dash.storage.m.scan_failed',
    ROOT_UNKNOWN: 'dash.storage.m.root_unknown',
    NO_ITEMS: 'dash.storage.m.no_items',
    NONE_SELECTABLE: 'dash.storage.m.none_selectable',
    AFTER_CLEAN_TAIL: 'dash.storage.m.after_clean_tail',
    FIND_LARGE_TAIL: 'dash.storage.m.find_large_tail',
    TRUNCATED: 'dash.storage.m.truncated',
    NEEDS_ROOT: 'dash.storage.m.needs_root',
    CLOUD_NONE: 'dash.storage.cloud_none',
    CLOUD_UNKNOWN: 'dash.storage.cloud_unknown',
  };
  Object.keys(STR).forEach((name) => {
    Object.defineProperty(T, name, { enumerable: true, get: () => t(STR[name]) });
  });

  /** 클라우드 앱이 꺼져 있을 때의 한 줄(앱 이름이 앞에 온다). */
  T.cloudOff = (name) => t('dash.storage.m.cloud_off', { name: name });

  /** 분류 7종 (F-03.2, §3.4.1 D) — 표 순서 그대로. label·desc 는 getter. */
  const CAT_KEYS = ['regenerable', 'cloud_local_copy', 'work_folder', 'reacquirable', 'large_file', 'system_info', 'unknown'];
  T.CATEGORIES = CAT_KEYS.map((key) => {
    const c = { key: key };
    Object.defineProperty(c, 'label', { enumerable: true, get: () => t('dash.storage.cat.' + key + '.label') });
    Object.defineProperty(c, 'desc', {
      enumerable: true,
      get: () => (key === 'system_info' ? t('dash.storage.cat.system_info.desc', { note: t('dash.storage.m.system_info') }) : t('dash.storage.cat.' + key + '.desc')),
    });
    return c;
  });
  T.CATEGORY_LABEL = {};
  T.CATEGORIES.forEach((c) => {
    Object.defineProperty(T.CATEGORY_LABEL, c.key, { enumerable: true, get: () => c.label });
  });

  /** 처분 (cleanup_items.proposed_action · 미리보기 disposition). */
  T.ACTION_LABEL = lazy('dash.storage.action.', ['delete_regenerable', 'quarantine', 'online_only', 'info_only']);
  T.REVERSIBLE_LABEL = lazy('dash.storage.reversible.', ['delete_regenerable', 'quarantine', 'online_only']);

  /** 실행 결과 (cleanup_items.result) 와 사유 코드 (error_detail). */
  T.RESULT_LABEL = lazy('dash.storage.result.', ['ok', 'skipped', 'changed_since_preview', 'refused_path', 'locked', 'failed']);
  T.DETAIL_LABEL = lazy('dash.storage.detail.', ['reparse_inside', 'cloud_placeholder', 'git_inside', 'partial_locked', 'access_denied', 'interrupted', 'volume_detached']);

  /** 격리 원장 상태 (quarantine_ledger.state) 와 메모 (note). */
  T.LEDGER_STATE = lazy('dash.quarantine.state.', ['moving', 'verified', 'source_removed', 'restored', 'purged', 'failed']);
  T.LEDGER_NOTE = lazy('dash.quarantine.note.', [
    'interrupted_before_move', 'move_failed', 'partial_copy', 'copy_failed', 'hash_mismatch', 'source_remove_partial', 'source_changed',
    'moved_object_changed', 'restore_partial', 'vault_copy_left', 'purge_partial', 'partial_copy_purged', 'unresolved',
  ]);
  /** 원장 불일치로 보이는 메모 (core ledger::note::MISMATCH_NOTES 와 같은 9개). 코드 이름이라 글자가 아니다. */
  T.MISMATCH_NOTES = [
    'partial_copy', 'copy_failed', 'hash_mismatch', 'source_changed', 'moved_object_changed', 'restore_partial', 'vault_copy_left',
    'purge_partial', 'unresolved',
  ];
  /** 불완전한 사본 — [이 사본 정리] 길이 있는 메모. */
  T.PARTIAL_COPY_NOTES = ['partial_copy', 'copy_failed'];

  /** 원장 점검 결과(quarantine.check) 의 건수 이름. */
  T.CHECK_LABEL = lazy('dash.quarantine.check.', ['missing_file', 'missing_ledger', 'hash_mismatch']);

  /** 클라우드 신뢰 표시 (F-03.15). */
  T.TRUST_LABEL = lazy('dash.storage.trust.', ['verified', 'experimental', 'unsupported']);
  T.CLOUD_RESULT = lazy('dash.storage.cloud_result.', ['verified', 'partial', 'failed']);
  Object.defineProperty(T.CLOUD_RESULT, 'no_effect', { enumerable: true, get: () => t('dash.storage.m.no_effect') });

  /** 보관함 후보 드라이브 종류 — 이동식으로 취급하는 것 (core VolumeKind). */
  T.REMOVABLE_KINDS = ['removable', 'usb_fixed', 'fixed_bus_unknown'];
  T.KIND_LABEL = lazy('dash.storage.kind.', ['fixed', 'removable', 'usb_fixed', 'fixed_bus_unknown']);

  /** 작업 이름: JOB_LABEL = 문장 속 이름("… 중입니다"), JOB_ING = 진행 줄("스캔 중…"). */
  const JOBS = ['scan', 'execute', 'restore', 'purge', 'cloud_apply', 'check'];
  T.JOB_LABEL = lazy('dash.storage.job.', JOBS);
  T.JOB_ING = lazy('dash.storage.job_ing.', JOBS);

  global.PC = global.PC || {};
  global.PC.storText = T;
})(window);
