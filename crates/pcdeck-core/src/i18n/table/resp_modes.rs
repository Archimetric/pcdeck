//! 코어 응답·오류의 구체 문구 — 작업 모드·일괄 최적화 엔진(저장 검사·실행 상태·전원 계획·예약) (R13 T-B4a, `modes::*`·`ipc::modes`).
//!
//! 한국어는 옮기기 전 코어 글자 그대로다. 항목별 이유·경고·결과 줄처럼 막대·패널이 먼저 옮긴 문구는 `native_modes.rs`·`native_optimize.rs` 의
//! 이름 붙은 줄을 코어가 그대로 가리킨다(같은 키 — 두 곳에 두지 않는다). 이 파일은 코어에만 있던 문구다.
//! 이름 붙은 상수는 `ENTRIES` 에 모두 들어 있어야 한다(`tests/i18n_groups.rs`).

use crate::i18n::text::{Text, t};

/// 예약 문법 오류(03 F-15.1 `[R7 S3]` — `schedule::INVALID_KO`).
pub const SCHEDULE_INVALID: Text = t("modes.schedule_invalid", "예약 시각을 다시 확인해 주세요", "Check the schedule times again");
/// 미리보기 줄 이름(전원·절전 방지·동기화 앱)
pub const PLAN_POWER: Text = t("modes.plan.power", "전원 구성표", "Power plan");
pub const PLAN_AWAKE: Text = t("modes.plan.awake", "화면·절전 방지", "Keep the screen and PC awake");
pub const PLAN_ONEDRIVE: Text = t("modes.plan.onedrive", "OneDrive 동기화", "OneDrive sync");
/// 전원 계획을 고를 수 없을 때(F-02.8)
pub const POWER_UNREADABLE: Text = t(
    "modes.power.unreadable",
    "이 PC 의 전원 계획을 읽지 못했습니다. 전원 계획은 바꾸지 않습니다",
    "Could not read this PC's power plans. The power plan is not changed",
);
pub const POWER_SINGLE: Text = t(
    "modes.power.single",
    "이 PC 에는 전원 계획이 1개뿐이라 고를 것이 없습니다. 전원 계획은 바꾸지 않습니다",
    "This PC has only one power plan, so there is nothing to choose. The power plan is not changed",
);
/// 복구 안내(진행 중이던 모드)
pub const RECOVERY_PENDING: Text = t("modes.recovery_pending", "진행 중이던 모드가 있습니다", "A mode was in progress");

pub const ENTRIES: &[Text] = &[
    SCHEDULE_INVALID,
    PLAN_POWER,
    PLAN_AWAKE,
    PLAN_ONEDRIVE,
    POWER_UNREADABLE,
    POWER_SINGLE,
    RECOVERY_PENDING,
    // 엔진 오류(`ModeError`)
    t("modes.err.engine_busy", "다른 모드를 적용하거나 되돌리는 중입니다. 끝난 뒤 다시 누르세요", "Another mode is being applied or reverted. Press again when it finishes"),
    t("modes.err.no_preset", "그 모드가 없습니다", "That mode does not exist"),
    t("modes.err.disabled", "꺼 둔 모드입니다. 모드 편집에서 켜세요", "This mode is turned off. Turn it on in the mode editor"),
    t("modes.err.empty", "이 모드에는 할 일이 없습니다. 닫거나 줄일 프로그램을 고르세요", "This mode has nothing to do. Pick apps to close or limit"),
    t("modes.err.no_run", "그 실행 기록이 없습니다", "That run record does not exist"),
    t("modes.err.optimize_manual_only", "일괄 최적화는 화면에서 직접 누를 때만 실행합니다", "Free memory runs only when you press it on screen"),
    t("modes.err.nothing_to_trim", "지금 줄일 수 있는 프로그램이 없습니다", "There are no apps to trim right now"),
    t("modes.err.optimize_separate", "일괄 최적화는 별도 화면에서 실행합니다", "Free memory runs from its own screen"),
    t("modes.err.not_optimize_list", "일괄 최적화 목록이 아닙니다", "This is not the Free memory list"),
    t("modes.err.optimize_edit_elsewhere", "일괄 최적화 목록은 일괄 최적화 화면에서 고칩니다", "The Free memory list is edited on the Free memory screen"),
    t("modes.err.mode_changed", "모드가 방금 바뀌었습니다. 다시 누르세요", "The mode just changed. Press again"),
    t("modes.err.transition", "상태 전이 오류", "State transition error"),
    t("modes.err.unexpected_state", "실행 상태가 예상과 다릅니다", "The run is not in the expected state"),
    t("modes.err.edit_while_applied", "적용 중인 모드는 고칠 수 없습니다. 되돌린 뒤 고치세요", "A mode that is applied cannot be edited. Undo it first, then edit"),
    t("modes.err.delete_while_applied", "적용 중인 모드는 지울 수 없습니다. 되돌린 뒤 지우세요", "A mode that is applied cannot be deleted. Undo it first, then delete"),
    t("modes.err.optimize_no_delete", "일괄 최적화 목록은 지울 수 없습니다. 항목을 빼서 비우세요", "The Free memory list cannot be deleted. Remove its items to empty it"),
    t(
        "modes.err.live_protected",
        "{list} 은(는) 지금 실행 중인 모습이 보호 대상이라 넣을 수 없습니다(근거: {label}). 회의·녹음 중이거나 Claude Code·터미널 같은 보호 프로그램과 이어진 프로그램은 작업 모드가 건드리지 않습니다. 끝난 뒤 다시 저장하세요",
        "{list} cannot be added because the running app is protected (reason: {label}). Work modes do not touch apps in a meeting or recording, or apps connected to protected programs such as Claude Code or a terminal. Save again after it ends",
    ),
    t("modes.err.recheck_not_trim", "일괄 최적화 ① 의 끝난 실행이 아닙니다", "Not a finished run of Free memory ①"),
    t("modes.err.no_applied_time", "실행 시각이 없습니다", "The run has no time"),
    t("modes.err.not_awaiting_recovery", "복구 안내를 기다리는 실행이 아닙니다", "This run is not waiting for recovery"),
    t("modes.err.must_continue_revert", "되돌리던 실행은 이어서 되돌려야 합니다", "A run that was being undone must continue to be undone"),
    t("modes.err.only_restore_failed", "복원 실패 상태인 실행만 완료로 표시할 수 있습니다", "Only runs whose restore failed can be marked as done"),
    t("modes.err.trim_nothing_to_undo", "일괄 최적화 ① 은 되돌릴 것이 없습니다(프로그램을 닫지 않았습니다)", "Free memory ① has nothing to undo (no apps were closed)"),
    t(
        "modes.err.replaced_run",
        "그 뒤에 [기준 상태로] 를 다시 실행해서 이 실행은 끝났습니다 — 되돌리기는 마지막 실행만 됩니다",
        "[Back to baseline] was run again after this, so this run has ended — only the latest run can be undone",
    ),
    t("modes.err.no_baseline", "저장한 기준이 없습니다. 먼저 [지금을 기준으로 저장] 을 누르세요", "No baseline is saved. Press [Save as baseline] first"),
    t("modes.err.baseline_exists", "이미 저장한 기준이 있습니다. 바꾸려면 한 번 더 확인하세요", "A baseline is already saved. Confirm once more to replace it"),
    t("modes.err.baseline_unreadable", "실행 중인 프로그램 목록을 읽지 못해 기준을 저장하지 않았습니다", "The list of running apps could not be read, so no baseline was saved"),
    t("modes.err.not_offered", "미리보기에서 닫을 수 있다고 보인 앱만 닫습니다", "Only apps the preview showed as closable are closed"),
    t("modes.err.nothing_to_close", "고른 앱 중 지금 닫을 것이 없습니다(이미 끝났거나 보호 중입니다)", "None of the chosen apps can be closed now (already ended or protected)"),
    t("modes.err.cannot_revert_now", "지금 상태에서는 되돌릴 수 없습니다", "It cannot be undone in the current state"),
    t("modes.err.not_ask_item", "물어보기로 둔 항목이 아닙니다", "This item is not set to ask"),
    t("modes.err.meeting_confirm", "{warning} — 한 번 더 확인해야 실행합니다", "{warning} — it runs only after you confirm once more"),
    // 저장 검사(`modes::validate`)
    t("modes.v.name", "모드 이름은 앞뒤 공백 없이 1~{name_max_chars}자여야 합니다", "A mode name must be 1 to {name_max_chars} characters with no leading or trailing spaces"),
    t("modes.v.name_check_failed", "모드 이름을 확인하지 못했습니다", "Could not check the mode name"),
    t("modes.v.name_taken", "같은 이름의 모드가 이미 있습니다", "A mode with the same name already exists"),
    t("modes.v.optimize_close_only", "일괄 최적화 목록에는 닫을 프로그램만 넣습니다(자동 실행·전원·동기화 설정 없음)", "The Free memory list takes only apps to close (no automatic run, power or sync settings)"),
    t("modes.v.optimize_not_here", "일괄 최적화 모드는 여기서 만들 수 없습니다", "A Free memory mode cannot be made here"),
    t("modes.v.builtin_name", "'{name}' 로 시작하는 이름은 내장 모드 이름이라 쓸 수 없습니다", "Names starting with '{name}' are reserved for the built-in mode"),
    t("modes.v.countdown", "카운트다운은 {min}~{max}초여야 합니다", "The countdown must be {min} to {max} seconds"),
    t("modes.v.power_guid", "전원 구성표 식별자 모양이 올바르지 않습니다", "The power plan identifier is not in a valid form"),
    t("modes.v.triggers_max", "트리거는 {max}개까지입니다", "Up to {max} triggers"),
    t("modes.v.pressure_no_value", "메모리 압박 트리거에는 값이 없습니다", "The memory pressure trigger takes no value"),
    t("modes.v.process_trigger_exe", "프로그램 시작 트리거에는 실행 파일 이름(예: Zoom.exe)이 필요합니다", "The app start trigger needs an executable name (for example Zoom.exe)"),
    t("modes.v.auto_needs_trigger", "자동 적용은 트리거가 있을 때만 켤 수 있습니다", "Automatic apply can be turned on only when there is a trigger"),
    t("modes.v.items_max", "항목은 {max}개까지입니다", "Up to {max} items"),
    t("modes.v.exe_name", "프로그램은 실행 파일 이름(예: chrome.exe)으로 넣습니다", "Add apps by executable name (for example chrome.exe)"),
    t("modes.v.duplicate", "{exe} 이(가) 두 번 들어 있습니다", "{exe} is included twice"),
    t("modes.v.self", "{exe} 은(는) pcdeck 자신이라 넣을 수 없습니다", "{exe} is pcdeck itself and cannot be added"),
    t("modes.v.trigger_program", "{exe} 은(는) 이 모드의 트리거 프로그램이라 닫거나 줄일 수 없습니다", "{exe} is this mode's trigger app and cannot be closed or limited"),
    t(
        "modes.v.protected",
        "{exe} 은(는) 보호 목록에 있어 넣을 수 없습니다(근거: {label}). Claude Code·터미널·화상회의·녹화 프로그램과 Windows 필수 프로그램은 작업 모드가 건드리지 않습니다",
        "{exe} is on the protected list and cannot be added (reason: {label}). Work modes do not touch Claude Code, terminals, video meeting and recording apps, or essential Windows apps",
    ),
    t("modes.v.display_name", "표시 이름은 64자 이하, 줄바꿈 없이 적습니다", "A display name must be 64 characters or fewer, with no line breaks"),
    t("modes.v.exe_path", "실행 파일 경로는 그 실행 파일 이름으로 끝나야 합니다", "The executable path must end with that executable name"),
    t("modes.v.custom_args", "직접 입력한 인자는 1024자 이하, 줄바꿈 없이 적습니다", "Custom arguments must be 1024 characters or fewer, with no line breaks"),
    t("modes.v.close_timeout", "닫기 대기 시간은 1~60초여야 합니다", "The close wait time must be 1 to 60 seconds"),
];
