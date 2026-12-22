//! 작업 모드 카드 창 — 미리보기(F-02.3)와 모드 말풍선(결과·복구·트리거·카운트다운)이 같은 창 모양을 쓴다.
//!
//! 창 구조는 막대·패널·알림 말풍선과 같다(오버레이 플레이북): `WS_POPUP` + `TOPMOST` + `TOOLWINDOW` + `NOACTIVATE`,
//! `WM_MOUSEACTIVATE` → `MA_NOACTIVATE`(눌러도 다른 앱의 입력 초점을 뺏지 않고 클릭은 그대로 온다), 창 사각형 = 보이는
//! 크기, 둥근 영역, 투명·레이어드 창 없음. 버튼은 직접 그린다(표준 BUTTON 은 초점을 가져간다).
//! 내용이 바뀌면(미리보기 "만드는 중" → 내용, 카운트다운 숫자) 같은 창의 크기·영역을 새로 건다.
//! 카드 너비에 들어가지 않는 줄(일괄 최적화의 F-18.4 문구 등)은 잘라 "…" 로 끝내지 않고 **줄바꿈**한다 — 띄울 때
//! 실제 글꼴로 높이를 재서(`layout_measured`, `DT_CALCRECT | DT_WORDBREAK`) 그 줄의 칸을 늘린다(R2c-T3a).
//!
//! 버튼은 오른쪽 정렬 한 줄이고, [`Card::with_row`] 로 다음 줄을 더하거나 한 줄에 들어가지 않으면 다음 줄로 넘긴다. 본문 줄도
//! [`Card::clicks`] 에 번호를 주면 버튼처럼 누를 수 있다(기준 상태 미리보기의 앱 줄, R-048).
//!
//! 누르면 주 창에 `WM_APP_MODE_UI`(wParam = 종류 << 8 | 버튼 번호)를 게시하고, 주 창이 `modes_ui::flow` 를 부른다.
//! 창 텍스트 = 접근성 이름 = 그린 글자(발표 모드 가림 포함).

use super::model::CardText;
use crate::app::{self, UiError, WM_APP_MODE_UI};
use crate::gdi_draw::{MemDc, Wrap, draw_line, draw_wrapped, fill_rect, fill_round, tone_color};
use crate::theme::{self, Color};
use crate::win::{self, Font, px};
use windows::Win32::Foundation::{HINSTANCE, HWND, LPARAM, LRESULT, POINT, RECT, WPARAM};
use windows::Win32::Graphics::Gdi::{
    BeginPaint, CreateRoundRectRgn, DT_CALCRECT, DT_CENTER, DT_LEFT, DT_NOPREFIX, DT_WORDBREAK, DeleteObject, DrawTextW,
    EndPaint, HDC, HGDIOBJ, InvalidateRect, PAINTSTRUCT, SelectObject, SetBkMode, SetWindowRgn, TRANSPARENT,
};
use windows::Win32::UI::WindowsAndMessaging::{
    CreateWindowExW, DefWindowProcW, HWND_TOPMOST, IDC_ARROW, KillTimer, LoadCursorW, MA_NOACTIVATE, PostMessageW,
    RegisterClassW, SW_SHOWNOACTIVATE, SWP_NOACTIVATE, SetTimer, SetWindowPos, ShowWindow, WM_DPICHANGED,
    WM_ERASEBKGND, WM_LBUTTONUP, WM_MOUSEACTIVATE, WM_PAINT, WM_TIMER, WNDCLASSW, WS_EX_NOACTIVATE, WS_EX_TOOLWINDOW,
    WS_EX_TOPMOST, WS_POPUP,
};
use windows::core::{PCWSTR, w};

const CARD_CLASS: PCWSTR = w!("pcdeck-mode-card");
const TIMER_AUTO: usize = 40;
/// 시간 초과를 알릴 때 쓰는 버튼 번호
pub const BTN_TIMEOUT: u8 = 0xff;
/// DPI 가 바뀌어 닫을 때
pub const BTN_DPI: u8 = 0xfe;

/// 카드 종류 (같은 시점에 각각 하나).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CardKind {
    Preview = 1,
    Bubble = 2,
}

impl CardKind {
    pub fn from_raw(v: usize) -> Option<CardKind> {
        match v {
            1 => Some(CardKind::Preview),
            2 => Some(CardKind::Bubble),
            _ => None,
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CardButton {
    pub id: u8,
    pub label: String,
    pub enabled: bool,
    /// 이 버튼부터 새 줄
    pub new_row: bool,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Card {
    pub text: CardText,
    pub buttons: Vec<CardButton>,
    /// 누를 수 있는 본문 줄: (줄 순서, 번호)
    pub clicks: Vec<(usize, u8)>,
}

impl Card {
    pub fn new(text: CardText, buttons: &[(u8, &str, bool)]) -> Card {
        Card { text, buttons: Vec::new(), clicks: Vec::new() }.with_row(buttons)
    }

    /// 버튼 한 줄을 더한다.
    pub fn with_row(mut self, buttons: &[(u8, &str, bool)]) -> Card {
        let first = !self.buttons.is_empty();
        self.buttons.extend(buttons.iter().enumerate().map(|(i, (id, l, e))| CardButton {
            id: *id,
            label: (*l).to_owned(),
            enabled: *e,
            new_row: first && i == 0,
        }));
        self
    }

    /// 창 텍스트 = 접근성 이름 = 그린 글자.
    pub fn accessible_text(&self, kind: CardKind) -> String {
        let mut parts = vec![card_window_title(kind).to_owned(), self.text.title.clone()];
        parts.extend(self.text.lines.iter().map(|(l, _)| l.trim().to_owned()));
        let labels: Vec<String> = self
            .buttons
            .iter()
            .map(|b| if b.enabled { b.label.clone() } else { crate::ui_text::format("native.common.not_pressable", &[("label", &b.label)]) })
            .collect();
        parts.push(labels.join(" · "));
        parts.join(" | ")
    }
}

/// 카드 창 제목 = 접근성 이름의 머리 — 지금 언어.
pub fn card_window_title(kind: CardKind) -> &'static str {
    crate::ui_text::text(match kind {
        CardKind::Preview => "native.modes.card.title_preview",
        CardKind::Bubble => "native.modes.card.title_notice",
    })
}

#[derive(Clone, Debug, PartialEq)]
pub struct CardLayout {
    pub w: i32,
    pub h: i32,
    pub title: RECT,
    pub lines: Vec<RECT>,
    /// 줄마다: 여러 줄로 감아 그리는가 (한 줄에 들어가지 않아 칸을 늘린 줄)
    pub multi: Vec<bool>,
    pub buttons: Vec<(u8, RECT)>,
    pub radius: i32,
}

pub const TITLE_DIP: f64 = 22.0;
pub const LINE_DIP: f64 = 18.0;
pub const BTN_H_DIP: f64 = 26.0;
pub const PAD_DIP: f64 = 12.0;
/// 본문 글자 높이 (DIP) — 그리기와 재기가 같은 값을 쓴다
pub const BODY_DIP: f64 = 11.5;
pub const TITLE_FONT_DIP: f64 = 12.5;

/// 버튼 너비 (DIP): 글자 폭에 비례(한글 12·영문 7), 최소 56.
fn button_w_dip(label: &str) -> f64 {
    let text: f64 = label.chars().map(|c| if c.is_ascii() { 7.0 } else { 12.0 }).sum();
    (text + 22.0).max(56.0)
}

/// 버튼을 줄로 나눈다: `new_row` 에서, 그리고 `width`(물리 px)를 넘는 버튼에서 새 줄(한 줄에 적어도 하나).
fn button_rows(dpi: u32, width: i32, buttons: &[CardButton]) -> Vec<&[CardButton]> {
    let mut rows = Vec::new();
    let (mut start, mut used) = (0, 0);
    for (i, b) in buttons.iter().enumerate() {
        let bw = px(dpi, button_w_dip(&b.label));
        if i > start && (b.new_row || used + px(dpi, 6.0) + bw > width) {
            rows.push(&buttons[start..i]);
            (start, used) = (i, bw);
        } else {
            used += bw + if i > start { px(dpi, 6.0) } else { 0 };
        }
    }
    rows.push(&buttons[start..]);
    rows
}

/// `w` = 창 너비(물리 px, 막대 알약과 같은 너비). 줄바꿈 없이 한 줄씩 — 단위 시험용(화면은 [`layout_measured`]).
#[cfg(test)]
pub fn layout(dpi: u32, w: i32, card: &Card) -> CardLayout {
    layout_with(dpi, w, card, |_, _| None)
}

/// 띄울 때 쓰는 배치: 본문 글꼴로 줄마다 감은 높이를 재서, 한 줄에 들어가지 않는 줄은 칸을 늘리고 감아 그린다.
pub fn layout_measured(dpi: u32, w: i32, card: &Card) -> CardLayout {
    let dc = win::ScreenDc::new();
    let font = win::make_font(dpi, BODY_DIP, false);
    let one = wrapped_height(dc.0, &font, "가Ag", i32::MAX / 4); // text-exempt: 글자 높이 재기용 견본(화면 글자 아님)
    layout_with(dpi, w, card, |text, width| {
        let h = wrapped_height(dc.0, &font, text, width);
        (one > 0 && h > one + one / 2).then_some(h)
    })
}

/// `font` 로 너비 `width` 안에 단어 단위로 감아 그렸을 때의 높이(물리 px).
fn wrapped_height(hdc: HDC, font: &Font, text: &str, width: i32) -> i32 {
    let mut u: Vec<u16> = text.encode_utf16().collect();
    let mut r = RECT { left: 0, top: 0, right: width.max(1), bottom: 0 };
    unsafe {
        let old = SelectObject(hdc, HGDIOBJ(font.0.0));
        let fmt = windows::Win32::Graphics::Gdi::DRAW_TEXT_FORMAT(DT_CALCRECT.0 | DT_WORDBREAK.0 | DT_NOPREFIX.0 | DT_LEFT.0);
        DrawTextW(hdc, &mut u, &mut r, fmt);
        SelectObject(hdc, old);
    }
    r.bottom - r.top
}

/// `wrap(줄 글, 줄 너비 px)` = 한 줄에 들어가지 않으면 감은 높이(px), 들어가면 `None`.
pub fn layout_with(dpi: u32, w: i32, card: &Card, wrap: impl Fn(&str, i32) -> Option<i32>) -> CardLayout {
    let p = |v: f64| px(dpi, v);
    let pad = p(PAD_DIP);
    let mut y = p(8.0);
    let title = RECT { left: pad, top: y, right: w - pad, bottom: y + p(TITLE_DIP) };
    y = title.bottom;
    let mut lines = Vec::with_capacity(card.text.lines.len());
    let mut multi = Vec::with_capacity(card.text.lines.len());
    for (text, _) in &card.text.lines {
        let h = match wrap(text, w - 2 * pad) {
            Some(h) => {
                multi.push(true);
                h.max(p(LINE_DIP)) + p(3.0)
            }
            None => {
                multi.push(false);
                p(LINE_DIP)
            }
        };
        lines.push(RECT { left: pad, top: y, right: w - pad, bottom: y + h });
        y += h;
    }
    let mut buttons = Vec::new();
    if !card.buttons.is_empty() {
        y += p(8.0);
        for (i, row) in button_rows(dpi, w - 2 * pad, &card.buttons).into_iter().enumerate() {
            if i > 0 {
                y += p(6.0);
            }
            let start = buttons.len();
            let mut right = w - pad;
            for b in row.iter().rev() {
                let bw = p(button_w_dip(&b.label));
                buttons.push((b.id, RECT { left: right - bw, top: y, right, bottom: y + p(BTN_H_DIP) }));
                right -= bw + p(6.0);
            }
            buttons[start..].reverse();
            y += p(BTN_H_DIP);
        }
    }
    CardLayout { w, h: y + p(10.0), title, lines, multi, buttons, radius: p(10.0) }
}

/// 카드 사각형들 (순수 — 단위 시험). 기본은 `below`(막대·알림 말풍선·패널 중 가장 아래) 아래로 알약 왼쪽에 맞춰 쌓는다.
/// 작업 영역 아래를 넘는 카드는 패널이 있으면 패널 옆(오른쪽, 자리가 없으면 왼쪽)에 패널 위쪽부터 쌓고, 그래도 넘으면 작업
/// 영역 안으로 올린다(화면 밖 카드 = 누를 수 없는 버튼).
pub fn stack_rects(pill: RECT, below: i32, panel: Option<RECT>, work: Option<RECT>, gap: i32, sizes: &[(i32, i32)]) -> Vec<RECT> {
    let mut out = Vec::with_capacity(sizes.len());
    let mut bottom = below;
    let mut side_top: Option<i32> = None;
    for &(w, h) in sizes {
        let mut r = RECT { left: pill.left, top: bottom + gap, right: pill.left + w, bottom: bottom + gap + h };
        let overflow = work.is_some_and(|wk| r.bottom > wk.bottom);
        match (overflow, panel, work) {
            (true, Some(p), Some(wk)) => {
                let left = if p.right + gap + w <= wk.right {
                    p.right + gap
                } else if p.left - gap - w >= wk.left {
                    p.left - gap - w
                } else {
                    pill.left
                };
                let top = side_top.unwrap_or(p.top);
                r = RECT { left, top, right: left + w, bottom: top + h };
                side_top = Some(r.bottom + gap);
            }
            _ => bottom = r.bottom,
        }
        if let Some(wk) = work
            && r.bottom > wk.bottom
        {
            let top = (wk.bottom - h).max(wk.top);
            r = RECT { top, bottom: top + h, ..r };
        }
        out.push(r);
    }
    out
}

pub fn hit(l: &CardLayout, card: &Card, pt: POINT) -> Option<u8> {
    l.buttons
        .iter()
        .find(|(id, r)| win::rect_contains(r, pt) && card.buttons.iter().any(|b| b.id == *id && b.enabled))
        .map(|(id, _)| *id)
        .or_else(|| card.clicks.iter().find(|(i, _)| l.lines.get(*i).is_some_and(|r| win::rect_contains(r, pt))).map(|(_, id)| *id))
}

/// 시험 제어: 글자로 버튼 가운데 지점 찾기.
pub fn button_center(l: &CardLayout, card: &Card, label: &str) -> Option<POINT> {
    let id = card.buttons.iter().find(|b| b.label == label)?.id;
    let r = l.buttons.iter().find(|(i, _)| *i == id)?.1;
    Some(POINT { x: (r.left + r.right) / 2, y: (r.top + r.bottom) / 2 })
}

/// 시험 제어: 누를 수 있는 본문 줄 중 `text` 가 들어 있는 첫 줄의 가운데.
pub fn line_center(l: &CardLayout, card: &Card, text: &str) -> Option<POINT> {
    let (i, _) = card.clicks.iter().find(|(i, _)| card.text.lines.get(*i).is_some_and(|(t, _)| t.contains(text)))?;
    let r = l.lines.get(*i)?;
    Some(POINT { x: (r.left + r.right) / 2, y: (r.top + r.bottom) / 2 })
}

/// 시험 제어(`optimize dump`): 버튼·누를 수 있는 줄의 화면 좌표 "글자@왼,위,오른,아래". `at` = 카드 창의 왼쪽 위(화면 px).
pub fn describe_targets(l: &CardLayout, card: &Card, at: (i32, i32)) -> String {
    let show = |text: &str, on: bool, r: &RECT| {
        let state = if on { "" } else { "(off)" };
        format!("[{text}]{state}@{},{},{},{}", at.0 + r.left, at.1 + r.top, at.0 + r.right, at.1 + r.bottom)
    };
    let buttons = card.buttons.iter().zip(&l.buttons).map(|(b, (_, r))| show(&b.label, b.enabled, r));
    let lines = card.clicks.iter().filter_map(|(i, _)| Some(show(&card.text.lines.get(*i)?.0, true, l.lines.get(*i)?)));
    buttons.chain(lines).collect::<Vec<_>>().join(" ")
}

pub struct CardFonts {
    title: Font,
    body: Font,
}

pub struct CardWin {
    pub hwnd: HWND,
    pub kind: CardKind,
    pub dpi: u32,
    pub card: Card,
    pub layout: CardLayout,
    fonts: CardFonts,
}

impl CardWin {
    pub fn new(hwnd: HWND, kind: CardKind, dpi: u32, card: Card, layout: CardLayout) -> CardWin {
        CardWin {
            hwnd,
            kind,
            dpi,
            card,
            layout,
            fonts: CardFonts { title: win::make_font(dpi, TITLE_FONT_DIP, true), body: win::make_font(dpi, BODY_DIP, false) },
        }
    }
}

pub fn register_class(hinst: HINSTANCE) -> Result<(), UiError> {
    let wc = WNDCLASSW {
        lpfnWndProc: Some(card_proc),
        hInstance: hinst,
        hCursor: unsafe { LoadCursorW(None, IDC_ARROW) }.unwrap_or_default(),
        lpszClassName: CARD_CLASS,
        ..Default::default()
    };
    if unsafe { RegisterClassW(&wc) } == 0 {
        return Err(UiError { stage: "RegisterClassW(mode-card)", code: win::last_error() as i32 });
    }
    Ok(())
}

/// 숨긴 채 만든다. **앱 상태를 빌리지 않은 채로** 부른다(생성 메시지).
pub fn create(hinst: HINSTANCE, kind: CardKind, rect: &RECT, l: &CardLayout) -> Result<HWND, UiError> {
    let title = win::wide(card_window_title(kind));
    let hwnd = unsafe {
        CreateWindowExW(
            WS_EX_TOPMOST | WS_EX_NOACTIVATE | WS_EX_TOOLWINDOW,
            CARD_CLASS,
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
    .map_err(|e| UiError { stage: "CreateWindowExW(mode-card)", code: e.code().0 })?;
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

/// 크기·위치·영역을 다시 건다(내용이 바뀌었을 때·자리를 옮길 때). **빌림 밖에서.**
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

/// 보이기 (`auto_close_ms` 가 있으면 그만큼 뒤 시간 초과를 알린다).
pub fn show(hwnd: HWND, auto_close_ms: Option<u32>) {
    unsafe {
        let _ = ShowWindow(hwnd, SW_SHOWNOACTIVATE);
        let _ = SetWindowPos(hwnd, Some(HWND_TOPMOST), 0, 0, 0, 0, windows::Win32::UI::WindowsAndMessaging::SWP_NOMOVE
            | windows::Win32::UI::WindowsAndMessaging::SWP_NOSIZE
            | SWP_NOACTIVATE);
        let _ = KillTimer(Some(hwnd), TIMER_AUTO);
        if let Some(ms) = auto_close_ms {
            SetTimer(Some(hwnd), TIMER_AUTO, ms, None);
        }
    }
}

fn draw(hdc: HDC, c: &CardWin) {
    let l = &c.layout;
    let full = RECT { left: 0, top: 0, right: l.w, bottom: l.h };
    let buf = MemDc::compatible(hdc, l.w, l.h);
    let mem = buf.dc;
    fill_rect(mem, &full, theme::get(Color::Bg));
    unsafe {
        SetBkMode(mem, TRANSPARENT);
    }
    draw_line(mem, &c.fonts.title, &c.card.text.title, l.title, theme::get(Color::Text), DT_LEFT.0);
    // 여러 줄은 위에서부터 단어 단위로 감는다(재기 `layout_measured` 와 같은 형식)
    for (i, ((line, tone), r)) in c.card.text.lines.iter().zip(&l.lines).enumerate() {
        if l.multi.get(i).copied().unwrap_or(false) {
            draw_wrapped(mem, &c.fonts.body, line, *r, tone_color(*tone), Wrap { top_inset: px(c.dpi, 1.5), ellipsis: false });
        } else {
            draw_line(mem, &c.fonts.body, line, *r, tone_color(*tone), DT_LEFT.0);
        }
    }
    let rad = px(c.dpi, 8.0);
    for (b, (_, r)) in c.card.buttons.iter().zip(&l.buttons) {
        let (fill, ink) = if !b.enabled {
            (theme::get(Color::CardBtn), theme::get(Color::Dim))
        } else if b.id == c.card.buttons[0].id {
            (theme::get(Color::CardAccent), theme::get(Color::OnCardAccent)) // 첫 버튼 = 주 동작
        } else {
            (theme::get(Color::CardBtn), theme::get(Color::Text))
        };
        // 누를 수 없는 버튼 = 채움 없이 가장자리만(D-10 — 어두운 실선·밝은/고대비 점선, 글자 `Dim`). 보통 버튼의 선은 `theme::button_edge` 표
        if b.enabled {
            fill_round(mem, *r, rad, fill);
        }
        if let Some(e) = theme::button_edge(if b.enabled { theme::BtnState::Normal } else { theme::BtnState::Disabled }) {
            win::stroke_round_styled(mem, *r, rad, c.dpi, e.color, e.dashed);
        }
        draw_line(mem, &c.fonts.body, &b.label, *r, ink, DT_CENTER.0);
    }
    if let Some(e) = theme::edge() {
        win::stroke_round(mem, RECT { left: 0, top: 0, right: l.w - 1, bottom: l.h - 1 }, l.radius * 2, c.dpi, e);
    }
    buf.blit(hdc, &full);
}

fn post(kind: CardKind, id: u8) {
    unsafe {
        let _ = PostMessageW(Some(app::main_hwnd()), WM_APP_MODE_UI, WPARAM(((kind as usize) << 8) | usize::from(id)), LPARAM(0));
    }
}

fn kind_of(hwnd: HWND) -> Option<CardKind> {
    app::with(|a| a.modes.card(hwnd).map(|c| c.kind)).flatten()
}

fn on_click(hwnd: HWND, lparam: LPARAM) {
    let pt = POINT { x: (lparam.0 & 0xffff) as i16 as i32, y: ((lparam.0 >> 16) & 0xffff) as i16 as i32 };
    let Some(Some((kind, id))) = app::with(|a| {
        let c = a.modes.card(hwnd)?;
        hit(&c.layout, &c.card, pt).map(|id| (c.kind, id))
    }) else {
        return;
    };
    app::log(&format!("mode-card-click kind={kind:?} button={id}"));
    app::click_log(&format!("mode-card kind={kind:?} button={id}"));
    post(kind, id);
}

unsafe extern "system" fn card_proc(hwnd: HWND, msg: u32, wparam: WPARAM, lparam: LPARAM) -> LRESULT {
    match msg {
        WM_PAINT => {
            let mut ps = PAINTSTRUCT::default();
            let hdc = unsafe { BeginPaint(hwnd, &mut ps) };
            app::with(|a| {
                if let Some(c) = a.modes.card(hwnd) {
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
        WM_TIMER if wparam.0 == TIMER_AUTO => {
            unsafe {
                let _ = KillTimer(Some(hwnd), TIMER_AUTO);
            }
            if let Some(k) = kind_of(hwnd) {
                post(k, BTN_TIMEOUT);
            }
            LRESULT(0)
        }
        WM_DPICHANGED => {
            // 막대가 새 DPI 로 다시 배치된다 — 카드는 닫는다(미리보기는 취소, 말풍선은 다시 띄운다).
            if let Some(k) = kind_of(hwnd) {
                post(k, BTN_DPI);
            }
            LRESULT(0)
        }
        _ => unsafe { DefWindowProcW(hwnd, msg, wparam, lparam) },
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::modes_ui::model::Tone;

    fn card(n_lines: usize, buttons: &[(u8, &str, bool)]) -> Card {
        Card::new(
            CardText { title: "수업 모드 미리보기".into(), lines: (0..n_lines).map(|i| (format!("줄 {i}"), Tone::Normal)).collect() },
            buttons,
        )
    }

    #[test]
    fn layout_grows_with_lines_and_buttons_fit() {
        for dpi in [96, 120, 144, 192] {
            let w = px(dpi, 360.0);
            let c = card(9, &[(1, "적용", true), (2, "취소", true)]);
            let l = layout(dpi, w, &c);
            assert_eq!(l.lines.len(), 9);
            for r in l.lines.iter().chain(std::iter::once(&l.title)).chain(l.buttons.iter().map(|(_, r)| r)) {
                assert!(r.left >= 0 && r.right <= l.w && r.top >= 0 && r.bottom <= l.h && r.left < r.right, "dpi {dpi}: {r:?}");
            }
            assert!(l.buttons[0].1.right <= l.buttons[1].1.left, "버튼이 겹치지 않는다");
            let short = layout(dpi, w, &card(1, &[(1, "닫기", true)]));
            assert!(short.h < l.h);
        }
    }

    #[test]
    fn cards_stack_below_or_beside_panel_inside_work_area() {
        // 1920x1080 125%: 알약 (735,0)-(1185,35), 작업 영역 아래 1032
        let pill = RECT { left: 735, top: 0, right: 1185, bottom: 35 };
        let work = Some(RECT { left: 0, top: 0, right: 1920, bottom: 1032 });
        // 패널 없음: 알약 아래
        let r = stack_rects(pill, 35, None, work, 8, &[(450, 583)]);
        assert_eq!(r, [RECT { left: 735, top: 43, right: 1185, bottom: 626 }]);
        // 패널 열림(아래 523): 아래로는 1114 > 1032 → 패널 오른쪽, 패널 위쪽부터
        let panel = RECT { left: 735, top: 40, right: 1185, bottom: 523 };
        let r = stack_rects(pill, 523, Some(panel), work, 8, &[(450, 583), (450, 120)]);
        assert_eq!(r[0], RECT { left: 1193, top: 40, right: 1643, bottom: 623 });
        assert_eq!(r[1], RECT { left: 735, top: 531, right: 1185, bottom: 651 }, "들어가는 다음 카드는 패널 아래");
        // 작은 카드는 그대로 패널 아래
        let r = stack_rects(pill, 523, Some(panel), work, 8, &[(450, 200)]);
        assert_eq!(r[0].top, 531);
        // 오른쪽 자리가 없으면 왼쪽
        let narrow = Some(RECT { left: 0, top: 0, right: 1200, bottom: 1032 });
        let r = stack_rects(pill, 523, Some(panel), narrow, 8, &[(450, 583)]);
        assert_eq!(r[0].left, 735 - 8 - 450);
        // 어떤 경우에도 작업 영역 아래를 넘지 않는다
        for (wk, pn) in [(work, None), (work, Some(panel)), (Some(RECT { left: 0, top: 0, right: 500, bottom: 700 }), Some(panel))] {
            for x in stack_rects(pill, 523, pn, wk, 8, &[(450, 583), (450, 300)]) {
                assert!(x.bottom <= wk.unwrap().bottom && x.top >= 0, "{x:?}");
            }
        }
        // 작업 영역을 모르면 예전처럼 아래로
        assert_eq!(stack_rects(pill, 523, Some(panel), None, 8, &[(450, 583)])[0].top, 531);
    }

    #[test]
    fn long_lines_wrap_into_taller_rows_without_overlap() {
        // 가짜 재기: 글자당 10 px — 너비를 넘으면 감은 줄 수 × 16 px
        let fake = |t: &str, width: i32| {
            let w = t.chars().count() as i32 * 10;
            (w > width).then(|| ((w + width - 1) / width) * 16)
        };
        let long = pcdeck_core::modes::optimize::text::TRIM_NOTICE;
        let c = Card::new(
            CardText {
                title: "일괄 최적화".into(),
                lines: vec![("짧은 줄".into(), Tone::Normal), (long.into(), Tone::Muted), ("끝".into(), Tone::Normal)],
            },
            &[(1, "닫기", true)],
        );
        for dpi in [96, 120, 144, 192] {
            let w = px(dpi, 360.0);
            let plain = layout(dpi, w, &c);
            let l = layout_with(dpi, w, &c, fake);
            assert_eq!(l.multi, [false, true, false], "dpi {dpi}");
            assert_eq!(plain.multi, [false, false, false]);
            assert!(l.lines[1].bottom - l.lines[1].top > px(dpi, LINE_DIP), "감은 줄은 칸이 늘어난다");
            for w2 in l.lines.windows(2) {
                assert!(w2[0].bottom <= w2[1].top, "줄이 겹치지 않는다");
            }
            assert!(l.lines[2].bottom <= l.buttons[0].1.top && l.buttons[0].1.bottom <= l.h);
            assert!(l.h > plain.h);
            assert_eq!(c.accessible_text(CardKind::Preview).matches(long).count(), 1, "창 텍스트는 줄을 나누지 않는다(원문 그대로)");
        }
    }

    /// R-048: 둘째 버튼 줄·넘치는 버튼은 아래 줄로, 누를 수 있는 줄은 그 줄에서만 맞는다.
    #[test]
    fn button_rows_and_clickable_lines() {
        for dpi in [96, 120, 144, 192] {
            let w = px(dpi, 360.0);
            let mut c = card(4, &[(1, "적용", true), (2, "취소", true)]).with_row(&[(3, "기준 상태로", true), (4, "지금을 기준으로 저장", false)]);
            c.clicks = vec![(1, 40), (2, 41)];
            let l = layout(dpi, w, &c);
            assert_eq!(l.buttons.iter().map(|b| b.0).collect::<Vec<_>>(), [1, 2, 3, 4]);
            assert!(l.buttons[0].1.top == l.buttons[1].1.top && l.buttons[2].1.top == l.buttons[3].1.top);
            assert!(l.buttons[1].1.bottom < l.buttons[2].1.top && l.buttons[3].1.bottom <= l.h, "dpi {dpi}");
            assert!(l.buttons[2].1.left >= 0 && l.buttons[2].1.right <= l.buttons[3].1.left);
            assert_eq!(hit(&l, &c, line_center(&l, &c, "줄 1").unwrap()), Some(40));
            assert_eq!(hit(&l, &c, line_center(&l, &c, "줄 2").unwrap()), Some(41));
            assert_eq!(line_center(&l, &c, "줄 3"), None, "번호 없는 줄");
            let r = l.lines[3];
            assert_eq!(hit(&l, &c, POINT { x: r.left + 5, y: (r.top + r.bottom) / 2 }), None);
            let wide = "아주 긴 버튼 글자 하나";
            let l = layout(dpi, w, &card(1, &[(1, wide, true), (2, wide, true), (3, wide, true)]));
            assert!(l.buttons[1].1.bottom < l.buttons[2].1.top, "들어가지 않는 버튼은 다음 줄");
            assert!(l.buttons.iter().all(|(_, r)| r.left >= 0 && r.right <= w && r.bottom <= l.h));
        }
        let c = card(1, &[(1, "적용", false)]);
        assert!(describe_targets(&layout(96, 360, &c), &c, (100, 50)).starts_with("[적용](off)@"));
    }

    #[test]
    fn disabled_button_does_not_hit_and_center_finds_label() {
        let c = card(2, &[(1, "적용", false), (2, "취소", true)]);
        let l = layout(96, 360, &c);
        let p1 = button_center(&l, &c, "적용").unwrap();
        let p2 = button_center(&l, &c, "취소").unwrap();
        assert_eq!(hit(&l, &c, p1), None, "누를 수 없는 [적용]");
        assert_eq!(hit(&l, &c, p2), Some(2));
        assert_eq!(hit(&l, &c, POINT { x: 1, y: 1 }), None);
        assert!(c.accessible_text(CardKind::Preview).contains("적용(누를 수 없음) · 취소"));
    }
}
