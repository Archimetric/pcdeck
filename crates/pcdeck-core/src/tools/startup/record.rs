//! 시작 프로그램 변경의 기록 — R9 변경 기록(`change_batches`·`setting_changes`, 03 §4.3 v7 DDL)을 **컬럼 그대로** 쓴다(DDL 변경 없음).
//!
//! | 컬럼 | 시작 프로그램 행의 값 |
//! |---|---|
//! | `change_batches.origin` | 스위치 = `apply`, 되돌리기 = `revert`(K-87 — 새 묶음·새 행) |
//! | `change_batches.catalog_version` | [`CATALOG_VERSION`](이 도구 동작 정의의 판, 1) |
//! | `setting_changes.catalog_key` | 자리 키 — HKCU Run = `tools.startup.hkcu_run`, 내 시작 폴더 = `tools.startup.user_folder`(코드 상수 두 개) |
//! | `direction` | `on`·`off` |
//! | `target_ref` | 값 이름을 F-24.18 가림(SID → `S-1-5-21-*`, 사용자 이름 조각 → `*`) + H-1 정규화한 글자 — 경로·명령줄 없음 |
//! | `scope`·`grade`·`warned`·`irreversible` | `user`·`safe`·0·0 |
//! | `before_json` | 쓰기 전 `StartupApproved` 값 — `{"absent":true}` 또는 `{"binary":"<16진 전체>"}` |
//! | `after_json` | 우리가 쓴 바이트 `{"binary":"…"}` |
//! | `verified_json` | 다시 읽은 값(같은 형식) |
//! | `result`·`state`·`error_code` | R9 와 같은 값 집합(`NOT_APPLIED`·OS 오류 번호 문자열) |
//! | `artifact_ref` | 쓰지 않음(NULL) |
//!
//! 쓰기 함수는 이 파일의 [`insert_pending`](선기록 — `target_ref` 를 함께 넣어야 해서 R9 `store::insert_change` 대신 같은 열거형 값으로 직접
//! INSERT)과 R9 `store` 의 `settle_change`·`set_revert_link`·`set_original_state`·`finish_batch` 뿐이다(원래 행의 값 칸을 덮어쓰지 않는다).

use super::model::{CATALOG_KEY_FOLDER, CATALOG_KEY_RUN, CATALOG_VERSION, UserSlot};
use crate::winset::store::{self, NewBatch};
use crate::winset::types::{ChangeResult, ChangeState, Grade, Origin, Scope};
use rusqlite::{Connection, OptionalExtension, params};

/// 선기록 결과.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Pending {
    pub batch_id: i64,
    pub change_id: i64,
}

/// 묶음 1개 + `pending` 행 1개를 한 트랜잭션으로 먼저 기록한다(F-24.8 ①). 되돌리기면 원래 행에 그 묶음을 잇는다(중단 뒤 짝 찾기).
/// `before_json` = `None` 은 "읽지 못함"(03 §4.1 — NULL), 값이 없었으면 `{"absent":true}`.
#[allow(clippy::too_many_arguments)]
pub fn insert_pending(
    conn: &Connection,
    origin: Origin,
    slot: UserSlot,
    direction: &str,
    target_ref: &str,
    before_json: Option<&str>,
    after_json: &str,
    revert_of: Option<i64>,
    now_ms: i64,
) -> rusqlite::Result<Pending> {
    let tx = conn.unchecked_transaction()?;
    let batch_id = store::insert_batch(
        &tx,
        &NewBatch {
            origin,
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
         before_json, after_json, result, state) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, 0, 0, ?8, ?9, ?10, ?11)",
        params![
            batch_id,
            slot.catalog_key(),
            CATALOG_VERSION,
            direction,
            target_ref,
            Scope::User.as_str(),
            Grade::Safe.as_str(),
            before_json,
            after_json,
            ChangeResult::Pending.as_str(),
            ChangeState::Pending.as_str()
        ],
    )?;
    let change_id = tx.last_insert_rowid();
    if let Some(original) = revert_of {
        store::set_revert_link(&tx, original, batch_id)?;
    }
    tx.commit()?;
    Ok(Pending { batch_id, change_id })
}

/// 행의 `target_ref`.
pub fn target_ref_of(conn: &Connection, change_id: i64) -> rusqlite::Result<Option<String>> {
    conn.query_row("SELECT target_ref FROM setting_changes WHERE id = ?1", [change_id], |r| r.get::<_, Option<String>>(0))
        .optional()
        .map(Option::flatten)
}

/// 이 도구의 `catalog_key` 인가.
pub fn is_startup_key(key: &str) -> bool {
    key == CATALOG_KEY_RUN || key == CATALOG_KEY_FOLDER
}
