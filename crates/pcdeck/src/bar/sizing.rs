//! 막대 크기·위치의 Win32 쪽 (R-047) — 최소 폭 재기(실제 글꼴), 누름·끌기·놓음·취소, 커서, 설정 저장. 판정은 순수 계산 [`super::drag`],
//! 배치는 [`super::relayout`]. 왜 시스템 크기 조정 루프가 아니라 `SetCapture` 인가·대조한 공식 문서는 `bar/mod.rs` 머리말 "크기·위치".

use super::*;
use windows::Win32::UI::Input::KeyboardAndMouse::{GetAsyncKeyState, ReleaseCapture, SetCapture, VK_ESCAPE, VK_LBUTTON, VK_RBUTTON};
use windows::Win32::UI::WindowsAndMessaging::{
    GetSystemMetrics, IDC_SIZEALL, IDC_SIZENESW, IDC_SIZENS, IDC_SIZENWSE, IDC_SIZEWE, SM_CXDRAG, SM_CYDRAG, SM_SWAPBUTTON, SetCursor,
};

thread_local! {
    /// 최소 폭 기억 (DPI, 높이 DIP, 언어) → px. 글꼴을 만들어 글자를 재므로 끄는 동안 움직일 때마다 다시 재지 않는다.
    static MIN_W: std::cell::RefCell<Vec<(u32, u32, pcdeck_core::i18n::Lang, i32)>> = const { std::cell::RefCell::new(Vec::new()) };
}

/// 그 높이·DPI 에서 알약의 최소 폭 (px, R-047) — 빼지 않는 조각(발표 고리 · 메모리 글자 · 점 · 상태 글자 · 모드 칩
/// "일괄 최적화 ② 59분" · 직접 확인 — `verify` 의 D-7 최악 폭과 같은 모드 글자)이 실제 글꼴로 잘리지 않는 폭. `layout::min_width_px` 가
/// 바닥(80 DIP)·천장(기본 폭 360 DIP × 높이/28 — 기본 크기는 R-047 이전 그대로)을 건다. 지금 언어로 잰다.
pub(super) fn min_width_for(m: layout::Metric) -> i32 {
    let lang = ui_text::lang();
    let hit = MIN_W.with(|c| c.borrow().iter().find(|e| e.0 == m.dpi && e.1 == m.h_dip && e.2 == lang).map(|e| e.3));
    if let Some(v) = hit {
        return v;
    }
    let v = measure_min_width(m);
    MIN_W.with(|c| {
        let mut c = c.borrow_mut();
        if c.len() >= 64 {
            c.clear();
        }
        c.push((m.dpi, m.h_dip, lang, v));
    });
    v
}

pub(super) fn measure_min_width(m: layout::Metric) -> i32 {
    let fonts = BarFonts::for_metric(m);
    let dc = win::ScreenDc::new();
    let measure = |s: &layout::Seg| win::text_width(dc.0, fonts.for_role(s.font), &s.text);
    let mode = crate::modes_ui::model::BarMode {
        text: crate::modes_ui::model::elapsed_text_bar(&crate::modes_ui::model::optimize_close_title(), 59),
        attention: Some(String::new()),
    };
    // 실제로 함께 나올 수 있는 조합만 — 값이 있으면 100% + 정상·주의·위험, "알 수 없음" 은 값이 없을 때라 "메모리 —" 와 함께
    // (`worst_case_with_timer_keeps_timer_at_each_dpi` 의 판단과 같다. "알 수 없음 + 100%" 는 만들어 낸 조합이라 넣지 않는다)
    let mut core = 0;
    for (commit_percent, level) in
        [(Some(100), GaugeLevel::Normal), (Some(100), GaugeLevel::Caution), (Some(100), GaugeLevel::Danger), (None, GaugeLevel::Unknown)]
    {
        let view = BarView { commit_percent, level, disk_chip_free_gb: None, presentation_mode: true };
        let segs = layout::segments_full(&view, "C:", GaugeLevel::Normal, false, Some(&mode), None, None);
        core = core.max(layout::core_width(&segs, measure, m));
    }
    layout::min_width_px(m, core)
}

fn cursor_pos() -> Option<POINT> {
    let mut pt = POINT::default();
    unsafe { GetCursorPos(&mut pt) }.is_ok().then_some(pt)
}

/// 왼쪽 버튼을 누르고 있는가 (물리 버튼 — 좌우를 바꿨으면 물리 오른쪽, 모듈 머리말 ④)
fn left_button_down() -> bool {
    let vk = if unsafe { GetSystemMetrics(SM_SWAPBUTTON) } != 0 { VK_RBUTTON } else { VK_LBUTTON };
    key_down(vk.0)
}

fn key_down(vk: u16) -> bool {
    (unsafe { GetAsyncKeyState(i32::from(vk)) } as u16) & 0x8000 != 0
}

pub(super) fn pressing() -> bool {
    app::with(|a| a.bar.as_ref().is_some_and(|b| b.press.is_some())).unwrap_or(false)
}

/// 누름 끝 — 끌기 타이머를 끄고 캡처를 놓는다. 부르기 전에 누름 상태를 비워 둔다(`WM_CAPTURECHANGED` 가 취소로 보지 않게). 상태를 빌리지 않은 채로.
pub(super) fn end_capture(hwnd: HWND) {
    unsafe {
        let _ = KillTimer(Some(hwnd), TIMER_DRAG);
        let _ = ReleaseCapture();
    }
}

/// `WM_LBUTTONDOWN`: 누른 자리를 기억하고 캡처·끌기 타이머를 건다. 동작(클릭)은 놓을 때.
pub(super) fn begin_press(hwnd: HWND, lparam: LPARAM) {
    let x = (lparam.0 & 0xffff) as i16 as i32;
    let y = ((lparam.0 >> 16) & 0xffff) as i16 as i32;
    let cursor = cursor_pos().unwrap_or_else(|| {
        let mut p = POINT { x, y };
        unsafe {
            let _ = windows::Win32::Graphics::Gdi::ClientToScreen(hwnd, &mut p);
        }
        p
    });
    let started = app::with(|a| {
        let base = a.settings.bar_size;
        let b = a.bar.as_mut()?;
        if b.press.is_some() {
            return None; // 이미 누르는 중 — 겹친 누름은 무시
        }
        let g = b.geometry;
        let zone = if is_wide() { drag::Zone::ClickOnly } else { drag::zone_at(g.shape, x, y, g.width(), g.pill_h, g.dpi) };
        b.press = Some(drag::Press::new(zone, cursor, x, g.rect, g.dpi, b.placed.rect, g.shape, base));
        Some(zone)
    })
    .flatten();
    let Some(zone) = started else { return };
    unsafe {
        let _ = KillTimer(Some(hwnd), TIMER_HOVER);
        SetCapture(hwnd);
        SetTimer(Some(hwnd), TIMER_DRAG, DRAG_POLL_MS, None);
    }
    app::log(&format!("bar-press zone={zone:?} x={x} y={y}"));
}

/// 누른 채 움직임 (`WM_MOUSEMOVE`·끌기 타이머): 문턱을 넘으면 끌기 시작, 새 값이면 창을 옮긴다(설정은 아직 쓰지 않는다).
pub(super) fn drag_move(hwnd: HWND) {
    let Some(now) = cursor_pos() else { return };
    let Some(Some(mut press)) = app::with(|a| a.bar.as_ref().and_then(|b| b.press)) else { return };
    let threshold = unsafe { (GetSystemMetrics(SM_CXDRAG), GetSystemMetrics(SM_CYDRAG)) };
    let dpi = press.dpi;
    let step = press.on_move(now, threshold, |h| min_width_for(layout::Metric::new(dpi, h)));
    // 새 사각형 (상태를 빌리지 않은 채로 — 최소 폭은 글꼴을 만들어 잰다)
    let plan = step.changed.map(|size| {
        let m = layout::Metric::new(dpi, size.height_dip);
        let g = match press.shape {
            BarShape::Pill => layout::pill_geometry(dpi, press.monitor, size, min_width_for(m), false),
            BarShape::Strip => layout::strip_geometry(dpi, size.height_dip, press.rect),
        };
        (g, m)
    });
    let applied = app::with(|a| {
        let b = a.bar.as_mut()?;
        b.press.as_ref()?; // 그사이 끝나거나 취소됐다(다시 배치 등) — 아무것도 하지 않는다
        b.press = Some(press);
        if let Some((g, m)) = plan {
            if b.fonts.as_ref().map(BarFonts::metric) != Some(m) {
                b.fonts = Some(BarFonts::for_metric(m));
            }
            b.geometry = g;
            b.gate.invalidate();
        }
        Some(())
    })
    .flatten();
    if applied.is_none() {
        return;
    }
    if step.began {
        unsafe {
            let _ = KillTimer(Some(hwnd), TIMER_HOVER);
        }
        app::close_panel("bar_drag");
        app::log(&format!("bar-drag-start zone={:?}", press.zone));
    }
    if press.dragging {
        set_zone_cursor(press.zone, true);
    }
    if let Some((g, _)) = plan {
        apply_geometry(hwnd, &g);
        invalidate(hwnd);
    }
}

/// 놓음 (`WM_LBUTTONUP`·끌기 타이머가 본 버튼 놓임): 끌지 않았으면 클릭, 끌어서 바뀌었으면 설정에 한 번 저장.
pub(super) fn finish_press(hwnd: HWND, why: &str) {
    let Some(Some(press)) = app::with(|a| a.bar.as_mut().and_then(|b| b.press.take())) else { return };
    end_capture(hwnd);
    match press.on_release() {
        drag::Release::Click { x } => {
            // ③ Claude 칩 위면 패널 + Claude 카드 (D-8), 그 밖은 패널 열기/닫기
            app::perform(if claude_chip_hit(x) { Action::ClaudeChip } else { Action::TogglePanel });
        }
        drag::Release::Commit(size) => {
            app::log(&format!(
                "bar-drag-end reason={why} zone={:?} size_dip={}x{} center_permille={}",
                press.zone, size.width_dip, size.height_dip, size.center_permille
            ));
            save_size(size);
        }
        drag::Release::Unchanged => app::log(&format!("bar-drag-end reason={why} zone={:?} unchanged", press.zone)),
    }
}

/// 취소 (Esc·오른쪽 버튼·캡처 잃음): 끌어서 바꾼 화면을 설정 값(그대로)으로 되돌린다. 설정은 쓰지 않는다.
pub(super) fn cancel_press(hwnd: HWND, why: &str) {
    let Some(Some(press)) = app::with(|a| a.bar.as_mut().and_then(|b| b.press.take())) else { return };
    end_capture(hwnd);
    let restore = press.needs_restore();
    app::log(&format!("bar-drag-cancel reason={why} zone={:?} restore={restore}", press.zone));
    if restore && !relayout(None, "drag_cancel") {
        unsafe {
            let _ = PostMessageW(Some(hwnd), WM_APP_RELAYOUT, WPARAM(0), LPARAM(0));
        }
    }
}

/// 끌기 타이머: Esc → 취소, 버튼이 놓였는데 `WM_LBUTTONUP` 을 못 받았으면(창 밖에서 놓음) 놓음 처리, 아니면 커서 따라가기.
pub(super) fn drag_poll(hwnd: HWND) {
    if !pressing() {
        unsafe {
            let _ = KillTimer(Some(hwnd), TIMER_DRAG);
        }
        return;
    }
    if key_down(VK_ESCAPE.0) {
        cancel_press(hwnd, "escape");
    } else if !left_button_down() {
        finish_press(hwnd, "button_released");
    } else {
        drag_move(hwnd);
    }
}

/// 자리에 맞는 커서 — 가장자리는 크기 조정 커서, 가운데는 옮기는 동안만 이동 커서. 바꿨으면 true.
fn set_zone_cursor(zone: drag::Zone, dragging: bool) -> bool {
    let id = match zone {
        drag::Zone::Left | drag::Zone::Right => IDC_SIZEWE,
        drag::Zone::Bottom => IDC_SIZENS,
        drag::Zone::BottomLeft => IDC_SIZENESW,
        drag::Zone::BottomRight => IDC_SIZENWSE,
        drag::Zone::Move if dragging => IDC_SIZEALL,
        drag::Zone::Move | drag::Zone::ClickOnly => return false,
    };
    match unsafe { LoadCursorW(None, id) } {
        Ok(c) => {
            unsafe {
                SetCursor(Some(c));
            }
            true
        }
        Err(_) => false,
    }
}

/// `WM_SETCURSOR`(막대 안): 지금 커서 자리 → 커서. 끄는 중이면 그 끌기의 커서.
pub(super) fn on_set_cursor(hwnd: HWND) -> bool {
    let Some(mut p) = cursor_pos() else { return false };
    unsafe {
        let _ = windows::Win32::Graphics::Gdi::ScreenToClient(hwnd, &mut p);
    }
    let pick = app::with(|a| {
        let b = a.bar.as_ref()?;
        if let Some(pr) = b.press.filter(|pr| pr.dragging) {
            return Some((pr.zone, true));
        }
        let g = b.geometry;
        let zone = if is_wide() { drag::Zone::ClickOnly } else { drag::zone_at(g.shape, p.x, p.y, g.width(), g.pill_h, g.dpi) };
        Some((zone, false))
    })
    .flatten();
    pick.is_some_and(|(zone, dragging)| set_zone_cursor(zone, dragging))
}

/// 끌어서 바꾼 크기·위치를 설정에 쓴다(바뀐 키만, 놓을 때 한 번). 적용(다시 배치·자기 검사·ack)은 설정 적용 길이 한다.
fn save_size(size: layout::BarSize) {
    use pcdeck_core::settings::store;
    let now = pcdeck_core::now_ms();
    let r = app::with(|a| {
        let mut wrote = 0usize;
        for (key, value) in size.values() {
            if store::entry(a.db.conn(), key).is_ok_and(|e| e.value == value) {
                continue;
            }
            store::set(a.db.conn(), key, &value, now)?;
            wrote += 1;
        }
        Ok::<usize, pcdeck_core::settings::SettingError>(wrote)
    });
    match r {
        Some(Ok(n)) => {
            app::log(&format!("bar-size-saved keys={n}"));
            app::notify_settings_changed();
        }
        Some(Err(e)) => {
            app::log(&format!("bar-size-save-failed err={e}"));
            relayout(None, "drag_save_failed");
        }
        None => {
            app::log("bar-size-save-failed err=state_busy");
            relayout(None, "drag_save_failed");
        }
    }
}
