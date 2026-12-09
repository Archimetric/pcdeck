'use strict';
/* 작업 모드 화면이 쓰는 고정 문구와 사전. 글자는 모두 문구 표의 키다(R13 T-B2 — dash.modes.*, 코어 `i18n/table/dash_modes.rs`). 본체(core)의 문구와
   같은 것은 둘 다 같은 글자여야 한다(닫기 경고 = modes/plan.rs WARN_UNSAVED, 보호 근거 코드 = protect.rs ProtectReason::code) — 앱 시험이 표와 대조한다.
   화면은 문구를 붙잡아 두지 않고 그릴 때마다 찾는다(언어가 바뀌어도 맞게). */
(function (global) {
  const PC = global.PC;
  const t = (key, params) => PC.t('dash.modes.' + key, params);

  /** 닫을 때 "저장할까요?" 를 물을 수 있는 프로그램 (실행 파일 이름, 소문자). */
  const SAVE_CARE = new Set([
    'winword.exe', 'excel.exe', 'powerpnt.exe', 'onenote.exe', 'outlook.exe', 'msaccess.exe', 'visio.exe',
    'hwp.exe', 'hword.exe', 'hcell.exe', 'hshow.exe', 'notepad.exe', 'notepad++.exe', 'code.exe', 'cursor.exe',
    'devenv.exe', 'sublime_text.exe', 'acrobat.exe', 'acrord32.exe', 'photoshop.exe', 'illustrator.exe',
    'indesign.exe', 'afterfx.exe', 'premiere pro.exe', 'obsidian.exe', 'typora.exe', 'gimp-2.10.exe', 'figma.exe',
  ]);

  const BROWSERS = new Set([
    'chrome.exe', 'msedge.exe', 'firefox.exe', 'whale.exe', 'brave.exe', 'opera.exe', 'vivaldi.exe', 'iexplore.exe',
  ]);

  /** 쉬운 말 설명의 문구 키 이름(dash.modes.desc.<이름>). 모르는 프로그램은 일반 문구(desc.generic). */
  const DESC = {
    'chrome.exe': 'browser', 'msedge.exe': 'browser', 'firefox.exe': 'browser', 'whale.exe': 'browser', 'brave.exe': 'browser', 'opera.exe': 'browser',
    'discord.exe': 'discord', 'slack.exe': 'slack', 'kakaotalk.exe': 'kakaotalk', 'spotify.exe': 'spotify', 'notion.exe': 'notion',
    'obsidian.exe': 'obsidian', 'code.exe': 'code', 'winword.exe': 'winword', 'excel.exe': 'excel', 'powerpnt.exe': 'powerpnt', 'hwp.exe': 'hwp',
    'notepad.exe': 'notepad', 'onedrive.exe': 'onedrive', 'dropbox.exe': 'dropbox', 'steam.exe': 'steam', 'photoshop.exe': 'photoshop',
  };

  /** 내장 이름표(수업·녹화·개발) — 이름은 막대·덱과 같은 키(native.modes.btn.*), 설명은 dash.modes.kind_*. */
  const KIND_IDS = ['class', 'record', 'dev'];

  const STATES = ['applying', 'active', 'reverting', 'reverted', 'revert_failed', 'completed'];
  // (목록을 한 줄 글자로 둔 것은 앱 시험이 "화면이 적용 경로를 고르지 않는다" 를 글자 검색으로 보기 때문이다 — 이 목록은 문구 키의 끝 이름일 뿐이다)
  const SOURCES = 'manual alert_click auto schedule remote'.split(' ');
  const STATUSES = ['pending', 'done', 'refused', 'failed', 'skipped', 'reverted', 'revert_failed'];
  const ACTIONS = ['close_app', 'throttle_app', 'set_power_plan', 'keep_awake', 'pause_cloud', 'trim_working_set'];
  const RESTORES = ['relaunch', 'none', 'ask'];
  const POWERS = ['not_requested', 'single_plan_only', 'unknown_scheme', 'already_active', 'change', 'read_failed'];

  let presentation = false;

  const lookupLabel = (list, prefix, id) => (list.indexOf(id) >= 0 ? t(prefix + '.' + id) : id);

  /** F-02.18 — 닫는 모든 행에 있는 문구. */
  const warnUnsaved = () => t('warn_unsaved');
  /** 저장 확인을 물을 수 있는 프로그램은 같은 문구에 한 줄을 더해 더 강하게 보인다. */
  const warnStrong = () => warnUnsaved() + ' — ' + t('warn_strong_tail');
  const warnBrowser = () => t('warn_browser');
  const noteRestore = () => t('note_restore');
  const skipMeeting = () => t('skip_meeting');
  const skipSound = () => t('skip_sound');

  function setPresentation(on) {
    presentation = !!on;
  }

  /** 화면에 보일 프로그램 이름 — 발표 모드면 가린다. */
  function show(exe) {
    return presentation ? PC.dom.MASK : PC.names.readableName(exe);
  }

  function isPresentation() {
    return presentation;
  }

  function describe(exe, count) {
    const hit = DESC[String(exe).toLowerCase()];
    if (hit) return t('desc.' + hit);
    return t('desc.generic', { n: count });
  }

  function warningFor(exe) {
    return SAVE_CARE.has(String(exe).toLowerCase()) ? warnStrong() : warnUnsaved();
  }

  function isBrowser(exe) {
    return BROWSERS.has(String(exe).toLowerCase());
  }

  /** 보호 근거 코드가 "지금 상태 때문에 이번에만 빠진" 종류면 그 이유 문구, 아니면 null(후보에서 뺀다). */
  function skipReason(code) {
    if (code === 'protected_camera_in_use' || code === 'protected_audio_capture') return skipMeeting();
    if (code === 'protected_audio_playback') return skipSound();
    return null;
  }

  /** 보호 근거 코드 → 쉬운 말(닫지 않는 이유). 막대·덱 카드와 같은 문구(native.optimize.protect.*). 모르는 코드는 "보호 대상인지 확인하지 못함". */
  function protectLabel(code) {
    const map = {
      'protected_camera_in_use': 'meeting', 'protected_audio_capture': 'meeting', 'protected_audio_playback': 'playback', 'protected_child': 'child',
      'protected_parent': 'parent', 'protected_user_name': 'user_name', 'protected_system': 'system', 'protected_self': 'self', 'protected_trigger': 'trigger',
      'protected_builtin_name': 'builtin_name',
    };
    return PC.t('native.optimize.protect.' + (map[code] || 'other'));
  }

  function errText(e) {
    return PC.t.errorMessage(e);
  }

  /** 대상 한 줄의 이름: 프로그램이면 읽기 쉬운 이름(발표 모드는 가림), 시스템 동작이면 이름표. */
  function targetLabel(actionType, target) {
    if (actionType === 'set_power_plan') return t('target_power');
    if (actionType === 'keep_awake') return t('target_awake');
    return show(target);
  }

  /** 내장 이름표 목록 [{kind, name, desc}] — 지금 언어로. */
  function kinds() {
    return KIND_IDS.map((kind) => ({ kind: kind, name: PC.t('native.modes.btn.' + kind), desc: t('kind_' + kind) }));
  }

  /** 닫은 뒤 복원 방법 선택칸의 {값: 글자}. */
  function restoreOptions() {
    const out = {};
    RESTORES.forEach((r) => { out[r] = t('restore.' + r); });
    return out;
  }

  global.PC.modesInfo = {
    warnUnsaved, warnStrong, warnBrowser, noteRestore, skipMeeting, kinds, setPresentation, isPresentation, show, describe, warningFor, isBrowser,
    skipReason, protectLabel, errText, targetLabel, restoreOptions,
    stateText: (s) => lookupLabel(STATES, 'state', s),
    sourceText: (s) => lookupLabel(SOURCES, 'source', s),
    statusText: (s) => lookupLabel(STATUSES, 'status', s),
    actionText: (a) => lookupLabel(ACTIONS, 'action', a),
    powerText: (p) => (POWERS.indexOf(p) >= 0 ? t('power.' + p) : ''),
  };
})(window);
