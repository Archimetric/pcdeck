//! [적용] (F-24.6~24.9 · F-00.17).
//!
//! 위험 확인 규칙(03 F-00.17·AC-74 ②③ 를 따른다): 요청의 위험 항목 중 경고 창에서 **빼지 않은** 것 전부가 토큰의 집합과 정확히
//! 같아야 한다. 토큰이 없거나·만료·다른 묶음이면 **요청 전체를 `RISK_NOT_CONFIRMED` 로 거부**하고 아무것도 쓰지 않는다(묶음 행도 없음).
//! 경고 창에서 뺀 위험 항목(`excluded_risk`)은 토큰 없이 `skipped` 행으로 남는다(AC-74 ②).

use super::plan::{Blocked, RowPlan, plan_rows, resolve};
use super::{ApplyRequest, BatchOutcome, Engine, internal};
use crate::error::{CoreError, ErrorCode};
use crate::winset::backend::Backend;
use crate::winset::confirm::RiskPick;
use crate::winset::store;
use crate::winset::types::{Grade, Origin};
use rusqlite::Connection;
use std::collections::BTreeSet;

impl<B: Backend> Engine<B> {
    /// [적용] 확정 — 선기록 → 실행 → 다시 읽기 → 확정 → 묶음 마감.
    pub fn apply(&self, conn: &Connection, req: &ApplyRequest, now_ms: i64) -> Result<BatchOutcome, CoreError> {
        self.apply_as(conn, req, now_ms, Origin::Apply)
    }

    /// 되돌려짐 알림의 [다시 적용](F-37.2) — [`Self::apply`] 와 **같은 길**(요청 검사·`BUSY`·위험 확인 토큰·선기록·다시 읽기)이고 묶음
    /// `origin` 만 `reapply` 다. 위험 항목은 경고 창이 만든 1회용 토큰이 없으면 요청 전체를 거부한다(새 위험 경로 없음 — 불변식 8).
    /// 무엇을 다시 적용할지(되돌려진 행 → 선택)는 부르는 쪽(IPC `winset.preview` 의 `reapply`)이 고른다 — 자동으로 부르는 길은 없다.
    pub fn reapply(&self, conn: &Connection, req: &ApplyRequest, now_ms: i64) -> Result<BatchOutcome, CoreError> {
        self.apply_as(conn, req, now_ms, Origin::Reapply)
    }

    fn apply_as(&self, conn: &Connection, req: &ApplyRequest, now_ms: i64, origin: Origin) -> Result<BatchOutcome, CoreError> {
        if req.selections.is_empty() || req.selections.len() > self.catalog.len() {
            return Err(CoreError::invalid_text("winset.err.pick_count"));
        }
        let mut seen = BTreeSet::new();
        let mut resolved = Vec::with_capacity(req.selections.len());
        for s in &req.selections {
            if !seen.insert(s.key.as_str()) {
                return Err(CoreError::invalid_text("winset.err.same_item_twice"));
            }
            let (item, dir) = resolve(self.catalog, s)?;
            resolved.push((item, dir, s.number));
        }
        let mut excluded = BTreeSet::new();
        for k in &req.excluded_risk {
            let is_risk = resolved.iter().any(|(i, d, _)| i.key == k.as_str() && d.grade == Grade::Risk);
            if !is_risk || !excluded.insert(k.as_str()) {
                return Err(CoreError::invalid_text("winset.err.dropped_not_requested"));
            }
        }

        let _guard = self.try_lock()?;
        let needed: BTreeSet<RiskPick> = resolved
            .iter()
            .filter(|(i, d, _)| d.grade == Grade::Risk && !excluded.contains(i.key))
            .map(|(i, d, _)| RiskPick { key: i.key.to_owned(), direction: d.name.to_owned() })
            .collect();
        if !needed.is_empty() {
            let token = req.confirm_token.as_deref().ok_or_else(|| CoreError::new(ErrorCode::RiskNotConfirmed))?;
            self.confirm.take(token, &needed, now_ms).map_err(|_| CoreError::new(ErrorCode::RiskNotConfirmed))?;
        }

        let sys = self.backend.system_info();
        let mut plans: Vec<RowPlan> = Vec::new();
        for (item, dir, number) in resolved {
            let excluded_here = excluded.contains(item.key);
            for mut row in plan_rows(&self.backend, &sys, item, dir, number)? {
                if excluded_here {
                    row.blocked = Some(Blocked::ExcludedRisk);
                } else {
                    row.warned = dir.grade == Grade::Risk;
                }
                plans.push(row);
            }
        }
        self.run_batch(conn, origin, &plans, now_ms)
    }

    /// 선기록 → 행 실행 → 마감(적용·되돌리기 공통).
    pub(super) fn run_batch(&self, conn: &Connection, origin: Origin, plans: &[RowPlan], now_ms: i64) -> Result<BatchOutcome, CoreError> {
        let (batch_id, ids) = self.pre_record(conn, origin, plans, now_ms)?;
        let mut rows = Vec::with_capacity(plans.len());
        for (p, id) in plans.iter().zip(ids) {
            rows.push(self.run_row(conn, origin, p, id, now_ms)?);
        }
        let counts = store::finish_batch(conn, batch_id, now_ms).map_err(internal)?.ok_or_else(|| internal("batch already closed"))?;
        Ok(BatchOutcome { batch_id, rows, counts })
    }
}
