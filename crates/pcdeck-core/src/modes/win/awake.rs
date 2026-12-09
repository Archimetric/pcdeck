//! `keep_awake` — 모드가 active 인 동안 화면·시스템 절전을 막는다 (F-02.8).
//!
//! 공식 문서 대조(2026-11-09, `nf-winbase-setthreadexecutionstate`): `ES_CONTINUOUS` 와 함께 준 상태는 **다음
//! `ES_CONTINUOUS` 호출까지 그 스레드에** 유지된다(스레드 단위). 그래서 실행마다 전용 스레드 하나가 상태를
//! 쥐고 잠들어 있다가, 해제 신호를 받으면 `ES_CONTINUOUS` 단독으로 풀고 끝난다. 코어가 끝나면 스레드도 끝나
//! OS 가 상태를 푼다 — 그래서 복구의 [그대로 두기] 는 다시 쥔다(`Engine::keep`). 문서: 사용자가 직접 절전하는
//! 것은 막지 못한다(막지 않는다).

use crate::modes::os::ActFail;
use std::collections::HashMap;
use std::sync::mpsc;
use std::sync::Mutex;
use std::thread::JoinHandle;
use windows::Win32::System::Power::{ES_CONTINUOUS, ES_DISPLAY_REQUIRED, ES_SYSTEM_REQUIRED, SetThreadExecutionState};

struct Holder {
    stop: mpsc::Sender<()>,
    join: JoinHandle<()>,
}

#[derive(Default)]
pub struct Awake {
    holders: Mutex<HashMap<i64, Holder>>,
}

impl Awake {
    fn map(&self) -> std::sync::MutexGuard<'_, HashMap<i64, Holder>> {
        self.holders.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
    }

    pub fn is_held(&self, run_id: i64) -> bool {
        self.map().contains_key(&run_id)
    }

    /// 켜기 (이미 켜져 있으면 그대로 — 멱등).
    pub fn acquire(&self, run_id: i64) -> Result<(), ActFail> {
        let mut map = self.map();
        if map.contains_key(&run_id) {
            return Ok(());
        }
        let (stop_tx, stop_rx) = mpsc::channel::<()>();
        let (ack_tx, ack_rx) = mpsc::channel::<bool>();
        let join = std::thread::Builder::new()
            .name(format!("pcdeck-keep-awake-{run_id}"))
            .stack_size(64 * 1024)
            .spawn(move || {
                // SAFETY: 플래그 상수만 넘긴다.
                let prev = unsafe { SetThreadExecutionState(ES_CONTINUOUS | ES_SYSTEM_REQUIRED | ES_DISPLAY_REQUIRED) };
                let ok = prev.0 != 0; // 문서: 실패하면 NULL(0)
                let _ = ack_tx.send(ok);
                if ok {
                    let _ = stop_rx.recv(); // 해제 신호 또는 보낸 쪽이 사라질 때까지
                    // SAFETY: 위와 같다. ES_CONTINUOUS 단독 = 이 스레드의 요구 해제.
                    unsafe { SetThreadExecutionState(ES_CONTINUOUS) };
                }
            })
            .map_err(|e| ActFail::os(i64::from(e.raw_os_error().unwrap_or(0))))?;
        match ack_rx.recv() {
            Ok(true) => {
                map.insert(run_id, Holder { stop: stop_tx, join });
                Ok(())
            }
            _ => {
                let _ = join.join();
                Err(ActFail::os(0))
            }
        }
    }

    /// 끄기 (켜져 있지 않으면 아무것도 안 함 — 멱등).
    pub fn release(&self, run_id: i64) {
        let holder = self.map().remove(&run_id);
        if let Some(h) = holder {
            let _ = h.stop.send(());
            let _ = h.join.join();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn acquire_release_is_idempotent() {
        let a = Awake::default();
        a.acquire(1).unwrap();
        a.acquire(1).unwrap();
        assert!(a.is_held(1));
        a.release(1);
        a.release(1);
        assert!(!a.is_held(1));
    }
}
