//! 막대·패널 창의 수명과 보이기 — 보이기/숨기기 맞춤, 전체 화면 양보(F-01.7), 패널 열기/닫기, 막대 다시 만들기.
//!
//! 창을 만들고 부수고 보이는 Win32 호출은 모두 앱 상태를 빌리지 않은 채로 한다(머리말 규칙 1).

use super::settings_apply::apply_settings;
use super::view::refresh_tray;
use super::{log, with};
use crate::bar::{self, BarState};
use crate::notify::flow::{close_bubble, flush_pending_bubble};
use crate::panel::{self, PanelState};
use crate::{fullscreen, win};
use windows::Win32::UI::WindowsAndMessaging::{DestroyWindow, IsWindow, IsWindowVisible};

/// 막대·패널 보이기/숨기기를 지금 상태에 맞춘다.
pub fn apply_visibility() {
    let Some(Some((hwnd, want, pending))) =
        with(|a| a.bar.as_ref().map(|b| (b.hwnd, a.bar_should_show(), b.selfcheck_pending)))
    else {
        return;
    };
    let visible = unsafe { IsWindowVisible(hwnd) }.as_bool();
    if want && !visible {
        let fg_before = unsafe { windows::Win32::UI::WindowsAndMessaging::GetForegroundWindow() };
        bar::show(hwnd);
        let fg_after = unsafe { windows::Win32::UI::WindowsAndMessaging::GetForegroundWindow() };
        log(&format!("bar-visible on foreground_changed={} {}", fg_before != fg_after, win::describe_styles(hwnd)));
        // 숨겼다 다시 보인 뒤에도 캡처 제외가 그대로인지 다시 읽어 확인한다(빠졌으면 다시 건다).
        let want_exclude = with(|a| a.settings.capture_exclude).unwrap_or(true);
        let now = win::affinity_readback(hwnd);
        if want_exclude && now != Some(win::AFFINITY_EXCLUDE) {
            let aff = win::apply_capture_exclude(hwnd, true);
            log(&format!("capture-exclude-reapplied before={now:?} {}", aff.describe()));
            with(|a| a.capture.bar = Some(aff));
        }
        if pending {
            bar::self_check("deferred");
        }
        flush_pending_bubble();
        crate::modes_ui::flow::on_bar_visibility(true);
    } else if !want && visible {
        close_panel("bar_hidden");
        // 말풍선도 막대와 함께 숨는다 — 알림이 아직 열려 있으면 막대가 다시 보일 때 띄운다
        if let Some(p) = close_bubble("bar_hidden") {
            with(|a| a.pending_bubble = Some(p));
        }
        // 작업 모드: 미리보기는 취소, 모드 말풍선은 줄로 돌려 막대가 다시 보일 때 띄운다
        crate::modes_ui::flow::on_bar_visibility(false);
        bar::hide(hwnd);
        log("bar-visible off");
    }
    // 띠(R7 S6): 사용자 숨김·자기 검사 실패면 AppBar 등록을 풀고, 다시 보이면 다시 등록한다(빈 띠 자리를 남기지 않게)
    bar::sync_appbar("visibility");
    refresh_tray();
}

/// 전체 화면 양보 (F-01.7). 1초마다 + 띠의 `ABN_FULLSCREENAPP` 직후. 막대가 놓인 모니터 기준(R7 S6 — F-13.1).
pub fn check_fullscreen() {
    let Some((own, was, fg_override)) = with(|a| (a.own_hwnds(), a.hide.fullscreen, a.fg_override.map(win::from_raw))) else { return };
    let Some((mon, mrect, _)) = bar::monitor_now() else { return };
    let (d, quns, class) = fullscreen::probe(mon, &mrect, &own, fg_override);
    // 띠면 AppBar 의 전체 화면 알림을 더한다(알림 상태가 없으면 d.hide 그대로)
    let hide = bar::abn_step(d.hide, d.reason);
    let reason = if hide && !d.hide { "appbar_fullscreenapp" } else { d.reason };
    with(|a| a.last_fullscreen = (quns, class.clone(), reason));
    if hide != was {
        with(|a| a.hide.fullscreen = hide);
        log(&format!("fullscreen-yield hide={hide} reason={reason} quns={quns:?} foreground_class={class}"));
        if hide {
            close_panel("fullscreen");
        }
        apply_visibility();
    }
}

pub fn open_panel(reason: &str) {
    // 말풍선과 패널은 같은 자리(막대 아래) — 패널을 열면 말풍선은 접어 두고 패널이 닫히면 다시 띄운다
    if with(|a| a.panel.is_none() && a.bubble.is_some() && !a.quitting) == Some(true)
        && let Some(p) = close_bubble("panel_opening")
    {
        with(|a| a.pending_bubble = Some(p));
    }
    let Some(Some((geom, want_capture, content, hinst, claude))) = with(|a| {
        if a.panel.is_some() || a.quitting {
            return None;
        }
        let b = a.bar.as_ref()?;
        if !unsafe { IsWindowVisible(b.hwnd) }.as_bool() {
            return None;
        }
        let geom = b.geometry;
        let now = pcdeck_core::now_ms();
        let today = crate::agenda_ui::today(&a.modes.presets, a.presentation_active, true);
        let content = a.deck_content(now, &today);
        Some((geom, a.settings.capture_exclude, content, a.hinst, a.claude.enabled))
    }) else {
        return;
    };
    let fg_before = unsafe { windows::Win32::UI::WindowsAndMessaging::GetForegroundWindow() };
    // R7-S1: 덱 폭은 작업 영역에 맞춘다(좁으면 줄이고, 더 좁으면 2칸) — 배치는 여기서 한 번 정해 창 영역·그리기·버튼 판정이 같이 쓴다.
    // R7 S6: 막대가 놓인 모니터의 작업 영역(띠면 띠를 뺀 영역). 기준 자리 `pill_rect` 는 띠면 띠 가운데 360 DIP.
    let work = bar::monitor_now().map(|m| m.2);
    let layout = panel::model::layout(geom.dpi, work.map(|w| w.right - w.left), claude);
    let rect = panel::model::panel_rect(geom.pill_rect(), &layout, work);
    let hwnd = match panel::create(hinst, &rect, &layout) {
        Ok(h) => h,
        Err(e) => {
            log(&format!("panel-create-failed {e}"));
            return;
        }
    };
    let aff = win::apply_capture_exclude(hwnd, want_capture);
    let text = panel::model::accessible_text(&content, None);
    let (cols, w, h) = (layout.cols, layout.w, layout.h);
    with(|a| {
        a.panel = Some(PanelState::new(hwnd, layout, content));
        a.capture.panel = Some(aff);
    });
    bar::set_text_and_redraw(hwnd, &text);
    crate::widgets_ui::on_panel_created(hwnd); // 메모 입력 칸(자식 EDIT) — 보이기 전에
    panel::show(hwnd);
    let fg_after = unsafe { windows::Win32::UI::WindowsAndMessaging::GetForegroundWindow() };
    let (kind, rbox) = win::region_box(hwnd);
    log(&format!(
        "panel-created reason={reason} hwnd=0x{:x} rect={} deck_w={w} deck_h={h} cols={cols} work={} rgn_type={kind} rgn_box={} {} {} foreground_changed={}",
        win::raw(hwnd),
        win::rect_str(&win::window_rect(hwnd)),
        work.map(|r| win::rect_str(&r)).unwrap_or_default(),
        win::rect_str(&rbox),
        win::describe_styles(hwnd),
        aff.describe(),
        fg_before != fg_after
    ));
    crate::modes_ui::flow::relayout_cards(); // 미리보기·모드 말풍선을 패널 아래로
}

pub fn close_panel(reason: &str) {
    crate::claude_ui::on_panel_closed(reason); // Claude 카드(R4-T4a)는 패널과 함께 닫는다(파괴 — 숨긴 채 남지 않음)
    crate::widgets_ui::on_panel_closing(); // 저장하지 않은 입력 칸 글자는 메모리에만 (빌림 밖 — WM_GETTEXT)
    let Some(Some(p)) = with(|a| a.panel.take()) else { return };
    let hwnd = p.hwnd;
    unsafe {
        let _ = DestroyWindow(hwnd);
    }
    let alive = unsafe { IsWindow(Some(hwnd)) }.as_bool();
    log(&format!("panel-destroyed reason={reason} hwnd=0x{:x} is_window_after={alive}", win::raw(hwnd)));
    drop(p);
    if reason != "quit" && reason != "bar_hidden" && reason != "fullscreen" {
        flush_pending_bubble();
    }
    crate::modes_ui::flow::relayout_cards();
}

/// 막대 다시 만들기·다시 시도 (트레이 "막대 다시 만들기"·"막대 다시 시도", 시험 `bar retry`).
pub(super) fn retry_bar() {
    let need_create = with(|a| a.bar.is_none()).unwrap_or(false);
    if need_create {
        let hinst = with(|a| a.hinst);
        if let Some(h) = hinst {
            match bar::create(h) {
                Ok(hwnd) => {
                    with(|a| {
                        a.bar = Some(BarState::new(hwnd, a.drive.clone()));
                        a.bar_error = None;
                    });
                    apply_settings("bar_recreated");
                }
                Err(e) => {
                    log(&format!("bar-create-failed {e}"));
                    return;
                }
            }
        }
    }
    with(|a| a.hide.hit_test_failed = false);
    bar::relayout(None, "retry");
    apply_visibility();
}
