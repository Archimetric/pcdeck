//! 띠 모양의 AppBar 등록 (F-14.1 `[R7 S6]`) — `SHAppBarMessage` 감싸기.
//!
//! `[문서 대조]` learn.microsoft.com "Using Application Desktop Toolbars"(shell/application-desktop-toolbars) + 메시지별 문서
//! (shell/abm-new · abm-remove · abm-querypos · abm-setpos · abm-activate · abm-windowposchanged · abn-poschanged · abn-fullscreenapp)
//! + shellapi `SHAppBarMessage`·`APPBARDATA`:
//! - 모든 메시지는 `cbSize`·`hWnd` 를 채운다. `ABM_NEW` 는 `uCallbackMessage` 도(돌려주는 값: 등록하면 TRUE, 이미 등록됐거나 오류면 FALSE).
//! - 자리: `ABM_QUERYPOS`(uEdge + 제안 사각형 → 승인 사각형, 시스템은 사각형을 빼기만 하고 크기를 지키지 않는다) → 가장자리 쪽
//!   높이를 다시 맞춤 → `ABM_SETPOS`(다시 조정될 수 있음 — 돌려받은 사각형으로 창을 옮긴다). 둘 다 늘 TRUE.
//! - `ABM_SETPOS`·`ABM_REMOVE` 는 **모든 AppBar 에 `ABN_POSCHANGED`** 를 보낸다 → 우리 `ABN_POSCHANGED` 처리는 승인 사각형이 지금과
//!   같으면 `ABM_SETPOS` 를 다시 보내지 않는다(주고받는 고리 방지 — `bar::on_appbar_notify`).
//! - `WM_ACTIVATE` → `ABM_ACTIVATE`, `WM_WINDOWPOSCHANGED` → `ABM_WINDOWPOSCHANGED`(자동 숨김 AppBar 의 z 순서용).
//! - `ABN_FULLSCREENAPP`: lParam TRUE = 전체 화면 앱이 열림(AppBar 는 z 순서 맨 아래로), FALSE = 마지막 전체 화면 앱이 닫힘.
//! - "창을 부수기 전에 늘 `ABM_REMOVE`" — 프로세스가 그 없이 끝나면 어떻게 되는지는 문서에 없다(03 F-14 `[R7 S6]` 실측 기록).
//!
//! 이 파일의 함수는 모두 **앱 상태를 빌리지 않은 채로** 부른다(app.rs 머리말 규칙 1 — 탐색기가 처리하는 동안 우리 창에 알림이
//! 동기로 올 수 있다). 등록 여부는 창 프로시저가 빌림 없이 볼 수 있게 원자 값 하나로 둔다.

use std::sync::atomic::{AtomicIsize, Ordering};
use windows::Win32::Foundation::{HWND, RECT};
use windows::Win32::UI::Shell::{
    ABE_TOP, ABM_ACTIVATE, ABM_NEW, ABM_QUERYPOS, ABM_REMOVE, ABM_SETPOS, ABM_WINDOWPOSCHANGED, APPBARDATA, SHAppBarMessage,
};
use windows::Win32::UI::WindowsAndMessaging::WM_APP;

/// AppBar 알림 메시지 번호 (막대 창 전용 — 주 창의 `WM_APP + 1..13`·막대의 `WM_APP_RELAYOUT` 과 겹치지 않는 값)
pub const WM_APP_APPBAR: u32 = WM_APP + 0x40;

/// 등록한 막대 창 (0 = 등록 안 됨)
static REGISTERED: AtomicIsize = AtomicIsize::new(0);

fn data(hwnd: HWND) -> APPBARDATA {
    APPBARDATA {
        cbSize: std::mem::size_of::<APPBARDATA>() as u32,
        hWnd: hwnd,
        uCallbackMessage: WM_APP_APPBAR,
        uEdge: ABE_TOP,
        ..Default::default()
    }
}

/// 이 창이 지금 AppBar 로 등록돼 있는가.
pub fn is_registered(hwnd: HWND) -> bool {
    let r = REGISTERED.load(Ordering::SeqCst);
    r != 0 && r == hwnd.0 as isize
}

/// `ABM_NEW`. 이미 이 창으로 등록돼 있으면 그대로 true.
pub fn register(hwnd: HWND) -> bool {
    if is_registered(hwnd) {
        return true;
    }
    let mut d = data(hwnd);
    let ok = unsafe { SHAppBarMessage(ABM_NEW, &mut d) } != 0;
    if ok {
        REGISTERED.store(hwnd.0 as isize, Ordering::SeqCst);
    }
    ok
}

/// 승인 사각형 묻기만 (`ABM_QUERYPOS` + 높이 다시 맞춤). `band` = 모니터 맨 위 `height` 사각형.
pub fn query(hwnd: HWND, band: RECT, height: i32) -> RECT {
    let mut d = data(hwnd);
    d.rc = band;
    unsafe {
        SHAppBarMessage(ABM_QUERYPOS, &mut d);
    }
    // 위쪽 가장자리: 시스템이 위 변을 내렸을 수 있다(위에 다른 AppBar·작업 표시줄) — 거기서부터 우리 높이
    d.rc.bottom = d.rc.top + height;
    d.rc
}

/// `ABM_SETPOS` — 돌려받은 최종 사각형.
pub fn set_pos(hwnd: HWND, approved: RECT) -> RECT {
    let mut d = data(hwnd);
    d.rc = approved;
    unsafe {
        SHAppBarMessage(ABM_SETPOS, &mut d);
    }
    d.rc
}

/// `ABM_REMOVE`. 등록돼 있지 않으면 아무것도 하지 않고 false(두 번 불러도 한 번만 보낸다).
pub fn remove() -> bool {
    let raw = REGISTERED.swap(0, Ordering::SeqCst);
    if raw == 0 {
        return false;
    }
    let mut d = data(crate::win::from_raw(raw));
    unsafe {
        SHAppBarMessage(ABM_REMOVE, &mut d);
    }
    true
}

/// 등록 표시만 버린다(셸이 이미 잊은 경우 — 탐색기 다시 시작). 등록돼 있었으면 true.
pub fn forget() -> bool {
    REGISTERED.swap(0, Ordering::SeqCst) != 0
}

/// `WM_ACTIVATE` 에 (등록돼 있을 때만).
pub fn on_activate(hwnd: HWND) {
    if is_registered(hwnd) {
        let mut d = data(hwnd);
        unsafe {
            SHAppBarMessage(ABM_ACTIVATE, &mut d);
        }
    }
}

/// `WM_WINDOWPOSCHANGED` 에 (등록돼 있을 때만).
pub fn on_window_pos_changed(hwnd: HWND) {
    if is_registered(hwnd) {
        let mut d = data(hwnd);
        unsafe {
            SHAppBarMessage(ABM_WINDOWPOSCHANGED, &mut d);
        }
    }
}
