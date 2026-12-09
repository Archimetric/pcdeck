//! 세션 파일 폴링·시간 전환 스레드 (MASTERPLAN-R4 D-4·D-6, IF-02) — 자기 DB 연결 하나, 스레드 하나.
//!
//! 1초마다 깨어나서
//! - `claude_session_poll_sec`(기본 5초)마다 `<Claude 홈>\sessions` 를 한 번 본다(`SessionWatcher::poll` — 허용 이름만 연다,
//!   열기 지점은 코어 한 곳) → `ingest::ingest_file_signals`.
//! - 매번 `ingest::tick`(`done` → `idle` 10초, `working` 무신호 → `unknown`) — 새 타이머 스레드 없이 시각 비교(D-4).
//! - 1시간마다 `ingest::prune`(`claude_events` 7일 보존).
//! - 바뀐 행이 있으면 화면 스레드에 알린다([`super::notify`] — 같은 알림은 하나로 합쳐짐).
//!
//! 시작 직후 한 번: DB 에 열린 채(`ended` 아님) 남은 세션 중 pid 가 있는 행을 프로세스 확인해, 프로세스가 없거나 번호가
//! 재사용됐으면 `ended` 로 닫는다(F-04.10 — 이전 실행 사이에 끝난 세션이 칩 숫자에 영원히 남지 않게). 이 신호는 코어 공개
//! API(`ingest_file_signals` + `sessions::end_cause`)를 그대로 쓰므로 `claude_events` 에 출처 `session_file` 로 남는다.
//! pid 가 없는(훅으로만 본) 행은 확인할 길이 없어 그대로 둔다 — 보고 대상.
//!
//! Claude Code 에 아무것도 보내지 않는다(F-04.9). 실패는 events.log 에만 남기고 다음 회차에 다시 한다(래치 없음).

use pcdeck_core::claude::ingest::{self, Applied};
use pcdeck_core::claude::sessions::{self, FileSignal, FileSignalKind, ProcessProbe, SessionWatcher, WinProcessProbe};
use pcdeck_core::claude::{SessionStatus, TickRules};
use pcdeck_core::db::Database;
use std::path::PathBuf;
use std::sync::Arc;
use std::sync::atomic::{AtomicI64, AtomicU32, AtomicU64, Ordering};
use std::sync::mpsc::{self, RecvTimeoutError, Sender};
use std::thread::JoinHandle;
use std::time::Duration;

const WAKE_MS: u64 = 1_000;
const PRUNE_EVERY_MS: i64 = 60 * 60 * 1000;

/// 설정 값(화면 스레드가 바꾸면 다음 깨어남부터 쓴다).
#[derive(Debug)]
pub struct Live {
    pub poll_sec: AtomicU32,
    pub done_to_idle_ms: AtomicI64,
    pub working_stale_ms: AtomicI64,
    /// 진단: 폴링 횟수·마지막 폴링에서 연 파일 수·이름 규칙 밖 수·오류 수
    pub polls: AtomicU64,
    pub last_opened: AtomicU32,
    pub last_unlisted: AtomicU32,
    pub errors: AtomicU64,
}

impl Live {
    pub fn new(s: &pcdeck_core::claude::ClaudeSettings) -> Live {
        let l = Live {
            poll_sec: AtomicU32::new(5),
            done_to_idle_ms: AtomicI64::new(10_000),
            working_stale_ms: AtomicI64::new(30 * 60_000),
            polls: AtomicU64::new(0),
            last_opened: AtomicU32::new(0),
            last_unlisted: AtomicU32::new(0),
            errors: AtomicU64::new(0),
        };
        l.apply(s);
        l
    }

    pub fn apply(&self, s: &pcdeck_core::claude::ClaudeSettings) {
        let r = s.tick_rules();
        self.poll_sec.store(s.session_poll_sec.max(1), Ordering::Relaxed);
        self.done_to_idle_ms.store(r.done_to_idle_ms, Ordering::Relaxed);
        self.working_stale_ms.store(r.working_stale_ms, Ordering::Relaxed);
    }

    fn rules(&self) -> TickRules {
        TickRules {
            done_to_idle_ms: self.done_to_idle_ms.load(Ordering::Relaxed),
            working_stale_ms: self.working_stale_ms.load(Ordering::Relaxed),
        }
    }
}

pub struct Poller {
    stop: Sender<()>,
    join: Option<JoinHandle<()>>,
    pub live: Arc<Live>,
}

impl Poller {
    /// 스레드를 띄운다. `db` = 이 스레드 전용 연결(화면 스레드의 연결과 따로).
    pub fn start(db: Database, claude_home: PathBuf, live: Arc<Live>) -> Option<Poller> {
        let (tx, rx) = mpsc::channel::<()>();
        let l2 = Arc::clone(&live);
        let join = std::thread::Builder::new()
            .name("pcdeck-claude-poll".into())
            .spawn(move || run(db, claude_home, l2, rx))
            .ok()?;
        Some(Poller { stop: tx, join: Some(join), live })
    }

    /// 멈춤 신호 → 끝날 때까지 기다린다(최대 한 번의 폴링 시간). 두 번 불러도 된다.
    pub fn stop(&mut self) {
        let _ = self.stop.send(());
        if let Some(j) = self.join.take() {
            let _ = j.join();
        }
    }
}

impl Drop for Poller {
    fn drop(&mut self) {
        self.stop();
    }
}

fn report(applied: &[Applied]) {
    let changed = applied.iter().any(Applied::changed);
    let flash = applied.iter().any(|a| a.flash);
    if changed || flash {
        super::notify(flash);
    }
}

/// 이전 실행에서 열린 채 남은 행 중 프로세스가 사라진 것을 닫는 신호 (F-04.10).
pub fn stale_end_signals(rows: &[ingest::SessionRow], probe: &dyn ProcessProbe, now_ms: i64) -> Vec<FileSignal> {
    rows.iter()
        .filter(|r| r.status != SessionStatus::Ended)
        .filter_map(|r| {
            let pid = r.pid?;
            let cause = sessions::end_cause(probe.probe(pid), r.status_updated_at_ms)?;
            Some(FileSignal {
                session_id: Some(r.session_id.clone()),
                pid: Some(pid),
                cwd_label: None,
                name: None,
                raw_status: None,
                kind: FileSignalKind::Ended(cause),
                at_ms: now_ms,
            })
        })
        .collect()
}

fn run(mut db: Database, home: PathBuf, live: Arc<Live>, rx: mpsc::Receiver<()>) {
    let probe = WinProcessProbe;
    let mut watcher = SessionWatcher::new();
    let mut last_poll: Option<i64> = None;
    let mut last_prune: Option<i64> = None;
    let now = pcdeck_core::now_ms();
    match ingest::load_sessions(db.conn()) {
        Ok(rows) => {
            let sig = stale_end_signals(&rows, &probe, now);
            if !sig.is_empty() {
                match ingest::ingest_file_signals(db.conn_mut(), &sig, now) {
                    Ok(a) => {
                        crate::app::log(&format!("claude-poll startup-close ended={}", a.iter().filter(|x| x.changed()).count()));
                        report(&a);
                    }
                    Err(e) => crate::app::log(&format!("claude-poll startup-close-failed {e}")),
                }
            }
        }
        Err(e) => crate::app::log(&format!("claude-poll load-failed {e}")),
    }
    loop {
        let now = pcdeck_core::now_ms();
        let every = i64::from(live.poll_sec.load(Ordering::Relaxed).max(1)) * 1000;
        let mut applied = Vec::new();
        if last_poll.is_none_or(|t| now - t >= every || now < t) {
            last_poll = Some(now);
            let r = watcher.poll(&home, &probe, now);
            live.polls.fetch_add(1, Ordering::Relaxed);
            live.last_opened.store(u32::try_from(r.opened.len()).unwrap_or(u32::MAX), Ordering::Relaxed);
            live.last_unlisted.store(u32::try_from(r.unlisted).unwrap_or(u32::MAX), Ordering::Relaxed);
            if !r.signals.is_empty() {
                match ingest::ingest_file_signals(db.conn_mut(), &r.signals, now) {
                    Ok(a) => applied.extend(a),
                    Err(e) => {
                        live.errors.fetch_add(1, Ordering::Relaxed);
                        crate::app::log(&format!("claude-poll ingest-failed {e}"));
                    }
                }
            }
        }
        match ingest::tick(db.conn_mut(), now, &live.rules()) {
            Ok(a) => applied.extend(a),
            Err(e) => {
                live.errors.fetch_add(1, Ordering::Relaxed);
                crate::app::log(&format!("claude-poll tick-failed {e}"));
            }
        }
        if last_prune.is_none_or(|t| now - t >= PRUNE_EVERY_MS || now < t) {
            last_prune = Some(now);
            if let Err(e) = ingest::prune(db.conn_mut(), now) {
                crate::app::log(&format!("claude-poll prune-failed {e}"));
            }
        }
        report(&applied);
        match rx.recv_timeout(Duration::from_millis(WAKE_MS)) {
            Err(RecvTimeoutError::Timeout) => {}
            Ok(()) | Err(RecvTimeoutError::Disconnected) => break,
        }
    }
    crate::app::log(&format!("claude-poll stopped polls={}", live.polls.load(Ordering::Relaxed)));
}

#[cfg(test)]
mod tests {
    use super::*;
    use pcdeck_core::claude::sessions::{EndCause, ProcProbe};

    struct FakeProbe;
    impl ProcessProbe for FakeProbe {
        fn probe(&self, pid: u32) -> ProcProbe {
            match pid {
                1 => ProcProbe::Gone,
                2 => ProcProbe::Alive { created_ms: 1_000 },
                _ => ProcProbe::Alive { created_ms: 9_999_999 },
            }
        }
    }

    fn row(sid: &str, pid: Option<u32>, status: SessionStatus) -> ingest::SessionRow {
        ingest::SessionRow {
            id: 1,
            session_id: sid.into(),
            pid,
            cwd_label: None,
            session_name: None,
            status,
            status_source: None,
            status_updated_at_ms: Some(5_000),
            first_seen_at_ms: 0,
            last_seen_at_ms: 0,
            ended_at_ms: None,
        }
    }

    #[test]
    fn startup_closes_only_rows_whose_process_is_gone_or_reused() {
        let rows = [
            row("gone", Some(1), SessionStatus::Idle),
            row("alive", Some(2), SessionStatus::Working),
            row("reused", Some(3), SessionStatus::Idle),
            row("hook-only", None, SessionStatus::Idle),
            row("already", Some(1), SessionStatus::Ended),
        ];
        let s = stale_end_signals(&rows, &FakeProbe, 7_000);
        let got: Vec<(&str, FileSignalKind)> = s.iter().map(|x| (x.session_id.as_deref().unwrap(), x.kind)).collect();
        assert_eq!(
            got,
            [("gone", FileSignalKind::Ended(EndCause::ProcessGone)), ("reused", FileSignalKind::Ended(EndCause::PidReused))]
        );
    }
}
