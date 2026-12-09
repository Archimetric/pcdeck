//! 음악 작업 스레드와 앱이 쥐는 손잡이 [`MediaHandle`] (SPEC-R7 S2 §2.2).
//!
//! ## 스레드
//! 전용 스레드 하나(`pcdeck-media`)가 공급자를 **그 스레드 안에서** 만들고(실제 공급자는 그때 COM 을 MTA 로 초기화한다) 끝날 때
//! 그 스레드에서 버린다. 앱 UI 스레드는 대시보드를 처음 연 뒤 STA 가 되므로, 비동기 결과를 막고 기다리는 일은 UI 스레드에서 하지
//! 않는다 — 이 손잡이의 모든 메서드는 **막지 않는다**(`shutdown` 의 합류만 예외, 아래 상한).
//!
//! 스레드는 메시지 하나를 `recv_timeout` 으로 기다린다(바쁜 대기 없음):
//! - 깨우기(공급자 이벤트) → "다시 읽기 필요" 표시. 연달아 오면 [`ServiceOptions::min_refresh_gap`] 마다 한 번만 읽는다.
//! - 조작 → 공급자에서 실행 → 결과 기록 → 변경 알림 → 바로 다시 읽기.
//! - 느린 보정 주기 [`ServiceOptions::poll`](기본 5초) — 이벤트를 놓쳐도 바로잡는다.
//! - 종료.
//!
//! ## 변경 알림
//! `notify` 콜백은 **작업 스레드에서** 불린다 — 화면에 보일 값이 달라졌을 때([`super::MediaSnapshot::differs_for_ui`])와 조작이
//! 끝났을 때만. 앱은 그 안에서 그리지 말고 자기 창에 메시지만 올린다(예: `PostMessageW(hwnd, WM_APP_MEDIA, 0, 0)` — `HWND` 는
//! `Send` 가 아니므로 `isize` 로 들고 들어간다). 그 메시지에서 [`MediaHandle::snapshot`]·[`MediaHandle::last_control`] 를 읽는다.
//!
//! ## 연타 방지
//! [`MediaHandle::control`] 은 마지막으로 받은 조작 뒤 [`ServiceOptions::debounce_ms`](300 ms) 안에 온 조작을 받지 않는다
//! ([`Queued::Debounced`] — 조작 종류와 무관). 시각은 단조 시계(주입 가능 — 시험은 가짜 시계, 잠자기 없음).
//!
//! ## 종료
//! [`MediaHandle::shutdown`](또는 `Drop`)은 종료 표시를 세우고 깨운 뒤 스레드를 합류한다. 큐에 남은 조작은 실행하지 않고
//! [`super::ControlResult::Cancelled`] 로 끝낸다. 공급자 호출 하나가 진행 중이면 그 호출이 끝날 때까지 기다린다 — 실제 공급자의
//! 비동기 호출 하나의 상한은 [`super::gsmtc::OP_TIMEOUT`](3초)이고 한 번 읽기는 그런 호출 1개 + 동기 호출 몇 개다.

use super::{ControlOutcome, ControlResult, MediaAction, MediaProvider, MediaSnapshot};
use crate::peers::net::{MonoClock, TickClock};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::mpsc::{self, Receiver, RecvTimeoutError, Sender};
use std::sync::{Arc, Mutex, PoisonError};
use std::thread::JoinHandle;
use std::time::{Duration, Instant};

/// 작업 스레드 설정.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ServiceOptions {
    /// 느린 보정 주기(SPEC "예: 5초")
    pub poll: Duration,
    /// 연타 방지(SPEC "300 ms")
    pub debounce_ms: u64,
    /// 이벤트가 몰려도 다시 읽기 사이 최소 간격
    pub min_refresh_gap: Duration,
}

impl Default for ServiceOptions {
    fn default() -> Self {
        ServiceOptions { poll: Duration::from_secs(5), debounce_ms: 300, min_refresh_gap: Duration::from_millis(200) }
    }
}

enum Msg {
    Wake,
    Refresh,
    Control(u64, MediaAction),
    Shutdown,
}

/// 공급자가 "바뀌었다" 를 알리는 손잡이. 복제·다른 스레드로 보내기 가능. 스레드가 끝났으면 아무 일도 하지 않는다
/// (이벤트를 해제한 뒤 늦게 도착한 이벤트도 안전 — 다시 읽기 한 번이 더 생길 뿐).
#[derive(Clone)]
pub struct Waker(Sender<Msg>);

impl Waker {
    pub fn wake(&self) {
        let _ = self.0.send(Msg::Wake);
    }
}

/// [`MediaHandle::control`] 의 즉시 답.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Queued {
    /// 큐에 넣었다 — 결과는 변경 알림 뒤 [`MediaHandle::last_control`] 의 같은 `ticket`
    Queued { ticket: u64 },
    /// 연타 방지로 버렸다(300 ms)
    Debounced,
    /// 작업 스레드가 끝났다
    Stopped,
}

type Notify = Arc<dyn Fn() + Send + Sync>;

#[derive(Default)]
struct Shared {
    snap: Mutex<MediaSnapshot>,
    last: Mutex<Option<ControlOutcome>>,
    version: AtomicU64,
    reads: AtomicU64,
    stopping: AtomicBool,
}

/// 앱이 쥐는 음악 손잡이. 모든 메서드는 `&self` 로 막지 않는다(합류하는 `shutdown`·`Drop` 제외).
pub struct MediaHandle {
    tx: Sender<Msg>,
    shared: Arc<Shared>,
    join: Option<JoinHandle<()>>,
    mono: Arc<dyn MonoClock>,
    debounce_ms: u64,
    last_accept_ms: Mutex<Option<u64>>,
    next_ticket: AtomicU64,
}

impl MediaHandle {
    /// 실제 공급자(GSMTC)로 시작. `notify` 는 작업 스레드에서 불린다(모듈 머리).
    pub fn start_system(notify: impl Fn() + Send + Sync + 'static) -> std::io::Result<MediaHandle> {
        MediaHandle::start_with_provider(super::gsmtc::GsmtcProvider::new, notify, ServiceOptions::default(), Arc::new(TickClock))
    }

    /// 공급자를 고르는 시작(시험 이음매). `factory` 는 **작업 스레드에서** 불린다.
    pub fn start_with_provider<F, P>(
        factory: F,
        notify: impl Fn() + Send + Sync + 'static,
        opts: ServiceOptions,
        mono: Arc<dyn MonoClock>,
    ) -> std::io::Result<MediaHandle>
    where
        F: FnOnce() -> P + Send + 'static,
        P: MediaProvider,
    {
        let (tx, rx) = mpsc::channel();
        let shared = Arc::new(Shared::default());
        let notify: Notify = Arc::new(notify);
        let waker = Waker(tx.clone());
        let sh = shared.clone();
        let join = std::thread::Builder::new()
            .name("pcdeck-media".to_owned())
            .spawn(move || run(factory(), rx, waker, sh, notify, opts))?;
        Ok(MediaHandle {
            tx,
            shared,
            join: Some(join),
            mono,
            debounce_ms: opts.debounce_ms,
            last_accept_ms: Mutex::new(None),
            next_ticket: AtomicU64::new(0),
        })
    }

    /// 지금 스냅숏(복사본). 짧은 잠금 하나 — 작업 스레드는 값을 바꿔 끼울 때만 잠근다.
    pub fn snapshot(&self) -> MediaSnapshot {
        self.shared.snap.lock().unwrap_or_else(PoisonError::into_inner).clone()
    }

    /// 화면용 값이 바뀔 때마다 1씩 오르는 번호(알림을 놓쳤는지 확인용).
    pub fn version(&self) -> u64 {
        self.shared.version.load(Ordering::Acquire)
    }

    /// 공급자에서 값을 읽은 횟수(진단·유휴 측정용).
    pub fn reads(&self) -> u64 {
        self.shared.reads.load(Ordering::Relaxed)
    }

    /// 가장 최근에 끝난 조작.
    pub fn last_control(&self) -> Option<ControlOutcome> {
        *self.shared.last.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// 조작을 큐에 넣는다(막지 않음). 300 ms 연타 방지.
    pub fn control(&self, action: MediaAction) -> Queued {
        if self.shared.stopping.load(Ordering::Acquire) {
            return Queued::Stopped;
        }
        let now = self.mono.now_ms();
        let mut last = self.last_accept_ms.lock().unwrap_or_else(PoisonError::into_inner);
        if last.is_some_and(|l| now.saturating_sub(l) < self.debounce_ms) {
            return Queued::Debounced;
        }
        let ticket = self.next_ticket.fetch_add(1, Ordering::Relaxed) + 1;
        if self.tx.send(Msg::Control(ticket, action)).is_err() {
            return Queued::Stopped;
        }
        *last = Some(now);
        Queued::Queued { ticket }
    }

    /// 지금 바로 다시 읽기(타일을 열 때 등). 막지 않는다.
    pub fn refresh(&self) {
        let _ = self.tx.send(Msg::Refresh);
    }

    /// 작업 스레드가 아직 도는가.
    pub fn is_running(&self) -> bool {
        self.join.as_ref().is_some_and(|j| !j.is_finished())
    }

    /// 끝내고 합류한다(모듈 머리 "종료").
    pub fn shutdown(mut self) {
        self.stop_and_join();
    }

    fn stop_and_join(&mut self) {
        self.shared.stopping.store(true, Ordering::Release);
        let _ = self.tx.send(Msg::Shutdown);
        if let Some(j) = self.join.take() {
            let _ = j.join();
        }
    }
}

impl Drop for MediaHandle {
    fn drop(&mut self) {
        self.stop_and_join();
    }
}

fn run<P: MediaProvider>(
    mut provider: P,
    rx: Receiver<Msg>,
    waker: Waker,
    shared: Arc<Shared>,
    notify: Notify,
    opts: ServiceOptions,
) {
    provider.attach(waker);
    let mut dirty = true;
    let mut last_read: Option<Instant> = None;
    let mut next_poll = Instant::now() + opts.poll;
    loop {
        if shared.stopping.load(Ordering::Acquire) {
            break;
        }
        let now = Instant::now();
        if now >= next_poll {
            dirty = true;
            next_poll = now + opts.poll;
        }
        if dirty && last_read.is_none_or(|t| now >= t + opts.min_refresh_gap) {
            dirty = false;
            last_read = Some(now);
            let s = provider.read();
            shared.reads.fetch_add(1, Ordering::Relaxed);
            publish(&shared, &notify, s);
        }
        let deadline = match (dirty, last_read) {
            (true, Some(t)) => (t + opts.min_refresh_gap).min(next_poll),
            _ => next_poll,
        };
        match rx.recv_timeout(deadline.saturating_duration_since(Instant::now())) {
            Ok(Msg::Wake) => dirty = true,
            Ok(Msg::Refresh) => {
                dirty = true;
                last_read = None;
            }
            Ok(Msg::Control(ticket, action)) => {
                let result =
                    if shared.stopping.load(Ordering::Acquire) { ControlResult::Cancelled } else { provider.control(action) };
                *shared.last.lock().unwrap_or_else(PoisonError::into_inner) = Some(ControlOutcome { ticket, action, result });
                shared.version.fetch_add(1, Ordering::AcqRel);
                notify();
                // 조작 뒤에는 바로 다시 읽는다(재생 상태가 바뀌었을 것)
                dirty = true;
                last_read = None;
            }
            Ok(Msg::Shutdown) | Err(RecvTimeoutError::Disconnected) => break,
            Err(RecvTimeoutError::Timeout) => {}
        }
    }
    // 큐에 남은 조작 = 실행하지 않음
    while let Ok(m) = rx.try_recv() {
        if let Msg::Control(ticket, action) = m {
            *shared.last.lock().unwrap_or_else(PoisonError::into_inner) =
                Some(ControlOutcome { ticket, action, result: ControlResult::Cancelled });
        }
    }
    drop(provider); // 실제 공급자: 이벤트 해제 → WinRT 개체 놓기 → COM 해제(이 스레드)
}

fn publish(shared: &Shared, notify: &Notify, s: MediaSnapshot) {
    let changed = {
        let mut cur = shared.snap.lock().unwrap_or_else(PoisonError::into_inner);
        let changed = cur.differs_for_ui(&s);
        *cur = s;
        changed
    };
    if changed {
        shared.version.fetch_add(1, Ordering::AcqRel);
        notify();
    }
}
