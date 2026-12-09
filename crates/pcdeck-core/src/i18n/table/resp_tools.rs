//! 코어 응답·오류의 구체 문구 — 도구 탭(기본 앱·시작 프로그램·예약 작업·PC 정보, R12) (R13 T-B4a, `tools::*`·`ipc::tools`).
//!
//! 한국어는 옮기기 전 코어 글자 그대로다(`tests/tools_*.rs` 가 글자 대조). 이름 붙은 상수는 코어 모듈의 옛 상수(`*_MESSAGE` 등 —
//! `.ko`)와 오류 키(`.key`)가 가리킨다. 도구 탭 화면 고정 글자는 `tools.rs`·`tools_ui.rs`.

use crate::i18n::text::{Text, t};

// 기본 앱(`tools::apps::service`)
pub const APPS_RUNNING_CHECK_FAILED: Text =
    t("tools.err.apps_running_check_failed", "앱이 실행 중인지 확인하지 못해 제거하지 않았습니다", "Could not check whether the app is running, so it was not removed");
pub const APPS_NOT_REMOVABLE_ID: Text = t("tools.err.apps_not_removable_id", "제거할 수 있는 앱의 식별자가 아닙니다", "Not the identifier of an app that can be removed");
pub const APPS_NO_STORE_LINK: Text = t("tools.err.apps_no_store_link", "이 앱의 스토어 링크를 만들 수 없습니다", "A Store link cannot be made for this app");
pub const APPS_STORE_OPEN_FAILED: Text = t("tools.err.apps_store_open_failed", "스토어를 열지 못했습니다", "Could not open the Store");
pub const APPS_LIST_FAILED: Text = t("tools.err.apps_list_failed", "앱 목록을 읽지 못했습니다", "Could not read the app list");
// 시작 프로그램(`tools::startup::service`)
pub const STARTUP_ELEVATION: Text = t("tools.err.startup_elevation", "보기만 — 관리자 권한이 필요합니다", "View only — administrator permission is needed");
pub const STARTUP_FORMAT_UNKNOWN: Text =
    t("tools.err.startup_format_unknown", "형식을 모름 — 작업 관리자에서 바꾸세요", "Unknown format — change it in Task Manager");
pub const STARTUP_NO_LOCATION: Text = t("tools.err.startup_no_location", "이 항목은 파일 위치를 열 수 없습니다", "The file location cannot be opened for this item");
pub const STARTUP_PROTECTED_SHELL: Text = t(
    "tools.err.startup_protected_shell",
    "터미널·셸로 시작하는 항목이라 바꿀 수 없습니다(작업 연결 보호 목록)",
    "This item starts a terminal or shell, so it cannot be changed (Always-protected apps)",
);
pub const STARTUP_PROTECTED_NAME: Text = t(
    "tools.err.startup_protected_name",
    "{label} 프로그램이라 바꿀 수 없습니다(작업 연결 보호 목록)",
    "{label} — cannot be changed (Always-protected apps)",
);
pub const STARTUP_PROTECTED_SELF: Text = t("tools.err.startup_protected_self", "pcdeck 자신이라 바꿀 수 없습니다", "It is pcdeck itself, so it cannot be changed");
pub const STARTUP_PROTECTED_UNKNOWN: Text =
    t("tools.err.startup_protected_unknown", "보호 대상인지 확인하지 못해 바꿀 수 없습니다", "Could not check whether it is protected, so it cannot be changed");
// 예약 작업(`tools::tasks::service`)
pub const TASKS_LIST_FAILED: Text = t("tools.err.tasks_list_failed", "예약 작업 목록을 읽지 못했습니다", "Could not read the scheduled task list");
pub const TASKS_DELETE_BLOCKED: Text = t(
    "tools.err.tasks_delete_blocked",
    "이 작업은 지우면 다시 등록할 수 없습니다 — 끄기를 쓰세요",
    "If this task is deleted it cannot be registered again — turn it off instead",
);
pub const TASKS_VAULT_FAILED: Text =
    t("tools.err.tasks_vault_failed", "작업 정의를 보관하지 못해 지우지 않았습니다", "The task definition could not be kept, so the task was not deleted");
pub const TASKS_READ_DENIED: Text = t("tools.err.tasks_read_denied", "이 작업의 정의를 읽을 권한이 없습니다", "No permission to read this task's definition");
pub const TASKS_VIEW_UNREADABLE: Text =
    t("tools.err.tasks_view_unreadable", "이 작업의 정의를 읽지 못해 보기만 합니다", "This task's definition could not be read, so it is view only");
pub const TASKS_VIEW_NOT_MINE: Text = t("tools.err.tasks_view_not_mine", "보기만 — 내 계정이 만든 작업이 아닙니다", "View only — this task was not made by your account");
pub const TASKS_VIEW_HIGHEST: Text =
    t("tools.err.tasks_view_highest", "보기만 — 가장 높은 권한으로 실행되는 작업입니다", "View only — this task runs with the highest privileges");
pub const TASKS_VIEW_MICROSOFT: Text = t("tools.err.tasks_view_microsoft", "보기만 — Windows 기본 작업입니다", "View only — this is a built-in Windows task");
// PC 정보(`tools::pcinfo`)
pub const PCINFO_PRESENTATION_REFUSED: Text =
    t("tools.err.pcinfo_presentation_refused", "발표 모드에서는 보이지 않습니다", "Not shown in presentation mode");

pub const ENTRIES: &[Text] = &[
    APPS_RUNNING_CHECK_FAILED,
    APPS_NOT_REMOVABLE_ID,
    APPS_NO_STORE_LINK,
    APPS_STORE_OPEN_FAILED,
    APPS_LIST_FAILED,
    STARTUP_ELEVATION,
    STARTUP_FORMAT_UNKNOWN,
    STARTUP_NO_LOCATION,
    STARTUP_PROTECTED_SHELL,
    STARTUP_PROTECTED_NAME,
    STARTUP_PROTECTED_SELF,
    STARTUP_PROTECTED_UNKNOWN,
    TASKS_LIST_FAILED,
    TASKS_DELETE_BLOCKED,
    TASKS_VAULT_FAILED,
    TASKS_READ_DENIED,
    TASKS_VIEW_UNREADABLE,
    TASKS_VIEW_NOT_MINE,
    TASKS_VIEW_HIGHEST,
    TASKS_VIEW_MICROSOFT,
    PCINFO_PRESENTATION_REFUSED,
    // 서비스 검사·되돌리기 오류(키로만 쓴다)
    t("tools.err.package_ids_count", "package_ids 는 1~64개여야 합니다", "package_ids must have 1 to 64 entries"),
    t("tools.err.package_ids_dup", "package_ids 에 같은 식별자가 두 번 있습니다", "package_ids has the same identifier twice"),
    t("tools.err.no_risk_no_token", "위험 항목이 없어 확인 토큰이 필요 없습니다", "There are no high-risk items, so no confirmation token is needed"),
    t("tools.err.open_location_failed", "파일 위치를 열지 못했습니다", "Could not open the file location"),
    t("tools.err.no_change_row", "없는 변경 행", "No such change row"),
    t("tools.err.not_startup_row", "시작 프로그램 변경 행이 아님", "Not a startup app change row"),
    t("tools.err.not_revertible_state", "되돌릴 수 있는 상태가 아님", "Not in a state that can be reverted"),
    t("tools.err.not_apply_batch_row", "적용 묶음의 행이 아님", "Not a row of an apply batch"),
    t("tools.err.bad_before_value", "전 값 형식 위반", "Invalid format of the previous value"),
    t("tools.err.bad_after_value", "바꾼 값 형식 위반", "Invalid format of the changed value"),
    t("tools.err.no_target_name", "대상 이름이 없는 행", "Row has no target name"),
    t("tools.err.not_task_row", "되돌릴 수 있는 예약 작업 변경 행이 아님", "Not a scheduled task change row that can be reverted"),
    t("tools.err.revert_without_preview", "이 행은 미리보기 없이 되돌립니다", "This row is reverted without a preview"),
    t("tools.err.delete_revert_needs_token", "삭제 되돌리기는 미리보기 토큰이 필요합니다", "Reverting a delete needs a preview token"),
    t("tools.err.toggle_revert_no_token", "켜기·끄기 되돌리기는 미리보기 토큰을 받지 않습니다", "Reverting on or off does not take a preview token"),
    t("tools.err.apps_running", "실행 중인 앱 {busy_apps}개 — 먼저 앱을 닫으세요", "{busy_apps} apps are running — close them first"),
];
