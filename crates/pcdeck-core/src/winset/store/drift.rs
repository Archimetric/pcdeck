//! 되돌려짐 점검의 읽기·쓰기 (F-37.2·37.3, SPEC-R13 D-13, 03 §4.4 v1.2 `reverted_by_windows`).
//!
//! - **점검 대상**([`drift_candidates`]): 항목(키·몫)마다 **가장 최근 행**이 `state='applied'` 이고 그 묶음이 `origin IN ('apply','reapply')`
//!   인 Windows 설정 행. 되돌리기 묶음의 새 행(`reverted`)이나 진행 중 행(`pending`)이 더 최근이면 그 항목은 대상이 아니다.
//! - **알릴 행**([`active_drifts`]): 가장 최근 행이 `reverted_by_windows` 이고 `drift_dismissed=0`. [다시 적용] 으로 새 묶음이 생기면 새 행이
//!   가장 최근이 되어 목록에서 빠진다(옛 행의 상태는 그대로 — 03 §4.4 "[무시] … 상태는 유지").
//! - 원래 행에 이 파일이 바꾸는 칸은 `state`(`applied` → `reverted_by_windows` 한 방향)·`drift_detected_at_ms`·`drift_dismissed` 셋뿐이다.
//!   값 칸(`before_json`·`after_json`·`verified_json`)·`result`·`error_code` 는 건드리지 않는다(store 불변식 4).

use super::read::WINSET_ROWS;
use crate::winset::types::{Grade, Scope};
use rusqlite::{Connection, Row, params};

/// 점검 대상 한 행.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct DriftCandidate {
    pub id: i64,
    pub catalog_key: String,
    pub direction: String,
    pub scope: Scope,
    pub after_json: String,
}

/// 되돌려진 채 알릴 행 하나(화면 목록·알림 수).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct DriftRow {
    pub id: i64,
    pub catalog_key: String,
    pub direction: String,
    pub scope: Scope,
    pub grade: Grade,
    pub after_json: String,
    pub detected_at_ms: Option<i64>,
}

/// 같은 (키·몫)의 가장 최근 행인가 — 별칭 `c` 의 행에 붙이는 조건.
const LATEST_OF_ITEM: &str = "c.id = (SELECT max(x.id) FROM setting_changes x WHERE x.catalog_key = c.catalog_key AND x.scope = c.scope)";

fn bad_value(i: usize) -> rusqlite::Error {
    rusqlite::Error::InvalidColumnType(i, "value outside CHECK".to_owned(), rusqlite::types::Type::Text)
}

/// 점검 대상(키·몫 순서 — 회차를 넘겨 이어 볼 때 순서가 같아야 한다).
pub fn drift_candidates(conn: &Connection) -> rusqlite::Result<Vec<DriftCandidate>> {
    let mut st = conn.prepare(&format!(
        "SELECT c.id, c.catalog_key, c.direction, c.scope, c.after_json FROM setting_changes c JOIN change_batches b ON b.id = c.batch_id \
         WHERE c.state = 'applied' AND b.origin IN ('apply', 'reapply') AND c.{WINSET_ROWS} AND {LATEST_OF_ITEM} \
         ORDER BY c.catalog_key, c.scope"
    ))?;
    st.query_map([], |r| {
        let scope: String = r.get(3)?;
        Ok(DriftCandidate {
            id: r.get(0)?,
            catalog_key: r.get(1)?,
            direction: r.get(2)?,
            scope: Scope::parse(&scope).ok_or_else(|| bad_value(3))?,
            after_json: r.get(4)?,
        })
    })?
    .collect()
}

/// `applied` → `reverted_by_windows` + 발견 시각. 이미 다른 상태면 바꾸지 않는다(반환 = 바뀐 행 수).
pub fn mark_drifted(conn: &Connection, id: i64, now_ms: i64) -> rusqlite::Result<usize> {
    conn.execute(
        "UPDATE setting_changes SET state = 'reverted_by_windows', drift_detected_at_ms = ?2 WHERE id = ?1 AND state = 'applied'",
        params![id, now_ms],
    )
}

fn row_to_drift(r: &Row<'_>) -> rusqlite::Result<DriftRow> {
    let scope: String = r.get(3)?;
    let grade: String = r.get(4)?;
    Ok(DriftRow {
        id: r.get(0)?,
        catalog_key: r.get(1)?,
        direction: r.get(2)?,
        scope: Scope::parse(&scope).ok_or_else(|| bad_value(3))?,
        grade: Grade::parse(&grade).ok_or_else(|| bad_value(4))?,
        after_json: r.get(5)?,
        detected_at_ms: r.get(6)?,
    })
}

/// 알릴 행(새로 발견한 것부터). [무시]·[다시 적용] 한 항목은 빠진다.
pub fn active_drifts(conn: &Connection) -> rusqlite::Result<Vec<DriftRow>> {
    let mut st = conn.prepare(&format!(
        "SELECT c.id, c.catalog_key, c.direction, c.scope, c.grade, c.after_json, c.drift_detected_at_ms FROM setting_changes c \
         WHERE c.state = 'reverted_by_windows' AND c.drift_dismissed = 0 AND c.{WINSET_ROWS} AND {LATEST_OF_ITEM} \
         ORDER BY c.drift_detected_at_ms DESC, c.id DESC"
    ))?;
    st.query_map([], row_to_drift)?.collect()
}

/// 한 행이 지금 알릴 행인가([`active_drifts`] 의 조건 그대로 — [다시 적용]·[무시] 요청 검사).
pub fn active_drift(conn: &Connection, id: i64) -> rusqlite::Result<Option<DriftRow>> {
    Ok(active_drifts(conn)?.into_iter().find(|d| d.id == id))
}

/// [무시]: 그 행들을 다시 알리지 않는다(상태는 `reverted_by_windows` 그대로). 반환 = 바뀐 행 수.
pub fn dismiss(conn: &Connection, ids: &[i64]) -> rusqlite::Result<usize> {
    let mut n = 0;
    for id in ids {
        n += conn.execute(
            "UPDATE setting_changes SET drift_dismissed = 1 WHERE id = ?1 AND state = 'reverted_by_windows' AND drift_dismissed = 0",
            [id],
        )?;
    }
    Ok(n)
}

/// 막대 알림의 [무시]: 그 알림을 만들 때(`up_to_ms`)까지 발견한 알릴 행을 모두 무시로. 반환 = 바뀐 행 수.
pub fn dismiss_detected_up_to(conn: &Connection, up_to_ms: i64) -> rusqlite::Result<usize> {
    let ids: Vec<i64> =
        active_drifts(conn)?.into_iter().filter(|d| d.detected_at_ms.is_some_and(|t| t <= up_to_ms)).map(|d| d.id).collect();
    dismiss(conn, &ids)
}
