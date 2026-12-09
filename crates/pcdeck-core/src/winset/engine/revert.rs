//! [되돌리기]·[전체 되돌리기]·[완료로 표시] (F-24.11, 03 §4.4 v1.2 K-87).
//!
//! 새 묶음(`origin='revert'`/`'revert_all'`)·새 행: `direction` = 카탈로그의 되돌리기 방향, `after_json` = 원래 행의 `before_json`
//! (카탈로그 형식으로 **다시 검사** — 변조된 전 값은 `INVALID_REQUEST`, T6), `before_json` = 지금 값, 등급·경고 = 되돌리기 방향의 것.
//! 원래 행은 `revert_batch_id`(선기록 때 — 중단 뒤 짝 찾기)·`state`·`reverted_at_ms` 만 바뀐다(불변식 4).

use super::plan::{Blocked, RowPlan};
use super::{BatchOutcome, Engine, RevertRequest, internal};
use crate::error::{CoreError, ErrorCode};
use crate::winset::backend::Backend;
use crate::winset::catalog;
use crate::winset::confirm::RiskPick;
use crate::winset::status::read_scope;
use crate::winset::store;
use crate::winset::types::{ChangeState, Grade, Origin, Scope};
use crate::winset::value;
use rusqlite::Connection;
use std::collections::BTreeSet;

impl<B: Backend> Engine<B> {
    /// 이 되돌리기 요청에서 경고 창을 거쳐야 하는 항목(되돌리는 방향이 위험인 것) — IF-09 `winset.confirm_risk` 의 되돌리기 쪽이 토큰을
    /// 만들 집합이다. 요청 검사는 [`Engine::revert`] 와 같다(없는 행·되돌릴 수 없는 상태·변조된 전 값은 `INVALID_REQUEST`). 쓰기 없음.
    pub fn revert_risk_picks(&self, conn: &Connection, req: &RevertRequest) -> Result<Vec<RiskPick>, CoreError> {
        let picks: BTreeSet<RiskPick> = self
            .plan_revert(conn, req)?
            .iter()
            .filter(|p| p.dir.grade == Grade::Risk)
            .map(|p| RiskPick { key: p.item.key.to_owned(), direction: p.dir.name.to_owned() })
            .collect();
        Ok(picks.into_iter().collect())
    }

    pub fn revert(&self, conn: &Connection, req: &RevertRequest, now_ms: i64) -> Result<BatchOutcome, CoreError> {
        let mut plans = self.plan_revert(conn, req)?;
        let _guard = self.try_lock()?;
        let needed: BTreeSet<RiskPick> = plans
            .iter()
            .filter(|p| p.dir.grade == Grade::Risk)
            .map(|p| RiskPick { key: p.item.key.to_owned(), direction: p.dir.name.to_owned() })
            .collect();
        if !needed.is_empty() {
            let token = req.confirm_token.as_deref().ok_or_else(|| CoreError::new(ErrorCode::RiskNotConfirmed))?;
            self.confirm.take(token, &needed, now_ms).map_err(|_| CoreError::new(ErrorCode::RiskNotConfirmed))?;
        }
        for p in plans.iter_mut() {
            p.warned = p.dir.grade == Grade::Risk;
            if p.blocked.is_some() {
                continue;
            }
            match read_scope(&self.backend, &p.actions) {
                Err(e) => p.blocked = Some(Blocked::ReadFailed(e.code_text())),
                Ok(slots) => match value::encode(&p.actions, &slots) {
                    None => p.blocked = Some(Blocked::BeforeUnrecordable),
                    Some(j) => {
                        p.before_json = Some(j);
                        p.before = Some(slots);
                    }
                },
            }
        }
        let origin = if req.all { Origin::RevertAll } else { Origin::Revert };
        self.run_batch(conn, origin, &plans, now_ms)
    }

    /// 요청 검사 + 행 계획(쓰기·잠금·토큰 없음).
    fn plan_revert(&self, conn: &Connection, req: &RevertRequest) -> Result<Vec<RowPlan>, CoreError> {
        if req.change_ids.is_empty() || req.change_ids.len() > 10_000 {
            return Err(CoreError::invalid_text("winset.err.revert_count"));
        }
        let mut seen = BTreeSet::new();
        let mut plans: Vec<RowPlan> = Vec::new();
        for &id in &req.change_ids {
            if !seen.insert(id) {
                return Err(CoreError::invalid_text("winset.err.same_row_twice"));
            }
            let row = store::load_change(conn, id).map_err(internal)?.ok_or_else(|| CoreError::invalid_text("tools.err.no_change_row"))?;
            if !matches!(row.state, ChangeState::Applied | ChangeState::RevertFailed) {
                return Err(CoreError::invalid_text("tools.err.not_revertible_state"));
            }
            let origin = store::batch_origin(conn, row.batch_id).map_err(internal)?;
            if !matches!(origin, Some(Origin::Apply | Origin::Reapply)) {
                return Err(CoreError::invalid_text("tools.err.not_apply_batch_row"));
            }
            let item = catalog::find(self.catalog, &row.catalog_key).ok_or_else(|| CoreError::invalid_text("winset.err.not_in_catalog"))?;
            let dir = item.direction(&row.direction).ok_or_else(|| CoreError::invalid_text("winset.err.no_such_direction"))?;
            let rdir = dir.revert.and_then(|r| item.direction(r)).ok_or_else(|| CoreError::invalid_text("winset.err.not_revertible"))?;
            let actions = item.actions_of(row.scope);
            let before_json = row.before_json.as_deref().ok_or_else(|| CoreError::invalid_text("winset.err.before_unread"))?;
            // T6: 저장된 전 값을 카탈로그 형식으로 다시 검사(사용자 영역 DB 변조 대비)
            let after = value::decode(&actions, before_json).ok_or_else(|| CoreError::invalid_text("tools.err.bad_before_value"))?;
            let after_json = value::encode(&actions, &after).ok_or_else(|| CoreError::invalid_text("tools.err.bad_before_value"))?;
            plans.push(RowPlan {
                item,
                dir: rdir,
                scope: row.scope,
                actions,
                before: None,
                before_json: None,
                after,
                after_json,
                blocked: (row.scope == Scope::Machine).then_some(Blocked::MachineScope),
                warned: false,
                original: Some(row.id),
            });
        }
        Ok(plans)
    }

    /// `revert_failed` 행의 [완료로 표시](사용자가 직접 처리 — 차단 래치 탈출구, F-24.11·F-00.10). 값은 건드리지 않는다.
    pub fn mark_revert_done(&self, conn: &Connection, change_id: i64, now_ms: i64) -> Result<(), CoreError> {
        let _guard = self.try_lock()?;
        let row = store::load_change(conn, change_id).map_err(internal)?.ok_or_else(|| CoreError::invalid_text("tools.err.no_change_row"))?;
        if row.state != ChangeState::RevertFailed {
            return Err(CoreError::invalid_text("winset.err.not_revert_failed"));
        }
        store::set_original_state(conn, change_id, ChangeState::Reverted, Some(now_ms)).map_err(internal)?;
        Ok(())
    }
}
