//! 시험 DB 표식 (03 §8.2 #2 "시험 DB 는 settings 에 시험 표식을 갖는다").
//!
//! - 시험 모드로 **새로** 만든 DB 에만 표식을 쓴다(첫 마이그레이션과 같은 트랜잭션).
//! - 운영 모드에서 표식이 있는 DB 를 열면 거부한다(시험 DB 가 운영 자리로 옮겨진 경우).
//! - 시험 모드에서 표식이 없는 기존 DB 를 열면 거부한다(운영 DB 사본을 시험이 건드리는 경우).
//!
//! 표식 키는 03 §4.6 설정 목록에 없는 내부 키다. `config.set`·`config.get` 은 이 키를 다루지 않는다
//! (설정 정의 목록에 없으므로 `config.set` 은 거부한다).

use rusqlite::{Connection, OptionalExtension, params};

pub const TEST_MARKER_KEY: &str = "test_isolation_marker";
pub const TEST_MARKER_VALUE: &str = "1";
pub const TEST_MARKER_CONSUMER: &str = "test_isolation";

pub fn write_marker(conn: &Connection, now_ms: i64) -> rusqlite::Result<()> {
    conn.execute(
        "INSERT INTO settings (setting_key, value, updated_at_ms, consumer, applied_at_ms, applied_by) \
         VALUES (?1, ?2, ?3, ?4, ?3, ?4) \
         ON CONFLICT(setting_key) DO UPDATE SET value = excluded.value",
        params![TEST_MARKER_KEY, TEST_MARKER_VALUE, now_ms, TEST_MARKER_CONSUMER],
    )?;
    Ok(())
}

/// `settings` 테이블이 없으면 false.
pub fn has_marker(conn: &Connection) -> rusqlite::Result<bool> {
    let has_settings: i64 = conn.query_row(
        "SELECT count(*) FROM sqlite_master WHERE type = 'table' AND name = 'settings'",
        [],
        |r| r.get(0),
    )?;
    if has_settings == 0 {
        return Ok(false);
    }
    let value: Option<String> = conn
        .query_row(
            "SELECT value FROM settings WHERE setting_key = ?1",
            params![TEST_MARKER_KEY],
            |r| r.get(0),
        )
        .optional()?;
    Ok(value.as_deref() == Some(TEST_MARKER_VALUE))
}
