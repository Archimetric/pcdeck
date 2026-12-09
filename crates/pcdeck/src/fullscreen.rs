//! 전체 화면 양보 판정 (F-01.7, N-06).
//!
//! 근거(evidence, 공식 문서 대조 — S-10 #6 + 이 회차 재확인):
//! 1. `SHQueryUserNotificationState` (learn.microsoft.com shellapi `QUERY_USER_NOTIFICATION_STATE`):
//!    `QUNS_BUSY`(2) = 전체 화면 앱 **또는** 프레젠테이션 설정 — 둘을 가를 수 없다(S-10 U-23 답).
//!    `QUNS_RUNNING_D3D_FULL_SCREEN`(3) = Direct3D 독점 전체 화면. `QUNS_PRESENTATION_MODE`(4) = Windows
//!    프레젠테이션 설정(전체 화면이 아님).
//!    → 3 은 그대로 숨김 근거로 쓰고, 2 는 단독으로 쓰지 않는다(프레젠테이션 설정만 켜도 막대가 사라지는 오판 방지).
//! 2. 전경 창 사각형 비교: `GetForegroundWindow` → `GetWindowRect` 가 **막대가 있는 모니터의 전체 사각형**
//!    (`GetMonitorInfoW.rcMonitor`)을 덮으면 전체 화면. 브라우저 F11·영상 플레이어·대부분의 게임(창 모드
//!    테두리 없는 전체 화면)은 이 경로로 잡힌다.
//!
//! 오판 방지:
//! - 바탕 화면(`Progman`·`WorkerW`)·작업 표시줄(`Shell_TrayWnd`·`Shell_SecondaryTrayWnd`)·작업 보기/Alt+Tab
//!   (`XamlExplorerHostIslandWindow`·`MultitaskingViewFrame`·`ForegroundStaging`)·시작 메뉴 계열은 전체 화면이 아니다.
//! - 제목 표시줄이 있는 최대화 창(`IsZoomed` + `WS_CAPTION`)은 작업 표시줄 자동 숨기기일 때 모니터를 덮어도
//!   전체 화면이 아니다.
//! - 자기 창(막대·패널·주 창)은 제외.
//! - 다른 모니터의 전체 화면은 막대가 있는 모니터에 영향이 없으므로 숨기지 않는다.
//!
//! 띠(R7 S6): 위 판정 **또는** AppBar 의 `ABN_FULLSCREENAPP`(열림) — [`abn_step`]. "막대가 있는 모니터" = 고른 모니터(F-13.1).

use windows::Win32::Foundation::{HWND, RECT};
use windows::Win32::Graphics::Gdi::{HMONITOR, MONITOR_DEFAULTTONEAREST, MonitorFromWindow};
use windows::Win32::UI::Shell::SHQueryUserNotificationState;
use windows::Win32::UI::WindowsAndMessaging::{GetForegroundWindow, IsZoomed, WS_CAPTION};

pub const QUNS_RUNNING_D3D_FULL_SCREEN: i32 = 3;

/// 전체 화면으로 보지 않는 셸 창 클래스.
pub const SHELL_CLASSES: &[&str] = &[
    "Progman",
    "WorkerW",
    "Shell_TrayWnd",
    "Shell_SecondaryTrayWnd",
    "XamlExplorerHostIslandWindow",
    "MultitaskingViewFrame",
    "ForegroundStaging",
    "Windows.UI.Core.CoreWindow",
    "NotifyIconOverflowWindow",
    "TopLevelWindowForOverflowXamlIsland",
];

#[derive(Clone, Debug, PartialEq)]
pub struct Foreground {
    pub class: String,
    pub rect: RECT,
    pub same_monitor: bool,
    pub zoomed_with_caption: bool,
    pub own: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Decision {
    pub hide: bool,
    pub reason: &'static str,
}

fn covers(outer: &RECT, inner: &RECT) -> bool {
    outer.left <= inner.left && outer.top <= inner.top && outer.right >= inner.right && outer.bottom >= inner.bottom
}

/// 순수 판정. `quns` = SHQueryUserNotificationState 값(못 읽으면 None), `monitor` = 막대 모니터 전체 사각형.
pub fn decide(quns: Option<i32>, fg: Option<&Foreground>, monitor: &RECT) -> Decision {
    if quns == Some(QUNS_RUNNING_D3D_FULL_SCREEN) {
        return Decision { hide: true, reason: "quns_d3d_fullscreen" };
    }
    let Some(fg) = fg else { return Decision { hide: false, reason: "no_foreground" } };
    if fg.own {
        return Decision { hide: false, reason: "own_window" };
    }
    if SHELL_CLASSES.contains(&fg.class.as_str()) {
        return Decision { hide: false, reason: "shell_window" };
    }
    if !fg.same_monitor {
        return Decision { hide: false, reason: "other_monitor" };
    }
    if !covers(&fg.rect, monitor) {
        return Decision { hide: false, reason: "not_covering" };
    }
    if fg.zoomed_with_caption {
        return Decision { hide: false, reason: "maximized_with_caption" };
    }
    Decision { hide: true, reason: "foreground_covers_monitor" }
}

/// 띠(AppBar)의 `ABN_FULLSCREENAPP` 을 더한 판정 한 걸음 (R7 S6 — 03 F-14 `[R7 S6]`, A3 5 "띠 모양은 AppBar 의 전체 화면 통지").
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct AbnStep {
    /// 숨길까
    pub hide: bool,
    /// 알림 상태(열림을 받고 아직 안 풀림)
    pub abn: bool,
    /// 같은 모니터의 전경 창이 전체 화면이 아닌 채 이어진 판정 수
    pub streak: u8,
}

/// 알림 상태가 저절로 풀리는 연속 판정 수 (판정 1초마다 → 3초)
pub const ABN_CLEAR_AFTER: u8 = 3;

/// `abn` = 알림 상태, `probe_hide`·`reason` = [`decide`] 결과.
/// - 알림이 없으면 기존 판정 그대로.
/// - 알림은 모니터를 가리지 않으므로 전경 창이 **다른 모니터**에 있으면 알림만으로는 숨기지 않는다(상태는 둔다).
/// - 같은 모니터의 전경 창이 전체 화면이 아니면(`not_covering`·`maximized_with_caption`) 그동안은 숨기되 3번 이어지면 알림 상태를
///   푼다(끝남 알림을 놓친 경우의 탈출구 — 차단 래치 플레이북). 그 밖의 이유(전경 없음·셸 창·자기 창·전체 화면)면 숨기고 세기를 0 으로.
pub fn abn_step(abn: bool, streak: u8, probe_hide: bool, reason: &str) -> AbnStep {
    if !abn {
        return AbnStep { hide: probe_hide, abn: false, streak: 0 };
    }
    match reason {
        "other_monitor" => AbnStep { hide: probe_hide, abn: true, streak: 0 },
        "not_covering" | "maximized_with_caption" => {
            let s = streak.saturating_add(1);
            if s >= ABN_CLEAR_AFTER { AbnStep { hide: probe_hide, abn: false, streak: 0 } } else { AbnStep { hide: true, abn: true, streak: s } }
        }
        _ => AbnStep { hide: true, abn: true, streak: 0 },
    }
}

/// 지금 상태를 읽어 판정한다. 반환: (판정, quns 값, 전경 창 클래스 — 기록용).
/// `fg_override` = 시험 모드 전용(`fgoverride <hwnd>` 명령): 전경 창 대신 그 창을 본다 — 시험이 사용자의 전경 창을 빼앗지 않고
/// 실제 전체 화면 창으로 숨김·복귀 경로를 돌리기 위해서다. 그 창이 사라지면 전경 없음으로 본다.
pub fn probe(bar_monitor: HMONITOR, monitor_rect: &RECT, own: &[HWND], fg_override: Option<HWND>) -> (Decision, Option<i32>, String) {
    let quns = unsafe { SHQueryUserNotificationState() }.ok().map(|s| s.0);
    let hwnd = match fg_override {
        Some(h) if unsafe { windows::Win32::UI::WindowsAndMessaging::IsWindow(Some(h)) }.as_bool() => h,
        Some(_) => HWND::default(),
        None => unsafe { GetForegroundWindow() },
    };
    let fg = if hwnd.is_invalid() {
        None
    } else {
        let (style, _) = crate::win::style_bits(hwnd);
        let zoomed = unsafe { IsZoomed(hwnd) }.as_bool();
        Some(Foreground {
            class: crate::win::class_name(hwnd),
            rect: crate::win::window_rect(hwnd),
            same_monitor: unsafe { MonitorFromWindow(hwnd, MONITOR_DEFAULTTONEAREST) } == bar_monitor,
            zoomed_with_caption: zoomed && (style & WS_CAPTION.0) == WS_CAPTION.0,
            own: own.contains(&hwnd),
        })
    };
    let d = decide(quns, fg.as_ref(), monitor_rect);
    (d, quns, fg.map(|f| f.class).unwrap_or_default())
}

#[cfg(test)]
mod tests {
    use super::*;

    const MON: RECT = RECT { left: 0, top: 0, right: 1920, bottom: 1080 };

    fn fg(class: &str, rect: RECT) -> Foreground {
        Foreground { class: class.into(), rect, same_monitor: true, zoomed_with_caption: false, own: false }
    }

    #[test]
    fn borderless_window_covering_monitor_hides() {
        let d = decide(Some(2), Some(&fg("Chrome_WidgetWin_1", MON)), &MON);
        assert_eq!(d, Decision { hide: true, reason: "foreground_covers_monitor" });
    }

    #[test]
    fn desktop_and_taskbar_are_not_fullscreen() {
        for c in ["Progman", "WorkerW", "Shell_TrayWnd", "XamlExplorerHostIslandWindow"] {
            assert!(!decide(Some(5), Some(&fg(c, MON)), &MON).hide, "{c}");
        }
    }

    #[test]
    fn maximized_window_with_caption_is_not_fullscreen() {
        let big = RECT { left: -8, top: -8, right: 1928, bottom: 1088 }; // 작업 표시줄 자동 숨기기
        let mut f = fg("Notepad", big);
        f.zoomed_with_caption = true;
        assert!(!decide(Some(5), Some(&f), &MON).hide);
        // 일반 최대화(작업 표시줄 보임)는 모니터를 덮지 않는다
        let work = RECT { left: -8, top: -8, right: 1928, bottom: 1040 };
        assert_eq!(decide(Some(5), Some(&fg("Notepad", work)), &MON).reason, "not_covering");
    }

    #[test]
    fn presentation_setting_alone_does_not_hide_but_d3d_does() {
        let small = RECT { left: 100, top: 100, right: 800, bottom: 600 };
        assert!(!decide(Some(2), Some(&fg("X", small)), &MON).hide);
        assert!(!decide(Some(4), Some(&fg("X", small)), &MON).hide);
        assert!(decide(Some(3), Some(&fg("X", small)), &MON).hide);
    }

    /// R7 S6: 알림이 켜지면 숨기고, 다른 모니터 전경이면 알림만으로는 숨기지 않으며, 같은 모니터의 보통 창이 3번 이어지면 풀린다.
    #[test]
    fn abn_fullscreen_step_and_escape() {
        assert_eq!(abn_step(false, 0, false, "not_covering"), AbnStep { hide: false, abn: false, streak: 0 });
        assert!(abn_step(false, 0, true, "foreground_covers_monitor").hide);
        assert_eq!(abn_step(true, 0, false, "no_foreground"), AbnStep { hide: true, abn: true, streak: 0 });
        assert_eq!(abn_step(true, 0, false, "shell_window"), AbnStep { hide: true, abn: true, streak: 0 });
        assert_eq!(abn_step(true, 2, false, "other_monitor"), AbnStep { hide: false, abn: true, streak: 0 });
        let a = abn_step(true, 0, false, "not_covering");
        assert_eq!(a, AbnStep { hide: true, abn: true, streak: 1 });
        let b = abn_step(a.abn, a.streak, false, "maximized_with_caption");
        assert_eq!(b, AbnStep { hide: true, abn: true, streak: 2 });
        let c = abn_step(b.abn, b.streak, false, "not_covering");
        assert_eq!(c, AbnStep { hide: false, abn: false, streak: 0 }, "3초 이어지면 풀림(래치 탈출구)");
        // 사이에 전체 화면 판정이 끼면 세기를 처음부터
        let d = abn_step(true, 2, true, "foreground_covers_monitor");
        assert_eq!(d, AbnStep { hide: true, abn: true, streak: 0 });
    }

    #[test]
    fn other_monitor_and_own_window_do_not_hide() {
        let mut f = fg("X", MON);
        f.same_monitor = false;
        assert!(!decide(Some(2), Some(&f), &MON).hide);
        let mut f = fg("X", MON);
        f.own = true;
        assert!(!decide(Some(2), Some(&f), &MON).hide);
        assert!(!decide(None, None, &MON).hide);
    }
}
