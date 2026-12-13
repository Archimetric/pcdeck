//! 캘린더 작업 스레드와 앱이 쥐는 손잡이 [`CalendarHandle`] (SPEC-R7 S4 §4.5 주기·탈출구, §4.4 메모리 전용).
//!
//! ## 주기 (단조 시계 — 절전 시간 포함)
//! - 켜져 있고 주소가 있으면 **시작 30초 뒤** 1회, 성공하면 15분마다.
//! - 실패하면 다음 시도까지 15분 → 30분 → 60분(상한, 이어진 실패 수 1·2·3+).
//! - **탈출구**(개발 규칙 문서의 "차단 래치 탈출구" 항목 — 늘어나는 간격이 출구 없는 래치가 되지 않게): ① [지금 새로 고침]
//!   ([`CalendarHandle::refresh`]) ② 주소 다시 저장 ③ 켬 ④ 앱 다시 시작 — 모두 실패 수를 0 으로 되돌리고 곧바로(①②③) 또는 30초 뒤(④)
//!   다시 시도한다. 연타로 구글을 두드리지 않게 요청 사이 최소 10초(보강 — 보고 대상).
//! - 자정(이 PC 현지)이 지나면 받지 않고 메모리 모델로 "오늘" 을 다시 계산한다.
//!
//! ## 끔·지움 (요청 0)
//! [`CalendarHandle::set_enabled`]`(false)`·[`CalendarHandle::clear_address`] 는 **호출한 스레드에서** 문(`Gate`) 잠금 아래 세대 번호를
//! 올리고 메모리의 일정을 비운다. 작업 스레드는 요청을 시작할지 같은 잠금 아래에서 정하므로 그 호출이 돌아온 뒤에는 새 요청이 없다.
//! 이미 진행 중이던 요청(최대 15초)은 다른 스레드에서 끊지 않고(WinHTTP 문서 — `fetch.rs` 머리) 끝난 뒤 세대 번호가 달라 **버린다**.
//!
//! ## 메모리 전용
//! 받은 본문은 해석 직후 0 으로 덮는다. 일정 제목은 [`CalendarSnapshot`] 의 줄에만 있고 DB·로그·`event_log` 에 쓰지 않는다.
//! 상태([`CalendarStatus`])에는 주소도 제목도 없다(IF-09 `calendar.status` 가 그대로 싣는다).
//!
//! ## 변경 알림
//! `notify` 는 **작업 스레드에서** 불린다(`media` 와 같음) — 앱은 그 안에서 그리지 말고 창에 메시지만 올린다.
//!
//! ## 보안 검토 반영 (SECURITY-REVIEW-S4)
//! - **S4-11 중단 표시**: **해석·오늘 계산 구간**(받기 = 네트워크 대기는 제외 — CTO 결정 [위임])에 들어가기 전에 앱 홈 `run\calendar-reading.flag` 에 `1` 을 쓰고 끝나면 0 바이트로
//!   덮는다(내용에 주소·일정 없음, 파일을 지우지 않는다 — 정리 경로 검사 규칙). 시작 때 표시가 남아 있으면(지난번에 그 구간에서 앱이
//!   죽었다 — release 는 패닉 = 종료) **자동 읽기를 쉬고** 상태 "지난번 일정 읽기가 끝나지 않았습니다 — [지금 새로 고침]을 누르면 다시
//!   시도합니다". [지금 새로 고침]·주소 다시 저장이 표시를 지우고 진행한다(차단 래치의 탈출구).
//! - **S4-09**: 꺼진 채 시작하면 주소를 풀지 않고(파일이 비었는지만 본다) 시간대 변환기(ICU)도 열지 않는다 — 처음 필요할 때 연다.
//! - **S4-14**: 앱이 절전 해제 뒤 [`CalendarHandle::resumed`] 를 부르고 2분 안에 연결 실패(네트워크·시간 초과)가 나면, 15분을 기다리지
//!   않고 1분 뒤 한 번 더 시도한다(깨자마자 네트워크가 아직 없는 경우). 시간대 변경은 따라가지 않는다(ICU 기본 시간대는 처음 판정값을
//!   들고 있다 — 앱 재시작).
//! - **S4-15**: 지우기에서 파일 쓰기가 실패하면 상태 "주소를 지우지 못했습니다 — [지우기]를 다시 누르세요" 로 두고 이번 실행에서는 요청하지
//!   않는다(다음 시작 때는 파일의 주소로 다시 요청하므로 앱은 켬 설정도 끄는 것이 맞다 — 앱 연결 요구).
//!
//! ## 시험 이음매
//! 가짜 가져오기·가짜 시계·현지 시간대를 넣는 [`CalendarHandle::start_injected`] 는 cargo 기능 `test-calendar` 로만 열린다
//! (release 결과물에 없음 — `tools/check_forbidden_calls.py`). 운영 생성자 [`CalendarHandle::start_system`] 은 실제 가져오기
//! (`fetch::SystemFetcher`)·시스템 시계·이 PC 시간대로 고정이다.

use super::fetch::{FetchError, Fetcher};
use super::ics::{self, CalendarItem, NoZones, Parsed};
use super::secret::{AddressFile, Loaded, StoreError};
use super::tz::{self, Zones};
use super::url::{self, Reject};
use crate::home::DataHome;
use crate::modes::schedule::{LocalDate, LocalDateTime};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::mpsc::{self, Receiver, RecvTimeoutError, Sender, TryRecvError};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::thread::JoinHandle;
use std::time::Duration;

const MIN: u64 = 60_000;

/// 작업 스레드 설정(SPEC §4.5 값이 기본).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ServiceOptions {
    /// 시작 뒤 첫 요청까지(30초)
    pub first_delay_ms: u64,
    /// 성공 뒤 다음 요청까지(15분)
    pub interval_ms: u64,
    /// 이어진 실패 1·2·3+ 번째의 다음 시도까지(15·30·60분)
    pub backoff_ms: [u64; 3],
    /// 요청 사이 최소 간격(탈출구 연타 방지, 10초)
    pub min_gap_ms: u64,
    /// 한 번에 기다리는 최대 시간(1시간 — 시계가 바뀌어도 다시 본다)
    pub max_wait_ms: u64,
    /// 깬 직후 연결 실패의 짧은 재시도(1분, S4-14)
    pub wake_retry_ms: u64,
}

impl Default for ServiceOptions {
    fn default() -> Self {
        ServiceOptions {
            first_delay_ms: 30_000,
            interval_ms: 15 * MIN,
            backoff_ms: [15 * MIN, 30 * MIN, 60 * MIN],
            min_gap_ms: 10_000,
            max_wait_ms: 60 * MIN,
            wake_retry_ms: MIN,
        }
    }
}

/// 시계(운영 = [`SystemClock`]).
pub trait CalendarClock: Send + Sync {
    /// 지금 UTC 밀리초
    fn utc_ms(&self) -> i64;
    /// 단조 밀리초(뒤로 가지 않음)
    fn mono_ms(&self) -> u64;
    /// ICU 를 쓸 수 없을 때의 현지 시각
    fn local_now(&self) -> LocalDateTime;
}

/// 운영 시계: `SystemTime`(UTC)·`GetTickCount64`(단조, 절전 포함)·`GetLocalTime`.
#[derive(Clone, Copy, Debug, Default)]
pub struct SystemClock;

impl CalendarClock for SystemClock {
    fn utc_ms(&self) -> i64 {
        crate::now_ms()
    }
    fn mono_ms(&self) -> u64 {
        // SAFETY: 인자 없는 조회 함수.
        unsafe { windows::Win32::System::SystemInformation::GetTickCount64() }
    }
    fn local_now(&self) -> LocalDateTime {
        crate::modes::schedule::system_local_now()
    }
}

/// 상태 줄 문구(03 `[R7 S4]`) — 키는 문구 표 `resp_calendar.rs`(한국어 열이 03 원문). 숫자 자리는 함수가 그 언어로 채운다.
pub mod text {
    use crate::i18n::{Lang, format};

    pub const OFF: &str = "calendar.status.off";
    pub const NO_ADDRESS: &str = "calendar.status.no_address";
    pub const UNREADABLE: &str = "calendar.status.unreadable";
    pub const CHECKING: &str = "calendar.status.checking";
    pub const NOT_CALENDAR: &str = "calendar.status.not_calendar";
    pub const TRUNCATED: &str = "calendar.status.truncated";
    pub const SAVED: &str = "calendar.status.saved";
    pub const INTERRUPTED: &str = "calendar.status.interrupted";
    pub const CLEAR_FAILED: &str = "calendar.status.clear_failed";

    /// "연결됨 · 마지막 확인 N분 전 · 오늘 일정 N개"
    pub fn connected(lang: Lang, minutes_ago: u32, today: usize) -> String {
        format("calendar.status.connected", lang, &[("minutes_ago", &minutes_ago.to_string()), ("today", &today.to_string())])
    }
    /// "확인하지 못했습니다 — <사유> · 다음 시도 N분 뒤"
    pub fn failed(lang: Lang, reason: &str, next_min: u32) -> String {
        format("calendar.status.failed", lang, &[("reason", reason), ("next_min", &next_min.to_string())])
    }
    /// "해석하지 못한 반복 일정 N개"
    pub fn unsupported(lang: Lang, n: u32) -> String {
        format("calendar.status.unsupported", lang, &[("n", &n.to_string())])
    }
    /// "해석하지 못한 일정 N개"
    pub fn unparsed(lang: Lang, n: u32) -> String {
        format("calendar.status.unparsed", lang, &[("n", &n.to_string())])
    }
}

/// 상태 줄의 상태.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum State {
    Off,
    NoAddress,
    Unreadable,
    Checking,
    Connected,
    Failed,
    /// 지난번 읽기 구간에서 앱이 끝났다(S4-11) — 자동 읽기 쉼
    Interrupted,
    /// 주소 지우기가 파일에 반영되지 못했다(S4-15)
    ClearFailed,
}

impl State {
    pub fn as_str(self) -> &'static str {
        match self {
            State::Off => "off",
            State::NoAddress => "no_address",
            State::Unreadable => "unreadable",
            State::Checking => "checking",
            State::Connected => "connected",
            State::Failed => "failed",
            State::Interrupted => "interrupted",
            State::ClearFailed => "clear_failed",
        }
    }
}

/// 마지막 시도의 문제.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Problem {
    Fetch(FetchError),
    /// 받았지만 iCal 이 아니다
    NotCalendar,
    /// 주소 파일 입출력 실패
    Store,
}

impl Problem {
    /// 사유 문구 키.
    pub fn reason_key(self) -> &'static str {
        match self {
            Problem::Fetch(e) => e.reason_key(),
            Problem::NotCalendar => text::NOT_CALENDAR,
            Problem::Store => text::UNREADABLE,
        }
    }

    /// 사유 문구(한국어).
    pub fn reason_ko(self) -> &'static str {
        crate::i18n::ko(self.reason_key())
    }

    pub fn code(self) -> &'static str {
        match self {
            Problem::Fetch(e) => e.code(),
            Problem::NotCalendar => "not_calendar",
            Problem::Store => "store",
        }
    }
}

/// 상태 줄 값 — **주소·제목 없음**(IF-09 응답에 그대로 싣는다).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CalendarStatus {
    pub enabled: bool,
    pub has_address: bool,
    pub state: State,
    pub minutes_since_success: Option<u32>,
    /// 오늘 일정 수(50개 상한 밖 포함)
    pub today_count: usize,
    pub unsupported_recurrence: u32,
    pub unparsed: u32,
    pub truncated: bool,
    pub next_retry_min: Option<u32>,
    pub problem: Option<Problem>,
}

impl CalendarStatus {
    /// 상태 줄 한 줄(03 `[R7 S4]` 문구, 한국어).
    pub fn line_ko(&self) -> String {
        self.line(crate::i18n::Lang::Ko)
    }

    /// 상태 줄 한 줄 — 그 언어로.
    pub fn line(&self, lang: crate::i18n::Lang) -> String {
        let t = |key: &str| crate::i18n::text_or_key(key, lang);
        match self.state {
            State::Off => t(text::OFF),
            State::NoAddress => t(text::NO_ADDRESS),
            State::Unreadable => t(text::UNREADABLE),
            State::Checking => t(text::CHECKING),
            State::Interrupted => t(text::INTERRUPTED),
            State::ClearFailed => t(text::CLEAR_FAILED),
            State::Failed => {
                let reason = self.problem.map_or(super::fetch::reason_key::CONNECT, Problem::reason_key);
                text::failed(lang, &t(reason), self.next_retry_min.unwrap_or(0))
            }
            State::Connected => {
                let mut s = text::connected(lang, self.minutes_since_success.unwrap_or(0), self.today_count);
                if self.truncated {
                    s.push_str(" · ");
                    s.push_str(&t(text::TRUNCATED));
                }
                if self.unsupported_recurrence > 0 {
                    s.push_str(" · ");
                    s.push_str(&text::unsupported(lang, self.unsupported_recurrence));
                }
                if self.unparsed > 0 {
                    s.push_str(" · ");
                    s.push_str(&text::unparsed(lang, self.unparsed));
                }
                s
            }
        }
    }
}

/// 오늘 일정 + 상태. `Debug` 에 제목이 없다(`CalendarItem` 의 `Debug`).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CalendarSnapshot {
    /// 계산한 날짜(이 PC 현지). 아직 없으면 `None`
    pub day: Option<LocalDate>,
    pub items: Vec<CalendarItem>,
    pub status: CalendarStatus,
}

impl CalendarSnapshot {
    /// `agenda::today` 의 `calendar` 인자.
    pub fn agenda_events(&self) -> Vec<crate::agenda::CalendarEvent> {
        match self.day {
            Some(d) => ics::to_agenda(&self.items, d),
            None => Vec::new(),
        }
    }
}

/// 손잡이 오류.
#[derive(Debug)]
pub enum CalendarError {
    /// 주소 검사에서 떨어짐 — 사용자 문구 [`url::reject_ko`]
    Rejected(Reject),
    Store(StoreError),
    Thread(std::io::Error),
}

impl std::fmt::Display for CalendarError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            CalendarError::Rejected(_) => f.write_str(url::reject_ko()),
            CalendarError::Store(e) => write!(f, "{e}"),
            CalendarError::Thread(e) => write!(f, "calendar worker thread failed to start ({})", e.kind()),
        }
    }
}

impl std::error::Error for CalendarError {}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum AddrState {
    None,
    Present,
    Unreadable,
    /// 지우기를 눌렀지만 파일에 쓰지 못했다 — 요청하지 않는다
    ClearFailed,
}

/// 요청 결정의 문 — 손잡이와 작업 스레드가 같은 잠금 아래에서 본다(잠금 순서: gate → view).
struct Gate {
    enabled: bool,
    address: AddrState,
    generation: u64,
    /// 시작 때 중단 표시가 남아 있었다 — 자동 읽기 쉼(S4-11)
    interrupted: bool,
}

/// 중단 표시 파일(S4-11) — `run\calendar-reading.flag`, 내용 `1` = 읽는 중, 0 바이트 = 아님. 주소·일정은 담지 않는다. 쓰기 실패는
/// 무시한다(표시 없이도 읽기는 된다 — 보호만 약해진다).
#[derive(Clone, Debug)]
pub(super) struct Marker {
    path: std::path::PathBuf,
}

/// 중단 표시 파일 이름(앱 홈 `run\` 아래).
pub const MARKER_FILE: &str = "calendar-reading.flag";

impl Marker {
    fn new(home: &DataHome) -> Result<Marker, CalendarError> {
        let path = home.root().join(crate::claude::token::RUN_DIR).join(MARKER_FILE);
        home.guard_path(&path).map_err(|e| CalendarError::Store(StoreError::Home(e)))?;
        Ok(Marker { path })
    }

    fn is_set(&self) -> bool {
        std::fs::metadata(&self.path).is_ok_and(|m| m.len() > 0)
    }

    fn set(&self) {
        if let Some(dir) = self.path.parent() {
            let _ = std::fs::create_dir_all(dir);
        }
        let _ = std::fs::write(&self.path, b"1");
    }

    fn clear(&self) {
        if self.path.exists() {
            let _ = std::fs::write(&self.path, b"");
        }
    }
}

/// 읽는 구간 표시 — 만들 때 표시를 쓰고 버릴 때 0 바이트로 덮는다(프로세스가 죽으면 표시가 남는다).
struct Reading<'a>(&'a Marker);

impl<'a> Reading<'a> {
    fn begin(m: &'a Marker) -> Reading<'a> {
        m.set();
        Reading(m)
    }
}

impl Drop for Reading<'_> {
    fn drop(&mut self) {
        self.0.clear();
    }
}

#[derive(Default)]
struct View {
    day: Option<LocalDate>,
    items: Vec<CalendarItem>,
    more: usize,
    unparsed: u32,
    unsupported: u32,
    truncated: bool,
    last_success_utc: Option<i64>,
    next_due_mono: Option<u64>,
    problem: Option<Problem>,
}

impl View {
    fn clear_events(&mut self) {
        self.day = None;
        self.items.clear();
        self.more = 0;
        self.unparsed = 0;
        self.unsupported = 0;
        self.truncated = false;
        self.last_success_utc = None;
        self.problem = None;
        self.next_due_mono = None;
    }
}

struct Shared {
    gate: Mutex<Gate>,
    view: Mutex<View>,
    requests: AtomicU64,
    version: AtomicU64,
    stopping: AtomicBool,
}

fn lock<T>(m: &Mutex<T>) -> MutexGuard<'_, T> {
    m.lock().unwrap_or_else(PoisonError::into_inner)
}

enum Msg {
    /// 설정·주소가 바뀌었다(세대 번호로 판정)
    Config,
    Refresh,
    Nudge,
    /// 절전 해제(S4-14)
    Resumed,
    Shutdown,
}

type Notify = Arc<dyn Fn() + Send + Sync>;

/// 앱이 쥐는 캘린더 손잡이. 메서드는 막지 않는다(`set_address`·`clear_address` 의 DPAPI·파일 쓰기 수 ms, `shutdown` 의 합류 상한 3초).
pub struct CalendarHandle {
    tx: Sender<Msg>,
    shared: Arc<Shared>,
    store: AddressFile,
    marker: Marker,
    clock: Arc<dyn CalendarClock>,
    join: Option<JoinHandle<()>>,
    done: Receiver<()>,
}

impl std::fmt::Debug for CalendarHandle {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("CalendarHandle(…)")
    }
}

impl CalendarHandle {
    /// 운영 시작: 실제 가져오기(WinHTTP)·시스템 시계·이 PC 시간대. `enabled` = 설정 `calendar_google_enabled`.
    /// `notify` 는 작업 스레드에서 불린다.
    pub fn start_system(home: &DataHome, enabled: bool, notify: impl Fn() + Send + Sync + 'static) -> Result<CalendarHandle, CalendarError> {
        start(home, enabled, Box::new(super::fetch::SystemFetcher), Arc::new(SystemClock), ZoneSource::Host, ServiceOptions::default(), Arc::new(notify))
    }

    /// 시험 이음매(cargo 기능 `test-calendar` 에서만 — release 결과물에 없다): 가져오기·시계·현지 시간대·주기를 넣는다.
    #[cfg(feature = "test-calendar")]
    pub fn start_injected(
        home: &DataHome,
        enabled: bool,
        fetcher: Box<dyn Fetcher>,
        clock: Arc<dyn CalendarClock>,
        local_zone: &str,
        opts: ServiceOptions,
        notify: impl Fn() + Send + Sync + 'static,
    ) -> Result<CalendarHandle, CalendarError> {
        start(home, enabled, fetcher, clock, ZoneSource::Fixed(local_zone.to_owned()), opts, Arc::new(notify))
    }

    /// 시험 이음매(`test-calendar`): 현지 시간대를 묻는 함수를 넣는다 — 운영의 "이 PC 시간대 다시 읽기"(R-045 #9) 자리. 처음 열 때와
    /// [`nudge`](Self::nudge)·[`resumed`](Self::resumed) 뒤에 부르고, 값이 바뀌었을 때만 변환기를 다시 연다.
    #[cfg(feature = "test-calendar")]
    pub fn start_injected_with_zone_source(
        home: &DataHome,
        enabled: bool,
        fetcher: Box<dyn Fetcher>,
        clock: Arc<dyn CalendarClock>,
        zone_source: impl Fn() -> Option<String> + Send + Sync + 'static,
        opts: ServiceOptions,
        notify: impl Fn() + Send + Sync + 'static,
    ) -> Result<CalendarHandle, CalendarError> {
        start(home, enabled, fetcher, clock, ZoneSource::Probe(Arc::new(zone_source)), opts, Arc::new(notify))
    }

    /// 지금 오늘 일정과 상태(복사본).
    pub fn snapshot(&self) -> CalendarSnapshot {
        let (status, day, items) = self.read();
        CalendarSnapshot { day, items, status }
    }

    /// 상태만(주소·제목 없음).
    pub fn status(&self) -> CalendarStatus {
        self.read().0
    }

    fn read(&self) -> (CalendarStatus, Option<LocalDate>, Vec<CalendarItem>) {
        let g = lock(&self.shared.gate);
        let v = lock(&self.shared.view);
        // 지우기 실패(S4-15)는 파일에 주소가 남아 있다 — 앱이 켬 설정을 꺼도 "꺼짐·주소 없음" 으로 보이지 않게 꺼짐보다 먼저 판정하고
        // `has_address` 를 참으로 둔다([지우기] 를 다시 누를 수 있게). 요청은 여전히 하지 않는다(문은 `Present` 일 때만 열림).
        let has_address = matches!(g.address, AddrState::Present | AddrState::ClearFailed);
        let state = if g.address == AddrState::ClearFailed {
            State::ClearFailed
        } else if !g.enabled {
            State::Off
        } else if g.address == AddrState::None {
            State::NoAddress
        } else if g.address == AddrState::Unreadable {
            State::Unreadable
        } else if g.interrupted {
            State::Interrupted
        } else if v.problem.is_some() {
            State::Failed
        } else if v.last_success_utc.is_some() {
            State::Connected
        } else {
            State::Checking
        };
        let minutes_since_success =
            v.last_success_utc.map(|t| u32::try_from((self.clock.utc_ms() - t).max(0) / 60_000).unwrap_or(u32::MAX));
        let next_retry_min = v.next_due_mono.map(|due| {
            let left = due.saturating_sub(self.clock.mono_ms());
            u32::try_from(left.div_ceil(MIN)).unwrap_or(u32::MAX)
        });
        let status = CalendarStatus {
            enabled: g.enabled,
            has_address,
            state,
            minutes_since_success,
            today_count: v.items.len() + v.more,
            unsupported_recurrence: v.unsupported,
            unparsed: v.unparsed,
            truncated: v.truncated,
            next_retry_min,
            problem: v.problem,
        };
        let items = if g.enabled && g.address == AddrState::Present { v.items.clone() } else { Vec::new() };
        (status, v.day, items)
    }

    /// 화면 값이 바뀔 때마다 오르는 번호.
    pub fn version(&self) -> u64 {
        self.shared.version.load(Ordering::Acquire)
    }

    /// 지금까지 시작한 요청 수(끔·지움 뒤 요청 0 확인용).
    pub fn requests(&self) -> u64 {
        self.shared.requests.load(Ordering::Acquire)
    }

    /// 켬·끔(설정 `calendar_google_enabled` 가 바뀐 뒤 — ack 는 [`super::ack_enabled`]). 끄면 진행 중 결과를 버리고 일정을 비운다.
    pub fn set_enabled(&self, on: bool) {
        {
            let mut g = lock(&self.shared.gate);
            if g.enabled == on {
                return;
            }
            g.enabled = on;
            g.generation = g.generation.wrapping_add(1);
            lock(&self.shared.view).clear_events();
        }
        self.changed();
    }

    /// 주소 저장(검사 → DPAPI 저장). `input` 은 성공·실패와 관계없이 지운다(요청 글자 사본 — 03 §5.10 `calendar.set_address`).
    pub fn set_address(&self, input: &mut String) -> Result<(), CalendarError> {
        let checked = url::check(input.trim());
        crate::peers::crypto::wipe_string(input);
        let address = checked.map_err(CalendarError::Rejected)?;
        self.store.save(&address).map_err(CalendarError::Store)?;
        drop(address);
        // 주소 다시 저장 = 중단 표시의 탈출구(S4-11)
        self.marker.clear();
        {
            let mut g = lock(&self.shared.gate);
            g.address = AddrState::Present;
            g.interrupted = false;
            g.generation = g.generation.wrapping_add(1);
            lock(&self.shared.view).clear_events();
        }
        self.changed();
        Ok(())
    }

    /// 주소 지우기(파일을 0 바이트로). 먼저 문을 닫고(요청 0) 메모리의 일정을 비운다. 반환 = 주소가 있었는가. 파일 쓰기에 실패하면
    /// 상태를 [`State::ClearFailed`] 로 두고(이번 실행은 요청 0) 오류를 돌려준다(S4-15 — 다시 누르면 다시 시도).
    pub fn clear_address(&self) -> Result<bool, CalendarError> {
        {
            let mut g = lock(&self.shared.gate);
            g.address = AddrState::None;
            g.generation = g.generation.wrapping_add(1);
            lock(&self.shared.view).clear_events();
        }
        let r = self.store.clear().map_err(CalendarError::Store);
        if r.is_err() {
            lock(&self.shared.gate).address = AddrState::ClearFailed;
        }
        self.changed();
        r
    }

    /// [지금 새로 고침] — 실패 수를 되돌리고 곧 다시 시도(최소 간격 10초). 중단 표시도 지운다(S4-11 의 탈출구). 꺼져 있거나 주소가
    /// 없으면 `false`.
    pub fn refresh(&self) -> bool {
        let active = {
            let mut g = lock(&self.shared.gate);
            let active = g.enabled && g.address == AddrState::Present;
            if active && g.interrupted {
                self.marker.clear();
                g.interrupted = false;
            }
            active
        };
        if active {
            self.shared.version.fetch_add(1, Ordering::AcqRel);
            let _ = self.tx.send(Msg::Refresh);
        }
        active
    }

    /// 일정을 다시 보게 깨운다(시계·날짜·시간대가 바뀐 뒤 — 앱은 `WM_TIMECHANGE` 에서 부른다). 이 PC 시간대를 다시 읽어 바뀌었으면
    /// 시간대 변환기를 새로 열고 오늘을 다시 계산한다(R-045 #9). 요청은 기한이 됐을 때만.
    pub fn nudge(&self) {
        let _ = self.tx.send(Msg::Nudge);
    }

    /// 절전에서 깬 직후(앱이 `WM_POWERBROADCAST` 의 재개에서 부른다) — [`nudge`](Self::nudge) 와 같고, 이 뒤 2분 안의 연결 실패
    /// (네트워크·시간 초과)는 15분을 기다리지 않고 1분 뒤 한 번 더 시도한다(S4-14).
    pub fn resumed(&self) {
        let _ = self.tx.send(Msg::Resumed);
    }

    fn changed(&self) {
        self.shared.version.fetch_add(1, Ordering::AcqRel);
        let _ = self.tx.send(Msg::Config);
    }

    /// 작업 스레드가 아직 도는가.
    pub fn is_running(&self) -> bool {
        self.join.as_ref().is_some_and(|j| !j.is_finished())
    }

    /// 끝낸다. 요청 하나가 진행 중이면 최대 3초 기다리고, 그래도 안 끝나면 스레드를 놓아 둔다(프로세스 끝에 함께 끝남 —
    /// 결과는 세대 번호로 버려진다).
    pub fn shutdown(mut self) {
        self.stop();
    }

    fn stop(&mut self) {
        self.shared.stopping.store(true, Ordering::Release);
        {
            let mut g = lock(&self.shared.gate);
            g.generation = g.generation.wrapping_add(1);
        }
        let _ = self.tx.send(Msg::Shutdown);
        if let Some(j) = self.join.take() {
            if self.done.recv_timeout(Duration::from_secs(3)).is_ok() {
                let _ = j.join();
            } else {
                // 받는 중인 스레드를 놓고 끝낸다 — 정상 종료이지 충돌이 아니므로 중단 표시를 지운다(S4-11 이 오판하지 않게)
                self.marker.clear();
            }
        }
    }
}

impl Drop for CalendarHandle {
    fn drop(&mut self) {
        self.stop();
    }
}

fn start(
    home: &DataHome,
    enabled: bool,
    fetcher: Box<dyn Fetcher>,
    clock: Arc<dyn CalendarClock>,
    zone_source: ZoneSource,
    opts: ServiceOptions,
    notify: Notify,
) -> Result<CalendarHandle, CalendarError> {
    let store = AddressFile::new(home).map_err(CalendarError::Store)?;
    let marker = Marker::new(home)?;
    // S4-09: 꺼져 있으면 주소를 풀지 않는다 — 파일이 비었는지만 본다(켤 때·요청할 때 풀고 검사한다)
    let address = if enabled {
        match store.load() {
            Ok(Loaded::Address(_)) => AddrState::Present,
            Ok(Loaded::None) => AddrState::None,
            Ok(Loaded::Unreadable) | Err(_) => AddrState::Unreadable,
        }
    } else {
        match store.has_content() {
            Ok(true) => AddrState::Present,
            Ok(false) => AddrState::None,
            Err(_) => AddrState::Unreadable,
        }
    };
    let interrupted = marker.is_set();
    let shared = Arc::new(Shared {
        gate: Mutex::new(Gate { enabled, address, generation: 0, interrupted }),
        view: Mutex::new(View::default()),
        requests: AtomicU64::new(0),
        version: AtomicU64::new(0),
        stopping: AtomicBool::new(false),
    });
    let (tx, rx) = mpsc::channel();
    let (done_tx, done) = mpsc::channel();
    let worker = Worker {
        shared: shared.clone(),
        store: store.clone(),
        marker: marker.clone(),
        zone_source,
        zones_tried: false,
        zone_seen: None,
        zones_stale: false,
        woke_at: None,
        wake_retry_used: false,
        clock: clock.clone(),
        fetcher,
        opts,
        notify,
        parsed: None,
        computed_for: None,
        failures: 0,
        next_due: None,
        last_request: None,
        seen_generation: 0,
        // 첫 요청 기한의 기준은 손잡이를 만든 시각(스레드가 늦게 시작해도 밀리지 않게)
        started_mono: clock.mono_ms(),
    };
    let join = std::thread::Builder::new()
        .name("pcdeck-calendar".to_owned())
        .spawn(move || {
            // 시간대 변환기(ICU)는 처음 필요할 때 연다(S4-09)
            worker.run(rx, None);
            let _ = done_tx.send(());
        })
        .map_err(CalendarError::Thread)?;
    Ok(CalendarHandle { tx, shared, store, marker, clock, join: Some(join), done })
}

/// 현지 시간대를 어디서 얻는가.
enum ZoneSource {
    /// 주입한 고정 이름(시험) — 바뀌지 않는다
    #[cfg(feature = "test-calendar")]
    Fixed(String),
    /// 이 PC 시간대(운영) — 처음은 ICU 기본 시간대, 깨울 때마다 OS 에 다시 묻는다([`tz::host_zone_id`])
    Host,
    /// 시험이 넣은 묻기 함수(`test-calendar`)
    #[cfg(feature = "test-calendar")]
    Probe(Arc<dyn Fn() -> Option<String> + Send + Sync>),
}

impl ZoneSource {
    /// 지금 이 PC 의 시간대 이름(바뀜 감지용). 고정 이름은 묻지 않는다(`None` = 바뀜 판정 안 함).
    fn probe(&self) -> Option<String> {
        match self {
            #[cfg(feature = "test-calendar")]
            ZoneSource::Fixed(_) => None,
            ZoneSource::Host => tz::host_zone_id(),
            #[cfg(feature = "test-calendar")]
            ZoneSource::Probe(f) => f(),
        }
    }
}

struct Worker {
    shared: Arc<Shared>,
    store: AddressFile,
    marker: Marker,
    zone_source: ZoneSource,
    zones_tried: bool,
    /// 변환기를 열 때 본 이 PC 시간대 이름(바뀜 비교 기준 — 같은 출처끼리 비교한다)
    zone_seen: Option<String>,
    /// 깨우기(`nudge`·절전 해제)를 받았다 — 다음 바퀴에 시간대가 바뀌었는지 한 번 묻는다
    zones_stale: bool,
    /// 마지막 `nudge`(절전 해제 등) 시각(단조)
    woke_at: Option<u64>,
    wake_retry_used: bool,
    clock: Arc<dyn CalendarClock>,
    fetcher: Box<dyn Fetcher>,
    opts: ServiceOptions,
    notify: Notify,
    parsed: Option<Parsed>,
    computed_for: Option<LocalDate>,
    failures: u32,
    next_due: Option<u64>,
    last_request: Option<u64>,
    seen_generation: u64,
    started_mono: u64,
}

impl Worker {
    fn active(&self) -> bool {
        let g = lock(&self.shared.gate);
        g.enabled && g.address == AddrState::Present && !g.interrupted
    }

    /// 시간대 변환기를 처음 필요할 때 연다(S4-09). 한 번 실패하면 다시 묻지 않는다(ICU 없음 = UTC·TZID 일정 "해석하지 못함").
    fn ensure_zones(&mut self, zones: &mut Option<Zones>) {
        if zones.is_none() && !self.zones_tried {
            self.zones_tried = true;
            self.zones_stale = false;
            *zones = match &self.zone_source {
                #[cfg(feature = "test-calendar")]
                ZoneSource::Fixed(z) => Zones::open(z),
                // 비교 기준 = 실제로 연 시간대(ICU 기본 시간대가 OS 의 지금 값과 달라도 기준이 어긋나지 않게 — R-045 #9)
                ZoneSource::Host => {
                    let z = Zones::open_host(tz::host_zone_id().as_deref());
                    self.zone_seen = z.as_ref().map(|z| z.local_zone().to_owned());
                    z
                }
                #[cfg(feature = "test-calendar")]
                ZoneSource::Probe(f) => {
                    self.zone_seen = f();
                    self.zone_seen.as_deref().and_then(Zones::open)
                }
            };
        }
    }

    /// 깨운 뒤(R-045 #9): 이 PC 시간대가 변환기를 열 때와 달라졌으면 새로 열고 오늘을 다시 계산하게 한다. 아직 열지 않았으면 할 일이
    /// 없다(처음 열 때 지금 값으로 연다). 새 이름을 열지 못하면 지금 변환기를 그대로 둔다(다음 깨우기에서 다시 묻는다).
    fn refresh_zones(&mut self, zones: &mut Option<Zones>) {
        if !std::mem::take(&mut self.zones_stale) || !self.zones_tried {
            return;
        }
        let Some(now_id) = self.zone_source.probe() else { return };
        if self.zone_seen.as_deref() == Some(now_id.as_str()) {
            return;
        }
        if let Some(z) = Zones::open(&now_id) {
            *zones = Some(z);
            self.zone_seen = Some(now_id);
            self.computed_for = None;
        }
    }

    fn soonest(&self, now: u64) -> u64 {
        self.last_request.map_or(now, |l| now.max(l.saturating_add(self.opts.min_gap_ms)))
    }

    fn run(mut self, rx: Receiver<Msg>, mut zones: Option<Zones>) {
        if self.active() {
            self.next_due = Some(self.started_mono.saturating_add(self.opts.first_delay_ms));
        }
        loop {
            if self.shared.stopping.load(Ordering::Acquire) {
                break;
            }
            // 쌓인 메시지를 먼저 처리한다 — 깬 직후 표시·새로 고침이 기한 판정보다 앞서게
            loop {
                match rx.try_recv() {
                    Ok(m) => {
                        if !self.on_msg(m) {
                            return;
                        }
                    }
                    Err(TryRecvError::Empty) => break,
                    Err(TryRecvError::Disconnected) => return,
                }
            }
            let now = self.clock.mono_ms();
            self.sync_config(now);
            self.refresh_zones(&mut zones);
            if self.parsed.is_some() {
                self.ensure_zones(&mut zones);
            }
            self.recompute(&mut zones, false);
            if self.active() && self.next_due.is_some_and(|d| d <= now) {
                self.ensure_zones(&mut zones);
                self.fetch_once(&mut zones);
                continue;
            }
            self.publish_due();
            let wait = self.wait_ms(&mut zones, now);
            match rx.recv_timeout(Duration::from_millis(wait)) {
                Ok(m) => {
                    if !self.on_msg(m) {
                        break;
                    }
                }
                Err(RecvTimeoutError::Timeout) => {}
                Err(RecvTimeoutError::Disconnected) => break,
            }
        }
    }

    /// 메시지 하나. `false` = 끝낸다.
    fn on_msg(&mut self, m: Msg) -> bool {
        match m {
            Msg::Refresh => {
                if self.active() {
                    self.failures = 0;
                    self.next_due = Some(self.soonest(self.clock.mono_ms()));
                }
            }
            Msg::Resumed => {
                self.woke_at = Some(self.clock.mono_ms());
                self.wake_retry_used = false;
                self.zones_stale = true;
            }
            Msg::Nudge => self.zones_stale = true,
            Msg::Config => {}
            Msg::Shutdown => return false,
        }
        true
    }

    /// 손잡이가 세대 번호를 올렸으면(켬·끔·주소 저장·지움) 실패 수를 되돌리고 모델을 버린다.
    fn sync_config(&mut self, now: u64) {
        let generation = lock(&self.shared.gate).generation;
        if generation == self.seen_generation {
            return;
        }
        self.seen_generation = generation;
        self.parsed = None;
        self.computed_for = None;
        self.failures = 0;
        self.next_due = if self.active() { Some(self.soonest(now)) } else { None };
    }

    fn publish_due(&self) {
        let g = lock(&self.shared.gate);
        if g.generation != self.seen_generation {
            return;
        }
        let mut v = lock(&self.shared.view);
        let due = if g.enabled && g.address == AddrState::Present { self.next_due } else { None };
        if v.next_due_mono != due {
            v.next_due_mono = due;
        }
    }

    fn local_today(&self, zones: &mut Option<Zones>) -> LocalDate {
        let utc = self.clock.utc_ms();
        zones.as_mut().and_then(|z| z.utc_to_local(utc)).unwrap_or_else(|| self.clock.local_now()).date()
    }

    /// 날짜가 바뀌었거나(`force`) 새 모델이면 오늘을 다시 계산해 내보낸다.
    fn recompute(&mut self, zones: &mut Option<Zones>, force: bool) {
        let Some(p) = self.parsed.as_mut() else { return };
        let today = {
            let utc = self.clock.utc_ms();
            zones.as_mut().and_then(|z| z.utc_to_local(utc)).unwrap_or_else(|| self.clock.local_now()).date()
        };
        if !force && self.computed_for == Some(today) {
            return;
        }
        let reading = Reading::begin(&self.marker); // S4-11 — 오늘 계산 구간
        p.prune_before(today);
        let r = match zones.as_mut() {
            Some(z) => ics::today(p, today, z),
            None => ics::today(p, today, &mut NoZones),
        };
        drop(reading);
        self.computed_for = Some(today);
        let (unsupported, truncated) = (p.unsupported_recurrence, p.truncated);
        let g = lock(&self.shared.gate);
        if g.generation != self.seen_generation {
            return; // 그사이 끔·지움 — 내보내지 않는다
        }
        {
            let mut v = lock(&self.shared.view);
            v.day = Some(today);
            v.items = r.items;
            v.more = r.more;
            v.unparsed = r.unparsed;
            v.unsupported = unsupported;
            v.truncated = truncated;
        }
        drop(g);
        self.shared.version.fetch_add(1, Ordering::AcqRel);
        (self.notify)();
    }

    fn wait_ms(&self, zones: &mut Option<Zones>, now: u64) -> u64 {
        let mut wait = self.opts.max_wait_ms;
        if self.active() {
            if let Some(d) = self.next_due {
                wait = wait.min(d.saturating_sub(now));
            }
        }
        if self.parsed.is_some() {
            wait = wait.min(self.ms_to_midnight(zones).saturating_add(1_000));
        }
        wait.max(1)
    }

    fn ms_to_midnight(&self, zones: &mut Option<Zones>) -> u64 {
        let today = self.local_today(zones);
        let Some(next) = today.add_days(1).and_then(|d| LocalDateTime::new(d, 0, 0, 0)) else { return self.opts.max_wait_ms };
        let utc = self.clock.utc_ms();
        let at = match zones.as_mut() {
            Some(z) => z.local_to_utc(next),
            None => {
                let now_local = self.clock.local_now();
                Some(utc + (next.local_seconds() - now_local.local_seconds()) * 1000)
            }
        };
        at.map_or(self.opts.max_wait_ms, |t| u64::try_from(t - utc).unwrap_or(0))
    }

    fn backoff(&self) -> u64 {
        let i = usize::try_from(self.failures.saturating_sub(1)).unwrap_or(usize::MAX).min(2);
        self.opts.backoff_ms.get(i).copied().unwrap_or(60 * MIN)
    }

    fn fetch_once(&mut self, zones: &mut Option<Zones>) {
        let generation = self.seen_generation;
        let address = match self.store.load() {
            Ok(Loaded::Address(a)) => a,
            Ok(other) => {
                // 파일이 사라졌거나 풀리지 않는다 — 문 상태를 바로잡고 요청하지 않는다(다시 저장이 탈출구)
                let mut g = lock(&self.shared.gate);
                if g.generation == generation {
                    g.address = if matches!(other, Loaded::None) { AddrState::None } else { AddrState::Unreadable };
                }
                drop(g);
                self.next_due = None;
                self.bump();
                return;
            }
            Err(_) => {
                self.fail(Problem::Store, generation);
                return;
            }
        };
        {
            // 요청을 시작할지 문 잠금 아래에서 정한다 — 끔·지움이 돌아온 뒤에는 새 요청이 없다
            let g = lock(&self.shared.gate);
            if g.generation != generation || !g.enabled || g.address != AddrState::Present || self.shared.stopping.load(Ordering::Acquire) {
                return;
            }
            self.shared.requests.fetch_add(1, Ordering::AcqRel);
        }
        self.last_request = Some(self.clock.mono_ms());
        // S4-11 표시는 받기(네트워크 대기 — 최대 15초, 길고 흔한 구간)에는 걸지 않는다: 그 사이 전원 차단·강제 종료로 다음 시작의
        // 자동 읽기가 이유 없이 멈추지 않게(CTO 결정 [위임] 2026-11-19). 해석 구간과 오늘 계산 구간(`recompute`)에만 건다.
        let mut result = self.fetcher.fetch(&address);
        drop(address);
        // S4b-01: 받기 직후 종료 중·세대 변경(끔·지움·새 주소)이면 해석하지 않는다 — 읽는 중 표시를 쓰지 않고 본문을 지우고 끝낸다
        // (종료가 스레드를 놓은 뒤 늦게 온 응답을 해석하다 프로세스가 끝나면 표시가 남아 다음 시작의 자동 읽기가 멈추던 길)
        if self.shared.stopping.load(Ordering::Acquire) || lock(&self.shared.gate).generation != generation {
            if let Ok(body) = result.as_mut() {
                crate::peers::crypto::wipe(body);
            }
            return;
        }
        match result {
            Ok(mut body) => {
                let parsed = {
                    let _reading = Reading::begin(&self.marker); // 해석 구간
                    ics::parse(&body)
                };
                crate::peers::crypto::wipe(&mut body);
                if lock(&self.shared.gate).generation != generation {
                    return; // 진행 중에 끔·지움·새 주소 — 버린다
                }
                if parsed.not_calendar {
                    self.fail(Problem::NotCalendar, generation);
                    return;
                }
                self.failures = 0;
                self.next_due = Some(self.clock.mono_ms().saturating_add(self.opts.interval_ms));
                self.parsed = Some(parsed);
                // 오늘 줄을 먼저 내보내고 그다음 "연결됨" 으로 — 상태가 연결됨이면 줄도 이미 있다
                self.recompute(zones, true);
                {
                    let g = lock(&self.shared.gate);
                    if g.generation != generation {
                        return;
                    }
                    let mut v = lock(&self.shared.view);
                    v.last_success_utc = Some(self.clock.utc_ms());
                    v.problem = None;
                    v.next_due_mono = self.next_due;
                }
                self.bump();
            }
            Err(e) => self.fail(Problem::Fetch(e), generation),
        }
    }

    fn fail(&mut self, problem: Problem, generation: u64) {
        let g = lock(&self.shared.gate);
        if g.generation != generation {
            return;
        }
        let now = self.clock.mono_ms();
        // S4-14: 깬 직후(2분 안) 연결 실패는 1분 뒤 한 번 더 — 그 한 번은 실패 수에 세지 않는다(간격이 늘지 않게)
        let just_woke = self.woke_at.is_some_and(|w| now.saturating_sub(w) <= 2 * MIN);
        let connect_fail = matches!(problem, Problem::Fetch(FetchError::Network(_)) | Problem::Fetch(FetchError::Timeout));
        let wait = if just_woke && connect_fail && !self.wake_retry_used {
            self.wake_retry_used = true;
            self.opts.wake_retry_ms
        } else {
            self.failures = self.failures.saturating_add(1);
            self.backoff()
        };
        self.next_due = Some(now.saturating_add(wait));
        {
            let mut v = lock(&self.shared.view);
            v.problem = Some(problem);
            v.next_due_mono = self.next_due;
        }
        drop(g);
        self.bump();
    }

    fn bump(&self) {
        self.shared.version.fetch_add(1, Ordering::AcqRel);
        (self.notify)();
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use super::*;

    fn st(state: State) -> CalendarStatus {
        CalendarStatus {
            enabled: true,
            has_address: true,
            state,
            minutes_since_success: Some(3),
            today_count: 4,
            unsupported_recurrence: 0,
            unparsed: 0,
            truncated: false,
            next_retry_min: Some(30),
            problem: None,
        }
    }

    #[test]
    fn status_lines() {
        assert_eq!(st(State::Off).line_ko(), "꺼짐");
        assert_eq!(st(State::Connected).line_ko(), "연결됨 · 마지막 확인 3분 전 · 오늘 일정 4개");
        let mut s = st(State::Connected);
        s.truncated = true;
        s.unsupported_recurrence = 2;
        s.unparsed = 1;
        assert_eq!(
            s.line_ko(),
            "연결됨 · 마지막 확인 3분 전 · 오늘 일정 4개 · 일정이 많아 일부만 읽었습니다 · 해석하지 못한 반복 일정 2개 · 해석하지 못한 일정 1개"
        );
        let mut f = st(State::Failed);
        f.problem = Some(Problem::Fetch(FetchError::Gone(404)));
        assert_eq!(f.line_ko(), "확인하지 못했습니다 — 주소가 더 이상 맞지 않습니다 — 구글 캘린더에서 주소를 다시 복사하세요 · 다음 시도 30분 뒤");
        f.problem = Some(Problem::Fetch(FetchError::Redirect(302)));
        assert_eq!(f.line_ko(), "확인하지 못했습니다 — 구글 캘린더에 연결하지 못했습니다 · 다음 시도 30분 뒤");
        f.problem = Some(Problem::Fetch(FetchError::TooLarge));
        assert!(f.line_ko().contains("일정 파일이 너무 큽니다"));
    }
}
