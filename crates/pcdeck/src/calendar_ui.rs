//! 구글 캘린더 화면 쪽 (R7 S4 앱 연결, SPEC-R7 §4 · `docs/r7/S4-CORE-RESULT.md` "앱 연결 요구") — 코어 `calendar::service::CalendarHandle`
//! 하나를 쥐고, 바뀌면 덱 "오늘 일정"·막대 "다음 일정" 칩을 다시 계산한다. 화면(대시보드 설정 탭 "일정" 칸)은 `dashboard::calendar_job`.
//!
//! ## 손잡이 (요구 1·3)
//! - 시작 한 번([`start`] — 안전 모드가 아닐 때, 막대 뒤), 끝 한 번([`shutdown`] — 메시지 루프 뒤, 진행 중 요청이 있으면 최대 3초).
//! - 손잡이는 프로세스에 하나([`HANDLE`] 잠금). 주소 저장·지우기(DPAPI·파일 쓰기)는 대시보드 **작업 스레드**에서 이 잠금을 잡고 부른다
//!   — 화면 스레드는 스냅숏·상태 읽기(잠금 안 짧은 복사)만.
//! - 변경 알림 `notify` 는 **코어 작업 스레드**에서 불린다 → 주 창에 `WM_APP_CALENDAR` 하나만 게시(같은 알림은 하나로 합침).
//! - 절전 해제(`WM_POWERBROADCAST` 재개) → `resumed()`, 시계·날짜 변경(`WM_TIMECHANGE`) → `nudge()`(요구 8).
//! - 꺼져 있으면 코어가 요청 0 을 보장한다 — 이 파일에는 요청을 일으키는 길이 [지금 새로 고침](코어가 켬·주소 확인)뿐이다.
//!
//! ## 켬·끔 (요구 2)
//! 설정 `calendar_google_enabled` 는 대시보드 `config.set`(이 PC 의 화면)으로만 바뀐다 — 기기 간 처리기·원격 모드 전환에는 설정 쓰기
//! 길이 없다(`peer_lan_listen` 하나뿐 — 확인). 설정 다시 읽기(`app::settings_apply`)가 [`apply_setting`] 을 부르면 `set_enabled` →
//! `ack_enabled`(소비 모듈 `calendar_reader`). 지우기 실패 상태(`clear_failed`)면 켬 설정도 끈다(요구 9 — 다음 시작 때 남은 주소로
//! 요청하지 않게).
//!
//! ## 기록 (요구 5)
//! events.log 에는 상태 이름·개수·`problem_code` 만 — 주소·제목·시간대 이름·`CalendarError` 원문을 쓰지 않는다.
//!
//! ## 시험 이음매 (cargo 기능 `test-calendar` 에서만 — release 결과물에 없다)
//! 기능 빌드 + 시험 모드면 코어 `start_injected` 로 **가짜 가져오기**(시험 명령 `calendar inject <파일>` 이 준 바이트를 돌려줌 —
//! 네트워크 0)와 **앱 시험 시계를 따르는 시계**(`agenda_ui::now_local` 을 UTC 로 보고 시간대 `Etc/UTC`)를 넣는다. 첫 요청 1초, 최소 간격 1초.
//! `--test-real-providers`(시험 모드 전용 인자)면 기능 빌드여도 운영 `start_system`.

use crate::app::{self, log, with};
use pcdeck_core::agenda::CalendarEvent;
use pcdeck_core::calendar::{self, service::CalendarHandle, service::State};
use pcdeck_core::home::DataHome;
use pcdeck_core::modes::schedule::LocalDateTime;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Mutex, MutexGuard, PoisonError};
use windows::Win32::Foundation::{LPARAM, WPARAM};
use windows::Win32::UI::WindowsAndMessaging::PostMessageW;

/// 프로세스의 캘린더 손잡이(없으면 안전 모드·시작 실패).
static HANDLE: Mutex<Option<CalendarHandle>> = Mutex::new(None);
static PENDING: AtomicBool = AtomicBool::new(false);

fn slot() -> MutexGuard<'static, Option<CalendarHandle>> {
    HANDLE.lock().unwrap_or_else(PoisonError::into_inner)
}

/// 손잡이가 있으면 `f` 를 부른다(잠금 안 — `f` 는 짧게).
pub fn with_handle<R>(f: impl FnOnce(&CalendarHandle) -> R) -> Option<R> {
    slot().as_ref().map(f)
}

/// 코어 작업 스레드 → 주 창 (합침).
fn notify() {
    if !PENDING.swap(true, Ordering::SeqCst) {
        let main = app::main_hwnd();
        if main.is_invalid() {
            PENDING.store(false, Ordering::SeqCst);
            return;
        }
        unsafe {
            let _ = PostMessageW(Some(main), app::WM_APP_CALENDAR, WPARAM(0), LPARAM(0));
        }
    }
}

/// 다른 스레드(대시보드 작업)에서: 화면 스레드가 상태를 다시 읽게 한다(지우기 실패 뒤 — `on_message` 가 켬 설정을 끈다).
pub fn post_changed() {
    notify();
}

/// 시작 (막대를 만든 뒤, 안전 모드 아님). `enabled` = 설정 값, `injected` = 시험 기능 빌드의 가짜 가져오기를 쓸까.
pub fn start(home: &DataHome, enabled: bool, injected: bool) {
    let r = if injected { start_seam(home, enabled) } else { CalendarHandle::start_system(home, enabled, notify).map(|h| (h, "system")) };
    match r {
        Ok((h, kind)) => {
            let st = h.status();
            *slot() = Some(h);
            log(&format!("calendar-started provider={kind} enabled={enabled} state={} has_address={}", st.state.as_str(), st.has_address));
        }
        // 오류 원문(경로가 들 수 있음)은 쓰지 않는다 — 종류만
        Err(e) => log(&format!("calendar-start-failed kind={} - continuing without the calendar in today's schedule", error_kind(&e))),
    }
}

fn error_kind(e: &calendar::service::CalendarError) -> &'static str {
    match e {
        calendar::service::CalendarError::Rejected(_) => "rejected",
        calendar::service::CalendarError::Store(_) => "store",
        calendar::service::CalendarError::Thread(_) => "thread",
    }
}

#[cfg(not(feature = "test-calendar"))]
fn start_seam(home: &DataHome, enabled: bool) -> Result<(CalendarHandle, &'static str), calendar::service::CalendarError> {
    // 기능 없는 빌드에는 가짜 가져오기가 없다 — 운영 생성자(꺼짐 기본값이면 요청 0)
    CalendarHandle::start_system(home, enabled, notify).map(|h| (h, "system"))
}

#[cfg(feature = "test-calendar")]
fn start_seam(home: &DataHome, enabled: bool) -> Result<(CalendarHandle, &'static str), calendar::service::CalendarError> {
    test_seam::start(home, enabled, notify).map(|h| (h, "injected"))
}

/// `WM_APP_CALENDAR` — 오늘 일정·상태가 바뀌었다.
pub fn on_message() {
    PENDING.store(false, Ordering::SeqCst);
    let st = with_handle(|h| (h.status(), h.requests(), h.version()));
    if let Some((st, requests, version)) = st {
        log(&format!(
            "calendar-changed state={} enabled={} has_address={} today={} requests={requests} version={version} problem={}",
            st.state.as_str(),
            st.enabled,
            st.has_address,
            st.today_count,
            st.problem.map_or("none", |p| p.code())
        ));
        if st.state == State::ClearFailed {
            disable_after_clear_failure();
        }
    }
    app::refresh();
}

/// 덱·막대에 넣을 오늘의 캘린더 일정 — 스냅숏의 날짜가 `now` 의 날짜일 때만(요구 8). 그리기는 언제나 `agenda::view` 를 거친다(요구 6).
pub fn events_for(now: LocalDateTime) -> Vec<CalendarEvent> {
    with_handle(|h| {
        let snap = h.snapshot();
        if snap.day == Some(now.date()) { snap.agenda_events() } else { Vec::new() }
    })
    .unwrap_or_default()
}

/// 절전에서 깨어남.
pub fn on_resume() {
    with_handle(CalendarHandle::resumed);
    log("calendar-resumed");
}

/// 시계·날짜·시간대가 바뀜.
pub fn on_time_change() {
    with_handle(CalendarHandle::nudge);
    log("calendar-nudge reason=time_change");
    app::refresh();
}

/// 설정 다시 읽기 뒤(`app::settings_apply`, UI 스레드): 켬·끔을 작업 스레드에 반영하고 ack(IF-08 #3, 소비 모듈 `calendar_reader`).
/// 저장된 값이 "적용 대기" 일 때만 ack 한다. 손잡이가 없으면(안전 모드·시작 실패) ack 하지 않는다 — 실제로 적용되지 않았다.
pub fn apply_setting(db: &mut pcdeck_core::db::Database) {
    use pcdeck_core::settings::{ApplyState, store};
    let Ok(entry) = store::entry(db.conn(), calendar::ENABLED_KEY) else { return };
    let on = entry.value == "1";
    let Some(()) = with_handle(|h| h.set_enabled(on)) else { return };
    if entry.state == Some(ApplyState::Pending) {
        match calendar::ack_enabled(db.conn_mut(), on, pcdeck_core::now_ms()) {
            Ok(o) => log(&format!("setting-ack key={} effective={} outcome={o:?}", calendar::ENABLED_KEY, u8::from(on))),
            Err(_) => log(&format!("setting-ack-failed key={}", calendar::ENABLED_KEY)),
        }
    }
}

/// 지우기 실패(S4-15)면 켬 설정도 끈다 — 다음 시작 때 남은 주소 파일로 요청하지 않게(요구 9). 설정 경로 그대로(저장 → 다시 읽기 → ack).
fn disable_after_clear_failure() {
    let r = with(|a| {
        pcdeck_core::settings::store::entry(a.db.conn(), calendar::ENABLED_KEY)
            .is_ok_and(|e| e.value == "1")
            .then(|| pcdeck_core::settings::store::set(a.db.conn(), calendar::ENABLED_KEY, "0", pcdeck_core::now_ms()).is_ok())
    })
    .flatten();
    if let Some(ok) = r {
        log(&format!("calendar-clear-failed → setting off saved={ok}"));
        app::notify_settings_changed();
    }
}

/// 시험 `dump` 한 줄 — 상태 이름·개수만(주소·제목 없음).
pub fn describe() -> String {
    match with_handle(|h| (h.status(), h.requests(), h.is_running())) {
        Some((s, req, running)) => format!(
            "dump calendar running={running} enabled={} has_address={} state={} today={} requests={req} minutes_since_success={:?} next_retry_min={:?} problem={}",
            s.enabled,
            s.has_address,
            s.state.as_str(),
            s.today_count,
            s.minutes_since_success,
            s.next_retry_min,
            s.problem.map_or("none", |p| p.code())
        ),
        None => "dump calendar none".to_owned(),
    }
}

/// 끝낼 때 (메시지 루프 뒤).
pub fn shutdown() {
    let h = slot().take();
    if let Some(h) = h {
        let t0 = std::time::Instant::now();
        h.shutdown();
        log(&format!("calendar-stopped join_ms={}", t0.elapsed().as_millis()));
    }
}

/// 시험 기능 빌드의 가짜 가져오기·시계 (release 결과물에 없다 — 이 모듈 전체가 기능 문지기 뒤).
#[cfg(feature = "test-calendar")]
pub mod test_seam {
    use pcdeck_core::calendar::fetch::{FetchError, Fetcher};
    use pcdeck_core::calendar::service::{CalendarClock, CalendarError, CalendarHandle, ServiceOptions};
    use pcdeck_core::calendar::url::Address;
    use pcdeck_core::home::DataHome;
    use pcdeck_core::modes::schedule::LocalDateTime;
    use std::sync::{Arc, Mutex, PoisonError};

    /// 가짜 가져오기가 돌려줄 본문(시험 명령 `calendar inject <파일>`). 없으면 연결 실패처럼.
    static BODY: Mutex<Option<Vec<u8>>> = Mutex::new(None);

    pub fn set_body(b: Option<Vec<u8>>) {
        *BODY.lock().unwrap_or_else(PoisonError::into_inner) = b;
    }

    struct FakeFetcher;

    impl Fetcher for FakeFetcher {
        fn fetch(&mut self, _address: &Address) -> Result<Vec<u8>, FetchError> {
            BODY.lock().unwrap_or_else(PoisonError::into_inner).clone().ok_or(FetchError::Network(0))
        }
    }

    /// 앱 시험 시계(`agenda_ui::now_local`)를 따르는 시계 — 현지 벽시계를 UTC 로 보고 시간대 `Etc/UTC` 로 넣는다(같은 날·같은 분).
    struct AppClock;

    impl CalendarClock for AppClock {
        fn utc_ms(&self) -> i64 {
            crate::agenda_ui::now_local().local_seconds() * 1000
        }
        fn mono_ms(&self) -> u64 {
            unsafe { windows::Win32::System::SystemInformation::GetTickCount64() }
        }
        fn local_now(&self) -> LocalDateTime {
            crate::agenda_ui::now_local()
        }
    }

    pub fn start(home: &DataHome, enabled: bool, notify: fn()) -> Result<CalendarHandle, CalendarError> {
        let opts = ServiceOptions { first_delay_ms: 1_000, min_gap_ms: 1_000, ..ServiceOptions::default() };
        // 모듈 전체가 기능 문지기 뒤지만, 검사기(`tools/check_forbidden_calls.py`)는 이름 바로 윗줄의 문지기를 본다 — 문장에도 건다
        #[cfg(feature = "test-calendar")]
        let started = CalendarHandle::start_injected(home, enabled, Box::new(FakeFetcher), Arc::new(AppClock), "Etc/UTC", opts, notify);
        started
    }
}

/// 시험: 손잡이 자리를 쓰는 단위 시험끼리 차례로(자리가 프로세스에 하나).
#[cfg(test)]
pub fn test_lock() -> MutexGuard<'static, ()> {
    static LOCK: Mutex<()> = Mutex::new(());
    LOCK.lock().unwrap_or_else(PoisonError::into_inner)
}

/// 시험: 손잡이 자리에 넣고 앞의 것을 돌려받는다.
#[cfg(test)]
pub fn put_handle_for_test(h: Option<CalendarHandle>) -> Option<CalendarHandle> {
    std::mem::replace(&mut *slot(), h)
}
