//! 표시값 계산 — 발표 모드 실효값, 막대 보기 값(`BarView` + 모드 자리 + R7 칩)·덱 내용(+ 작업 모드·위젯·오늘 일정·음악·Claude)·
//! 트레이 툴팁을 **한 곳에서** 만든다.
//!
//! 계산(`refresh_views`)은 상태를 빌린 채로, 창 텍스트·다시 그리기(`apply_refresh`)는 빌림을 놓고 한다(머리말 규칙 1).

use super::{App, log, with};
use crate::bar;
use crate::panel;
use crate::ui_text;
use crate::panel::model::{MusicView, PanelContent};
use pcdeck_core::model::{BarView, Overview};
use pcdeck_core::settings::PresentationMode;
use windows::Win32::Foundation::HWND;

impl App {
    /// 발표 모드 실효값 (F-01.15). `auto_apps` 는 지정 프로그램이 프로세스 표에 있을 때.
    pub(super) fn recompute_presentation(&mut self) {
        let active = match self.settings.presentation_mode {
            PresentationMode::Off => false,
            PresentationMode::On => true,
            PresentationMode::AutoApps => self.latest.as_ref().and_then(|u| u.processes.as_ref()).is_some_and(|p| {
                p.groups.iter().any(|g| self.settings.presentation_apps.iter().any(|a| crate::text::matches_app(a, &g.exe_name)))
            }),
        };
        if active != self.presentation_active {
            log(&format!("presentation-mode active={active} setting={:?}", self.settings.presentation_mode));
            self.presentation_active = active;
        }
    }

    pub(super) fn current_overview(&self) -> Overview {
        self.latest.as_ref().map(|u| u.overview.clone()).unwrap_or(Overview {
            ts_ms: 0,
            commit_used_bytes: 0,
            commit_limit_bytes: 0,
            avail_phys_min_5min_bytes: None,
            disk_free_bytes: None,
            disk_total_bytes: None,
            open_alert_count: 0,
        })
    }

    /// 덱 내용 (열 때·갱신 때 같은 함수 — R7-S1). `today` = 이번 갱신의 오늘 일정.
    pub(super) fn deck_content(&self, now: i64, today: &crate::agenda_ui::Today) -> PanelContent {
        let mut content = panel::model::build(self.latest.as_ref(), self.presentation_active, &self.drive);
        content.modes = self.modes.panel_view(now);
        content.widgets = self.widgets.panel_view(self.presentation_active, now);
        content.agenda = today.view.clone();
        content.agenda_meta = today.meta.clone();
        // 음악: 작업 스레드를 못 띄웠으면(또는 안전 모드) "읽을 수 없음" + [YouTube Music 열기]
        content.music = if self.media.handle.is_some() {
            MusicView::from_snapshot(&self.media.snap, self.presentation_active)
        } else {
            MusicView::default()
        };
        // Claude: 기능이 켜졌을 때만 타일 (F-04.1). 칩 값은 막대와 같은 것
        content.claude = self.claude.enabled.then(|| {
            self.bar
                .as_ref()
                .and_then(|b| b.claude.clone())
                .unwrap_or_else(|| crate::claude_ui::model::chip(crate::claude_ui::model::Counts::default()))
        });
        content
    }

    /// 막대 보기 값·덱 내용·트레이를 다시 계산한다. 반환: 창 텍스트를 바꿀 (창, 문구) 목록.
    /// (창 텍스트·다시 그리기는 부르는 쪽이 빌림을 놓고 한다.)
    pub(super) fn refresh_views(&mut self) -> Vec<(HWND, String)> {
        let o = self.current_overview();
        let disk_level = crate::text::disk_level(o.disk_free_bytes, o.disk_total_bytes);
        // 막대 표시값은 **여기 한 곳**에서만 만든다 (R1-T3 CTO 결정 ② — 수집기는 개요만 보낸다).
        // F-01.16: 설정으로 켜거나, `disk_low` 알림이 떠 있는 동안(열림·미룸) 임시로 보인다.
        let show_disk = self.settings.bar_show_disk || self.alerts.disk_chip_forced();
        let view = BarView::from_overview(&o, show_disk, self.presentation_active);
        // 막대 ② 자리 "수업 모드 12분"(+ 직접 확인) — 개요와 따로 바뀌므로 따로 비교한다(R2-T3a)
        let now = pcdeck_core::now_ms();
        let mode = self.modes.bar_mode(self.presentation_active, now);
        // 막대 ⑤ 타이머 "남은 18분" (R2b) — 분 경계에서만 바뀐다(`widgets_ui` 머리말)
        let timer = self.widgets.bar_view(self.presentation_active, now);
        // R7-S1 오늘 일정(덱 타일·막대 칩) + 곡 제목 칩. 다음 변화 시각에 한 번 울리는 타이머를 건다(`agenda_ui`)
        let today = crate::agenda_ui::today(&self.modes.presets, self.presentation_active, true);
        self.agenda.arm(self.main, &today);
        let extras = crate::bar::layout::Extras {
            agenda: today.chip.clone(),
            song: self.media.handle.as_ref().and(crate::media_ui::bar_chip(&self.media.snap, self.presentation_active)),
        };
        let mut out = Vec::new();
        if let Some(b) = self.bar.as_mut() {
            b.disk_level = disk_level;
            b.drive = self.drive.clone();
            let view_changed = b.gate.offer(view.clone());
            let mode_changed = b.mode != mode || b.timer != timer || b.extras != extras;
            // 언어가 바뀌면 표시값이 같아도 창 텍스트(접근성 이름)는 새 언어로 다시 쓴다(R13 T-B1, D-4)
            let lang_changed = b.text_lang != crate::ui_text::lang();
            if view_changed || mode_changed || lang_changed {
                b.text_lang = crate::ui_text::lang();
                b.view = view.clone();
                b.mode = mode;
                b.timer = timer;
                b.extras = extras;
                b.redraws += 1;
                out.push((b.hwnd, b.accessible_text()));
            }
        }
        let tip = self.tray_tip(&view);
        if let Some(t) = self.tray.as_mut() {
            t.update(view.level, &tip);
        }
        let content = self.deck_content(now, &today);
        if let Some(p) = self.panel.as_mut()
            && p.content != content
        {
            p.content = content;
            out.push((p.hwnd, panel::model::accessible_text(&p.content, p.cpu)));
        }
        out
    }

    pub(super) fn tray_tip(&self, view: &BarView) -> String {
        if self.safe_mode() {
            return ui_text::text(if self.safe_cleared { "native.tray.tip_safe_cleared" } else { "native.tray.tip_safe" }).to_owned();
        }
        let mut tip = format!("pcdeck · {} {}", crate::text::bar_memory(view), crate::text::level_label(view.level));
        let open = self.alerts.open_count();
        if open > 0 {
            tip.push_str(&format!(" · {}", ui_text::format("native.tray.tip_alerts", &[("n", &open.to_string())])));
        }
        if self.hide.hit_test_failed {
            tip.push_str(&format!(" · {}", ui_text::text("native.tray.tip_hidden_check")));
        } else if self.bar_error.is_some() {
            tip.push_str(&format!(" · {}", ui_text::text("native.tray.tip_no_bar")));
        } else if self.hide.user {
            tip.push_str(&format!(" · {}", ui_text::text("native.tray.tip_hidden")));
        } else if self.hide.fullscreen {
            tip.push_str(&format!(" · {}", ui_text::text("native.tray.tip_fullscreen")));
        }
        if let Some(m) = self.modes.tray_line(pcdeck_core::now_ms()) {
            tip.push_str(&format!(" · {m}"));
        }
        if self.presentation_active {
            tip.push_str(&format!(" · {}", ui_text::text("native.bar.presentation")));
        }
        tip
    }
}

/// 창 텍스트 갱신·다시 그리기 (빌림 밖에서).
pub(super) fn apply_refresh(list: Vec<(HWND, String)>) {
    for (hwnd, text) in list {
        bar::set_text_and_redraw(hwnd, &text);
    }
}

pub fn refresh() {
    if let Some(list) = with(|a| a.refresh_views()) {
        apply_refresh(list);
    }
    // 덱의 1초·이퀄라이저 타이머를 지금 내용에 맞춘다(R7-S1 — 진행 중일 때만)
    if let Some(Some(h)) = with(|a| a.panel.as_ref().map(|p| p.hwnd)) {
        panel::sync_live(h);
    }
    crate::modes_ui::flow::sync_presentation();
    crate::widgets_ui::sync_note_mask();
    crate::claude_ui::sync_card(); // Claude 카드 발표 모드 가림·"N분 전" (R4-T4a — 열려 있을 때만)
}

pub(super) fn refresh_tray() {
    with(|a| {
        let view = a.bar.as_ref().map(|b| b.view.clone()).unwrap_or_else(|| BarView::from_overview(&a.current_overview(), false, a.presentation_active));
        let tip = a.tray_tip(&view);
        if let Some(t) = a.tray.as_mut() {
            t.update(view.level, &tip);
        }
    });
}
