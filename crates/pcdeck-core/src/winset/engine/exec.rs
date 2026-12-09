//! 선기록과 행 실행 (F-24.8 ①③④⑤ · F-24.9 · K-87).
//!
//! - [`pre_record`]: 묶음 1행 + 계획한 모든 행을 **한 트랜잭션**으로 쓴다. 실행할 행은 `pending`, 실행하지 않을 행은 처음부터 최종값
//!   (그래서 중단되어도 "실행하지 않은 행" 이 `pending` 으로 남아 재확정에서 잘못 `ok` 가 되는 일이 없다).
//! - [`run_row`]: 사용자 몫 쓰기 → 다시 읽기 → 결과 확정(행마다 바로 DB 에 — 중단되면 끝난 행은 확정, 나머지만 `pending`).
//!   `ok` = 다시 읽은 값이 바꿀 값과 같을 때뿐(불변식 2). 쓰기 도중 실패하면 그 행에서 이미 쓴 위치를 전 값으로 되돌려 둔다(가능한 만큼).

use super::plan::{Blocked, RowPlan};
use super::{Engine, RowOutcome, internal};
use crate::error::CoreError;
use crate::winset::backend::{Backend, BackendError, RegValue};
use crate::winset::catalog::Target;
use crate::winset::status::read_scope;
use crate::winset::store::{self, NewBatch, NewChange};
use crate::winset::types::{ChangeResult, ChangeState, Grade, Origin};
use crate::winset::value::{self, Slot};
use rusqlite::Connection;

/// 실행하지 않을 행의 (결과, 오류 코드).
fn blocked_result(b: &Blocked) -> (ChangeResult, Option<String>) {
    match b {
        Blocked::MachineScope => (ChangeResult::Skipped, Some("ELEVATION_REQUIRED".to_owned())),
        Blocked::ExcludedRisk => (ChangeResult::Skipped, None),
        Blocked::Condition(_) | Blocked::IgnoredHere | Blocked::BeforeUnrecordable => {
            (ChangeResult::UnsupportedHere, Some("UNSUPPORTED_HERE".to_owned()))
        }
        Blocked::ReadFailed(code) => (ChangeResult::Failed, Some(code.clone())),
    }
}

/// 결과 → 상태(03 §4.4 v1.2).
fn state_for(result: ChangeResult, origin: Origin, irreversible: bool) -> ChangeState {
    match (result, origin) {
        (ChangeResult::Ok, Origin::Revert | Origin::RevertAll) => ChangeState::Reverted,
        (ChangeResult::Ok, _) if irreversible => ChangeState::Irreversible,
        (ChangeResult::Ok, _) => ChangeState::Applied,
        _ => ChangeState::NotApplied,
    }
}

impl<B: Backend> Engine<B> {
    /// 묶음 + 행 선기록. 반환 = (묶음 id, 행 id — `plans` 순서).
    pub(super) fn pre_record(&self, conn: &Connection, origin: Origin, plans: &[RowPlan], now_ms: i64) -> Result<(i64, Vec<i64>), CoreError> {
        let tx = conn.unchecked_transaction().map_err(internal)?;
        let count = |f: &dyn Fn(&RowPlan) -> bool| plans.iter().filter(|p| f(p)).count() as i64;
        let batch = NewBatch {
            origin,
            started_at_ms: now_ms,
            item_count: plans.len() as i64,
            risk_item_count: count(&|p| p.dir.grade == Grade::Risk),
            risk_confirmed_count: count(&|p| p.warned),
            catalog_version: self.catalog_version,
            app_version: crate::APP_VERSION,
        };
        let batch_id = store::insert_batch(&tx, &batch).map_err(internal)?;
        let mut ids = Vec::with_capacity(plans.len());
        for p in plans {
            let (result, error_code) = match &p.blocked {
                None => (ChangeResult::Pending, None),
                Some(b) => blocked_result(b),
            };
            let state = if result == ChangeResult::Pending { ChangeState::Pending } else { ChangeState::NotApplied };
            let c = NewChange {
                batch_id,
                catalog_key: p.item.key,
                catalog_version: self.catalog_version,
                direction: p.dir.name,
                scope: p.scope,
                grade: p.dir.grade,
                risk_reasons: p.dir.risk_reasons.as_db(),
                warned: p.warned,
                irreversible: p.dir.irreversible,
                before_json: p.before_json.clone(),
                after_json: p.after_json.clone(),
                result,
                state,
                error_code,
            };
            ids.push(store::insert_change(&tx, &c).map_err(internal)?);
            if let Some(orig) = p.original {
                store::set_revert_link(&tx, orig, batch_id).map_err(internal)?;
            }
        }
        tx.commit().map_err(internal)?;
        Ok((batch_id, ids))
    }

    /// 한 위치에 값 쓰기(`None` = 지우기). `user_api` 는 `Dword(API 값)` 만 — 없음·다른 형식이면 OS 를 부르지 않고 거부.
    fn write_slot(&self, target: &Target, slot: &Slot) -> Result<(), BackendError> {
        match (target, slot) {
            (Target::Registry(loc) | Target::RegistryNotify(loc), Some(v)) => self.backend.reg_set(loc, v),
            (Target::Registry(loc) | Target::RegistryNotify(loc), None) => self.backend.reg_delete(loc),
            (Target::UserApi(op), Some(RegValue::Dword(n))) => self.backend.user_set(*op, *n),
            (Target::UserApi(_), _) => Err(BackendError::BadLocation),
            (Target::NonRegistry(_), _) => Err(BackendError::RootNotAllowed),
        }
    }

    /// 방송이 붙은 동작이 있는 행이면 쓰기 뒤 한 번 방송한다. 반환 = 방송이 실패했는가(결과는 바꾸지 않는다 — 메모일 뿐).
    fn broadcast_if_needed(&self, p: &RowPlan) -> bool {
        if p.actions.iter().any(|a| a.target.broadcasts()) { self.backend.broadcast_setting_change().is_err() } else { false }
    }

    /// 행 하나 실행·확정. 막힌 행은 실행하지 않고 선기록 값 그대로 돌려준다(되돌리기면 원래 행을 `revert_failed` 로).
    pub(super) fn run_row(&self, conn: &Connection, origin: Origin, p: &RowPlan, id: i64, now_ms: i64) -> Result<RowOutcome, CoreError> {
        let (result, verified, error_code, broadcast_failed) = match &p.blocked {
            Some(b) => {
                let (r, e) = blocked_result(b);
                (r, None, e, false)
            }
            None => self.execute(p),
        };
        let state = state_for(result, origin, p.dir.irreversible);
        let tx = conn.unchecked_transaction().map_err(internal)?;
        if p.blocked.is_none() {
            let applied_at = (result == ChangeResult::Ok).then_some(now_ms);
            store::settle_change(&tx, id, result, state, verified.as_deref(), error_code.as_deref(), applied_at).map_err(internal)?;
        }
        if let Some(orig) = p.original {
            let (st, at) = if result == ChangeResult::Ok { (ChangeState::Reverted, Some(now_ms)) } else { (ChangeState::RevertFailed, None) };
            store::set_original_state(&tx, orig, st, at).map_err(internal)?;
        }
        tx.commit().map_err(internal)?;
        Ok(RowOutcome {
            change_id: id,
            key: p.item.key,
            direction: p.dir.name,
            scope: p.scope,
            grade: p.dir.grade,
            result,
            state: if p.blocked.is_some() { ChangeState::NotApplied } else { state },
            error_code,
            broadcast_failed,
        })
    }

    /// 쓰기 → (방송) → 다시 읽기. 반환 = (결과, verified_json, error_code, 방송 실패).
    /// 방송은 쓰기가 모두 성공했을 때만 하고, 실패해도 결과·오류 코드는 그대로다(SPEC-R9 §5).
    fn execute(&self, p: &RowPlan) -> (ChangeResult, Option<String>, Option<String>, bool) {
        let mut failed: Option<BackendError> = None;
        for (k, (a, slot)) in p.actions.iter().zip(&p.after).enumerate() {
            if let Err(e) = self.write_slot(&a.target, slot) {
                // 이 행에서 이미 쓴 위치를 전 값으로(가능한 만큼 — 실패는 다시 읽기가 드러낸다)
                if let Some(before) = &p.before {
                    for (a0, b0) in p.actions.iter().zip(before).take(k) {
                        let _ = self.write_slot(&a0.target, b0);
                    }
                }
                failed = Some(e);
                break;
            }
        }
        let broadcast_failed = failed.is_none() && self.broadcast_if_needed(p);
        let reread = read_scope(&self.backend, &p.actions);
        let verified = reread.as_ref().ok().and_then(|s| value::encode(&p.actions, s));
        if let Some(e) = failed {
            return (ChangeResult::Failed, verified, Some(e.code_text()), false);
        }
        let (r, v, e) = match reread {
            Err(e) => (ChangeResult::NotApplied, None, Some(e.code_text())),
            Ok(slots) if slots == p.after && verified.is_some() => (ChangeResult::Ok, verified, None),
            Ok(_) => (ChangeResult::NotApplied, verified, Some("NOT_APPLIED".to_owned())),
        };
        (r, v, e, broadcast_failed)
    }
}
