//! 트레이 아이콘이 따르는 테마 (SPEC-R13 D-19) — **작업 표시줄 쪽** 모드를 따른다(앱 모드가 아니라).
//!
//! 트레이 아이콘은 앱 창 위가 아니라 작업 표시줄 위에 놓인다. 앱 모드(`AppsUseLightTheme`)가 밝은데 작업 표시줄이 어두우면(Windows 의 기본
//! 조합) 밝은 테마 색 원은 어두운 바탕 위에서 흐려진다 — 그래서 아이콘의 색은 `SystemUsesLightTheme`(작업 표시줄·시작 메뉴 모드)로 고른다.
//! 고대비가 켜져 있으면 무엇이든 고대비(시스템 색 — 작업 표시줄도 같은 시스템 색을 쓴다). 판정은 순수 함수 [`icon_theme`], 레지스트리 읽기는
//! [`read_system_uses_light`] 하나(읽기만 — Windows 설정을 바꾸지 않는다).
//!
//! `[문서 대조]` `RegGetValueW`(learn.microsoft.com nf-winreg-reggetvaluew): `RRF_RT_REG_DWORD` 로 DWORD 만 받고 길이는 바이트, 성공 = `ERROR_SUCCESS`.
//! `SystemUsesLightTheme`(`HKCU\Software\Microsoft\Windows\CurrentVersion\Themes\Personalize`, 1 = 작업 표시줄 밝게): **공식 문서 없음** —
//! `AppsUseLightTheme` 와 같은 키의 짝 값이고 SPEC-R13 D-19 가 정했다. 값이 없거나 DWORD 가 아니면 `None` → 어두운 쪽(Windows 기본).

use pcdeck_core::ui_theme::{OsTheme, Theme};
use windows::Win32::Foundation::ERROR_SUCCESS;
use windows::Win32::System::Registry::{HKEY_CURRENT_USER, RRF_RT_REG_DWORD, RegGetValueW};
use windows::core::w;

/// 트레이 아이콘이 쓸 테마 — 고대비면 고대비, 아니면 작업 표시줄이 밝으면 밝은, 그 밖(어둡거나 모름)은 어두운.
pub fn icon_theme(high_contrast: bool, system_light: Option<bool>) -> Theme {
    if high_contrast {
        Theme::HighContrast
    } else if system_light == Some(true) {
        Theme::Light
    } else {
        Theme::Dark
    }
}

/// 작업 표시줄 모드가 밝게인가(`SystemUsesLightTheme` ≠ 0). 값이 없거나 DWORD 가 아니면 `None`. 읽기만 한다.
pub fn read_system_uses_light() -> Option<bool> {
    let mut value: u32 = 0;
    let mut len = std::mem::size_of::<u32>() as u32;
    // SAFETY: 키·이름은 NUL 로 끝나는 정적 UTF-16, 출력은 지역 u32 와 그 바이트 길이(호출 동안 살아 있다). 읽기만 한다.
    let e = unsafe {
        RegGetValueW(
            HKEY_CURRENT_USER,
            w!(r"Software\Microsoft\Windows\CurrentVersion\Themes\Personalize"),
            w!("SystemUsesLightTheme"),
            RRF_RT_REG_DWORD,
            None,
            Some((&raw mut value).cast()),
            Some(&mut len),
        )
    };
    (e == ERROR_SUCCESS).then_some(value != 0)
}

/// 지금 아이콘 테마(실제 Windows 상태). 시험 모드가 Windows 상태를 대신 넣었으면(`os_override`) 그 값의 앱 모드를 작업 표시줄 모드로도 쓴다.
pub fn current_icon_theme(os: OsTheme, os_override: bool) -> Theme {
    let system_light = if os_override { Some(os.apps_light) } else { read_system_uses_light() };
    icon_theme(os.high_contrast, system_light)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// D-19: 고대비 우선 → 작업 표시줄 모드(밝음만 밝은 테마) → 모르면 어두운.
    #[test]
    fn follows_the_taskbar_mode_and_high_contrast_wins() {
        assert_eq!(icon_theme(true, Some(true)), Theme::HighContrast);
        assert_eq!(icon_theme(true, None), Theme::HighContrast);
        assert_eq!(icon_theme(false, Some(true)), Theme::Light, "작업 표시줄 밝게 → 밝은 색 원");
        assert_eq!(icon_theme(false, Some(false)), Theme::Dark);
        assert_eq!(icon_theme(false, None), Theme::Dark, "값이 없으면 어두운(Windows 기본)");
    }

    /// 앱 모드와 작업 표시줄 모드가 다르면 작업 표시줄 쪽을 따른다(시험 모드 주입 경로).
    #[test]
    fn injected_state_uses_apps_mode_for_both() {
        let os = OsTheme { high_contrast: false, apps_light: true };
        assert_eq!(current_icon_theme(os, true), Theme::Light);
        let dark = OsTheme { high_contrast: false, apps_light: false };
        assert_eq!(current_icon_theme(dark, true), Theme::Dark);
        assert_eq!(current_icon_theme(OsTheme { high_contrast: true, apps_light: false }, true), Theme::HighContrast);
    }

    /// 실제 읽기 — 값은 PC 에 따라 다르므로 부르기만 한다(두 번 읽어도 같다, 아무것도 바꾸지 않는다).
    #[test]
    fn reading_is_stable() {
        assert_eq!(read_system_uses_light(), read_system_uses_light());
    }
}
