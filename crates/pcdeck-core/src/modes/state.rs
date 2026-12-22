//! `mode_runs.state` 상태 머신 (03 §4.4) — 순수 함수. 엔진은 상태를 바꿀 때 반드시 [`next`] 를 거친다.
//!
//! ```text
//! [*] → applying ─Finish──────────→ active ─StartRevert─→ reverting ─RevertAllOk──→ reverted
//!          │ └FinishNoRevert→ completed      ↑RecoveryKeep    │  ↑ResumeRevert        ↑MarkResolved
//!          │                                  (active→active)  └RevertSomeFailed→ revert_failed
//!          │            (active ─Replace→ completed: 다음 기준 상태 실행이 자리를 넘겨받음, R-048)
//!          ├RecoveryKeep → active                                   └StartRevert(다시 시도)→ reverting
//!          └RecoveryRevert → reverting
//! ```
//!
//! 막힌 상태 없음(차단 래치 playbook): `revert_failed` 에서 나가는 화살표가 둘(다시 시도·완료로 표시)이고,
//! `applying`·`reverting` 은 시작 시 복구가 받는다. `reverted`·`completed` 는 끝 상태다.

use super::types::RunState;

/// 상태를 바꾸는 사건.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Transition {
    /// 모든 계획 동작을 처리함(거부·실패가 있어도) — F-02.10
    Finish,
    /// 되돌릴 동작이 없는 실행이 끝남(일괄 최적화 ①, R2c)
    FinishNoRevert,
    /// [되돌리기] (active) 또는 [다시 시도] (revert_failed)
    StartRevert,
    /// 시작 시 중단된 applying·active 를 발견하고 사용자가 [되돌리기] 를 고름
    RecoveryRevert,
    /// 시작 시 중단된 reverting 을 이어서 진행
    ResumeRevert,
    /// 시작 시 중단된 applying·active 를 발견하고 사용자가 [그대로 두기] 를 고름
    RecoveryKeep,
    /// 되돌릴 동작이 모두 복원됨
    RevertAllOk,
    /// 일부 복원 실패
    RevertSomeFailed,
    /// 적용 중(`active`)인 일괄 최적화 닫기 실행을, 새 기준 상태 실행이 기록되는 순간 끝낸다(F-18.14) — 닫은 앱은 다시 열지
    /// 않고, [되돌리기] 는 새 실행 것이 된다
    Replace,
    /// revert_failed 목록을 보고 직접 처리한 뒤 [완료로 표시]
    MarkResolved,
}

/// 허용된 전이면 다음 상태, 아니면 `None`.
pub fn next(from: RunState, t: Transition) -> Option<RunState> {
    use RunState::*;
    use Transition::*;
    match (from, t) {
        (Applying, Finish) => Some(Active),
        (Applying, FinishNoRevert) => Some(Completed),
        (Applying, RecoveryKeep) => Some(Active),
        (Applying, RecoveryRevert) => Some(Reverting),
        (Active, StartRevert) => Some(Reverting),
        (Active, RecoveryRevert) => Some(Reverting),
        (Active, RecoveryKeep) => Some(Active),
        (Active, Replace) => Some(Completed),
        (Reverting, ResumeRevert) => Some(Reverting),
        (Reverting, RevertAllOk) => Some(Reverted),
        (Reverting, RevertSomeFailed) => Some(RevertFailed),
        (RevertFailed, StartRevert) => Some(Reverting),
        (RevertFailed, MarkResolved) => Some(Reverted),
        _ => None,
    }
}

/// 끝 상태(나가는 화살표 없음 — 정상 종료).
pub fn is_terminal(s: RunState) -> bool {
    matches!(s, RunState::Reverted | RunState::Completed)
}

#[cfg(test)]
mod tests {
    use super::*;

    const ALL_T: [Transition; 10] = [
        Transition::Finish,
        Transition::FinishNoRevert,
        Transition::StartRevert,
        Transition::RecoveryRevert,
        Transition::ResumeRevert,
        Transition::RecoveryKeep,
        Transition::Replace,
        Transition::RevertAllOk,
        Transition::RevertSomeFailed,
        Transition::MarkResolved,
    ];

    #[test]
    fn every_non_terminal_state_has_an_exit() {
        for s in RunState::ALL {
            let exits: Vec<_> = ALL_T.iter().filter_map(|t| next(*s, *t)).filter(|n| n != s).collect();
            if is_terminal(*s) {
                assert!(exits.is_empty(), "{s} 은 끝 상태");
            } else {
                assert!(!exits.is_empty(), "{s} 에서 나가는 화살표가 없다(래치)");
            }
        }
    }

    #[test]
    fn exact_edge_count_matches_03_diagram() {
        let edges: usize = RunState::ALL.iter().map(|s| ALL_T.iter().filter(|t| next(*s, **t).is_some()).count()).sum();
        assert_eq!(edges, 13); // R-048: active → completed(Replace) 한 줄이 늘었다
        assert_eq!(next(RunState::Applying, Transition::Replace), None, "진행 중·중단된 실행은 넘겨받지 않는다");
        assert_eq!(next(RunState::Reverting, Transition::Replace), None);
        assert_eq!(next(RunState::Reverted, Transition::StartRevert), None);
        assert_eq!(next(RunState::Completed, Transition::StartRevert), None);
        assert_eq!(next(RunState::Active, Transition::Finish), None);
        assert_eq!(next(RunState::Applying, Transition::StartRevert), None, "적용 중 일반 되돌리기는 복구 경로만");
    }
}
