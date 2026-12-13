//! 수신 결과를 받는 쪽 — 속도 제한·거부 집계(순수)와 DB 에 쓰는 기본 구현 [`DbSink`].
//!
//! - 속도 제한([`RateWindow`]): 1초 창마다 50건(03 IF-01 "초당 50건"). 창이 바뀌면 바로 풀린다 — 래치가 아니다
//!   (차단 래치 플레이북).
//! - 거부 집계([`RejectTally`]): `hook_rejected` 는 1분 단위 집계만 남긴다(03 §4.5 — `http_status`·`count`·`window_sec`,
//!   본문 없음). 같은 분 안의 같은 `http_status` 는 한 행으로 합친다. 분이 바뀌거나 수신기가 멈출 때 쓴다.

use super::super::ingest::{self, Applied, HookSignal};
use super::wire::Reject;
use crate::db::Database;
use crate::event_log::{self, Actor, EventKind, EventLogError, EventRecord, Level};
use std::collections::BTreeMap;
use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};

/// 초당 허용 메시지 수(03 IF-01).
pub const RATE_PER_SEC: u32 = 50;
/// 거부 집계 창(초).
pub const REJECT_WINDOW_SEC: i64 = 60;

/// 1초 창 속도 제한.
#[derive(Clone, Copy, Debug, Default)]
pub struct RateWindow {
    window_start_ms: i64,
    count: u32,
}

impl RateWindow {
    /// 이 메시지를 받아도 되는가. 받으면 센다.
    pub fn admit(&mut self, now_ms: i64) -> bool {
        if now_ms < self.window_start_ms || now_ms - self.window_start_ms >= 1_000 {
            self.window_start_ms = now_ms;
            self.count = 0;
        }
        if self.count >= RATE_PER_SEC {
            return false;
        }
        self.count += 1;
        true
    }
}

/// 집계 한 행.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct RejectRow {
    pub http_status: i64,
    pub count: i64,
    /// 창이 시작된 시각(분 단위 내림, Unix ms) — `event_log.ts_ms`
    pub window_start_ms: i64,
}

/// 1분 거부 집계.
#[derive(Clone, Debug, Default)]
pub struct RejectTally {
    window: Option<i64>,
    counts: BTreeMap<i64, i64>,
}

impl RejectTally {
    fn bucket(now_ms: i64) -> i64 {
        now_ms.div_euclid(REJECT_WINDOW_SEC * 1_000) * REJECT_WINDOW_SEC * 1_000
    }

    /// 거부 하나를 센다. 분이 바뀌었으면 지난 분의 행들을 돌려준다(쓸 것).
    pub fn record(&mut self, why: Reject, now_ms: i64) -> Vec<RejectRow> {
        let out = self.flush_due(now_ms);
        self.window = Some(Self::bucket(now_ms));
        *self.counts.entry(why.http_status()).or_insert(0) += 1;
        out
    }

    /// 지금 시각이 다른 분이면 쌓인 행을 돌려주고 비운다.
    pub fn flush_due(&mut self, now_ms: i64) -> Vec<RejectRow> {
        match self.window {
            Some(w) if w != Self::bucket(now_ms) => self.flush_all(),
            _ => Vec::new(),
        }
    }

    /// 쌓인 행을 모두 돌려주고 비운다(멈출 때).
    pub fn flush_all(&mut self) -> Vec<RejectRow> {
        let Some(w) = self.window.take() else { return Vec::new() };
        std::mem::take(&mut self.counts)
            .into_iter()
            .map(|(http_status, count)| RejectRow { http_status, count, window_start_ms: w })
            .collect()
    }
}

/// 수신 결과를 받는 쪽. 수신 스레드 하나에서만 불린다.
pub trait Sink: Send {
    /// 검사를 통과한 신호.
    fn accepted(&mut self, sig: HookSignal, now_ms: i64);
    /// 거부(본문 없음).
    fn rejected(&mut self, why: Reject, now_ms: i64);
    /// 약 1초마다(밀린 집계 쓰기 등).
    fn tick(&mut self, _now_ms: i64) {}
    /// 수신기가 멈추기 직전 한 번.
    fn stopped(&mut self, _now_ms: i64) {}
}

/// 상태가 바뀐 뒤 부르는 알림(T4a 칩 다시 그리기 자리). 수신 스레드에서 불린다 — 짧게 끝내야 한다.
pub type AppliedHook = Box<dyn Fn(&Applied) + Send>;

/// DbSink 의 쓰기 실패 횟수(종류별). Sink 가 수신 스레드로 넘어간 뒤에도 밖에서 읽는다([`DbSink::failures`]) —
/// 수신기 정지 기록에 함께 남긴다. 값·본문 없음, 횟수만.
#[derive(Debug, Default)]
pub struct SinkFailures {
    ingest: AtomicU64,
    reject_write: AtomicU64,
}

impl SinkFailures {
    /// 훅 신호를 DB 에 적용하지 못한 횟수(신호를 잃음).
    pub fn ingest(&self) -> u64 {
        self.ingest.load(Ordering::Relaxed)
    }

    /// `hook_rejected` 집계 행을 쓰지 못한 횟수.
    pub fn reject_write(&self) -> u64 {
        self.reject_write.load(Ordering::Relaxed)
    }
}

/// 종류마다 첫 실패 한 번 부르는 기록 콜백 — (오류 종류 이름, SQLite 오류 코드). 값·본문·경로는 넘기지 않는다.
pub type SinkErrorLog = Box<dyn Fn(&'static str, Option<rusqlite::ErrorCode>) + Send>;

/// 오류 종류 이름 — [`DbSink::last_error`]·기록 콜백·`internal_error.module`.
pub const ERR_HOOK_INGEST: &str = "hook_ingest";
pub const ERR_REJECT_WRITE: &str = "hook_rejected_write";

fn sqlite_failure(e: &rusqlite::Error) -> Option<rusqlite::ffi::Error> {
    match e {
        rusqlite::Error::SqliteFailure(f, _) => Some(*f),
        _ => None,
    }
}

fn ingest_failure(e: &ingest::IngestError) -> Option<rusqlite::ffi::Error> {
    match e {
        ingest::IngestError::Sqlite(e) | ingest::IngestError::EventLog(EventLogError::Sqlite(e)) => sqlite_failure(e),
        _ => None,
    }
}

fn event_log_failure(e: &EventLogError) -> Option<rusqlite::ffi::Error> {
    match e {
        EventLogError::Sqlite(e) => sqlite_failure(e),
        _ => None,
    }
}

/// 기본 구현: 신호는 `ingest::ingest_hook`, 거부는 `hook_rejected` 1분 집계.
///
/// 쓰기 실패는 세 군데에 드러난다(R-045 지적 31) — ① 공유 실패 횟수([`DbSink::failures`], 수신기 정지 기록)
/// ② 종류마다 첫 실패 한 번의 기록 콜백([`DbSink::with_error_log`]) ③ 운영 DB 의 `internal_error` 한 행
/// (`module` = 종류 이름, `code` = SQLite 확장 오류 코드 — 없으면 0). 셋 다 값·본문·경로를 담지 않는다.
pub struct DbSink {
    db: Database,
    tally: RejectTally,
    on_applied: Option<AppliedHook>,
    /// 마지막 오류(진단용 — 값·본문 없음, 오류 종류 이름만)
    last_error: Option<&'static str>,
    failures: Arc<SinkFailures>,
    error_log: Option<SinkErrorLog>,
    /// 종류별(훅 적용, 거부 집계) `internal_error` 를 이미 남겼는가
    recorded: [bool; 2],
}

impl DbSink {
    pub fn new(db: Database, on_applied: Option<AppliedHook>) -> DbSink {
        DbSink {
            db,
            tally: RejectTally::default(),
            on_applied,
            last_error: None,
            failures: Arc::default(),
            error_log: None,
            recorded: [false; 2],
        }
    }

    /// 종류마다 첫 실패를 알릴 기록 콜백(앱 로그). 수신 스레드에서 불린다.
    pub fn with_error_log(mut self, log: SinkErrorLog) -> DbSink {
        self.error_log = Some(log);
        self
    }

    /// 실패 횟수 — Sink 를 수신기에 넘기기 전에 받아 둔다.
    pub fn failures(&self) -> Arc<SinkFailures> {
        Arc::clone(&self.failures)
    }

    pub fn last_error(&self) -> Option<&'static str> {
        self.last_error
    }

    pub fn db(&self) -> &Database {
        &self.db
    }

    fn fail(&mut self, kind: &'static str, failure: Option<rusqlite::ffi::Error>, now_ms: i64) {
        self.last_error = Some(kind);
        let (counter, slot) = if kind == ERR_HOOK_INGEST { (&self.failures.ingest, 0) } else { (&self.failures.reject_write, 1) };
        let n = counter.fetch_add(1, Ordering::Relaxed).saturating_add(1);
        if n == 1
            && let Some(log) = &self.error_log
        {
            log(kind, failure.map(|f| f.code));
        }
        // 같은 DB 가 막혀 있으면 이 기록도 실패할 수 있다 — 남을 때까지 1·2·4·8…번째 실패에서 다시 시도(매번 기다리지 않게).
        if !self.recorded[slot] && n.is_power_of_two() {
            let rec = EventRecord::new(EventKind::InternalError, Level::Error, Actor::System, now_ms)
                .detail("module", kind)
                .detail("code", i64::from(failure.map_or(0, |f| f.extended_code)));
            self.recorded[slot] = event_log::write(self.db.conn(), &rec).is_ok();
        }
    }

    fn write_rows(&mut self, rows: Vec<RejectRow>, now_ms: i64) {
        for r in rows {
            let rec = EventRecord::new(EventKind::HookRejected, Level::Warn, Actor::System, r.window_start_ms)
                .detail("http_status", r.http_status)
                .detail("count", r.count)
                .detail("window_sec", REJECT_WINDOW_SEC);
            if let Err(e) = event_log::write(self.db.conn(), &rec) {
                self.fail(ERR_REJECT_WRITE, event_log_failure(&e), now_ms);
            }
        }
    }
}

impl Sink for DbSink {
    fn accepted(&mut self, sig: HookSignal, now_ms: i64) {
        match ingest::ingest_hook(self.db.conn_mut(), &sig, now_ms) {
            Ok(applied) => {
                if let Some(f) = &self.on_applied {
                    f(&applied);
                }
            }
            Err(e) => self.fail(ERR_HOOK_INGEST, ingest_failure(&e), now_ms),
        }
    }

    fn rejected(&mut self, why: Reject, now_ms: i64) {
        let rows = self.tally.record(why, now_ms);
        self.write_rows(rows, now_ms);
    }

    fn tick(&mut self, now_ms: i64) {
        let rows = self.tally.flush_due(now_ms);
        self.write_rows(rows, now_ms);
    }

    fn stopped(&mut self, now_ms: i64) {
        let rows = self.tally.flush_all();
        self.write_rows(rows, now_ms);
    }
}
