//! 설정의 DB 읽기·쓰기와 IF-08 ack (03 §5.9).
//!
//! 흐름: `set` → 행을 쓰고 `applied_at_ms = NULL`(저장됨, 적용 대기) → 소비 모듈이 자기 실행
//! 상태에 반영한 뒤 `ack(key, 실제 적용 값, 자기 이름)` → 값이 저장 값과 같을 때만
//! `applied_at_ms`·`applied_by` 를 채우고 `event_log(setting_effective)` 를 같은 트랜잭션에 남긴다.
//!
//! ack 의 값이 저장 값과 다르면(예: 캡처 제외를 OS 가 거부 — F-01.14, 또는 이전 값에 대한 늦은
//! ack) 적용으로 치지 않고 [`AckOutcome::Mismatch`] 를 돌려준다. 화면은 5초 안에 적용이 안 오면
//! "적용되지 않았습니다 — 진단 열기" 를 보인다(IF-08 #4).

use super::defs::{self, def};
use super::{SettingIssue, Settings};
use crate::error::{CoreError, ErrorCode};
use crate::event_log::{self, Actor, EventKind, EventLogError, EventRecord, Level};
use rusqlite::{Connection, OptionalExtension, params};
use std::collections::BTreeMap;
use std::fmt;

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ApplyState {
    /// 저장됨, 적용 대기 (F-00.12)
    Pending,
    Applied { at_ms: i64, by: String },
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SettingEntry {
    pub key: String,
    pub value: String,
    /// 행이 없어 기본값을 보여 주는 중
    pub is_default: bool,
    pub consumer: String,
    pub updated_at_ms: Option<i64>,
    /// 기본값(행 없음)은 바꾼 적이 없으므로 `Applied` 로 취급하지 않고 `None` 이다.
    pub state: Option<ApplyState>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum AckOutcome {
    Applied,
    /// 소비 모듈이 보고한 값이 저장 값과 다르다 → 적용으로 치지 않음.
    Mismatch,
}

#[derive(Debug)]
pub enum SettingError {
    UnknownKey,
    ReadOnlyKey,
    InvalidValue(&'static str),
    /// ack 를 보낸 모듈이 그 키의 소비 모듈이 아니다.
    WrongConsumer,
    EventLog(EventLogError),
    Sqlite(rusqlite::Error),
}

impl SettingError {
    /// IF-09 응답용. DB 오류의 원문은 문구에 넣지 않는다.
    pub fn to_core_error(&self) -> CoreError {
        match self {
            SettingError::UnknownKey => CoreError::invalid_text("settings.unknown_key"),
            SettingError::ReadOnlyKey => CoreError::invalid_text("settings.read_only"),
            SettingError::InvalidValue(why) => CoreError::invalid_text(why),
            SettingError::WrongConsumer => CoreError::invalid_text("settings.not_consumer"),
            SettingError::EventLog(_) | SettingError::Sqlite(_) => CoreError::new(ErrorCode::Internal),
        }
    }
}

impl fmt::Display for SettingError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            SettingError::EventLog(e) => write!(f, "event_log: {e}"),
            SettingError::Sqlite(e) => write!(f, "DB: {e}"),
            other => write!(f, "{}", other.to_core_error().message_ko),
        }
    }
}

impl std::error::Error for SettingError {}

impl From<rusqlite::Error> for SettingError {
    fn from(e: rusqlite::Error) -> Self {
        SettingError::Sqlite(e)
    }
}

impl From<EventLogError> for SettingError {
    fn from(e: EventLogError) -> Self {
        SettingError::EventLog(e)
    }
}

struct Row {
    value: String,
    updated_at_ms: i64,
    consumer: String,
    applied_at_ms: Option<i64>,
    applied_by: Option<String>,
}

fn read_row(conn: &Connection, key: &str) -> rusqlite::Result<Option<Row>> {
    conn.query_row(
        "SELECT value, updated_at_ms, consumer, applied_at_ms, applied_by FROM settings WHERE setting_key = ?1",
        params![key],
        |r| {
            Ok(Row {
                value: r.get(0)?,
                updated_at_ms: r.get(1)?,
                consumer: r.get(2)?,
                applied_at_ms: r.get(3)?,
                applied_by: r.get(4)?,
            })
        },
    )
    .optional()
}

/// 모든 행을 읽어 형 변환된 설정과 문제 목록을 돌려준다.
pub fn load(conn: &Connection) -> rusqlite::Result<(Settings, Vec<SettingIssue>)> {
    let mut stmt = conn.prepare("SELECT setting_key, value FROM settings")?;
    let mut values = BTreeMap::new();
    for row in stmt.query_map([], |r| Ok((r.get::<_, String>(0)?, r.get::<_, String>(1)?)))? {
        let (k, v) = row?;
        values.insert(k, v);
    }
    Ok(Settings::from_values(&values))
}

/// `config.get` 용 — 정의된 키 하나의 현재 상태.
pub fn entry(conn: &Connection, key: &str) -> Result<SettingEntry, SettingError> {
    let d = def(key).ok_or(SettingError::UnknownKey)?;
    Ok(match read_row(conn, key)? {
        Some(row) => SettingEntry {
            key: key.to_owned(),
            value: row.value,
            is_default: false,
            consumer: row.consumer,
            updated_at_ms: Some(row.updated_at_ms),
            state: Some(match (row.applied_at_ms, row.applied_by) {
                (Some(at_ms), Some(by)) => ApplyState::Applied { at_ms, by },
                _ => ApplyState::Pending,
            }),
        },
        None => SettingEntry {
            key: key.to_owned(),
            value: d.default.to_owned(),
            is_default: true,
            consumer: d.consumer.to_owned(),
            updated_at_ms: None,
            state: None,
        },
    })
}

/// 정의된 모든 키 (정의 순서).
pub fn entries(conn: &Connection) -> Result<Vec<SettingEntry>, SettingError> {
    defs::DEFS.iter().map(|d| entry(conn, d.key)).collect()
}

/// `config.set` — 검사 후 저장, 적용 대기 상태가 된다. 같은 값이면 아무것도 바꾸지 않는다.
pub fn set(conn: &Connection, key: &str, value: &str, now_ms: i64) -> Result<SettingEntry, SettingError> {
    let d = def(key).ok_or(SettingError::UnknownKey)?;
    if !d.user_settable {
        return Err(SettingError::ReadOnlyKey);
    }
    (d.validate)(value).map_err(SettingError::InvalidValue)?;
    let prev = read_row(conn, key)?;
    let unchanged = prev.as_ref().is_some_and(|row| row.value == value);
    if !unchanged {
        const UPSERT: &str = "INSERT INTO settings (setting_key, value, updated_at_ms, consumer, applied_at_ms, applied_by) \
             VALUES (?1, ?2, ?3, ?4, NULL, NULL) \
             ON CONFLICT(setting_key) DO UPDATE SET value = excluded.value, updated_at_ms = excluded.updated_at_ms, \
             consumer = excluded.consumer, applied_at_ms = NULL, applied_by = NULL";
        // 화면 언어·테마는 값이 바뀌면 `ui_language_changed`·`ui_theme_changed` 를 같은 트랜잭션에 남긴다(F-36.1·F-39.2, 03 §4.5)
        type Record = fn(&Connection, &str, &str, i64) -> Result<(), EventLogError>;
        let record: Option<Record> = match key {
            defs::UI_LANGUAGE_KEY => Some(crate::i18n::setting::record_change),
            defs::UI_THEME_KEY => Some(crate::ui_theme::setting::record_change),
            _ => None,
        };
        if let Some(record) = record {
            let from = prev.map_or_else(|| d.default.to_owned(), |row| row.value);
            let tx = conn.unchecked_transaction()?;
            tx.execute(UPSERT, params![key, value, now_ms, d.consumer])?;
            record(&tx, &from, value, now_ms)?;
            tx.commit()?;
        } else {
            conn.execute(UPSERT, params![key, value, now_ms, d.consumer])?;
        }
    }
    entry(conn, key)
}

/// 소비 모듈의 적용 확인 (IF-08 #3).
pub fn ack(
    conn: &mut Connection,
    key: &str,
    effective_value: &str,
    applied_by: &str,
    now_ms: i64,
) -> Result<AckOutcome, SettingError> {
    let d = def(key).ok_or(SettingError::UnknownKey)?;
    if applied_by != d.consumer {
        return Err(SettingError::WrongConsumer);
    }
    let tx = conn.transaction()?;
    let stored = read_row(&tx, key)?;
    let matches = match &stored {
        Some(row) => defs::ack_matches(key, &row.value, effective_value),
        None => defs::ack_matches(key, d.default, effective_value),
    };
    if !matches {
        return Ok(AckOutcome::Mismatch);
    }
    if stored.is_some() {
        tx.execute(
            "UPDATE settings SET applied_at_ms = ?2, applied_by = ?3 WHERE setting_key = ?1",
            params![key, now_ms, applied_by],
        )?;
    } else {
        tx.execute(
            "INSERT INTO settings (setting_key, value, updated_at_ms, consumer, applied_at_ms, applied_by) \
             VALUES (?1, ?2, ?3, ?4, ?3, ?4)",
            params![key, d.default, now_ms, d.consumer],
        )?;
    }
    let rec = EventRecord::new(EventKind::SettingEffective, Level::Info, Actor::System, now_ms)
        .detail("setting_key", key)
        .detail("applied_by", applied_by);
    event_log::write(&tx, &rec)?;
    tx.commit()?;
    Ok(AckOutcome::Applied)
}
