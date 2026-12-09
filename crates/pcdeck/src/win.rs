//! 막대·패널·트레이가 같이 쓰는 Win32 도우미 (스타일·DPI·모니터·캡처 제외·글꼴·문자열).
//!
//! 이 파일의 함수는 우리 창에 메시지를 동기로 보내지 않는 것만 둔다(창 상태를 빌린 채 불러도 안전).
//! 예외 — 우리 창에 메시지를 보내는 호출(`SetWindowPos`·`ShowWindow`·`DestroyWindow`·`SetWindowTextW`)은
//! 각 창 모듈에서 상태 빌림을 놓은 뒤 부른다(app.rs 머리말).

use windows::Win32::Foundation::{COLORREF, GetLastError, HWND, POINT, RECT, SIZE};
use windows::Win32::Graphics::Gdi::{
    CLEARTYPE_QUALITY, CLIP_DEFAULT_PRECIS, CreateFontW, CreatePen, DEFAULT_CHARSET, DeleteObject, FW_NORMAL, FW_SEMIBOLD,
    GetDC, GetMonitorInfoW, GetStockObject, GetTextExtentPoint32W, GetWindowRgnBox, HDC, HFONT, HGDIOBJ, HMONITOR, HOLLOW_BRUSH,
    MONITOR_DEFAULTTOPRIMARY, MONITORINFO, MonitorFromPoint, OUT_DEFAULT_PRECIS, PS_DOT, PS_INSIDEFRAME, ReleaseDC, RoundRect, SelectObject,
};
use windows::Win32::System::Console::{ATTACH_PARENT_PROCESS, AttachConsole};
use windows::Win32::System::Diagnostics::Debug::{SEM_FAILCRITICALERRORS, SEM_NOGPFAULTERRORBOX, SetErrorMode};
use windows::Win32::UI::HiDpi::{
    DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2, GetAwarenessFromDpiAwarenessContext, GetDpiForMonitor,
    GetWindowDpiAwarenessContext, MDT_EFFECTIVE_DPI, SetProcessDpiAwarenessContext,
};
use windows::Win32::UI::WindowsAndMessaging::{
    GWL_EXSTYLE, GWL_STYLE, GetClassNameW, GetWindowDisplayAffinity, GetWindowLongPtrW, GetWindowRect,
    SetWindowDisplayAffinity, WDA_EXCLUDEFROMCAPTURE, WDA_NONE, WS_EX_APPWINDOW, WS_EX_NOACTIVATE, WS_EX_TOOLWINDOW,
    WS_EX_TOPMOST,
};
use windows::core::w;

pub const BASE_DPI: u32 = 96;
/// `WDA_EXCLUDEFROMCAPTURE` 값 (S-10 #22: Windows 10 2004 이상).
pub const AFFINITY_EXCLUDE: u32 = 0x11;

pub fn wide(s: &str) -> Vec<u16> {
    s.encode_utf16().chain(std::iter::once(0)).collect()
}

/// 고정 길이 UTF-16 칸에 넣는다(넘치면 자르고 끝은 0).
pub fn copy_wide<const N: usize>(dst: &mut [u16; N], s: &str) {
    let mut i = 0;
    for u in s.encode_utf16() {
        if i + 1 >= N {
            break;
        }
        dst[i] = u;
        i += 1;
    }
    for slot in dst.iter_mut().skip(i) {
        *slot = 0;
    }
}

pub fn rgb(r: u8, g: u8, b: u8) -> COLORREF {
    COLORREF(u32::from(r) | (u32::from(g) << 8) | (u32::from(b) << 16))
}

/// 1 DIP 굵기의 안쪽 테두리(가운데 비움) — 둥근 사각형(`ellipse` = 모서리 타원 지름). 밝은·고대비 테마의 버튼·막대 가장자리(SPEC-R13 D-18).
/// `r` 은 칠한 사각형과 같은 닫힌 구간(오른쪽·아래 +1 은 여기서 더한다). 어두운 테마는 부르지 않는다(`theme::edge()` 가 `None`).
pub fn stroke_round(hdc: HDC, r: RECT, ellipse: i32, dpi: u32, color: (u8, u8, u8)) {
    stroke_round_styled(hdc, r, ellipse, dpi, color, false);
}

/// [`stroke_round`] + 점선(누를 수 없는 버튼 — 감사 결함 1). 점선은 GDI 의 `PS_DOT`(굵기 1 픽셀 고정 — 굵은 펜은 점선이 안 된다).
pub fn stroke_round_styled(hdc: HDC, r: RECT, ellipse: i32, dpi: u32, color: (u8, u8, u8), dashed: bool) {
    let width = px(dpi, 1.0).max(1);
    unsafe {
        let pen = if dashed {
            CreatePen(PS_DOT, 1, rgb(color.0, color.1, color.2))
        } else {
            CreatePen(PS_INSIDEFRAME, width, rgb(color.0, color.1, color.2))
        };
        let old_pen = SelectObject(hdc, HGDIOBJ(pen.0));
        let old_brush = SelectObject(hdc, GetStockObject(HOLLOW_BRUSH));
        let _ = RoundRect(hdc, r.left, r.top, r.right + 1, r.bottom + 1, ellipse, ellipse);
        SelectObject(hdc, old_brush);
        SelectObject(hdc, old_pen);
        let _ = DeleteObject(HGDIOBJ(pen.0));
    }
}

/// DIP → 물리 픽셀 (반올림).
pub fn px(dpi: u32, dip: f64) -> i32 {
    (dip * f64::from(dpi) / f64::from(BASE_DPI)).round() as i32
}

pub fn raw(hwnd: HWND) -> isize {
    hwnd.0 as isize
}

pub fn from_raw(raw: isize) -> HWND {
    HWND(raw as *mut core::ffi::c_void)
}

pub fn last_error() -> u32 {
    unsafe { GetLastError().0 }
}

/// Windows 오류 보고·치명 오류 대화 상자를 끈다 (개발자 화면에 모달 창이 뜨지 않게).
pub fn quiet_error_mode() {
    unsafe {
        SetErrorMode(SEM_FAILCRITICALERRORS | SEM_NOGPFAULTERRORBOX);
    }
}

/// GUI 하위 시스템 실행 파일이 명령줄 안내를 부모 콘솔에 쓸 수 있게 한다(콘솔이 없으면 조용히 실패).
pub fn attach_parent_console() {
    unsafe {
        let _ = AttachConsole(ATTACH_PARENT_PROCESS);
    }
}

/// Per-Monitor V2. 어떤 창보다 먼저 불러야 한다(SetProcessDpiAwarenessContext 문서).
pub fn set_dpi_awareness() -> bool {
    unsafe { SetProcessDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2) }.is_ok()
}

/// 창의 DPI 인식 수준 (0 인식 안 함, 1 시스템, 2 모니터별 — V1·V2 모두 2).
pub fn awareness(hwnd: HWND) -> i32 {
    unsafe { GetAwarenessFromDpiAwarenessContext(GetWindowDpiAwarenessContext(hwnd)).0 }
}

pub fn primary_monitor() -> HMONITOR {
    unsafe { MonitorFromPoint(POINT { x: 0, y: 0 }, MONITOR_DEFAULTTOPRIMARY) }
}

pub fn monitor_info(hmon: HMONITOR) -> Option<(RECT, RECT)> {
    let mut mi = MONITORINFO { cbSize: std::mem::size_of::<MONITORINFO>() as u32, ..Default::default() };
    if unsafe { GetMonitorInfoW(hmon, &mut mi) }.as_bool() { Some((mi.rcMonitor, mi.rcWork)) } else { None }
}

/// 모니터의 유효 DPI. 읽지 못하면 96.
pub fn monitor_dpi(hmon: HMONITOR) -> u32 {
    let (mut x, mut y) = (0u32, 0u32);
    match unsafe { GetDpiForMonitor(hmon, MDT_EFFECTIVE_DPI, &mut x, &mut y) } {
        Ok(()) if x > 0 => x,
        _ => BASE_DPI,
    }
}

pub fn window_rect(hwnd: HWND) -> RECT {
    let mut r = RECT::default();
    unsafe {
        let _ = GetWindowRect(hwnd, &mut r);
    }
    r
}

/// (영역 종류, 상자) — 0 = 영역 없음(ERROR), 1 = NULLREGION, 2 = SIMPLEREGION, 3 = COMPLEXREGION.
pub fn region_box(hwnd: HWND) -> (i32, RECT) {
    let mut b = RECT::default();
    let kind = unsafe { GetWindowRgnBox(hwnd, &mut b) };
    (kind.0, b)
}

pub fn rect_str(r: &RECT) -> String {
    format!("({},{})-({},{}) {}x{}", r.left, r.top, r.right, r.bottom, r.right - r.left, r.bottom - r.top)
}

pub fn rect_contains(r: &RECT, p: POINT) -> bool {
    p.x >= r.left && p.x < r.right && p.y >= r.top && p.y < r.bottom
}

pub fn style_bits(hwnd: HWND) -> (u32, u32) {
    unsafe { (GetWindowLongPtrW(hwnd, GWL_STYLE) as u32, GetWindowLongPtrW(hwnd, GWL_EXSTYLE) as u32) }
}

pub fn describe_styles(hwnd: HWND) -> String {
    let (style, ex) = style_bits(hwnd);
    format!(
        "style=0x{style:08x} exstyle=0x{ex:08x} topmost={} noactivate={} toolwindow={} appwindow={}",
        ex & WS_EX_TOPMOST.0 != 0,
        ex & WS_EX_NOACTIVATE.0 != 0,
        ex & WS_EX_TOOLWINDOW.0 != 0,
        ex & WS_EX_APPWINDOW.0 != 0
    )
}

pub fn class_name(hwnd: HWND) -> String {
    let mut buf = [0u16; 128];
    let n = unsafe { GetClassNameW(hwnd, &mut buf) };
    String::from_utf16_lossy(&buf[..n.clamp(0, 128) as usize])
}

/// 캡처 제외 적용 결과 (F-01.14). `readback` = `GetWindowDisplayAffinity` 로 다시 읽은 값.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Affinity {
    pub requested_exclude: bool,
    /// 실패 시 HRESULT
    pub set_error: Option<i32>,
    pub readback: Option<u32>,
}

impl Affinity {
    /// 요청한 상태가 실제로 걸렸는가.
    pub fn effective(&self) -> bool {
        let want = if self.requested_exclude { AFFINITY_EXCLUDE } else { WDA_NONE.0 };
        self.set_error.is_none() && self.readback == Some(want)
    }

    /// 실제 상태: 제외가 걸려 있으면 true.
    pub fn excluded(&self) -> bool {
        self.readback == Some(AFFINITY_EXCLUDE)
    }

    pub fn describe(&self) -> String {
        format!(
            "affinity_requested={} set={} readback={}",
            if self.requested_exclude { "exclude" } else { "none" },
            self.set_error.map(|e| format!("err(0x{:08x})", e as u32)).unwrap_or_else(|| "ok".into()),
            self.readback.map(|v| format!("0x{v:x}")).unwrap_or_else(|| "unreadable".into())
        )
    }
}

/// `SetWindowDisplayAffinity` 후 `GetWindowDisplayAffinity` 로 확인한다. 창은 이 프로세스 소유여야 한다.
pub fn apply_capture_exclude(hwnd: HWND, exclude: bool) -> Affinity {
    let value = if exclude { WDA_EXCLUDEFROMCAPTURE } else { WDA_NONE };
    let set_error = unsafe { SetWindowDisplayAffinity(hwnd, value) }.err().map(|e| e.code().0);
    let mut v: u32 = 0;
    let readback = unsafe { GetWindowDisplayAffinity(hwnd, &mut v) }.ok().map(|_| v);
    Affinity { requested_exclude: exclude, set_error, readback }
}

/// 지금 걸린 표시 선호 값만 읽는다 (바꾸지 않음).
pub fn affinity_readback(hwnd: HWND) -> Option<u32> {
    let mut v: u32 = 0;
    unsafe { GetWindowDisplayAffinity(hwnd, &mut v) }.ok().map(|_| v)
}

/// GDI 글꼴 (삭제는 Drop).
pub struct Font(pub HFONT);

impl Drop for Font {
    fn drop(&mut self) {
        if !self.0.is_invalid() {
            unsafe {
                let _ = DeleteObject(HGDIOBJ(self.0.0));
            }
        }
    }
}

/// 맑은 고딕, 글자 높이 `dip` (DPI 반영). 맑은 고딕이 없으면 GDI 가 한글 글꼴로 대체한다.
pub fn make_font(dpi: u32, dip: f64, semibold: bool) -> Font {
    let weight = if semibold { FW_SEMIBOLD.0 } else { FW_NORMAL.0 } as i32;
    let f = unsafe {
        CreateFontW(
            -px(dpi, dip),
            0,
            0,
            0,
            weight,
            0,
            0,
            0,
            DEFAULT_CHARSET,
            OUT_DEFAULT_PRECIS,
            CLIP_DEFAULT_PRECIS,
            CLEARTYPE_QUALITY,
            0,
            w!("Malgun Gothic"),
        )
    };
    Font(f)
}

/// 화면 DC (글자 너비 재기용, 해제는 Drop).
pub struct ScreenDc(pub HDC);

impl ScreenDc {
    pub fn new() -> ScreenDc {
        ScreenDc(unsafe { GetDC(None) })
    }
}

impl Drop for ScreenDc {
    fn drop(&mut self) {
        unsafe {
            ReleaseDC(None, self.0);
        }
    }
}

/// `font` 로 그렸을 때의 글자 너비(물리 px).
pub fn text_width(hdc: HDC, font: &Font, s: &str) -> i32 {
    let u: Vec<u16> = s.encode_utf16().collect();
    let mut sz = SIZE::default();
    unsafe {
        let old = SelectObject(hdc, HGDIOBJ(font.0.0));
        let _ = GetTextExtentPoint32W(hdc, &u, &mut sz);
        SelectObject(hdc, old);
    }
    sz.cx
}

/// 글자 높이(물리 px) — 세로 가운데 정렬용.
pub fn text_height(hdc: HDC, font: &Font) -> i32 {
    let u: Vec<u16> = "가Ag".encode_utf16().collect(); // text-exempt: 글자 높이 재기용 견본(화면 글자 아님)
    let mut sz = SIZE::default();
    unsafe {
        let old = SelectObject(hdc, HGDIOBJ(font.0.0));
        let _ = GetTextExtentPoint32W(hdc, &u, &mut sz);
        SelectObject(hdc, old);
    }
    sz.cy
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn px_rounding() {
        assert_eq!(px(96, 360.0), 360);
        assert_eq!(px(120, 360.0), 450);
        assert_eq!(px(144, 360.0), 540);
        assert_eq!(px(120, 28.0), 35);
        assert_eq!(px(144, 28.0), 42);
    }

    #[test]
    fn copy_wide_truncates_and_terminates() {
        let mut buf = [1u16; 4];
        copy_wide(&mut buf, "abcdef");
        assert_eq!(buf, [b'a' as u16, b'b' as u16, b'c' as u16, 0]);
    }
}
