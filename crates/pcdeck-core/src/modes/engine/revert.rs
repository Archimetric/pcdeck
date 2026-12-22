//! 되돌리기 (F-02.11·F-02.12, IF-06 `revert`) — `before_state_json` 만 근거(I3), `seq` 역순(I4), 멱등.
//! 일괄 최적화 ② 의 [되돌리기] 도 이 함수 그대로다(F-18.6). ① 의 실행(`completed`)은 되돌리기 요청을 거부한다.

use super::super::fault::FaultPoint;
use super::super::os::{ActFail, Instance, ThrottleState};
use super::super::plan;
use super::super::state::{self, Transition};
use super::super::store::{self, RunUpdate};
use super::super::summary;
use super::super::types::*;
use super::{Engine, ModeError, Requester, RevertOutcome, log_mode};
use crate::json::{self, Value};

impl Engine {
    /// 되돌리기 (F-02.11, IF-06 `revert`). 이미 `reverted` 면 기존 결과를 돌려준다(멱등, AC-07).
    pub fn revert(&self, run_id: i64, req: &Requester) -> Result<RevertOutcome, ModeError> {
        {
            let mut gate = self.gate();
            let mut db = self.db();
            let conn = db.conn_mut();
            let run = store::get_run(conn, run_id)?.ok_or(ModeError::RunNotFound)?;
            match run.state {
                RunState::Reverted => return self.revert_outcome(conn, &run, true, false),
                // 일괄 최적화 ① — 되돌릴 것이 없다(F-18.3: 페이지는 쓰일 때 저절로 돌아온다). 요청은 거부(R2c-T2)
                RunState::Completed => {
                    // 닫기 실행인데 끝난 상태 = 다음 기준 상태 실행이 넘겨받은 것(F-18.14)
                    let trim = store::optimize::is_trim_run(conn, run_id)?;
                    return Err(ModeError::InvalidState(if trim { "modes.err.trim_nothing_to_undo" } else { "modes.err.replaced_run" }));
                }
                RunState::Reverting if gate.busy_run == Some(run_id) => {
                    return self.revert_outcome(conn, &run, false, true);
                }
                _ => {}
            }
            // 다른 실행을 적용·되돌리는 중이거나, 적용이 잠금 밖에서 계획 중이면(I6 — 한 시점에 하나)
            if gate.busy_run.is_some() || gate.planning.is_some() {
                return Err(ModeError::EngineBusy);
            }
            let recovering = gate.recovery.contains(&run_id);
            let t = match run.state {
                RunState::Applying | RunState::Active if recovering => Transition::RecoveryRevert,
                RunState::Applying => return Err(ModeError::EngineBusy),
                RunState::Active | RunState::RevertFailed => Transition::StartRevert,
                _ => Transition::ResumeRevert,
            };
            let to = state::next(run.state, t).ok_or(ModeError::InvalidState("modes.err.cannot_revert_now"))?;
            let now = crate::now_ms();
            let tx = conn.transaction()?;
            let update = RunUpdate { recovered_at_ms: recovering.then_some(now), ..RunUpdate::state(to) };
            if !store::update_run(&tx, run_id, run.state, &update)? {
                return Err(ModeError::InvalidState("modes.err.unexpected_state"));
            }
            if recovering {
                log_mode(&tx, req, run_id, "recovered", 0, 0, now)?;
            }
            tx.commit()?;
            gate.recovery.remove(&run_id);
            gate.busy_run = Some(run_id);
        }
        let result = self.execute_revert(run_id, req);
        let mut gate = self.gate();
        gate.busy_run = None;
        if let Err(e) = &result
            && *e != ModeError::Interrupted
        {
            gate.recovery.insert(run_id);
        }
        result
    }

    fn execute_revert(&self, run_id: i64, req: &Requester) -> Result<RevertOutcome, ModeError> {
        self.fault(FaultPoint::AfterRevertStarted)?;
        let mut todo: Vec<RunAction> =
            store::actions_of(self.db().conn(), run_id)?.into_iter().filter(RunAction::needs_revert).collect();
        todo.sort_by(|a, b| b.seq.cmp(&a.seq).then(b.id.cmp(&a.id))); // I4: seq 역순
        for a in &todo {
            self.fault(FaultPoint::BeforeRevertAction(a.seq))?;
            let (status, why) = self.revert_action(run_id, a, req);
            self.fault(FaultPoint::AfterRevertOs(a.seq))?;
            store::finish_revert(self.db().conn(), a.id, status, why, crate::now_ms())?;
            self.fault(FaultPoint::AfterRevertRecorded(a.seq))?;
        }
        self.fault(FaultPoint::BeforeRevertFinalize)?;

        let mut db = self.db();
        let conn = db.conn_mut();
        let actions = store::actions_of(conn, run_id)?;
        let any_failed = actions.iter().any(|a| a.status == ActionStatus::RevertFailed);
        let t = if any_failed { Transition::RevertSomeFailed } else { Transition::RevertAllOk };
        let to = state::next(RunState::Reverting, t).ok_or(ModeError::InvalidState("modes.err.transition"))?;
        let now = crate::now_ms();
        let tx = conn.transaction()?;
        let update = RunUpdate { reverted_at_ms: Some(now), ..RunUpdate::state(to) };
        if !store::update_run(&tx, run_id, RunState::Reverting, &update)? {
            return Err(ModeError::InvalidState("modes.err.unexpected_state"));
        }
        let failed = actions.iter().filter(|a| a.status == ActionStatus::RevertFailed).count() as i64;
        log_mode(&tx, req, run_id, if any_failed { "revert_failed" } else { "reverted" }, 0, failed, now)?;
        tx.commit()?;
        let run = store::get_run(conn, run_id)?.ok_or(ModeError::RunNotFound)?;
        self.revert_outcome(conn, &run, false, false)
    }

    /// 실행 행 → 되돌리기 결과(요약·`leftover`).
    pub(super) fn revert_outcome(
        &self,
        conn: &rusqlite::Connection,
        run: &Run,
        already: bool,
        in_progress: bool,
    ) -> Result<RevertOutcome, ModeError> {
        let actions = store::actions_of(conn, run.id)?;
        let summary = summary::revert_summary(&actions);
        let leftover = summary.items.iter().filter(|i| i.status == ActionStatus::RevertFailed).cloned().collect();
        Ok(RevertOutcome { run_id: run.id, state: run.state, already, in_progress, summary, leftover })
    }

    /// 동작 한 개 되돌리기 — `before_state_json` 만 근거(I3). 모든 갈래가 두 번 해도 같은 결과(멱등).
    fn revert_action(&self, run_id: i64, a: &RunAction, req: &Requester) -> (ActionStatus, Option<&'static str>) {
        let ok = (ActionStatus::Reverted, None);
        let bad = |r: &'static str| (ActionStatus::RevertFailed, Some(r));
        let Ok(before) = json::parse(&a.before_state_json) else { return bad(reason::BAD_BEFORE_STATE) };
        match a.action_type {
            ActionType::CloseApp => {
                let instances = plan::instances_from(&before, "instances").unwrap_or_default();
                // 실행됐는지 모르는 닫기: 원래 인스턴스가 살아 있으면 닫히지 않은 것 — 할 일 없음
                if a.status == ActionStatus::Failed && instances.iter().any(|i| self.os.is_alive(i.pid, i.created)) {
                    return (ActionStatus::Reverted, Some(reason::ALREADY_RUNNING));
                }
                let policy = before
                    .get("restore_policy")
                    .and_then(Value::as_str)
                    .and_then(RestorePolicy::parse)
                    .unwrap_or(RestorePolicy::Relaunch);
                match policy {
                    RestorePolicy::None => return (ActionStatus::Reverted, Some(reason::RESTORE_NONE)),
                    RestorePolicy::Ask => return (ActionStatus::Reverted, Some(reason::ASK_USER)),
                    RestorePolicy::Relaunch => {}
                }
                let path = instances
                    .iter()
                    .find_map(|i| i.path.clone())
                    .or_else(|| before.get("exe_path").and_then(Value::as_str).map(str::to_owned));
                let Some(path) = path else { return bad(reason::NO_EXE_PATH) };
                if self.os.running_with_path(&path) {
                    return (ActionStatus::Reverted, Some(reason::ALREADY_RUNNING));
                }
                let args = before.get("custom_args").and_then(Value::as_str);
                match self.os.launch(&path, args) {
                    Ok(()) => ok,
                    Err(f) => bad(f.reason),
                }
            }
            ActionType::ThrottleApp => {
                let Some(rows) = before.get("instances").and_then(Value::as_array) else {
                    return bad(reason::BAD_BEFORE_STATE);
                };
                let mut alive = 0;
                for r in rows {
                    let field = |k: &str| r.get(k).and_then(Value::as_i64);
                    let (Some(pid), Some(created), Some(prio), Some(ctl), Some(st)) =
                        (field("pid"), field("created"), field("priority"), field("eco_control"), field("eco_state"))
                    else {
                        return bad(reason::BAD_BEFORE_STATE);
                    };
                    let (Ok(pid), Ok(created)) = (u32::try_from(pid), u64::try_from(created)) else {
                        return bad(reason::BAD_BEFORE_STATE);
                    };
                    if !self.os.is_alive(pid, created) {
                        continue; // 끝난 프로세스는 되돌릴 것이 없다
                    }
                    alive += 1;
                    let prior = ThrottleState {
                        priority: u32::try_from(prio).unwrap_or(0x20),
                        eco_control: u32::try_from(ctl).unwrap_or(0),
                        eco_state: u32::try_from(st).unwrap_or(0),
                    };
                    let inst = Instance { pid, created, path: None };
                    if let Err(f) = self.os.throttle_restore(&inst, &prior) {
                        if f.reason != reason::TARGET_GONE {
                            return bad(f.reason);
                        }
                    }
                }
                if alive == 0 { (ActionStatus::Reverted, Some(reason::TARGET_GONE)) } else { ok }
            }
            ActionType::SetPowerPlan => {
                let Some(scheme) = before.get("scheme").and_then(Value::as_str) else {
                    return bad(reason::BAD_BEFORE_STATE);
                };
                match self.os.set_scheme(scheme) {
                    Ok(()) => ok,
                    Err(f) => bad(f.reason),
                }
            }
            ActionType::KeepAwake => match self.os.keep_awake(run_id, false) {
                Ok(()) => ok,
                Err(f) => bad(f.reason),
            },
            ActionType::PauseCloud => {
                let clients = plan::instances_from(&before, "clients").unwrap_or_default();
                let mut result = ok;
                for c in &clients {
                    let Some(path) = &c.path else {
                        result = bad(reason::NO_EXE_PATH);
                        continue;
                    };
                    if self.os.running_with_path(path) {
                        continue;
                    }
                    if let Err(f) = self.os.cloud_start(path) {
                        result = bad(f.reason);
                    }
                }
                self.log_cloud(req, run_id, "restart_client", result.0 == ActionStatus::Reverted);
                result
            }
            ActionType::TrimWorkingSet => ok,
        }
    }

    /// 복원 정책 `ask` 항목을 사용자가 [다시 실행] 했을 때 (F-02.12). 이미 실행 중이면 아무것도 하지 않는다.
    /// 결과를 그 행에 남긴다(R2-T3c — 되돌리기 요약이 "물어봄" 에서 성공·건너뜀으로 바뀌고, 같은 항목을 다시 묻지 않는다).
    pub fn relaunch_asked(&self, action_id: i64) -> Result<bool, ModeError> {
        let row: Option<(String, Option<String>)> = {
            let db = self.db();
            rusqlite::OptionalExtension::optional(db.conn().query_row(
                "SELECT before_state_json, reason FROM mode_run_actions WHERE id = ?1 AND action_type = 'close_app'",
                [action_id],
                |r| Ok((r.get(0)?, r.get(1)?)),
            ))?
        };
        let Some((before, why)) = row else { return Err(ModeError::RunNotFound) };
        if why.as_deref() != Some(reason::ASK_USER) {
            return Err(ModeError::InvalidState("modes.err.not_ask_item"));
        }
        let before = json::parse(&before).map_err(|_| ModeError::Os(ActFail::new(reason::BAD_BEFORE_STATE)))?;
        let path = plan::instances_from(&before, "instances")
            .unwrap_or_default()
            .into_iter()
            .find_map(|i| i.path)
            .or_else(|| before.get("exe_path").and_then(Value::as_str).map(str::to_owned))
            .ok_or(ModeError::Os(ActFail::new(reason::NO_EXE_PATH)))?;
        if self.os.running_with_path(&path) {
            store::resolve_ask(self.db().conn(), action_id, Some(reason::ALREADY_RUNNING), crate::now_ms())?;
            return Ok(false);
        }
        self.os.launch(&path, before.get("custom_args").and_then(Value::as_str))?;
        // 기록 실패는 실행 결과를 바꾸지 않는다(이미 실행했다) — 다음 [다시 실행] 은 "이미 실행 중" 으로 끝난다
        let _ = store::resolve_ask(self.db().conn(), action_id, None, crate::now_ms());
        Ok(true)
    }
}
