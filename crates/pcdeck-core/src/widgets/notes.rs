//! 메모 (F-10.2, AC-51) — `widget_notes` 한 행이 메모 하나다. 패널 빠른 입력이 [저장]할 때마다 새 행.
//!
//! **본문이 나가지 않는 곳** (F-10.2·F-17.2·F-01.15): 로그(`event_log`·시험 events.log), 요약 내보내기, IF-09 개요·상태 응답,
//! 기기 간 메시지. 이 모듈이 지키는 것:
//! - [`Note`] 의 `Debug` 는 본문 대신 글자 수만 찍는다 — `{:?}` 로 남기는 기록에 본문이 섞이지 않는다.
//! - 메모를 다루는 함수는 `event_log` 를 쓰지 않는다(어휘표 §4.5 에 메모 kind 도 없다).
//! - 본문을 돌려주는 길은 [`list`]·[`latest`] 둘이고, IF-09 에서는 `widgets.notes.list` 하나다(화면 명령 — 개요에는 개수도 없다).
//!
//! 암호화하지 않는다(03 DDL 주석). 그래서 입력창 아래에 [`WARNING_KO`] 를 둔다.

use rusqlite::{Connection, OptionalExtension, Row, params};
use std::fmt;

/// 입력창 아래 안내 (F-10.2 원문 그대로 — `tests/widgets.rs` 가 03 과 대조).
pub const WARNING_KO: &str = crate::i18n::table::native_widgets::NOTE_WARNING.ko;
/// 메모 한 개의 최대 글자 수(유니코드 스칼라). 빠른 입력 한 줄용.
pub const MAX_CHARS: usize = 500;
pub const LIST_DEFAULT: u32 = 10;
pub const LIST_MAX: u32 = 50;

#[derive(Clone, PartialEq, Eq)]
pub struct Note {
    pub id: i64,
    pub body: String,
    pub pinned: bool,
    pub created_at_ms: i64,
    pub updated_at_ms: i64,
}

/// 본문을 찍지 않는다(머리말).
impl fmt::Debug for Note {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Note")
            .field("id", &self.id)
            .field("body_chars", &self.body.chars().count())
            .field("pinned", &self.pinned)
            .field("created_at_ms", &self.created_at_ms)
            .field("updated_at_ms", &self.updated_at_ms)
            .finish()
    }
}

#[derive(Debug)]
pub enum NoteError {
    /// 앞뒤 공백을 빼면 비어 있다
    Empty,
    /// [`MAX_CHARS`] 를 넘는다
    TooLong,
    Db(rusqlite::Error),
}

impl NoteError {
    /// 사람용 문구(문구 표 `resp_widgets.rs`). DB 오류는 화면 문구가 아니라 `INTERNAL` 로 낸다.
    pub fn msg(&self) -> crate::i18n::Msg {
        use crate::i18n::Msg;
        match self {
            NoteError::Empty => Msg::new("widgets.note.empty"),
            NoteError::TooLong => Msg::new("widgets.note.too_long").with("max", MAX_CHARS.to_string()),
            NoteError::Db(_) => Msg::new("error.internal"),
        }
    }
}

impl fmt::Display for NoteError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            NoteError::Db(e) => write!(f, "DB error: {e}"),
            other => f.write_str(&other.msg().render(crate::i18n::Lang::Ko)),
        }
    }
}

impl std::error::Error for NoteError {}

impl From<rusqlite::Error> for NoteError {
    fn from(e: rusqlite::Error) -> Self {
        NoteError::Db(e)
    }
}

/// 저장 전 본문 정리: 줄바꿈·탭은 공백으로(한 줄 입력), 그 밖의 제어 문자는 뺀다, 앞뒤 공백 제거.
pub fn normalize(body: &str) -> String {
    body.chars()
        .filter_map(|c| match c {
            '\r' | '\n' | '\t' => Some(' '),
            c if c.is_control() => None,
            c => Some(c),
        })
        .collect::<String>()
        .trim()
        .to_owned()
}

fn row(r: &Row<'_>) -> rusqlite::Result<Note> {
    Ok(Note {
        id: r.get(0)?,
        body: r.get(1)?,
        pinned: r.get::<_, i64>(2)? != 0,
        created_at_ms: r.get(3)?,
        updated_at_ms: r.get(4)?,
    })
}

const COLUMNS: &str = "id, body, pinned, created_at_ms, updated_at_ms";

/// 새 메모를 저장한다(본문은 [`normalize`] 뒤의 값).
pub fn save(conn: &Connection, body: &str, now_ms: i64) -> Result<Note, NoteError> {
    let body = normalize(body);
    if body.is_empty() {
        return Err(NoteError::Empty);
    }
    if body.chars().count() > MAX_CHARS {
        return Err(NoteError::TooLong);
    }
    conn.execute(
        "INSERT INTO widget_notes (body, pinned, created_at_ms, updated_at_ms) VALUES (?1, 0, ?2, ?2)",
        params![body, now_ms],
    )?;
    let id = conn.last_insert_rowid();
    Ok(Note { id, body, pinned: false, created_at_ms: now_ms, updated_at_ms: now_ms })
}

/// 최근 메모부터 `limit` 개.
pub fn list(conn: &Connection, limit: u32) -> rusqlite::Result<Vec<Note>> {
    let mut stmt = conn.prepare(&format!("SELECT {COLUMNS} FROM widget_notes ORDER BY id DESC LIMIT ?1"))?;
    let rows = stmt.query_map(params![i64::from(limit)], row)?.collect();
    rows
}

pub fn latest(conn: &Connection) -> rusqlite::Result<Option<Note>> {
    conn.query_row(&format!("SELECT {COLUMNS} FROM widget_notes ORDER BY id DESC LIMIT 1"), [], row).optional()
}
