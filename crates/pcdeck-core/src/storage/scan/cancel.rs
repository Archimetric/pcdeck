//! 취소·진행 (MASTERPLAN-R3 D-3: 항목 1,000개마다 + 디렉터리마다 확인 → 1초 안에 멈춤). 둘 다 메모리 안에만 있다 —
//! 디스크 래치 없음(차단 래치 플레이북). 작업 잠금(F-03.18)은 R3-T4 `storage/job.rs` 몫이다.

use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicI64, AtomicU64, Ordering};

/// 취소 신호. 복제본끼리 같은 신호를 나눈다.
#[derive(Clone, Debug, Default)]
pub struct CancelToken(Arc<AtomicBool>);

impl CancelToken {
    pub fn new() -> CancelToken {
        CancelToken::default()
    }

    pub fn cancel(&self) {
        self.0.store(true, Ordering::SeqCst);
    }

    pub fn is_cancelled(&self) -> bool {
        self.0.load(Ordering::SeqCst)
    }
}

/// 진행 값(`storage.status` 가 읽는다). 스캔 스레드만 쓴다.
#[derive(Debug, Default)]
pub struct Progress {
    pub scan_id: AtomicI64,
    pub entries_seen: AtomicU64,
    pub bytes_seen: AtomicU64,
    pub items_found: AtomicU64,
    pub truncated: AtomicBool,
}

impl Progress {
    pub fn new() -> Progress {
        Progress::default()
    }

    pub fn snapshot(&self) -> ProgressSnapshot {
        ProgressSnapshot {
            scan_id: self.scan_id.load(Ordering::Relaxed),
            entries_seen: self.entries_seen.load(Ordering::Relaxed),
            bytes_seen: self.bytes_seen.load(Ordering::Relaxed),
            items_found: self.items_found.load(Ordering::Relaxed),
            truncated: self.truncated.load(Ordering::Relaxed),
        }
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct ProgressSnapshot {
    pub scan_id: i64,
    pub entries_seen: u64,
    pub bytes_seen: u64,
    pub items_found: u64,
    pub truncated: bool,
}
