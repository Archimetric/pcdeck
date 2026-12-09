//! 대시보드 설정 탭 "Claude Code 연결" 카드(훅 연결·해제·미리보기·차이)의 **그려지는 글자** (R13 T-B3 — 옛 `ui/dashboard/claude-text.js`·`claude.js`·`claude-diff.js` 의 문구).
//! 파일·키 이름에 `claude` 를 새로 넣지 않는다(R4 F-04.1) — 키 접두어 `dash.hooks.*`. 카드 이름 "Claude Code" 는 제품 이름이라 두 언어 그대로.
//!
//! 근거: MASTERPLAN-R4 D-8 · DOC-ORACLE A-12(disableAllHooks · allowManagedHooksOnly) · 03 F-04.1~F-04.3 · F-04.5 · F-04.9. 설정 파일 키 이름(disableAllHooks 등)은 번역하지 않는다.
//! 영어: 설정 파일을 바꾸는 말(더하기·빼기·연결·해제)은 약하게 쓰지 않는다(F-36.5). 큰따옴표 대신 작은따옴표.

use crate::i18n::text::{Text, t};

pub const ENTRIES: &[Text] = &[
    t("dash.hooks.title", "Claude Code 연결", "Claude Code connection"),
    t(
        "dash.hooks.intro",
        "pcdeck 은 Claude Code 의 상태(작업 중 · 입력 대기 · 완료)를 막대의 Claude 칩에 보이려고, Claude Code 설정 파일에 pcdeck 항목(훅)을 더합니다. pcdeck 은 상태 표시만 합니다. 승인·거부는 언제나 Claude Code 에서 직접 하세요.",
        "To show the state of Claude Code (working, waiting for input, done) on the Claude chip of the bar, pcdeck adds pcdeck entries (hooks) to the Claude Code settings file. pcdeck only shows the state. Always approve or deny directly in Claude Code.",
    ),
    t(
        "dash.hooks.scope",
        "다른 훅과 설정은 그대로 두고 pcdeck 항목만 더하거나 뺍니다. 차이 화면에는 pcdeck 이 더하거나 빼는 줄만 나옵니다. 연결 전에 되돌림 기록을 남기므로 [연결 해제] 로 되돌릴 수 있습니다.",
        "Other hooks and settings are left as they are; only the pcdeck entries are added or removed. The difference view shows only the lines pcdeck adds or removes. A restore record is saved before connecting, so you can undo it with [Disconnect].",
    ),
    t("dash.hooks.legacy_label", "이전 위치의 pcdeck 항목도 함께 정리", "Also clean up pcdeck entries in the old location"),
    t("dash.hooks.legacy_hint", "고르지 않으면 이전 위치의 항목은 그대로 둡니다.", "If you do not check it, the entries in the old location are left as they are."),
    t("dash.hooks.preview_btn", "변경 미리보기", "Preview the changes"),
    t("dash.hooks.remove_preview_btn", "연결 해제 미리보기", "Preview disconnecting"),
    t("dash.hooks.connect", "연결", "Connect"),
    t("dash.hooks.disconnect", "연결 해제", "Disconnect"),
    t("dash.hooks.legend", "+ 더해질 줄 · − 빠질 줄 (모두 pcdeck 항목)", "+ lines to be added · − lines to be removed (all of them are pcdeck entries)"),
    t(
        "dash.hooks.token_note",
        "이 미리보기는 10분 안에 [연결] 또는 [연결 해제] 를 눌러야 유효합니다. 그 사이 설정 파일이 바뀌면 다시 미리보기를 받아야 합니다.",
        "This preview is valid only if you click [Connect] or [Disconnect] within 10 minutes. If the settings file changes in the meantime, you need to preview again.",
    ),
    t(
        "dash.hooks.stale",
        "그 사이 Claude Code 설정 파일의 상태가 바뀐 것 같습니다. 다시 미리보기를 눌러 주세요.",
        "The state of the Claude Code settings file seems to have changed in the meantime. Click the preview button again.",
    ),
    t("dash.hooks.read_failed", "상태를 읽지 못했습니다", "Could not read the status"),
    t("dash.hooks.confirm_install_title", "Claude Code 에 pcdeck 을 연결할까요?", "Connect pcdeck to Claude Code?"),
    t("dash.hooks.confirm_remove_title", "pcdeck 연결을 해제할까요?", "Disconnect pcdeck?"),
    t(
        "dash.hooks.no_approval",
        "pcdeck 은 상태 표시만 합니다. 승인·거부는 언제나 Claude Code 에서 직접 하세요.",
        "pcdeck only shows the state. Always approve or deny directly in Claude Code.",
    ),
    t("dash.hooks.confirm_install_body", "Claude Code 설정 파일에 pcdeck 항목 {n}개를 더합니다. 기존 훅과 다른 설정은 그대로 둡니다.", "{n} pcdeck entries will be added to the Claude Code settings file. Existing hooks and other settings are left as they are."),
    t("dash.hooks.confirm_install_hint", "언제든 [연결 해제] 로 되돌릴 수 있습니다. 연결하기 전에 되돌림 기록을 남깁니다.", "You can undo it any time with [Disconnect]. A restore record is saved before connecting."),
    t("dash.hooks.confirm_remove_body", "Claude Code 설정 파일에서 pcdeck 항목 {n}개를 뺍니다. 다른 훅과 설정은 그대로 둡니다.", "{n} pcdeck entries will be removed from the Claude Code settings file. Other hooks and settings are left as they are."),
    t("dash.hooks.confirm_remove_hint_identical", "연결 전과 글자까지 똑같아집니다.", "The file becomes exactly the same as before connecting, character for character."),
    t(
        "dash.hooks.confirm_remove_hint_equiv",
        "나머지 내용은 그대로 두며, 글자 모양까지 연결 전과 똑같다고는 약속하지 않습니다.",
        "The rest of the content is left as it is, but it is not promised to match the file from before connecting character for character.",
    ),
    // ---- 맨 위 한 줄 상태 ----
    t("dash.hooks.head_unreadable", "설정 파일을 읽을 수 없음 — 손대지 않았습니다", "The settings file cannot be read — it was left untouched"),
    t("dash.hooks.head_installed", "연결됨 — pcdeck 항목 {have}/{total}", "Connected — pcdeck entries: {have}/{total}"),
    t("dash.hooks.head_partial", "일부만 연결됨 — {have}/{total} (빠진 것: {missing})", "Only partly connected — {have}/{total} (missing: {missing})"),
    t("dash.hooks.head_none_nofile", "연결 안 됨 (Claude Code 설정 파일이 아직 없습니다)", "Not connected (there is no Claude Code settings file yet)"),
    t("dash.hooks.head_none", "연결 안 됨", "Not connected"),
    t("dash.hooks.head_read_failed", "{text} ({why})", "{text} ({why})"),
    // ---- 안내 ----
    t("dash.hooks.n_problem", "Claude Code 설정 파일을 읽지 못했습니다 — {why}", "Could not read the Claude Code settings file — {why}"),
    t(
        "dash.hooks.n_disable_managed",
        "관리 정책(조직 설정)에서 disableAllHooks 가 켜져 있어 Claude Code 가 어떤 훅도 실행하지 않습니다. pcdeck 은 이 값을 바꾸지 않습니다. 이 상태에서는 연결해도 Claude 칩에 신호가 오지 않습니다.",
        "disableAllHooks is turned on in the managed policy (organization settings), so Claude Code does not run any hooks. pcdeck does not change this value. In this state, connecting sends no signal to the Claude chip.",
    ),
    t(
        "dash.hooks.n_disable_file",
        "Claude Code 설정 파일에 disableAllHooks 가 켜져 있어 Claude Code 가 어떤 훅도 실행하지 않습니다. pcdeck 은 이 값을 바꾸지 않습니다. 이 상태에서는 연결해도 Claude 칩에 신호가 오지 않습니다. 쓰려면 Claude Code 설정에서 직접 끄세요.",
        "disableAllHooks is turned on in the Claude Code settings file, so Claude Code does not run any hooks. pcdeck does not change this value. In this state, connecting sends no signal to the Claude chip. To use it, turn it off yourself in the Claude Code settings.",
    ),
    t(
        "dash.hooks.n_managed_only",
        "관리 정책에서 allowManagedHooksOnly 가 켜져 있어 사용자 설정 파일의 훅(pcdeck 포함)은 실행되지 않습니다. 연결해도 Claude 칩에 신호가 오지 않습니다.",
        "allowManagedHooksOnly is turned on in the managed policy, so hooks in the user settings file (including pcdeck) are not run. Connecting sends no signal to the Claude chip.",
    ),
    t(
        "dash.hooks.n_managed_only_user",
        "Claude Code 설정 파일에 allowManagedHooksOnly 가 있습니다. 관리 정책이 이 값을 켜 두면 사용자 설정 파일의 훅(pcdeck 포함)이 실행되지 않으니, 연결 뒤에도 신호가 오지 않으면 확인하세요.",
        "allowManagedHooksOnly is present in the Claude Code settings file. If the managed policy turns it on, hooks in the user settings file (including pcdeck) are not run, so check it if no signal arrives even after connecting.",
    ),
    t(
        "dash.hooks.n_managed_unreadable",
        "관리 정책 설정 파일을 읽지 못해 disableAllHooks · allowManagedHooksOnly 를 확인하지 못했습니다.",
        "The managed policy settings file could not be read, so disableAllHooks and allowManagedHooksOnly could not be checked.",
    ),
    t(
        "dash.hooks.n_legacy",
        "이전 위치의 pcdeck 항목 {n}개가 설정 파일에 남아 있습니다(pcdeck 을 옮기기 전 경로의 중계기). 아래에서 '{label}' 을 고르면 연결·해제 때 함께 지웁니다.",
        "{n} pcdeck entries in the old location remain in the settings file (the relay at the path from before pcdeck was moved). If you check '{label}' below, they are removed together when you connect or disconnect.",
    ),
    t(
        "dash.hooks.n_duplicated",
        "같은 이벤트에 pcdeck 항목이 둘 이상 있는 곳이 {n}곳 있습니다(손으로 복사한 경우). [연결 해제] 는 모두 뺍니다.",
        "There are {n} events with more than one pcdeck entry (for example when copied by hand). [Disconnect] removes all of them.",
    ),
    t(
        "dash.hooks.n_reduced",
        "도구 호출 직전(PreToolUse)은 등록하지 않는 축소안입니다 — Claude Code 를 느리게 하지 않으려는 것이며, '작업 중' 표시는 프롬프트를 보낸 시점부터 나옵니다.",
        "This is the reduced setup that does not register the point just before a tool call (PreToolUse) — this is so Claude Code is not slowed down, and the 'working' indicator appears from the moment the prompt is sent.",
    ),
    t(
        "dash.hooks.n_exe",
        "중계기(pcdeck-hook.exe)를 pcdeck 설치 폴더에서 찾지 못해 연결할 수 없습니다. pcdeck 을 다시 설치하세요.",
        "The relay (pcdeck-hook.exe) was not found in the pcdeck install folder, so it cannot be connected. Reinstall pcdeck.",
    ),
    t(
        "dash.hooks.n_temp",
        "이전 연결 시도에서 남은 임시 파일(settings.json.pcdeck-tmp)이 Claude 폴더에 있습니다. 다음 연결·해제가 덮어씁니다. pcdeck 은 파일을 지우지 않습니다.",
        "A temporary file (settings.json.pcdeck-tmp) left over from an earlier connection attempt is in the Claude folder. The next connect or disconnect overwrites it. pcdeck does not delete files.",
    ),
    // ---- 신호 한 줄 ----
    t("dash.hooks.ago_now", "방금", "just now"),
    t("dash.hooks.ago_min", "{n}분 전", "{n} min ago"),
    t("dash.hooks.ago_hour", "{n}시간 전", "{n} h ago"),
    t("dash.hooks.ago_day", "{n}일 전", "{n} d ago"),
    t("dash.hooks.sig_receiving", "마지막 신호: {ago}", "Last signal: {ago}"),
    t(
        "dash.hooks.sig_silent",
        "연결했지만 신호가 없습니다 — Claude Code 설정(disableAllHooks, 관리자 정책)이 막고 있을 수 있습니다. (Claude Code 세션 활동이 {min}분 넘게 보이는데 pcdeck 항목의 신호가 한 번도 오지 않았습니다)",
        "It is connected but no signal has arrived — the Claude Code settings (disableAllHooks, administrator policy) may be blocking it. (Claude Code session activity has been visible for over {min} minutes, but no signal from the pcdeck entries has arrived even once)",
    ),
    t(
        "dash.hooks.sig_none_yet",
        "아직 신호가 없습니다. Claude Code 에서 작업을 시작하면 막대의 Claude 칩에 나타납니다.",
        "No signal yet. It appears on the Claude chip of the bar once you start working in Claude Code.",
    ),
    t(
        "dash.hooks.sig_not_receiving",
        "pcdeck 이 지금 신호를 받고 있지 않습니다(Claude 칩 꺼짐 · 안전 모드). 연결은 그대로 두거나 해제할 수 있고, Claude 칩을 켜면 다음 시작부터 신호를 받습니다.",
        "pcdeck is not receiving signals right now (Claude chip off, or safe mode). You can leave the connection as it is or disconnect it, and once you turn the Claude chip on it receives signals from the next start.",
    ),
    // ---- 미리보기 요약 ----
    t(
        "dash.hooks.pv_title_install",
        "변경 미리보기 — 연결",
        "Preview of the changes — connect",
    ),
    t("dash.hooks.pv_title_remove", "변경 미리보기 — 연결 해제", "Preview of the changes — disconnect"),
    t(
        "dash.hooks.pv_new_file",
        "Claude Code 설정 파일(settings.json)이 아직 없어 pcdeck 항목만 든 새 파일을 만듭니다.",
        "The Claude Code settings file (settings.json) does not exist yet, so a new file containing only the pcdeck entries will be created.",
    ),
    t("dash.hooks.pv_added", "pcdeck 항목 {n}개를 더합니다: {names}", "{n} pcdeck entries will be added: {names}"),
    t("dash.hooks.pv_already", "이미 있는 항목 {n}개: {names}", "Entries that already exist: {n}: {names}"),
    t("dash.hooks.pv_legacy_removed", "이전 위치의 pcdeck 항목 {n}개를 지웁니다.", "{n} pcdeck entries in the old location will be removed."),
    t("dash.hooks.pv_legacy_kept", "이전 위치의 pcdeck 항목 {n}개는 그대로 둡니다.", "{n} pcdeck entries in the old location will be left as they are."),
    t("dash.hooks.pv_no_change", "바뀔 것이 없습니다.", "Nothing will change."),
    t("dash.hooks.pv_removed", "pcdeck 항목 {n}개를 뺍니다.", "{n} pcdeck entries will be removed."),
    t("dash.hooks.pv_legacy_removed_too", "이전 위치의 pcdeck 항목 {n}개도 함께 뺍니다.", "{n} pcdeck entries in the old location will also be removed."),
    t(
        "dash.hooks.pv_byte_identical",
        "연결한 뒤 설정 파일이 바뀌지 않아, 해제하면 연결 전과 글자까지 똑같아집니다(바이트 동일).",
        "The settings file has not changed since connecting, so disconnecting makes it exactly the same as before connecting, character for character (byte-identical).",
    ),
    t(
        "dash.hooks.pv_content_equivalent",
        "연결한 뒤 설정 파일이 바뀌었습니다. pcdeck 항목만 빼고 나머지 내용은 그대로 두며, 들여쓰기·줄바꿈까지 연결 전과 똑같다고는 약속하지 않습니다(내용 동치).",
        "The settings file changed after connecting. Only the pcdeck entries are removed and the rest is left as it is, but it is not promised to match the file from before connecting down to indentation and line breaks (content-equivalent).",
    ),
    t("dash.hooks.pv_nothing_to_remove", "뺄 pcdeck 항목이 없습니다.", "There are no pcdeck entries to remove."),
    t(
        "dash.hooks.pv_disable_warn",
        "설정 파일에 disableAllHooks 가 켜져 있어 연결해도 Claude Code 가 훅을 실행하지 않습니다. pcdeck 은 이 값을 바꾸지 않습니다.",
        "disableAllHooks is turned on in the settings file, so Claude Code does not run hooks even if you connect. pcdeck does not change this value.",
    ),
    t("dash.hooks.pv_failed", "미리보기를 만들지 못했습니다 — {why}", "Could not create the preview — {why}"),
    // ---- 결과 ----
    t(
        "dash.hooks.res_disable_tail",
        " 다만 disableAllHooks 가 켜져 있어 Claude Code 는 어떤 훅도 실행하지 않습니다.",
        " However, disableAllHooks is turned on, so Claude Code does not run any hooks.",
    ),
    t(
        "dash.hooks.res_installed",
        "연결했습니다 — pcdeck 항목 {n}개를 더했습니다. 새로 시작하는 Claude Code 세션부터 막대의 Claude 칩에 나타납니다.",
        "Connected — {n} pcdeck entries were added. It appears on the Claude chip of the bar from Claude Code sessions that start from now on.",
    ),
    t("dash.hooks.res_already", "이미 연결되어 있어 바꾼 것이 없습니다.", "It was already connected, so nothing was changed."),
    t(
        "dash.hooks.res_byte_identical",
        "해제했습니다 — 설정 파일이 연결 전과 글자까지 똑같아졌습니다(바이트 동일).",
        "Disconnected — the settings file is now exactly the same as before connecting, character for character (byte-identical).",
    ),
    t(
        "dash.hooks.res_content_equivalent",
        "해제했습니다 — pcdeck 항목만 뺐습니다. 나머지 내용은 그대로이고, 연결한 뒤 파일이 바뀌어 글자 모양까지 연결 전과 같다고는 하지 않습니다(내용 동치).",
        "Disconnected — only the pcdeck entries were removed. The rest is as it was, but because the file changed after connecting, it is not claimed to match the file from before connecting character for character (content-equivalent).",
    ),
    t("dash.hooks.res_nothing", "뺄 pcdeck 항목이 없어 바꾼 것이 없습니다.", "There were no pcdeck entries to remove, so nothing was changed."),
    t("dash.hooks.res_install_failed", "연결하지 못했습니다 — {why}", "Could not connect — {why}"),
    t("dash.hooks.res_remove_failed", "해제하지 못했습니다 — {why}", "Could not disconnect — {why}"),
    // ---- 차이 표시 (claude-diff.js) ----
    t("dash.hooks.diff_added", "더함 — 설정 파일 {line}번째 줄 근처", "Added — near line {line} of the settings file"),
    t("dash.hooks.diff_removed", "뺌 — 설정 파일 {line}번째 줄 근처", "Removed — near line {line} of the settings file"),
    t("dash.hooks.diff_label", "변경 차이", "Changes"),
    t("dash.hooks.diff_omitted", "… 이하 {n}줄은 표시하지 않았습니다.", "… the remaining {n} lines are not shown."),
];
