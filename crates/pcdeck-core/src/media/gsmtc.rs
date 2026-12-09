//! 실제 공급자 — Windows 미디어 세션(GSMTC). [`super::service`] 의 작업 스레드 안에서만 만들어지고 쓰인다.
//!
//! ## 공식 문서 대조 `[문서 대조]` (2026-11-19, learn.microsoft.com + windows-rs 0.62.2 로컬 소스)
//! - `GlobalSystemMediaTransportControlsSessionManager` 클래스: "Provides access to playback sessions throughout the system",
//!   메서드 `RequestAsync()`·`GetCurrentSession()`("the session the system believes the user would most likely want to
//!   control")·`GetSessions()`, 이벤트 `CurrentSessionChanged`·`SessionsChanged`, `MarshalingBehavior(Agile)`·
//!   `Threading(Both)`, Windows 10 1809(17763)부터, 앱 기능 `globalMediaControl`(패키지 앱 표기 — pcdeck 은 패키지가 아니다).
//! - `GlobalSystemMediaTransportControlsSession.TryTogglePlayPauseAsync`: `IAsyncOperation<bool>`, "True indicates success;
//!   False otherwise" (`TrySkipNextAsync`·`TrySkipPreviousAsync` 같은 모양).
//! - `…SessionPlaybackStatus` 열거: Closed 0·Opened 1·Changing 2·Stopped 3·Playing 4·Paused 5.
//! - `…SessionTimelineProperties`: `Position` = "The playback position, current as of LastUpdatedTime", `LastUpdatedTime` =
//!   "The UTC time at which the timeline properties were last updated", `StartTime`·`EndTime`.
//! - `IAsyncOperation<TResult>.Completed`: "You're not allowed to set the Completed property more than once" · 이미 끝난 뒤
//!   설정하면 "behaves as if it had completed immediately … possibly even from the same thread". `IAsyncInfo.Cancel`:
//!   "Cancels the asynchronous operation".
//! - C++/WinRT "Handle events by using delegates": 등록하면 토큰을 돌려주고 그 토큰으로 해제한다. 비동기로 올리는 이벤트는
//!   "even after revoking … an in-flight event might reach your object" → 처리기는 채널에 깨우기만 보낸다(받는 쪽이 사라졌으면
//!   보내기가 조용히 실패 — 해제 뒤 늦은 이벤트도 안전).
//! - C++/WinRT "Concurrency and asynchronous operations": 막고 기다리는 `get` 은 "You won't do that (call the blocking get
//!   function) from a UI thread" → 이 공급자는 전용 MTA 작업 스레드에서만 기다린다.
//! - `CoInitializeEx`: 기본 `COINIT_MULTITHREADED`, `S_FALSE` = 이미 초기화됨, 성공(`S_FALSE` 포함)마다 `CoUninitialize` 한 번 —
//!   [`ComMta`] 가 짝을 맞추고, 모든 WinRT 개체를 놓은 **뒤에** 해제한다(필드 순서 + `Drop`).
//! - windows-rs 0.62.2(로컬 소스 `windows-future-0.3.2/src/async.rs`·`waiter.rs`): `IAsyncOperation::join()` 은
//!   `WaitForSingleObject(…, INFINITE)` 로 기다린다 — 다른 앱이 응답하지 않으면 작업 스레드가 영영 멈추고 종료 합류도 멈춘다.
//!   그래서 `join` 대신 `when`(= `SetCompleted` 처리기) + 채널 `recv_timeout`([`OP_TIMEOUT`]) 으로 기다리고, 시간이 넘으면
//!   `Cancel()` 한다. 이벤트 등록은 `TypedEventHandler::new(F: Fn(..) -> Result<()> + Send + 'static)` → `i64` 토큰,
//!   해제는 `Remove…(token)`(windows-docs-rs `GlobalSystemMediaTransportControlsSessionManager` 페이지와 같은 시그니처).
//!
//! ## 실측해야 하는 것(문서로 못 정함 — `tests/media_r7_probe.rs`, `#[ignore]`)
//! (a) 패키지 아닌 이 프로세스에서 `RequestAsync` 가 되는가 (b) `Try…Async` 가 패키지 아닌 호출자에게 true 를 주는가.

use super::text::{self, MediaText};
use super::{ControlResult, MediaAction, MediaProvider, MediaSnapshot, PlaybackStatus, Waker};
use std::sync::mpsc;
use std::time::{Duration, Instant};
use windows::Foundation::TypedEventHandler;
use windows::Media::Control::{
    GlobalSystemMediaTransportControlsSession as Session, GlobalSystemMediaTransportControlsSessionManager as Manager,
    GlobalSystemMediaTransportControlsSessionPlaybackStatus as Status,
};
use windows::Win32::System::Com::{COINIT_MULTITHREADED, CoIncrementMTAUsage, CoInitializeEx, CoUninitialize};

/// 비동기 호출 하나의 대기 상한.
pub const OP_TIMEOUT: Duration = Duration::from_secs(3);
/// 세션 관리자를 못 얻었을 때 다시 시도하는 간격(래치 아님 — 시간이 지나면 다시 시도한다).
pub const MANAGER_RETRY: Duration = Duration::from_secs(30);
/// 시간 초과를 나타내는 HRESULT(`HRESULT_FROM_WIN32(ERROR_TIMEOUT)` = 0x800705B4).
pub const TIMEOUT_HRESULT: i32 = 0x8007_05B4_u32 as i32;
/// 1601-01-01 → 1970-01-01 (100ns 단위).
const EPOCH_DIFF_100NS: i64 = 116_444_736_000_000_000;

/// 이 스레드의 COM 을 MTA 로 초기화하고 버릴 때 짝을 맞춰 해제한다.
pub struct ComMta {
    ok: bool,
    hresult: i32,
}

/// 프로세스 수명 동안 MTA 를 살려 둔다 — 한 번만, 해제(`CoDecrementMTAUsage`)하지 않는다.
///
/// **실측 발견(2026-11-19)**: 작업 스레드를 띄웠다 끝낸 뒤(마지막 MTA 스레드의 `CoUninitialize`) 같은 프로세스에서 다시 띄우면
/// `RequestAsync` 에서 `STATUS_ACCESS_VIOLATION` 으로 프로세스가 죽었다(`media_r7_probe` 두 시험을 한 프로세스에서 차례로 실행).
/// windows-rs 는 정적 메서드의 활성화 팩터리를 프로세스 정적 캐시(`FactoryCache`, `Media/Control/mod.rs`)에 두는데, MTA 가
/// 사라지면 그 포인터가 매달린다. learn.microsoft.com `nf-combaseapi-coincrementmtausage`: "ensures that the system doesn't free
/// resources related to MTA support, even if the MTA thread count goes to 0" · "Don't call … during process shutdown or inside
/// dllmain" → 작업 스레드 시작 때 한 번 부르고 프로세스 끝까지 둔다(앱이 음악을 껐다 켜도 안전).
fn keep_mta_alive() {
    static ONCE: std::sync::Once = std::sync::Once::new();
    ONCE.call_once(|| {
        // SAFETY: 출력 쿠키 하나를 받는 함수. 쿠키는 일부러 버린다(감소 호출 없음 = 프로세스 수명).
        let _ = unsafe { CoIncrementMTAUsage() };
    });
}

impl ComMta {
    pub fn init() -> ComMta {
        // SAFETY: 예약 인자 없음(None), 이 스레드에서 한 번. 결과는 짝 맞추기에 쓴다.
        let hr = unsafe { CoInitializeEx(None, COINIT_MULTITHREADED) };
        keep_mta_alive();
        ComMta { ok: hr.is_ok(), hresult: hr.0 }
    }

    /// 초기화 결과(S_OK = 0, S_FALSE = 1, 실패는 음수).
    pub fn hresult(&self) -> i32 {
        self.hresult
    }
}

impl Drop for ComMta {
    fn drop(&mut self) {
        if self.ok {
            // SAFETY: 같은 스레드의 성공한 CoInitializeEx 한 번과 짝.
            unsafe { CoUninitialize() };
        }
    }
}

/// `IAsyncOperation<T>` 를 시간 상한을 두고 기다린다(모듈 머리 — `join` 은 무한 대기라 쓰지 않는다). 결과는 `Result<T, i32>`
/// (HRESULT). 형식 이름(`windows_future::IAsyncOperation`)을 이 크레이트가 직접 부를 수 없어(그 크레이트에 직접 의존하지
/// 않는다 — 새 의존 없음) 매크로로 둔다.
macro_rules! wait_op {
    ($op:expr) => {{
        match $op {
            Err(e) => Err(e.code().0),
            Ok(op) => {
                let (tx, rx) = mpsc::sync_channel(1);
                match op.when(move |r| {
                    let _ = tx.send(r.map_err(|e| e.code().0));
                }) {
                    Err(e) => Err(e.code().0),
                    Ok(()) => match rx.recv_timeout(OP_TIMEOUT) {
                        Ok(r) => r,
                        Err(_) => {
                            let _ = op.Cancel();
                            Err(TIMEOUT_HRESULT)
                        }
                    },
                }
            }
        }
    }};
}

/// 실제 공급자.
pub struct GsmtcProvider {
    waker: Option<Waker>,
    mgr: Option<Manager>,
    /// (CurrentSessionChanged, SessionsChanged) 토큰
    mgr_tokens: Option<(i64, i64)>,
    last_attempt: Option<Instant>,
    /// 마지막으로 관리자를 얻으려다 받은 HRESULT(0 = 성공 또는 아직 시도 안 함)
    last_error: i32,
    session: Option<Session>,
    /// (MediaPropertiesChanged, PlaybackInfoChanged, TimelinePropertiesChanged) 토큰
    session_tokens: Option<(i64, i64, i64)>,
    /// 반드시 마지막 필드 — 위의 WinRT 개체가 모두 놓인 뒤 COM 을 해제한다.
    com: ComMta,
}

impl Default for GsmtcProvider {
    fn default() -> Self {
        GsmtcProvider::new()
    }
}

impl GsmtcProvider {
    /// **작업 스레드에서** 부른다 — 이 스레드의 COM 을 MTA 로 초기화한다. 세션 관리자는 첫 [`MediaProvider::read`] 때 얻는다.
    pub fn new() -> GsmtcProvider {
        GsmtcProvider {
            waker: None,
            mgr: None,
            mgr_tokens: None,
            last_attempt: None,
            last_error: 0,
            session: None,
            session_tokens: None,
            com: ComMta::init(),
        }
    }

    /// COM 초기화 결과(진단).
    pub fn com_hresult(&self) -> i32 {
        self.com.hresult()
    }

    /// 마지막 `RequestAsync` 실패 HRESULT(0 = 없음).
    pub fn last_error(&self) -> i32 {
        self.last_error
    }

    fn wake_handler<A: windows::core::RuntimeType + 'static, B: windows::core::RuntimeType + 'static>(
        &self,
    ) -> TypedEventHandler<A, B> {
        let w = self.waker.clone();
        TypedEventHandler::new(move |_, _| {
            if let Some(w) = &w {
                w.wake();
            }
            Ok(())
        })
    }

    fn ensure_manager(&mut self) {
        if self.mgr.is_some() || self.last_attempt.is_some_and(|t| t.elapsed() < MANAGER_RETRY) {
            return;
        }
        self.last_attempt = Some(Instant::now());
        match wait_op!(Manager::RequestAsync()) {
            Ok(m) => {
                self.last_error = 0;
                let a = m.CurrentSessionChanged(&self.wake_handler());
                let b = m.SessionsChanged(&self.wake_handler());
                self.mgr_tokens = match (a, b) {
                    (Ok(a), Ok(b)) => Some((a, b)),
                    (a, b) => {
                        // 하나만 됐으면 그것만 해제(느린 보정 주기가 이벤트 없이도 바로잡는다)
                        if let Ok(t) = a {
                            let _ = m.RemoveCurrentSessionChanged(t);
                        }
                        if let Ok(t) = b {
                            let _ = m.RemoveSessionsChanged(t);
                        }
                        None
                    }
                };
                self.mgr = Some(m);
            }
            Err(code) => self.last_error = code,
        }
    }

    fn unsubscribe_session(&mut self) {
        if let (Some(s), Some((a, b, c))) = (&self.session, self.session_tokens.take()) {
            let _ = s.RemoveMediaPropertiesChanged(a);
            let _ = s.RemovePlaybackInfoChanged(b);
            let _ = s.RemoveTimelinePropertiesChanged(c);
        }
    }

    /// 지금 세션이 바뀌었으면 옛 세션의 이벤트를 풀고 새 세션에 건다.
    fn track(&mut self, current: Option<Session>) {
        if current == self.session && (current.is_none() || self.session_tokens.is_some()) {
            return;
        }
        self.unsubscribe_session();
        self.session = current;
        if let Some(s) = self.session.clone() {
            let a = s.MediaPropertiesChanged(&self.wake_handler());
            let b = s.PlaybackInfoChanged(&self.wake_handler());
            let c = s.TimelinePropertiesChanged(&self.wake_handler());
            self.session_tokens = match (a, b, c) {
                (Ok(a), Ok(b), Ok(c)) => Some((a, b, c)),
                (a, b, c) => {
                    if let Ok(t) = a {
                        let _ = s.RemoveMediaPropertiesChanged(t);
                    }
                    if let Ok(t) = b {
                        let _ = s.RemovePlaybackInfoChanged(t);
                    }
                    if let Ok(t) = c {
                        let _ = s.RemoveTimelinePropertiesChanged(t);
                    }
                    None
                }
            };
        }
    }

    fn current(&self) -> Option<Session> {
        self.mgr.as_ref().and_then(|m| m.GetCurrentSession().ok())
    }
}

fn status_of(s: Status) -> PlaybackStatus {
    if s == Status::Playing {
        PlaybackStatus::Playing
    } else if s == Status::Paused {
        PlaybackStatus::Paused
    } else if s == Status::Stopped || s == Status::Closed {
        PlaybackStatus::Stopped
    } else {
        PlaybackStatus::Unknown
    }
}

fn ms_of_100ns(v: i64) -> Option<u64> {
    u64::try_from(v / 10_000).ok()
}

fn read_session(s: &Session, out: &mut MediaSnapshot) {
    out.present = true;
    out.source_label = s
        .SourceAppUserModelId()
        .map(|h| text::source_label(&h.to_string_lossy()))
        .unwrap_or_else(|_| text::UNKNOWN_SOURCE.to_owned());
    if let Ok(info) = s.GetPlaybackInfo() {
        out.status = info.PlaybackStatus().map(status_of).unwrap_or_default();
        if let Ok(c) = info.Controls() {
            out.can_prev = c.IsPreviousEnabled().unwrap_or(false);
            out.can_toggle = c.IsPlayPauseToggleEnabled().unwrap_or(false);
            out.can_next = c.IsNextEnabled().unwrap_or(false);
        }
    }
    if let Ok(p) = wait_op!(s.TryGetMediaPropertiesAsync()) {
        out.title = p.Title().map(|h| text::normalize(&h.to_string_lossy())).unwrap_or_else(|_| MediaText::default());
        out.artist = p.Artist().map(|h| text::normalize(&h.to_string_lossy())).unwrap_or_else(|_| MediaText::default());
    }
    if let Ok(t) = s.GetTimelineProperties() {
        let start = t.StartTime().map(|v| v.Duration).unwrap_or(0);
        let end = t.EndTime().map(|v| v.Duration).unwrap_or(0);
        if end > start {
            out.duration_ms = ms_of_100ns(end - start).filter(|d| *d > 0);
            out.position_ms = t.Position().ok().and_then(|p| ms_of_100ns((p.Duration - start).max(0)));
            out.timeline_updated_unix_ms =
                t.LastUpdatedTime().ok().map(|d| (d.UniversalTime - EPOCH_DIFF_100NS) / 10_000).filter(|v| *v > 0);
        }
    }
}

impl MediaProvider for GsmtcProvider {
    fn attach(&mut self, waker: Waker) {
        self.waker = Some(waker);
    }

    fn read(&mut self) -> MediaSnapshot {
        self.ensure_manager();
        let Some(mgr) = self.mgr.clone() else { return MediaSnapshot::none(false) };
        let current = mgr.GetCurrentSession().ok();
        self.track(current.clone());
        let mut out = MediaSnapshot::none(true);
        out.session_count = mgr.GetSessions().and_then(|v| v.Size()).unwrap_or(0);
        if let Some(s) = current {
            read_session(&s, &mut out);
        }
        out
    }

    fn control(&mut self, action: MediaAction) -> ControlResult {
        self.ensure_manager();
        let Some(s) = self.current() else { return ControlResult::NoSession };
        let enabled = s
            .GetPlaybackInfo()
            .and_then(|i| i.Controls())
            .and_then(|c| match action {
                MediaAction::Prev => c.IsPreviousEnabled(),
                MediaAction::Toggle => c.IsPlayPauseToggleEnabled(),
                MediaAction::Next => c.IsNextEnabled(),
            })
            .unwrap_or(false);
        if !enabled {
            return ControlResult::NotAvailable;
        }
        let r = match action {
            MediaAction::Prev => wait_op!(s.TrySkipPreviousAsync()),
            MediaAction::Toggle => wait_op!(s.TryTogglePlayPauseAsync()),
            MediaAction::Next => wait_op!(s.TrySkipNextAsync()),
        };
        match r {
            Ok(true) => ControlResult::Done,
            Ok(false) => ControlResult::Refused,
            Err(code) => ControlResult::Failed(code),
        }
    }
}

impl Drop for GsmtcProvider {
    fn drop(&mut self) {
        self.unsubscribe_session();
        self.session = None;
        if let (Some(m), Some((a, b))) = (&self.mgr, self.mgr_tokens.take()) {
            let _ = m.RemoveCurrentSessionChanged(a);
            let _ = m.RemoveSessionsChanged(b);
        }
        self.mgr = None;
        // 필드 drop: waker → … → com(CoUninitialize) 순서
    }
}
