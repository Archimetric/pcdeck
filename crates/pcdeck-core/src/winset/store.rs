//! `change_batches`·`setting_changes` 읽기·쓰기 (03 §4.3 v1.2, F-24.8 · K-87).
//!
//! 규칙: 값은 [`super::types`] 열거형으로만 쓴다(CHECK 밖 문자열 0). 원래 행(적용 행)에 되돌리기가 바꾸는 칸은 `state`·
//! `reverted_at_ms`·`revert_batch_id` 셋뿐이다([`set_revert_link`]·[`set_original_state`]) — `result`·`verified_json`·
//! `error_code`·값 칸을 덮어쓰는 함수는 이 파일에 없다(불변식 4). 묶음을 닫을 때 `setting_change` 1행을 같은 트랜잭션에서 남긴다.
//! 되돌려짐 점검([`drift`], R13 T-C)이 원래 행에 바꾸는 칸은 `state`(`applied` → `reverted_by_windows`)·`drift_detected_at_ms`·`drift_dismissed` 뿐이다.

pub mod drift;
mod read;

pub use read::{
    ChangeRow, TOOLS_KEY_PREFIX, WINSET_ROWS, batch_origin, batch_revertible_ids, batch_started_ms, closable_batches, load_change,
    pending_changes, pending_tool_changes, recent_changes, revert_original, revertible_ids,
};

use super::types::{ChangeResult, ChangeState, Grade, Origin, Scope};
use crate::event_log::{self, Actor, EventKind, EventRecord, Level};
use rusqlite::{Connection, OptionalExtension, params};

/// 새 묶음.
pub struct NewBatch {
    pub origin: Origin,
    pub started_at_ms: i64,
    pub item_count: i64,
    pub risk_item_count: i64,
    pub risk_confirmed_count: i64,
    pub catalog_version: i64,
    pub app_version: &'static str,
}

/// R9 묶음은 관리자 동작을 실행하지 않는다 → `needs_elevation=0`·`elevation_result='not_needed'`·`restore_point_result` 기본값.
pub fn insert_batch(conn: &Connection, b: &NewBatch) -> rusqlite::Result<i64> {
    conn.execute(
        "INSERT INTO change_batches (started_at_ms, origin, actor, item_count, risk_item_count, risk_confirmed_count, \
         needs_elevation, elevation_result, catalog_version, app_version) VALUES (?1, ?2, 'user', ?3, ?4, ?5, 0, 'not_needed', ?6, ?7)",
        params![b.started_at_ms, b.origin.as_str(), b.item_count, b.risk_item_count, b.risk_confirmed_count, b.catalog_version, b.app_version],
    )?;
    Ok(conn.last_insert_rowid())
}

/// 새 변경 행(선기록). `result`·`state` 는 보통 `pending`, 실행하지 않을 행(PC 몫·위험 제외·조건 밖)은 처음부터 최종값.
pub struct NewChange<'a> {
    pub batch_id: i64,
    pub catalog_key: &'a str,
    pub catalog_version: i64,
    pub direction: &'a str,
    pub scope: Scope,
    pub grade: Grade,
    pub risk_reasons: Option<&'static str>,
    pub warned: bool,
    pub irreversible: bool,
    pub before_json: Option<String>,
    pub after_json: String,
    pub result: ChangeResult,
    pub state: ChangeState,
    pub error_code: Option<String>,
}

pub fn insert_change(conn: &Connection, c: &NewChange<'_>) -> rusqlite::Result<i64> {
    conn.execute(
        "INSERT INTO setting_changes (batch_id, catalog_key, catalog_version, direction, scope, grade, risk_reasons, warned, \
         irreversible, before_json, after_json, result, error_code, state) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12, ?13, ?14)",
        params![
            c.batch_id,
            c.catalog_key,
            c.catalog_version,
            c.direction,
            c.scope.as_str(),
            c.grade.as_str(),
            c.risk_reasons,
            i64::from(c.warned),
            i64::from(c.irreversible),
            c.before_json,
            c.after_json,
            c.result.as_str(),
            c.error_code,
            c.state.as_str()
        ],
    )?;
    Ok(conn.last_insert_rowid())
}

/// `pending` 행의 결과 확정(그 행 자신 — 선기록한 행만). `pending` 이 아닌 행은 바꾸지 않는다(반환 = 바뀐 행 수).
pub fn settle_change(
    conn: &Connection,
    id: i64,
    result: ChangeResult,
    state: ChangeState,
    verified_json: Option<&str>,
    error_code: Option<&str>,
    applied_at_ms: Option<i64>,
) -> rusqlite::Result<usize> {
    conn.execute(
        "UPDATE setting_changes SET result = ?2, state = ?3, verified_json = ?4, error_code = ?5, applied_at_ms = ?6 \
         WHERE id = ?1 AND result = 'pending'",
        params![id, result.as_str(), state.as_str(), verified_json, error_code, applied_at_ms],
    )
}

/// 되돌리기 선기록: 원래 행에 그 되돌리기 묶음을 잇는다(중단 뒤 재확정이 짝을 찾는 열쇠).
pub fn set_revert_link(conn: &Connection, original_id: i64, revert_batch_id: i64) -> rusqlite::Result<usize> {
    conn.execute("UPDATE setting_changes SET revert_batch_id = ?2 WHERE id = ?1", params![original_id, revert_batch_id])
}

/// 원래 행의 상태(되돌림 결과) — `state`·`reverted_at_ms` 만.
pub fn set_original_state(conn: &Connection, original_id: i64, state: ChangeState, reverted_at_ms: Option<i64>) -> rusqlite::Result<usize> {
    conn.execute(
        "UPDATE setting_changes SET state = ?2, reverted_at_ms = COALESCE(?3, reverted_at_ms) WHERE id = ?1",
        params![original_id, state.as_str(), reverted_at_ms],
    )
}

/// 묶음 결과 집계(`setting_change` detail 과 같은 칸).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct BatchCounts {
    pub item_count: i64,
    pub ok_count: i64,
    /// `not_applied` + `unsupported_here`
    pub not_applied_count: i64,
    pub failed_count: i64,
    /// `skipped` + `declined` + `protected`
    pub skipped_count: i64,
    pub risk_count: i64,
}

/// 묶음을 닫는다: `finished_at_ms` + `setting_change` 1행(한 트랜잭션). 이미 닫혔으면 아무것도 하지 않고 `None`.
pub fn finish_batch(conn: &Connection, batch_id: i64, now_ms: i64) -> Result<Option<BatchCounts>, event_log::EventLogError> {
    let tx = conn.unchecked_transaction()?;
    let open: Option<String> = tx
        .query_row("SELECT origin FROM change_batches WHERE id = ?1 AND finished_at_ms IS NULL", [batch_id], |r| r.get(0))
        .optional()?;
    let Some(origin) = open else { return Ok(None) };
    let c = tx.query_row(
        "SELECT count(*), \
           coalesce(sum(result = 'ok'), 0), coalesce(sum(result IN ('not_applied', 'unsupported_here')), 0), \
           coalesce(sum(result = 'failed'), 0), coalesce(sum(result IN ('skipped', 'declined', 'protected')), 0), \
           coalesce(sum(grade = 'risk'), 0) FROM setting_changes WHERE batch_id = ?1",
        [batch_id],
        |r| {
            Ok(BatchCounts {
                item_count: r.get(0)?,
                ok_count: r.get(1)?,
                not_applied_count: r.get(2)?,
                failed_count: r.get(3)?,
                skipped_count: r.get(4)?,
                risk_count: r.get(5)?,
            })
        },
    )?;
    tx.execute("UPDATE change_batches SET finished_at_ms = ?2 WHERE id = ?1", params![batch_id, now_ms])?;
    let level = if c.not_applied_count + c.failed_count > 0 { Level::Warn } else { Level::Info };
    let rec = EventRecord::new(EventKind::SettingChange, level, Actor::User, now_ms)
        .detail("batch_id", batch_id)
        .detail("origin", origin.as_str())
        .detail("item_count", c.item_count)
        .detail("ok_count", c.ok_count)
        .detail("not_applied_count", c.not_applied_count)
        .detail("failed_count", c.failed_count)
        .detail("skipped_count", c.skipped_count)
        .detail("risk_count", c.risk_count)
        .detail("elevated", 0i64);
    event_log::write(&tx, &rec)?;
    tx.commit()?;
    Ok(Some(c))
}
