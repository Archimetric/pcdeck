//! 적용 (F-02.4~F-02.10·F-02.15, IF-06 `apply`) — 기록 후 실행(I1·I2).
//!
//! 1. **짧은 잠금**(`gate`→`db`): 모드·중복(F-02.15)·진행 중(I6) 확인, 확인 토큰 **검사만**(소모하지 않음), 판정 재료
//!    입력 읽기. 그리고 `gate.planning` 에 이 모드를 적어 자리를 잡고 잠금을 놓는다.
//! 2. **잠금 밖**: 계획(첫 번째 판정 — 프로세스 표본·보호 판정, 카메라 대기 포함)과 적용 전 커밋·가용. 그동안 화면의
//!    목록·기록 조회는 막히지 않는다(R2-T3c — 예전에는 두 잠금을 쥔 채 판정해 조회가 판정 시간만큼 멈췄다).
//! 3. **짧은 잠금**: 모드가 그 사이 바뀌지 않았는지·진행 중인 실행이 없는지 다시 보고, `mode_runs`(applying) + 모든
//!    `mode_run_actions` 를 한 트랜잭션으로 쓴 **뒤에** 확인 토큰을 소모한다(트랜잭션이 커밋된 경우에만 — 계획이
//!    `PRESET_EMPTY`·OS 오류 등으로 실패하면 토큰은 남아 같은 토큰으로 다시 누를 수 있다. 한 번만 쓰는 원칙은 "성공한
//!    적용 한 번" 기준). `gate.busy_run` 을 채우고 `planning` 을 비운다.
//! 4. 동작마다 ① 시작 표시 ② 실행 직전 재판정(I7 두 번째) + OS 호출(`act`) ③ 결과 기록. 계획 판정과 재판정은
//!    이 적용의 판정 세션 하나를 함께 쓴다(운영: 카메라 갈래만 짧게 다시 씀 — `judge` 모듈 설명).
//! 5. 마무리: 전후 커밋·가용(F-02.10)과 거부·실패 수를 쓰고 applying → active(또는 completed).
//!
//! 일괄 최적화 ② (R2c-T2, F-18.5)는 같은 함수를 [`Via::Optimize`] 로 탄다 — 내장 `optimize` 모드만, 닫기 항목만
//! (`heavy_only` — 전원·절전 방지·동기화 앱·효율 모드는 DB 를 손으로 고쳐도 계획에 들어가지 않는다), 마무리 전에
//! "10초 뒤" 를 기다린다(F-18.7). 일반 `apply` 는 `optimize` 모드를 거부한다(자동 적용·트리거·알림 경로 포함 — F-18.9).
//!
//! 기준 상태로 되돌리기(R-048, F-18.13)도 [`Via::Baseline`] 로 이 함수를 탄다 — 항목은 저장된 목록이 아니라 카드에서 고른 이름이고
//! (`optimize_baseline.rs` 머리말), 앞선 `active` 일괄 최적화 실행은 3 의 같은 트랜잭션에서 끝낸다(F-18.14).
//!
//! 불변식: I6·F-02.15 는 `planning` 자리(다른 적용은 기다렸다 다시 확인, 되돌리기는 거부)와 3 의 재확인으로, I1 은
//! 3 의 한 트랜잭션으로 지킨다. 계획 중에 오류·중단이 나면 자리는 [`PlanningSlot`] 이 비운다(DB 에는 아무것도 없다).

use super::super::fault::FaultPoint;
use super::super::judge::{JudgeInput, JudgeSession};
use super::super::plan;
use super::super::state::{self, Transition};
use super::super::store::{self, NewAction, NewRun, RunUpdate};
use super::super::summary;
use super::super::types::*;
use super::{ApplyOutcome, Engine, Gate, ModeError, Requester, ack_user_list, log_mode, trigger_names};
use crate::json::{self, Value};

/// 기록된 대기 동작 한 개: (행 id, seq, 종류, 대상, `before_state_json` 값).
pub(super) type Recorded = (i64, i64, ActionType, String, Value);

/// 적용이 들어온 길.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Via<'a> {
    /// 작업 모드(`modes.apply`·자동 적용·알림 버튼) — `optimize` 모드는 거부
    Mode,
    /// 일괄 최적화 ②(`optimize.apply(close)`) — `optimize` 모드만
    Optimize,
    /// 기준 상태로 되돌리기(`optimize.baseline_apply`) — 카드에서 체크된 이름만 닫는다
    Baseline(&'a [String]),
}

/// 일괄 최적화 ② 의 계획 재료: 닫기 항목만, 전원·절전 방지·동기화 앱·트리거 없음.
pub(super) fn heavy_only(preset: &Preset) -> Preset {
    Preset {
        triggers: Vec::new(),
        auto_apply: false,
        power_plan_guid: None,
        keep_awake: false,
        pause_cloud: false,
        items: preset.items.iter().filter(|i| i.item_type == ItemType::CloseApp).cloned().collect(),
        ..preset.clone()
    }
}

/// 계획 자리(`gate.planning`) — 기록에 성공해 [`PlanningSlot::release`] 하기 전에 빠져나가면(오류·패닉) 자리를 비운다.
pub(super) struct PlanningSlot<'a> {
    engine: &'a Engine,
    armed: bool,
}

impl<'a> PlanningSlot<'a> {
    /// `gate.planning` 을 채운 직후에 만든다(일괄 최적화 ① 도 같이 쓴다).
    pub(super) fn arm(engine: &'a Engine) -> PlanningSlot<'a> {
        PlanningSlot { engine, armed: true }
    }

    /// 기록이 끝났다 — 부르는 쪽이 이미 `gate` 를 쥐고 자리를 비웠다.
    pub(super) fn release(mut self) {
        self.armed = false;
    }
}

impl Drop for PlanningSlot<'_> {
    fn drop(&mut self) {
        if self.armed {
            let mut gate = self.engine.gate();
            self.engine.end_planning(&mut gate);
        }
    }
}

impl Engine {
    /// 적용 (F-02.4~F-02.10·F-02.15, IF-06 `apply`). 같은 모드가 applying·active 면 그 실행을 돌려준다.
    /// 오래 걸릴 수 있다(닫기마다 최대 `close_timeout_ms`) — 화면 스레드가 아닌 곳에서 부른다.
    pub fn apply(&self, preset_id: i64, req: &Requester, token: Option<&str>) -> Result<ApplyOutcome, ModeError> {
        self.apply_via(preset_id, req, token, Via::Mode)
    }

    pub(super) fn apply_via(
        &self,
        preset_id: i64,
        req: &Requester,
        token: Option<&str>,
        via: Via<'_>,
    ) -> Result<ApplyOutcome, ModeError> {
        let optimize = via != Via::Mode;
        let check = |gate: &Gate, conn: &rusqlite::Connection, preset: &Preset, now: i64| match via {
            Via::Baseline(names) => Self::check_baseline_pick(gate, conn, token, names, now),
            _ if req.needs_token() => Self::check_token(gate, preset, token, now),
            _ => Ok(()),
        };
        // 1. 짧은 잠금: 확인 + 계획 자리 잡기
        let (preset, jinput) = {
            let mut gate = self.gate_when_not_planning()?;
            let db = self.db();
            let conn = db.conn();
            let preset = store::get_preset(conn, preset_id)?.ok_or(ModeError::PresetNotFound)?;
            match (optimize, preset.kind == PresetKind::Optimize) {
                (false, true) => return Err(ModeError::InvalidState("modes.err.optimize_separate")),
                (true, false) => return Err(ModeError::InvalidState("modes.err.not_optimize_list")),
                _ => {}
            }
            if optimize && gate.busy_run.is_some() {
                // ① 이 진행 중이면 같은 내장 모드의 그 실행을 ② 의 "이미 있는 실행" 으로 돌려주지 않는다
                return Err(ModeError::EngineBusy);
            }
            // 기준 상태 실행은 앞선 실행을 돌려받지 않는다 — `active` 면 3 에서 넘겨받고, `applying` 이면 아래에서 바쁨
            if !matches!(via, Via::Baseline(_))
                && let Some(run) = store::open_run_for_preset(conn, preset_id)?
            {
                if via == Via::Optimize && store::optimize::is_trim_run(conn, run.id)? {
                    return Err(ModeError::EngineBusy);
                }
                return self.apply_outcome(conn, run, true);
            }
            if !preset.enabled {
                return Err(ModeError::PresetDisabled);
            }
            if gate.busy_run.is_some()
                || !store::runs_in_states(conn, &[RunState::Applying, RunState::Reverting])?.is_empty()
            {
                return Err(ModeError::EngineBusy);
            }
            check(&gate, conn, &preset, crate::now_ms())?;
            let jinput = JudgeInput {
                user_list_json: store::protected_extra_raw(conn)?,
                trigger_names: trigger_names(&preset.triggers),
            };
            gate.planning = Some(preset_id);
            (preset, jinput)
        };
        let slot = PlanningSlot::arm(self);

        // 2. 잠금 밖: 계획(첫 번째 판정). 이 적용 하나의 판정 세션 — 동작마다의 실행 직전 재판정도 함께 쓴다(I7)
        let mut session = self.judge.session();
        let plan_from = match via {
            Via::Mode => preset.clone(),
            Via::Optimize => heavy_only(&preset),
            Via::Baseline(names) => super::optimize_baseline::close_only_preset(&preset, names),
        };
        let plan = plan::build(&plan_from, self.os.as_ref(), session.as_mut(), &jinput)?;
        if plan.actions.is_empty() {
            return Err(ModeError::PresetEmpty);
        }
        if matches!(via, Via::Baseline(_)) && !plan.has_work() {
            // 닫을 것이 없는데 기록하면 앞선 실행의 [되돌리기] 만 잃는다
            return Err(ModeError::NothingToClose);
        }
        let mem = self.os.memory();

        // 3. 짧은 잠금: 다시 확인 + 기록(한 트랜잭션) + 토큰 소모
        let (run_id, recorded) = {
            let mut gate = self.gate();
            let mut db = self.db();
            let conn = db.conn_mut();
            let current = store::get_preset(conn, preset_id)?.ok_or(ModeError::PresetNotFound)?;
            if current.updated_at_ms != preset.updated_at_ms {
                // 이 모드의 저장은 계획 중에 거부되지만(`save_preset`), 다른 연결로 바뀐 경우까지 막는다
                return Err(if req.needs_token() {
                    ModeError::PreviewExpired
                } else {
                    ModeError::InvalidState("modes.err.mode_changed")
                });
            }
            if !current.enabled {
                return Err(ModeError::PresetDisabled);
            }
            if gate.busy_run.is_some()
                || !store::runs_in_states(conn, &[RunState::Applying, RunState::Reverting])?.is_empty()
            {
                return Err(ModeError::EngineBusy);
            }
            let now = crate::now_ms();
            // 소모 전에 한 번 더 검사(유효 시간은 이 시각 기준) — 실패하면 아무것도 쓰지 않는다
            check(&gate, conn, &preset, now)?;
            let replaced: Vec<Run> = if matches!(via, Via::Baseline(_)) {
                let active = store::runs_in_states(conn, &[RunState::Active])?;
                active.into_iter().filter(|r| r.preset_id == Some(preset_id)).collect()
            } else {
                Vec::new()
            };
            let tx = conn.transaction()?;
            for old in &replaced {
                let to = state::next(old.state, Transition::Replace).ok_or(ModeError::InvalidState("modes.err.transition"))?;
                if !store::update_run(&tx, old.id, old.state, &RunUpdate::state(to))? {
                    return Err(ModeError::InvalidState("modes.err.unexpected_state"));
                }
                log_mode(&tx, req, old.id, "completed", old.refused_count, old.failed_count, now)?;
            }
            let run_id = store::insert_run(
                &tx,
                &NewRun {
                    preset_id,
                    preset_name: &preset.name,
                    trigger_source: req.trigger,
                    requested_by_device_id: req.device_id.as_deref(),
                    // R7 S4(S3 넘김): 카운트다운이 끝난 자동 적용은 사건 종류와 관계없이 1 — 예약(`schedule`)도(행위자 = auto)
                    auto_applied: req.actor == crate::event_log::Actor::Auto,
                    started_at_ms: now,
                    commit_before: mem.map(|m| m.0),
                    avail_before: mem.map(|m| m.1),
                },
            )?;
            let mut recorded: Vec<Recorded> = Vec::with_capacity(plan.actions.len());
            for a in &plan.actions {
                let before = a.before_json();
                let id = store::insert_action(
                    &tx,
                    run_id,
                    &NewAction {
                        seq: a.seq,
                        action_type: a.action_type,
                        target: &a.target,
                        before_state_json: &before,
                        status: a.status,
                        reason: a.reason,
                    },
                )?;
                if a.status == ActionStatus::Pending {
                    recorded.push((id, a.seq, a.action_type, a.target.clone(), Value::Object(a.before.clone())));
                }
            }
            tx.commit()?;
            for old in &replaced {
                gate.recovery.remove(&old.id); // 끝난 실행은 복구 안내에서도 뺀다
            }
            // 계획이 기록된 뒤에만 토큰을 쓴다(한 번 — 성공한 적용 기준)
            if req.needs_token() {
                Self::take_token(&mut gate, token);
            }
            // IF-08: 이 계획의 판정 재료로 읽은 사용자 보호 목록의 적용 확인(계획을 기록한 뒤에만). 실패해도 적용은
            // 막지 않는다 — 다음 판정 때 다시 확인한다.
            let _ = ack_user_list(conn, jinput.user_list_json.as_deref());
            gate.busy_run = Some(run_id);
            self.end_planning(&mut gate);
            (run_id, recorded)
        };
        slot.release();

        let settle = if optimize { Some(self.optimize_settle) } else { None };
        let result = self.execute_apply(run_id, &recorded, req, &jinput, session.as_mut(), settle);
        let mut gate = self.gate();
        gate.busy_run = None;
        if let Err(e) = &result
            && *e != ModeError::Interrupted
        {
            // 운영 중 DB·OS 오류로 멈춘 실행 — 다음 시작을 기다리지 않고 복구 안내에 올린다
            gate.recovery.insert(run_id);
        }
        result
    }

    fn execute_apply(
        &self,
        run_id: i64,
        recorded: &[Recorded],
        req: &Requester,
        jinput: &JudgeInput,
        session: &mut dyn JudgeSession,
        settle: Option<std::time::Duration>,
    ) -> Result<ApplyOutcome, ModeError> {
        self.fault(FaultPoint::AfterPlanRecorded)?;
        for (action_id, seq, action_type, target, before) in recorded {
            self.fault(FaultPoint::BeforeAction(*seq))?;
            store::mark_action_started(self.db().conn(), *action_id, crate::now_ms())?;
            self.fault(FaultPoint::AfterActionStarted(*seq))?;
            let exec = self.run_action(run_id, *action_type, target, before, req, jinput, session);
            self.fault(FaultPoint::AfterActionOs(*seq))?;
            let after = exec.after.as_ref().map(json::to_string);
            store::finish_action(
                self.db().conn(),
                *action_id,
                exec.status,
                exec.reason,
                after.as_deref(),
                exec.freed,
                crate::now_ms(),
            )?;
            self.fault(FaultPoint::AfterActionRecorded(*seq))?;
        }
        self.fault(FaultPoint::BeforeFinalize)?;
        // 일괄 최적화 ② 는 "10초 뒤" 값을 남긴다(F-18.7). 잠금은 쥐지 않는다 — 그동안 실행은 applying 이고 엔진은 바쁨.
        if let Some(d) = settle {
            std::thread::sleep(d);
        }

        let mem = self.os.memory();
        let mut db = self.db();
        let conn = db.conn_mut();
        let actions = store::actions_of(conn, run_id)?;
        let refused = actions.iter().filter(|a| a.status == ActionStatus::Refused).count() as i64;
        let failed = actions.iter().filter(|a| a.status == ActionStatus::Failed).count() as i64;
        let only_trim = actions.iter().all(|a| a.action_type == ActionType::TrimWorkingSet);
        let (t, event) = if only_trim { (Transition::FinishNoRevert, "completed") } else { (Transition::Finish, "applied") };
        let to = state::next(RunState::Applying, t).ok_or(ModeError::InvalidState("modes.err.transition"))?;
        let now = crate::now_ms();
        let tx = conn.transaction()?;
        let changed = store::update_run(
            &tx,
            run_id,
            RunState::Applying,
            &RunUpdate {
                state: to,
                applied_at_ms: Some(now),
                commit_after: mem.map(|m| m.0),
                avail_after: mem.map(|m| m.1),
                counts: Some((refused, failed)),
                ..RunUpdate::state(to)
            },
        )?;
        if !changed {
            return Err(ModeError::InvalidState("modes.err.unexpected_state"));
        }
        log_mode(&tx, req, run_id, event, refused, failed, now)?;
        tx.commit()?;
        let run = store::get_run(conn, run_id)?.ok_or(ModeError::RunNotFound)?;
        self.apply_outcome(conn, run, false)
    }

    /// 실행 행 → 적용 결과(요약·전후 커밋). `existing` = 이미 있던 실행을 돌려줌(F-02.15).
    pub(super) fn apply_outcome(
        &self,
        conn: &rusqlite::Connection,
        run: Run,
        existing: bool,
    ) -> Result<ApplyOutcome, ModeError> {
        let actions = store::actions_of(conn, run.id)?;
        Ok(ApplyOutcome {
            run_id: run.id,
            state: run.state,
            existing,
            summary: summary::apply_summary(&actions),
            commit_before: run.commit_before_bytes,
            commit_after: run.commit_after_bytes,
            avail_before: run.avail_phys_before_bytes,
            avail_after: run.avail_phys_after_bytes,
        })
    }
}
