//! 앱 상태·주 창(숨김)·동작 처리 — UI 스레드 하나에서만 산다.
//!
//! ## 상태 빌림 규칙 (재진입 방지)
//! 앱 상태는 UI 스레드의 `thread_local` 하나([`with`])에 있다. 창 프로시저는 Win32 호출 도중 **다시 불릴 수
//! 있다**(예: `SetWindowPos` 가 모니터를 바꾸면 `WM_DPICHANGED` 를 동기로 보냄, `Shell_NotifyIconW` 가
//! 탐색기에 보내는 동안 들어온 트레이 콜백이 처리됨). 그래서
//! 1. 우리 창에 메시지를 동기로 보내는 호출(`CreateWindowExW`·`DestroyWindow`·`SetWindowPos`·`ShowWindow`·
//!    `SendMessageW`·`TrackPopupMenu`)은 [`with`] 바깥에서 부른다.
//! 2. 상태가 필요한 메시지가 상태를 빌린 중에 들어오면(`with` 가 None) 같은 메시지를 다시 게시해 나중에
//!    처리한다(트레이·단축키·설정·DPI). 그리기·타이머는 모달 루프 밖에서만 오므로 겹치지 않는다.
//! 3. 기록(`log`)은 상태를 빌리지 않는다(따로 둔 `OnceLock`).
//!
//! ## 파일 나눔 (R1-T5b — 한 파일 = 한 책임)
//! 이 파일은 앱 상태(`App`)·공유 타입·상태 빌림(`with`)·기록·주 창 핸들만 갖는다. 나머지는 `app/` 아래:
//!
//! | 파일 | 책임 |
//! |---|---|
//! | `startup.rs` | [`run`] — 시작 순서·메시지 루프 |
//! | `main_window.rs` | 주 창 클래스·메시지 번호·창 프로시저 분기·0.5초 틱 |
//! | `supplier.rs` | 값 공급원 선택·개요 수신(`on_feed`)·수집기에 화면 상태 알리기 |
//! | `view.rs` | 표시값 계산(발표 모드 실효값·`BarView`·패널 내용·트레이 툴팁) |
//! | `settings_apply.rs` | 설정 다시 읽기·캡처 제외 적용·IF-08 ack |
//! | `visibility.rs` | 막대·패널 보이기/숨기기·전체 화면 양보·패널 열기/닫기·막대 다시 만들기 |
//! | `actions.rs` | 사용자 동작(`Action`)과 [`perform`] |
//! | `tray_menu.rs` | 트레이 메뉴 항목·항목 → 동작·트레이 콜백 |
//! | `safe_mode.rs` | 안전 모드 판정 파일·정상 종료 표식·해제·시작 기록 |
//! | `test_control.rs` | 시험 제어 명령(`control\command.txt`)·`dump` |
//! | `shutdown.rs` | 종료(`quit`)·루프 뒤 정리 |
//! | `storage.rs` | 저장공간 엔진(R3-T4) 하나 만들기·시작 순서·1분 예약 확인·알림 말풍선(`WM_APP_STORAGE`) |
//! | `drift.rs` | 되돌려짐 점검 예약(막대 첫 표시 60초 뒤·24시간마다 — R13 T-C)·설정 반영·ack·설정 되돌려짐 말풍선 버튼 |
//! | `language.rs` | 화면 언어가 바뀌면 네이티브 창 전부 다시 그리기(`WM_APP_LANGUAGE`, SPEC-R13 D-4) |
//! | `theme_switch.rs` | 화면 테마 판정(설정 + Windows 고대비·앱 모드)·바뀌면 다시 그리기·대시보드 알림(`WM_APP_THEME`, SPEC-R13 D-8) |
//! | `redraw.rs` | 네이티브 창 전부 다시 그리기 — 언어·테마 공용 길 |
//!
//! 작업 모드 화면(R2-T3a)의 상태는 `App::modes`(`crate::modes_ui::ModeUi`)이고 흐름·창·작업 스레드는 `src/modes_ui/`
//! (머리말 표). 이 폴더의 파일들은 거기로 이어 주기만 한다: 시작(`startup.rs` → `modes_ui::flow::init`), 주 창 메시지
//! (`WM_APP_MODE`·`WM_APP_MODE_UI`·카운트다운 타이머·2초 트리거 감시), 표시값(`view.rs` — 막대 ② 자리·패널 칸·트레이),
//! 보이기(`visibility.rs` — 카드 자리·막대 숨김), 트레이 "모드 되돌리기", 시험 제어 `mode …`·`click …`, 종료.
//!
//! 위젯(R2b — 타이머·메모)의 상태는 `App::widgets`(`crate::widgets_ui::WidgetUi`)이고 흐름·입력 칸은 `src/widgets_ui/`. 이 폴더는
//! 시작(`startup.rs` → `widgets_ui::init`), 주 창 메시지(`WM_APP_WIDGET`·`widgets_ui::WIDGET_TIMER`), 표시값(`view.rs` — 막대 ⑤·패널
//! 위젯 칸·입력 칸 가림), 패널 열기/닫기(입력 칸 만들기·초안 보관), 개요 수신(늦은 깨우기 확인), 시험 제어 `widget …` 로 이어 준다.
//!
//! 하위 파일들은 이 모듈의 비공개 항목(`App` 의 비공개 필드, `APP`·`BUSY_SKIPS` 등)을 그대로 쓴다(Rust 모듈 가시성).
//! 다른 모듈은 예전처럼 `crate::app::…` 로 부른다(아래 재수출).

mod actions;
pub(crate) mod drift;
mod language;
mod main_window;
mod redraw;
mod safe_mode;
mod settings_apply;
mod shutdown;
mod startup;
mod storage;
mod supplier;
mod test_control;
#[cfg(any(test, feature = "test-winset"))]
mod test_drift;
mod theme_switch;
mod tray_menu;
mod view;
mod visibility;

// 다른 모듈이 부르는 `crate::app::…` (R1-T5b 전과 같은 이름)
pub use actions::{Action, GlitchSource, perform};
pub use language::{changed as language_changed, notify_language_changed};
pub use theme_switch::{refresh_after_setting as refresh_theme_after_setting, theme_inputs};
pub use main_window::{WM_APP_BUBBLE, WM_APP_CLAUDE, WM_APP_CALENDAR, WM_APP_CLOSE_PANEL, WM_APP_MEDIA, WM_APP_MODE_UI, WM_APP_RELAYOUT, WM_APP_WIDGET};
pub use safe_mode::{clear_safe_mode, init_safemode, mark_clean_exit, safe_mode_status};
pub use settings_apply::{capture_exclude_for_new_window, notify_settings_changed};
pub use startup::run;
// 대시보드 다리(R5-T7a — `dashboard::peers_job`)가 IF-09 `peers.*`·`pairing.*` 를 내 기기 서비스로 넘긴다
pub(crate) use startup::with_peers;
pub use storage::{service as storage_service, unavailable_error as storage_unavailable_error};
pub use supplier::set_dashboard_open;
pub use view::refresh;
pub use visibility::{apply_visibility, close_panel};
// 문서(links.rs·dashboard/mod.rs 머리말)가 `app::…` 로 가리키는 연결 지점 — 지금은 밖에서 부르지 않는다
#[allow(unused_imports)]
pub use settings_apply::{apply_settings, capture_status};
#[allow(unused_imports)]
pub use supplier::collector_stats;

use crate::args::Options;
use crate::bar::BarState;
use crate::feed::{FeedReceiver, UiUpdate};
use crate::harness::{Control, Logs};
use crate::hotkey::Registration;
use crate::notify::BubbleState;
use crate::panel::PanelState;
use crate::tray::Tray;
use crate::win::{self, Affinity};
use pcdeck_core::alerts::AlertEngine;
use pcdeck_core::db::Database;
use pcdeck_core::event_log::{self, EventRecord};
use pcdeck_core::safemode::StartOutcome;
use pcdeck_core::settings::Settings;
use std::cell::RefCell;
use supplier::Supplier;
use std::sync::OnceLock;
use std::sync::atomic::{AtomicIsize, AtomicU32, Ordering};
use windows::Win32::Foundation::{HINSTANCE, HWND, LPARAM, RECT, WPARAM};
use windows::Win32::UI::WindowsAndMessaging::{IsWindowVisible, PostMessageW};

/// 창 생성 실패 (안전 모드 경로로 넘길 수 있게 값으로 돌려준다).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct UiError {
    pub stage: &'static str,
    pub code: i32,
}

impl std::fmt::Display for UiError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{} failed (0x{:08x})", self.stage, self.code as u32)
    }
}

/// 막대를 숨기는 이유들. 하나라도 켜져 있으면 숨긴다. 모두 트레이 메뉴에서 풀 수 있다(F-00.10·F-01.11).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct HideFlags {
    /// 트레이 "막대 숨기기" 또는 단축키 → 트레이 "막대 보이기"·단축키·다시 실행으로 해제
    pub user: bool,
    /// 전체 화면 앱 (F-01.7) → 앱이 끝나면 자동 해제
    pub fullscreen: bool,
    /// 자기 검사 실패 (F-01.9) → 트레이 "막대 다시 시도"로 해제
    pub hit_test_failed: bool,
}

/// 캡처 제외 실제 적용 상태 (F-01.14 — 설정 진단용).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct CaptureState {
    pub bar: Option<Affinity>,
    pub panel: Option<Affinity>,
    pub bubble: Option<Affinity>,
}

/// 띄우지 못한 말풍선 (패널이 열렸거나 막대가 안 보일 때 — 조건이 풀리면 띄운다). 알림 또는 끝난 타이머(R2b).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct PendingBubble {
    /// `alerts.id` 또는 `widget_timers.id` (`source` 로 가른다)
    pub id: i64,
    pub source: crate::notify::model::BubbleSource,
    pub reminder: bool,
}

pub struct App {
    pub opts: Options,
    pub hinst: HINSTANCE,
    pub main: HWND,
    pub db: Database,
    pub settings: Settings,
    pub control: Option<Control>,
    pub bar: Option<BarState>,
    pub bar_error: Option<UiError>,
    pub panel: Option<PanelState>,
    pub tray: Option<Tray>,
    pub hotkeys: Vec<Registration>,
    pub latest: Option<UiUpdate>,
    feed: FeedReceiver,
    supplier: Option<Supplier>,
    /// 알림 규칙 (화면 스레드에서 개요마다 판정 — `alerts` 행은 이 스레드의 DB 연결로 쓴다)
    pub alerts: AlertEngine,
    pub bubble: Option<BubbleState>,
    pub pending_bubble: Option<PendingBubble>,
    /// 안전 모드 판정 결과 (None = 판정 파일을 쓸 수 없었음 → 보통 시작)
    pub safe: Option<StartOutcome>,
    /// 이번 실행 중에 안전 모드를 풀었다 (트레이 문구용)
    pub safe_cleared: bool,
    pub hide: HideFlags,
    pub presentation_active: bool,
    pub capture: CaptureState,
    pub drive: String,
    pub last_fullscreen: (Option<i32>, String, &'static str),
    /// 시험 전용 전경 창 대신 (fullscreen::probe 머리말)
    pub fg_override: Option<isize>,
    /// 작업 모드 화면 상태 (R2-T3a — `src/modes_ui/`)
    pub modes: crate::modes_ui::ModeUi,
    /// 위젯 화면 상태 (R2b — `src/widgets_ui/`)
    pub widgets: crate::widgets_ui::WidgetUi,
    /// Claude 칩·카드 화면 상태 (R4-T4a — `src/claude_ui/`, 기본 = 꺼짐)
    pub claude: crate::claude_ui::ClaudeUi,
    /// 음악 화면 상태 (R7-S2 UI — `src/media_ui.rs`, 코어 `MediaHandle` 하나)
    pub media: crate::media_ui::MediaUi,
    /// 오늘 일정 화면 상태 (R7-S3 UI — `src/agenda_ui.rs`, 다음 변화 시각 타이머)
    pub agenda: crate::agenda_ui::AgendaUi,
    ticks: u64,
    pub quitting: bool,
}

thread_local! {
    static APP: RefCell<Option<App>> = const { RefCell::new(None) };
}

static LOGS: OnceLock<Option<Logs>> = OnceLock::new();
static MAIN_HWND: AtomicIsize = AtomicIsize::new(0);
static BUSY_SKIPS: AtomicU32 = AtomicU32::new(0);

/// 앱 상태를 빌린다. 이미 빌린 중(재진입)이면 None.
pub fn with<R>(f: impl FnOnce(&mut App) -> R) -> Option<R> {
    APP.with(|cell| match cell.try_borrow_mut() {
        Ok(mut guard) => guard.as_mut().map(f),
        Err(_) => {
            BUSY_SKIPS.fetch_add(1, Ordering::Relaxed);
            None
        }
    })
}

pub fn init_logs(logs: Option<Logs>) {
    let _ = LOGS.set(logs);
}

/// 시험 모드면 events.log 에 한 줄 (운영 모드는 아무것도 쓰지 않는다).
pub fn log(text: &str) {
    if let Some(Some(l)) = LOGS.get() {
        l.event(text);
    }
}

pub fn click_log(text: &str) {
    if let Some(Some(l)) = LOGS.get() {
        l.click(text);
    }
}

pub fn main_hwnd() -> HWND {
    win::from_raw(MAIN_HWND.load(Ordering::SeqCst))
}

fn post_main(msg: u32, w: usize) {
    unsafe {
        let _ = PostMessageW(Some(main_hwnd()), msg, WPARAM(w), LPARAM(0));
    }
}

/// R1-T4: 알림 말풍선 기준 사각형 (보이는 알약, 숨었으면 None).
#[allow(dead_code)] // R1-T4·T5 연결 지점 (links.rs 머리말)
pub fn bubble_anchor() -> Option<RECT> {
    with(|a| {
        let b = a.bar.as_ref()?;
        unsafe { IsWindowVisible(b.hwnd) }.as_bool().then(|| b.geometry.pill_rect())
    })
    .flatten()
}

/// R1-T4: 발표 모드가 지금 켜져 있는가 (켜져 있으면 말풍선 대신 색 변화만).
#[allow(dead_code)] // R1-T4·T5 연결 지점 (links.rs 머리말)
pub fn presentation_active() -> bool {
    with(|a| a.presentation_active).unwrap_or(true) // 모르면 가리는 쪽
}

impl App {
    /// `event_log` 한 행. 실패는 events.log 에만 남긴다(화면 동작은 계속).
    pub fn write_event(&self, rec: &EventRecord) {
        match event_log::write(self.db.conn(), rec) {
            Ok(id) => log(&format!("event_log id={id} kind={}", rec.kind.as_str())),
            Err(e) => log(&format!("event_log-write-failed kind={} err={e}", rec.kind.as_str())),
        }
    }

    pub fn own_hwnds(&self) -> Vec<HWND> {
        let mut v = vec![self.main];
        v.extend(self.bar.as_ref().map(|b| b.hwnd));
        v.extend(self.panel.as_ref().map(|p| p.hwnd));
        v.extend(self.bubble.as_ref().map(|b| b.hwnd));
        v.extend(self.modes.preview.as_ref().map(|c| c.hwnd));
        v.extend(self.modes.bubble.as_ref().map(|c| c.hwnd));
        v.extend(self.claude.card_hwnd());
        v
    }

    pub fn safe_mode(&self) -> bool {
        self.safe.is_some_and(|o| o.safe_mode)
    }

    pub fn bar_should_show(&self) -> bool {
        self.bar.is_some() && !self.hide.user && !self.hide.fullscreen && !self.hide.hit_test_failed && !self.quitting
    }
}
