//! 기본 앱 제거의 기록 — R9 변경 기록(`change_batches`·`setting_changes`, 03 §4.3 v7 DDL)을 **컬럼 그대로** 쓴다(DDL 변경 없음).
//!
//! | 컬럼 | 기본 앱 제거 행의 값 |
//! |---|---|
//! | `change_batches.origin` | `apply`(제거 요청 하나 = 묶음 하나, 요청한 패키지마다 행 하나) |
//! | `change_batches.item_count`·`risk_item_count`·`risk_confirmed_count` | 행 수 · 위험 I 행 수 · 위험 확인 토큰으로 확인된 행 수(= 위험 I 행 수 — 토큰 없이는 기록 전에 거부) |
//! | `change_batches.catalog_version` | [`CATALOG_VERSION`] |
//! | `setting_changes.catalog_key` | `tools.apps.remove`(코드 상수 [`CATALOG_KEY_REMOVE`] — winset 은 `tools.%` 행을 보지 않는다) |
//! | `direction` | `remove` |
//! | `target_ref` | 패키지 **패밀리 이름**을 F-24.18 가림(SID → `S-1-5-21-*`, 사용자 이름 조각 → `*`) + H-1 정규화 — 표시 이름·경로 없음(M-7 ③) |
//! | `scope` | `user`(지금 사용자 몫만) |
//! | `grade`·`risk_reasons`·`warned`·`irreversible` | 재설치 확인 앱 = `caution`·NULL·0·0 / 미확인 앱 = `risk`·`I`·1·1(경고 창 토큰을 거친 뒤에만 기록 — DB CHECK) |
//! | `before_json` | `{"full_name":"…","version":"a.b.c.d"}`(제거 전 패키지) |
//! | `after_json` | `{"absent":true}` |
//! | `verified_json` | 다시 열거한 결과 — 없어졌으면 `{"absent":true}`, 남아 있으면 `{"full_name":…,"version":…}` |
//! | `result`·`state` | 성공 = `ok` + (주의 `applied` / 위험 I `irreversible` — 03 §6.x 상태표), 남아 있음 = `not_applied`·`NOT_APPLIED`, 실패 = `failed` + `error_code` |
//! | `error_code` | `NOT_APPLIED` · `APP_RUNNING`(제거 직전 검사에서 실행 중 — 제거 호출 없음) · `ELEVATION_REQUIRED`(E_ACCESSDENIED) · 그 밖 실패 HRESULT `0x%08X`(닫힌 모양) |
//! | `artifact_ref` | 쓰지 않음(NULL) |
//! | 재설치 감지 | 다음 열거에서 그 패밀리가 다시 보이면 원래 행 `state` = `reverted`(F-33.6) — `set_original_state` 만(값 칸을 덮어쓰지 않는다) |
//!
//! "제거할 수 없음" 표시는 이 표의 `result='failed'` 행의 `target_ref`(패밀리 이름)로만 판정한다 — 따로 저장하는 칸은 없다(D-3 "DB 에는 패키지 패밀리 이름만").

use super::model::{AppGrade, CATALOG_KEY_REMOVE, CATALOG_VERSION, DIRECTION_REMOVE, RISK_REASON_IRREVERSIBLE, encode_absent};
use crate::winset::store::{self, NewBatch};
use crate::winset::types::{ChangeResult, ChangeState, Grade, Origin, Scope};
use rusqlite::{Connection, params};
use std::collections::BTreeSet;

/// 선기록할 행 하나.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct NewRow {
    pub target_ref: String,
    pub grade: AppGrade,
    pub before_json: String,
}

/// 선기록 결과(묶음 + 요청 순서대로 행 id).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Pending {
    pub batch_id: i64,
    pub change_ids: Vec<i64>,
}

/// 묶음 1개 + `pending` 행 N개를 한 트랜잭션으로 먼저 기록한다(F-24.8 ①). 위험 I 행은 경고 창 토큰을 거친 뒤에만 이 함수에 온다(`warned=1`).
pub fn insert_pending(conn: &Connection, rows: &[NewRow], now_ms: i64) -> rusqlite::Result<Pending> {
    let risk = i64::try_from(rows.iter().filter(|r| r.grade.is_risk()).count()).unwrap_or(i64::MAX);
    let tx = conn.unchecked_transaction()?;
    let batch_id = store::insert_batch(
        &tx,
        &NewBatch {
            origin: Origin::Apply,
            started_at_ms: now_ms,
            item_count: i64::try_from(rows.len()).unwrap_or(i64::MAX),
            risk_item_count: risk,
            risk_confirmed_count: risk,
            catalog_version: CATALOG_VERSION,
            app_version: crate::APP_VERSION,
        },
    )?;
    let after = encode_absent();
    let mut change_ids = Vec::with_capacity(rows.len());
    for r in rows {
        let (grade, reasons, warned, irreversible) = match r.grade {
            AppGrade::Caution => (Grade::Caution, None, 0i64, 0i64),
            AppGrade::RiskIrreversible => (Grade::Risk, Some(RISK_REASON_IRREVERSIBLE), 1, 1),
        };
        tx.execute(
            "INSERT INTO setting_changes (batch_id, catalog_key, catalog_version, direction, target_ref, scope, grade, risk_reasons, warned, \
             irreversible, before_json, after_json, result, state) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12, ?13, ?14)",
            params![
                batch_id,
                CATALOG_KEY_REMOVE,
                CATALOG_VERSION,
                DIRECTION_REMOVE,
                r.target_ref,
                Scope::User.as_str(),
                grade.as_str(),
                reasons,
                warned,
                irreversible,
                r.before_json,
                after,
                ChangeResult::Pending.as_str(),
                ChangeState::Pending.as_str()
            ],
        )?;
        change_ids.push(tx.last_insert_rowid());
    }
    tx.commit()?;
    Ok(Pending { batch_id, change_ids })
}

/// 성공한 제거의 행 상태(03 상태표 — 위험 I 성공 = `irreversible`, 주의 성공 = `applied`).
pub fn success_state(grade: Grade) -> ChangeState {
    if grade == Grade::Risk { ChangeState::Irreversible } else { ChangeState::Applied }
}

/// 이 도구의 `catalog_key` 인가.
pub fn is_apps_key(key: &str) -> bool {
    key == CATALOG_KEY_REMOVE
}

/// 전에 Windows 가 제거를 거부한 패밀리(가린 `target_ref`) — "제거할 수 없음" 표시(D-3).
pub fn failed_targets(conn: &Connection) -> rusqlite::Result<BTreeSet<String>> {
    let mut st = conn.prepare("SELECT DISTINCT target_ref FROM setting_changes WHERE catalog_key = ?1 AND result = 'failed' AND target_ref IS NOT NULL")?;
    st.query_map([CATALOG_KEY_REMOVE], |r| r.get::<_, String>(0))?.collect()
}

/// 제거에 성공했고 아직 다시 설치되지 않은 행(패밀리마다 가장 새 행 하나, 새것부터, 최대 `limit`).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RemovedRow {
    pub change_id: i64,
    pub target_ref: String,
    pub grade: Grade,
    pub state: ChangeState,
}

pub fn removed_rows(conn: &Connection, limit: i64) -> rusqlite::Result<Vec<RemovedRow>> {
    let mut st = conn.prepare(
        "SELECT c.id, c.target_ref, c.grade, c.state FROM setting_changes c \
         WHERE c.catalog_key = ?1 AND c.result = 'ok' AND c.state IN ('applied', 'irreversible') AND c.target_ref IS NOT NULL \
         AND c.id = (SELECT max(d.id) FROM setting_changes d WHERE d.catalog_key = ?1 AND d.result = 'ok' AND d.target_ref = c.target_ref) \
         ORDER BY c.id DESC LIMIT ?2",
    )?;
    let rows = st.query_map(params![CATALOG_KEY_REMOVE, limit.clamp(1, 1_000)], |r| {
        let grade: String = r.get(2)?;
        let state: String = r.get(3)?;
        Ok((r.get::<_, i64>(0)?, r.get::<_, String>(1)?, grade, state))
    })?;
    let mut out = Vec::new();
    for row in rows {
        let (change_id, target_ref, grade, state) = row?;
        let (Some(grade), Some(state)) = (Grade::parse(&grade), ChangeState::parse(&state)) else { continue };
        out.push(RemovedRow { change_id, target_ref, grade, state });
    }
    Ok(out)
}

/// 다시 설치된 것을 본 행을 `reverted` 로(F-33.6) — 그 행의 `state`·`reverted_at_ms` 만.
pub fn mark_reverted(conn: &Connection, change_id: i64, now_ms: i64) -> rusqlite::Result<usize> {
    store::set_original_state(conn, change_id, ChangeState::Reverted, Some(now_ms))
}

/// 묶음에 남은 `pending` 행 수.
pub fn pending_in_batch(conn: &Connection, batch_id: i64) -> rusqlite::Result<i64> {
    conn.query_row("SELECT count(*) FROM setting_changes WHERE batch_id = ?1 AND result = 'pending'", [batch_id], |r| r.get(0))
}

/// 행의 `target_ref`.
pub fn target_ref_of(conn: &Connection, change_id: i64) -> rusqlite::Result<Option<String>> {
    crate::tools::startup::record::target_ref_of(conn, change_id)
}
