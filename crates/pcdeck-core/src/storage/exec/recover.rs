//! 시작 시 복구 (MASTERPLAN-R3 D-6 3, D-8). 순서: **원장 먼저**(`quarantine::recover`) → 실행 항목.
//!
//! `executed_action` 이 있고 `result` 가 NULL 인 항목 = 실행 중 끝났다:
//! - 직접 삭제 → `failed` + `interrupted`(재생성물이라 반쯤 지워진 캐시는 허용 — 숨기지 않고 결과에 표시)
//! - 격리 → 원장 행이 없으면(이동 전) `failed` + `interrupted`, 있으면 원장 복구 뒤 상태로: `source_removed` = `ok`, 그 밖 =
//!   `failed` + `interrupted`(+ `ledger_id`)
//! - 온라인 전용 → `failed` + `interrupted`(`cloud_actions` 쪽 재측정은 R3-T2 의 다음 시작 보충이 맡는다)
//!
//! 자동으로 지우지 않는다. 직접 삭제를 다시 이어 하지도 않는다(사용자가 다시 스캔·실행).

use crate::storage::quarantine::recover::{RecoverReport, recover as recover_ledger};
use crate::storage::quarantine::{QuarantineError, QuarantineOptions, ledger};
use crate::storage::types::{ErrorDetail, ExecutedAction, ItemResult, LedgerState};
use rusqlite::{Connection, params};

/// 항목 복구 결과.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct ItemRecoverReport {
    pub interrupted_deletes: u64,
    pub quarantine_ok: u64,
    pub quarantine_failed: u64,
    pub online_only_interrupted: u64,
}

/// 원장 + 항목 복구 결과.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct StartupRecovery {
    pub ledger: RecoverReport,
    pub items: ItemRecoverReport,
}

/// 시작 시 한 번: 원장 복구 → 항목 복구.
pub fn recover_all(conn: &Connection, opts: &QuarantineOptions<'_>, now: i64) -> Result<StartupRecovery, QuarantineError> {
    let ledger = recover_ledger(conn, opts, now)?;
    let items = recover_items(conn, now)?;
    Ok(StartupRecovery { ledger, items })
}

/// 결과가 비어 있는 실행 항목을 마감한다.
pub fn recover_items(conn: &Connection, now: i64) -> rusqlite::Result<ItemRecoverReport> {
    let mut rep = ItemRecoverReport::default();
    let rows: Vec<(i64, String)> = {
        let mut st = conn.prepare("SELECT id, executed_action FROM cleanup_items WHERE executed_action IS NOT NULL AND result IS NULL ORDER BY id")?;
        let it = st.query_map([], |r| Ok((r.get(0)?, r.get(1)?)))?;
        it.collect::<rusqlite::Result<_>>()?
    };
    for (id, action) in rows {
        let (result, ledger_id) = match ExecutedAction::parse(&action) {
            Some(ExecutedAction::Quarantined) => match ledger::latest_for_item(conn, id)? {
                Some(l) if l.state == Some(LedgerState::SourceRemoved) => {
                    rep.quarantine_ok += 1;
                    (ItemResult::Ok, Some(l.id))
                }
                Some(l) => {
                    rep.quarantine_failed += 1;
                    (ItemResult::Failed, Some(l.id))
                }
                None => {
                    rep.quarantine_failed += 1;
                    (ItemResult::Failed, None)
                }
            },
            Some(ExecutedAction::OnlineOnly) => {
                rep.online_only_interrupted += 1;
                (ItemResult::Failed, None)
            }
            _ => {
                rep.interrupted_deletes += 1;
                (ItemResult::Failed, None)
            }
        };
        let detail = (result != ItemResult::Ok).then_some(ErrorDetail::Interrupted.as_str());
        conn.execute(
            "UPDATE cleanup_items SET result = ?2, executed_at_ms = ?3, ledger_id = ?4, error_detail = ?5 WHERE id = ?1 AND result IS NULL",
            params![id, result.as_str(), now, ledger_id, detail],
        )?;
    }
    Ok(rep)
}
