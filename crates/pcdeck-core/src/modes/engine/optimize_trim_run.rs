//! 일괄 최적화 ① 의 실행·마감 (F-18.3·F-18.7, I1·I2·I7, R2c-T2).
//!
//! 동작마다 작업 모드와 같은 경계를 지난다: ① 시작 표시(`executed_at_ms`) ② **실행 직전 재판정**(I7 두 번째 — 새 판정
//! 재료·새 프로세스 목록·새 앞 창) → 그 판정의 증서를 대상에 묶어 `ModeOs::trim_cleared` ③ 결과 기록. 중단 주입 지점
//! (`fault`)도 같은 이름이다 — 어디서 끊겨도 다음 시작의 `recover` 가 ① 실행을 `completed` 로 마감한다(시작 표시 전 행 =
//! `skipped`/`interrupted`, 시작 표시 뒤 행 = `failed`/`interrupted_midway`). 되돌릴 것이 없으므로 묻지 않는다.
//!
//! **실행 직전 판정의 재사용 상한**: 대상이 수십~수백 개라 대상마다 판정 재료(프로세스 트리·오디오 세션·카메라)를 새로
//! 모으면 몇십 초가 걸린다. 그래서 재료를 [`TRIM_RECHECK_MAX_AGE`] 안에서만 다시 쓰고, 넘으면 새로 모은다. 계획 때
//! 판정과는 언제나 다른(새) 재료다. 작업 모드의 닫기에서 판정과 `WM_CLOSE` 사이 틈(최대 `close_timeout_ms`)보다 짧다.
//!
//! 마감: 모든 행 뒤 [`super::OPTIMIZE_SETTLE`](운영 10초 — 시험은 줄인다) 기다렸다가 커밋 차지·가용 메모리를 재고
//! `completed`(F-18.7·D-3).

use super::super::clearance::ClearedInstance;
use super::super::fault::FaultPoint;
use super::super::judge::{JudgeInput, JudgeSession, JudgeSnapshot};
use super::super::optimize::target;
use super::super::os::{ActFail, Instance, ProcInfo};
use super::super::state::{self, Transition};
use super::super::store::{self, RunUpdate};
use super::super::types::*;
use super::act::Exec;
use super::optimize_trim::TrimRecorded;
use super::{ApplyOutcome, Engine, ModeError, Requester, log_mode};
use crate::json::Value;
use crate::protect::ProtectAction;
use std::time::{Duration, Instant};

/// 실행 직전 판정 재료를 다시 쓰는 최대 시간(모듈 설명).
pub const TRIM_RECHECK_MAX_AGE: Duration = Duration::from_secs(1);

/// ① 실행이 끝난 결과.
pub(super) struct TrimDone {
    pub(super) run: Run,
    pub(super) apply: ApplyOutcome,
}

/// 실행 직전 판정 재료 한 벌.
struct Fresh {
    at: Instant,
    snap: Box<dyn JudgeSnapshot>,
    procs: Vec<ProcInfo>,
    front: Result<Vec<u32>, ActFail>,
}

impl Engine {
    pub(super) fn execute_trim(
        &self,
        run_id: i64,
        recorded: &[TrimRecorded],
        req: &Requester,
        jinput: &JudgeInput,
        session: &mut dyn JudgeSession,
    ) -> Result<TrimDone, ModeError> {
        self.fault(FaultPoint::AfterPlanRecorded)?;
        let mut fresh: Option<Fresh> = None;
        for (action_id, seq, _name, pid, created) in recorded {
            self.fault(FaultPoint::BeforeAction(*seq))?;
            store::mark_action_started(self.db().conn(), *action_id, crate::now_ms())?;
            self.fault(FaultPoint::AfterActionStarted(*seq))?;
            let exec = self.trim_one(*pid, *created, &mut fresh, jinput, session);
            self.fault(FaultPoint::AfterActionOs(*seq))?;
            let after = exec.after.as_ref().map(crate::json::to_string);
            store::finish_action(self.db().conn(), *action_id, exec.status, exec.reason, after.as_deref(), None, crate::now_ms())?;
            self.fault(FaultPoint::AfterActionRecorded(*seq))?;
        }
        self.fault(FaultPoint::BeforeFinalize)?;
        // "10초 뒤" 값(F-18.7). 잠금을 쥐지 않는다 — 그동안 실행은 applying 이고 엔진은 바쁨(I6).
        std::thread::sleep(self.optimize_settle);
        let mem = self.os.memory();

        let mut db = self.db();
        let conn = db.conn_mut();
        let actions = store::actions_of(conn, run_id)?;
        let refused = actions.iter().filter(|a| a.status == ActionStatus::Refused).count() as i64;
        let failed = actions.iter().filter(|a| a.status == ActionStatus::Failed).count() as i64;
        let to = state::next(RunState::Applying, Transition::FinishNoRevert).ok_or(ModeError::InvalidState("modes.err.transition"))?;
        let now = crate::now_ms();
        let tx = conn.transaction()?;
        let update = RunUpdate {
            applied_at_ms: Some(now),
            commit_after: mem.map(|m| m.0),
            avail_after: mem.map(|m| m.1),
            counts: Some((refused, failed)),
            ..RunUpdate::state(to)
        };
        if !store::update_run(&tx, run_id, RunState::Applying, &update)? {
            return Err(ModeError::InvalidState("modes.err.unexpected_state"));
        }
        log_mode(&tx, req, run_id, "completed", refused, failed, now)?;
        tx.commit()?;
        let run = store::get_run(conn, run_id)?.ok_or(ModeError::RunNotFound)?;
        let apply = self.apply_outcome(conn, run.clone(), false)?;
        Ok(TrimDone { run, apply })
    }

    /// 대상 한 개: 실행 직전 재판정(I7) → 증서 묶기 → 줄이기 → 뒤 작업 집합.
    fn trim_one(
        &self,
        pid: u32,
        created: u64,
        fresh: &mut Option<Fresh>,
        jinput: &JudgeInput,
        session: &mut dyn JudgeSession,
    ) -> Exec {
        if fresh.as_ref().is_none_or(|f| f.at.elapsed() > TRIM_RECHECK_MAX_AGE) {
            let snap = session.snapshot(jinput);
            let procs = match self.os.processes() {
                Ok(p) => p,
                Err(f) => return Exec::from_fail(f),
            };
            *fresh = Some(Fresh { at: Instant::now(), snap, procs, front: self.os.front_window_pids() });
        }
        let Some(f) = fresh.as_ref() else { return Exec::from_fail(ActFail::new(reason::PROTECTED_TARGET)) };
        let self_pid = self.os.self_pid();
        let Some(now) = f.procs.iter().find(|p| p.pid == pid && p.created == Some(created)) else {
            return Exec::from_fail(ActFail::new(reason::TARGET_GONE));
        };
        if pid == self_pid {
            return Exec::from_fail(ActFail::new(reason::PROTECTED_TARGET));
        }
        if target::is_foreground_now(&f.procs, self_pid, &f.front, pid) {
            return Exec::from_fail(ActFail::new(reason::FOREGROUND_WINDOW));
        }
        let clearance = match f.snap.clear(now, ProtectAction::TrimWorkingSet) {
            Ok(c) => c,
            Err(label) => {
                let mut e = Exec::from_fail(ActFail::new(reason::PROTECTED_TARGET));
                e.after = Some(Value::object([("protected", Value::from(label))]));
                return e;
            }
        };
        let target = match ClearedInstance::bind(Instance { pid, created, path: None }, clearance) {
            Ok(t) => t,
            Err(fail) => return Exec::from_fail(fail),
        };
        match self.os.trim_cleared(&target) {
            Ok(()) => {
                let after = self.os.working_set(pid, created).ok();
                Exec::done(Some(Value::object([("working_set_bytes", Value::from(after))])), None)
            }
            Err(fail) => Exec::from_fail(fail),
        }
    }

    /// 운영 중 오류로 멈춘 ① 실행을 바로 마감한다(시작 시 복구와 같은 규칙 — 대기 행 마감 + `completed`). 이미 끝났거나
    /// ① 이 아니면 아무것도 하지 않는다.
    pub(super) fn close_trim_run(&self, run_id: i64) -> Result<(), ModeError> {
        let mut db = self.db();
        let conn = db.conn_mut();
        let Some(run) = store::get_run(conn, run_id)? else { return Ok(()) };
        if run.state != RunState::Applying || !store::optimize::is_trim_run(conn, run_id)? {
            return Ok(());
        }
        let tx = conn.transaction()?;
        store::close_pending_after_interrupt(&tx, run_id)?;
        let now = crate::now_ms();
        let update = RunUpdate { recovered_at_ms: Some(now), ..RunUpdate::state(RunState::Completed) };
        store::update_run(&tx, run_id, RunState::Applying, &update)?;
        tx.commit()?;
        Ok(())
    }
}
