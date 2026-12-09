//! 스캔 기록 — `cleanup_scans` 1행 + `cleanup_items` 묶음 쓰기(MASTERPLAN-R3 D-3: 2,000행 묶음). 경로는 로컬 DB 에만
//! 있다(§4.1). `requested_by_device_id` 는 언제나 NULL(원격 정리는 R5b).

use super::finalize::ItemRow;
use crate::storage::types::{ScanScope, ScanStatus};
use rusqlite::{Connection, params};

/// 한 트랜잭션에 쓰는 행 수.
pub const WRITE_BATCH: usize = 2_000;

/// `cleanup_scans` 에 `running` 행을 넣고 id 를 돌려준다.
pub fn insert_scan(conn: &Connection, scope: ScanScope, root_path: Option<&str>, started_at_ms: i64) -> rusqlite::Result<i64> {
    conn.execute(
        "INSERT INTO cleanup_scans (started_at_ms, scope, root_path, status, bytes_seen, item_count, requested_by_device_id)
         VALUES (?1, ?2, ?3, 'running', 0, 0, NULL)",
        params![started_at_ms, scope.as_str(), root_path],
    )?;
    Ok(conn.last_insert_rowid())
}

/// 스캔 행 마감.
pub fn finish_scan(
    conn: &Connection,
    scan_id: i64,
    status: ScanStatus,
    finished_at_ms: i64,
    bytes_seen: u64,
    item_count: u64,
) -> rusqlite::Result<()> {
    conn.execute(
        "UPDATE cleanup_scans SET status = ?2, finished_at_ms = ?3, bytes_seen = ?4, item_count = ?5 WHERE id = ?1",
        params![
            scan_id,
            status.as_str(),
            finished_at_ms,
            i64::try_from(bytes_seen).unwrap_or(i64::MAX),
            i64::try_from(item_count).unwrap_or(i64::MAX)
        ],
    )?;
    Ok(())
}

/// 항목 행들을 [`WRITE_BATCH`] 씩 나눠 쓴다(묶음마다 커밋).
pub fn insert_items(conn: &Connection, scan_id: i64, rows: &[ItemRow]) -> rusqlite::Result<usize> {
    let mut written = 0usize;
    for chunk in rows.chunks(WRITE_BATCH) {
        let tx = conn.unchecked_transaction()?;
        {
            let mut st = tx.prepare(
                "INSERT INTO cleanup_items (scan_id, rule_id, path, category, size_bytes, last_modified_at_ms, proposed_action,
                 recommended, selected, explanation_ko, error_detail)
                 VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, 0, ?9, ?10)",
            )?;
            for r in chunk {
                st.execute(params![
                    scan_id,
                    r.rule_id,
                    r.path,
                    r.category.as_str(),
                    r.size_bytes,
                    r.last_modified_at_ms,
                    r.proposed_action.as_str(),
                    i64::from(r.recommended),
                    r.explanation.encode(),
                    r.error_detail.map(|e| e.as_str()),
                ])?;
                written += 1;
            }
        }
        tx.commit()?;
    }
    Ok(written)
}
