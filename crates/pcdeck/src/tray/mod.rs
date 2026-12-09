//! 트레이 아이콘 (F-01.11) — 상태 색 아이콘, 툴팁, 경고 말풍선, 메뉴.
//!
//! - 아이콘은 실행 중에 그린다(리소스 파일 없음): 32bpp 알파 비트맵에 상태 색 원 하나 + 모양 단서(`icon.rs`, D-10).
//! - 아이콘 색은 **작업 표시줄 쪽 모드**(`taskbar.rs`, D-19)를 따른다 — 앱 테마가 아니다.
//! - 메뉴에는 **막대를 다시 보이는 방법이 항상 있다**(F-01.11 — 숨김·자기 검사 실패·전체 화면 중 모두).
//! - 탐색기가 다시 시작되면(`TaskbarCreated`) 아이콘을 다시 넣는다.
//! - 메뉴는 `TrackPopupMenu` 의 모달 루프를 돈다 — 부르는 쪽은 앱 상태를 빌리지 않은 채로 불러야 한다.

pub(crate) mod icon;
mod taskbar;

pub use taskbar::current_icon_theme;

use crate::theme::level_rgb_in;
use crate::win;
use pcdeck_core::model::GaugeLevel;
use pcdeck_core::ui_theme::Theme;
use windows::Win32::Foundation::{HWND, LPARAM, POINT, WPARAM};
use windows::Win32::Graphics::Gdi::{
    BI_RGB, BITMAPINFO, BITMAPINFOHEADER, CreateBitmap, CreateDIBSection, DIB_RGB_COLORS, DeleteObject, HGDIOBJ,
};
use windows::Win32::UI::HiDpi::GetSystemMetricsForDpi;
use windows::Win32::UI::Shell::{
    NIF_ICON, NIF_INFO, NIF_MESSAGE, NIF_SHOWTIP, NIF_TIP, NIIF_WARNING, NIM_ADD, NIM_DELETE, NIM_MODIFY,
    NIM_SETVERSION, NOTIFYICON_VERSION_4, NOTIFYICONDATAW, Shell_NotifyIconW,
};
use windows::Win32::UI::WindowsAndMessaging::{
    AppendMenuW, CreateIconIndirect, CreatePopupMenu, DestroyIcon, DestroyMenu, GetCursorPos, HICON, ICONINFO,
    MF_GRAYED, MF_SEPARATOR, MF_STRING, PostMessageW, SM_CXSMICON, SetForegroundWindow, TPM_NONOTIFY, TPM_RETURNCMD,
    TPM_RIGHTBUTTON, TrackPopupMenu, WM_NULL,
};
use windows::core::PCWSTR;

pub const TRAY_ID: u32 = 1;
/// NOTIFYICON_VERSION_4 콜백의 lParam 하위 워드 값 (shellapi.h).
pub const NIN_SELECT: u32 = 0x0400;
pub const NIN_KEYSELECT: u32 = 0x0401;

/// 네 상태의 아이콘(그 테마의 상태 색 + 모양 단서).
fn make_icons(size: i32, theme: Theme) -> Vec<(GaugeLevel, HICON)> {
    [GaugeLevel::Normal, GaugeLevel::Caution, GaugeLevel::Danger, GaugeLevel::Unknown]
        .into_iter()
        .filter_map(|l| make_icon(size, theme, l).map(|i| (l, i)))
        .collect()
}

fn make_icon(size: i32, theme: Theme, level: GaugeLevel) -> Option<HICON> {
    let pixels = icon::circle_pixels(size, level_rgb_in(theme, level), level);
    let bmi = BITMAPINFO {
        bmiHeader: BITMAPINFOHEADER {
            biSize: std::mem::size_of::<BITMAPINFOHEADER>() as u32,
            biWidth: size,
            biHeight: -size, // 위→아래
            biPlanes: 1,
            biBitCount: 32,
            biCompression: BI_RGB.0,
            ..Default::default()
        },
        ..Default::default()
    };
    unsafe {
        let mut bits: *mut core::ffi::c_void = std::ptr::null_mut();
        let color = CreateDIBSection(None, &bmi, DIB_RGB_COLORS, &mut bits, None, 0).ok()?;
        if bits.is_null() {
            let _ = DeleteObject(HGDIOBJ(color.0));
            return None;
        }
        std::ptr::copy_nonoverlapping(pixels.as_ptr(), bits.cast::<u32>(), pixels.len());
        let mask = CreateBitmap(size, size, 1, 1, None);
        let info = ICONINFO { fIcon: true.into(), xHotspot: 0, yHotspot: 0, hbmMask: mask, hbmColor: color };
        let icon = CreateIconIndirect(&info).ok();
        let _ = DeleteObject(HGDIOBJ(color.0));
        let _ = DeleteObject(HGDIOBJ(mask.0));
        icon
    }
}

pub struct Tray {
    hwnd: HWND,
    callback: u32,
    icons: Vec<(GaugeLevel, HICON)>,
    /// 아이콘 한 변(px) — 테마가 바뀌면 같은 크기로 다시 만든다
    size: i32,
    /// 지금 아이콘 색의 테마 — 작업 표시줄 모드(D-19)
    icon_theme: Theme,
    level: GaugeLevel,
    tip: String,
    pub added: bool,
}

impl Tray {
    /// `dpi` = 주 모니터 DPI (아이콘 크기용). `icon_theme` = 작업 표시줄 쪽 테마(`current_icon_theme`).
    pub fn new(hwnd: HWND, callback: u32, dpi: u32, icon_theme: Theme) -> Tray {
        let size = unsafe { GetSystemMetricsForDpi(SM_CXSMICON, dpi) }.clamp(16, 64);
        Tray {
            hwnd,
            callback,
            icons: make_icons(size, icon_theme),
            size,
            icon_theme,
            level: GaugeLevel::Unknown,
            tip: "pcdeck".into(),
            added: false,
        }
    }

    /// 아이콘 색에 쓴 테마.
    pub fn icon_theme(&self) -> Theme {
        self.icon_theme
    }

    /// 작업 표시줄 모드(또는 고대비)가 바뀌었을 때(`app/theme_switch.rs`): 상태 색 원을 그 테마의 색으로 다시 만들고 옛 아이콘을 지운다. 돌려주는
    /// 값 = 넣어 둔 아이콘을 바꿨는가(아직 넣지 못했으면 다음 `add` 가 새 아이콘을 쓴다).
    pub fn recolor(&mut self, theme: Theme) -> bool {
        self.icon_theme = theme;
        let old = std::mem::replace(&mut self.icons, make_icons(self.size, theme));
        let shown = self.added && unsafe { Shell_NotifyIconW(NIM_MODIFY, &self.data()) }.as_bool();
        for (_, i) in old {
            // SAFETY: 우리가 만든 아이콘. 셸에는 위 NIM_MODIFY 로 새 아이콘을 넘겼으므로 옛 손잡이는 더 쓰이지 않는다(넣지 못한 상태면 처음부터 셸 밖)
            unsafe {
                let _ = DestroyIcon(i);
            }
        }
        shown
    }

    fn icon(&self) -> HICON {
        self.icons.iter().find(|(l, _)| *l == self.level).map(|(_, i)| *i).unwrap_or_default()
    }

    fn data(&self) -> NOTIFYICONDATAW {
        let mut d = NOTIFYICONDATAW {
            cbSize: std::mem::size_of::<NOTIFYICONDATAW>() as u32,
            hWnd: self.hwnd,
            uID: TRAY_ID,
            uFlags: NIF_MESSAGE | NIF_ICON | NIF_TIP | NIF_SHOWTIP,
            uCallbackMessage: self.callback,
            hIcon: self.icon(),
            ..Default::default()
        };
        win::copy_wide(&mut d.szTip, &self.tip);
        d
    }

    /// 넣기(또는 탐색기 재시작 뒤 다시 넣기). 반환: 성공 여부.
    pub fn add(&mut self) -> bool {
        let mut d = self.data();
        let ok = unsafe { Shell_NotifyIconW(NIM_ADD, &d) }.as_bool();
        if ok {
            d.Anonymous.uVersion = NOTIFYICON_VERSION_4;
            unsafe {
                let _ = Shell_NotifyIconW(NIM_SETVERSION, &d);
            }
        }
        self.added = ok;
        ok
    }

    pub fn update(&mut self, level: GaugeLevel, tip: &str) {
        if self.level == level && self.tip == tip {
            return;
        }
        self.level = level;
        self.tip = tip.to_owned();
        if self.added {
            let d = self.data();
            unsafe {
                let _ = Shell_NotifyIconW(NIM_MODIFY, &d);
            }
        }
    }

    /// 경고 말풍선 (자기 검사 실패 등).
    pub fn warn(&mut self, title: &str, text: &str) -> bool {
        if !self.added {
            return false;
        }
        let mut d = self.data();
        d.uFlags |= NIF_INFO;
        d.dwInfoFlags = NIIF_WARNING;
        win::copy_wide(&mut d.szInfoTitle, title);
        win::copy_wide(&mut d.szInfo, text);
        unsafe { Shell_NotifyIconW(NIM_MODIFY, &d) }.as_bool()
    }

    pub fn remove(&mut self) {
        if self.added {
            let d = self.data();
            unsafe {
                let _ = Shell_NotifyIconW(NIM_DELETE, &d);
            }
            self.added = false;
        }
    }
}

impl Drop for Tray {
    fn drop(&mut self) {
        self.remove();
        for (_, i) in self.icons.drain(..) {
            unsafe {
                let _ = DestroyIcon(i);
            }
        }
    }
}

/// 메뉴 한 줄.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum MenuItem {
    Item { id: u32, text: String, enabled: bool },
    Separator,
}

/// 메뉴를 띄우고 고른 명령 번호를 돌려준다(취소 = None). **앱 상태를 빌리지 않은 채로 부를 것.**
/// `SetForegroundWindow` 는 메뉴가 바깥 클릭으로 닫히게 하는 데 필요하다(TrackPopupMenu 문서의 주의 사항).
pub fn show_menu(owner: HWND, items: &[MenuItem]) -> Option<u32> {
    unsafe {
        let menu = CreatePopupMenu().ok()?;
        for it in items {
            match it {
                MenuItem::Item { id, text, enabled } => {
                    let w = win::wide(text);
                    let flags = if *enabled { MF_STRING } else { MF_STRING | MF_GRAYED };
                    let _ = AppendMenuW(menu, flags, *id as usize, PCWSTR(w.as_ptr()));
                }
                MenuItem::Separator => {
                    let _ = AppendMenuW(menu, MF_SEPARATOR, 0, PCWSTR::null());
                }
            }
        }
        let mut pt = POINT::default();
        let _ = GetCursorPos(&mut pt);
        let _ = SetForegroundWindow(owner);
        let cmd = TrackPopupMenu(menu, TPM_RETURNCMD | TPM_NONOTIFY | TPM_RIGHTBUTTON, pt.x, pt.y, None, owner, None);
        let _ = PostMessageW(Some(owner), WM_NULL, WPARAM(0), LPARAM(0));
        let _ = DestroyMenu(menu);
        let id = cmd.0 as u32;
        (id != 0).then_some(id)
    }
}


