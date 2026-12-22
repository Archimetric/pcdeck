//! 엔진의 오류·요청자·결과 타입 (IF-06 의 입력·출력 모양). 동작 코드는 없다.

use super::super::os::{ActFail, PowerPlan};
use super::super::plan::Plan;
use super::super::summary::{ResultSummary, SummaryItem};
use super::super::types::*;
use crate::error::{CoreError, ErrorCode};
use crate::event_log::{self, Actor};
use std::fmt;

/// IF-06 의 오류. 화면에는 [`ModeError::to_core_error`] 로 03 §5.1 코드에 맞춰 보낸다.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ModeError {
    PresetNotFound,
    PresetDisabled,
    PresetEmpty,
    EngineBusy,
    RunNotFound,
    PreviewExpired,
    /// 그 상태에서는 할 수 없는 일
    InvalidState(&'static str),
    /// 입력 거부(모드 저장 검사 등) — 사용자에게 보일 문구
    Invalid(crate::i18n::Msg),
    /// 시험 주입 지점에서 멈춤(운영 경로에는 없음)
    Interrupted,
    /// 일괄 최적화는 화면에서 직접 누른 사용자만 실행한다(F-18.9 — 자동·알림·원격·일정 요청자 거부)
    ManualOnly,
    /// 일괄 최적화 ①: 회의·녹화 중(또는 판정 실패)인데 한 번 더 확인(`confirm_meeting`)이 없다(F-18.10)
    MeetingConfirmRequired,
    /// 일괄 최적화 ①: [수업]·[녹화] 가 켜져 있어 지금은 쓸 수 없다(F-18.10) — 그 모드 이름
    TrimBlocked(String),
    /// 일괄 최적화 ①: 지금 줄일 수 있는 프로그램이 없다
    NothingToTrim,
    /// 일괄 최적화 ②: 고른 프로그램이 없다(F-18.8)
    HeavyListEmpty,
    /// 기준 상태로: 저장된 기준이 없다(깨진 값 포함)
    NoBaseline,
    /// 기준 저장: 이미 기준이 있는데 바꾸겠다는 확인(`replace`)이 없다
    BaselineExists,
    /// 기준 상태로: 미리보기가 닫을 수 있다고 보여 준 이름이 아니다(또는 고른 것이 없다)
    NotOffered,
    /// 기준 상태로: 고른 프로그램 중 지금 닫을 것이 없다(그 사이 끝났거나 보호됨)
    NothingToClose,
    Os(ActFail),
    Db(String),
}

impl ModeError {
    /// IF-06 표의 오류 이름(03 §5.7).
    pub fn if06_code(&self) -> &'static str {
        match self {
            ModeError::PresetNotFound => "PRESET_NOT_FOUND",
            ModeError::PresetDisabled => "PRESET_DISABLED",
            ModeError::PresetEmpty => "PRESET_EMPTY",
            ModeError::EngineBusy => "ENGINE_BUSY",
            ModeError::RunNotFound => "RUN_NOT_FOUND",
            ModeError::PreviewExpired => "PREVIEW_EXPIRED",
            ModeError::InvalidState(_) => "INVALID_STATE",
            ModeError::Invalid(_) => "INVALID_PRESET",
            ModeError::Interrupted => "INTERRUPTED",
            ModeError::ManualOnly => "MANUAL_ONLY",
            ModeError::MeetingConfirmRequired => "MEETING_CONFIRM_REQUIRED",
            ModeError::TrimBlocked(_) => "TRIM_BLOCKED",
            ModeError::NothingToTrim => "NOTHING_TO_TRIM",
            ModeError::HeavyListEmpty => "PRESET_EMPTY",
            ModeError::NoBaseline => "NO_BASELINE",
            ModeError::BaselineExists => "BASELINE_EXISTS",
            ModeError::NotOffered => "NOT_OFFERED",
            ModeError::NothingToClose => "NOTHING_TO_CLOSE",
            ModeError::Os(_) => "OS_ERROR",
            ModeError::Db(_) => "DB_ERROR",
        }
    }

    /// 03 §5.1 공통 코드로 옮긴다(IF-06 의 이름은 §5.1 표에 없어 가장 가까운 코드 + 문구).
    pub fn to_core_error(&self) -> CoreError {
        match self {
            ModeError::PresetNotFound => CoreError::invalid_text("modes.err.no_preset"),
            ModeError::PresetDisabled => CoreError::invalid_text("modes.err.disabled"),
            ModeError::PresetEmpty => CoreError::invalid_text("modes.err.empty"),
            ModeError::EngineBusy => CoreError::text(ErrorCode::Busy, "modes.err.engine_busy"),
            ModeError::RunNotFound => CoreError::invalid_text("modes.err.no_run"),
            ModeError::PreviewExpired => CoreError::new(ErrorCode::PreviewExpired),
            ModeError::InvalidState(key) => CoreError::invalid_text(key),
            ModeError::Invalid(m) => CoreError::invalid_msg(m.clone()),
            ModeError::ManualOnly => CoreError::invalid_text("modes.err.optimize_manual_only"),
            ModeError::MeetingConfirmRequired => CoreError::invalid_msg(
                crate::i18n::Msg::new("modes.err.meeting_confirm")
                    .with_key("warning", crate::i18n::table::native_optimize::MEETING_WARNING.key),
            ),
            ModeError::TrimBlocked(name) => CoreError::invalid_msg(
                crate::i18n::Msg::new(crate::i18n::table::native_optimize::BLOCKED_BY_MODE.key).with("name", name.clone()),
            ),
            ModeError::NothingToTrim => CoreError::invalid_text("modes.err.nothing_to_trim"),
            ModeError::HeavyListEmpty => CoreError::invalid_text(crate::i18n::table::native_optimize::EMPTY_LIST.key),
            ModeError::NoBaseline => CoreError::invalid_text("modes.err.no_baseline"),
            ModeError::BaselineExists => CoreError::invalid_text("modes.err.baseline_exists"),
            ModeError::NotOffered => CoreError::invalid_text("modes.err.not_offered"),
            ModeError::NothingToClose => CoreError::invalid_text("modes.err.nothing_to_close"),
            ModeError::Interrupted | ModeError::Os(_) | ModeError::Db(_) => CoreError::new(ErrorCode::Internal),
        }
    }
}

impl fmt::Display for ModeError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}: {}", self.if06_code(), self.to_core_error().message_ko)
    }
}

impl std::error::Error for ModeError {}

impl From<rusqlite::Error> for ModeError {
    fn from(e: rusqlite::Error) -> Self {
        ModeError::Db(e.to_string())
    }
}

impl From<event_log::EventLogError> for ModeError {
    fn from(e: event_log::EventLogError) -> Self {
        ModeError::Db(e.to_string())
    }
}

impl From<ActFail> for ModeError {
    fn from(e: ActFail) -> Self {
        ModeError::Os(e)
    }
}

/// 누가 무엇으로 요청했나 (F-00.13 행위자 필수).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Requester {
    pub actor: Actor,
    pub trigger: TriggerSource,
    /// `actor = Remote` 일 때 요청 기기 (R5)
    pub device_id: Option<String>,
}

impl Requester {
    /// 사용자가 화면에서 누름
    pub fn user() -> Requester {
        Requester { actor: Actor::User, trigger: TriggerSource::Manual, device_id: None }
    }

    /// 알림의 모드 버튼을 누름
    pub fn alert_click() -> Requester {
        Requester { actor: Actor::User, trigger: TriggerSource::AlertClick, device_id: None }
    }

    /// `auto_apply` 카운트다운이 끝나 자동 적용(F-02.14)
    pub fn auto() -> Requester {
        Requester { actor: Actor::Auto, trigger: TriggerSource::Auto, device_id: None }
    }

    /// 미리보기 확인 토큰이 필요한가 — 사람이 누르는 적용(수동·알림)만. 자동 적용은 카운트다운이 확인이다.
    pub(super) fn needs_token(&self) -> bool {
        matches!(self.trigger, TriggerSource::Manual | TriggerSource::AlertClick)
    }
}

/// 미리보기 결과 (F-02.3). DB 에 아무것도 쓰지 않는다.
#[derive(Clone, Debug, PartialEq)]
pub struct Preview {
    pub plan: Plan,
    /// [적용] 에 함께 보내야 하는 확인 토큰(5분, 한 번)
    pub token: String,
    pub commit_now: Option<i64>,
    pub avail_now: Option<i64>,
    pub warnings: Vec<&'static str>,
}

/// 적용 결과.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ApplyOutcome {
    pub run_id: i64,
    pub state: RunState,
    /// 같은 모드의 실행이 이미 있어 그것을 돌려줬다(F-02.15)
    pub existing: bool,
    pub summary: ResultSummary,
    pub commit_before: Option<i64>,
    pub commit_after: Option<i64>,
    pub avail_before: Option<i64>,
    pub avail_after: Option<i64>,
}

/// 되돌리기 결과 (IF-06 `{state, leftover}`).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RevertOutcome {
    pub run_id: i64,
    pub state: RunState,
    /// 이미 끝난 되돌리기라 아무것도 하지 않았다(AC-07 두 번째 누름)
    pub already: bool,
    /// 지금 다른 요청이 되돌리는 중이라 아무것도 하지 않았다
    pub in_progress: bool,
    pub summary: ResultSummary,
    /// 복원하지 못해 사용자가 직접 확인할 항목(`revert_failed`)
    pub leftover: Vec<SummaryItem>,
}

/// 시작 시 복구 안내 한 건 (F-02.13 "진행 중이던 모드가 있습니다").
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RecoveryItem {
    pub run_id: i64,
    pub preset_id: Option<i64>,
    pub preset_name: String,
    /// 발견한 상태(applying·active·reverting)
    pub found_state: RunState,
    pub started_at_ms: i64,
    /// 완료돼 되돌릴 수 있는 동작 수
    pub done_count: u32,
    /// 복구가 `skipped`(interrupted)로 마감한 동작 수
    pub interrupted_count: u32,
    /// 실행 여부를 모르는 동작 수(되돌리기에 포함)
    pub uncertain_count: u32,
    /// [그대로 두기] 를 보여도 되는가 — reverting 은 이어서 되돌리기만
    pub can_keep: bool,
}

/// 실행 기록 보기 (`modes.runs`).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RunView {
    pub run: Run,
    pub apply: ResultSummary,
    /// 되돌리기를 시작한 실행만
    pub revert: Option<ResultSummary>,
}

/// 전원 계획 목록 (`modes.power_plans`, R2-T3c). F-02.8·03 §0: 계획이 2개 이상일 때만 고를 수 있다.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PowerPlans {
    pub plans: Vec<PowerPlan>,
}

impl PowerPlans {
    /// 편집 화면에 선택칸을 보일까 — 이 PC 의 계획이 2개 이상일 때만(엔진도 그때만 바꾼다, `plan::build`).
    pub fn selectable(&self) -> bool {
        self.plans.len() >= 2
    }

    /// 고를 수 없을 때 화면 안내(고를 수 있으면 `None`, 한국어).
    pub fn message_ko(&self) -> Option<&'static str> {
        self.message_text().map(|t| t.ko)
    }

    /// 고를 수 없을 때 화면 안내의 표 줄.
    pub fn message_text(&self) -> Option<crate::i18n::Text> {
        use crate::i18n::table::resp_modes as m;
        match self.plans.len() {
            0 => Some(m::POWER_UNREADABLE),
            1 => Some(m::POWER_SINGLE),
            _ => None,
        }
    }
}

/// 모드 편집 화면의 후보 한 줄 (F-02.1·F-02.18 — 커밋 순, 미리 체크 없음).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Candidate {
    pub exe_name: String,
    pub process_count: u32,
    pub commit_bytes: i64,
    /// 보호 근거 — 있으면 고를 수 없다(이유를 보여 준다)
    pub protected: Option<&'static str>,
}
