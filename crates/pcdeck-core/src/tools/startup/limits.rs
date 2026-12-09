//! 화면 응답 시간 제한 (SPEC-R12 불변식 8 · §10 M-10, R12-T1b).
//!
//! **시간 제한은 화면 응답의 제한이지 동작의 중단이 아니다.** [`run_limited`] 는 일을 새 스레드에서 돌리고 부르는 쪽(대시보드 작업 스레드)은
//! 제한 시간까지만 기다린다. 넘으면 `TOOLS_TIMEOUT` 을 돌려주지만 일은 끝까지 돌아 변경 기록을 스스로 확정한다(선기록 → 쓰기 → 다시 읽기 →
//! 확정은 일 안에 있다). 그동안 서비스 잠금은 그 일이 쥐고 있어 다른 변경은 `BUSY`([`super::StartupService`] 의 잠금).
//!
//! 일이 [`Limits::give_up`](5분) 안에 끝나지 않으면 잠금은 "낡음" 으로 보고 다음 잠금 요청이 넘겨받는다(영구 `BUSY` 없음 — 차단 래치 탈출구).
//! 그 행은 `pending` 으로 남고(DDL 에 `unknown` 상태가 없다 — `pending` = 결과 모름), 다음 목록(`tools.startup.list`)·다음 시작 때의
//! 재확정이 실제 값으로 확정한다(`not_applied` 로 단정하지 않음). 늦게 끝난 일의 확정은 이미 확정된 행을 바꾸지 않는다(`settle_change` 는
//! `pending` 행만 바꾼다).

use crate::error::{CoreError, ErrorCode};
use rusqlite::Connection;
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::sync::mpsc::{RecvTimeoutError, sync_channel};
use std::time::Duration;

/// 열거 응답 제한(불변식 8 — 10초).
pub const LIST_LIMIT: Duration = Duration::from_secs(10);
/// 동작 응답 제한(불변식 8 — 30초).
pub const ACTION_LIMIT: Duration = Duration::from_secs(30);
/// 끝나지 않은 동작을 "결과 모름" 으로 두고 잠금을 넘기는 때(M-10 — 5분).
pub const GIVE_UP: Duration = Duration::from_secs(5 * 60);

/// 시간 제한 묶음(시험은 짧게 준다).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Limits {
    pub list: Duration,
    pub action: Duration,
    pub give_up: Duration,
}

impl Default for Limits {
    fn default() -> Limits {
        Limits { list: LIST_LIMIT, action: ACTION_LIMIT, give_up: GIVE_UP }
    }
}

/// 시간 제한 오류(그 동작은 아직 돈다 — 문구는 코드 기본값, 03 §5.1).
pub fn timeout_error() -> CoreError {
    CoreError::new(ErrorCode::ToolsTimeout)
}

/// 일 스레드로 넘기는 DB 손잡이(자기 연결 — 대시보드 작업마다 새로 연다).
pub trait DbHandle: Send + 'static {
    fn conn(&self) -> &Connection;
}

impl DbHandle for Connection {
    fn conn(&self) -> &Connection {
        self
    }
}

impl DbHandle for crate::db::Database {
    fn conn(&self) -> &Connection {
        crate::db::Database::conn(self)
    }
}

/// `work` 를 새 스레드에서 돌리고 `limit` 까지만 기다린다. 넘으면 `TOOLS_TIMEOUT`(일은 계속 돈다). 일의 패닉은 `INTERNAL`.
/// 스레드를 만들지 못하면 일을 하지 않고 `INTERNAL`.
pub fn run_limited<T, F>(limit: Duration, work: F) -> Result<T, CoreError>
where
    T: Send + 'static,
    F: FnOnce() -> Result<T, CoreError> + Send + 'static,
{
    let (tx, rx) = sync_channel(1);
    std::thread::Builder::new()
        .name("pcdeck-tools-op".into())
        .spawn(move || {
            let r = catch_unwind(AssertUnwindSafe(work)).unwrap_or_else(|_| Err(CoreError::new(ErrorCode::Internal)));
            // 받는 쪽이 이미 시간 제한으로 떠났으면 버린다(기록은 일 안에서 이미 확정했다)
            let _ = tx.send(r);
        })
        .map_err(|_| CoreError::new(ErrorCode::Internal))?;
    match rx.recv_timeout(limit) {
        Ok(r) => r,
        Err(RecvTimeoutError::Timeout) => Err(timeout_error()),
        Err(RecvTimeoutError::Disconnected) => Err(CoreError::new(ErrorCode::Internal)),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::Arc;
    use std::sync::atomic::{AtomicBool, Ordering};

    #[test]
    fn answers_in_time_or_times_out_while_the_work_keeps_running() {
        assert_eq!(run_limited(Duration::from_secs(5), || Ok(7)), Ok(7));
        let done = Arc::new(AtomicBool::new(false));
        let flag = Arc::clone(&done);
        let r: Result<(), CoreError> = run_limited(Duration::from_millis(20), move || {
            std::thread::sleep(Duration::from_millis(200));
            flag.store(true, Ordering::SeqCst);
            Ok(())
        });
        assert_eq!(r.unwrap_err().code, ErrorCode::ToolsTimeout);
        assert!(!done.load(Ordering::SeqCst), "응답은 먼저 돌아왔다");
        let start = std::time::Instant::now();
        while !done.load(Ordering::SeqCst) && start.elapsed() < Duration::from_secs(5) {
            std::thread::sleep(Duration::from_millis(10));
        }
        assert!(done.load(Ordering::SeqCst), "일은 중단되지 않고 끝까지 돌았다");
        let p: Result<(), CoreError> = run_limited(Duration::from_secs(5), || panic!("일 안 패닉"));
        assert_eq!(p.unwrap_err().code, ErrorCode::Internal);
    }
}
