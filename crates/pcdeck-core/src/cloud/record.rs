//! 클라우드 기록 — `cloud_actions` 행, `cloud_event`·`capability_probe` 이벤트, 재측정 예약 조회 (03 §4.3·§4.5,
//! MASTERPLAN-R3 D-11).
//!
//! - **기록 먼저**: 적용은 속성을 쓰기 **전에** `result='requested'` 행을 커밋한다([`insert_requested`]). 도중에
//!   프로세스가 끝나도 행이 남아 다음 시작의 재측정이 실제 효과를 잰다(반쯤 상태가 화면에서 사라지지 않음).
//! - `note` 와 이벤트 `detail_json` 에는 경로·파일 이름을 넣지 않는다 — 건수와 짧은 코드만(§0 텔레메트리).
//!   `target_path` 는 로컬 DB 칸이라 경로를 그대로 둔다(03 §4.1).
//! - 재측정 예약: 적용 **5분 뒤**([`VERIFY_DELAY_MS`]). 예약 연결(느린 큐·시작 시 보충)은 T4 가 [`due_actions`]·
//!   [`next_verify_due`] 로 한다. pcdeck 이 그 전에 꺼졌으면 다음 시작 때 [`due_actions`] 가 그 행을 돌려준다.

use super::CloudError;
use crate::event_log::{self, Actor, EventKind, EventRecord, Level};
use crate::storage::types::{CloudActionResult, CloudActionType};
use rusqlite::{Connection, OptionalExtension, Row, params};
use std::path::PathBuf;

/// 적용 뒤 재측정까지(D-11 "5분 뒤").
pub const VERIFY_DELAY_MS: i64 = 5 * 60 * 1000;
/// 동기화 앱이 꺼져 있어 재측정을 못 했을 때 다시 해 볼 간격.
pub const VERIFY_RETRY_MS: i64 = 5 * 60 * 1000;
/// 이 기간이 지나도록 재지 못하면 `failed` 로 마감한다(끝없는 재시도 없음).
pub const VERIFY_GIVE_UP_MS: i64 = 7 * 24 * 60 * 60 * 1000;

/// `cloud_actions` 한 행.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ActionRow {
    pub id: i64,
    pub cloud_root_id: i64,
    pub action_type: CloudActionType,
    pub target_path: Option<PathBuf>,
    pub files_matched: Option<i64>,
    pub bytes_before: Option<i64>,
    pub bytes_estimated_freed: Option<i64>,
    pub verified_freed_bytes: Option<i64>,
    pub requested_at_ms: i64,
    pub verify_due_at_ms: Option<i64>,
    pub verified_at_ms: Option<i64>,
    /// DB 의 모르는 값은 `None`(손으로 고친 DB — 재측정 대상에서 빠진다).
    pub result: Option<CloudActionResult>,
    pub note: Option<String>,
}

const COLUMNS: &str = "id, cloud_root_id, action_type, target_path, files_matched, bytes_before, bytes_estimated_freed, \
                       verified_freed_bytes, requested_at_ms, verify_due_at_ms, verified_at_ms, result, note";

impl ActionRow {
    fn from_row(r: &Row<'_>) -> rusqlite::Result<ActionRow> {
        let action_type: String = r.get(2)?;
        let result: String = r.get(11)?;
        let target: Option<String> = r.get(3)?;
        Ok(ActionRow {
            id: r.get(0)?,
            cloud_root_id: r.get(1)?,
            action_type: CloudActionType::parse(&action_type).unwrap_or(CloudActionType::SetOnlineOnly),
            target_path: target.map(PathBuf::from),
            files_matched: r.get(4)?,
            bytes_before: r.get(5)?,
            bytes_estimated_freed: r.get(6)?,
            verified_freed_bytes: r.get(7)?,
            requested_at_ms: r.get(8)?,
            verify_due_at_ms: r.get(9)?,
            verified_at_ms: r.get(10)?,
            result: CloudActionResult::parse(&result),
            note: r.get(12)?,
        })
    }
}

fn to_i64(v: u64) -> i64 {
    i64::try_from(v).unwrap_or(i64::MAX)
}

/// 적용 직전(속성 쓰기 전): `set_online_only` · `requested` · 재측정 예약 시각 · **적용 전 로컬 크기**(`bytes_before`)를
/// 담은 행을 커밋한다. `bytes_before` 를 마감 때가 아니라 여기서 쓰는 이유(R3-D5): 적용 도중 프로세스가 끝나면 마감이
/// 없으므로, 다음 시작의 재측정이 "적용 전 크기" 를 모르면 효과를 0 으로 잘못 계산한다(거짓 `no_effect`).
pub fn insert_requested(conn: &Connection, root_id: i64, target: &str, bytes_before: u64, now_ms: i64) -> Result<i64, CloudError> {
    conn.execute(
        "INSERT INTO cloud_actions (cloud_root_id, run_id, action_type, target_path, bytes_before, requested_at_ms, \
         verify_due_at_ms, result) VALUES (?1, NULL, ?2, ?3, ?4, ?5, ?6, ?7)",
        params![
            root_id,
            CloudActionType::SetOnlineOnly.as_str(),
            target,
            to_i64(bytes_before),
            now_ms,
            now_ms.saturating_add(VERIFY_DELAY_MS),
            CloudActionResult::Requested.as_str()
        ],
    )?;
    Ok(conn.last_insert_rowid())
}

/// 적용이 끝난 뒤 건수·크기·결과. `verify_due` 가 `None` 이면 재측정하지 않는다(쓴 파일이 없음).
pub struct ApplyFinish<'a> {
    pub files_matched: u64,
    pub bytes_before: u64,
    pub bytes_estimated_freed: u64,
    pub result: CloudActionResult,
    pub verify_due_at_ms: Option<i64>,
    pub note: &'a str,
}

pub fn finish_apply(conn: &Connection, action_id: i64, f: &ApplyFinish<'_>) -> Result<(), CloudError> {
    conn.execute(
        "UPDATE cloud_actions SET files_matched = ?2, bytes_before = ?3, bytes_estimated_freed = ?4, result = ?5, \
         verify_due_at_ms = ?6, note = ?7 WHERE id = ?1",
        params![
            action_id,
            to_i64(f.files_matched),
            to_i64(f.bytes_before),
            to_i64(f.bytes_estimated_freed),
            f.result.as_str(),
            f.verify_due_at_ms,
            f.note
        ],
    )?;
    Ok(())
}

/// 재측정 결과를 쓴다.
pub fn finish_verify(
    conn: &Connection,
    action_id: i64,
    verified_freed_bytes: Option<u64>,
    result: CloudActionResult,
    now_ms: i64,
    note: Option<&str>,
) -> Result<(), CloudError> {
    conn.execute(
        "UPDATE cloud_actions SET verified_freed_bytes = ?2, verified_at_ms = ?3, result = ?4, \
         note = COALESCE(?5, note) WHERE id = ?1",
        params![action_id, verified_freed_bytes.map(to_i64), now_ms, result.as_str(), note],
    )?;
    Ok(())
}

/// 재측정을 미룬다(동기화 앱이 꺼져 있음 — 다음 시도 시각).
pub fn postpone_verify(conn: &Connection, action_id: i64, due_ms: i64) -> Result<(), CloudError> {
    conn.execute("UPDATE cloud_actions SET verify_due_at_ms = ?2 WHERE id = ?1", params![action_id, due_ms])?;
    Ok(())
}

pub fn get_action(conn: &Connection, id: i64) -> Result<Option<ActionRow>, CloudError> {
    Ok(conn.query_row(&format!("SELECT {COLUMNS} FROM cloud_actions WHERE id = ?1"), params![id], ActionRow::from_row).optional()?)
}

/// 재측정할 때가 된 온라인 전용 행 id(오래된 것부터). 시작 시 한 번 + 느린 큐가 부른다(T4).
pub fn due_actions(conn: &Connection, now_ms: i64) -> Result<Vec<i64>, CloudError> {
    let mut stmt = conn.prepare(
        "SELECT id FROM cloud_actions WHERE action_type = 'set_online_only' AND verified_at_ms IS NULL \
         AND verify_due_at_ms IS NOT NULL AND verify_due_at_ms <= ?1 AND result IN ('requested', 'partial') \
         ORDER BY verify_due_at_ms, id",
    )?;
    let ids = stmt.query_map(params![now_ms], |r| r.get(0))?.collect::<Result<Vec<i64>, _>>()?;
    Ok(ids)
}

/// 아직 재지 않은 행 중 가장 이른 예약 시각(느린 큐가 다음 깨어날 때를 정한다). 없으면 `None`.
pub fn next_verify_due(conn: &Connection) -> Result<Option<i64>, CloudError> {
    let v: Option<i64> = conn.query_row(
        "SELECT MIN(verify_due_at_ms) FROM cloud_actions WHERE action_type = 'set_online_only' \
         AND verified_at_ms IS NULL AND verify_due_at_ms IS NOT NULL AND result IN ('requested', 'partial')",
        [],
        |r| r.get(0),
    )?;
    Ok(v)
}

/// `cloud_event`(event=`online_only`). 행위자는 user·auto 만(03 §4.5) — 그 밖이면 남기지 않는다. 기록 실패는 동작
/// 결과를 바꾸지 않는다.
pub fn cloud_event(conn: &Connection, actor: Actor, ok: bool, result: &str, now_ms: i64) {
    if !matches!(actor, Actor::User | Actor::Auto) {
        return;
    }
    let rec = EventRecord::new(EventKind::CloudEvent, if ok { Level::Info } else { Level::Warn }, actor, now_ms)
        .detail("event", "online_only")
        .detail("result", result);
    let _ = event_log::write(conn, &rec);
}

/// `capability_probe`(A7). `capability` 은 IF-10 행 이름 snake_case(`cloud_enum` = "클라우드 열거",
/// `online_only_expose_thread` = 온라인 전용의 스레드 단위 노출 모드). 기록 실패는 무시.
/// `result` = `ok`/`unavailable`/`error`(03 §4.5).
pub fn capability(conn: &Connection, capability: &str, result: &str, code: Option<i64>, now_ms: i64) {
    let ok = result == "ok";
    let mut rec = EventRecord::new(EventKind::CapabilityProbe, if ok { Level::Info } else { Level::Warn }, Actor::System, now_ms)
        .detail("capability", capability)
        .detail("result", result);
    if let Some(c) = code {
        rec = rec.detail("code", c);
    }
    let _ = event_log::write(conn, &rec);
}
