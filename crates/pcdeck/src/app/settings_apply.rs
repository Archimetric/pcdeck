//! 설정 적용 — DB 에서 다시 읽어 막대·패널·말풍선·대시보드에 적용(캡처 제외·발표 모드·디스크 칩)하고 IF-08 ack.
//!
//! 막대 소비 설정의 ack 는 [`App::ack_bar_settings`], 수집기 소비 설정(`sample_interval_sec`)은 수집기가 다시 읽고 ack 한다.

use super::main_window::WM_APP_SETTINGS;
use super::view::refresh;
use super::{App, log, post_main, with};
use crate::notify::flow::close_bubble;
use crate::win::{self, Affinity};
use pcdeck_core::model::{CapabilityStatus, ProbeResult};
use pcdeck_core::settings::defs::{BAR_CENTER_KEY, BAR_HEIGHT_KEY, BAR_MONITOR_KEY, BAR_WIDTH_KEY, CONSUMER_BAR};
use pcdeck_core::settings::{ApplyState, store};
use windows::Win32::Foundation::HWND;

/// R1-T5(대시보드)가 설정을 저장한 뒤 부른다 — 막대가 DB 에서 다시 읽어 적용하고 ack 한다.
pub fn notify_settings_changed() {
    post_main(WM_APP_SETTINGS, 0);
}

/// 새로 만든 창(말풍선, T5 의 페어링 코드 창 등)에 설정대로 캡처 제외를 건다. 상태를 못 읽으면 켜는 쪽(기본값 F-D13).
pub fn capture_exclude_for_new_window(hwnd: HWND) -> Affinity {
    let want = with(|a| a.settings.capture_exclude).unwrap_or(true);
    win::apply_capture_exclude(hwnd, want)
}

impl App {
    /// 막대 소비 설정 중 "저장됨, 적용 대기" 인 키를 실제 적용 값으로 ack 한다 (IF-08 #3).
    fn ack_bar_settings(&mut self) {
        let now = pcdeck_core::now_ms();
        let bar_aff = self.capture.bar;
        for key in [
            "bar_shape",
            BAR_MONITOR_KEY,
            BAR_WIDTH_KEY,
            BAR_HEIGHT_KEY,
            BAR_CENTER_KEY,
            "bar_show_disk",
            "presentation_mode",
            "presentation_apps",
            "capture_exclude",
        ] {
            let Ok(entry) = store::entry(self.db.conn(), key) else { continue };
            if entry.state != Some(ApplyState::Pending) {
                continue;
            }
            let effective = if key == "capture_exclude" {
                // 실제로 읽어 확인한 값만 보고한다. 막대 창이 없으면 확인할 수 없으므로 보류.
                match bar_aff {
                    Some(a) => if a.excluded() { "1".to_owned() } else { "0".to_owned() },
                    None => continue,
                }
            } else if key == "bar_shape" || key == BAR_MONITOR_KEY {
                // R7 S6: 실제로 된 모양(띠 등록 실패면 pill)·실제로 놓인 모니터(없어 주 모니터면 primary) — 다르면 불일치 = 적용 대기.
                // 막대 창이 없으면(안전 모드·만들기 실패) 확인할 수 없으므로 보류.
                match self.bar.as_ref() {
                    Some(b) if key == "bar_shape" => b.effective_shape().to_owned(),
                    Some(b) => b.effective_monitor(),
                    None => continue,
                }
            } else if matches!(key, BAR_WIDTH_KEY | BAR_HEIGHT_KEY | BAR_CENTER_KEY) {
                // R-047: 막대가 이 값으로 다시 배치한 뒤(apply_settings 의 relayout) 저장 값 그대로 — 화면에 맞춰 깎은 실제 폭은 모니터·글꼴에
                // 따라 달라 대조하지 않는다. 막대 창이 없으면(안전 모드·만들기 실패) 배치하지 못했으므로 보류.
                match self.bar.as_ref() {
                    Some(b) if b.requested.as_ref().is_some_and(|r| r.2.values().iter().any(|(k, v)| *k == key && *v == entry.value)) => {
                        entry.value.clone()
                    }
                    _ => continue,
                }
            } else {
                entry.value.clone()
            };
            match store::ack(self.db.conn_mut(), key, &effective, CONSUMER_BAR, now) {
                Ok(outcome) => log(&format!("setting-ack key={key} effective={effective} outcome={outcome:?}")),
                Err(e) => log(&format!("setting-ack-failed key={key} err={e}")),
            }
        }
    }

    /// 캡처 제외가 요청대로 걸리지 않았다 → 진단 기록 (F-01.14: 설정 화면 "보일 수 있음" 의 근거).
    fn write_capture_probe(&self, aff: &Affinity) {
        let status = CapabilityStatus {
            capability: "capture_exclude".into(),
            result: if aff.set_error.is_some() { ProbeResult::Error } else { ProbeResult::Unavailable },
            code: aff.set_error.map(i64::from).or(aff.readback.map(i64::from)),
        };
        if let Some(rec) = status.to_event(pcdeck_core::now_ms()) {
            self.write_event(&rec);
        }
    }
}

/// 설정을 DB 에서 다시 읽어 막대·패널에 적용하고 ack 한다.
pub fn apply_settings(reason: &str) {
    let Some((bar, panel, bubble, want)) = with(|a| {
        match store::load(a.db.conn()) {
            Ok((s, issues)) => {
                for i in issues {
                    log(&format!("setting-issue {i:?}"));
                }
                a.settings = s;
            }
            Err(e) => log(&format!("settings-load-failed err={e}")),
        }
        a.recompute_presentation();
        (a.bar.as_ref().map(|b| b.hwnd), a.panel.as_ref().map(|p| p.hwnd), a.bubble.as_ref().map(|b| b.hwnd), a.settings.capture_exclude)
    }) else {
        return;
    };
    // R13-T-A2a: 화면 테마 설정(`ui_theme`)이 바뀌었을 수 있다 — 주 창에서 다시 판정(같으면 아무것도 안 함). 대시보드 길은 다리가 ack 까지
    // 하고(`dashboard/host.rs`), 시험 명령 `set ui_theme=…` 는 이 길로만 다시 그린다
    super::theme_switch::notify_theme_check();
    // R7 S6: 막대 모양·모니터 설정이 마지막 배치와 다르면 다시 배치한다(띠 등록·풀기·모니터 옮기기 — 상태를 빌리지 않은 채로).
    // R-047: 크기·위치(폭·높이·가로 위치)도 — 끌기를 놓았을 때·대시보드 [기본 크기·위치로] 가 이 길로 온다.
    // 그 뒤 아래 ack 가 실제로 된 모양·모니터(크기·위치는 배치에 쓴 저장 값)로 보고한다.
    let relayout = with(|a| {
        let b = a.bar.as_ref()?;
        let want = (a.settings.bar_shape, a.settings.bar_monitor.clone(), a.settings.bar_size);
        (b.requested.as_ref() != Some(&want)).then_some(want)
    })
    .flatten();
    if let Some((shape, monitor, size)) = relayout {
        log(&format!(
            "bar-settings-changed shape={} monitor={monitor} size_dip={}x{} center_permille={} reason={reason}",
            shape.as_str(),
            size.width_dip,
            size.height_dip,
            size.center_permille
        ));
        crate::bar::relayout(None, "settings");
        super::visibility::apply_visibility();
    }
    let bar_aff = bar.map(|h| win::apply_capture_exclude(h, want));
    let panel_aff = panel.map(|h| win::apply_capture_exclude(h, want));
    let bubble_aff = bubble.map(|h| win::apply_capture_exclude(h, want));
    crate::dashboard::apply_capture_exclude(want); // 열려 있는 대시보드 창도 같은 설정을 따른다 (F-01.14)
    with(|a| {
        a.capture.bar = bar_aff;
        if panel_aff.is_some() {
            a.capture.panel = panel_aff;
        }
        if let Some(aff) = bar_aff {
            log(&format!("capture-exclude reason={reason} window=bar {} effective={}", aff.describe(), aff.effective()));
            if !aff.effective() {
                a.write_capture_probe(&aff);
            }
        }
        if let Some(aff) = panel_aff {
            log(&format!("capture-exclude reason={reason} window=panel {} effective={}", aff.describe(), aff.effective()));
        }
        if let Some(aff) = bubble_aff {
            a.capture.bubble = Some(aff);
            log(&format!("capture-exclude reason={reason} window=bubble {} effective={}", aff.describe(), aff.effective()));
        }
        a.ack_bar_settings();
        crate::calendar_ui::apply_setting(&mut a.db); // 구글 캘린더 켬·끔(R7 S4) — 작업 스레드 반영 + ack(소비 모듈 calendar_reader)
        crate::dashboard::update_job::apply_setting(&mut a.db); // 업데이트 확인 켬·끔(R6 S6) — 작업 스레드 반영 + ack(소비 모듈 update)
        super::drift::apply_setting(&mut a.db); // 되돌려짐 점검 켬·끔(R13 T-C) — 예약 반영 + ack(소비 모듈 winset_engine)
        crate::claude_ui::apply_settings(a); // Claude 칩 설정(R4-T4a) — 폴링 주기·시간 규칙·추정 표시는 바로, 칩 켜기/끄기는 다음 시작
        // 수집기 소비 설정(`sample_interval_sec`)은 수집기가 다시 읽고 ack 한다 (IF-08)
        if let Some(c) = a.collector() {
            c.settings_changed();
        }
        log(&format!(
            "settings-applied reason={reason} capture_exclude={} presentation_mode={:?} presentation_active={} bar_show_disk={}",
            a.settings.capture_exclude, a.settings.presentation_mode, a.presentation_active, a.settings.bar_show_disk
        ));
    });
    // F-01.15: 발표 모드가 켜지면 떠 있는 말풍선도 닫는다(알림 본문을 보이지 않게 — 막대 색 변화만)
    if with(|a| a.presentation_active && a.bubble.is_some()) == Some(true) {
        close_bubble("presentation_mode");
    }
    // 작업 모드 엔진 소비 설정(`protected_extra_json`)은 엔진이 확인하고 ack 한다 (IF-08, 작업 스레드)
    crate::modes_ui::worker::ack_settings();
    // 내 기기 수신기 소비 설정(`peer_lan_listen`)은 수신기가 다시 읽고 ack 한다 (IF-08, R5-T6b — 화면 스레드 밖)
    super::startup::peers_settings_changed();
    refresh();
}

/// 발표 모드 설정을 저장하고 바로 적용한다 (트레이 "발표 모드 켜기/끄기").
pub(super) fn set_presentation(value: &str) {
    let r = with(|a| store::set(a.db.conn(), "presentation_mode", value, pcdeck_core::now_ms()).map(|_| ()));
    match r {
        Some(Ok(())) => apply_settings("presentation_toggle"),
        Some(Err(e)) => log(&format!("presentation-set-failed err={e}")),
        None => {}
    }
}
