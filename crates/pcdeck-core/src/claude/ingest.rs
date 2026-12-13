//! 신호 → 상태 → `claude_sessions`·`claude_events` 쓰기, 시간 전환(틱), 7일 정리 (MASTERPLAN-R4 D-4·D-6·D-9,
//! 03 §4.2·§4.3·F-04.4·F-04.7).
//!
//! 쓰는 것
//! - `claude_sessions`: 세션 하나에 한 행(`session_id` UNIQUE). 전체 경로·프롬프트·도구 입력은 없다 — 폴더 이름은
//!   마지막 이름만, 이름류는 [`super::mask`] 를 통과한 값만(중계기가 이미 했어도 여기서 한 번 더 — 이중 방어).
//! - `claude_events`: 들어온 신호마다 한 행(출처 `hook`/`session_file`, `raw_status`, 적용 뒤 상태). 세션 파일은
//!   내용이 바뀐 때만 신호가 생기므로 5초마다 행이 쌓이지 않는다. 틱 전환(`done→idle`·stale→`unknown`)은 신호가
//!   아니라 기록하지 않는다(`source` CHECK 에 자리가 없다 — 03 정정 후보로 보고).
//! - `event_log(claude_signal_unknown)`: 세션 파일이 형식 밖일 때(같은 내용이면 다시 쓰지 않음).
//! - `event_log(retention_prune)`: 7일 정리로 지운 행이 있을 때.
//!
//! 한 호출 = 한 트랜잭션. 실패하면 아무것도 바뀌지 않는다.
//!
//! 트랜잭션은 모두 IMMEDIATE 로 연다([`write_tx`]) — 수신기(훅)와 폴러(세션 파일·틱)가 각자의 연결로 같은 표를 쓴다.
//! DEFERRED 로 읽은 뒤 쓰기로 올라가면 그 사이 다른 연결이 커밋했을 때 SQLITE_BUSY 가 대기 없이 바로 나서
//! 신호를 잃는다(R-045 지적 11). 쓰기 잠금을 먼저 잡으면 연결의 `busy_timeout` 이 기다려 준다.

use super::mask;
use super::sessions::{FileSignal, FileSignalKind};
use super::state::{self, HookEvent, HookFacts, SessionStatus, SignalSource, TickRules};
use crate::event_log::{self, Actor, EventKind, EventLogError, EventRecord, Level, is_identifier};
use rusqlite::{Connection, OptionalExtension, Transaction, TransactionBehavior, params};
use std::fmt;

/// 쓰기 잠금을 먼저 잡는 트랜잭션(머리말).
fn write_tx(conn: &mut Connection) -> rusqlite::Result<Transaction<'_>> {
    conn.transaction_with_behavior(TransactionBehavior::Immediate)
}

/// `claude_events` 보존 기간 (03 §4.2: 7일).
pub const CLAUDE_EVENTS_RETENTION_MS: i64 = 7 * 24 * 60 * 60 * 1000;
/// 세션 파일 신호의 `claude_events.event_name` (03 §4.3 주석 "session_file: status_change").
pub const STATUS_CHANGE_EVENT: &str = "status_change";
/// `session_id` 로 받는 모양(식별자, 128바이트 이하). Claude Code 의 값은 UUID 모양이다(DOC-ORACLE A-9 공통 필드).
pub const SESSION_ID_MAX: usize = 128;

/// 중계기 → 수신기(T2)가 검사를 마친 훅 신호. 허용 필드만 있다(F-04.4) — 프롬프트·도구 입력 자리는 타입에 없다.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct HookSignal {
    pub session_id: String,
    pub event: HookEvent,
    /// `Notification` 의 `notification_type` 원문 (그 밖의 이벤트는 무시)
    pub notification_type: Option<String>,
    /// `agent_id` 유무 (값은 받지 않는다)
    pub sub_agent: bool,
    /// `SessionStart.source` 원문
    pub source: Option<String>,
    /// `SessionEnd.reason` 원문
    pub reason: Option<String>,
    /// 작업 폴더의 마지막 이름(중계기가 자름). 여기서 다시 자르고 가린다.
    pub cwd_label: Option<String>,
    /// 중계기 시계의 신호 시각(Unix ms)
    pub ts_ms: i64,
}

impl HookSignal {
    /// 상태 판정에 쓰는 사실만.
    pub fn facts(&self) -> HookFacts {
        let mut f = HookFacts::new(self.event);
        f.sub_agent = self.sub_agent;
        if self.event == HookEvent::Notification {
            f.notification = state::classify_notification(self.notification_type.as_deref()).0;
        }
        f.start_source = state::StartSource::parse(self.source.as_deref());
        f.end_reason = state::EndReason::parse(self.reason.as_deref());
        f
    }
}

#[derive(Debug)]
pub enum IngestError {
    /// `session_id` 가 식별자 모양이 아님 — 아무것도 쓰지 않음
    BadSessionId,
    Sqlite(rusqlite::Error),
    EventLog(EventLogError),
}

impl fmt::Display for IngestError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            IngestError::BadSessionId => f.write_str("session_id is not an identifier"),
            IngestError::Sqlite(e) => write!(f, "DB error: {e}"),
            IngestError::EventLog(e) => write!(f, "event_log error: {e}"),
        }
    }
}

impl std::error::Error for IngestError {}

impl From<rusqlite::Error> for IngestError {
    fn from(e: rusqlite::Error) -> Self {
        IngestError::Sqlite(e)
    }
}

impl From<EventLogError> for IngestError {
    fn from(e: EventLogError) -> Self {
        IngestError::EventLog(e)
    }
}

/// 상태 적용 결과(화면 갱신·F-04.8 강조용).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Applied {
    pub session_pk: i64,
    pub from: Option<SessionStatus>,
    pub to: SessionStatus,
    /// F-04.8 — 작업 중 → 완료/입력 대기
    pub flash: bool,
}

impl Applied {
    fn new(session_pk: i64, from: Option<SessionStatus>, to: SessionStatus) -> Applied {
        Applied { session_pk, from, to, flash: state::flashes(from, to) }
    }

    pub fn changed(&self) -> bool {
        self.from != Some(self.to)
    }
}

/// `claude_sessions` 한 행.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SessionRow {
    pub id: i64,
    pub session_id: String,
    pub pid: Option<u32>,
    pub cwd_label: Option<String>,
    pub session_name: Option<String>,
    pub status: SessionStatus,
    pub status_source: Option<String>,
    pub status_updated_at_ms: Option<i64>,
    pub first_seen_at_ms: i64,
    pub last_seen_at_ms: i64,
    pub ended_at_ms: Option<i64>,
}

/// `claude_events` 한 행.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct EventRow {
    pub id: i64,
    pub session_pk: i64,
    pub source: String,
    pub event_name: String,
    pub notification_type: Option<String>,
    pub raw_status: Option<String>,
    pub status_after: Option<String>,
    pub received_at_ms: i64,
}

const SESSION_COLS: &str = "id, session_id, pid, cwd_label, session_name, status, status_source, status_updated_at_ms, \
     first_seen_at_ms, last_seen_at_ms, ended_at_ms";

fn session_from_row(r: &rusqlite::Row<'_>) -> rusqlite::Result<SessionRow> {
    let status: String = r.get(5)?;
    let pid: Option<i64> = r.get(2)?;
    Ok(SessionRow {
        id: r.get(0)?,
        session_id: r.get(1)?,
        pid: pid.and_then(|p| u32::try_from(p).ok()),
        cwd_label: r.get(3)?,
        session_name: r.get(4)?,
        // CHECK 제약이 어휘 밖 값을 막는다. 그래도 모르면 unknown 으로 읽는다(추측하지 않음).
        status: SessionStatus::parse(&status).unwrap_or(SessionStatus::Unknown),
        status_source: r.get(6)?,
        status_updated_at_ms: r.get(7)?,
        first_seen_at_ms: r.get(8)?,
        last_seen_at_ms: r.get(9)?,
        ended_at_ms: r.get(10)?,
    })
}

fn by_session_id(tx: &Transaction<'_>, session_id: &str) -> rusqlite::Result<Option<SessionRow>> {
    tx.query_row(&format!("SELECT {SESSION_COLS} FROM claude_sessions WHERE session_id = ?1"), params![session_id], session_from_row)
        .optional()
}

/// pid 로 가장 최근에 본 행(세션 id 를 모를 때 — 형식 밖 파일·크기 초과).
fn latest_by_pid(tx: &Transaction<'_>, pid: u32) -> rusqlite::Result<Option<SessionRow>> {
    tx.query_row(
        &format!("SELECT {SESSION_COLS} FROM claude_sessions WHERE pid = ?1 ORDER BY last_seen_at_ms DESC, id DESC LIMIT 1"),
        params![i64::from(pid)],
        session_from_row,
    )
    .optional()
}

fn insert_event(
    tx: &Transaction<'_>,
    session_pk: i64,
    source: SignalSource,
    event_name: &str,
    notification_type: Option<&str>,
    raw_status: Option<&str>,
    status_after: SessionStatus,
    received_at_ms: i64,
) -> rusqlite::Result<()> {
    tx.execute(
        "INSERT INTO claude_events (session_pk, source, event_name, notification_type, raw_status, status_after, received_at_ms) \
         VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7)",
        params![session_pk, source.as_str(), event_name, notification_type, raw_status, status_after.as_str(), received_at_ms],
    )?;
    Ok(())
}

/// 행을 만들거나(없으면) 상태를 적용한다. 반환 = (행 id, 적용 전 상태, 적용 뒤 상태).
struct Upsert<'a> {
    session_id: &'a str,
    pid: Option<u32>,
    cwd_label: Option<&'a str>,
    session_name: Option<&'a str>,
    target: Option<SessionStatus>,
    /// 시각과 무관하게 이기는 신호인가(프로세스 소멸)
    force: bool,
    source: SignalSource,
    signal_at_ms: i64,
    /// 이 신호가 "본 것" 으로 칠 시각(`last_seen_at_ms`) — 수신 시각
    seen_at_ms: i64,
}

fn upsert(tx: &Transaction<'_>, u: &Upsert<'_>) -> rusqlite::Result<Applied> {
    let row = by_session_id(tx, u.session_id)?;
    let prev = row.as_ref().map(|r| r.status);
    let prev_at = row.as_ref().and_then(|r| r.status_updated_at_ms);
    let st = if u.force {
        match u.target {
            Some(t) => state::Step { status: t, changed: prev != Some(t), adopted: true },
            None => state::step(prev, prev_at, None, u.signal_at_ms),
        }
    } else {
        state::step(prev, prev_at, u.target, u.signal_at_ms)
    };
    let ended_at = (st.status == SessionStatus::Ended).then_some(u.signal_at_ms);
    match row {
        None => {
            tx.execute(
                "INSERT INTO claude_sessions (session_id, pid, cwd_label, session_name, status, status_source, status_updated_at_ms, \
                 first_seen_at_ms, last_seen_at_ms, ended_at_ms) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?8, ?9)",
                params![
                    u.session_id,
                    u.pid.map(i64::from),
                    u.cwd_label,
                    u.session_name,
                    st.status.as_str(),
                    st.adopted.then_some(u.source.as_str()),
                    st.adopted.then_some(u.signal_at_ms),
                    u.seen_at_ms,
                    ended_at,
                ],
            )?;
            Ok(Applied::new(tx.last_insert_rowid(), None, st.status))
        }
        Some(r) => {
            tx.execute(
                "UPDATE claude_sessions SET pid = COALESCE(?2, pid), cwd_label = COALESCE(?3, cwd_label), \
                 session_name = COALESCE(?4, session_name), last_seen_at_ms = max(last_seen_at_ms, ?5) WHERE id = ?1",
                params![r.id, u.pid.map(i64::from), u.cwd_label, u.session_name, u.seen_at_ms],
            )?;
            if st.adopted {
                tx.execute(
                    "UPDATE claude_sessions SET status = ?2, status_source = ?3, status_updated_at_ms = ?4, ended_at_ms = ?5 WHERE id = ?1",
                    params![r.id, st.status.as_str(), u.source.as_str(), u.signal_at_ms, ended_at],
                )?;
            }
            Ok(Applied::new(r.id, prev, st.status))
        }
    }
}

/// 훅 신호 하나를 적용한다 (D-4 표). `received_at_ms` = 코어가 받은 시각(`last_seen`·`claude_events.received_at_ms`).
pub fn ingest_hook(conn: &mut Connection, sig: &HookSignal, received_at_ms: i64) -> Result<Applied, IngestError> {
    if !is_identifier(&sig.session_id, SESSION_ID_MAX) {
        return Err(IngestError::BadSessionId);
    }
    let tx = write_tx(conn)?;
    let prev = by_session_id(&tx, &sig.session_id)?.map(|r| r.status);
    let target = state::hook_target(prev, &sig.facts());
    let label = sig.cwd_label.as_deref().and_then(mask::cwd_label);
    let applied = upsert(
        &tx,
        &Upsert {
            session_id: &sig.session_id,
            pid: None,
            cwd_label: label.as_deref(),
            session_name: None,
            target,
            force: false,
            source: SignalSource::Hook,
            signal_at_ms: sig.ts_ms,
            seen_at_ms: received_at_ms,
        },
    )?;
    let notification = (sig.event == HookEvent::Notification).then(|| state::notification_label(sig.notification_type.as_deref()));
    insert_event(&tx, applied.session_pk, SignalSource::Hook, sig.event.as_str(), notification.as_deref(), None, applied.to, received_at_ms)?;
    tx.commit()?;
    Ok(applied)
}

/// 세션 파일 신호들을 적용한다 (D-6, F-04.7·F-04.10). 반환 = 행이 있는 신호의 적용 결과.
pub fn ingest_file_signals(conn: &mut Connection, signals: &[FileSignal], received_at_ms: i64) -> Result<Vec<Applied>, IngestError> {
    let tx = write_tx(conn)?;
    let mut out = Vec::new();
    for s in signals {
        apply_file_signal(&tx, s, received_at_ms, &mut out)?;
    }
    tx.commit()?;
    Ok(out)
}

fn apply_file_signal(tx: &Transaction<'_>, s: &FileSignal, received_at_ms: i64, out: &mut Vec<Applied>) -> Result<(), IngestError> {
    let session_id = s.session_id.as_deref().filter(|id| is_identifier(id, SESSION_ID_MAX));
    let cwd = s.cwd_label.as_deref().map(mask::mask);
    let name = s.name.as_deref().map(mask::mask);
    let raw = s.raw_status.as_deref().map(super::sessions::sanitize_raw_status);
    match s.kind {
        FileSignalKind::Status(target) => {
            let Some(sid) = session_id else { return Ok(()) };
            if let Some(pid) = s.pid {
                close_other_sessions_of_pid(tx, pid, sid, s.at_ms, received_at_ms, out)?;
            }
            let a = upsert(
                tx,
                &Upsert {
                    session_id: sid,
                    pid: s.pid,
                    cwd_label: cwd.as_deref(),
                    session_name: name.as_deref(),
                    target: Some(target),
                    force: false,
                    source: SignalSource::SessionFile,
                    signal_at_ms: s.at_ms,
                    seen_at_ms: received_at_ms,
                },
            )?;
            insert_event(tx, a.session_pk, SignalSource::SessionFile, STATUS_CHANGE_EVENT, None, raw.as_deref(), a.to, received_at_ms)?;
            out.push(a);
        }
        FileSignalKind::Unknown(reason) => {
            let rec = EventRecord::new(EventKind::ClaudeSignalUnknown, Level::Warn, Actor::System, received_at_ms)
                .detail("source", SignalSource::SessionFile.as_str())
                .detail("reason", reason.as_str());
            event_log::write(tx, &rec)?;
            let a = match session_id {
                Some(sid) => Some(upsert(
                    tx,
                    &Upsert {
                        session_id: sid,
                        pid: s.pid,
                        cwd_label: cwd.as_deref(),
                        session_name: name.as_deref(),
                        target: Some(SessionStatus::Unknown),
                        force: false,
                        source: SignalSource::SessionFile,
                        signal_at_ms: s.at_ms,
                        seen_at_ms: received_at_ms,
                    },
                )?),
                None => match s.pid {
                    Some(pid) => match latest_by_pid(tx, pid)? {
                        Some(r) if r.status != SessionStatus::Ended => Some(upsert(
                            tx,
                            &Upsert {
                                session_id: &r.session_id,
                                pid: None,
                                cwd_label: None,
                                session_name: None,
                                target: Some(SessionStatus::Unknown),
                                force: false,
                                source: SignalSource::SessionFile,
                                signal_at_ms: s.at_ms,
                                seen_at_ms: received_at_ms,
                            },
                        )?),
                        _ => None,
                    },
                    None => None,
                },
            };
            if let Some(a) = a {
                insert_event(tx, a.session_pk, SignalSource::SessionFile, STATUS_CHANGE_EVENT, None, raw.as_deref(), a.to, received_at_ms)?;
                out.push(a);
            }
        }
        FileSignalKind::Ended(_cause) => {
            let row = match (session_id, s.pid) {
                (Some(sid), _) => by_session_id(tx, sid)?,
                (None, Some(pid)) => latest_by_pid(tx, pid)?,
                (None, None) => None,
            };
            let Some(r) = row else { return Ok(()) };
            if r.status == SessionStatus::Ended {
                return Ok(());
            }
            let a = upsert(
                tx,
                &Upsert {
                    session_id: &r.session_id,
                    pid: None,
                    cwd_label: None,
                    session_name: None,
                    target: Some(SessionStatus::Ended),
                    force: true,
                    source: SignalSource::SessionFile,
                    signal_at_ms: s.at_ms,
                    seen_at_ms: received_at_ms,
                },
            )?;
            insert_event(tx, a.session_pk, SignalSource::SessionFile, STATUS_CHANGE_EVENT, None, None, a.to, received_at_ms)?;
            out.push(a);
        }
    }
    Ok(())
}

/// 같은 pid 의 다른 세션 행이 아직 열려 있으면 닫는다. 미대조(A-16): "한 프로세스는 한 번에 한 세션" 이라는
/// 관측 기반 가정(세션 파일 이름이 `<pid>.json` 하나뿐). `/clear` 로 세션 id 가 바뀌는 경우 옛 행을 닫는 길이다.
fn close_other_sessions_of_pid(
    tx: &Transaction<'_>,
    pid: u32,
    keep_session_id: &str,
    at_ms: i64,
    received_at_ms: i64,
    out: &mut Vec<Applied>,
) -> Result<(), IngestError> {
    let mut stmt = tx.prepare(&format!(
        "SELECT {SESSION_COLS} FROM claude_sessions WHERE pid = ?1 AND session_id <> ?2 AND status <> 'ended'"
    ))?;
    let others: Vec<SessionRow> = stmt.query_map(params![i64::from(pid), keep_session_id], session_from_row)?.collect::<Result<_, _>>()?;
    drop(stmt);
    for r in others {
        let a = upsert(
            tx,
            &Upsert {
                session_id: &r.session_id,
                pid: None,
                cwd_label: None,
                session_name: None,
                target: Some(SessionStatus::Ended),
                force: true,
                source: SignalSource::SessionFile,
                signal_at_ms: at_ms,
                seen_at_ms: received_at_ms,
            },
        )?;
        insert_event(tx, a.session_pk, SignalSource::SessionFile, STATUS_CHANGE_EVENT, None, None, a.to, received_at_ms)?;
        out.push(a);
    }
    Ok(())
}

/// 시간만으로 일어나는 전환을 적용한다(수집기 틱 — 새 타이머 스레드 없음, D-4). 바뀐 행만 돌려준다.
/// - `done`→`idle`, `working`→`unknown`([`state::on_tick`])
/// - 훅으로만 본 세션(pid 모름)이 24시간 무신호면 `ended`([`state::hook_only_expired`], R4-T5a). 래치 아님 — 다음 신호가 다시 연다.
///
/// 틱 전환은 신호가 아니라 `claude_events` 에 남기지 않는다(머리말 — `source` CHECK 에 자리가 없음).
pub fn tick(conn: &mut Connection, now_ms: i64, rules: &TickRules) -> Result<Vec<Applied>, IngestError> {
    let tx = write_tx(conn)?;
    let rows: Vec<SessionRow> = {
        let mut stmt = tx.prepare(&format!(
            "SELECT {SESSION_COLS} FROM claude_sessions WHERE status IN ('done', 'working') OR (pid IS NULL AND status <> 'ended')"
        ))?;
        stmt.query_map([], session_from_row)?.collect::<Result<_, _>>()?
    };
    let mut out = Vec::new();
    for r in rows {
        if state::hook_only_expired(r.pid.is_some(), r.status, r.last_seen_at_ms, now_ms) {
            tx.execute(
                "UPDATE claude_sessions SET status = 'ended', status_updated_at_ms = ?2, ended_at_ms = ?2 WHERE id = ?1",
                params![r.id, now_ms],
            )?;
            out.push(Applied::new(r.id, Some(r.status), SessionStatus::Ended));
            continue;
        }
        if let Some(next) = state::on_tick(r.status, r.status_updated_at_ms, r.last_seen_at_ms, now_ms, rules) {
            tx.execute(
                "UPDATE claude_sessions SET status = ?2, status_updated_at_ms = ?3 WHERE id = ?1",
                params![r.id, next.as_str(), now_ms],
            )?;
            out.push(Applied::new(r.id, Some(r.status), next));
        }
    }
    tx.commit()?;
    Ok(out)
}

/// `claude_events` 7일 정리 (03 §4.2). 지운 행 수를 돌려주고, 지운 것이 있으면 `retention_prune` 을 남긴다.
/// 세션 행(`claude_sessions`)은 03 §4.2 에 보존 기간이 없어 그대로 둔다.
pub fn prune(conn: &mut Connection, now_ms: i64) -> Result<usize, IngestError> {
    let cutoff = now_ms.saturating_sub(CLAUDE_EVENTS_RETENTION_MS);
    let tx = write_tx(conn)?;
    let n = tx.execute("DELETE FROM claude_events WHERE received_at_ms < ?1", params![cutoff])?;
    if n > 0 {
        let rec = EventRecord::new(EventKind::RetentionPrune, Level::Info, Actor::System, now_ms)
            .detail("table", "claude_events")
            .detail("deleted_rows", i64::try_from(n).unwrap_or(i64::MAX));
        event_log::write(&tx, &rec)?;
    }
    tx.commit()?;
    Ok(n)
}

/// 모든 세션 행(id 순).
pub fn load_sessions(conn: &Connection) -> rusqlite::Result<Vec<SessionRow>> {
    let mut stmt = conn.prepare(&format!("SELECT {SESSION_COLS} FROM claude_sessions ORDER BY id"))?;
    stmt.query_map([], session_from_row)?.collect()
}

/// 한 세션의 신호 기록(시각·id 순).
pub fn load_events(conn: &Connection, session_pk: i64) -> rusqlite::Result<Vec<EventRow>> {
    let mut stmt = conn.prepare(
        "SELECT id, session_pk, source, event_name, notification_type, raw_status, status_after, received_at_ms \
         FROM claude_events WHERE session_pk = ?1 ORDER BY received_at_ms, id",
    )?;
    stmt.query_map(params![session_pk], |r| {
        Ok(EventRow {
            id: r.get(0)?,
            session_pk: r.get(1)?,
            source: r.get(2)?,
            event_name: r.get(3)?,
            notification_type: r.get(4)?,
            raw_status: r.get(5)?,
            status_after: r.get(6)?,
            received_at_ms: r.get(7)?,
        })
    })?
    .collect()
}

