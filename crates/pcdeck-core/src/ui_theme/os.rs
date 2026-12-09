//! Windows 테마 상태 읽기 (F-39.2 `auto`) — OS 에서 읽는 자리는 이 파일 하나. **읽기만** 한다(OS 설정을 바꾸는 호출 0).
//!
//! `[문서 대조]`(learn.microsoft.com, 2026-12-07):
//! - `SystemParametersInfoW(SPI_GETHIGHCONTRAST = 0x0042, …)`: "pvParam 은 HIGHCONTRAST 구조를 가리켜야 한다. cbSize 와 uiParam 을
//!   sizeof(HIGHCONTRAST) 로 둔다"(nf-winuser-systemparametersinfow). 구조는 `{UINT cbSize; DWORD dwFlags; LPWSTR lpszDefaultScheme;}`,
//!   `HCF_HIGHCONTRASTON = 0x00000001` "고대비 기능이 켜져 있다"(ns-winuser-highcontrastw). windows 크레이트는 이 구조를
//!   `Win32_UI_Accessibility` 기능에 두므로(이 크레이트는 켜지 않았다 — UI 자동화 바인딩 전체가 따라온다) 같은 모양을 여기 적는다.
//!   - `lpszDefaultScheme`: 같은 문서는 "시스템이 버퍼를 할당하고 LocalFree 로 해제" 라고 적는다. 우리는 이 칸을 읽지 않고 **해제도
//!     하지 않는다** — 해제 주체가 문서 밖에서 확인되지 않았고(잘못 해제하면 힙 손상), 이 함수는 시작·테마 알림 때만 불려 남는 양이
//!     작다. CTO 확인 항목으로 보고.
//! - `AppsUseLightTheme`(`HKCU\Software\Microsoft\Windows\CurrentVersion\Themes\Personalize`, REG_DWORD, 1 = 앱 밝게): **공식 문서 없음.**
//!   공식 안내("Support Dark and Light themes in Win32 apps")는 WinRT `UISettings.GetColorValue(Foreground)` + `ColorValuesChanged` 를
//!   쓴다 — 이 크레이트는 WinRT 기능을 켜지 않았고 SPEC-R13 D-8 이 레지스트리 값을 정했다. 값이 없거나 형식이 다르면 `None`
//!   (호출자는 pcdeck 기본인 어두운 쪽 — F-39.1).
//! - `RegGetValueW`: `RRF_RT_REG_DWORD` 로 형식을 DWORD 로 제한(다르면 오류), 길이는 바이트.

use super::choice::OsTheme;
use windows::Win32::Foundation::ERROR_SUCCESS;
use windows::Win32::System::Registry::{HKEY_CURRENT_USER, RRF_RT_REG_DWORD, RegGetValueW};
use windows::Win32::UI::WindowsAndMessaging::{SPI_GETHIGHCONTRAST, SYSTEM_PARAMETERS_INFO_UPDATE_FLAGS, SystemParametersInfoW};
use windows::core::w;

/// winuser.h `HIGHCONTRASTW` — 모양은 머리말 `[문서 대조]`.
#[repr(C)]
struct HighContrastW {
    cb_size: u32,
    dw_flags: u32,
    lpsz_default_scheme: *mut u16,
}

/// winuser.h `HCF_HIGHCONTRASTON`.
const HCF_HIGHCONTRASTON: u32 = 0x0000_0001;

/// 지금 Windows 상태(고대비·앱 모드). 시험은 이 함수를 부르지 않고 [`OsTheme`] 를 직접 만든다.
pub fn read_os_theme() -> OsTheme {
    OsTheme { high_contrast: high_contrast_on(), apps_light: apps_use_light_theme().unwrap_or(false) }
}

/// Windows 고대비가 켜져 있는가. 읽지 못하면 false.
pub fn high_contrast_on() -> bool {
    let size = std::mem::size_of::<HighContrastW>() as u32;
    let mut hc = HighContrastW { cb_size: size, dw_flags: 0, lpsz_default_scheme: std::ptr::null_mut() };
    // SAFETY: pvParam 은 이 함수 안의 지역 구조(크기 = cbSize = uiParam), 호출 동안 살아 있다. 읽기 동작(GET)이라 OS 설정을 바꾸지 않는다.
    let ok = unsafe {
        SystemParametersInfoW(
            SPI_GETHIGHCONTRAST,
            size,
            Some((&raw mut hc).cast()),
            SYSTEM_PARAMETERS_INFO_UPDATE_FLAGS(0),
        )
    };
    // `lpszDefaultScheme` 은 해제하지 않는다(SPEC D-20). 문서(HIGHCONTRASTW)는 "The system allocates this buffer, free it with
    // LocalFree." 라고 적지만, 2026-12-08 R13 게이트에서 GET 직후 LocalFree 를 넣자 `reading_is_stable_and_side_effect_free` 시험
    // 프로세스가 비정상 종료(exit 127)했다 — 이 포인터는 호출자가 풀 버퍼가 아니다(실측 > 문서). 내용도 읽지 않는다.
    ok.is_ok() && hc.dw_flags & HCF_HIGHCONTRASTON != 0
}

/// 앱 모드가 밝게인가(`AppsUseLightTheme` ≠ 0). 값이 없거나 DWORD 가 아니면 `None`.
pub fn apps_use_light_theme() -> Option<bool> {
    let mut value: u32 = 0;
    let mut len = std::mem::size_of::<u32>() as u32;
    // SAFETY: 키·이름은 NUL 로 끝나는 정적 UTF-16, 출력은 지역 u32 와 그 바이트 길이(호출 동안 살아 있다). 읽기만 한다.
    let e = unsafe {
        RegGetValueW(
            HKEY_CURRENT_USER,
            w!(r"Software\Microsoft\Windows\CurrentVersion\Themes\Personalize"),
            w!("AppsUseLightTheme"),
            RRF_RT_REG_DWORD,
            None,
            Some((&raw mut value).cast()),
            Some(&mut len),
        )
    };
    (e == ERROR_SUCCESS).then_some(value != 0)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// 구조 크기 = x64 의 HIGHCONTRASTW(4 + 4 + 포인터 8) — cbSize 로 넘기는 값이 문서의 sizeof 와 같아야 한다.
    #[test]
    fn struct_layout_matches_winuser() {
        assert_eq!(std::mem::size_of::<HighContrastW>(), 8 + std::mem::size_of::<*mut u16>());
        assert_eq!(std::mem::offset_of!(HighContrastW, lpsz_default_scheme), 8);
    }

    /// 실제 OS 읽기 — 값은 이 PC 에 따라 다르므로 부르기만 한다(바꾸지 않는다). 두 번 읽어도 같은 값.
    #[test]
    fn reading_is_stable_and_side_effect_free() {
        assert_eq!(read_os_theme(), read_os_theme());
    }
}
