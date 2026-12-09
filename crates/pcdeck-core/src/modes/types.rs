//! 작업 모드의 값 형식 — DDL(03 §4.3)의 CHECK 값과 1:1 인 열거형, 행 구조체, 이유 코드.

use std::fmt;

macro_rules! str_enum {
    ($(#[$m:meta])* $name:ident { $($variant:ident => $text:literal),+ $(,)? }) => {
        $(#[$m])*
        #[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
        pub enum $name { $($variant),+ }

        impl $name {
            pub const ALL: &'static [$name] = &[$($name::$variant),+];

            pub fn as_str(self) -> &'static str {
                match self { $($name::$variant => $text),+ }
            }

            pub fn parse(s: &str) -> Option<$name> {
                match s { $($text => Some($name::$variant),)+ _ => None }
            }
        }

        impl fmt::Display for $name {
            fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
                f.write_str(self.as_str())
            }
        }
    };
}

str_enum! {
    /// `mode_runs.state` (03 §4.4).
    RunState {
        Applying => "applying",
        Active => "active",
        Reverting => "reverting",
        Reverted => "reverted",
        RevertFailed => "revert_failed",
        Completed => "completed",
    }
}

str_enum! {
    /// `mode_run_actions.action_type`.
    ActionType {
        CloseApp => "close_app",
        ThrottleApp => "throttle_app",
        SetPowerPlan => "set_power_plan",
        KeepAwake => "keep_awake",
        PauseCloud => "pause_cloud",
        TrimWorkingSet => "trim_working_set",
    }
}

str_enum! {
    /// `mode_run_actions.status`.
    ActionStatus {
        Pending => "pending",
        Done => "done",
        Refused => "refused",
        Failed => "failed",
        Skipped => "skipped",
        Reverted => "reverted",
        RevertFailed => "revert_failed",
    }
}

str_enum! {
    /// `mode_runs.trigger_source`.
    TriggerSource {
        Manual => "manual",
        AlertClick => "alert_click",
        Auto => "auto",
        Schedule => "schedule",
        Remote => "remote",
    }
}

str_enum! {
    /// `mode_preset_items.restore_policy` (F-02.12).
    RestorePolicy {
        Relaunch => "relaunch",
        None => "none",
        Ask => "ask",
    }
}

str_enum! {
    /// `mode_presets.kind`. `optimize` 는 일괄 최적화 내장 모드(R2c) — `modes.save` 로는 만들 수 없다.
    PresetKind {
        Class => "class",
        Record => "record",
        Dev => "dev",
        Custom => "custom",
        Optimize => "optimize",
    }
}

str_enum! {
    /// `mode_preset_items.item_type`.
    ItemType {
        CloseApp => "close_app",
        ThrottleApp => "throttle_app",
    }
}

str_enum! {
    /// `mode_presets.triggers_json` 항목의 `type` (P0 = pressure·process_started, R7 부터 schedule — F-15.1, `param` 문법은
    /// [`super::schedule`]).
    TriggerKind {
        Pressure => "pressure",
        ProcessStarted => "process_started",
        Schedule => "schedule",
    }
}

impl ItemType {
    pub fn action_type(self) -> ActionType {
        match self {
            ItemType::CloseApp => ActionType::CloseApp,
            ItemType::ThrottleApp => ActionType::ThrottleApp,
        }
    }
}

impl RunState {
    /// 적용·되돌리기가 **진행 중**인 상태 (I6 — 한 시점에 하나).
    pub fn is_in_progress(self) -> bool {
        matches!(self, RunState::Applying | RunState::Reverting)
    }

    /// 같은 모드의 새 적용을 막는 상태 (F-02.15 — 기존 run 을 돌려준다).
    pub fn blocks_same_preset(self) -> bool {
        matches!(self, RunState::Applying | RunState::Active)
    }
}

/// `mode_run_actions.reason` 값. 03 §4.3 DDL 주석의 예(timeout, dialog_suspected, access_denied,
/// elevated_process, interrupted) + IF-06 의 `PROTECTED_TARGET` + IF-10 의 `no_window` 에, 엔진이
/// 정확히 구분해야 해서 더한 것(아래 "엔진 추가")이 있다. 화면 문구는 [`reason_ko`].
pub mod reason {
    pub const PROTECTED_TARGET: &str = "PROTECTED_TARGET";
    pub const TIMEOUT: &str = "timeout";
    pub const DIALOG_SUSPECTED: &str = "dialog_suspected";
    pub const ACCESS_DENIED: &str = "access_denied";
    pub const ELEVATED_PROCESS: &str = "elevated_process";
    pub const INTERRUPTED: &str = "interrupted";
    pub const NO_WINDOW: &str = "no_window";
    // 엔진 추가 — 03 DDL 의 reason 은 자유 문자열("예:")이라 값 집합을 고정하지 않는다.
    /// 실행을 시작했다고 기록한 뒤 결과를 적기 전에 중단 — 실제로 실행됐는지 모른다(되돌리기 대상).
    pub const INTERRUPTED_MIDWAY: &str = "interrupted_midway";
    /// 계획 때 대상 프로그램이 실행 중이 아니었다(닫을 것·되돌릴 것 없음).
    pub const NOT_RUNNING: &str = "not_running";
    /// 실행 직전·되돌리기 때 대상이 이미 끝났다(같은 번호라도 생성 시각이 다르면 다른 프로세스).
    pub const TARGET_GONE: &str = "target_gone";
    /// 다시 실행하려는 프로그램이 이미 실행 중 — 두 번 띄우지 않는다(되돌리기 멱등).
    pub const ALREADY_RUNNING: &str = "already_running";
    /// 복원 정책 `none` — 다시 실행하지 않는다.
    pub const RESTORE_NONE: &str = "restore_none";
    /// 복원 정책 `ask` — 화면이 사용자에게 묻는다(엔진은 실행하지 않는다).
    pub const ASK_USER: &str = "ask_user";
    /// 다시 실행할 실행 파일 경로를 모른다.
    pub const NO_EXE_PATH: &str = "no_exe_path";
    /// 실행 전 상태를 읽지 못해 되돌릴 근거가 없다 → 실행하지 않는다(I3).
    pub const BEFORE_UNREADABLE: &str = "before_state_unreadable";
    /// Windows 가 그 밖의 오류로 거절.
    pub const OS_ERROR: &str = "os_error";
    /// 이 경로에서 실행하지 않는 동작(작업 모드 엔진의 `trim_working_set` — ① 은 일괄 최적화 경로만, R2c-T2).
    pub const NOT_SUPPORTED: &str = "not_supported";
    /// 기록된 실행 전 상태가 깨져 있다.
    pub const BAD_BEFORE_STATE: &str = "bad_before_state";
    /// 일괄 최적화 ①: 실행 직전에 그 프로세스가 사용자의 앞 창(또는 그 자식)이었다 — 또는 앞 창을 판정하지 못했다
    /// (판정 실패 = 건드리지 않음). R2c-T2.
    pub const FOREGROUND_WINDOW: &str = "foreground_window";
}

/// 이유 코드 → 쉬운 말 (F-02.17 "항목별 이유", 한국어).
pub fn reason_ko(reason: &str) -> &'static str {
    reason_text(reason).ko
}

/// 이유 코드 → 문구 표 줄(`native_modes.rs` 의 `native.modes.reason.*` — 막대·패널과 같은 줄).
pub fn reason_text(reason: &str) -> crate::i18n::Text {
    use crate::i18n::table::native_modes as n;
    match reason {
        reason::PROTECTED_TARGET => n::R_PROTECTED_TARGET,
        reason::TIMEOUT => n::R_TIMEOUT,
        reason::DIALOG_SUSPECTED => n::R_DIALOG_SUSPECTED,
        reason::ACCESS_DENIED => n::R_ACCESS_DENIED,
        reason::ELEVATED_PROCESS => n::R_ELEVATED_PROCESS,
        reason::INTERRUPTED => n::R_INTERRUPTED,
        reason::NO_WINDOW => n::R_NO_WINDOW,
        reason::INTERRUPTED_MIDWAY => n::R_INTERRUPTED_MIDWAY,
        reason::NOT_RUNNING => n::R_NOT_RUNNING,
        reason::TARGET_GONE => n::R_TARGET_GONE,
        reason::ALREADY_RUNNING => n::R_ALREADY_RUNNING,
        reason::RESTORE_NONE => n::R_RESTORE_NONE,
        reason::ASK_USER => n::R_ASK_USER,
        reason::NO_EXE_PATH => n::R_NO_EXE_PATH,
        reason::BEFORE_UNREADABLE => n::R_BEFORE_UNREADABLE,
        reason::NOT_SUPPORTED => n::R_NOT_SUPPORTED,
        reason::BAD_BEFORE_STATE => n::R_BAD_BEFORE_STATE,
        reason::FOREGROUND_WINDOW => n::R_FOREGROUND_WINDOW,
        _ => n::R_OTHER,
    }
}

/// 트리거 한 개 (`triggers_json` 항목).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Trigger {
    pub kind: TriggerKind,
    /// `process_started` 이면 실행 파일 이름, `schedule` 이면 예약 문자열(`days=1,3,5;at=10:00;before=10`). `pressure` 는 없음.
    pub param: Option<String>,
}

impl Trigger {
    /// 예약 트리거(정규형 `param`).
    pub fn schedule(s: &super::schedule::Schedule) -> Trigger {
        Trigger { kind: TriggerKind::Schedule, param: Some(s.to_param()) }
    }
}

/// `mode_preset_items` 행.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PresetItem {
    pub id: i64,
    pub seq: i64,
    pub item_type: ItemType,
    pub exe_name: String,
    pub display_name: Option<String>,
    pub exe_path: Option<String>,
    pub custom_args: Option<String>,
    pub restore_policy: RestorePolicy,
    pub close_timeout_ms: u32,
    pub enabled: bool,
}

/// `mode_presets` 행 + 항목.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Preset {
    pub id: i64,
    pub name: String,
    pub kind: PresetKind,
    pub enabled: bool,
    pub triggers: Vec<Trigger>,
    pub auto_apply: bool,
    pub countdown_sec: u32,
    pub power_plan_guid: Option<String>,
    pub keep_awake: bool,
    pub pause_cloud: bool,
    pub created_at_ms: i64,
    pub updated_at_ms: i64,
    pub items: Vec<PresetItem>,
}

/// `mode_runs` 행.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Run {
    pub id: i64,
    pub preset_id: Option<i64>,
    pub preset_name: String,
    pub trigger_source: TriggerSource,
    pub requested_by_device_id: Option<String>,
    pub auto_applied: bool,
    pub state: RunState,
    pub started_at_ms: i64,
    pub applied_at_ms: Option<i64>,
    pub reverted_at_ms: Option<i64>,
    pub recovered_at_ms: Option<i64>,
    pub commit_before_bytes: Option<i64>,
    pub commit_after_bytes: Option<i64>,
    pub avail_phys_before_bytes: Option<i64>,
    pub avail_phys_after_bytes: Option<i64>,
    pub refused_count: i64,
    pub failed_count: i64,
    pub note: Option<String>,
}

/// `mode_run_actions` 행.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RunAction {
    pub id: i64,
    pub run_id: i64,
    pub seq: i64,
    pub action_type: ActionType,
    pub target: String,
    pub before_state_json: String,
    pub after_state_json: Option<String>,
    pub status: ActionStatus,
    pub reason: Option<String>,
    pub commit_freed_bytes: Option<i64>,
    pub executed_at_ms: Option<i64>,
    pub reverted_at_ms: Option<i64>,
}

impl RunAction {
    /// 되돌리기 대상인가 (I4): 완료(`done`), 실행 여부를 모르는 중단(`failed`+`interrupted_midway`),
    /// 지난번 복원 실패(`revert_failed` — 다시 시도). 이미 `reverted` 인 행·거부·건너뜀은 아니다.
    pub fn needs_revert(&self) -> bool {
        match self.status {
            ActionStatus::Done | ActionStatus::RevertFailed => true,
            ActionStatus::Failed => self.reason.as_deref() == Some(reason::INTERRUPTED_MIDWAY),
            _ => false,
        }
    }
}
