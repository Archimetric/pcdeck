//! 내 기기 서비스 자리(R5-T7c) — 잠금은 **꺼내는 동안만** 쥔다.
//!
//! T7a 까지는 `Mutex<Option<PeerService>>` 를 잡은 채 명령을 처리해서, `pairing.discover`(약 6초)·`pairing.join` 의 이름 해석·
//! `peers.wake` 켜짐 확인 동안 다른 모든 `peers.*` 명령(대시보드의 `peers.list`·`pairing.status` 폴링 포함)이 그 뒤에 줄을 섰다
//! (화면이 멈춘 것처럼 보임 — T7a 보고 #8). 이제 자리에는 `Arc<T>` 를 두고, [`SharedSlot::with`] 는 잠금 안에서 `Arc` 만 복제해
//! 꺼낸 뒤 잠금을 풀고 `f` 를 부른다. 명령들은 서로 기다리지 않는다 — 코어(`PeerService`) 안의 상태 잠금(DB·수신 상태·상태표·
//! 호스트 대기·조이너 세션·깨우기·한도)은 문장 또는 짧은 블록 범위로만 쥔다(R5-T7c 에서 읽어 확인한 범위: `peers/mod.rs`·
//! `pairing/{host,joiner}.rs`·`handler.rs`·`poll.rs`·`wake.rs`·`revoke.rs`). 네트워크 입출력 동안 쥐는 잠금은 "같은 기기로 가는
//! 요청 직렬화"(`poll::Requester` — 사양의 요청자 규칙)뿐이라, 다른 기기·다른 명령은 막지 않는다.
//!
//! 멈춤([`SharedSlot::take`])은 자리를 비우고 `Arc` 를 돌려준다. 처리 중인 명령이 아직 같은 `Arc` 를 쥐고 있어도 멈춤을 기다리게
//! 하지 않는다 — 부르는 쪽이 `PeerService::shutdown(&self)` 로 바로 멈추고(멈춤 표시·소켓 닫기·주기 스레드 끝), 처리 중이던
//! 명령은 멈춤 표시를 보고 끝난다.

use std::sync::{Arc, Mutex, PoisonError};

/// `Arc<T>` 하나를 담는 자리.
pub(crate) struct SharedSlot<T> {
    inner: Mutex<Option<Arc<T>>>,
}

impl<T> SharedSlot<T> {
    pub(crate) const fn new() -> SharedSlot<T> {
        SharedSlot { inner: Mutex::new(None) }
    }

    pub(crate) fn put(&self, value: T) {
        *self.inner.lock().unwrap_or_else(PoisonError::into_inner) = Some(Arc::new(value));
    }

    /// 자리를 비우고 들어 있던 것을 돌려준다(두 번째부터는 `None`).
    pub(crate) fn take(&self) -> Option<Arc<T>> {
        self.inner.lock().unwrap_or_else(PoisonError::into_inner).take()
    }

    /// 들어 있으면 `f` — **잠금 밖에서** 부른다(잠금은 `Arc` 복제 동안만).
    pub(crate) fn with<R>(&self, f: impl FnOnce(&T) -> R) -> Option<R> {
        let got = self.inner.lock().unwrap_or_else(PoisonError::into_inner).as_ref().map(Arc::clone);
        got.map(|v| f(&v))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::{AtomicBool, Ordering};
    use std::sync::mpsc;
    use std::time::{Duration, Instant};

    /// 시험용 "서비스": 멈춤 표시만 있다.
    #[derive(Default)]
    struct Svc {
        stopped: AtomicBool,
    }

    /// 긴 명령(발견 흉내 — 신호가 올 때까지 막힘)이 도는 동안 다른 명령은 기다리지 않고 바로 끝난다. T7a 방식(잠금을 쥔 채
    /// 처리)이면 두 번째 `with` 가 첫 명령이 끝날 때까지 막혀 이 시험이 시간 초과로 실패한다.
    #[test]
    fn a_long_command_does_not_block_other_commands() {
        let slot: &'static SharedSlot<Svc> = Box::leak(Box::new(SharedSlot::new()));
        slot.put(Svc::default());
        let (entered_tx, entered_rx) = mpsc::channel::<()>();
        let (release_tx, release_rx) = mpsc::channel::<()>();
        let long = std::thread::spawn(move || {
            slot.with(|_svc| {
                entered_tx.send(()).unwrap();
                release_rx.recv_timeout(Duration::from_secs(20)).expect("풀어 줌");
            })
        });
        entered_rx.recv_timeout(Duration::from_secs(10)).expect("긴 명령이 시작됨");
        // 긴 명령이 아직 막혀 있는 동안 — 다른 스레드의 짧은 명령.
        let (done_tx, done_rx) = mpsc::channel::<Duration>();
        std::thread::spawn(move || {
            let t0 = Instant::now();
            let r = slot.with(|_svc| 7);
            assert_eq!(r, Some(7));
            done_tx.send(t0.elapsed()).unwrap();
        });
        let took = done_rx.recv_timeout(Duration::from_secs(5)).expect("짧은 명령이 긴 명령을 기다리지 않고 끝남");
        assert!(took < Duration::from_secs(1), "짧은 명령 {took:?}");
        release_tx.send(()).unwrap();
        assert_eq!(long.join().unwrap(), Some(()));
    }

    /// 멈춤(`take`)도 처리 중인 명령을 기다리지 않는다 — 꺼낸 `Arc` 로 바로 멈추고, 처리 중이던 명령은 같은 서비스에서 멈춤을 본다.
    /// 그 뒤의 명령은 서비스 없음(`None`).
    #[test]
    fn stop_does_not_wait_for_a_running_command_and_later_commands_see_none() {
        let slot: &'static SharedSlot<Svc> = Box::leak(Box::new(SharedSlot::new()));
        slot.put(Svc::default());
        let (entered_tx, entered_rx) = mpsc::channel::<()>();
        let (release_tx, release_rx) = mpsc::channel::<()>();
        let long = std::thread::spawn(move || {
            slot.with(|svc| {
                entered_tx.send(()).unwrap();
                release_rx.recv_timeout(Duration::from_secs(20)).expect("풀어 줌");
                svc.stopped.load(Ordering::SeqCst)
            })
        });
        entered_rx.recv_timeout(Duration::from_secs(10)).expect("긴 명령이 시작됨");
        let t0 = Instant::now();
        let taken = slot.take().expect("자리에 서비스가 있었다");
        taken.stopped.store(true, Ordering::SeqCst);
        assert!(t0.elapsed() < Duration::from_secs(1), "멈춤이 처리 중인 명령을 기다렸다");
        assert!(slot.take().is_none(), "두 번째 take = None");
        assert_eq!(slot.with(|_| 1), None, "멈춘 뒤의 명령 = 서비스 없음");
        release_tx.send(()).unwrap();
        assert_eq!(long.join().unwrap(), Some(true), "처리 중이던 명령이 멈춤 표시를 봄");
        assert_eq!(Arc::strong_count(&taken), 1, "처리 중이던 명령이 끝나면 쥔 쪽은 멈춘 쪽 하나");
    }

    #[test]
    fn empty_slot_is_none() {
        let slot: SharedSlot<Svc> = SharedSlot::new();
        assert_eq!(slot.with(|_| 1), None);
        assert!(slot.take().is_none());
    }
}
