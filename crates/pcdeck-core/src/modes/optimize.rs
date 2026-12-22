//! 일괄 최적화 — 두 단계 버튼 (03 F-18.1~F-18.10, IF-06 `optimize_preview`·`optimize_apply`, R2c-T2).
//!
//! | 단계 | 하는 일 | 엔진 쪽 | 되돌리기 |
//! |---|---|---|---|
//! | ① `trim` | 앱을 닫지 않고 백그라운드 프로그램의 작업 집합을 내보낸다 | `engine/optimize_trim*.rs` | 없음 — 실행은 `completed` 로 끝난다 |
//! | ② `close` | 사용자가 미리 고른 무거운 앱에 정상 종료 요청 | `engine/optimize_close.rs` → 작업 모드 `apply` 재사용 | 작업 모드 `revert` 그대로 |
//!
//! 기준 상태로 되돌리기(F-18.11~F-18.14, R-048)는 이 둘을 이어 쓴다 — 기준에 없는 프로그램을 골라 ② 의 길로 닫고 ① 을 한다.
//! 값 = [`baseline`], 엔진 = `engine/optimize_baseline.rs`.
//!
//! 이 파일·하위 파일은 OS 를 바꾸지 않는다: [`text`] = 03 원문 문구 상수(화면이 이 상수를 쓴다), [`target`] = ① 의 대상
//! 고르기(읽기만), [`handler`] = IF-09 `optimize.*` 명령 처리. 결과 값의 모양은 이 파일에 있다.
//!
//! # 지키는 것
//! - **수동 전용**(F-18.9): 실행은 화면 명령 `optimize.apply` + 미리보기 토큰 한 길뿐이다. 엔진의 진입 함수는 요청자가
//!   화면에서 직접 누른 사용자(`Requester::user()`)가 아니면 거부한다(`ModeError::ManualOnly`) — 자동 적용·알림 버튼·
//!   원격·일정 요청자는 들어오지 못한다. 작업 모드의 `apply`·트리거 판정은 `optimize` 모드를 거부·무시한다.
//! - **보호**(I7): ① 은 `ProtectAction::TrimWorkingSet` 으로 계획 때·실행 직전 두 번 판정한다(소리를 내는 중 갈래 포함,
//!   보호 대상의 부모·자식도 제외). 실행 직전 판정의 증서가 묶인 대상만 `ModeOs::trim_cleared` 에 들어간다.
//! - **기록 후 실행**(I1): ①·② 모두 `mode_runs` + 모든 `mode_run_actions`(`before_state_json`) 를 먼저 쓴다.
//! - **회의·녹화 중**(F-18.10): 경고 상태는 미리보기·적용마다 새로 판정한다(래치 없음). [수업]·[녹화] 가 `active` 인
//!   동안 ① 은 비활성이고 그 모드를 되돌리면 다음 미리보기에서 바로 다시 쓸 수 있다.

pub mod baseline;
pub mod handler;
pub mod target;
pub mod text;

use super::engine::{ApplyOutcome, Candidate, RunView};
use super::plan::Plan;
use super::types::PresetItem;
pub use baseline::{
    Baseline, BaselineApplied, BaselineLine, BaselinePreview, BaselineSkipped, BaselineSummary, TrimPart, TrimSkip,
};
pub use target::{Excluded, TrimPlan, TrimRefusal, TrimTarget};

/// 단계 (IF-06 `step`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Step {
    /// ① 작업 집합 줄이기
    Trim,
    /// ② 미리 고른 무거운 앱 닫기
    Close,
}

impl Step {
    pub fn as_str(self) -> &'static str {
        match self {
            Step::Trim => "trim",
            Step::Close => "close",
        }
    }

    pub fn parse(s: &str) -> Option<Step> {
        match s {
            "trim" => Some(Step::Trim),
            "close" => Some(Step::Close),
            _ => None,
        }
    }
}

/// 지금의 메모리(공통 표시 — 커밋 차지·가용·전체). 읽지 못한 값은 `None`.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct MemoryNow {
    pub commit_bytes: Option<i64>,
    pub avail_phys_bytes: Option<i64>,
    pub total_phys_bytes: Option<i64>,
}

impl MemoryNow {
    /// 화면의 "사용 중 메모리" = 전체 − 가용.
    pub fn in_use_bytes(&self) -> Option<i64> {
        Some(self.total_phys_bytes? - self.avail_phys_bytes?)
    }
}

/// ① 을 지금 쓸 수 없는 이유.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum TrimBlock {
    /// [수업]·[녹화] 모드가 `active` (F-18.10) — 그 모드 이름
    ModeActive(String),
}

impl TrimBlock {
    pub fn code(&self) -> &'static str {
        match self {
            TrimBlock::ModeActive(_) => "mode_active",
        }
    }

    pub fn message_ko(&self) -> String {
        self.msg().render(crate::i18n::Lang::Ko)
    }

    /// 사람용 문구(문구 표 키 + 인자).
    pub fn msg(&self) -> crate::i18n::Msg {
        match self {
            TrimBlock::ModeActive(name) => crate::i18n::Msg::new(crate::i18n::table::native_optimize::BLOCKED_BY_MODE.key).with("name", name.clone()),
        }
    }
}

/// ① 미리보기 (F-18.1 ① — DB 에 아무것도 쓰지 않는다).
#[derive(Clone, Debug, PartialEq)]
pub struct TrimPreview {
    pub plan: TrimPlan,
    /// F-18.10 — 회의·녹화 이름 실행 중 / 행동 보호 프로세스 있음 / 판정 실패. 참이면 적용에 `confirm_meeting` 필요
    pub meeting_warning: bool,
    /// 지금 ① 을 쓸 수 없으면 그 이유(이때 토큰 없음)
    pub blocked: Option<TrimBlock>,
    /// [① 실행] 에 함께 보낼 확인 토큰(5분, 한 번)
    pub token: Option<String>,
    pub memory: MemoryNow,
}

/// ② 미리보기의 한 줄 — 사용자가 고른 프로그램.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CloseLine {
    pub exe_name: String,
    pub label: String,
    /// 지금 그 이름의 프로세스 커밋 합(실행 중일 때만)
    pub commit_bytes: Option<i64>,
    /// 이번에 닫기 요청을 보낼 것인가
    pub will_close: bool,
    /// 건너뛰는 이유 코드(`types::reason` — 보호면 `PROTECTED_TARGET`, 실행 중 아님 `not_running` 등)
    pub reason: Option<&'static str>,
    /// 보호 근거(`protect::ProtectReason::code`)
    pub protect_label: Option<&'static str>,
}

/// ② 미리보기 (F-18.1 ② — DB 에 아무것도 쓰지 않는다. 내장 모드가 없으면 빈 상태로 만든다).
#[derive(Clone, Debug, PartialEq)]
pub struct ClosePreview {
    pub preset_id: i64,
    pub lines: Vec<CloseLine>,
    /// 예상 확보 커밋 = 닫기 요청을 보낼 프로그램들의 지금 커밋 합
    pub expected_freed_commit_bytes: i64,
    /// 고른 프로그램이 없다 — ② 버튼 비활성 + [`text::EMPTY_LIST`] (F-18.8). 이때 토큰 없음
    pub empty: bool,
    pub token: Option<String>,
    pub memory: MemoryNow,
}

impl ClosePreview {
    pub(crate) fn from_plan(preset_id: i64, plan: &Plan, token: Option<String>, memory: MemoryNow) -> ClosePreview {
        let lines: Vec<CloseLine> = plan
            .actions
            .iter()
            .map(|a| CloseLine {
                exe_name: a.target.clone(),
                label: a.label.clone(),
                commit_bytes: a.commit_bytes,
                will_close: a.status == super::types::ActionStatus::Pending,
                reason: a.reason,
                protect_label: a.protect_label,
            })
            .collect();
        ClosePreview {
            preset_id,
            empty: lines.is_empty(),
            expected_freed_commit_bytes: plan.expected_freed_commit(),
            lines,
            token,
            memory,
        }
    }
}

/// 미리보기 결과.
#[derive(Clone, Debug, PartialEq)]
pub enum OptimizePreview {
    Trim(TrimPreview),
    Close(ClosePreview),
}

/// 실행 결과 (IF-06 `{run_id, state}` — ① `completed`, ② `active`).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct OptimizeApplied {
    pub step: Step,
    pub outcome: ApplyOutcome,
    /// ① 만: 5분 뒤 값을 채울 시각(`applied_at_ms + optimize_trim_recheck_sec`). 화면 쪽 워커가 이 시각에
    /// `Engine::optimize_trim_recheck` 를 부른다.
    pub recheck_due_at_ms: Option<i64>,
}

/// ② 목록 고르기 화면 (F-18.8) — 저장된 목록 + 실행 중인 프로그램(커밋 순). 미리 체크하는 값은 없다: 후보의
/// `in_list` 는 사용자가 **이미 저장한** 항목인지일 뿐이다.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct HeavyList {
    pub preset_id: i64,
    pub items: Vec<PresetItem>,
    pub candidates: Vec<Candidate>,
}

/// 보호 목록 화면 (F-18.2) — 내장 표는 코드 상수(`protect::table`)에서, 사용자 추가는 설정에서.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ProtectedList {
    pub user_names: Vec<String>,
    /// 설정 `protected_extra_json` 을 읽지 못함(그동안 판정은 모두 보호 — fail-closed)
    pub user_list_error: bool,
}

/// 일괄 최적화 실행 기록 한 줄(①·②) — ① 은 5분 뒤 값이 붙는다(F-18.7).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct OptimizeRun {
    pub step: Step,
    pub view: RunView,
    pub avail_phys_recheck_bytes: Option<i64>,
}
