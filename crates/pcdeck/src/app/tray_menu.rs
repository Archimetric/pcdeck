//! 트레이 메뉴 — 지금 상태로 항목 만들기(안전 모드·막대 오류·숨김 이유별), 항목 → 동작, 트레이 콜백.
//!
//! 막대를 다시 보이는 길·안전 모드를 푸는 길은 언제나 이 메뉴에 있다(F-00.10·F-01.10·F-01.11).

use super::actions::{Action, GlitchSource, perform};
use super::{App, with};
use crate::hotkey::HotkeyId;
use crate::links::DashboardTab;
use crate::tray::{self, MenuItem};
use crate::ui_text::{self, text};
use pcdeck_core::settings::PresentationMode;
use windows::Win32::Foundation::{HWND, LPARAM};

const MENU_TOGGLE_BAR: u32 = 101;
const MENU_RETRY: u32 = 102;
const MENU_DASHBOARD: u32 = 103;
const MENU_GLITCH: u32 = 104;
const MENU_PRESENTATION: u32 = 105;
const MENU_CLEAR_SAFE: u32 = 106;
const MENU_RELEASE_ALERTS: u32 = 107;
const MENU_MODE_REVERT: u32 = 108;
const MENU_QUIT: u32 = 199;

impl App {
    fn hotkey_label(&self, id: HotkeyId) -> Option<&'static str> {
        self.hotkeys.iter().find(|r| r.id == id).and_then(|r| r.combo).map(|c| c.label)
    }

    /// 메뉴 항목 — 열 때마다 만든다(언어가 바뀌어도 다음에 열 때 새 언어, SPEC-R13 D-4).
    pub(super) fn menu_items(&self) -> Vec<MenuItem> {
        let hk = |id| self.hotkey_label(id).map(|l| format!(" ({l})")).unwrap_or_default();
        let item = |id: u32, text: String, enabled: bool| MenuItem::Item { id, text, enabled };
        let mut v = Vec::new();
        if self.safe_mode() {
            // 안전 모드 (F-01.10): 막대 없이 트레이 + 대시보드. 해제는 언제나 여기 첫 줄에 있다(탈출구 ①).
            if self.safe_cleared {
                v.push(item(0, text("native.tray.safe_cleared").into(), false));
            } else {
                v.push(item(0, text("native.tray.safe_active").into(), false));
                v.push(item(MENU_CLEAR_SAFE, text("native.tray.safe_clear").into(), true));
            }
            v.push(MenuItem::Separator);
            v.push(item(MENU_DASHBOARD, text("native.tray.open_dashboard").into(), true));
            v.push(MenuItem::Separator);
            v.push(item(MENU_QUIT, text("native.tray.quit").into(), true));
            return v;
        }
        if self.bar_error.is_some() {
            v.push(item(MENU_RETRY, text("native.tray.bar_recreate").into(), true));
        } else if self.hide.hit_test_failed {
            v.push(item(MENU_RETRY, text("native.tray.bar_retry").into(), true));
        }
        if self.hide.user {
            v.push(item(MENU_TOGGLE_BAR, ui_text::format("native.tray.bar_show", &[("hk", &hk(HotkeyId::ToggleBar))]), true));
        } else {
            v.push(item(MENU_TOGGLE_BAR, ui_text::format("native.tray.bar_hide", &[("hk", &hk(HotkeyId::ToggleBar))]), self.bar.is_some()));
        }
        if self.hide.fullscreen {
            v.push(item(0, text("native.tray.fullscreen_note").into(), false));
        }
        // 작업 모드 (R2-T3a): 활성 모드 표시 + 되돌리기 — 막대가 숨어 있어도 되돌리는 길이 여기 있다
        let now = pcdeck_core::now_ms();
        if let Some(line) = self.modes.tray_line(now) {
            v.push(MenuItem::Separator);
            v.push(item(0, ui_text::format("native.tray.mode_line", &[("line", &line)]), false));
        } else if !self.modes.recovery.is_empty() {
            v.push(MenuItem::Separator);
            v.push(item(0, text("native.tray.mode_recovery").into(), false));
        }
        if self.modes.current_run().is_some() || !self.modes.recovery.is_empty() || self.modes.busy.is_some() {
            v.push(item(MENU_MODE_REVERT, text("native.tray.mode_revert").into(), self.modes.can_revert()));
        }
        v.push(MenuItem::Separator);
        v.push(item(MENU_DASHBOARD, text("native.tray.open_dashboard").into(), true));
        v.push(item(MENU_GLITCH, ui_text::format("native.tray.glitch", &[("hk", &hk(HotkeyId::Glitch))]), true));
        let pres = match self.settings.presentation_mode {
            PresentationMode::Off => text("native.tray.pres_on"),
            PresentationMode::On => text("native.tray.pres_off"),
            PresentationMode::AutoApps => text("native.tray.pres_off_auto"),
        };
        v.push(item(MENU_PRESENTATION, pres.to_owned(), true));
        if self.alerts.has_blocks(pcdeck_core::now_ms()) {
            v.push(item(MENU_RELEASE_ALERTS, text("native.tray.alerts_release").into(), true));
        }
        v.push(MenuItem::Separator);
        v.push(item(MENU_QUIT, text("native.tray.quit").into(), true));
        v
    }
}

fn menu_action(id: u32) -> Option<Action> {
    Some(match id {
        MENU_TOGGLE_BAR => Action::ToggleBarHidden,
        MENU_RETRY => Action::RetryBar,
        MENU_DASHBOARD => Action::OpenDashboard(DashboardTab::Home),
        MENU_GLITCH => Action::Glitch(GlitchSource::Button),
        MENU_PRESENTATION => Action::TogglePresentation,
        MENU_CLEAR_SAFE => Action::ClearSafeMode,
        MENU_RELEASE_ALERTS => Action::ReleaseAlertBlocks,
        MENU_MODE_REVERT => Action::RevertMode,
        MENU_QUIT => Action::Quit,
        _ => return None,
    })
}

/// 트레이 콜백 (`WM_APP_TRAY`). 메뉴는 앱 상태를 빌리지 않은 채로 띄운다(`TrackPopupMenu` — 머리말 규칙 1).
pub(super) fn on_tray(hwnd: HWND, l: LPARAM) {
    let event = (l.0 as u32) & 0xffff;
    use windows::Win32::UI::WindowsAndMessaging::{WM_CONTEXTMENU, WM_LBUTTONUP, WM_RBUTTONUP};
    if event == WM_CONTEXTMENU || event == tray::NIN_SELECT || event == tray::NIN_KEYSELECT || event == WM_LBUTTONUP || event == WM_RBUTTONUP {
        let Some(items) = with(|a| a.menu_items()) else { return };
        if let Some(id) = tray::show_menu(hwnd, &items)
            && let Some(act) = menu_action(id)
        {
            perform(act);
        }
    }
}
