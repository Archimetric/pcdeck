//! 대시보드 창 호스트 (R1-T5) — WebView2 를 **열 때만** 만들고, 닫으면 창과 웹뷰 컨트롤러를 파괴해 웹뷰 프로세스가
//! 모두 끝나게 한다 (R0 S-1: 닫은 뒤 프로세스 7 -> 1).
//!
//! | 파일 | 역할 |
//! |---|---|
//! | `mod.rs` | 창(일반 최상위 창 — 작업 표시줄에 보이고 포커스를 받는다), 열기·닫기·앞으로 가져오기, 파괴 순서 |
//! | `webview.rs` | WebView2 환경·컨트롤러 만들기, 보안 설정, 탐색 차단, 자원 응답, 웹 메시지 받기 |
//! | `bridge.rs` | IF-09 다리(순수) — 웹 메시지 한 건을 core 명령으로 풀어 응답 문자열을 만든다 (모드 명령은 작업표로) |
//! | `capture_view.rs` | 호스트 전용 명령 `dashboard.capture_view` — "도구 → 이 PC 정보" 화면 동안 창 캡처 제외(R12-T6, M-7 ①) |
//! | `jobs.rs` | 모드 명령(R2)을 작업 스레드에서 돌리고 응답을 화면 스레드로 되돌린다(창이 닫혀 받을 곳이 없으면 주 창이 정리) |
//! | `job_util.rs` | 작업 모듈들이 같이 쓰는 도우미 — 기록용 짧은 오류 글자, 작업마다 DB 연결 열기(실패 기록 + `Internal`) |
//! | `peers_job.rs` | "내 기기"(R5-T7a) — `peers.*`·`pairing.*` 를 앱의 내 기기 서비스로(작업 스레드), 대시보드가 받지 않는 명령, 열림 동안 빠른 상태 확인 |
//! | `history_job.rs` | "나의 기록"(R7 S7) — `history.series`·`history.export_csv` 작업(자기 DB 연결), 표준 저장 대화상자(창 메시지에서), CSV 현지 시각 |
//! | `summary_job.rs` | "요약 내보내기"(R6 S2) — `summary.preview`·`summary.export` 작업(자기 DB 연결), 미리보기 보관(1회용·5분), 저장은 `history_job.rs` 의 저장 대화상자 길 |
//! | `update_job.rs` | "업데이트"(R6 S6) — 앱의 업데이트 손잡이(시작·종료)·`update.*` 명령(화면 스레드)·설치기 시작(내려받기가 끝나면 주 창 메시지에서)·다시 시작 배너(설치된 버전 판정)·종료 뒤 재시작 |
//! | `winset_job.rs` | "Windows 설정"(R9-T4) — `winset.*`·`i18n.table` 서비스 하나(엔진·미리보기 토큰 자리)·시작 때 `recover_pending`·화면 언어 갱신, 시험 모드는 실제 뒷단을 만들지 않는다 |
//! | `startup_job.rs` | "도구 → 시작 프로그램"(R12-T1b) — `tools.startup.*` 서비스 하나·시작 때 `recover_pending`(Windows 설정보다 먼저)·작업마다 DB 연결·시간 제한 처리, 시험 모드는 실제 뒷단을 만들지 않는다 |
//! | `apps_job.rs` | "도구 → 기본 앱"(R12-T3) — `tools.apps.*` 서비스 하나·시작 때 `recover_pending`(시작 프로그램 다음, Windows 설정보다 먼저)·작업마다 DB 연결·시간 제한 처리, 시험 모드는 실제 뒷단을 만들지 않는다 |
//! | `tasks_job.rs` | "도구 → 예약 작업"(R12-T2) — `tools.tasks.*` 서비스 하나·시작 때 `recover_pending`(기본 앱 다음, Windows 설정보다 먼저)·작업마다 DB 연결·시간 제한 처리, 세 도구 서비스가 도구 공용 잠금 하나를 나눔, 시험 모드는 실제 뒷단을 만들지 않는다 |
//! | `docs_view.rs`·`docs_plain.rs` | "설정 → 문서"(R13 T-P, R-028 Q6) — `docs.get`: 앱에 담긴 면책·개인정보·이용 조건(지금 언어 판, 설치기와 같은 변환 `docs_plain`)과 오픈소스 고지를 일반 글로 준다(화면 스레드, 네트워크·파일·DB 없음) |
//! | `launch.rs` | 자식 프로세스 시작(`CreateProcessW` — 절대 경로 `lpApplicationName` + 따옴표 명령줄, SPEC-R6 §2.6) |
//! | `claude_job.rs` | "Claude Code 연결"(R4-T4b) — 설정 병합 서비스 만들기(Claude 홈 결정은 코어 규칙), 명령 처리, `claude_hook_config` 기록 |
//! | `host.rs` | 그 명령이 닿는 앱 쪽(`app::with`) |
//! | `assets.rs` | `ui/dashboard/` 를 실행 파일에 포함해 메모리에서 내준다 + 보안 헤더 |
//! | `policy.rs` | 어떤 주소·출처를 받아들이는가 (순수) |
//! | `theme_ipc.rs` | 호스트 전용 `theme.get`(지금 테마) + 바뀔 때 알림 `theme.changed`(R13-T-A2a, SPEC-R13 D-8) |
//!
//! ## 스레드·재진입
//! 모든 것이 화면(UI) 스레드 하나에서 산다(WebView2 는 STA 의 메시지 루프 위에서 완료 통지를 준다). 이 모듈은 앱 상태를
//! 빌린 채로 창 메시지를 보내는 호출(`CreateWindowExW`·`DestroyWindow`)을 하지 않고, 앱 상태가 필요할 때는 짧게
//! `app::with` 를 쓴다(app.rs 머리말 규칙). 열기·닫기 도중에 닫기가 먼저 오는 경쟁은 `generation` 번호로 가린다.

pub mod apps_job;
mod assets;
mod bridge;
mod capture_view;
mod claude_job;
mod docs_plain;
mod docs_view;
pub(crate) mod history_job;
mod host;
mod job_util;
mod jobs;
mod launch;
mod peers_job;
mod policy;
mod protect_names;
// R13 T-P 시험 모드 시작 프로그램 가짜 항목 — 시험 기능 빌드·앱 단위 시험에만
#[cfg(any(test, feature = "test-winset"))]
mod startup_demo;
pub mod startup_job;
mod summary_job;
mod theme_ipc;
pub mod tasks_job;
pub mod update_job;
mod webview;
pub mod winset_job;
// R13 T-P 시험 명령 `drift inject` 의 몸통 — 시험 기능 빌드·앱 단위 시험에만(운영 결과물에는 없다 — `app/test_drift.rs` 의 문지기 시험이 고정)
#[cfg(any(test, feature = "test-winset"))]
pub(crate) mod winset_inject;

pub use jobs::WM_APP_DASH_JOBS;
#[cfg(test)]
pub(crate) use jobs::test_support as job_queue_test;
pub use theme_ipc::push_changed as push_theme_changed;

use crate::app;
use crate::links::DashboardTab;
use crate::win;
use pcdeck_core::modes::Engine;
use std::cell::{Cell, RefCell};
use std::path::PathBuf;
use std::sync::{Arc, Mutex, OnceLock};
use webview2_com::Microsoft::Web::WebView2::Win32::{
    COREWEBVIEW2_MOVE_FOCUS_REASON_PROGRAMMATIC, ICoreWebView2, ICoreWebView2Controller, ICoreWebView2Environment,
};
use windows::Win32::Foundation::{HINSTANCE, HWND, LPARAM, LRESULT, RECT, WPARAM};
use windows::Win32::System::Com::{COINIT_APARTMENTTHREADED, CoInitializeEx};
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::UI::HiDpi::GetDpiForWindow;
use windows::Win32::UI::WindowsAndMessaging::{
    CS_HREDRAW, CS_VREDRAW, CW_USEDEFAULT, CreateWindowExW, DefWindowProcW, DestroyWindow, GetClientRect, IDC_ARROW, IsIconic,
    LoadCursorW, MINMAXINFO, RegisterClassW, SIZE_MINIMIZED, SW_RESTORE, SWP_NOACTIVATE, SWP_NOZORDER, SetForegroundWindow, SetWindowPos,
    SetWindowTextW, ShowWindow, WINDOW_EX_STYLE, WM_DESTROY, WM_DPICHANGED, WM_GETMINMAXINFO, WM_SETFOCUS, WM_SIZE, WNDCLASSW,
    WS_OVERLAPPEDWINDOW, WS_VISIBLE,
};
use windows::core::{PCWSTR, w};

const CLASS: PCWSTR = w!("pcdeck-dashboard");
/// 처음 크기 (DIP)
const WIDTH_DIP: f64 = 980.0;
const HEIGHT_DIP: f64 = 680.0;
/// 줄일 수 있는 최소 크기 (DIP) — 이보다 작으면 화면이 깨진다
const MIN_WIDTH_DIP: i32 = 640;
const MIN_HEIGHT_DIP: i32 = 480;

/// 열려 있는 대시보드 하나의 상태.
pub(super) struct Dash {
    pub hwnd: HWND,
    pub generation: u64,
    pub env: Option<ICoreWebView2Environment>,
    pub controller: Option<ICoreWebView2Controller>,
    pub webview: Option<ICoreWebView2>,
    /// `overview.subscribe` 를 받았는가 (그러면 개요가 바뀔 때마다 푸시한다)
    pub subscribed: bool,
    /// 페이지가 처음 불러진 뒤인가 (그 전에는 푸시를 보내도 받을 곳이 없다)
    pub page_ready: bool,
    /// 페이지가 준비되기 전에 들어온 "이 탭을 보여라" 요청 중 마지막 것 — 준비되면 한 번 보낸다(그 전의 푸시는 받을 곳이 없어 사라진다)
    pub pending_tab: Option<&'static str>,
}

impl Dash {
    /// 이미 열린 창에 탭 요청이 왔다. 반환 = 지금 바로 푸시할 탭(페이지 준비 전이면 `None` — 마지막 요청만 남겨 둔다).
    fn request_tab(&mut self, tab: &'static str) -> Option<&'static str> {
        if self.page_ready {
            return Some(tab);
        }
        self.pending_tab = Some(tab);
        None
    }

    /// 페이지가 불러졌다(`NavigationCompleted`). 반환 = 준비 전에 남겨 둔 탭(한 번만 꺼낸다).
    pub(super) fn mark_page_ready(&mut self) -> Option<&'static str> {
        self.page_ready = true;
        self.pending_tab.take()
    }
}

/// 창 크기 메시지(`WM_SIZE`)에서 웹뷰에 할 일. `[문서 대조]` learn.microsoft.com ICoreWebView2Controller::put_IsVisible —
/// "자식 창인 WebView2 는 최상위 창의 최소화·복원 메시지를 받지 못한다. 성능을 위해 앱 창이 최소화되면 IsVisible 을 FALSE,
/// 복원되면 TRUE 로 — WM_SIZE 의 SIZE_MINIMIZED·SIZE_RESTORED 로" (숨은 페이지는 Chromium 이 작업을 줄이고 캐시를 비운다).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum SizeAction {
    /// 최소화됨 — 보이지 않게(크기는 0×0 이라 건드리지 않는다)
    Hide,
    /// 그 밖(복원·최대화·크기 바꿈) — 보이게 하고 창 안쪽 크기에 맞춘다
    ShowAndFit,
}

fn size_action(wparam: usize) -> SizeAction {
    if wparam == SIZE_MINIMIZED as usize { SizeAction::Hide } else { SizeAction::ShowAndFit }
}

thread_local! {
    static DASH: RefCell<Option<Dash>> = const { RefCell::new(None) };
    static GENERATION: Cell<u64> = const { Cell::new(0) };
    static CLASS_READY: Cell<bool> = const { Cell::new(false) };
}

/// 데이터 폴더. WebView2 사용자 데이터 폴더는 이 아래 `webview2` (시험 때는 `PCDECK_HOME` 안).
static ROOT: OnceLock<PathBuf> = OnceLock::new();

/// 시작할 때 한 번 (app.rs `run`).
pub fn init(data_root: PathBuf) {
    let _ = ROOT.set(data_root);
}

pub(super) fn with_dash<R>(f: impl FnOnce(&mut Dash) -> R) -> Option<R> {
    DASH.with(|d| d.borrow_mut().as_mut().map(f))
}

pub(super) fn current_hwnd(generation: u64) -> Option<HWND> {
    DASH.with(|d| d.borrow().as_ref().filter(|x| x.generation == generation).map(|x| x.hwnd))
}

/// `host::AppHost` 가 `overview.subscribe` 를 받았을 때.
pub(super) fn set_subscribed() {
    with_dash(|d| d.subscribed = true);
}

fn register_class(hinst: HINSTANCE) -> bool {
    if CLASS_READY.with(Cell::get) {
        return true;
    }
    let wc = WNDCLASSW {
        style: CS_HREDRAW | CS_VREDRAW,
        lpfnWndProc: Some(wndproc),
        hInstance: hinst,
        hCursor: unsafe { LoadCursorW(None, IDC_ARROW) }.unwrap_or_default(),
        lpszClassName: CLASS,
        ..Default::default()
    };
    let ok = unsafe { RegisterClassW(&wc) } != 0;
    CLASS_READY.with(|c| c.set(ok));
    ok
}

/// 모드 엔진 — 앱이 시작할 때 한 번 나눠 준다(`set_mode_engine`). 복구 대기·진행 중 실행 같은 엔진 안의 상태가
/// 패널과 대시보드에서 같은 것으로 보이려면 한 엔진을 나눠 써야 한다. 나눠 주지 않았으면(안전 모드·엔진 시작 실패)
/// 대시보드의 모드 명령은 거부된다 — 대시보드가 자기 엔진을 만들지 않는다(R2-T3c, `host::AppHost::mode_engine`).
static MODE_ENGINE: Mutex<Option<Arc<Engine>>> = Mutex::new(None);

fn engine_slot() -> std::sync::MutexGuard<'static, Option<Arc<Engine>>> {
    MODE_ENGINE.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
}

/// 앱이 가진 모드 엔진을 대시보드와 나눈다 (시작 때 한 번, 엔진을 만든 직후 — `modes_ui::worker::start`).
pub fn set_mode_engine(engine: Arc<Engine>) {
    *engine_slot() = Some(engine);
}

pub(super) fn shared_mode_engine() -> Option<Arc<Engine>> {
    engine_slot().clone()
}

/// 대시보드를 연다. 이미 열려 있으면 앞으로 가져오고 그 탭을 보여 준다. **앱 상태를 빌리지 않은 채로 부른다.**
pub fn open(tab: DashboardTab) {
    open_named(tab.as_str());
}

/// 탭 이름으로 연다. 모르는 이름은 홈. (`DashboardTab` 에 아직 없는 탭 — 예: `modes` — 도 여기로 열 수 있다.)
pub fn open_named(name: &str) {
    let tab = policy::normalize_tab(name);
    if let Some(hwnd) = DASH.with(|d| d.borrow().as_ref().map(|x| x.hwnd)) {
        bring_to_front(hwnd);
        // 페이지가 아직 준비되지 않았으면 푸시가 사라지므로 남겨 두었다가 `NavigationCompleted` 에서 보낸다
        match with_dash(|d| d.request_tab(tab)).flatten() {
            Some(now) => {
                push_navigate(now);
                app::log(&format!("dashboard-open ignored (already open) → front, tab={now}"));
            }
            None => app::log(&format!("dashboard-open queued (page loading) → front, tab={tab}")),
        }
        return;
    }
    let Some(root) = ROOT.get() else {
        app::log("dashboard-open-failed data folder is not set");
        return;
    };
    // WebView2 는 STA 가 필요하다. 이미 같은 방식으로 초기화돼 있으면 S_FALSE — 닫을 때 CoUninitialize 는 하지 않는다
    // (아직 풀리지 않은 COM 참조가 있을 수 있다. 프로세스 수명 동안 한 번만 켠다).
    let hr = unsafe { CoInitializeEx(None, COINIT_APARTMENTTHREADED) };
    if hr.is_err() {
        app::log(&format!("dashboard-open-failed CoInitializeEx 0x{:08x}", hr.0 as u32));
        return;
    }
    let hinst: HINSTANCE = match unsafe { GetModuleHandleW(None) } {
        Ok(h) => h.into(),
        Err(e) => {
            app::log(&format!("dashboard-open-failed GetModuleHandleW {e}"));
            return;
        }
    };
    if !register_class(hinst) {
        app::log(&format!("dashboard-open-failed RegisterClassW {}", win::last_error()));
        return;
    }
    let generation = GENERATION.with(|g| {
        g.set(g.get() + 1);
        g.get()
    });
    let scale = f64::from(win::monitor_dpi(win::primary_monitor())) / 96.0;
    let (width, height) = ((WIDTH_DIP * scale).round() as i32, (HEIGHT_DIP * scale).round() as i32);
    // 창 제목은 지금 언어로 — 열려 있는 동안 언어가 바뀌면 `on_language_changed` 가 고친다(SPEC-R13 D-4)
    let title = win::wide(crate::ui_text::text("dash.shell.title"));
    let created = unsafe {
        CreateWindowExW(
            WINDOW_EX_STYLE(0),
            CLASS,
            PCWSTR(title.as_ptr()),
            WS_OVERLAPPEDWINDOW | WS_VISIBLE,
            CW_USEDEFAULT,
            CW_USEDEFAULT,
            width,
            height,
            None,
            None,
            Some(hinst),
            None,
        )
    };
    let hwnd = match created {
        Ok(h) => h,
        Err(e) => {
            app::log(&format!("dashboard-open-failed CreateWindowExW {e}"));
            return;
        }
    };
    DASH.with(|d| {
        *d.borrow_mut() =
            Some(Dash {
                hwnd,
                generation,
                env: None,
                controller: None,
                webview: None,
                subscribed: false,
                page_ready: false,
                pending_tab: None,
            });
    });
    // 캡처 제외는 설정을 따른다 (F-01.14). 상태를 못 읽으면 켜는 쪽(기본값 F-D13).
    let aff = app::capture_exclude_for_new_window(hwnd);
    app::set_dashboard_open(true);
    // 열려 있는 동안 연결 기기 상태를 30초마다(사양 §11) — 서비스 호출은 짧은 스레드가 한다(화면 스레드 대기 없음,
    // 자리 잠금은 꺼낼 때만 — R5-T7c)
    peers_job::dashboard_opened();
    app::log(&format!(
        "dashboard-open generation={generation} hwnd=0x{:x} tab={} {} {}",
        win::raw(hwnd),
        tab,
        win::describe_styles(hwnd),
        aff.describe()
    ));
    bring_to_front(hwnd);
    webview::start(hwnd, generation, root, tab);
}

fn bring_to_front(hwnd: HWND) {
    unsafe {
        if IsIconic(hwnd).as_bool() {
            let _ = ShowWindow(hwnd, SW_RESTORE);
        }
        let _ = SetForegroundWindow(hwnd);
    }
}

/// 이미 열려 있는 페이지에 "이 탭을 보여라" 를 보낸다.
pub(super) fn push_navigate(tab: &str) {
    use pcdeck_core::json::{self, Value};
    let text = json::to_string(&Value::object([
        ("event", Value::from("navigate")),
        ("data", Value::object([("tab", Value::from(tab))])),
    ]));
    webview::post_to_page(&text);
}

/// 닫는다 (창 파괴 -> `WM_DESTROY` 에서 웹뷰 해제). 열려 있지 않으면 아무 일 없음.
pub fn close() {
    let hwnd = DASH.with(|d| d.borrow().as_ref().map(|x| x.hwnd));
    match hwnd {
        Some(h) => unsafe {
            if let Err(e) = DestroyWindow(h) {
                app::log(&format!("dashboard-destroy-failed {e}"));
            }
        },
        None => app::log("dashboard-close ignored (not open)"),
    }
}

/// 화면 언어가 바뀌었을 때(`app::language::on_language_changed` — 주 창의 `WM_APP_LANGUAGE`) 열려 있는 대시보드 창의 제목을 새 언어로 바꾼다.
/// 페이지 안의 글자는 페이지가 스스로 다시 그린다(`i18n.table` 을 다시 읽음). 창이 없으면 아무 일 없음. 앱 상태를 빌리지 않은 채로 부른다.
pub fn on_language_changed() {
    let Some(hwnd) = DASH.with(|d| d.borrow().as_ref().map(|x| x.hwnd)) else { return };
    let title = win::wide(crate::ui_text::text("dash.shell.title"));
    unsafe {
        let _ = SetWindowTextW(hwnd, PCWSTR(title.as_ptr()));
    }
}

/// 설정 `capture_exclude` 가 바뀌었을 때 열려 있는 대시보드 창에도 적용한다 (`app::apply_settings`).
pub fn apply_capture_exclude(want: bool) {
    if let Some(hwnd) = DASH.with(|d| d.borrow().as_ref().map(|x| x.hwnd)) {
        let aff = win::apply_capture_exclude(hwnd, want);
        app::log(&format!("capture-exclude window=dashboard {} effective={}", aff.describe(), aff.effective()));
    }
}

/// "도구 → 이 PC 정보" 화면이 보이기 시작·끝날 때(R12-T6 `dashboard.capture_view`, M-7 ①). 반환 = 다시 읽은 표시 선호가 캡처 제외인가.
/// - 보이는 동안(`sensitive`) 설정이 켜져 있으면 제외를 다시 걸고 확인한다. 설정이 꺼져 있으면 창을 건드리지 않는다.
/// - 다른 화면으로 가면 설정이 정한 상태로 되돌린다(F-01.14 — 켜져 있으면 대시보드 창 전체가 계속 제외, `apply_capture_exclude` 와 같은 값).
///
/// 창이 없으면 `false`. 앱 상태를 빌리지 않은 채로 부른다(`SetWindowDisplayAffinity` 는 창 메시지를 보내지 않지만 규칙대로).
pub(super) fn capture_view_apply(sensitive: bool, wanted: bool) -> bool {
    let Some(hwnd) = DASH.with(|d| d.borrow().as_ref().map(|x| x.hwnd)) else { return false };
    if sensitive && !wanted {
        return win::affinity_readback(hwnd) == Some(win::AFFINITY_EXCLUDE);
    }
    let aff = win::apply_capture_exclude(hwnd, wanted);
    app::log(&format!("capture-exclude window=dashboard view={} {} effective={}", if sensitive { "pcinfo" } else { "other" }, aff.describe(), aff.effective()));
    aff.excluded()
}

/// 새 개요가 도착했을 때 (`app::on_feed`) — 구독 중이면 페이지에 푸시한다.
pub fn on_overview() {
    let subscribed = with_dash(|d| d.subscribed && d.page_ready).unwrap_or(false);
    if !subscribed {
        return;
    }
    let Some(Some(o)) = app::with(|a| a.latest.as_ref().map(|u| u.overview.clone())) else { return };
    webview::post_to_page(&pcdeck_core::ipc::Push::Overview(o).to_json());
}

/// 시험 하네스 명령 `dashboard <rest>` (시험 모드의 제어 파일에서만 온다 — 운영 모드에는 제어 파일이 없다).
/// `open [home|modes|optimize|tools|storage|devices|settings|diagnostics]` · `close` · `eval <자바스크립트>` (결과를 events.log 에 남긴다) ·
/// `history-save-path <파일>`(R7 S7 — CSV 내보내기가 대화상자 대신 그 경로를 쓴다, 빈 값 = 해제. R6 S2: 요약 저장도 같은 경로를 쓴다).
pub fn test_command(rest: &str) {
    let rest = rest.trim();
    let (head, tail) = rest.split_once(' ').map_or((rest, ""), |(h, t)| (h, t.trim()));
    match head {
        "" | "open" => match tail {
            "settings" => open(DashboardTab::Settings),
            "diagnostics" => open(DashboardTab::Diagnostics),
            // `DashboardTab` 에 없는 탭(links.rs 는 패널·막대 쪽 몫)은 이름으로 연다
            "modes" => open_named("modes"),
            "optimize" => open_named("optimize"),
            "storage" => open(DashboardTab::Storage),
            "devices" => open_named("devices"),
            "tools" => open_named("tools"),
            _ => open(DashboardTab::Home),
        },
        "close" => close(),
        "eval" => webview::eval(tail),
        // R7 S7: CSV 내보내기가 저장 대화상자 대신 이 경로를 쓴다(시험 모드 데이터 폴더일 때만 — `history_job::test_override_applies`)
        "history-save-path" => history_job::set_test_save_path(tail),
        _ => app::log("command-error dashboard open [tab]|close|eval <js>|history-save-path <file>"),
    }
}

unsafe extern "system" fn wndproc(hwnd: HWND, msg: u32, wparam: WPARAM, lparam: LPARAM) -> LRESULT {
    match msg {
        WM_SIZE => {
            let controller = DASH.with(|d| d.borrow().as_ref().and_then(|x| x.controller.clone()));
            if let Some(c) = controller {
                // 최소화 중에는 페이지를 숨겨 5초·1초 갱신과 개요 그리기가 멈추게 한다(`size_action` 문서 대조)
                match size_action(wparam.0) {
                    SizeAction::Hide => {
                        let _ = unsafe { c.SetIsVisible(false) };
                    }
                    SizeAction::ShowAndFit => {
                        let _ = unsafe { c.SetIsVisible(true) };
                        let mut rc = RECT::default();
                        let _ = unsafe { GetClientRect(hwnd, &mut rc) };
                        let _ = unsafe { c.SetBounds(rc) };
                    }
                }
            }
            LRESULT(0)
        }
        jobs::WM_DASH_REPLY => {
            // 작업 스레드가 낸 모드 명령 응답을 웹뷰를 만든 이 스레드에서 페이지로 보낸다
            let generation = deliver_job_replies();
            // 나의 기록 CSV(R7 S7): 맡겨 둔 내보내기가 있으면 웹 메시지 처리 밖인 여기서 표준 저장 대화상자를 연다(WebView2 재진입 금지 —
            // `history_job.rs` 머리말). 맡긴 것이 없으면 아무 일 없음. 위에서 빌린 `DASH` 는 이미 놓았다
            history_job::on_save_dialog(generation);
            LRESULT(0)
        }
        WM_SETFOCUS => {
            // 키보드 초점을 웹 페이지로 넘긴다 (안 하면 창은 포커스를 받아도 페이지가 키를 못 받는다)
            let controller = DASH.with(|d| d.borrow().as_ref().and_then(|x| x.controller.clone()));
            if let Some(c) = controller {
                let _ = unsafe { c.MoveFocus(COREWEBVIEW2_MOVE_FOCUS_REASON_PROGRAMMATIC) };
            }
            LRESULT(0)
        }
        WM_GETMINMAXINFO => {
            let dpi = unsafe { GetDpiForWindow(hwnd) }.max(96);
            let info = lparam.0 as *mut MINMAXINFO;
            if !info.is_null() {
                let scale = |v: i32| (i64::from(v) * i64::from(dpi) / 96) as i32;
                unsafe {
                    (*info).ptMinTrackSize.x = scale(MIN_WIDTH_DIP);
                    (*info).ptMinTrackSize.y = scale(MIN_HEIGHT_DIP);
                }
            }
            LRESULT(0)
        }
        WM_DPICHANGED => {
            // 모니터가 바뀌어 배율이 달라졌다: 운영체제가 제안한 사각형으로 옮긴다 (WebView2 는 배율을 스스로 따른다)
            let r = lparam.0 as *const RECT;
            if !r.is_null() {
                let rc = unsafe { *r };
                let _ = unsafe {
                    SetWindowPos(hwnd, None, rc.left, rc.top, rc.right - rc.left, rc.bottom - rc.top, SWP_NOZORDER | SWP_NOACTIVATE)
                };
            }
            LRESULT(0)
        }
        WM_DESTROY => {
            teardown();
            LRESULT(0)
        }
        _ => unsafe { DefWindowProcW(hwnd, msg, wparam, lparam) },
    }
}

/// 작업 응답 대기열을 비운다(화면 스레드, 앱 상태 빌림 밖): 지금 창 세대의 응답은 페이지로, 나머지는 지우고 버린다. 그리고
/// Claude 연결 기록을 DB 에 쓰고, 모드 목록이 바뀌었으면 막대·패널·트레이·트리거 감시가 다시 읽게 한다. 반환 = 지금 창 세대.
fn deliver_job_replies() -> Option<u64> {
    deliver_job_replies_with(crate::links::modes_changed_elsewhere)
}

/// [`deliver_job_replies`] 본체 — 모드 목록이 바뀌었을 때 할 일(`on_presets_changed`)을 받는다(시험이 그 길을 지나는지 센다).
fn deliver_job_replies_with(on_presets_changed: impl FnOnce()) -> Option<u64> {
    let generation = DASH.with(|d| d.borrow().as_ref().map(|x| x.generation));
    let (texts, presets_changed) = jobs::drain_for(generation);
    for mut text in texts {
        webview::post_to_page(&text);
        // 보낸 응답 문자열을 지운다(코드가 든 응답일 수 있다 — R5-T8b, T8 발견 1).
        pcdeck_core::peers::crypto::wipe_string(&mut text);
    }
    // Claude 연결·해제가 끝났다면 그 기록(`claude_hook_config`)을 DB 에(앱 상태는 이 스레드에서만 쓴다)
    claude_job::flush_events();
    if presets_changed {
        // 대시보드에서 저장·삭제했다 — 막대·패널·트레이·트리거 감시가 새 목록을 읽는다(앱 상태 빌림 밖)
        on_presets_changed();
    }
    generation
}

/// 주 창의 [`WM_APP_DASH_JOBS`]: 대시보드 창이 닫혀(또는 닫히는 중이라) 받을 곳이 없던 작업 응답을 정리한다
/// (주 창 처리기는 앱 상태가 빌려져 있으면 다시 게시하므로 여기서는 빌림 밖이다).
pub fn on_orphan_job_replies() {
    deliver_job_replies();
}

/// 창이 파괴될 때: 상태를 먼저 꺼내고(재진입 방지) 컨트롤러를 닫은 뒤 환경·웹뷰 참조를 놓는다.
/// `ICoreWebView2Controller::Close` 는 웹뷰와 그 밑의 브라우저 인스턴스를 정리한다 — 참조를 모두 놓아야 프로세스가 끝난다.
fn teardown() {
    teardown_to(app::main_hwnd());
}

/// [`teardown`] 본체 — 대기열 정리 신호를 받을 주 창(`main`)을 받는다(시험은 메시지 전용 창을 넣는다).
fn teardown_to(main: HWND) {
    // 창이 없어지면 아직 처리되지 않은 `WM_DASH_REPLY` 도 사라진다 — 대기열 정리는 주 창에 맡긴다(여기는 WM_DESTROY 안이라
    // 앱 상태가 빌려져 있을 수 있어 막대 갱신을 바로 부르지 않는다). 상태가 이미 비었어도 보낸다(정리는 몇 번 해도 같다).
    jobs::post_settle_to(main);
    let taken = DASH.with(|d| d.borrow_mut().take());
    let Some(mut dash) = taken else { return };
    // 저장 대화상자를 기다리던 나의 기록 내보내기는 버린다(응답을 받을 페이지가 없다 — R7 S7)
    history_job::forget();
    // 보관해 둔 요약 미리보기도 비운다(다시 열면 새로 만든다 — R6 S2)
    summary_job::forget();
    update_job::forget();
    drop(dash.webview.take());
    let closed = dash.controller.take().map(|c| unsafe { c.Close() }.is_ok());
    drop(dash.env.take());
    app::set_dashboard_open(false);
    peers_job::dashboard_closed();
    app::log(&format!("dashboard-closed generation={} controller_close_ok={closed:?}", dash.generation));
}

#[cfg(test)]
mod tests {
    use super::*;

    fn dash() -> Dash {
        Dash {
            hwnd: HWND::default(),
            generation: 1,
            env: None,
            controller: None,
            webview: None,
            subscribed: false,
            page_ready: false,
            pending_tab: None,
        }
    }

    #[test]
    fn tab_requests_before_the_page_is_ready_keep_only_the_last_and_are_sent_once() {
        let mut d = dash();
        assert_eq!(d.request_tab("settings"), None, "준비 전에는 푸시하지 않는다(받을 곳이 없다)");
        assert_eq!(d.request_tab("modes"), None);
        assert_eq!(d.mark_page_ready(), Some("modes"), "준비되면 마지막 요청 하나");
        assert_eq!(d.mark_page_ready(), None, "한 번만 꺼낸다");
        assert_eq!(d.request_tab("home"), Some("home"), "준비 뒤에는 바로 푸시");
        assert_eq!(d.pending_tab, None);
    }

    #[test]
    fn with_no_dashboard_window_the_queue_is_wiped_and_a_finished_save_refreshes_the_modes() {
        let _g = jobs::test_support::lock();
        jobs::test_support::clear();
        DASH.with(|d| *d.borrow_mut() = None);
        // 창이 닫힌 뒤 끝난 저장(모드 목록 바뀜)과 코드가 든 응답
        jobs::test_support::push(3, "saved", true);
        jobs::test_support::push(3, "{\"code\":\"123456\"}", false);
        let mut refreshed = 0;
        assert_eq!(deliver_job_replies_with(|| refreshed += 1), None, "창이 없다");
        assert_eq!(refreshed, 1, "막대·패널·트레이가 새 모드 목록을 읽는다");
        assert_eq!(jobs::test_support::queued(), 0, "대기열에 남기지 않는다");
        jobs::test_support::push(3, "listed", false);
        assert_eq!(deliver_job_replies_with(|| refreshed += 1), None);
        assert_eq!(refreshed, 1, "바뀐 것이 없으면 다시 읽지 않는다");
    }

    #[test]
    fn destroying_the_dashboard_window_asks_the_main_window_to_settle_the_queue() {
        let main = jobs::test_support::MessageWindow::new();
        DASH.with(|d| *d.borrow_mut() = None); // 창 상태가 없어도(이미 꺼냈어도) 보낸다 — 다른 정리 함수는 부르지 않는다
        teardown_to(main.0);
        assert!(main.take_posted(jobs::WM_APP_DASH_JOBS), "대기 중이던 WM_DASH_REPLY 가 창과 함께 사라져도 주 창이 정리한다");
        assert!(!main.take_posted(jobs::WM_APP_DASH_JOBS), "한 번만");
    }

    #[test]
    fn minimizing_hides_the_webview_and_anything_else_shows_and_fits_it() {
        use windows::Win32::UI::WindowsAndMessaging::{SIZE_MAXIMIZED, SIZE_RESTORED};
        assert_eq!(size_action(SIZE_MINIMIZED as usize), SizeAction::Hide);
        assert_eq!(size_action(SIZE_RESTORED as usize), SizeAction::ShowAndFit);
        assert_eq!(size_action(SIZE_MAXIMIZED as usize), SizeAction::ShowAndFit);
    }
}
