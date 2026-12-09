//! 시작 때 `pending` 재확정 (F-24.8 끝 · 03 §4.4 v1.2 `pending` 의 "비정상 종료 시").
//!
//! 남은 `pending` 행마다 실제 값을 다시 읽어 바꿀 값과 같으면 `ok`, 아니면 `not_applied`. 읽지 못하거나 카탈로그에서 항목·형식을
//! 찾지 못하면 `not_applied` + `error_code='unknown_after_crash'`(03 원문 값). 확인되지 않은 위험 행(`warned=0`)은 실행된 적이 없으므로
//! `skipped`, PC 몫 행도 `skipped`. 되돌리기 행은 짝(원래 행)의 상태까지 확정한다. 끝으로 `pending` 이 없는 열린 묶음을 닫는다
//! (`setting_change` 1행씩) — 영구 `pending`·영구 열린 묶음 없음(불변식 3).
//!
//! [R12-T1b] 대상은 Windows 설정 행뿐이다([`store::pending_changes`] 가 도구 동작 행 `tools.*` 를 뺀다 — 시작 프로그램 행은
//! `tools::startup::StartupService::recover_pending` 몫). `pending` 이 남은 도구 묶음은 [`store::closable_batches`] 에 들지 않으므로
//! 두 재확정의 순서는 결과를 바꾸지 않는다(앱은 시작 프로그램을 먼저 부른다).

use super::{Engine, internal};
use crate::error::CoreError;
use crate::winset::backend::Backend;
use crate::winset::catalog;
use crate::winset::status::read_scope;
use crate::winset::store::{self, ChangeRow};
use crate::winset::types::{ChangeResult, ChangeState, Grade, Origin, Scope};
use crate::winset::value;
use rusqlite::Connection;

const UNKNOWN_AFTER_CRASH: &str = "unknown_after_crash";

/// 재확정 결과.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct RecoverReport {
    pub ok: usize,
    pub not_applied: usize,
    pub skipped: usize,
    pub batches_closed: usize,
}

impl<B: Backend> Engine<B> {
    /// 한 행의 (결과, verified_json, error_code, 되돌릴 수 없는 방향인가).
    fn judge_pending(&self, row: &ChangeRow) -> (ChangeResult, Option<String>, Option<String>, bool) {
        let unknown = || (ChangeResult::NotApplied, None, Some(UNKNOWN_AFTER_CRASH.to_owned()), false);
        if row.grade == Grade::Risk && !row.warned {
            return (ChangeResult::Skipped, None, None, false);
        }
        if row.scope == Scope::Machine {
            return (ChangeResult::Skipped, None, Some("ELEVATION_REQUIRED".to_owned()), false);
        }
        let Some(item) = catalog::find(self.catalog, &row.catalog_key) else { return unknown() };
        let Some(dir) = item.direction(&row.direction) else { return unknown() };
        let actions = item.actions_of(row.scope);
        let Some(after) = value::decode(&actions, &row.after_json) else { return unknown() };
        let Ok(slots) = read_scope(&self.backend, &actions) else { return unknown() };
        let verified = value::encode(&actions, &slots);
        if slots == after && verified.is_some() {
            (ChangeResult::Ok, verified, None, dir.irreversible)
        } else {
            (ChangeResult::NotApplied, verified, Some("NOT_APPLIED".to_owned()), false)
        }
    }

    /// 시작 때 한 번 — 앱이 엔진을 만든 직후, 화면 명령을 받기 전에 부른다.
    pub fn recover_pending(&self, conn: &Connection, now_ms: i64) -> Result<RecoverReport, CoreError> {
        let _guard = self.try_lock()?;
        let mut rep = RecoverReport::default();
        for row in store::pending_changes(conn).map_err(internal)? {
            let origin = store::batch_origin(conn, row.batch_id).map_err(internal)?;
            let is_revert = matches!(origin, Some(Origin::Revert | Origin::RevertAll));
            let (result, verified, code, irreversible) = self.judge_pending(&row);
            let state = match result {
                ChangeResult::Ok if is_revert => ChangeState::Reverted,
                ChangeResult::Ok if irreversible => ChangeState::Irreversible,
                ChangeResult::Ok => ChangeState::Applied,
                _ => ChangeState::NotApplied,
            };
            let tx = conn.unchecked_transaction().map_err(internal)?;
            let applied_at = (result == ChangeResult::Ok).then_some(now_ms);
            store::settle_change(&tx, row.id, result, state, verified.as_deref(), code.as_deref(), applied_at).map_err(internal)?;
            if is_revert && let Some(orig) = store::revert_original(&tx, &row).map_err(internal)? {
                let (st, at) = if result == ChangeResult::Ok { (ChangeState::Reverted, Some(now_ms)) } else { (ChangeState::RevertFailed, None) };
                store::set_original_state(&tx, orig, st, at).map_err(internal)?;
            }
            tx.commit().map_err(internal)?;
            match result {
                ChangeResult::Ok => rep.ok += 1,
                ChangeResult::Skipped => rep.skipped += 1,
                _ => rep.not_applied += 1,
            }
        }
        for batch_id in store::closable_batches(conn).map_err(internal)? {
            if store::finish_batch(conn, batch_id, now_ms).map_err(internal)?.is_some() {
                rep.batches_closed += 1;
            }
        }
        Ok(rep)
    }
}
