//! 타이머 (F-10.1, AC-50) — `widget_timers` 한 행이 타이머 하나다. 상태 머신은 DB 행 그대로:
//!
//! ```text
//!   start ──▶ running ──pause──▶ paused ──resume──▶ running
//!               │  ▲                │
//!               │  └──(재시작: 행을 다시 읽음)
//!               ├──cancel──▶ cancelled  ◀──cancel──┘
//!               └──(ends_at_ms ≤ 지금)── take_expired ──▶ done   (한 번만 — 아래)
//! ```
//!
//! - **시각은 벽시계(Unix ms)** 다. 앱을 껐다 켜도 이어 가려면 프로세스 안의 단조 시계로는 안 된다. 모든 함수가
//!   `now_ms` 를 인자로 받는다(시험이 시각을 주입한다 — 화면은 `crate::now_ms()` 를 넘긴다).
//! - **남은 시간** = 실행 중이면 `ends_at_ms - 지금`, 일시정지면 `remaining_ms`. 0 아래로 내려가지 않고 `duration_ms`
//!   위로 올라가지 않는다(시계가 뒤로 가도 "남은 40분" 같은 값이 나오지 않게 — 위로 자르면 종료 시각이 미뤄진 것처럼
//!   보이는 대신 길이를 넘지 않는다. 종료 판정은 `ends_at_ms` 그대로).
//! - **만료 알림 한 번**: [`take_expired`] 가 `UPDATE … SET state='done' WHERE state='running' AND ends_at_ms <= 지금` 으로
//!   행을 마감하고, 그 UPDATE 가 바꾼 행만 돌려준다. 같은 행은 다시 `running` 이 될 길이 없으므로(재개는 `paused` 만) 두
//!   번째 호출·두 번째 재시작에는 빈 목록 — 알림을 띄울지는 부르는 쪽이 이 목록으로만 정한다.
//! - 동시에 진행 중(running·paused)인 타이머는 하나다. 진행 중이 있으면 [`start`] 는 `AlreadyActive`.
//! - 라벨(`label`)은 쓰지 않는다(NULL) — 화면이 고르는 것은 길이뿐이다.
//!
//! 쓰는 곳은 화면 스레드 하나(코어 프로세스의 화면 쪽 DB 연결)라 행 경합이 없다. 그래도 읽고-쓰는 함수는 트랜잭션으로 묶는다.

use rusqlite::{Connection, OptionalExtension, Row, TransactionBehavior, params};
use std::fmt;

/// 기본 길이 25분 (F-10.1 — 일반적인 집중 타이머 관행).
pub const DEFAULT_MINUTES: u32 = 25;
/// 패널이 보이는 길이 선택지 (분). 과하지 않게 셋.
pub const CHOICES_MINUTES: [u32; 3] = [15, DEFAULT_MINUTES, 50];
/// 시작 명령이 받는 길이 범위 (분).
pub const MIN_MINUTES: u32 = 1;
pub const MAX_MINUTES: u32 = 180;
pub const MINUTE_MS: i64 = 60_000;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TimerState {
    Running,
    Paused,
    Done,
    Cancelled,
}

impl TimerState {
    pub const ALL: [TimerState; 4] = [TimerState::Running, TimerState::Paused, TimerState::Done, TimerState::Cancelled];

    /// `widget_timers.state` CHECK 값 (03 §4.3).
    pub fn as_str(self) -> &'static str {
        match self {
            TimerState::Running => "running",
            TimerState::Paused => "paused",
            TimerState::Done => "done",
            TimerState::Cancelled => "cancelled",
        }
    }

    pub fn parse(s: &str) -> Option<TimerState> {
        TimerState::ALL.into_iter().find(|t| t.as_str() == s)
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Timer {
    pub id: i64,
    pub duration_ms: i64,
    pub started_at_ms: i64,
    pub ends_at_ms: i64,
    /// 일시정지 중일 때만 값이 있다
    pub remaining_ms: Option<i64>,
    pub state: TimerState,
}

impl Timer {
    /// 지금 남은 시간(ms). 0 ~ `duration_ms`. 끝났거나 취소됐으면 0.
    pub fn remaining_at(&self, now_ms: i64) -> i64 {
        let raw = match self.state {
            TimerState::Running => self.ends_at_ms.saturating_sub(now_ms),
            TimerState::Paused => self.remaining_ms.unwrap_or(0),
            TimerState::Done | TimerState::Cancelled => 0,
        };
        raw.clamp(0, self.duration_ms.max(0))
    }

    /// 실행 중이고 종료 시각이 지났다 (아직 `done` 으로 마감되지 않았을 수 있다).
    pub fn is_due(&self, now_ms: i64) -> bool {
        self.state == TimerState::Running && now_ms >= self.ends_at_ms
    }

    pub fn is_active(&self) -> bool {
        matches!(self.state, TimerState::Running | TimerState::Paused)
    }

    /// 화면에 보이는 "남은 N분" 의 N — 올림(24분 59초 = 25분, 마지막 1분 동안 1분). 끝났으면 0.
    pub fn display_minutes(&self, now_ms: i64) -> i64 {
        let r = self.remaining_at(now_ms);
        (r + MINUTE_MS - 1) / MINUTE_MS
    }

    /// 표시("남은 N분")가 다음에 바뀌는 시각까지 남은 ms — 실행 중일 때만. 화면은 이때만 다시 그린다(1초마다 그리지 않음).
    /// 마지막 1분이면 종료 시각까지. 값은 1 이상.
    pub fn ms_until_display_change(&self, now_ms: i64) -> Option<i64> {
        if self.state != TimerState::Running {
            return None;
        }
        let r = self.remaining_at(now_ms);
        if r <= 0 {
            return Some(1);
        }
        let m = (r + MINUTE_MS - 1) / MINUTE_MS;
        Some((r - (m - 1) * MINUTE_MS).max(1))
    }
}

#[derive(Debug)]
pub enum TimerError {
    /// 진행 중인 타이머가 이미 있다
    AlreadyActive,
    /// 진행 중인 타이머가 없다
    NoTimer,
    /// 일시정지는 실행 중일 때만
    NotRunning,
    /// 재개는 일시정지 중일 때만
    NotPaused,
    /// 길이가 범위 밖
    InvalidMinutes,
    Db(rusqlite::Error),
}

impl TimerError {
    /// 사람용 문구(문구 표 `resp_widgets.rs`). DB 오류는 화면 문구가 아니라 `INTERNAL` 로 낸다.
    pub fn msg(&self) -> crate::i18n::Msg {
        use crate::i18n::Msg;
        match self {
            TimerError::AlreadyActive => Msg::new("widgets.timer.already_active"),
            TimerError::NoTimer => Msg::new("widgets.timer.none"),
            TimerError::NotRunning => Msg::new("widgets.timer.not_running"),
            TimerError::NotPaused => Msg::new("widgets.timer.not_paused"),
            TimerError::InvalidMinutes => {
                Msg::new("widgets.timer.minutes").with("min", MIN_MINUTES.to_string()).with("max", MAX_MINUTES.to_string())
            }
            TimerError::Db(_) => Msg::new("error.internal"),
        }
    }
}

impl fmt::Display for TimerError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            TimerError::Db(e) => write!(f, "DB error: {e}"),
            other => f.write_str(&other.msg().render(crate::i18n::Lang::Ko)),
        }
    }
}

impl std::error::Error for TimerError {}

impl From<rusqlite::Error> for TimerError {
    fn from(e: rusqlite::Error) -> Self {
        TimerError::Db(e)
    }
}

const COLUMNS: &str = "id, duration_ms, started_at_ms, ends_at_ms, remaining_ms, state";

fn row(r: &Row<'_>) -> rusqlite::Result<Timer> {
    let state: String = r.get(5)?;
    Ok(Timer {
        id: r.get(0)?,
        duration_ms: r.get(1)?,
        started_at_ms: r.get(2)?,
        ends_at_ms: r.get(3)?,
        remaining_ms: r.get(4)?,
        // CHECK 가 막으므로 다른 값은 없다. 있으면(손으로 고친 DB) 끝난 것으로 본다 — 알림을 만들지 않는 쪽
        state: TimerState::parse(&state).unwrap_or(TimerState::Done),
    })
}

/// 진행 중(running·paused)인 타이머 — 여럿이면(정상 경로에서는 없음) 가장 최근 것.
pub fn active(conn: &Connection) -> rusqlite::Result<Option<Timer>> {
    conn.query_row(
        &format!("SELECT {COLUMNS} FROM widget_timers WHERE state IN ('running', 'paused') ORDER BY id DESC LIMIT 1"),
        [],
        row,
    )
    .optional()
}

pub fn get(conn: &Connection, id: i64) -> rusqlite::Result<Option<Timer>> {
    conn.query_row(&format!("SELECT {COLUMNS} FROM widget_timers WHERE id = ?1"), params![id], row).optional()
}

/// 새 타이머를 시작한다. 진행 중인 것이 있으면 `AlreadyActive`(먼저 취소해야 한다).
pub fn start(conn: &Connection, minutes: u32, now_ms: i64) -> Result<Timer, TimerError> {
    if !(MIN_MINUTES..=MAX_MINUTES).contains(&minutes) {
        return Err(TimerError::InvalidMinutes);
    }
    let duration_ms = i64::from(minutes) * MINUTE_MS;
    let tx = rusqlite::Transaction::new_unchecked(conn, TransactionBehavior::Immediate)?;
    if active(&tx)?.is_some() {
        return Err(TimerError::AlreadyActive);
    }
    tx.execute(
        "INSERT INTO widget_timers (label, duration_ms, started_at_ms, ends_at_ms, remaining_ms, state) \
         VALUES (NULL, ?1, ?2, ?3, NULL, 'running')",
        params![duration_ms, now_ms, now_ms.saturating_add(duration_ms)],
    )?;
    let id = tx.last_insert_rowid();
    tx.commit()?;
    get(conn, id)?.ok_or(TimerError::NoTimer)
}

/// 실행 중 → 일시정지. 남은 시간을 `remaining_ms` 에 적는다(`ends_at_ms` 는 NOT NULL 이라 그대로 둔다 — 재개 때 새로 정한다).
/// 종료 시각이 이미 지났으면 일시정지하지 않는다(`NotRunning`) — 부르는 쪽이 먼저 [`take_expired`] 로 마감한다.
pub fn pause(conn: &Connection, now_ms: i64) -> Result<Timer, TimerError> {
    let tx = rusqlite::Transaction::new_unchecked(conn, TransactionBehavior::Immediate)?;
    let t = active(&tx)?.ok_or(TimerError::NoTimer)?;
    if t.state != TimerState::Running || t.is_due(now_ms) {
        return Err(TimerError::NotRunning);
    }
    let remaining = t.remaining_at(now_ms);
    tx.execute(
        "UPDATE widget_timers SET state = 'paused', remaining_ms = ?2 WHERE id = ?1 AND state = 'running'",
        params![t.id, remaining],
    )?;
    tx.commit()?;
    get(conn, t.id)?.ok_or(TimerError::NoTimer)
}

/// 일시정지 → 실행 중. 종료 시각 = 지금 + 남은 시간.
pub fn resume(conn: &Connection, now_ms: i64) -> Result<Timer, TimerError> {
    let tx = rusqlite::Transaction::new_unchecked(conn, TransactionBehavior::Immediate)?;
    let t = active(&tx)?.ok_or(TimerError::NoTimer)?;
    if t.state != TimerState::Paused {
        return Err(TimerError::NotPaused);
    }
    let remaining = t.remaining_at(now_ms);
    tx.execute(
        "UPDATE widget_timers SET state = 'running', ends_at_ms = ?2, remaining_ms = NULL WHERE id = ?1 AND state = 'paused'",
        params![t.id, now_ms.saturating_add(remaining)],
    )?;
    tx.commit()?;
    get(conn, t.id)?.ok_or(TimerError::NoTimer)
}

/// 진행 중인 타이머를 취소한다. 남은 시간은 일시정지 때처럼 `remaining_ms` 에 남긴다(기록용).
pub fn cancel(conn: &Connection, now_ms: i64) -> Result<Timer, TimerError> {
    let tx = rusqlite::Transaction::new_unchecked(conn, TransactionBehavior::Immediate)?;
    let t = active(&tx)?.ok_or(TimerError::NoTimer)?;
    let remaining = t.remaining_at(now_ms);
    tx.execute(
        "UPDATE widget_timers SET state = 'cancelled', remaining_ms = ?2 WHERE id = ?1 AND state IN ('running', 'paused')",
        params![t.id, remaining],
    )?;
    tx.commit()?;
    get(conn, t.id)?.ok_or(TimerError::NoTimer)
}

/// 종료 시각이 지난 실행 중 타이머를 `done` 으로 마감하고 **이번에 마감한 것만** 돌려준다(만료 알림 한 번 — 머리말).
pub fn take_expired(conn: &Connection, now_ms: i64) -> rusqlite::Result<Vec<Timer>> {
    let tx = rusqlite::Transaction::new_unchecked(conn, TransactionBehavior::Immediate)?;
    let due: Vec<i64> = {
        let mut stmt = tx.prepare("SELECT id FROM widget_timers WHERE state = 'running' AND ends_at_ms <= ?1 ORDER BY id")?;
        let ids = stmt.query_map(params![now_ms], |r| r.get(0))?.collect::<rusqlite::Result<Vec<i64>>>()?;
        ids
    };
    let mut closed = Vec::with_capacity(due.len());
    for id in due {
        let n = tx.execute(
            "UPDATE widget_timers SET state = 'done', remaining_ms = 0 WHERE id = ?1 AND state = 'running' AND ends_at_ms <= ?2",
            params![id, now_ms],
        )?;
        if n == 1 {
            closed.push(id);
        }
    }
    tx.commit()?;
    let mut out = Vec::with_capacity(closed.len());
    for id in closed {
        if let Some(t) = get(conn, id)? {
            out.push(t);
        }
    }
    Ok(out)
}
