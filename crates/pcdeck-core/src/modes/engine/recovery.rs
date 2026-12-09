//! 시작 시 복구 (F-02.13, IF-06 `recover`)와 그 뒤의 사용자 선택 — [그대로 두기]·[완료로 표시].
//! [되돌리기]·[이어서 되돌리기] 는 [`Engine::revert`] 가 `gate.recovery` 를 보고 처리한다.

use super::super::state::{self, Transition};
use super::super::store::{self, RunUpdate};
use super::super::types::*;
use super::{ApplyOutcome, Engine, Gate, ModeError, RecoveryItem, Requester, RevertOutcome, log_mode};
use crate::event_log::{self, Actor, EventKind, EventRecord, Level};

impl Engine {
    /// 시작 시 한 번 (F-02.13, IF-06 `recover`). applying 의 대기 동작을 마감하고(실행 안 함 = `skipped`
    /// interrupted, 실행 여부 모름 = `failed` interrupted_midway) 안내 목록을 돌려준다. 사용자의 선택은
    /// [`Engine::revert`] (되돌리기·이어서) 또는 [`Engine::keep`] (그대로 두기).
    pub fn recover(&self) -> Result<Vec<RecoveryItem>, ModeError> {
        let mut gate = self.gate();
        let mut db = self.db();
        let conn = db.conn_mut();
        let runs = store::runs_in_states(conn, &[RunState::Applying, RunState::Active, RunState::Reverting])?;
        for run in runs {
            if gate.busy_run == Some(run.id) {
                continue;
            }
            if run.state == RunState::Applying {
                let tx = conn.transaction()?;
                store::close_pending_after_interrupt(&tx, run.id)?;
                let actions = store::actions_of(&tx, run.id)?;
                if !actions.is_empty() && actions.iter().all(|a| a.action_type == ActionType::TrimWorkingSet) {
                    // 되돌릴 것이 없는 실행(일괄 최적화 ①) — 묻지 않고 completed (03 §4.4 completed 행)
                    let now = crate::now_ms();
                    let update = RunUpdate { recovered_at_ms: Some(now), ..RunUpdate::state(RunState::Completed) };
                    store::update_run(&tx, run.id, RunState::Applying, &update)?;
                    let rec = EventRecord::new(EventKind::ModeEvent, Level::Info, Actor::Auto, now)
                        .detail("event", "completed")
                        .run(run.id);
                    event_log::write(&tx, &rec)?;
                    tx.commit()?;
                    continue;
                }
                tx.commit()?;
            }
            gate.recovery.insert(run.id);
        }
        Self::recovery_items(conn, &gate)
    }

    /// 지금 복구 안내를 기다리는 실행들.
    pub fn pending_recovery(&self) -> Result<Vec<RecoveryItem>, ModeError> {
        let gate = self.gate();
        let db = self.db();
        Self::recovery_items(db.conn(), &gate)
    }

    fn recovery_items(conn: &rusqlite::Connection, gate: &Gate) -> Result<Vec<RecoveryItem>, ModeError> {
        let mut out = Vec::new();
        for id in &gate.recovery {
            let Some(run) = store::get_run(conn, *id)? else { continue };
            let actions = store::actions_of(conn, *id)?;
            let count = |f: &dyn Fn(&RunAction) -> bool| actions.iter().filter(|a| f(a)).count() as u32;
            out.push(RecoveryItem {
                run_id: run.id,
                preset_id: run.preset_id,
                preset_name: run.preset_name.clone(),
                found_state: run.state,
                started_at_ms: run.started_at_ms,
                done_count: count(&|a| a.status == ActionStatus::Done),
                interrupted_count: count(&|a| a.reason.as_deref() == Some(reason::INTERRUPTED)),
                uncertain_count: count(&|a| {
                    a.status == ActionStatus::Failed && a.reason.as_deref() == Some(reason::INTERRUPTED_MIDWAY)
                }),
                can_keep: run.state != RunState::Reverting,
            });
        }
        Ok(out)
    }

    /// 복구 안내의 [그대로 두기] — applying·active → active, `recovered_at_ms` 기록. 절전 방지가 있던
    /// 실행이면 다시 쥔다(예전 프로세스가 끝나며 OS 가 풀었다). reverting 은 거부(이어서 되돌리기만).
    pub fn keep(&self, run_id: i64, req: &Requester) -> Result<ApplyOutcome, ModeError> {
        let mut gate = self.gate();
        let mut db = self.db();
        let conn = db.conn_mut();
        let run = store::get_run(conn, run_id)?.ok_or(ModeError::RunNotFound)?;
        if !gate.recovery.contains(&run_id) {
            return Err(ModeError::InvalidState("modes.err.not_awaiting_recovery"));
        }
        let to = state::next(run.state, Transition::RecoveryKeep)
            .ok_or(ModeError::InvalidState("modes.err.must_continue_revert"))?;
        let now = crate::now_ms();
        let tx = conn.transaction()?;
        let update = RunUpdate { recovered_at_ms: Some(now), ..RunUpdate::state(to) };
        if !store::update_run(&tx, run_id, run.state, &update)? {
            return Err(ModeError::InvalidState("modes.err.unexpected_state"));
        }
        log_mode(&tx, req, run_id, "recovered", run.refused_count, run.failed_count, now)?;
        tx.commit()?;
        gate.recovery.remove(&run_id);
        let actions = store::actions_of(conn, run_id)?;
        if actions.iter().any(|a| a.action_type == ActionType::KeepAwake && a.status == ActionStatus::Done) {
            let _ = self.os.keep_awake(run_id, true);
        }
        let run = store::get_run(conn, run_id)?.ok_or(ModeError::RunNotFound)?;
        self.apply_outcome(conn, run, false)
    }

    /// `revert_failed` 의 [완료로 표시] — 사용자가 목록을 보고 직접 처리했다. 행의 `revert_failed` 는 그대로 둔다(기록).
    pub fn mark_resolved(&self, run_id: i64, req: &Requester) -> Result<RevertOutcome, ModeError> {
        let _gate = self.gate();
        let mut db = self.db();
        let conn = db.conn_mut();
        let run = store::get_run(conn, run_id)?.ok_or(ModeError::RunNotFound)?;
        let to = state::next(run.state, Transition::MarkResolved)
            .ok_or(ModeError::InvalidState("modes.err.only_restore_failed"))?;
        let now = crate::now_ms();
        let tx = conn.transaction()?;
        let update = RunUpdate { reverted_at_ms: Some(now), ..RunUpdate::state(to) };
        if !store::update_run(&tx, run_id, run.state, &update)? {
            return Err(ModeError::InvalidState("modes.err.unexpected_state"));
        }
        log_mode(&tx, req, run_id, "reverted", 0, 0, now)?;
        tx.commit()?;
        let run = store::get_run(conn, run_id)?.ok_or(ModeError::RunNotFound)?;
        self.revert_outcome(conn, &run, false, false)
    }
}
