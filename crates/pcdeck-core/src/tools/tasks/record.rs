//! 예약 작업 동작의 기록 — R9 변경 기록(`change_batches`·`setting_changes`, 03 §4.3 v7 DDL)을 **컬럼 그대로** 쓴다(DDL 변경 없음).
//!
//! | 컬럼 | 예약 작업 행의 값 |
//! |---|---|
//! | `change_batches.origin` | 동작 = `apply`, 되돌리기 = `revert`(K-87 — 새 묶음·새 행). 동작 하나 = 묶음 하나·행 하나 |
//! | `change_batches.catalog_version` | [`CATALOG_VERSION`](1) |
//! | `setting_changes.catalog_key` | `tools.tasks.run` · `tools.tasks.stop` · `tools.tasks.enabled` · `tools.tasks.delete`(코드 상수 — winset 은 `tools.%` 행을 보지 않는다, 03 §4.1 허용 키) |
//! | `direction` | `run` · `stop` · `on`/`off` · `delete`/`restore`(되돌리기) |
//! | `target_ref` | 작업 **경로**(`\폴더\이름`)를 F-24.18 가림(SID → `S-1-5-21-*`, 사용자 이름 조각 → `*`) + H-1 정규화 — 명령줄·실행 파일 경로·XML 없음(M-7 ③) |
//! | `scope`·`grade`·`warned`·`irreversible` | `user`·`caution`(T-03 — 실행·중지·끄기·보관한 삭제 = 주의)·0·0 |
//! | `before_json` | 실행·중지 `{"state":…}` / 켜기·끄기 `{"enabled":…}` / 삭제 `{"enabled":…,"state":…}` / 되돌리기(삭제) `{"absent":true}` |
//! | `after_json` | 실행·중지 `{"requested":"run"/"stop"}` / 켜기·끄기 `{"enabled":…}` / 삭제 `{"absent":true}` / 되돌리기(삭제) `{"present":true}` |
//! | `verified_json` | 다시 읽은 값 — 실행·중지 `{"state":…}`, 켜기·끄기 `{"enabled":…,"state":…}`, 삭제·되돌리기 `{"absent":true}`/`{"present":true}` |
//! | `result`·`state` | 성공 = `ok`·`applied`(되돌리기 성공 = `reverted`), 안 바뀜 = `not_applied`, 실패 = `failed`·`not_applied`, 끝을 모름 = `pending`(다음 목록·시작 때 확정) |
//! | `error_code` | `NOT_APPLIED` · `ELEVATION_REQUIRED`(Windows 접근 거부 `E_ACCESSDENIED` 를 바꿔 기록 — D-4 마지막 방어) · 그 밖 HRESULT `0x%08X`(비활성 작업 [실행] = `0x80041326`) · `unknown_after_crash` · 되돌리기 거부 이유(`vault_mismatch`·`vault_principal`·`readback_mismatch`·`target_exists`·`changed_elsewhere`·`target_not_found`·`read_failed`) |
//! | `artifact_ref` | 삭제·되돌리기(삭제) 행만 — 보관 파일의 SHA-256 64소문자(= 파일 이름, M-1 해시 두 곳 중 하나). 경로 아님 |
//!
//! 쓰기 함수는 이 파일의 [`insert_pending`]·[`insert_refused`] 와 R9 `store` 의 `settle_change`·`set_revert_link`·`set_original_state`·`finish_batch` 뿐이다.

use super::model::{CATALOG_KEY_DELETE, CATALOG_VERSION, DIRECTION_DELETE, valid_sha256_hex};
use crate::winset::store::{self, NewBatch};
use crate::winset::types::{ChangeResult, ChangeState, Grade, Origin, Scope};
use rusqlite::{Connection, OptionalExtension, params};

/// 선기록할 행.
#[derive(Clone, Debug)]
pub struct NewRow<'a> {
    pub origin: Origin,
    pub catalog_key: &'static str,
    pub direction: &'static str,
    pub target_ref: &'a str,
    pub before_json: Option<String>,
    pub after_json: String,
    pub artifact_ref: Option<&'a str>,
    /// 되돌리기면 원래 행(그 행에 이 묶음을 잇는다 — 중단 뒤 짝 찾기)
    pub revert_of: Option<i64>,
}

/// 선기록 결과.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Pending {
    pub batch_id: i64,
    pub change_id: i64,
}

/// 묶음 1개 + `pending` 행 1개를 한 트랜잭션으로 먼저 기록한다(F-24.8 ①).
pub fn insert_pending(conn: &Connection, row: &NewRow<'_>, now_ms: i64) -> rusqlite::Result<Pending> {
    let tx = conn.unchecked_transaction()?;
    let batch_id = store::insert_batch(
        &tx,
        &NewBatch {
            origin: row.origin,
            started_at_ms: now_ms,
            item_count: 1,
            risk_item_count: 0,
            risk_confirmed_count: 0,
            catalog_version: CATALOG_VERSION,
            app_version: crate::APP_VERSION,
        },
    )?;
    tx.execute(
        "INSERT INTO setting_changes (batch_id, catalog_key, catalog_version, direction, target_ref, scope, grade, warned, irreversible, \
         before_json, after_json, result, state, artifact_ref) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, 0, 0, ?8, ?9, ?10, ?11, ?12)",
        params![
            batch_id,
            row.catalog_key,
            CATALOG_VERSION,
            row.direction,
            row.target_ref,
            Scope::User.as_str(),
            Grade::Caution.as_str(),
            row.before_json,
            row.after_json,
            ChangeResult::Pending.as_str(),
            ChangeState::Pending.as_str(),
            row.artifact_ref
        ],
    )?;
    let change_id = tx.last_insert_rowid();
    if let Some(original) = row.revert_of {
        store::set_revert_link(&tx, original, batch_id)?;
    }
    tx.commit()?;
    Ok(Pending { batch_id, change_id })
}

/// 실행하지 않은 되돌리기의 기록: 새 묶음·새 행 `not_applied`(바꾼 것 0, `error_code` = 이유), 원래 행 `revert_failed`. 묶음 닫기는 부르는 쪽
/// (`store::finish_batch` — 오류 형식이 다르다).
pub fn insert_refused(conn: &Connection, row: &NewRow<'_>, original: i64, reason: &str, now_ms: i64) -> rusqlite::Result<Pending> {
    let p = insert_pending(conn, row, now_ms)?;
    let tx = conn.unchecked_transaction()?;
    store::settle_change(&tx, p.change_id, ChangeResult::NotApplied, ChangeState::NotApplied, None, Some(reason), None)?;
    store::set_original_state(&tx, original, ChangeState::RevertFailed, None)?;
    tx.commit()?;
    Ok(p)
}

/// 이 도구의 `catalog_key` 인가.
pub fn is_tasks_key(key: &str) -> bool {
    super::model::ALL_KEYS.contains(&key)
}

/// 행의 `target_ref`.
pub fn target_ref_of(conn: &Connection, change_id: i64) -> rusqlite::Result<Option<String>> {
    crate::tools::startup::record::target_ref_of(conn, change_id)
}

/// 행의 `artifact_ref`(64소문자 모양일 때만).
pub fn artifact_ref_of(conn: &Connection, change_id: i64) -> rusqlite::Result<Option<String>> {
    let v: Option<String> = conn
        .query_row("SELECT artifact_ref FROM setting_changes WHERE id = ?1", [change_id], |r| r.get::<_, Option<String>>(0))
        .optional()?
        .flatten();
    Ok(v.filter(|s| valid_sha256_hex(s)))
}

/// 지운 작업 한 줄(목록의 `deleted[]` — 변경 기록의 [되돌리기]).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct DeletedRow {
    pub change_id: i64,
    pub target_ref: String,
    pub state: ChangeState,
}

/// 되돌릴 수 있는 삭제 행(적용 묶음의 성공한 삭제 중 `applied`·`revert_failed`, 새것부터, 최대 `limit`).
pub fn deleted_rows(conn: &Connection, limit: i64) -> rusqlite::Result<Vec<DeletedRow>> {
    let mut st = conn.prepare(
        "SELECT c.id, c.target_ref, c.state FROM setting_changes c JOIN change_batches b ON b.id = c.batch_id \
         WHERE c.catalog_key = ?1 AND c.direction = ?2 AND c.result = 'ok' AND c.state IN ('applied', 'revert_failed') \
         AND b.origin IN ('apply', 'reapply') AND c.target_ref IS NOT NULL AND c.artifact_ref IS NOT NULL ORDER BY c.id DESC LIMIT ?3",
    )?;
    let rows = st.query_map(params![CATALOG_KEY_DELETE, DIRECTION_DELETE, limit.clamp(1, 1_000)], |r| {
        Ok((r.get::<_, i64>(0)?, r.get::<_, String>(1)?, r.get::<_, String>(2)?))
    })?;
    let mut out = Vec::new();
    for row in rows {
        let (change_id, target_ref, state) = row?;
        let Some(state) = ChangeState::parse(&state) else { continue };
        out.push(DeletedRow { change_id, target_ref, state });
    }
    Ok(out)
}

/// 묶음에 남은 `pending` 행 수.
pub fn pending_in_batch(conn: &Connection, batch_id: i64) -> rusqlite::Result<i64> {
    conn.query_row("SELECT count(*) FROM setting_changes WHERE batch_id = ?1 AND result = 'pending'", [batch_id], |r| r.get(0))
}
