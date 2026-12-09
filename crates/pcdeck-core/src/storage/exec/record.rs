//! 실행 기록 — 의도 먼저, 결과 나중(MASTERPLAN-R3 D-6 ①·⑥·5).

use super::{ExecOutcome, ItemOutcome};
use crate::event_log::{self, Actor, EventKind, EventRecord, Level};
use crate::storage::pathguard::{NormPath, normalize};
use crate::storage::preview::ItemRecord;
use crate::storage::types::{ExecutedAction, ProposedAction};
use rusqlite::{Connection, OptionalExtension, params};
use std::path::Path;

/// 의도 기록: 항목마다 `selected=1`·`executed_action`·`result=NULL` 을 한 트랜잭션으로. 한 행이라도 이미 실행된 것이면
/// 전부 되감고 거부(`already_executed`). [R12-T5] 되돌릴 수 없는 항목(`delete_irreversible`)은 같은 문장에서 `risk_confirmed=1`
/// (호출자 `exec::execute` 가 위험 확인 증서를 이미 대조했다 — DDL CHECK 가 이 칸 없이 실행된 행을 거부한다).
pub(crate) fn record_intent(conn: &Connection, items: &[(ItemRecord, ExecutedAction)], _now: i64) -> Result<(), super::ExecError> {
    let tx = conn.unchecked_transaction()?;
    for (it, intent) in items {
        let confirmed = i64::from(it.proposed_action == Some(ProposedAction::DeleteIrreversible));
        let n = tx.execute(
            "UPDATE cleanup_items SET selected = 1, executed_action = ?2, result = NULL, executed_at_ms = NULL,
             risk_confirmed = CASE WHEN ?3 = 1 THEN 1 ELSE risk_confirmed END
             WHERE id = ?1 AND executed_action IS NULL",
            params![it.id, intent.as_str(), confirmed],
        )?;
        if n != 1 {
            return Err(super::ExecError::Invalid("already_executed"));
        }
    }
    tx.commit()?;
    Ok(())
}

/// 결과 커밋(`result`·`executed_at_ms`·`ledger_id`·`error_detail` — 짧은 코드만).
pub(crate) fn record_result(conn: &Connection, o: &ItemOutcome, now: i64) -> rusqlite::Result<()> {
    conn.execute(
        "UPDATE cleanup_items SET result = ?2, executed_at_ms = ?3, ledger_id = ?4, error_detail = ?5 WHERE id = ?1",
        params![o.item_id, o.result.as_str(), now, o.ledger_id, o.error_detail.map(|d| d.as_str())],
    )?;
    Ok(())
}

/// 폴더 스캔이면 그 루트(사용자가 고른 폴더 = 허용 루트, F-03.7).
pub(crate) fn scan_root(conn: &Connection, scan_id: i64) -> rusqlite::Result<Option<NormPath>> {
    let row: Option<(String, Option<String>)> = conn
        .query_row("SELECT scope, root_path FROM cleanup_scans WHERE id = ?1", params![scan_id], |r| Ok((r.get(0)?, r.get(1)?)))
        .optional()?;
    Ok(match row {
        Some((scope, Some(root))) if scope == "folder" => normalize(Path::new(&root)).ok(),
        _ => None,
    })
}

fn n(v: u64) -> i64 {
    i64::try_from(v).unwrap_or(i64::MAX)
}

/// 결과 요약 `cleanup_event`(경로 없음).
pub(crate) fn log_summary(conn: &Connection, o: &ExecOutcome, now: i64) {
    let rec = EventRecord::new(EventKind::CleanupEvent, Level::Info, Actor::User, now)
        .detail("ok_count", n(o.ok_count))
        .detail("locked_count", n(o.locked_count))
        .detail("changed_count", n(o.changed_count))
        .detail("failed_count", n(o.failed_count + o.refused_count))
        .detail("bytes_total", n(o.bytes_total));
    let _ = event_log::write(conn, &rec);
}
