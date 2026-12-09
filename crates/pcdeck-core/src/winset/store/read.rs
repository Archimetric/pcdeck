//! 변경 기록 읽기 — 변경 기록 화면(T4)·되돌리기 검사·시작 때 재확정이 쓴다. 값은 `types` 열거형으로 해석하고 CHECK 밖 값이면 오류.
//!
//! **Windows 설정은 자기 행만 본다**([R12-T1b] 2026-11-30 CTO): 같은 표(`setting_changes`)에 도구 동작 행(`catalog_key` 가 `tools.` 로 시작 —
//! 시작 프로그램 `tools.startup.hkcu_run`·`tools.startup.user_folder`)이 함께 들어 있다. 설정 엔진·화면이 쓰는 목록 함수
//! ([`recent_changes`]·[`pending_changes`]·[`revertible_ids`]·[`batch_revertible_ids`])는 [`WINSET_ROWS`] 조건으로 도구 행을 뺀다 — 빼지 않으면
//! [전체 되돌리기]가 도구 행을 "카탈로그에 없는 항목"으로 받아 요청 전체를 거부하고, 시작 때 재확정이 도구 행을 `unknown_after_crash` 로 굳힌다.
//! 도구 행은 그 도구 서비스가 [`pending_tool_changes`]·[`load_change`] 로 스스로 다룬다.
//!
//! 기준을 "카탈로그에 있는 키" 가 아니라 "`tools.` 접두가 아닌 키" 로 둔 까닭: 재확정은 카탈로그에서 사라진 키의 `pending` 행도
//! `unknown_after_crash` 로 닫아야 한다(영구 `pending` 없음 — 불변식 3). 카탈로그 기준이면 그런 행이 영영 남는다. 카탈로그 키는 IF-12 형식상
//! `tools.` 로 시작하지 않는다(시험 `winset_catalog_keys_never_use_the_tools_prefix`).

use crate::winset::types::{ChangeResult, ChangeState, Grade, Origin, Scope};
use rusqlite::{Connection, OptionalExtension, Row, params};

/// Windows 설정 행 조건(도구 동작 행 제외) — 열 이름 앞에 별칭이 붙지 않은 질의용. `LIKE` 의 `_` 는 한 글자 대응이지만 접두 `tools.` 에는 없다.
pub const WINSET_ROWS: &str = "catalog_key NOT LIKE 'tools.%'";

/// 도구 동작 행의 `catalog_key` 접두.
pub const TOOLS_KEY_PREFIX: &str = "tools.";

/// 변경 행 하나(읽기용).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ChangeRow {
    pub id: i64,
    pub batch_id: i64,
    pub catalog_key: String,
    pub direction: String,
    pub scope: Scope,
    pub grade: Grade,
    pub warned: bool,
    pub irreversible: bool,
    pub before_json: Option<String>,
    pub after_json: String,
    pub verified_json: Option<String>,
    pub result: ChangeResult,
    pub error_code: Option<String>,
    pub state: ChangeState,
    pub applied_at_ms: Option<i64>,
    pub reverted_at_ms: Option<i64>,
    pub revert_batch_id: Option<i64>,
}

const COLS: &str = "id, batch_id, catalog_key, direction, scope, grade, warned, irreversible, before_json, after_json, verified_json, \
                    result, error_code, state, applied_at_ms, reverted_at_ms, revert_batch_id";

fn bad_value(i: usize) -> rusqlite::Error {
    rusqlite::Error::InvalidColumnType(i, "value outside CHECK".to_owned(), rusqlite::types::Type::Text)
}

fn row_to_change(r: &Row<'_>) -> rusqlite::Result<ChangeRow> {
    let text = |i: usize| -> rusqlite::Result<String> { r.get(i) };
    Ok(ChangeRow {
        id: r.get(0)?,
        batch_id: r.get(1)?,
        catalog_key: text(2)?,
        direction: text(3)?,
        scope: Scope::parse(&text(4)?).ok_or_else(|| bad_value(4))?,
        grade: Grade::parse(&text(5)?).ok_or_else(|| bad_value(5))?,
        warned: r.get::<_, i64>(6)? == 1,
        irreversible: r.get::<_, i64>(7)? == 1,
        before_json: r.get(8)?,
        after_json: text(9)?,
        verified_json: r.get(10)?,
        result: ChangeResult::parse(&text(11)?).ok_or_else(|| bad_value(11))?,
        error_code: r.get(12)?,
        state: ChangeState::parse(&text(13)?).ok_or_else(|| bad_value(13))?,
        applied_at_ms: r.get(14)?,
        reverted_at_ms: r.get(15)?,
        revert_batch_id: r.get(16)?,
    })
}

pub fn load_change(conn: &Connection, id: i64) -> rusqlite::Result<Option<ChangeRow>> {
    conn.query_row(&format!("SELECT {COLS} FROM setting_changes WHERE id = ?1"), [id], row_to_change).optional()
}

/// 최근 Windows 설정 변경 행(새것부터, 최대 `limit`) — 변경 기록 화면(T4). 도구 동작 행은 빠진다([`WINSET_ROWS`]).
pub fn recent_changes(conn: &Connection, limit: i64) -> rusqlite::Result<Vec<ChangeRow>> {
    let mut st = conn.prepare(&format!("SELECT {COLS} FROM setting_changes WHERE {WINSET_ROWS} ORDER BY id DESC LIMIT ?1"))?;
    st.query_map([limit.clamp(1, 10_000)], row_to_change)?.collect()
}

/// 아직 `pending` 인 Windows 설정 행(오래된 것부터) — 설정 엔진의 시작 때 재확정. 도구 동작 행은 빠진다([`WINSET_ROWS`]).
pub fn pending_changes(conn: &Connection) -> rusqlite::Result<Vec<ChangeRow>> {
    let mut st = conn.prepare(&format!("SELECT {COLS} FROM setting_changes WHERE result = 'pending' AND {WINSET_ROWS} ORDER BY id"))?;
    st.query_map([], row_to_change)?.collect()
}

/// 아직 `pending` 인 도구 동작 행(`catalog_key` 가 `tools.` 로 시작, 오래된 것부터) — 도구 서비스의 재확정. 어느 도구의 행인지는 부르는 쪽이 키로 가른다.
pub fn pending_tool_changes(conn: &Connection) -> rusqlite::Result<Vec<ChangeRow>> {
    let mut st = conn.prepare(&format!("SELECT {COLS} FROM setting_changes WHERE result = 'pending' AND NOT ({WINSET_ROWS}) ORDER BY id"))?;
    st.query_map([], row_to_change)?.collect()
}

/// 되돌릴 수 있는 Windows 설정 원래 행 id(전체 되돌리기 후보 — `apply`·`reapply` 묶음의 `applied`·`revert_failed` 행, 새것부터).
/// 도구 동작 행은 빠진다([`WINSET_ROWS`]).
pub fn revertible_ids(conn: &Connection) -> rusqlite::Result<Vec<i64>> {
    let mut st = conn.prepare(&format!(
        "SELECT c.id FROM setting_changes c JOIN change_batches b ON b.id = c.batch_id \
         WHERE b.origin IN ('apply', 'reapply') AND c.state IN ('applied', 'revert_failed') AND c.{WINSET_ROWS} ORDER BY c.id DESC"
    ))?;
    st.query_map([], |r| r.get(0))?.collect()
}

/// 묶음의 출처.
pub fn batch_origin(conn: &Connection, batch_id: i64) -> rusqlite::Result<Option<Origin>> {
    let o: Option<String> = conn.query_row("SELECT origin FROM change_batches WHERE id = ?1", [batch_id], |r| r.get(0)).optional()?;
    Ok(o.and_then(|s| Origin::parse(&s)))
}

/// 되돌리기 행의 짝(원래 행): 같은 키·몫이고 그 되돌리기 묶음에 이어진 행.
pub fn revert_original(conn: &Connection, revert_row: &ChangeRow) -> rusqlite::Result<Option<i64>> {
    conn.query_row(
        "SELECT id FROM setting_changes WHERE revert_batch_id = ?1 AND catalog_key = ?2 AND scope = ?3 AND id <> ?4 ORDER BY id DESC LIMIT 1",
        params![revert_row.batch_id, revert_row.catalog_key, revert_row.scope.as_str(), revert_row.id],
        |r| r.get(0),
    )
    .optional()
}

/// 닫히지 않은 묶음 중 `pending` 행이 없는 것.
pub fn closable_batches(conn: &Connection) -> rusqlite::Result<Vec<i64>> {
    let mut st = conn.prepare(
        "SELECT b.id FROM change_batches b WHERE b.finished_at_ms IS NULL \
         AND NOT EXISTS (SELECT 1 FROM setting_changes c WHERE c.batch_id = b.id AND c.result = 'pending') ORDER BY b.id",
    )?;
    st.query_map([], |r| r.get(0))?.collect()
}

/// 묶음 시작 시각(변경 기록 화면의 시각 칸).
pub fn batch_started_ms(conn: &Connection, batch_id: i64) -> rusqlite::Result<Option<i64>> {
    conn.query_row("SELECT started_at_ms FROM change_batches WHERE id = ?1", [batch_id], |r| r.get(0)).optional()
}

/// 한 적용 묶음에서 되돌릴 수 있는 Windows 설정 행 id(`applied`·`revert_failed`, 오래된 것부터) — [묶음 되돌리기]. 도구 동작 묶음이면 빈 목록
/// (화면에는 "되돌릴 수 있는 행이 없음").
pub fn batch_revertible_ids(conn: &Connection, batch_id: i64) -> rusqlite::Result<Vec<i64>> {
    let mut st = conn.prepare(&format!(
        "SELECT c.id FROM setting_changes c JOIN change_batches b ON b.id = c.batch_id \
         WHERE c.batch_id = ?1 AND b.origin IN ('apply', 'reapply') AND c.state IN ('applied', 'revert_failed') AND c.{WINSET_ROWS} ORDER BY c.id"
    ))?;
    st.query_map([batch_id], |r| r.get(0))?.collect()
}

#[cfg(test)]
mod tests {
    use super::TOOLS_KEY_PREFIX;

    /// [`super::WINSET_ROWS`] 가 설정 행을 잘못 빼지 않으려면 내장 카탈로그 키가 도구 접두로 시작하지 않아야 한다.
    #[test]
    fn winset_catalog_keys_never_use_the_tools_prefix() {
        assert!(!crate::winset::items::ITEMS.is_empty());
        for item in crate::winset::items::ITEMS {
            assert!(!item.key.to_ascii_lowercase().starts_with(TOOLS_KEY_PREFIX), "{}", item.key);
        }
    }
}
