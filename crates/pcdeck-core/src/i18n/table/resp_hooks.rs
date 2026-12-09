//! 코어 응답·오류의 구체 문구 — Claude Code 연결(훅 설정 파일 읽기·쓰기 거부와 실패) (R13 T-B4a, `claude::hookcfg`).
//!
//! 파일·키 이름에 `claude` 를 새로 넣지 않는다(R4 F-04.1) — 키 접두어 `hooks.*`. "Claude Code" 는 제품 이름이라 두 언어 그대로다.
//! 한국어는 옮기기 전 코어 글자 그대로다. 모든 문구가 "손대지 않았다" 는 사실을 영어에서도 빼지 않는다(F-36.5).

use crate::i18n::text::{Text, t};

pub const ENTRIES: &[Text] = &[
    // 설정 파일 읽기 거부(`DocRefusal`)
    t("hooks.doc.too_large", "Claude Code 설정 파일이 너무 커서(4 MiB 초과) 손대지 않았습니다.", "The Claude Code settings file is too large (over 4 MiB), so it was not touched."),
    t(
        "hooks.doc.utf16",
        "Claude Code 설정 파일이 UTF-16 으로 저장돼 있어 손대지 않았습니다. UTF-8 로 저장한 뒤 다시 시도하세요.",
        "The Claude Code settings file is saved as UTF-16, so it was not touched. Save it as UTF-8 and try again.",
    ),
    t("hooks.doc.not_utf8", "Claude Code 설정 파일에 UTF-8 이 아닌 글자가 있어 손대지 않았습니다.", "The Claude Code settings file has characters that are not UTF-8, so it was not touched."),
    t("hooks.doc.duplicate_key", "Claude Code 설정 파일에 같은 키가 두 번 있어 손대지 않았습니다.", "The Claude Code settings file has the same key twice, so it was not touched."),
    t(
        "hooks.doc.syntax",
        "Claude Code 설정 파일이 올바른 JSON 이 아니라 손대지 않았습니다({why}). 주석·끝 쉼표가 있는지 확인하세요.",
        "The Claude Code settings file is not valid JSON, so it was not touched ({why}). Check for comments or trailing commas.",
    ),
    t("hooks.doc.root_not_object", "Claude Code 설정 파일의 맨 바깥이 객체가 아니라 손대지 않았습니다.", "The top level of the Claude Code settings file is not an object, so it was not touched."),
    t("hooks.doc.scan_failed", "Claude Code 설정 파일을 읽는 중 내부 오류가 나 손대지 않았습니다.", "An internal error occurred while reading the Claude Code settings file, so it was not touched."),
    // 연결·해제 오류(`HookError::to_core`)
    t("hooks.error.no_home", "Claude Code 폴더가 없어 연결할 수 없습니다", "The Claude Code folder does not exist, so pcdeck cannot connect"),
    t("hooks.error.reparse", "Claude Code 설정 파일이 바로 가기(심볼릭 링크)라 손대지 않았습니다", "The Claude Code settings file is a link (symbolic link), so it was not touched"),
    t("hooks.error.readonly", "Claude Code 설정 파일이 읽기 전용이라 손대지 않았습니다", "The Claude Code settings file is read-only, so it was not touched"),
    t("hooks.error.not_file", "Claude Code 설정 파일 자리에 파일이 아닌 것이 있어 손대지 않았습니다", "Something other than a file is where the Claude Code settings file should be, so it was not touched"),
    t("hooks.error.event_not_array", "Claude Code 설정의 hooks.{ev} 가 목록 모양이 아니라 손대지 않았습니다", "hooks.{ev} in the Claude Code settings is not a list, so it was not touched"),
    t("hooks.error.hooks_not_object", "Claude Code 설정의 hooks 가 객체 모양이 아니라 손대지 않았습니다", "hooks in the Claude Code settings is not an object, so it was not touched"),
    t("hooks.error.plan_failed", "설정 변경을 계산하지 못해 손대지 않았습니다(내부 검사 실패)", "The settings change could not be worked out, so nothing was touched (internal check failed)"),
    t("hooks.error.token_action", "이 미리보기는 다른 동작(연결/해제)의 것입니다", "This preview is for a different action (connect/disconnect)"),
    t(
        "hooks.error.changed",
        "미리보기 뒤에 Claude Code 설정 파일이 바뀌었습니다. 다시 미리보기를 받아 주세요",
        "The Claude Code settings file changed after the preview. Please preview again",
    ),
    t(
        "hooks.error.io_restored",
        "Claude Code 설정 파일을 쓰지 못했습니다(단계 {stage}, 코드 {code}). 원래 내용은 그대로입니다.",
        "Could not write the Claude Code settings file (stage {stage}, code {code}). The original content is unchanged.",
    ),
    t(
        "hooks.error.io_check",
        "Claude Code 설정 파일을 쓰지 못했습니다(단계 {stage}, 코드 {code}). 원래 내용을 확인해 주세요.",
        "Could not write the Claude Code settings file (stage {stage}, code {code}). Check whether the original content is intact.",
    ),
    t("hooks.error.interrupted", "작업이 중단됐습니다", "The task was interrupted"),
    t("hooks.error.verify_restored", "쓴 뒤 확인이 맞지 않아 원래 내용으로 되돌렸습니다", "The check after writing did not match, so the original content was put back"),
    t(
        "hooks.error.verify_unknown",
        "쓴 뒤 확인이 맞지 않았고 되돌리기도 확인하지 못했습니다. 설정 파일을 확인해 주세요",
        "The check after writing did not match, and putting it back could not be confirmed either. Check the settings file",
    ),
    t("hooks.error.bad_exe", "pcdeck-hook.exe 위치를 정하지 못했습니다", "Could not determine the location of pcdeck-hook.exe"),
];
