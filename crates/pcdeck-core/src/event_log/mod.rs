//! `event_log` 쓰기 (F-00.13 — 사용자에게 영향을 주는 모든 동작을 행위자와 함께 기록).
//!
//! 지키는 규칙 (03 §4.5):
//! - `kind` 는 [`EventKind`] 로만 지정한다 — 어휘 밖 문자열은 타입으로 막힌다.
//! - `level`·`actor` 는 그 kind 의 표 값만 허용한다. 행위자는 필수다(인자에서 빠질 수 없다).
//! - `actor = remote` 이면 `actor_device_id` 가 있어야 한다(요청 기기를 남긴다).
//! - `detail_json` 은 그 kind 의 표 키만 담고, 값은 숫자 또는 짧은 식별자 문자열뿐이다
//!   (영문·숫자·`_` `.` `:` `-`, 64자 이하). 경로·프로그램 이름·메모·명령줄은 이 모양에 들어가지
//!   않는다(공백·역슬래시·한글 거부) — F-00.8, N-16.
//! - `subject` 도 같은 식별자 모양(128자 이하)만 받는다. 예: `device:<device_id>`.

pub mod kinds;

pub use kinds::{EventKind, KindSpec};

use crate::json::{self, Object, Value};
use rusqlite::{Connection, params};
use std::fmt;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Level {
    Info,
    Warn,
    Error,
}

impl Level {
    pub fn as_str(self) -> &'static str {
        match self {
            Level::Info => "info",
            Level::Warn => "warn",
            Level::Error => "error",
        }
    }
}

/// 행위자 (DDL CHECK: user·auto·system·remote).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Actor {
    User,
    Auto,
    System,
    Remote,
}

impl Actor {
    pub fn as_str(self) -> &'static str {
        match self {
            Actor::User => "user",
            Actor::Auto => "auto",
            Actor::System => "system",
            Actor::Remote => "remote",
        }
    }
}

/// 기록할 한 행. `EventRecord::new(kind, level, actor, ts_ms)` 로 시작해 나머지를 붙인다.
#[derive(Clone, Debug)]
pub struct EventRecord {
    pub ts_ms: i64,
    pub kind: EventKind,
    pub level: Level,
    pub actor: Actor,
    pub actor_device_id: Option<String>,
    pub subject: Option<String>,
    pub detail: Object,
    pub run_id: Option<i64>,
}

impl EventRecord {
    pub fn new(kind: EventKind, level: Level, actor: Actor, ts_ms: i64) -> Self {
        EventRecord {
            ts_ms,
            kind,
            level,
            actor,
            actor_device_id: None,
            subject: None,
            detail: Object::new(),
            run_id: None,
        }
    }

    pub fn detail(mut self, key: &str, value: impl Into<Value>) -> Self {
        self.detail.insert(key.to_owned(), value.into());
        self
    }

    pub fn subject(mut self, subject: impl Into<String>) -> Self {
        self.subject = Some(subject.into());
        self
    }

    pub fn device(mut self, device_id: impl Into<String>) -> Self {
        self.actor_device_id = Some(device_id.into());
        self
    }

    pub fn run(mut self, run_id: i64) -> Self {
        self.run_id = Some(run_id);
        self
    }

    /// 표 규칙 검사. 통과하면 저장할 `detail_json` 문자열(키가 없으면 `None`)을 돌려준다.
    pub fn validate(&self) -> Result<Option<String>, EventLogError> {
        let spec = self.kind.spec();
        if !spec.levels.contains(&self.level) {
            return Err(EventLogError::LevelNotAllowed);
        }
        if !spec.actors.contains(&self.actor) {
            return Err(EventLogError::ActorNotAllowed);
        }
        if self.actor == Actor::Remote && self.actor_device_id.is_none() {
            return Err(EventLogError::RemoteWithoutDevice);
        }
        if let Some(id) = &self.actor_device_id
            && !is_identifier(id, 64)
        {
            return Err(EventLogError::BadDeviceId);
        }
        if let Some(subject) = &self.subject
            && !is_identifier(subject, 128)
        {
            return Err(EventLogError::BadSubject);
        }
        for (key, value) in &self.detail {
            if !spec.detail_keys.contains(&key.as_str()) {
                return Err(EventLogError::DetailKeyNotAllowed(key.clone()));
            }
            let ok = match value {
                Value::Number(_) => true,
                Value::String(s) => is_identifier(s, 64),
                _ => false,
            };
            if !ok {
                return Err(EventLogError::DetailValueShape(key.clone()));
            }
        }
        if self.detail.is_empty() {
            Ok(None)
        } else {
            Ok(Some(json::to_string(&Value::Object(self.detail.clone()))))
        }
    }
}

/// 식별자 모양: 비어 있지 않고 `max` 바이트 이하, ASCII 영문·숫자·`_` `.` `:` `-` 만.
pub fn is_identifier(s: &str, max: usize) -> bool {
    !s.is_empty()
        && s.len() <= max
        && s.bytes().all(|b| b.is_ascii_alphanumeric() || matches!(b, b'_' | b'.' | b':' | b'-'))
}

#[derive(Debug)]
pub enum EventLogError {
    LevelNotAllowed,
    ActorNotAllowed,
    RemoteWithoutDevice,
    BadDeviceId,
    BadSubject,
    DetailKeyNotAllowed(String),
    DetailValueShape(String),
    Sqlite(rusqlite::Error),
}

impl fmt::Display for EventLogError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            EventLogError::LevelNotAllowed => f.write_str("level not allowed for this kind"),
            EventLogError::ActorNotAllowed => f.write_str("actor not allowed for this kind"),
            EventLogError::RemoteWithoutDevice => {
                f.write_str("actor=remote without actor_device_id")
            }
            EventLogError::BadDeviceId => f.write_str("actor_device_id is not an identifier"),
            EventLogError::BadSubject => f.write_str("subject is not an identifier"),
            EventLogError::DetailKeyNotAllowed(k) => write!(f, "detail_json key '{k}' is not in the table for this kind"),
            EventLogError::DetailValueShape(k) => {
                write!(f, "detail_json '{k}' value must be a number or a short identifier")
            }
            EventLogError::Sqlite(e) => write!(f, "DB error: {e}"),
        }
    }
}

impl std::error::Error for EventLogError {}

impl From<rusqlite::Error> for EventLogError {
    fn from(e: rusqlite::Error) -> Self {
        EventLogError::Sqlite(e)
    }
}

/// 한 행을 쓴다. 반환: 새 행 id. 트랜잭션 안에서 부르면 그 트랜잭션에 묶인다.
pub fn write(conn: &Connection, rec: &EventRecord) -> Result<i64, EventLogError> {
    let detail_json = rec.validate()?;
    conn.execute(
        "INSERT INTO event_log (ts_ms, level, kind, actor, actor_device_id, subject, detail_json, run_id) \
         VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8)",
        params![
            rec.ts_ms,
            rec.level.as_str(),
            rec.kind.as_str(),
            rec.actor.as_str(),
            rec.actor_device_id,
            rec.subject,
            detail_json,
            rec.run_id
        ],
    )?;
    Ok(conn.last_insert_rowid())
}

/// `first_run` 1행 — 설치 뒤 처음 시작할 때 **1회**(03 §4.5: `event_log` 에 `first_run` 행이 없을 때만 쓴다. 제거까지 영구 보존).
/// 확인과 쓰기를 한 트랜잭션으로 한다(두 번 시작해도 1행 — 쓰기는 [`write`] 하나뿐이라 AC-48 의 "쓰기 지점 1곳" 을 지킨다). `app_version`·`os_build`
/// (빌드 번호 문자열 — 못 읽었으면 `None` 이라 키를 뺀다)는 식별자 모양이어야 한다. 반환 = 이번에 썼는가(이미 있었으면 `false`).
pub fn record_first_run(conn: &Connection, app_version: &str, os_build: Option<&str>, now_ms: i64) -> Result<bool, EventLogError> {
    let mut rec = EventRecord::new(EventKind::FirstRun, Level::Info, Actor::System, now_ms).detail("app_version", app_version);
    if let Some(b) = os_build {
        rec = rec.detail("os_build", b);
    }
    rec.validate()?; // 모양이 틀리면 트랜잭션도 열지 않는다
    let tx = conn.unchecked_transaction()?;
    let exists: bool = tx.query_row("SELECT EXISTS(SELECT 1 FROM event_log WHERE kind = ?1)", [EventKind::FirstRun.as_str()], |r| r.get(0))?;
    if exists {
        return Ok(false);
    }
    write(&tx, &rec)?;
    tx.commit()?;
    Ok(true)
}
