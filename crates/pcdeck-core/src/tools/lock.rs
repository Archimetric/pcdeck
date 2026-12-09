//! 도구 공용 "변경 중" 잠금 (R12-T2 — SPEC-R12 불변식 8 · §10 M-10 "그동안 다른 `tools.*` 변경 명령은 `BUSY`").
//!
//! 시작 프로그램·기본 앱·예약 작업 서비스의 **변경 동작**(스위치·제거·실행·중지·켜기·끄기·삭제·되돌리기·시작 때 재확정)은 모두 이 잠금 하나를
//! 쥐고 돈다. 한 도구가 바꾸는 동안 다른 도구의 변경은 `BUSY` 다(T1b·T3 때는 서비스마다 잠금이 따로 있어 "다른 `tools.*`" 를 막지 못했다).
//! 앱은 잠금 하나를 만들어 세 서비스에 복제본을 넘긴다(`app/startup.rs`). 서비스를 따로 만들면(`new`) 그 서비스만의 잠금이 생긴다 — 시험용.
//!
//! ## 규칙 (T1b 의 서비스 잠금 그대로 옮김)
//! - 잠금은 버려질 때(패닉 포함) 풀린다([`ToolsGuard`] 의 `Drop`).
//! - 쥔 지 그 잠금을 쥔 쪽의 `give_up`(기본 5분 — [`crate::tools::startup::limits::GIVE_UP`])이 지나면 "낡음" 으로 보고 다음 요청이 넘겨받는다
//!   (영구 `BUSY` 없음 — 차단 래치 탈출구, `circuit-breaker-escape-playbook`). 넘겨받은 뒤 늦게 끝난 일은 잠금을 풀지 않는다(번호가 다르면
//!   남의 잠금이다).
//! - (R12-T8, 구현 검토 R12I-L4) 정해진 단계마다 오래 기다리는 일(앱 제거 — 한 앱에 최대 30분)은 [`ToolsGuard::extend`] 로 그 단계의
//!   최대 대기만큼 "살아 있음" 을 다시 적는다 — 제거가 도는 동안 다른 변경이 5분 뒤 잠금을 넘겨받아 겹치지 않게.
//! - 읽기(목록)는 잠금을 쥐지 않는다. 목록 때의 재확정(`settle_unknown`)은 잠금을 쥐려다 `BUSY` 면 건너뛴다.

use crate::error::{CoreError, ErrorCode};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::time::{Duration, Instant};

/// 지금 잠금을 쥔 일(번호 = 누가 쥐었나, 시각 = 언제부터, 낡음 기준 = 쥔 쪽의 `give_up`).
#[derive(Clone, Copy, Debug)]
struct Held {
    id: u64,
    since: Instant,
    give_up: Duration,
}

impl Held {
    fn live(&self) -> bool {
        self.since.elapsed() < self.give_up
    }
}

#[derive(Debug, Default)]
struct Inner {
    slot: Mutex<Option<Held>>,
    next: AtomicU64,
}

/// 도구 공용 잠금(복제본끼리 같은 자리를 나눈다).
#[derive(Clone, Debug, Default)]
pub struct ToolsLock {
    inner: Arc<Inner>,
}

/// 쥔 잠금 — 버려질 때 풀린다. 그 사이 낡은 잠금으로 넘겨졌으면(번호가 다르면) 남의 잠금을 풀지 않는다.
#[derive(Debug)]
pub struct ToolsGuard {
    inner: Arc<Inner>,
    id: u64,
}

impl Drop for ToolsGuard {
    fn drop(&mut self) {
        let mut held = slot_of(&self.inner);
        if held.is_some_and(|h| h.id == self.id) {
            *held = None;
        }
    }
}

impl ToolsGuard {
    /// 아직 이 잠금을 쥐고 있으면 "지금부터 `give_up` 동안 살아 있음" 으로 다시 적는다(작업 생존 표시 — R12-T8, 구현 검토 R12I-L4). 일이
    /// 단계마다(앱 하나 제거마다) 부르면 한도가 그 단계의 최대 대기에 맞춰진다. 이미 넘겨졌으면(번호가 다르면) 아무것도 바꾸지 않고 거짓.
    /// 늘 유한한 값만 받으므로 영구 `BUSY` 는 생기지 않는다(멈춘 일은 마지막 표시 뒤 `give_up` 이 지나면 넘겨진다 — 차단 래치 탈출구).
    pub fn extend(&self, give_up: Duration) -> bool {
        let mut held = slot_of(&self.inner);
        match held.as_mut() {
            Some(h) if h.id == self.id => {
                h.since = Instant::now();
                h.give_up = give_up;
                true
            }
            _ => false,
        }
    }
}

fn slot_of(inner: &Inner) -> MutexGuard<'_, Option<Held>> {
    inner.slot.lock().unwrap_or_else(PoisonError::into_inner)
}

impl ToolsLock {
    /// 새 잠금(아무도 쥐지 않음).
    pub fn new() -> ToolsLock {
        ToolsLock::default()
    }

    /// 쥔다. 살아 있는 잠금이 있으면 `BUSY`(문구는 코드 기본값 — 03 §5.1). `give_up` = 이 일이 낡았다고 볼 때.
    pub fn acquire(&self, give_up: Duration) -> Result<ToolsGuard, CoreError> {
        let mut held = slot_of(&self.inner);
        if held.is_some_and(|h| h.live()) {
            return Err(CoreError::new(ErrorCode::Busy));
        }
        let id = self.inner.next.fetch_add(1, Ordering::Relaxed).wrapping_add(1);
        *held = Some(Held { id, since: Instant::now(), give_up });
        Ok(ToolsGuard { inner: Arc::clone(&self.inner), id })
    }

    /// 변경이 지금 돌고 있는가(낡은 잠금은 돌고 있지 않은 것으로 본다).
    pub fn is_busy(&self) -> bool {
        slot_of(&self.inner).is_some_and(|h| h.live())
    }

    /// 두 손잡이가 같은 잠금인가(앱 연결 시험용).
    pub fn same_as(&self, other: &ToolsLock) -> bool {
        Arc::ptr_eq(&self.inner, &other.inner)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn one_holder_at_a_time_and_released_on_drop() {
        let lock = ToolsLock::new();
        let other = lock.clone();
        let g = lock.acquire(Duration::from_secs(60)).unwrap();
        assert!(other.is_busy());
        assert_eq!(other.acquire(Duration::from_secs(60)).unwrap_err().code, ErrorCode::Busy);
        drop(g);
        assert!(!lock.is_busy());
        assert!(other.acquire(Duration::from_secs(60)).is_ok());
        assert!(lock.same_as(&other) && !lock.same_as(&ToolsLock::new()));
    }

    #[test]
    fn a_stale_holder_is_taken_over_and_its_late_drop_does_not_free_the_new_one() {
        let lock = ToolsLock::new();
        let old = lock.acquire(Duration::from_millis(10)).unwrap();
        std::thread::sleep(Duration::from_millis(30));
        assert!(!lock.is_busy(), "낡은 잠금은 돌고 있지 않은 것으로 본다");
        let new = lock.acquire(Duration::from_secs(60)).unwrap();
        drop(old);
        assert!(lock.is_busy(), "늦게 끝난 일이 넘겨받은 잠금을 풀지 않는다");
        drop(new);
        assert!(!lock.is_busy());
    }

    #[test]
    fn extend_keeps_a_live_holder_and_never_revives_a_taken_over_one() {
        let lock = ToolsLock::new();
        let g = lock.acquire(Duration::from_millis(40)).unwrap();
        assert!(g.extend(Duration::from_secs(60)));
        std::thread::sleep(Duration::from_millis(80));
        assert!(lock.is_busy(), "생존 표시 뒤에는 처음 한도를 넘겨도 살아 있다");
        assert_eq!(lock.acquire(Duration::from_secs(1)).unwrap_err().code, ErrorCode::Busy);
        assert!(g.extend(Duration::from_millis(10)));
        std::thread::sleep(Duration::from_millis(30));
        let new = lock.acquire(Duration::from_secs(60)).unwrap();
        assert!(!g.extend(Duration::from_secs(60)), "넘겨진 잠금은 되살리지 않는다");
        drop(g);
        assert!(lock.is_busy());
        drop(new);
    }

    #[test]
    fn a_panicking_holder_releases_the_lock() {
        let lock = ToolsLock::new();
        let l2 = lock.clone();
        let r = std::thread::spawn(move || {
            let _g = l2.acquire(Duration::from_secs(60)).unwrap();
            panic!("일 안 패닉");
        })
        .join();
        assert!(r.is_err());
        assert!(!lock.is_busy());
    }
}
