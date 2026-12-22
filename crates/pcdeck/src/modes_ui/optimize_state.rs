//! 일괄 최적화 카드의 상태 (`ModeUi::optimize`, R2c-T3a) — 카드가 지금 어느 단계인지와 받은 미리보기 두 쪽.
//! 흐름은 [`super::optimize`](열기·버튼·실행 요청)와 [`super::optimize_result`](결과·5분 뒤 값)가 이 값을 바꾼다.
//! (R2c-T4 A3: `optimize.rs` 에서 책임 단위로 나눔 — 동작 변화 없음)

use super::optimize_baseline_model::{BaselineResult, BaselineUi};
use super::optimize_model::{self as om, ResultView, Section};
use pcdeck_core::modes::optimize::{ClosePreview, Step, TrimPreview};

/// 카드가 지금 보이는 단계.
#[derive(Clone, Debug, PartialEq)]
pub enum OptPhase {
    Preview,
    /// F-18.10 — 한 번 더 확인
    ConfirmMeeting,
    Running(Step),
    Result(Box<ResultView>),
    /// 기준 덮어쓰기 확인 (R-048 — 아래 넷은 `optimize_baseline`)
    BaselineReplace,
    BaselinePreview,
    BaselineRunning,
    BaselineResult(Box<BaselineResult>),
}

/// 일괄 최적화 카드 상태 (`ModeUi::optimize`). 카드 창 자체는 작업 모드 미리보기 자리(`CardKind::Preview`)를 쓴다.
#[derive(Clone, Debug, PartialEq)]
pub struct OptimizeCtx {
    pub generation: u64,
    pub phase: OptPhase,
    pub trim: Section<TrimPreview>,
    pub close: Section<ClosePreview>,
    /// 직전 실행 시도의 오류(다시 판정한 미리보기와 함께 보인다)
    pub note: Option<String>,
    /// 기준 상태로 되돌리기 (R-048)
    pub baseline: BaselineUi,
}

impl OptimizeCtx {
    /// 새 카드 상태(미리보기 두 쪽은 아직 받는 중).
    pub fn new(generation: u64, phase: OptPhase, note: Option<String>) -> OptimizeCtx {
        OptimizeCtx { generation, phase, trim: None, close: None, note, baseline: BaselineUi::default() }
    }

    /// 기록용 한 줄 (`mode dump`).
    pub fn describe(&self) -> String {
        let trim = match &self.trim {
            None => "loading".to_owned(),
            Some(Err(e)) => format!("error({e})"),
            Some(Ok(p)) => format!(
                "targets={} ws={} refused={} meeting_warning={} blocked={:?} token={} button={:?}",
                p.plan.targets.len(),
                p.plan.working_set_total(),
                p.plan.refused.len(),
                p.meeting_warning,
                p.blocked.as_ref().map(|b| b.code()),
                p.token.is_some(),
                om::trim_button(p)
            ),
        };
        let close = match &self.close {
            None => "loading".to_owned(),
            Some(Err(e)) => format!("error({e})"),
            Some(Ok(p)) => format!(
                "preset={} empty={} lines={:?} freed={} token={} enabled={}",
                p.preset_id,
                p.empty,
                p.lines.iter().map(|l| format!("{}:{}", l.exe_name, l.will_close)).collect::<Vec<_>>(),
                p.expected_freed_commit_bytes,
                p.token.is_some(),
                om::close_enabled(p)
            ),
        };
        let phase = match &self.phase {
            OptPhase::Result(v) => format!("Result(step={} run={} recheck={:?})", v.applied.step.as_str(), v.applied.outcome.run_id, v.recheck),
            OptPhase::BaselineResult(v) => format!("BaselineResult(run={} trim={:?} recheck={:?})", v.applied.close.run_id, v.applied.trim, v.recheck),
            p => format!("{p:?}"),
        };
        format!("generation={} phase={phase} trim=[{trim}] close=[{close}] note={:?} baseline=[{}]", self.generation, self.note, self.baseline.describe())
    }
}
