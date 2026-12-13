//! 주 창(`pcdeck-main`, 보이지 않음) — 앱 메시지 번호, 창 클래스, 창 프로시저의 메시지 분기, 0.5초 틱.
//!
//! 트레이 콜백·전역 단축키·공급원 깨우기·설정 알림·단일 인스턴스 신호·`TaskbarCreated` 를 받는다.
//! 상태가 필요한 메시지가 빌림 중에 오면 다시 게시한다(`app.rs` 머리말 규칙 2).

use super::actions::{Action, GlitchSource, perform};
use super::safe_mode::mark_clean_exit;
use super::settings_apply::apply_settings;
use super::shutdown::quit;
use super::supplier::on_feed;
use super::test_control::run_command;
use super::tray_menu::on_tray;
use super::visibility::{check_fullscreen, close_panel};
use super::{APP, UiError, log, with};
use crate::dashboard::WM_APP_DASH_JOBS;
use crate::dashboard::update_job::WM_APP_UPDATE;
use crate::harness::Control;
use crate::hotkey::HotkeyId;
use crate::notify::flow::on_bubble_action;
use crate::tray::Tray;
use crate::{instance, win};
use std::sync::atomic::{AtomicU32, Ordering};
use windows::Win32::Foundation::{HINSTANCE, HWND, LPARAM, LRESULT, WPARAM};
use windows::Win32::UI::WindowsAndMessaging::{
    DefWindowProcW, PostMessageW, PostQuitMessage, RegisterClassW, WM_APP, WM_CLOSE, WM_DESTROY, WM_ENDSESSION, WM_HOTKEY,
    WM_POWERBROADCAST, WM_QUERYENDSESSION, WM_SETTINGCHANGE, WM_SYSCOLORCHANGE, WM_THEMECHANGED, WM_TIMECHANGE, WM_TIMER, WNDCLASSW,
};
use windows::core::PCWSTR;

pub const WM_APP_FEED: u32 = WM_APP + 1;
pub const WM_APP_TRAY: u32 = WM_APP + 2;
pub const WM_APP_SETTINGS: u32 = WM_APP + 3;
/// 막대 다시 배치 (wParam = DPI, 0 이면 모니터 DPI)
pub const WM_APP_RELAYOUT: u32 = WM_APP + 4;
/// 패널 닫기 (wParam: 0 = 기타, 1 = 포인터가 1.5초 밖)
pub const WM_APP_CLOSE_PANEL: u32 = WM_APP + 5;
/// 알림 말풍선 동작 (wParam = `notify::ACT_*`)
pub const WM_APP_BUBBLE: u32 = WM_APP + 6;
/// 작업 모드 작업 스레드가 요청을 끝냄 (`modes_ui::worker::on_done`)
pub const WM_APP_MODE: u32 = WM_APP + 7;
/// 작업 모드 카드 버튼·시간 초과 (wParam = 종류 << 8 | 버튼 번호, `modes_ui::card`)
pub const WM_APP_MODE_UI: u32 = WM_APP + 8;
/// 위젯 동작 (wParam = `widgets_ui::ACT_*` — 메모 입력 칸 Enter)
pub const WM_APP_WIDGET: u32 = WM_APP + 9;
/// 저장공간 엔진이 작업을 끝냈거나 사건(새 알림 행)을 쌓음 (`app::storage::on_message`, R3-T4)
pub const WM_APP_STORAGE: u32 = WM_APP + 10;
/// Claude 세션 행이 바뀜(수신·폴링 스레드, wParam = `claude_ui::MSG_CHANGED`) 또는 Claude 카드 버튼(`MSG_CARD_BASE | 번호`) — R4-T4a
pub const WM_APP_CLAUDE: u32 = WM_APP + 11;
/// 음악 세션 값이 바뀜 (코어 `media` 작업 스레드 → `media_ui::notify`, 합침) — R7-S2
pub const WM_APP_MEDIA: u32 = WM_APP + 12;
/// 구글 캘린더 오늘 일정·상태가 바뀜 (코어 `calendar` 작업 스레드 → `calendar_ui::notify`, 합침) — R7 S4
pub const WM_APP_CALENDAR: u32 = WM_APP + 13;
// 업데이트 상태가 바뀜·종료 요청 — `dashboard::update_job::WM_APP_UPDATE`(= WM_APP + 14, 코어 작업 스레드 → `update_job::notify`, 합침) — R6 S6
/// 화면 언어가 바뀜 → 네이티브 창 전부 다시 그리기 (`app::language`, SPEC-R13 D-4)
pub const WM_APP_LANGUAGE: u32 = WM_APP + 15;
/// 화면 테마를 다시 정하라 → 바뀌었으면 네이티브 창 전부 다시 그리기 (`app::theme_switch`, SPEC-R13 D-8)
pub const WM_APP_THEME: u32 = WM_APP + 16;
// 대시보드 창이 받지 못한 작업 응답 정리 — `dashboard::WM_APP_DASH_JOBS`(= WM_APP + 17, 대시보드 작업 스레드·창 파괴 → `dashboard::on_orphan_job_replies`)
/// winuser.h `PBT_APMRESUMEAUTOMATIC`·`PBT_APMRESUMESUSPEND` — 절전에서 깨어남(`WM_POWERBROADCAST` 의 wParam)
const PBT_APMRESUMEAUTOMATIC: usize = 0x12;
const PBT_APMRESUMESUSPEND: usize = 0x7;

pub(super) const MAIN_TICK: usize = 1;
pub(super) const TICK_MS: u32 = 500;
/// `--test-crash` (AC-04 시험 전용) 타이머
pub(super) const TEST_CRASH_TIMER: usize = 2;
pub(super) const TEST_CRASH_AFTER_MS: u32 = 1_000;
/// `--test-crash` 의 종료 코드 (시험이 이 값으로 의도한 종료인지 확인한다)
pub const TEST_CRASH_EXIT_CODE: i32 = 86;

/// 단일 인스턴스 신호 메시지 번호 (`run` 이 등록해 넣는다, 0 = 아직 없음)
pub(super) static MSG_SECOND: AtomicU32 = AtomicU32::new(0);
/// `TaskbarCreated` 메시지 번호 (탐색기가 다시 시작되면 트레이 아이콘을 다시 넣는다)
pub(super) static MSG_TASKBAR: AtomicU32 = AtomicU32::new(0);

pub(super) const MAIN_CLASS: PCWSTR = instance::MAIN_CLASS;

pub(super) fn register_main_class(hinst: HINSTANCE) -> Result<(), UiError> {
    let wc = WNDCLASSW { lpfnWndProc: Some(main_proc), hInstance: hinst, lpszClassName: MAIN_CLASS, ..Default::default() };
    if unsafe { RegisterClassW(&wc) } == 0 {
        return Err(UiError { stage: "RegisterClassW(main)", code: win::last_error() as i32 });
    }
    Ok(())
}

fn on_tick() {
    let n = with(|a| {
        a.ticks += 1;
        a.ticks
    })
    .unwrap_or(0);
    let commands = with(|a| a.control.as_mut().map(Control::poll).unwrap_or_default()).unwrap_or_default();
    for c in commands {
        run_command(&c);
    }
    if n % 2 == 0 {
        check_fullscreen();
    }
    if n % crate::modes_ui::triggers::POLL_EVERY_TICKS == 0 {
        crate::modes_ui::triggers::poll();
    }
    if n % super::storage::DUE_EVERY_TICKS == 0 {
        super::storage::on_tick();
    }
    super::drift::on_tick(); // 되돌려짐 점검(R13 T-C): 메모리 비교만, 때가 되면 그 일만 하는 스레드 하나
    crate::notify::peers::on_tick(); // 내 기기 알림(R5-T7b): 꺼내기 스레드 켜기 + 대기열 맨 앞 띄우기
}

unsafe extern "system" fn main_proc(hwnd: HWND, msg: u32, wparam: WPARAM, lparam: LPARAM) -> LRESULT {
    let busy = || APP.with(|c| c.try_borrow_mut().is_err());
    // 상태가 필요한 메시지가 빌림 중에 오면 다시 게시한다(머리말 규칙 2).
    let deferrable = matches!(
        msg,
        WM_APP_FEED
            | WM_APP_TRAY
            | WM_APP_SETTINGS
            | WM_APP_CLOSE_PANEL
            | WM_APP_BUBBLE
            | WM_APP_MODE
            | WM_APP_MODE_UI
            | WM_APP_WIDGET
            | WM_APP_STORAGE
            | WM_APP_CLAUDE
            | WM_APP_MEDIA
            | WM_APP_CALENDAR
            | WM_APP_UPDATE
            | WM_APP_LANGUAGE
            | WM_APP_THEME
            | WM_APP_DASH_JOBS
            | WM_HOTKEY
            | WM_CLOSE
    )
        || (msg != 0 && (msg == MSG_SECOND.load(Ordering::Relaxed) || msg == MSG_TASKBAR.load(Ordering::Relaxed)));
    if deferrable && busy() {
        unsafe {
            let _ = PostMessageW(Some(hwnd), msg, wparam, lparam);
        }
        return LRESULT(0);
    }
    match msg {
        WM_APP_FEED => {
            on_feed();
            LRESULT(0)
        }
        WM_APP_TRAY => {
            on_tray(hwnd, lparam);
            LRESULT(0)
        }
        WM_APP_SETTINGS => {
            apply_settings("notified");
            LRESULT(0)
        }
        WM_APP_CLOSE_PANEL => {
            close_panel(if wparam.0 == 1 { "pointer_left_1500ms" } else { "request" });
            LRESULT(0)
        }
        WM_HOTKEY => {
            match HotkeyId::from_wparam(wparam.0) {
                Some(HotkeyId::Glitch) => perform(Action::Glitch(GlitchSource::Hotkey)),
                Some(HotkeyId::ToggleBar) => perform(Action::ToggleBarHidden),
                None => {}
            }
            LRESULT(0)
        }
        WM_APP_BUBBLE => {
            on_bubble_action(wparam.0);
            LRESULT(0)
        }
        WM_APP_MODE => {
            crate::modes_ui::worker::on_done();
            LRESULT(0)
        }
        WM_APP_MODE_UI => {
            crate::modes_ui::flow::on_card_message(wparam.0);
            LRESULT(0)
        }
        WM_APP_WIDGET => {
            crate::widgets_ui::on_app_message(wparam.0);
            LRESULT(0)
        }
        WM_APP_STORAGE => {
            super::storage::on_message();
            LRESULT(0)
        }
        WM_APP_CLAUDE => {
            crate::claude_ui::on_message(wparam.0);
            LRESULT(0)
        }
        WM_APP_MEDIA => {
            crate::media_ui::on_message();
            LRESULT(0)
        }
        WM_APP_CALENDAR => {
            crate::calendar_ui::on_message();
            LRESULT(0)
        }
        WM_APP_UPDATE => {
            crate::dashboard::update_job::on_message(wparam.0);
            LRESULT(0)
        }
        WM_APP_LANGUAGE => {
            super::language::on_language_changed();
            LRESULT(0)
        }
        WM_APP_THEME => {
            super::theme_switch::on_theme_message();
            LRESULT(0)
        }
        WM_APP_DASH_JOBS => {
            crate::dashboard::on_orphan_job_replies();
            LRESULT(0)
        }
        // SPEC-R13 D-8: Windows 고대비·앱 모드·시스템 색이 바뀌었을 수 있다 → 우리 메시지로 게시해 다시 판정(바뀌었을 때만 다시 그림).
        // `[문서 대조]` WM_SETTINGCHANGE: SystemParametersInfo 가 설정을 바꾸면 모든 최상위 창에 보낸다. lParam 은 바뀐 영역 이름 문자열
        // 포인터지만 "보통 어느 값이 바뀌었는지 알려 주지 않고, NULL 로 보내는 앱도 있다 — 받으면 쓰는 설정을 다시 읽으라" 고 문서가 적는다.
        // 그래서 lParam(`ImmersiveColorSet` 등 — 이 이름 자체는 공식 문서에 없음)을 읽지 않고(포인터 유효성을 보장받지 못함) 모든
        // WM_SETTINGCHANGE 에서 다시 읽는다 — 읽기는 값 두 개라 싸고, 판정이 같으면 아무것도 하지 않는다. WM_SYSCOLORCHANGE: 시스템 색이 바뀌면
        // 모든 최상위 창에 보낸다. WM_THEMECHANGED: 테마 변경 뒤 모든 창에 알린다. 셋 다 처리하면 0 — 기본 처리도 그대로 거친다
        // (주 창은 보이지 않는 최상위 창이라 기본 처리가 하는 일이 없다). 앱 상태를 빌리지 않는다(게시만).
        WM_SETTINGCHANGE | WM_SYSCOLORCHANGE | WM_THEMECHANGED => {
            super::theme_switch::notify_theme_check();
            unsafe { DefWindowProcW(hwnd, msg, wparam, lparam) }
        }
        // R7 S4 요구 8: 절전 해제 → 캘린더 `resumed()`(깬 직후 연결 실패는 1분 뒤 한 번 더), 시계·날짜 변경 → `nudge()`.
        // `[문서 대조]` WM_POWERBROADCAST: 최상위 창이 받고 TRUE 를 돌려준다, 재개 = PBT_APMRESUMEAUTOMATIC(늘)·PBT_APMRESUMESUSPEND(사용자 입력이
        // 있을 때 추가). WM_TIMECHANGE: 시스템 시간이 바뀌면 최상위 창 모두에 보낸다. 둘 다 앱 상태를 빌리지 않는다(캘린더 손잡이 잠금만).
        WM_POWERBROADCAST => {
            if wparam.0 == PBT_APMRESUMEAUTOMATIC || wparam.0 == PBT_APMRESUMESUSPEND {
                crate::calendar_ui::on_resume();
            }
            LRESULT(1)
        }
        WM_TIMECHANGE => {
            crate::calendar_ui::on_time_change();
            LRESULT(0)
        }
        WM_TIMER if wparam.0 == crate::agenda_ui::AGENDA_TIMER => {
            // 오늘 일정 다음 변화 시각 (한 번) — 빌림 중이면 바로 다시 게시
            if busy() {
                unsafe {
                    let _ = PostMessageW(Some(hwnd), msg, wparam, lparam);
                }
            } else {
                crate::agenda_ui::on_timer(hwnd);
            }
            LRESULT(0)
        }
        WM_TIMER if wparam.0 == crate::widgets_ui::WIDGET_TIMER => {
            // 위젯 깨우기는 상태를 빌린다 — 빌림 중이면 다음 기회(개요 5초·다시 건 타이머)에 맡기지 않고 바로 다시 게시
            if busy() {
                unsafe {
                    let _ = PostMessageW(Some(hwnd), msg, wparam, lparam);
                }
            } else {
                crate::widgets_ui::on_wake();
            }
            LRESULT(0)
        }
        WM_TIMER if wparam.0 == crate::modes_ui::flow::COUNTDOWN_TIMER => {
            crate::modes_ui::flow::on_countdown_tick();
            LRESULT(0)
        }
        WM_TIMER if wparam.0 == MAIN_TICK => {
            on_tick();
            LRESULT(0)
        }
        WM_TIMER if wparam.0 == TEST_CRASH_TIMER => {
            // AC-04 시험 전용(`--test-crash`, 시험 모드에서만 — main.rs 가 운영 모드에서 거부).
            // 정상 종료 경로(표식 지우기)를 거치지 않고 자기 프로세스를 끝낸다 = 다음 시작이 비정상 종료로 센다.
            log(&format!("test-crash exit_code={TEST_CRASH_EXIT_CODE} (intended abnormal exit - leaves the running marker)"));
            std::process::exit(TEST_CRASH_EXIT_CODE);
        }
        WM_QUERYENDSESSION => LRESULT(1),
        WM_ENDSESSION => {
            if wparam.0 != 0 {
                log("end-session");
                quit();
                // 이 메시지에서 돌아오면 곧 프로세스가 끝날 수 있다 — 정상 종료 표식을 지금 남긴다
                mark_clean_exit("end_session");
            }
            LRESULT(0)
        }
        // R6 S5(SPEC-R6 §2.3): 설치기·제거기가 보내는 닫기 요청 = 트레이 [끝내기] 와 같은 정상 종료(`Action::Quit` → `quit`).
        // 기본 처리(DefWindowProc → 주 창만 파괴)로 두면 막대·패널·AppBar·수집기 정리를 건너뛴다. 상태 빌림 중이면 위에서 다시 게시.
        WM_CLOSE => {
            log("wm-close → quit");
            perform(Action::Quit);
            LRESULT(0)
        }
        WM_DESTROY => {
            unsafe { PostQuitMessage(0) };
            LRESULT(0)
        }
        m if m != 0 && m == MSG_SECOND.load(Ordering::Relaxed) => {
            log("second-instance-signal -> show the bar");
            perform(Action::ShowBar);
            LRESULT(0)
        }
        m if m != 0 && m == MSG_TASKBAR.load(Ordering::Relaxed) => {
            let ok = with(|a| a.tray.as_mut().map(Tray::add)).flatten();
            log(&format!("taskbar-created tray_readded={ok:?}"));
            // 띠(R7 S6): 탐색기가 다시 시작되면 셸의 AppBar 목록이 새로 시작된다 — 우리 등록 표시를 버리고 다시 등록한다
            crate::bar::on_taskbar_created();
            LRESULT(0)
        }
        _ => unsafe { DefWindowProcW(hwnd, msg, wparam, lparam) },
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::dashboard::job_queue_test::{self as queue, MessageWindow};

    /// 주 창 자리에 메시지 전용 창을 두고 프로시저를 이 스레드에서 직접 부른다(앱 상태 없음 = 빌림 없음).
    fn settle(main: &MessageWindow) -> LRESULT {
        // SAFETY: 이 스레드가 만든 창 핸들과 매개변수 없는 우리 메시지다.
        unsafe { main_proc(main.0, WM_APP_DASH_JOBS, WPARAM(0), LPARAM(0)) }
    }

    #[test]
    fn the_dashboard_settle_message_empties_the_job_queue() {
        let _g = queue::lock();
        queue::clear();
        let main = MessageWindow::new();
        queue::push(5, "late", false); // 대시보드 창이 닫힌 뒤 끝난 작업의 응답
        assert_eq!(settle(&main), LRESULT(0));
        assert_eq!(queue::queued(), 0, "주 창이 대기열을 정리한다");
    }

    #[test]
    fn while_the_app_state_is_borrowed_the_settle_message_is_posted_again() {
        let _g = queue::lock();
        queue::clear();
        let main = MessageWindow::new();
        queue::push(5, "late", false);
        APP.with(|c| {
            let _held = c.borrow_mut(); // 다른 처리기가 앱 상태를 쥔 중
            assert_eq!(settle(&main), LRESULT(0));
        });
        assert!(main.take_posted(WM_APP_DASH_JOBS), "빌림 중에는 다시 게시한다");
        assert_eq!(queue::queued(), 1, "빌림 중에는 꺼내지 않는다");
        settle(&main);
        assert_eq!(queue::queued(), 0);
    }
}
