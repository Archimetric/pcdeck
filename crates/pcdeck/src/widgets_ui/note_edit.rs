//! 메모 빠른 입력 칸 — 시스템 EDIT 컨트롤(한 줄) 하나를 패널의 자식 창으로 둔다 (F-10.2).
//!
//! 왜 시스템 EDIT 인가: 한글 IME(조합 중 글자·후보 창)·복사/붙여넣기·커서 이동을 직접 그리면 틀리기 쉽다. EDIT 는 IME 를
//! 시스템이 처리한다(패널이 활성 창일 때). 외부 부품 없음 — `CreateWindowExW("EDIT")`.
//!
//! 입력 초점(오버레이 플레이북·막대 원칙과의 관계):
//! - 패널은 `WS_EX_NOACTIVATE` + `WM_MOUSEACTIVATE → MA_NOACTIVATE` 라 눌러도 다른 앱의 입력 초점을 뺏지 않는다. **입력 칸을 누를
//!   때만** 패널이 [`WM_APP_NOTE_FOCUS`] 를 받아 `SetForegroundWindow(패널)` + `SetFocus(입력 칸)` 한다 — 사용자가 방금 누른
//!   입력(마지막 입력 사건이 이 프로세스)이라 시스템이 허용한다(SetForegroundWindow 문서의 조건). 다른 버튼은 그대로 초점을 안 뺏는다.
//! - 패널이 전경인 동안(타자 중)은 포인터가 밖으로 나가도 자동으로 닫지 않는다(`panel::on_poll`). 다른 곳을 누르면 전경이 넘어가고
//!   보통 규칙(1.5초)으로 돌아간다 — 래치 없음.
//! - 패널이 닫히면 EDIT 도 함께 파괴된다(자식 창). 저장하지 않은 글자는 앱 메모리(`WidgetUi::draft`)에만 남겨 다음에 열 때 되돌린다
//!   — DB·파일·로그에는 쓰지 않는다.
//!
//! 키: Enter = [저장](주 창에 게시), Esc = 패널 닫기. 줄바꿈 글자는 받지 않는다(한 줄 — `WM_CHAR '\r'` 삼킴, 삐 소리 없음).
//! 발표 모드(F-01.15): `EM_SETPASSWORDCHAR('●')` 로 입력 칸 글자를 **화면에서** 가린다. 다른 프로세스의 `WM_GETTEXT` 가 가린 글자를
//! 못 읽는다는 것은 공식 문서(WM_GETTEXT·Edit Control Styles·EM_SETPASSWORDCHAR)에 근거가 없다 — 실앱 시험에서 관측만 했으므로
//! 이것을 비밀 보호 장치로 기대하지 않는다(메모 비밀 보호는 F-10.2 경고 문구와 "로그·응답에 넣지 않음" 이 맡는다).
//!
//! 공식 문서 대조(CTO, 2026-11-11, learn.microsoft.com — evidence=5): SetForegroundWindow(조건 "The calling process received the last
//! input event" 등 — 그래도 거부될 수 있음), EM_SETPASSWORDCHAR(wParam 0 = 해제, 여러 줄 EDIT 는 미지원), WM_CTLCOLOREDIT(부모가 받고
//! 붓을 돌려줌, 앱이 만든 붓은 앱이 해제 — 여기서는 프로세스 동안 하나), EM_LIMITTEXT(유니코드는 글자 수, 이미 있는 글자·WM_SETTEXT 는
//! 제한 밖), Edit Control Styles(ES_AUTOHSCROLL). 아래는 작업자가 처음 적은 기대 목록이다. 실앱 시험이 관측으로
//! 확인한 것: `EM_SETPASSWORDCHAR`(켜면 `EM_GETPASSWORDCHAR`=0x25CF, 0 이면 해제), EDIT 하위 클래스의 Enter 저장, `WS_CLIPCHILDREN` 뒤 입력 칸
//! 글자 수 유지. 관측하지 못한 것: `SetForegroundWindow` 가 실제 클릭 뒤 허용되는지(`--real-mouse` 미실행), `WM_CTLCOLOREDIT` 색(눈으로 미확인).
//! - Edit Control Styles `ES_AUTOHSCROLL`, `EM_LIMITTEXT`(TCHAR 수), `EM_SETPASSWORDCHAR`(0 이면 가림 해제, 한 줄 EDIT)
//! - `WM_CTLCOLOREDIT`(부모가 받아 HDC 색과 바탕 붓을 돌려줌), `WM_MOUSEACTIVATE`(자식이 DefWindowProc 로 넘기면 부모가 받음)
//! - `SetForegroundWindow`(호출 프로세스가 마지막 입력 사건을 받았으면 허용), `SetWindowLongPtrW(GWLP_WNDPROC)` + `CallWindowProcW`(하위 클래스)

use crate::app::{self, UiError, WM_APP_CLOSE_PANEL};
use crate::win;
use pcdeck_core::widgets::notes::MAX_CHARS;
use std::sync::atomic::{AtomicIsize, Ordering};
use windows::Win32::Foundation::{HINSTANCE, HWND, LPARAM, LRESULT, RECT, WPARAM};
use windows::Win32::Graphics::Gdi::{HFONT, InvalidateRect};
use windows::Win32::UI::Input::KeyboardAndMouse::{SetFocus, VK_ESCAPE, VK_RETURN};
use windows::Win32::UI::WindowsAndMessaging::{
    CallWindowProcW, CreateWindowExW, GWLP_WNDPROC, GetForegroundWindow, GetWindowTextLengthW, GetWindowTextW, PostMessageW,
    SendMessageW, SetForegroundWindow, SetWindowLongPtrW, SetWindowTextW, WINDOW_EX_STYLE, WINDOW_STYLE, WM_APP, WM_CHAR,
    WM_KEYDOWN, WM_SETFONT, WNDPROC, WS_CHILD, WS_TABSTOP, WS_VISIBLE,
};
use windows::core::{PCWSTR, w};

/// winuser.h Edit Control Styles / Messages (windows 크레이트는 이 상수를 Controls 쪽 기능에 둔다 — 기능을 늘리지 않고 값만 쓴다)
const ES_AUTOHSCROLL: u32 = 0x0080;
const EM_LIMITTEXT: u32 = 0x00C5;
const EM_SETPASSWORDCHAR: u32 = 0x00CC;
const EM_GETPASSWORDCHAR: u32 = 0x00D2;
/// winuser.h WM_CTLCOLOREDIT
pub const WM_CTLCOLOREDIT: u32 = 0x0133;
/// 가림 문자 ● (U+25CF)
pub const MASK_CHAR: u16 = 0x25CF;
/// 패널 창에 게시 — 입력 칸을 눌렀다: 패널을 전경으로 + 입력 칸에 초점
pub const WM_APP_NOTE_FOCUS: u32 = WM_APP + 40;

/// 지금 입력 칸 (패널이 하나뿐이라 하나). 패널 프로시저가 앱 상태를 빌리지 않고 읽는다(`WM_MOUSEACTIVATE`·`WM_CTLCOLOREDIT`).
static EDIT: AtomicIsize = AtomicIsize::new(0);
static OLD_PROC: AtomicIsize = AtomicIsize::new(0);

pub fn current() -> Option<HWND> {
    let raw = EDIT.load(Ordering::SeqCst);
    (raw != 0).then(|| win::from_raw(raw))
}

/// 패널의 자식으로 만든다. **앱 상태를 빌리지 않은 채로** 부른다(생성 메시지·`WM_SETFONT`).
pub fn create(parent: HWND, hinst: HINSTANCE, rect: RECT, font: HFONT, text: &str, masked: bool) -> Result<HWND, UiError> {
    let initial = win::wide(text);
    let hwnd = unsafe {
        CreateWindowExW(
            WINDOW_EX_STYLE(0),
            w!("EDIT"),
            PCWSTR(initial.as_ptr()),
            WS_CHILD | WS_VISIBLE | WS_TABSTOP | WINDOW_STYLE(ES_AUTOHSCROLL),
            rect.left,
            rect.top,
            rect.right - rect.left,
            rect.bottom - rect.top,
            Some(parent),
            None,
            Some(hinst),
            None,
        )
    }
    .map_err(|e| UiError { stage: "CreateWindowExW(note edit)", code: e.code().0 })?;
    unsafe {
        SendMessageW(hwnd, WM_SETFONT, Some(WPARAM(font.0 as usize)), Some(LPARAM(0)));
        SendMessageW(hwnd, EM_LIMITTEXT, Some(WPARAM(MAX_CHARS)), Some(LPARAM(0)));
        let proc: WNDPROC = Some(edit_proc);
        let old = SetWindowLongPtrW(hwnd, GWLP_WNDPROC, proc.map_or(0, |f| f as usize as isize));
        OLD_PROC.store(old, Ordering::SeqCst);
    }
    EDIT.store(win::raw(hwnd), Ordering::SeqCst);
    set_masked(hwnd, masked);
    Ok(hwnd)
}

/// 패널이 파괴되기 직전에 부른다 (자식 창은 부모와 함께 파괴된다 — 여기서는 기억만 지운다).
pub fn forget(hwnd: HWND) {
    let _ = EDIT.compare_exchange(win::raw(hwnd), 0, Ordering::SeqCst, Ordering::SeqCst);
}

pub fn text(hwnd: HWND) -> String {
    let n = unsafe { GetWindowTextLengthW(hwnd) }.max(0) as usize;
    let mut buf = vec![0u16; n + 1];
    let got = unsafe { GetWindowTextW(hwnd, &mut buf) }.max(0) as usize;
    String::from_utf16_lossy(&buf[..got.min(n)])
}

pub fn set_text(hwnd: HWND, s: &str) {
    let w = win::wide(s);
    unsafe {
        let _ = SetWindowTextW(hwnd, PCWSTR(w.as_ptr()));
    }
}

/// 발표 모드 가림 켜기/끄기.
pub fn set_masked(hwnd: HWND, masked: bool) {
    unsafe {
        SendMessageW(hwnd, EM_SETPASSWORDCHAR, Some(WPARAM(if masked { usize::from(MASK_CHAR) } else { 0 })), Some(LPARAM(0)));
        let _ = InvalidateRect(Some(hwnd), None, true);
    }
}

/// 지금 가림 문자 (0 = 가리지 않음). 시험 덤프용.
pub fn password_char(hwnd: HWND) -> usize {
    unsafe { SendMessageW(hwnd, EM_GETPASSWORDCHAR, None, None) }.0 as usize
}

/// 입력 칸을 눌렀을 때 (패널 프로시저의 `WM_APP_NOTE_FOCUS`): 패널을 전경으로, 입력 칸에 초점.
pub fn focus(panel: HWND) {
    let Some(edit) = current() else { return };
    let ok = unsafe { SetForegroundWindow(panel) }.as_bool();
    unsafe {
        let _ = SetFocus(Some(edit));
    }
    let fg = unsafe { GetForegroundWindow() } == panel;
    app::log(&format!("note-focus set_foreground={ok} panel_is_foreground={fg}"));
}

unsafe extern "system" fn edit_proc(hwnd: HWND, msg: u32, wparam: WPARAM, lparam: LPARAM) -> LRESULT {
    match msg {
        WM_KEYDOWN if wparam.0 == usize::from(VK_RETURN.0) => {
            // [저장] 과 같은 길 (주 창이 처리 — 이 프로시저는 앱 상태를 빌리지 않는다)
            unsafe {
                let _ = PostMessageW(Some(app::main_hwnd()), crate::app::WM_APP_WIDGET, WPARAM(crate::widgets_ui::ACT_NOTE_SAVE), LPARAM(0));
            }
            return LRESULT(0);
        }
        WM_KEYDOWN if wparam.0 == usize::from(VK_ESCAPE.0) => {
            unsafe {
                let _ = PostMessageW(Some(app::main_hwnd()), WM_APP_CLOSE_PANEL, WPARAM(0), LPARAM(0));
            }
            return LRESULT(0);
        }
        // 한 줄 입력: Enter·Esc 가 만드는 글자는 삼킨다(EDIT 가 삐 소리를 내지 않게)
        WM_CHAR if matches!(wparam.0, 0x0D | 0x0A | 0x1B) => return LRESULT(0),
        _ => {}
    }
    let old = OLD_PROC.load(Ordering::SeqCst);
    // SAFETY: OLD_PROC 은 create 가 SetWindowLongPtrW 로 받은 EDIT 의 원래 프로시저 주소다(0 이 아님 — 하위 클래스를 건 뒤에만 여기 온다).
    let prev: WNDPROC = unsafe { std::mem::transmute::<isize, WNDPROC>(old) };
    unsafe { CallWindowProcW(prev, hwnd, msg, wparam, lparam) }
}
