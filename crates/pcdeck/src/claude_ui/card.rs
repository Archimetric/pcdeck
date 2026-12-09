//! Claude 카드 창 (MASTERPLAN-R4 D-8) — R2c 작업 모드 카드의 **틀을 그대로** 쓴다: 배치(`modes_ui::card::layout_measured` —
//! 긴 줄은 실제 글꼴로 재서 감음)·자리(`stack_rects` — 패널 아래, 넘치면 패널 옆, 작업 영역 안)·적중 판정(`hit`)·시험용
//! 버튼 찾기(`button_center`)·글/버튼 모양(`Card`·`CardText`). 창 클래스·창 프로시저·그리기만 따로 둔다(작업 모드 카드 창은
//! 누르면 작업 모드 흐름으로 가므로 섞지 않는다 — 그리기 코드는 `modes_ui/card.rs` 의 `draw` 와 같은 모양).
//!
//! 창 구조(오버레이 플레이북 — 막대의 핵심 위험): `WS_POPUP` + `TOPMOST` + `TOOLWINDOW` + `NOACTIVATE`, `WM_MOUSEACTIVATE` →
//! `MA_NOACTIVATE`(눌러도 다른 앱의 입력 초점을 뺏지 않음), 창 사각형 = 보이는 크기, 둥근 영역, **투명·레이어드 창 없음**,
//! 닫으면 숨기지 않고 `DestroyWindow`(DOM 상주 오버레이처럼 남아 클릭을 삼키는 일이 없게).
//!
//! 버튼은 [닫기] [연결 설정 열기] 둘뿐 — Claude Code 에 무언가 보내는 버튼은 없다(F-04.9).
//! 창 텍스트 = 접근성 이름 = 그린 글자(발표 모드 가림 포함).
//!
//! 이 창은 Claude 홈이 있고 칩이 켜졌을 때만, 칩을 눌렀을 때 만든다(F-04.1 — 창 클래스 등록도 그때만).

use crate::app::{self, UiError};
use crate::modes_ui::card::{Card, CardLayout};
use crate::modes_ui::model::Tone;
use crate::theme::{self, Color};
use crate::win::{self, Font, px};
use windows::Win32::Foundation::{HINSTANCE, HWND, LPARAM, LRESULT, POINT, RECT, WPARAM};
use windows::Win32::Graphics::Gdi::{
    BeginPaint, BitBlt, CreateCompatibleBitmap, CreateCompatibleDC, CreateRoundRectRgn, CreateSolidBrush, DT_CENTER,
    DT_END_ELLIPSIS, DT_LEFT, DT_NOPREFIX, DT_SINGLELINE, DT_TOP, DT_VCENTER, DT_WORDBREAK, DeleteDC, DeleteObject,
    DrawTextW, EndPaint, FillRect, GetStockObject, HDC, HGDIOBJ, InvalidateRect, NULL_PEN, PAINTSTRUCT, RoundRect, SRCCOPY,
    SelectObject, SetBkMode, SetTextColor, SetWindowRgn, TRANSPARENT,
};
use windows::Win32::UI::WindowsAndMessaging::{
    CreateWindowExW, DefWindowProcW, HWND_TOPMOST, IDC_ARROW, LoadCursorW, MA_NOACTIVATE, PostMessageW, RegisterClassW,
    SW_SHOWNOACTIVATE, SWP_NOACTIVATE, SWP_NOMOVE, SWP_NOSIZE, SetWindowPos, ShowWindow, WM_DPICHANGED, WM_ERASEBKGND,
    WM_LBUTTONUP, WM_MOUSEACTIVATE, WM_PAINT, WNDCLASSW, WS_EX_NOACTIVATE, WS_EX_TOOLWINDOW, WS_EX_TOPMOST, WS_POPUP,
};
use windows::core::{PCWSTR, w};

const CLASS: PCWSTR = w!("pcdeck-claude-card");
/// 카드 창 제목 = 접근성 이름의 머리 — 지금 언어.
pub fn title() -> &'static str {
    crate::ui_text::text("native.session.window_title")
}

pub const BTN_CLOSE: u8 = 1;
pub const BTN_SETTINGS: u8 = 2;
/// DPI 가 바뀌어 닫을 때(막대가 다시 배치됨)
pub const BTN_DPI: u8 = 0xfe;

pub fn buttons() -> [(u8, &'static str, bool); 2] {
    [(BTN_CLOSE, super::model::btn_close_label(), true), (BTN_SETTINGS, super::model::btn_settings_label(), true)]
}

/// 창 텍스트 = 접근성 이름 = 그린 글자.
pub fn accessible_text(card: &Card) -> String {
    let mut parts = vec![title().to_owned(), card.text.title.clone()];
    parts.extend(card.text.lines.iter().map(|(l, _)| l.trim().to_owned()));
    parts.push(card.buttons.iter().map(|b| b.label.clone()).collect::<Vec<_>>().join(" · "));
    parts.join(" | ")
}

pub struct CardFonts {
    title: Font,
    body: Font,
}

pub struct ClaudeCardWin {
    pub hwnd: HWND,
    pub dpi: u32,
    pub card: Card,
    pub layout: CardLayout,
    fonts: CardFonts,
}

impl ClaudeCardWin {
    pub fn new(hwnd: HWND, dpi: u32, card: Card, layout: CardLayout) -> ClaudeCardWin {
        ClaudeCardWin {
            hwnd,
            dpi,
            card,
            layout,
            fonts: CardFonts {
                title: win::make_font(dpi, crate::modes_ui::card::TITLE_FONT_DIP, true),
                body: win::make_font(dpi, crate::modes_ui::card::BODY_DIP, false),
            },
        }
    }
}

thread_local! {
    static REGISTERED: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
}

/// 창 클래스 등록(처음 한 번 — 카드를 처음 열 때).
pub fn ensure_class(hinst: HINSTANCE) -> Result<(), UiError> {
    if REGISTERED.with(|r| r.get()) {
        return Ok(());
    }
    let wc = WNDCLASSW {
        lpfnWndProc: Some(card_proc),
        hInstance: hinst,
        hCursor: unsafe { LoadCursorW(None, IDC_ARROW) }.unwrap_or_default(),
        lpszClassName: CLASS,
        ..Default::default()
    };
    if unsafe { RegisterClassW(&wc) } == 0 {
        return Err(UiError { stage: "RegisterClassW(claude-card)", code: win::last_error() as i32 });
    }
    REGISTERED.with(|r| r.set(true));
    Ok(())
}

/// 숨긴 채 만든다. **앱 상태를 빌리지 않은 채로** 부른다.
pub fn create(hinst: HINSTANCE, rect: &RECT, l: &CardLayout) -> Result<HWND, UiError> {
    ensure_class(hinst)?;
    let title = win::wide(title());
    let hwnd = unsafe {
        CreateWindowExW(
            WS_EX_TOPMOST | WS_EX_NOACTIVATE | WS_EX_TOOLWINDOW,
            CLASS,
            PCWSTR(title.as_ptr()),
            WS_POPUP,
            rect.left,
            rect.top,
            rect.right - rect.left,
            rect.bottom - rect.top,
            None,
            None,
            Some(hinst),
            None,
        )
    }
    .map_err(|e| UiError { stage: "CreateWindowExW(claude-card)", code: e.code().0 })?;
    set_region(hwnd, l);
    Ok(hwnd)
}

fn set_region(hwnd: HWND, l: &CardLayout) {
    unsafe {
        let rgn = CreateRoundRectRgn(0, 0, l.w + 1, l.h + 1, l.radius * 2, l.radius * 2);
        // 성공하면 영역은 시스템 소유 — 실패했을 때만 지운다.
        if SetWindowRgn(hwnd, Some(rgn), true) == 0 {
            let _ = DeleteObject(HGDIOBJ(rgn.0));
        }
    }
}

/// 크기·위치·영역을 다시 건다(내용이 바뀌었을 때). **빌림 밖에서.**
pub fn place(hwnd: HWND, rect: &RECT, l: &CardLayout) {
    unsafe {
        let _ = SetWindowPos(
            hwnd,
            Some(HWND_TOPMOST),
            rect.left,
            rect.top,
            rect.right - rect.left,
            rect.bottom - rect.top,
            SWP_NOACTIVATE,
        );
    }
    set_region(hwnd, l);
    unsafe {
        let _ = InvalidateRect(Some(hwnd), None, false);
    }
}

pub fn show(hwnd: HWND) {
    unsafe {
        let _ = ShowWindow(hwnd, SW_SHOWNOACTIVATE);
        let _ = SetWindowPos(hwnd, Some(HWND_TOPMOST), 0, 0, 0, 0, SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE);
    }
}

fn draw_text(hdc: HDC, font: &Font, text: &str, rect: RECT, color: (u8, u8, u8), align: u32) {
    let mut u: Vec<u16> = text.encode_utf16().collect();
    let mut r = rect;
    unsafe {
        let old = SelectObject(hdc, HGDIOBJ(font.0.0));
        SetTextColor(hdc, theme::c(color));
        let fmt = windows::Win32::Graphics::Gdi::DRAW_TEXT_FORMAT(
            DT_SINGLELINE.0 | DT_VCENTER.0 | DT_NOPREFIX.0 | DT_END_ELLIPSIS.0 | align,
        );
        DrawTextW(hdc, &mut u, &mut r, fmt);
        SelectObject(hdc, old);
    }
}

fn draw_text_wrapped(hdc: HDC, font: &Font, text: &str, rect: RECT, color: (u8, u8, u8), top_inset: i32) {
    let mut u: Vec<u16> = text.encode_utf16().collect();
    let mut r = RECT { top: rect.top + top_inset, ..rect };
    unsafe {
        let old = SelectObject(hdc, HGDIOBJ(font.0.0));
        SetTextColor(hdc, theme::c(color));
        let fmt = windows::Win32::Graphics::Gdi::DRAW_TEXT_FORMAT(DT_WORDBREAK.0 | DT_NOPREFIX.0 | DT_LEFT.0 | DT_TOP.0);
        DrawTextW(hdc, &mut u, &mut r, fmt);
        SelectObject(hdc, old);
    }
}

fn fill_round(hdc: HDC, r: RECT, radius: i32, color: (u8, u8, u8)) {
    unsafe {
        let b = CreateSolidBrush(theme::c(color));
        let ob = SelectObject(hdc, HGDIOBJ(b.0));
        let op = SelectObject(hdc, GetStockObject(NULL_PEN));
        let _ = RoundRect(hdc, r.left, r.top, r.right + 1, r.bottom + 1, radius, radius);
        SelectObject(hdc, op);
        SelectObject(hdc, ob);
        let _ = DeleteObject(HGDIOBJ(b.0));
    }
}

fn tone_color(t: Tone) -> (u8, u8, u8) {
    match t {
        Tone::Normal => theme::get(Color::Text),
        Tone::Muted => theme::get(Color::Muted),
        Tone::Warn => theme::level_rgb(pcdeck_core::model::GaugeLevel::Caution),
    }
}

fn draw(hdc: HDC, c: &ClaudeCardWin) {
    let l = &c.layout;
    unsafe {
        let mem = CreateCompatibleDC(Some(hdc));
        let bmp = CreateCompatibleBitmap(hdc, l.w, l.h);
        let old = SelectObject(mem, HGDIOBJ(bmp.0));
        let bg = CreateSolidBrush(theme::c(theme::get(Color::Bg)));
        FillRect(mem, &RECT { left: 0, top: 0, right: l.w, bottom: l.h }, bg);
        let _ = DeleteObject(HGDIOBJ(bg.0));
        SetBkMode(mem, TRANSPARENT);
        draw_text(mem, &c.fonts.title, &c.card.text.title, l.title, theme::get(Color::Text), DT_LEFT.0);
        for (i, ((line, tone), r)) in c.card.text.lines.iter().zip(&l.lines).enumerate() {
            if l.multi.get(i).copied().unwrap_or(false) {
                draw_text_wrapped(mem, &c.fonts.body, line, *r, tone_color(*tone), px(c.dpi, 1.5));
            } else {
                draw_text(mem, &c.fonts.body, line, *r, tone_color(*tone), DT_LEFT.0);
            }
        }
        let rad = px(c.dpi, 8.0);
        for (b, (_, r)) in c.card.buttons.iter().zip(&l.buttons) {
            let (fill, ink) = if b.id == BTN_CLOSE {
                (theme::get(Color::CardAccent), theme::get(Color::OnCardAccent))
            } else {
                (theme::get(Color::CardBtn), theme::get(Color::Text))
            };
            fill_round(mem, *r, rad, fill);
            if let Some(e) = theme::button_edge(theme::BtnState::Normal) {
                win::stroke_round_styled(mem, *r, rad, c.dpi, e.color, e.dashed);
            }
            draw_text(mem, &c.fonts.body, &b.label, *r, ink, DT_CENTER.0);
        }
        if let Some(e) = theme::edge() {
            win::stroke_round(mem, RECT { left: 0, top: 0, right: l.w - 1, bottom: l.h - 1 }, l.radius * 2, c.dpi, e);
        }
        let _ = BitBlt(hdc, 0, 0, l.w, l.h, Some(mem), 0, 0, SRCCOPY);
        SelectObject(mem, old);
        let _ = DeleteObject(HGDIOBJ(bmp.0));
        let _ = DeleteDC(mem);
    }
}

fn post(id: u8) {
    unsafe {
        let _ = PostMessageW(
            Some(app::main_hwnd()),
            crate::app::WM_APP_CLAUDE,
            WPARAM(super::MSG_CARD_BASE | usize::from(id)),
            LPARAM(0),
        );
    }
}

fn on_click(hwnd: HWND, lparam: LPARAM) {
    let pt = POINT { x: (lparam.0 & 0xffff) as i16 as i32, y: ((lparam.0 >> 16) & 0xffff) as i16 as i32 };
    let Some(Some(id)) = app::with(|a| {
        let c = a.claude.card.as_ref().filter(|c| c.hwnd == hwnd)?;
        crate::modes_ui::card::hit(&c.layout, &c.card, pt)
    }) else {
        return;
    };
    app::log(&format!("claude-card-click button={id}"));
    app::click_log(&format!("claude-card button={id}"));
    post(id);
}

unsafe extern "system" fn card_proc(hwnd: HWND, msg: u32, wparam: WPARAM, lparam: LPARAM) -> LRESULT {
    match msg {
        WM_PAINT => {
            let mut ps = PAINTSTRUCT::default();
            let hdc = unsafe { BeginPaint(hwnd, &mut ps) };
            app::with(|a| {
                if let Some(c) = a.claude.card.as_ref().filter(|c| c.hwnd == hwnd) {
                    draw(hdc, c);
                }
            });
            unsafe {
                let _ = EndPaint(hwnd, &ps);
            }
            LRESULT(0)
        }
        WM_ERASEBKGND => LRESULT(1),
        WM_MOUSEACTIVATE => LRESULT(MA_NOACTIVATE as isize),
        WM_LBUTTONUP => {
            on_click(hwnd, lparam);
            LRESULT(0)
        }
        WM_DPICHANGED => {
            post(BTN_DPI);
            LRESULT(0)
        }
        _ => unsafe { DefWindowProcW(hwnd, msg, wparam, lparam) },
    }
}
