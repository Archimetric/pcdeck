//! 업데이트 채널의 DB 기록 (SPEC-R6 §4.3) — 거부 기록 `update_rejected`(같은 사유·같은 버전 24시간 1행)과 "검증 통과 최고 버전"
//! 내부 설정 키 1개. 스키마 변경 없음(기존 `event_log`·`settings` 테이블).

use super::state::Reason;
use super::version::Version;
use crate::event_log::{self, Actor, EventKind, EventLogError, EventRecord, Level};
use crate::settings::defs::{CONSUMER_UPDATE, UPDATE_HIGHEST_KEY, def};
use rusqlite::{Connection, OptionalExtension, params};

/// 같은 사유·같은 버전의 거부를 다시 적지 않는 창(24시간).
pub const DEDUPE_WINDOW_MS: i64 = 24 * 60 * 60 * 1000;

/// 거부 한 건을 남긴다. 반환 = 새로 적었는가(24시간 안에 같은 (사유, 버전) 행이 있으면 `false`).
///
/// `offered_version` 은 서명이 맞아 버전을 알 때만 넣는다. 서명 전 실패는 키를 **빼고** 적는다 — `event_log` 값 규칙이 빈 문자열을
/// 받지 않기 때문이다(명세 §4.3 은 "빈 문자열" — 명세 변경 제안, S4-RESULT). 대조할 때는 키 없음 = 빈 문자열로 본다.
pub fn reject(conn: &Connection, reason: Reason, offered: Option<Version>, now_ms: i64) -> Result<bool, EventLogError> {
    let version = offered.map(|v| v.to_string()).unwrap_or_default();
    let seen: Option<i64> = conn
        .query_row(
            "SELECT id FROM event_log WHERE kind = 'update_rejected' AND ts_ms > ?1 \
             AND json_extract(detail_json, '$.reason') = ?2 \
             AND COALESCE(json_extract(detail_json, '$.offered_version'), '') = ?3 LIMIT 1",
            params![now_ms.saturating_sub(DEDUPE_WINDOW_MS), reason.code(), version],
            |r| r.get(0),
        )
        .optional()?;
    if seen.is_some() {
        return Ok(false);
    }
    let mut rec = EventRecord::new(EventKind::UpdateRejected, Level::Warn, Actor::System, now_ms).detail("reason", reason.code());
    if !version.is_empty() {
        rec = rec.detail("offered_version", version.as_str());
    }
    event_log::write(conn, &rec)?;
    Ok(true)
}

/// 검증 통과 최고 버전(없거나 깨졌으면 `None` — 그때는 현재 버전이 바닥).
pub fn highest(conn: &Connection) -> Option<Version> {
    let v: Option<String> = conn
        .query_row("SELECT value FROM settings WHERE setting_key = ?1", params![UPDATE_HIGHEST_KEY], |r| r.get(0))
        .optional()
        .ok()
        .flatten();
    v.as_deref().and_then(Version::parse)
}

/// `v` 가 기억한 값보다 높을 때만 올린다(내려가지 않는다). 쓰기 실패는 `false`(다음 확인 때 다시 — 보호가 한 주기 약해질 뿐).
pub fn raise_highest(conn: &Connection, v: Version, now_ms: i64) -> bool {
    if highest(conn).is_some_and(|h| h >= v) {
        return true;
    }
    let value = v.to_string();
    if def(UPDATE_HIGHEST_KEY).is_none_or(|d| (d.validate)(&value).is_err()) {
        return false;
    }
    conn.execute(
        "INSERT INTO settings (setting_key, value, updated_at_ms, consumer, applied_at_ms, applied_by) VALUES (?1, ?2, ?3, ?4, ?3, ?4) \
         ON CONFLICT(setting_key) DO UPDATE SET value = excluded.value, updated_at_ms = excluded.updated_at_ms, \
         consumer = excluded.consumer, applied_at_ms = excluded.applied_at_ms, applied_by = excluded.applied_by",
        params![UPDATE_HIGHEST_KEY, value, now_ms, CONSUMER_UPDATE],
    )
    .is_ok()
}
