//! 면책·개인정보·이용 조건 보기 창 (R-028 Q9) — 설치 확인 화면의 링크 한 줄이 연다.
//!
//! **왜 창을 직접 띄우나**: 설치 전에는 설치 폴더에 문서 파일이 없다. 임시 폴더에 풀어 기본 프로그램으로 여는 길은 (1) 외부 프로그램이 쥔
//! 파일이라 설치기가 끝나도 못 지우는 임시 파일이 남고, (2) "설치 전에는 디스크에 쓰지 않는다" 와 어긋나며, (3) `.md`·`.txt` 의 기본
//! 프로그램이 PC 마다 달라 안 열릴 수 있다. 설치기 안에 담긴 같은 글자(`docs.rs`)를 읽기 전용 입력 창(`EDIT` — Windows 기본 컨트롤, 새
//! 가져오기 DLL 없음)에 보여 주면 파일도 외부 실행도 없다. 스크롤·선택·복사(Ctrl+C)는 컨트롤이 해 준다.
//!
//! 구조: 소유자(설치 창)를 끄고(모달처럼) 작은 창 하나를 띄운다. 창은 설치 창과 같은 스레드·같은 메시지 루프를 쓴다(`show` 는 곧바로
//! 돌아오고 닫힐 때 소유자를 되살린다). 색 = 설치 창의 팔레트 그대로(어두운·고대비), 글꼴 = 설치 창과 같은 글꼴. Esc 로 닫는다.
//!
//! `[문서 대조]`(learn.microsoft.com) 읽기 전용 `EDIT` 는 `WM_CTLCOLORSTATIC` 로 색을 묻는다(wm-ctlcolorstatic: "읽기 전용 또는 사용 안 함
//! 편집 컨트롤"). 되돌리는 값 = 바탕 브러시. `EM_SETLIMITTEXT` 에 0 = 한도 최대(여러 줄은 −1). `EM_SETMARGINS`: wParam 에
//! `EC_LEFTMARGIN`(1)·`EC_RIGHTMARGIN`(2), lParam 아래·위 16비트 = 왼쪽·오른쪽 여백(픽셀). 여러 줄 `EDIT` 는 줄 끝이 CRLF 여야 한다.

use crate::theme::{Palette, Rgb, Theme};
use crate::{docs, lang, text, ui};
use std::cell::RefCell;
use std::sync::atomic::{AtomicIsize, Ordering};
use windows::Win32::Foundation::{COLORREF, HWND, LPARAM, LRESULT, RECT, WPARAM};
use windows::Win32::Graphics::Gdi::{CreateSolidBrush, DeleteObject, HBRUSH, HDC, HFONT, HGDIOBJ, SetBkColor, SetTextColor};
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::UI::HiDpi::AdjustWindowRectExForDpi;
use windows::Win32::UI::Input::KeyboardAndMouse::{EnableWindow, SetFocus, VK_ESCAPE};
use windows::Win32::UI::WindowsAndMessaging::{
    CS_HREDRAW, CS_VREDRAW, CallWindowProcW, CreateWindowExW, DefWindowProcW, DestroyWindow, GWLP_WNDPROC, GetClientRect, GetParent,
    IDC_ARROW, LoadCursorW, MoveWindow, PostMessageW, RegisterClassW, SW_SHOW, SendMessageW, SetForegroundWindow, SetWindowLongPtrW,
    SetWindowTextW, ShowWindow, WINDOW_EX_STYLE, WINDOW_STYLE, WM_CLOSE, WM_DESTROY, WM_KEYDOWN, WM_SETFOCUS, WM_SETFONT, WM_SIZE, WNDCLASSW,
    WS_CHILD, WS_OVERLAPPEDWINDOW, WS_VISIBLE, WS_VSCROLL,
};
use windows::core::{PCWSTR, w};

/// winuser.h `WM_CTLCOLOREDIT`(0x0133)·`WM_CTLCOLORSTATIC`(0x0138).
const WM_CTLCOLOREDIT: u32 = 0x0133;
const WM_CTLCOLORSTATIC: u32 = 0x0138;
/// `EM_SETLIMITTEXT`(0x00C5)·`EM_SETMARGINS`(0x00D3)·`EM_SETSEL`(0x00B1).
const EM_SETLIMITTEXT: u32 = 0x00C5;
const EM_SETMARGINS: u32 = 0x00D3;
const EM_SETSEL: u32 = 0x00B1;
/// `EC_LEFTMARGIN`(1)|`EC_RIGHTMARGIN`(2).
const EC_BOTH_MARGINS: usize = 3;
/// 편집 컨트롤 스타일 `ES_MULTILINE`(0x4)·`ES_AUTOVSCROLL`(0x40)·`ES_READONLY`(0x800).
const ES_VIEWER: u32 = 0x0004 | 0x0040 | 0x0800;

const WIDTH_DIP: f64 = 600.0;
const HEIGHT_DIP: f64 = 480.0;
const MARGIN_DIP: f64 = 14.0;

struct Viewer {
    owner: HWND,
    edit: HWND,
    brush: HBRUSH,
    font: HFONT,
    fg: Rgb,
    bg: Rgb,
}

thread_local! {
    static VIEWER: RefCell<Option<Viewer>> = const { RefCell::new(None) };
}

/// 입력 창의 원래 창 프로시저(Esc 를 가로채는 가짜 프로시저가 나머지를 넘긴다).
static EDIT_ORIG: AtomicIsize = AtomicIsize::new(0);

fn with<R>(f: impl FnOnce(&mut Viewer) -> R) -> Option<R> {
    VIEWER.with(|c| c.try_borrow_mut().ok().and_then(|mut v| v.as_mut().map(f)))
}

fn rgb(c: Rgb) -> COLORREF {
    COLORREF(u32::from(c.0) | (u32::from(c.1) << 8) | (u32::from(c.2) << 16))
}

/// 보기 창을 띄운다(이미 떠 있으면 앞으로). 본문 = 지금 언어 판 세 문서. 닫으면 `owner` 가 다시 켜진다.
pub fn show(owner: HWND, dpi: u32, pal: &Palette) {
    if let Some(edit_owner) = with(|v| v.owner) {
        unsafe {
            let _ = SetForegroundWindow(edit_owner);
        }
        return;
    }
    let hinst = unsafe { GetModuleHandleW(PCWSTR::null()) }.unwrap_or_default();
    let class = w!("pcdeck-setup-docs");
    let wc = WNDCLASSW {
        style: CS_HREDRAW | CS_VREDRAW,
        lpfnWndProc: Some(wndproc),
        hInstance: hinst.into(),
        hCursor: unsafe { LoadCursorW(None, IDC_ARROW) }.unwrap_or_default(),
        lpszClassName: class,
        ..Default::default()
    };
    // 이미 등록돼 있으면(두 번째 열기) 0 을 돌려준다 — 그대로 쓴다
    unsafe { RegisterClassW(&wc) };

    let style = WS_OVERLAPPEDWINDOW;
    let mut rc = RECT { left: 0, top: 0, right: ui::px(dpi, WIDTH_DIP), bottom: ui::px(dpi, HEIGHT_DIP) };
    unsafe {
        let _ = AdjustWindowRectExForDpi(&mut rc, style, false, WINDOW_EX_STYLE(0), dpi);
    }
    let title = ui::wz(text::DOCS_TITLE.get());
    let Ok(hwnd) = (unsafe {
        CreateWindowExW(
            WINDOW_EX_STYLE(0),
            class,
            PCWSTR(title.as_ptr()),
            style,
            0,
            0,
            rc.right - rc.left,
            rc.bottom - rc.top,
            Some(owner),
            None,
            Some(hinst.into()),
            None,
        )
    }) else {
        crate::log::line("docview create_failed");
        return;
    };
    let Ok(edit) = (unsafe {
        CreateWindowExW(
            WINDOW_EX_STYLE(0),
            w!("EDIT"),
            PCWSTR::null(),
            WS_CHILD | WS_VISIBLE | WS_VSCROLL | WINDOW_STYLE(ES_VIEWER),
            0,
            0,
            10,
            10,
            Some(hwnd),
            None,
            Some(hinst.into()),
            None,
        )
    }) else {
        crate::log::line("docview edit_failed");
        unsafe {
            let _ = DestroyWindow(hwnd);
        }
        return;
    };
    let font = ui::make_font(dpi, 12.5, false, false);
    let brush = unsafe { CreateSolidBrush(rgb(pal.ground)) };
    let body = ui::wz(&docs::viewer_text(lang::current()));
    unsafe {
        SendMessageW(edit, WM_SETFONT, Some(WPARAM(font.0 as usize)), Some(LPARAM(1)));
        SendMessageW(edit, EM_SETLIMITTEXT, Some(WPARAM(0)), Some(LPARAM(0)));
        let m = ui::px(dpi, MARGIN_DIP) as usize;
        SendMessageW(edit, EM_SETMARGINS, Some(WPARAM(EC_BOTH_MARGINS)), Some(LPARAM((m | (m << 16)) as isize)));
        let _ = SetWindowTextW(edit, PCWSTR(body.as_ptr()));
        SendMessageW(edit, EM_SETSEL, Some(WPARAM(0)), Some(LPARAM(0)));
        // Esc 로 닫기 — 입력 창은 Esc 를 무시하므로 프로시저를 바꿔 끼운다(나머지 메시지는 원래 프로시저로)
        let old = SetWindowLongPtrW(edit, GWLP_WNDPROC, edit_proc as *const () as isize);
        EDIT_ORIG.store(old, Ordering::Release);
    }
    VIEWER.with(|c| {
        *c.borrow_mut() = Some(Viewer { owner, edit, brush, font, fg: pal.text, bg: pal.ground });
    });
    // 고대비·밝은 본문이면 제목 표시줄을 끄고, 어두운 본문이면 켠다(설치 창과 같은 규칙)
    crate::titlebar::set_dark(hwnd, pal.theme == Theme::Dark);
    resize(hwnd);
    ui::center(hwnd);
    unsafe {
        let _ = EnableWindow(owner, false);
        let _ = ShowWindow(hwnd, SW_SHOW);
        let _ = SetForegroundWindow(hwnd);
        let _ = SetFocus(Some(edit));
    }
    crate::log::line(format!("docview shown lang={}", lang::current().code()));
}

/// 입력 창을 창 안 가득(바깥 여백 없이) 맞춘다.
fn resize(hwnd: HWND) {
    let mut rc = RECT::default();
    if unsafe { GetClientRect(hwnd, &mut rc) }.is_err() {
        return;
    }
    if let Some(edit) = with(|v| v.edit) {
        unsafe {
            let _ = MoveWindow(edit, 0, 0, rc.right - rc.left, rc.bottom - rc.top, true);
        }
    }
}

unsafe extern "system" fn edit_proc(hwnd: HWND, msg: u32, wparam: WPARAM, lparam: LPARAM) -> LRESULT {
    if msg == WM_KEYDOWN && wparam.0 as u16 == VK_ESCAPE.0 {
        if let Ok(parent) = unsafe { GetParent(hwnd) } {
            unsafe {
                let _ = PostMessageW(Some(parent), WM_CLOSE, WPARAM(0), LPARAM(0));
            }
        }
        return LRESULT(0);
    }
    let orig = EDIT_ORIG.load(Ordering::Acquire);
    // SAFETY: `orig` 는 `SetWindowLongPtrW(GWLP_WNDPROC)` 가 돌려준 원래 프로시저 주소(0 이 아니면 `WNDPROC`)다.
    let prev = unsafe { std::mem::transmute::<isize, windows::Win32::UI::WindowsAndMessaging::WNDPROC>(orig) };
    unsafe { CallWindowProcW(prev, hwnd, msg, wparam, lparam) }
}

unsafe extern "system" fn wndproc(hwnd: HWND, msg: u32, wparam: WPARAM, lparam: LPARAM) -> LRESULT {
    match msg {
        WM_SIZE => {
            resize(hwnd);
            LRESULT(0)
        }
        WM_SETFOCUS => {
            if let Some(edit) = with(|v| v.edit) {
                unsafe {
                    let _ = SetFocus(Some(edit));
                }
            }
            LRESULT(0)
        }
        WM_CTLCOLORSTATIC | WM_CTLCOLOREDIT => {
            let hdc = HDC(wparam.0 as *mut core::ffi::c_void);
            match with(|v| (v.fg, v.bg, v.brush)) {
                Some((fg, bg, brush)) => unsafe {
                    SetTextColor(hdc, rgb(fg));
                    SetBkColor(hdc, rgb(bg));
                    LRESULT(brush.0 as isize)
                },
                None => unsafe { DefWindowProcW(hwnd, msg, wparam, lparam) },
            }
        }
        WM_CLOSE => {
            // 소유자를 먼저 켠다 — 켜기 전에 창을 없애면 Windows 가 다른 프로그램 창을 앞으로 올릴 수 있다
            if let Some(owner) = with(|v| v.owner) {
                unsafe {
                    let _ = EnableWindow(owner, true);
                }
            }
            unsafe {
                let _ = DestroyWindow(hwnd);
            }
            LRESULT(0)
        }
        WM_DESTROY => {
            if let Some(v) = VIEWER.with(|c| c.try_borrow_mut().ok().and_then(|mut v| v.take())) {
                unsafe {
                    let _ = SetForegroundWindow(v.owner);
                    let _ = DeleteObject(HGDIOBJ(v.brush.0));
                    let _ = DeleteObject(HGDIOBJ(v.font.0));
                }
            }
            LRESULT(0)
        }
        _ => unsafe { DefWindowProcW(hwnd, msg, wparam, lparam) },
    }
}
