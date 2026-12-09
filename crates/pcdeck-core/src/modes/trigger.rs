//! 트리거 판정 입력 (F-02.14·F-02.16) — 순수 함수. 알림 만들기·카운트다운 화면은 R2-T3 이 하고, 엔진은
//! "이 사건에 이 모드는 무엇을 해야 하나" 만 답한다. P0 의 트리거는 `pressure`(압박 알림)와
//! `process_started`(지정 프로그램 시작) 둘이고, R7(F-15.1, SPEC-R7 S3)부터 `schedule`(예약)이 더해졌다 — 예약도
//! **같은 판정 함수**([`decide_apply`])를 탄다: 알림만, 그 모드가 `auto_apply` 면 기존 카운트다운. 새 자동 전환 동작은 없다.
//! 예약 사건은 [`super::schedule::ScheduleTracker::poll`] 이 낸 [`Fired`] 를 [`TriggerEvent::Schedule`] 로 넘긴다.

use super::schedule::{self, Fired};
use super::types::*;

/// 트리거가 될 수 있는 사건.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TriggerEvent<'a> {
    /// `pressure_commit` 알림이 새로 열림(F-01.5)
    PressureAlert,
    /// 실행 파일이 새로 시작됨
    ProcessStarted(&'a str),
    /// 실행 파일이 끝남(F-02.16 — 그 프로그램 시작으로 적용된 모드의 해제 제안)
    ProcessEnded(&'a str),
    /// 예약 알림 시각이 됨(F-15.1, R7 S3) — 그 예약을 가진 **그 모드 하나**에만 해당한다
    Schedule(&'a Fired),
}

/// 이 모드가 할 일.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TriggerDecision {
    /// 해당 없음
    Ignore,
    /// 알림만 낸다(적용·해제 버튼은 사용자가 누름) — `auto_apply = 0`
    NotifyOnly,
    /// `countdown_sec` 카운트다운 뒤 자동 실행, 그동안 [취소] 가능 — `auto_apply = 1`
    Countdown { sec: u32 },
}

fn matches(preset: &Preset, ev: TriggerEvent<'_>) -> bool {
    preset.triggers.iter().any(|t| match (t.kind, ev) {
        (TriggerKind::Pressure, TriggerEvent::PressureAlert) => true,
        (TriggerKind::ProcessStarted, TriggerEvent::ProcessStarted(exe) | TriggerEvent::ProcessEnded(exe)) => {
            t.param.as_deref().is_some_and(|p| p.eq_ignore_ascii_case(exe))
        }
        (TriggerKind::Schedule, TriggerEvent::Schedule(f)) => {
            preset.id == f.preset_id && t.param.as_deref().and_then(|p| schedule::parse(p).ok()) == Some(f.schedule)
        }
        _ => false,
    })
}

/// 이 사건으로 **자동 적용**(카운트다운 끝)할 때 `mode_runs.trigger_source`·`countdown_cancelled.trigger_source` 에 적을 값:
/// 예약이면 `schedule`, 그 밖(압박·프로그램 시작)은 `auto`. 화면은 `Requester { actor: Actor::Auto, trigger: 이 값, .. }` 로
/// 엔진을 부른다(사람이 [켜기]를 눌러 여는 미리보기는 언제나 `alert_click`).
pub fn auto_source(ev: TriggerEvent<'_>) -> TriggerSource {
    match ev {
        TriggerEvent::Schedule(_) => TriggerSource::Schedule,
        _ => TriggerSource::Auto,
    }
}

fn by_auto(preset: &Preset) -> TriggerDecision {
    if preset.auto_apply { TriggerDecision::Countdown { sec: preset.countdown_sec } } else { TriggerDecision::NotifyOnly }
}

/// 적용 쪽 판단 (F-02.14). `active_state` = 그 모드의 지금 실행 상태(있으면) — 이미 applying·active 면 무시.
pub fn decide_apply(preset: &Preset, ev: TriggerEvent<'_>, active_state: Option<RunState>) -> TriggerDecision {
    if !preset.enabled || preset.kind == PresetKind::Optimize {
        return TriggerDecision::Ignore; // 일괄 최적화는 수동 전용(F-18.9)
    }
    if matches!(ev, TriggerEvent::ProcessEnded(_)) || !matches(preset, ev) {
        return TriggerDecision::Ignore;
    }
    if active_state.is_some_and(RunState::blocks_same_preset) {
        return TriggerDecision::Ignore;
    }
    by_auto(preset)
}

/// 해제 쪽 판단 (F-02.16): 그 프로그램 시작 트리거로 적용된(`trigger_source = auto` 이거나 알림에서 누른)
/// active 실행이 있고 그 프로그램이 끝났으면 "모드를 해제할까요?" — 자동 해제는 `auto_apply = 1` 일 때만.
pub fn decide_release(preset: &Preset, ended_exe: &str, run: &Run) -> TriggerDecision {
    if run.state != RunState::Active || run.preset_id != Some(preset.id) {
        return TriggerDecision::Ignore;
    }
    if !matches!(run.trigger_source, TriggerSource::Auto | TriggerSource::AlertClick) {
        return TriggerDecision::Ignore;
    }
    let started_by_process = preset.triggers.iter().any(|t| {
        t.kind == TriggerKind::ProcessStarted && t.param.as_deref().is_some_and(|p| p.eq_ignore_ascii_case(ended_exe))
    });
    if !started_by_process {
        return TriggerDecision::Ignore;
    }
    by_auto(preset)
}
