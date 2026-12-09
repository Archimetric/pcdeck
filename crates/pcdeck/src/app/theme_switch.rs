//! 화면 테마를 정하고, 바뀌면 네이티브 창을 다시 그린다 (SPEC-R13 D-8, F-39.2 "다시 시작 없이", AC-118).
//!
//! 지금 테마 = `pcdeck_core::ui_theme::resolve(저장된 ui_theme, Windows 상태)` — 고대비가 켜져 있으면 무엇을 골랐든 고대비(CQ-12).
//! 지금 테마를 붙잡아 두는 자리는 `crate::theme`(프로세스에 하나)이고, 그 자리를 바꾸는 곳은 이 파일뿐이다.
//!
//! 길 셋 — 모두 주 창의 `WM_APP_THEME` 하나로 모인다([`on_theme_message`]):
//! 1. **시작**: `startup.rs` → [`startup`] — 저장 값 + Windows 상태로 지금 테마를 정하고 ack(트레이·막대를 만들기 전).
//! 2. **설정**: 대시보드 `config.set ui_theme` → `dashboard/host.rs` → [`refresh_after_setting`](ack) → `WM_APP_THEME` 게시.
//! 3. **Windows**: 주 창이 `WM_SETTINGCHANGE`·`WM_SYSCOLORCHANGE`·`WM_THEMECHANGED` 를 받으면 [`notify_theme_check`] 로 `WM_APP_THEME`
//!    게시(`main_window.rs`). 폴링 없음 — 이벤트로 따라간다.
//!
//! `WM_APP_THEME` 처리: Windows 상태를 **다시 읽고**(SPI_GETHIGHCONTRAST + AppsUseLightTheme — `pcdeck_core::ui_theme::os`) 저장 값과
//! 판정 → 지금 테마가 바뀌었을 때만 ① 네이티브 창 전부 다시 그리기(`redraw.rs` — 언어와 같은 길)
//! ② 대시보드에 `theme.changed`(`dashboard/theme_ipc.rs`). 바뀌지 않았으면 아무것도 하지 않는다(설정 알림이 잦아도 기록이 늘지 않음).
//! 트레이 아이콘은 앱 테마와 따로 **작업 표시줄 모드**를 따른다(D-19 — [`tray_icon_theme`]): 같은 메시지에서 그 테마가 달라졌는지 따로 보고
//! 달라졌을 때만 다시 칠한다(앱 테마가 그대로여도).
//!
//! 게시(비동기)로 넘기는 이유: `WM_SETTINGCHANGE` 의 lParam 은 보낸 쪽이 쥔 포인터라 다시 게시할 수 없고, 앱 상태가 빌림 중일 수 있다 —
//! 우리 메시지(인자 없음)로 바꿔 두면 주 창이 빌림 중에 미룰 수 있다(`app.rs` 머리말 규칙 2).
//!
//! 시험 모드 전용: 시험 명령 `theme os hc=<0|1> light=<0|1>`(`test_control.rs`)이 Windows 상태 대신 쓸 값을 넣는다 — **개발자 계정의 실제
//! Windows 고대비·앱 모드를 바꾸지 않고** 세 테마를 그려 볼 수 있다(S-22). `theme os real` 이면 다시 실제 상태를 읽는다. 운영 모드에는
//! 제어 파일이 없어 이 값이 생기지 않는다(`App::control` = None).

use super::main_window::WM_APP_THEME;
use super::redraw::redraw_own_windows;
use super::{log, post_main, with};
use pcdeck_core::ui_theme::{self, OsTheme, Theme, UiTheme};
use std::sync::Mutex;

/// 시험 모드에서 넣은 Windows 상태(없으면 실제 상태를 읽는다). 머리말 "시험 모드 전용".
static TEST_OS: Mutex<Option<OsTheme>> = Mutex::new(None);

fn test_os() -> Option<OsTheme> {
    match TEST_OS.lock() {
        Ok(g) => *g,
        Err(p) => *p.into_inner(),
    }
}

/// 판정에 쓸 Windows 상태 — 시험 값이 있으면 그것, 아니면 지금 다시 읽은 값.
fn os_state() -> OsTheme {
    test_os().unwrap_or_else(ui_theme::read_os_theme)
}

/// 트레이 아이콘이 쓸 테마(SPEC-R13 D-19) — 작업 표시줄 모드(`SystemUsesLightTheme`)를 따르고 고대비면 고대비. 앱 테마와 따로 정한다.
pub(crate) fn tray_icon_theme() -> Theme {
    crate::tray::current_icon_theme(os_state(), test_os().is_some())
}

/// 트레이 아이콘의 테마가 달라졌으면 아이콘을 다시 칠한다. 돌려주는 값 = (새 테마, 넣어 둔 아이콘을 바꿨는가) — 달라지지 않았으면 `None`.
fn sync_tray_icon() -> Option<(Theme, bool)> {
    let theme = tray_icon_theme();
    with(|a| a.tray.as_mut().filter(|t| t.icon_theme() != theme).map(|t| (theme, t.recolor(theme)))).flatten()
}

/// 주 창에 "테마를 다시 정하라" 를 게시한다(상태를 빌리지 않는다 — 어느 자리에서 불러도 된다).
pub fn notify_theme_check() {
    post_main(WM_APP_THEME, 0);
}

/// 대시보드 `theme.get` 이 쓰는 판정 입력(설정 값, Windows 상태). 앱 상태를 빌릴 수 없으면 `None`.
pub fn theme_inputs() -> Option<(UiTheme, OsTheme)> {
    let chosen = with(|a| ui_theme::setting::stored(a.db.conn()))?;
    Some((chosen, os_state()))
}

/// 시작 때 한 번(`startup.rs` — 앱 상태를 만든 뒤, 트레이·막대를 만들기 전): 지금 테마를 정하고 ack 한다.
pub(super) fn startup() {
    let os = os_state();
    let now = pcdeck_core::now_ms();
    match with(|a| ui_theme::setting::refresh(a.db.conn_mut(), os, now)) {
        Some(Ok((chosen, theme, outcome))) => {
            crate::theme::set_current(theme);
            log(&format!(
                "ui-theme start theme={} chosen={} hc={} apps_light={} ack={outcome:?}",
                theme.as_str(),
                chosen.as_str(),
                u8::from(os.high_contrast),
                u8::from(os.apps_light)
            ));
        }
        Some(Err(e)) => {
            // 저장 값을 읽지 못해도 화면은 그려야 한다 — 기본(auto)으로 판정만
            let theme = ui_theme::resolve(UiTheme::Auto, os);
            crate::theme::set_current(theme);
            log(&format!("ui-theme start-ack-failed theme={} err={e}", theme.as_str()));
        }
        None => log("ui-theme start skipped=busy"),
    }
}

/// IF-08: `config.set ui_theme` 저장 직후(대시보드 다리 — 앱 상태를 빌리지 않은 자리). 지금 테마로 ack 하고 `WM_APP_THEME` 를 게시한다
/// (다시 그리기는 주 창에서). 돌려주는 값 = ack 했는가(못 했으면 저장 직후의 "적용 대기" 가 그대로 화면에 간다).
pub fn refresh_after_setting() -> bool {
    let os = os_state();
    let now = pcdeck_core::now_ms();
    let acked = match with(|a| ui_theme::setting::refresh(a.db.conn_mut(), os, now)) {
        Some(Ok((chosen, theme, outcome))) => {
            log(&format!("ui-theme setting chosen={} theme={} ack={outcome:?}", chosen.as_str(), theme.as_str()));
            true
        }
        Some(Err(e)) => {
            log(&format!("ui-theme setting-ack-failed err={e}"));
            false
        }
        None => false,
    };
    notify_theme_check();
    acked
}

/// 판정 결과 하나 — 지금 테마를 바꿔야 하는가(순수 — 시험 대상).
pub(crate) fn decide(chosen: UiTheme, os: OsTheme, before: Theme) -> Option<Theme> {
    let after = ui_theme::resolve(chosen, os);
    (after != before).then_some(after)
}

/// 주 창의 `WM_APP_THEME` 처리(상태 빌림 중이면 주 창이 다시 게시한다 — `main_window.rs`).
pub(super) fn on_theme_message() {
    let os = os_state();
    // 트레이 아이콘은 앱 테마와 따로 작업 표시줄 모드를 따른다 — 앱 테마가 그대로여도(작업 표시줄만 바뀐 경우) 다시 칠한다
    if let Some((t, shown)) = sync_tray_icon() {
        log(&format!("tray-icon-theme theme={} shown={shown}", t.as_str()));
    }
    let Some(chosen) = with(|a| ui_theme::setting::stored(a.db.conn())) else {
        // 빌림 중 — 주 창이 이 메시지를 미뤄 두므로 여기 오지 않지만, 오더라도 다음 알림에서 다시 판정한다
        log("ui-theme-check skipped=busy");
        return;
    };
    let Some(theme) = decide(chosen, os, crate::theme::current()) else { return };
    crate::theme::set_current(theme);
    let windows = redraw_own_windows();
    crate::dashboard::push_theme_changed(chosen, os);
    log(&format!(
        "ui-theme-changed theme={} chosen={} hc={} apps_light={} windows={windows:?}",
        theme.as_str(),
        chosen.as_str(),
        u8::from(os.high_contrast),
        u8::from(os.apps_light)
    ));
}

/// 시험 명령 `theme os hc=<0|1> light=<0|1>` / `theme os real`(`test_control.rs` — 시험 모드에서만 온다). 넣은 뒤 다시 판정한다.
pub(super) fn set_test_os(arg: &str) -> Result<(), &'static str> {
    let value = parse_test_os(arg)?;
    match TEST_OS.lock() {
        Ok(mut g) => *g = value,
        Err(p) => *p.into_inner() = value,
    }
    log(&format!("ui-theme test-os={value:?}"));
    notify_theme_check();
    Ok(())
}

/// `hc=1 light=0` → 값, `real` → 없음(실제 상태). 순수 — 시험 대상.
pub(crate) fn parse_test_os(arg: &str) -> Result<Option<OsTheme>, &'static str> {
    if arg.trim() == "real" {
        return Ok(None);
    }
    let (mut hc, mut light) = (None, None);
    for part in arg.split_whitespace() {
        match part.split_once('=') {
            Some(("hc", v)) => hc = Some(bit(v)?),
            Some(("light", v)) => light = Some(bit(v)?),
            _ => return Err("usage: theme os hc=<0|1> light=<0|1> | theme os real"),
        }
    }
    match (hc, light) {
        (Some(high_contrast), Some(apps_light)) => Ok(Some(OsTheme { high_contrast, apps_light })),
        _ => Err("usage: theme os hc=<0|1> light=<0|1> | theme os real"),
    }
}

fn bit(v: &str) -> Result<bool, &'static str> {
    match v {
        "0" => Ok(false),
        "1" => Ok(true),
        _ => Err("usage: theme os hc=<0|1> light=<0|1> | theme os real"),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// 바뀔 때만 다시 그린다: 같은 테마로 판정되면 None. 고대비 우선(불변식 5).
    #[test]
    fn redraw_only_when_the_effective_theme_changes() {
        let dark_os = OsTheme { high_contrast: false, apps_light: false };
        let light_os = OsTheme { high_contrast: false, apps_light: true };
        let hc_os = OsTheme { high_contrast: true, apps_light: false };
        assert_eq!(decide(UiTheme::Auto, dark_os, Theme::Dark), None);
        assert_eq!(decide(UiTheme::Auto, light_os, Theme::Dark), Some(Theme::Light), "앱 모드를 밝게 → 밝은 테마");
        assert_eq!(decide(UiTheme::Dark, light_os, Theme::Dark), None, "직접 고른 dark 는 앱 모드를 따르지 않는다");
        assert_eq!(decide(UiTheme::Dark, hc_os, Theme::Dark), Some(Theme::HighContrast), "고대비 켬 → 설정 dark 여도 고대비");
        assert_eq!(decide(UiTheme::Light, hc_os, Theme::HighContrast), None);
        assert_eq!(decide(UiTheme::Light, dark_os, Theme::HighContrast), Some(Theme::Light), "고대비 끔 → 고른 값으로 돌아감");
    }

    #[test]
    fn test_os_command_parsing() {
        assert_eq!(parse_test_os("hc=1 light=0"), Ok(Some(OsTheme { high_contrast: true, apps_light: false })));
        assert_eq!(parse_test_os("light=1 hc=0"), Ok(Some(OsTheme { high_contrast: false, apps_light: true })));
        assert_eq!(parse_test_os("real"), Ok(None));
        for bad in ["", "hc=1", "hc=2 light=0", "hc=1 light=0 x=1", "dark"] {
            assert!(parse_test_os(bad).is_err(), "{bad:?}");
        }
    }
}
