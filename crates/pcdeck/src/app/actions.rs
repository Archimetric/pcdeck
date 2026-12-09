//! 사용자 동작 — 막대·패널 버튼, 트레이 메뉴, 전역 단축키, 시험 제어가 모두 [`perform`] 하나로 들어온다.

use super::safe_mode::clear_safe_mode;
use super::settings_apply::set_presentation;
use super::shutdown::quit;
use super::view::refresh_tray;
use super::visibility::{apply_visibility, check_fullscreen, close_panel, open_panel, retry_bar};
use super::{log, with};
use crate::bar;
use crate::links::{self, DashboardTab};
use crate::notify::flow::release_alert_blocks;
use pcdeck_core::event_log::{Actor, EventKind, EventRecord, Level};
use pcdeck_core::settings::PresentationMode;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum GlitchSource {
    Button,
    Hotkey,
}

impl GlitchSource {
    fn as_str(self) -> &'static str {
        match self {
            GlitchSource::Button => "button",
            GlitchSource::Hotkey => "hotkey",
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Action {
    TogglePanel,
    OpenPanel,
    ClosePanel,
    TogglePin,
    Glitch(GlitchSource),
    OpenDashboard(DashboardTab),
    ToggleBarHidden,
    ShowBar,
    HideBar,
    RetryBar,
    TogglePresentation,
    SelfCheck,
    /// 안전 모드 해제 — 다음 시작에 막대 (탈출구 ①, F-01.10)
    ClearSafeMode,
    /// 알림 미룸·쿨다운 풀기 (F-00.10 해제 요소)
    ReleaseAlertBlocks,
    /// 작업 모드 되돌리기 (패널 [되돌리기]·트레이 "모드 되돌리기", F-02.11)
    RevertMode,
    /// 패널을 열고 일괄 최적화 미리보기 카드를 띄운다 (압박 알림 [일괄 최적화 열기]·시험 제어, F-18.9 — 실행하지 않음)
    OpenOptimize,
    /// 막대 ③ Claude 칩 클릭 — 패널 + Claude 카드(R4-T4a D-8). 카드가 이미 열려 있으면 패널과 함께 닫는다
    ClaudeChip,
    /// 전체 화면 양보 판정을 지금 (띠의 `ABN_FULLSCREENAPP` 직후 — R7 S6. 1초 판정을 기다리지 않는다)
    FullscreenCheck,
    Quit,
}

fn glitch(src: GlitchSource) {
    with(|a| {
        let zoom = a.latest.as_ref().and_then(|u| u.processes.as_ref()).map(|p| {
            i64::from(p.groups.iter().any(|g| crate::text::is_video_call_exe(&g.exe_name)))
        });
        let mut rec = EventRecord::new(EventKind::GlitchMarker, Level::Info, Actor::User, pcdeck_core::now_ms())
            .detail("symptom", "unspecified")
            .detail("source", src.as_str());
        if let Some(z) = zoom {
            rec = rec.detail("zoom_running", z);
        }
        a.write_event(&rec);
        log(&format!("glitch-marker source={} zoom_running={zoom:?}", src.as_str()));
    });
    bar::flash();
}

/// 동작 실행. **앱 상태를 빌리지 않은 채로 부른다.**
pub fn perform(action: Action) {
    log(&format!("action {action:?}"));
    match action {
        Action::TogglePanel => {
            if with(|a| a.panel.is_some()) == Some(true) {
                close_panel("bar_click");
            } else {
                open_panel("bar_click");
            }
        }
        Action::OpenPanel => open_panel("hover_400ms"),
        Action::ClosePanel => close_panel("request"),
        Action::TogglePin => {
            let h = with(|a| {
                let p = a.panel.as_mut()?;
                p.pinned = !p.pinned;
                log(&format!("panel-pin pinned={}", p.pinned));
                Some(p.hwnd)
            })
            .flatten();
            if let Some(h) = h {
                bar::invalidate(h);
            }
        }
        Action::Glitch(src) => glitch(src),
        Action::OpenDashboard(tab) => links::open_dashboard(tab),
        Action::ToggleBarHidden => {
            if with(|a| a.hide.user) == Some(true) {
                bar::clear_abn("show_bar"); // 보이라고 했다 — 띠의 전체 화면 알림 상태를 버린다(R7 S6 래치 탈출구)
            }
            with(|a| a.hide.user = !a.hide.user);
            apply_visibility();
        }
        Action::ShowBar => {
            bar::clear_abn("show_bar");
            with(|a| a.hide.user = false);
            apply_visibility();
        }
        Action::HideBar => {
            with(|a| a.hide.user = true);
            apply_visibility();
        }
        Action::RetryBar => retry_bar(),
        Action::TogglePresentation => {
            let next = with(|a| if a.settings.presentation_mode == PresentationMode::Off { "on" } else { "off" });
            if let Some(v) = next {
                set_presentation(v);
            }
        }
        Action::SelfCheck => bar::self_check("command"),
        Action::ClearSafeMode => {
            clear_safe_mode("tray");
            refresh_tray();
        }
        Action::ReleaseAlertBlocks => release_alert_blocks(),
        Action::RevertMode => crate::modes_ui::flow::request_revert("action"),
        Action::OpenOptimize => {
            open_panel("open_optimize");
            crate::modes_ui::optimize::open("action");
        }
        Action::ClaudeChip => {
            if crate::claude_ui::card_open() {
                close_panel("claude_chip");
            } else {
                if with(|a| a.panel.is_none()) == Some(true) {
                    open_panel("claude_chip");
                }
                crate::claude_ui::open_card("chip");
            }
        }
        Action::FullscreenCheck => check_fullscreen(),
        Action::Quit => quit(),
    }
}
