//! 알림 말풍선 창 (F-01.5·F-01.13 표시, F-01.14 캡처 제외, F-01.15 발표 모드) — 띄울 때 만들고 닫을 때 파괴.
//!
//! - 막대·패널과 같은 창 구조: `WS_POPUP` + `TOPMOST` + `TOOLWINDOW` + `NOACTIVATE`, `WM_MOUSEACTIVATE` →
//!   `MA_NOACTIVATE`, 창 크기 = 보이는 크기, 둥근 영역(오버레이 플레이북 — 투명 여백 창 없음).
//! - 만든 직후 `app::capture_exclude_for_new_window` (설정 `capture_exclude` 대로, 실제 적용 결과 기록).
//! - 버튼 [1시간 뒤에]·[닫기] 는 직접 그린다(표준 버튼은 입력 초점을 가져감). 누르면 주 창에 `WM_APP_BUBBLE`
//!   을 게시하고, 주 창이 알림 엔진(`snooze`·`dismiss`)을 부른 뒤 이 창을 파괴한다.
//! - 압박 알림만 [일괄 최적화 열기](R2c-T3a, F-18.9): 누르면 말풍선만 닫고(알림 행은 `open` 그대로) 패널과 일괄 최적화
//!   미리보기 카드를 연다 — **실행은 하지 않는다**(`flow::on_bubble_action` → `Action::OpenOptimize`).
//! - 30초 동안 손대지 않으면 말풍선만 닫는다(알림 행은 `open` 그대로).
//! - 언제 띄우지 않는가: 발표 모드(막대 색 변화만 — F-01.15), 막대가 안 보임(전체 화면·숨김·안전 모드),
//!   패널이 열려 있음(같은 자리 — 패널이 닫히면 띄운다). 판단은 `app.rs` `show_bubble`.
//! - 내 기기 알림(R5-T7b — 틀린 코드·연결 대기·제어성 원격 요청·해제당함·HQ 변경, [이 PC 도 맞추기])도 같은 말풍선이다:
//!   원천·대기열 = `peers`(코어 `peers.events` 를 앱이 한 곳에서 꺼냄), 문구·대기열 규칙 = `peers_model`.

pub mod flow;
pub mod model;
pub mod peers;
pub mod peers_model;

use crate::app::{self, UiError, WM_APP_BUBBLE};
use crate::theme::{self, Color};
use crate::win::{self, Font};
use model::{BubbleButton, BubbleContent, BubbleLayout, BubbleSource};
use windows::Win32::Foundation::{HINSTANCE, HWND, LPARAM, LRESULT, POINT, RECT, WPARAM};
use windows::Win32::Graphics::Gdi::{
    BeginPaint, BitBlt, CreateCompatibleBitmap, CreateCompatibleDC, CreateRoundRectRgn, CreateSolidBrush, DT_CENTER,
    DT_END_ELLIPSIS, DT_LEFT, DT_NOPREFIX, DT_SINGLELINE, DT_TOP, DT_VCENTER, DT_WORDBREAK, DeleteDC, DeleteObject, DrawTextW, EndPaint,
    Ellipse, FillRect, GetStockObject, HDC, HGDIOBJ, NULL_PEN, PAINTSTRUCT, RoundRect, SRCCOPY, SelectObject,
    SetBkMode, SetTextColor, SetWindowRgn, TRANSPARENT,
};
use windows::Win32::UI::WindowsAndMessaging::{
    CreateWindowExW, DefWindowProcW, HWND_TOPMOST, IDC_ARROW, LoadCursorW, MA_NOACTIVATE, PostMessageW,
    RegisterClassW, SW_SHOWNOACTIVATE, SWP_NOACTIVATE, SWP_NOMOVE, SWP_NOSIZE, SetTimer, SetWindowPos, ShowWindow,
    WM_DPICHANGED, WM_ERASEBKGND, WM_LBUTTONUP, WM_MOUSEACTIVATE, WM_PAINT, WM_TIMER, WNDCLASSW, WS_EX_NOACTIVATE,
    WS_EX_TOOLWINDOW, WS_EX_TOPMOST, WS_POPUP,
};
use windows::core::{PCWSTR, w};

const BUBBLE_CLASS: PCWSTR = w!("pcdeck-bubble");
const TIMER_AUTO: usize = 30;

/// `WM_APP_BUBBLE` 의 wParam.
pub const ACT_CLOSE: usize = 1;
pub const ACT_LATER: usize = 2;
pub const ACT_TIMEOUT: usize = 3;
pub const ACT_DPI: usize = 4;
/// 왼쪽 아래 링크 — 압박 알림 [일괄 최적화 열기](미리보기를 연다) / 저장공간 알림 [저장공간 열기](대시보드 탭)
pub const ACT_OPTIMIZE: usize = 5;

pub struct BubbleState {
    pub hwnd: HWND,
    /// `alerts.id` 또는 `widget_timers.id` — `source` 와 함께 본다
    pub id: i64,
    pub source: BubbleSource,
    pub layout: BubbleLayout,
    pub content: BubbleContent,
    /// 만들 때의 DPI — 가장자리 선 굵기(D-18)
    dpi: u32,
    title_font: Font,
    body_font: Font,
}

impl BubbleState {
    pub fn new(hwnd: HWND, id: i64, source: BubbleSource, dpi: u32, layout: BubbleLayout, content: BubbleContent) -> Self {
        BubbleState {
            hwnd,
            id,
            source,
            layout,
            content,
            dpi,
            title_font: win::make_font(dpi, 12.5, true),
            body_font: win::make_font(dpi, 11.5, false),
        }
    }
}

pub fn register_class(hinst: HINSTANCE) -> Result<(), UiError> {
    let wc = WNDCLASSW {
        lpfnWndProc: Some(bubble_proc),
        hInstance: hinst,
        hCursor: unsafe { LoadCursorW(None, IDC_ARROW) }.unwrap_or_default(),
        lpszClassName: BUBBLE_CLASS,
        ..Default::default()
    };
    if unsafe { RegisterClassW(&wc) } == 0 {
        return Err(UiError { stage: "RegisterClassW(bubble)", code: win::last_error() as i32 });
    }
    Ok(())
}

/// 숨긴 채 그 사각형에 만들고 둥근 영역을 건다. **앱 상태를 빌리지 않은 채로** 부른다(생성 메시지).
pub fn create(hinst: HINSTANCE, rect: &RECT, layout: &BubbleLayout) -> Result<HWND, UiError> {
    let title = win::wide(model::window_title());
    let hwnd = unsafe {
        CreateWindowExW(
            WS_EX_TOPMOST | WS_EX_NOACTIVATE | WS_EX_TOOLWINDOW,
            BUBBLE_CLASS,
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
    .map_err(|e| UiError { stage: "CreateWindowExW(bubble)", code: e.code().0 })?;
    unsafe {
        let rgn = CreateRoundRectRgn(0, 0, layout.w + 1, layout.h + 1, layout.radius * 2, layout.radius * 2);
        if SetWindowRgn(hwnd, Some(rgn), false) == 0 {
            let _ = DeleteObject(HGDIOBJ(rgn.0));
        }
    }
    Ok(hwnd)
}

pub fn show(hwnd: HWND) {
    unsafe {
        let _ = ShowWindow(hwnd, SW_SHOWNOACTIVATE);
        let _ = SetWindowPos(hwnd, Some(HWND_TOPMOST), 0, 0, 0, 0, SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE);
        SetTimer(Some(hwnd), TIMER_AUTO, model::AUTO_CLOSE_MS, None);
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

/// 본문: 단어 단위 줄바꿈, 두 줄을 넘으면 마지막 줄 끝에 말줄임(F-36.4 — 영어 문장이 길어도 두 줄 안에서 보인다).
fn draw_text_wrapped(hdc: HDC, font: &Font, text: &str, rect: RECT, color: (u8, u8, u8)) {
    let mut u: Vec<u16> = text.encode_utf16().collect();
    let mut r = rect;
    unsafe {
        let old = SelectObject(hdc, HGDIOBJ(font.0.0));
        SetTextColor(hdc, theme::c(color));
        let fmt = windows::Win32::Graphics::Gdi::DRAW_TEXT_FORMAT(DT_WORDBREAK.0 | DT_NOPREFIX.0 | DT_END_ELLIPSIS.0 | DT_LEFT.0 | DT_TOP.0);
        DrawTextW(hdc, &mut u, &mut r, fmt);
        SelectObject(hdc, old);
    }
}

fn fill_shape(hdc: HDC, r: RECT, radius: Option<i32>, color: (u8, u8, u8)) {
    unsafe {
        let b = CreateSolidBrush(theme::c(color));
        let ob = SelectObject(hdc, HGDIOBJ(b.0));
        let op = SelectObject(hdc, GetStockObject(NULL_PEN));
        match radius {
            Some(rad) => {
                let _ = RoundRect(hdc, r.left, r.top, r.right + 1, r.bottom + 1, rad, rad);
            }
            None => {
                let _ = Ellipse(hdc, r.left, r.top, r.right + 1, r.bottom + 1);
            }
        }
        SelectObject(hdc, op);
        SelectObject(hdc, ob);
        let _ = DeleteObject(HGDIOBJ(b.0));
    }
}

fn draw(hdc: HDC, b: &BubbleState) {
    let l = &b.layout;
    unsafe {
        let mem = CreateCompatibleDC(Some(hdc));
        let bmp = CreateCompatibleBitmap(hdc, l.w, l.h);
        let old = SelectObject(mem, HGDIOBJ(bmp.0));
        let bg = CreateSolidBrush(theme::c(theme::get(Color::Bg)));
        FillRect(mem, &RECT { left: 0, top: 0, right: l.w, bottom: l.h }, bg);
        let _ = DeleteObject(HGDIOBJ(bg.0));
        SetBkMode(mem, TRANSPARENT);

        // 점은 제목 줄 가운데에 둔다 (점 사각형의 세로 가운데 = 제목 줄 가운데)
        let d = l.dot;
        let size = (d.right - d.left).max(1);
        let cy = (d.top + d.bottom) / 2;
        // 상태 기호 사전(재감사 C): 정상 ● · 주의 ▲ · 위험 = 원에서 "!" 를 뺀 도형 · 알 수 없음 ○ — 색만으로 구분하지 않는다
        let (mark_level, mark_rgb, mark_pct) = model::head_mark(b.content.level);
        crate::level_mark::draw(
            mem,
            RECT { left: d.left, top: cy - size / 2, right: d.left + size, bottom: cy - size / 2 + size },
            size * mark_pct / 100, // 도형의 원은 칸의 84% 라 칸보다 조금 크게(120%) — 예전 꽉 찬 점과 비슷한 크기. 정보용은 작은 점
            mark_level,
            mark_rgb,
            theme::get(Color::Bg),
        );
        draw_text(mem, &b.title_font, &b.content.title, l.title, theme::get(Color::Text), DT_LEFT.0);
        draw_text_wrapped(mem, &b.body_font, &b.content.body, l.body, theme::get(Color::Text));
        let rad = (l.later.bottom - l.later.top) / 2;
        // 가운데 = [1시간 뒤에] 또는 [무시](설정 되돌려짐 알림, R13 T-C)
        let middle = b.content.middle_label();
        for (r, label, shown) in [(l.later, middle.unwrap_or(""), middle.is_some()), (l.close, model::close_label(), true)] {
            if shown {
                fill_shape(mem, r, Some(rad), theme::get(Color::CardBtn));
                if let Some(e) = theme::button_edge(theme::BtnState::Normal) {
                    win::stroke_round_styled(mem, r, rad, b.dpi, e.color, e.dashed);
                }
                draw_text(mem, &b.body_font, label, r, theme::get(Color::Text), DT_CENTER.0);
            }
        }
        if let Some(label) = b.content.link {
            fill_shape(mem, l.optimize, Some(rad), theme::get(Color::CardAccent));
            if let Some(e) = theme::button_edge(theme::BtnState::Normal) {
                win::stroke_round_styled(mem, l.optimize, rad, b.dpi, e.color, e.dashed);
            }
            draw_text(mem, &b.body_font, label, l.optimize, theme::get(Color::OnCardAccent), DT_CENTER.0);
        }
        if let Some(e) = theme::edge() {
            win::stroke_round(mem, RECT { left: 0, top: 0, right: l.w - 1, bottom: l.h - 1 }, l.radius * 2, b.dpi, e);
        }

        let _ = BitBlt(hdc, 0, 0, l.w, l.h, Some(mem), 0, 0, SRCCOPY);
        SelectObject(mem, old);
        let _ = DeleteObject(HGDIOBJ(bmp.0));
        let _ = DeleteDC(mem);
    }
}

fn post(act: usize) {
    unsafe {
        let _ = PostMessageW(Some(app::main_hwnd()), WM_APP_BUBBLE, WPARAM(act), LPARAM(0));
    }
}

fn on_click(lparam: LPARAM) {
    let pt = POINT { x: (lparam.0 & 0xffff) as i16 as i32, y: ((lparam.0 >> 16) & 0xffff) as i16 as i32 };
    let Some(Some(button)) = app::with(|a| a.bubble.as_ref().and_then(|b| model::hit(&b.layout, &b.content, pt))) else { return };
    app::log(&format!("bubble-click button={button:?}"));
    app::click_log(&format!("bubble button={button:?}"));
    post(match button {
        BubbleButton::Close => ACT_CLOSE,
        BubbleButton::Later => ACT_LATER,
        BubbleButton::Link => ACT_OPTIMIZE,
    });
}

unsafe extern "system" fn bubble_proc(hwnd: HWND, msg: u32, wparam: WPARAM, lparam: LPARAM) -> LRESULT {
    match msg {
        WM_PAINT => {
            let mut ps = PAINTSTRUCT::default();
            let hdc = unsafe { BeginPaint(hwnd, &mut ps) };
            app::with(|a| {
                if let Some(b) = a.bubble.as_ref().filter(|b| b.hwnd == hwnd) {
                    draw(hdc, b);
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
            on_click(lparam);
            LRESULT(0)
        }
        WM_TIMER if wparam.0 == TIMER_AUTO => {
            post(ACT_TIMEOUT);
            LRESULT(0)
        }
        WM_DPICHANGED => {
            // 막대가 새 DPI 로 다시 배치된다 — 말풍선은 닫고(알림은 열린 채) 다시 띄우지 않는다.
            post(ACT_DPI);
            LRESULT(0)
        }
        _ => unsafe { DefWindowProcW(hwnd, msg, wparam, lparam) },
    }
}
