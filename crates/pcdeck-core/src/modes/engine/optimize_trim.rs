//! 일괄 최적화 ① — 미리보기·적용(기록까지)·5분 뒤 값 (F-18.1·F-18.3·F-18.7·F-18.10, D-2·D-3, R2c-T2).
//!
//! 적용 순서는 작업 모드 `apply` 와 같은 모양이다(잠금 규칙도 같다 — 판정·OS 읽기는 잠금 밖):
//! 1. **짧은 잠금**: 수동 전용 확인, 진행 중(I6)·[수업]/[녹화] active 확인, ① 토큰 **검사만**, 자리(`planning`) 잡기.
//! 2. **잠금 밖**: 판정 세션의 첫 스냅샷 → F-18.10 경고 판정(새로 — 래치 없음) → 대상 고르기(`optimize::target`).
//!    경고인데 `confirm_meeting` 이 없으면 여기서 거부(토큰은 남는다 — 확인 후 같은 토큰으로 다시 누른다).
//! 3. **짧은 잠금**: 다시 확인 → `mode_runs`(applying) + 모든 `trim_working_set` 행(`before_state_json` = 번호·생성 시각·
//!    작업 집합 바이트, 거부 대상은 `refused`)을 한 트랜잭션으로 쓴 **뒤** 토큰 소모.
//! 4. 실행·마감은 `optimize_trim_run`, 5분 뒤 값은 `optimize_recheck`.

use super::super::judge::JudgeInput;
use super::super::optimize::{OptimizeApplied, Step, TrimBlock, TrimPlan, TrimPreview, target};
use super::super::store::{self, NewAction, NewRun};
use super::super::types::*;
use super::{Engine, Gate, ModeError, Requester, TokenScope, ack_user_list};
use crate::json::Value;

/// ① 실행을 허락하는 것.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum TrimAuth<'a> {
    /// ① 미리보기 카드 — 토큰 + (경고였으면) 한 번 더 확인함
    Token { token: Option<&'a str>, confirm_meeting: bool },
    /// 기준 상태 실행이 닫기에 이어서 함(R-048) — 사용자는 그 카드의 토큰으로 이미 확인했다. 회의·녹화 확인은 받지 않았으므로
    /// 경고면 실행하지 않는다
    AfterBaseline,
}

impl TrimAuth<'_> {
    fn check(self, gate: &Gate, now: i64) -> Result<(), ModeError> {
        match self {
            TrimAuth::Token { token, .. } => Engine::find_token(gate, TokenScope::Trim, token, now).map(|_| ()),
            TrimAuth::AfterBaseline => Ok(()),
        }
    }
}

impl Engine {
    /// [수업]·[녹화] 가 active 면 ① 비활성(F-18.10).
    fn trim_block(conn: &rusqlite::Connection) -> Result<Option<TrimBlock>, ModeError> {
        Ok(store::optimize::class_or_record_active(conn)?.map(TrimBlock::ModeActive))
    }

    fn busy(gate: &Gate, conn: &rusqlite::Connection) -> Result<bool, ModeError> {
        Ok(gate.busy_run.is_some()
            || !store::runs_in_states(conn, &[RunState::Applying, RunState::Reverting])?.is_empty())
    }

    /// 판정 재료 + 계획 + 경고. 잠금 밖에서 부른다.
    fn trim_plan_now(
        &self,
        session: &mut dyn super::super::judge::JudgeSession,
        jinput: &JudgeInput,
    ) -> Result<(TrimPlan, bool), ModeError> {
        let snap = session.snapshot(jinput);
        let warning = snap.summary().is_none_or(|s| s.trim_needs_warning());
        let procs = self.os.processes()?;
        let plan = target::plan(&procs, self.os.self_pid(), self.os.front_window_pids(), snap.as_ref(), self.os.as_ref());
        Ok((plan, warning))
    }

    /// ① 미리보기 (F-18.1 ①, IF-06 `optimize_preview(trim)`). **DB 에 쓰지 않는다**(설정 ack 제외). 토큰은 ① 을 쓸 수
    /// 있을 때만 준다.
    pub fn optimize_preview_trim(&self) -> Result<TrimPreview, ModeError> {
        let (blocked, jinput) = {
            let db = self.db();
            let conn = db.conn();
            (Self::trim_block(conn)?, self.judge_input_in(conn)?)
        };
        let (plan, meeting_warning) = self.trim_plan_now(self.judge.session().as_mut(), &jinput)?;
        let token = blocked.is_none().then(|| self.issue_token(TokenScope::Trim, 0, 0));
        Ok(TrimPreview { plan, meeting_warning, blocked, token, memory: self.memory_now() })
    }

    fn judge_input_in(&self, conn: &rusqlite::Connection) -> Result<JudgeInput, ModeError> {
        Ok(JudgeInput { user_list_json: store::protected_extra_raw(conn)?, trigger_names: Vec::new() })
    }

    /// ① 실행 (IF-06 `optimize_apply(trim)`). 화면 명령에서만 — `req` 는 `Requester::user()` 여야 한다(F-18.9).
    /// 끝나면 `completed`(되돌리기 없음). 실행 뒤 "10초 뒤" 값을 기다리므로 10초 넘게 걸린다 — 화면 스레드 밖에서 부른다.
    pub fn optimize_apply_trim(
        &self,
        req: &Requester,
        token: Option<&str>,
        confirm_meeting: bool,
    ) -> Result<OptimizeApplied, ModeError> {
        self.trim_run(req, TrimAuth::Token { token, confirm_meeting })
    }

    /// ① 실행 본체 — 부르는 곳은 [`Engine::optimize_apply_trim`] 과 기준 상태 실행 둘뿐이다.
    pub(super) fn trim_run(&self, req: &Requester, auth: TrimAuth<'_>) -> Result<OptimizeApplied, ModeError> {
        Self::optimize_manual_only(req)?;
        // 1. 짧은 잠금
        let (preset, jinput) = {
            let mut gate = self.gate_when_not_planning()?;
            let db = self.db();
            let conn = db.conn();
            if Self::busy(&gate, conn)? {
                return Err(ModeError::EngineBusy);
            }
            if let Some(TrimBlock::ModeActive(name)) = Self::trim_block(conn)? {
                return Err(ModeError::TrimBlocked(name));
            }
            auth.check(&gate, crate::now_ms())?;
            let preset = store::optimize::ensure_and_get(conn, crate::now_ms())?;
            let jinput = self.judge_input_in(conn)?;
            gate.planning = Some(preset.id);
            (preset, jinput)
        };
        let slot = super::apply::PlanningSlot::arm(self);

        // 2. 잠금 밖: 계획(첫 번째 판정) + 경고(새로 판정)
        let mut session = self.judge.session();
        let (plan, warning) = self.trim_plan_now(session.as_mut(), &jinput)?;
        if warning && !matches!(auth, TrimAuth::Token { confirm_meeting: true, .. }) {
            return Err(ModeError::MeetingConfirmRequired);
        }
        if plan.is_empty() {
            return Err(ModeError::NothingToTrim);
        }
        let mem = self.os.memory();

        // 3. 짧은 잠금: 다시 확인 + 기록(한 트랜잭션) + 토큰 소모
        let (run_id, recorded) = {
            let mut gate = self.gate();
            let mut db = self.db();
            let conn = db.conn_mut();
            if Self::busy(&gate, conn)? {
                return Err(ModeError::EngineBusy);
            }
            if let Some(TrimBlock::ModeActive(name)) = Self::trim_block(conn)? {
                return Err(ModeError::TrimBlocked(name));
            }
            let now = crate::now_ms();
            auth.check(&gate, now)?;
            let tx = conn.transaction()?;
            let run_id = store::insert_run(
                &tx,
                &NewRun {
                    preset_id: preset.id,
                    preset_name: &preset.name,
                    trigger_source: TriggerSource::Manual,
                    requested_by_device_id: None,
                    auto_applied: false,
                    started_at_ms: now,
                    commit_before: mem.map(|m| m.0),
                    avail_before: mem.map(|m| m.1),
                },
            )?;
            let recorded = record_actions(&tx, run_id, &plan)?;
            tx.commit()?;
            if let TrimAuth::Token { token, .. } = auth {
                Self::take_token(&mut gate, token);
            }
            let _ = ack_user_list(conn, jinput.user_list_json.as_deref());
            gate.busy_run = Some(run_id);
            self.end_planning(&mut gate);
            (run_id, recorded)
        };
        slot.release();

        let result = self.execute_trim(run_id, &recorded, req, &jinput, session.as_mut());
        self.gate().busy_run = None;
        if let Err(e) = &result
            && *e != ModeError::Interrupted
        {
            // 운영 중 DB·OS 오류로 멈춘 ① — 되돌릴 것이 없으니 복구 안내 대신 바로 마감을 시도한다(실패하면 다음 시작의
            // `recover` 가 마감한다)
            let _ = self.close_trim_run(run_id);
        }
        let outcome = result?;
        let due = outcome.run.applied_at_ms.map(|t| t + self.optimize_trim_recheck_delay().as_millis() as i64);
        Ok(OptimizeApplied { step: Step::Trim, outcome: outcome.apply, recheck_due_at_ms: due })
    }
}

/// ① 의 기록된 대기 행: (행 id, seq, 대상 이름, pid, 생성 시각).
pub(super) type TrimRecorded = (i64, i64, String, u32, u64);

fn trim_before(pid: u32, created: u64, ws: Option<i64>) -> String {
    crate::json::to_string(&Value::object([
        ("pid", Value::from(pid)),
        ("created", Value::from(created as i64)),
        ("working_set_bytes", Value::from(ws)),
    ]))
}

/// 대상마다 `trim_working_set` 행(대기) + 거부 대상의 `refused` 행. I1 — 실행 전에 모두 쓴다.
fn record_actions(tx: &rusqlite::Transaction<'_>, run_id: i64, plan: &TrimPlan) -> Result<Vec<TrimRecorded>, ModeError> {
    let mut seq = 0i64;
    let mut recorded = Vec::with_capacity(plan.targets.len());
    for t in &plan.targets {
        seq += 1;
        let before = trim_before(t.pid, t.created, Some(t.working_set_bytes));
        let id = store::insert_action(
            tx,
            run_id,
            &NewAction {
                seq,
                action_type: ActionType::TrimWorkingSet,
                target: &t.exe_name,
                before_state_json: &before,
                status: ActionStatus::Pending,
                reason: None,
            },
        )?;
        recorded.push((id, seq, t.exe_name.clone(), t.pid, t.created));
    }
    for r in &plan.refused {
        seq += 1;
        let before = trim_before(r.pid, r.created, None);
        store::insert_action(
            tx,
            run_id,
            &NewAction {
                seq,
                action_type: ActionType::TrimWorkingSet,
                target: &r.exe_name,
                before_state_json: &before,
                status: ActionStatus::Refused,
                reason: Some(r.reason),
            },
        )?;
    }
    Ok(recorded)
}
