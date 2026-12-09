//! 테마 값 이름과 판정 (순수 — OS 를 읽지 않는다). SPEC-R13 D-8 · 03 F-39.2 · CQ-12.
//!
//! 판정 규칙(위에서부터 먼저 맞는 것):
//! 1. Windows 고대비가 켜져 있으면 → `high_contrast` (설정이 `dark`·`light` 여도 — 접근성 우선, CQ-12)
//! 2. 설정이 `dark`·`light` 면 → 그것
//! 3. 설정이 `auto` 면 → Windows 앱 모드(밝게 = `light`, 어둡게 = `dark`)

/// 설정 `ui_theme` 의 값(03 §4.6, SPEC-R13 D-8 — 고대비는 고르는 값이 아니다).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum UiTheme {
    Auto,
    Dark,
    Light,
}

impl UiTheme {
    pub const ALL: [UiTheme; 3] = [UiTheme::Auto, UiTheme::Dark, UiTheme::Light];

    pub fn as_str(self) -> &'static str {
        match self {
            UiTheme::Auto => "auto",
            UiTheme::Dark => "dark",
            UiTheme::Light => "light",
        }
    }

    pub fn parse(s: &str) -> Option<UiTheme> {
        UiTheme::ALL.into_iter().find(|t| t.as_str() == s)
    }
}

/// 지금 화면에 쓰는 테마 셋(F-39.1).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Theme {
    Dark,
    Light,
    HighContrast,
}

impl Theme {
    pub const ALL: [Theme; 3] = [Theme::Dark, Theme::Light, Theme::HighContrast];

    /// ack 값·IPC 값·기록 값(`dark`/`light`/`high_contrast`).
    pub fn as_str(self) -> &'static str {
        match self {
            Theme::Dark => "dark",
            Theme::Light => "light",
            Theme::HighContrast => "high_contrast",
        }
    }

    pub fn parse(s: &str) -> Option<Theme> {
        Theme::ALL.into_iter().find(|t| t.as_str() == s)
    }
}

/// Windows 에서 읽은 상태 둘([`super::os::read_os_theme`]). 시험은 이 값을 직접 만들어 넣는다.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct OsTheme {
    /// `SPI_GETHIGHCONTRAST` 의 `HCF_HIGHCONTRASTON`
    pub high_contrast: bool,
    /// 앱 모드가 밝게(`AppsUseLightTheme` = 1). 읽지 못하면 false(= pcdeck 기본인 어두운 쪽, F-39.1)
    pub apps_light: bool,
}

/// 설정 값과 Windows 상태로 지금 테마를 고른다(머리말 규칙 1~3).
pub fn resolve(chosen: UiTheme, os: OsTheme) -> Theme {
    if os.high_contrast {
        return Theme::HighContrast;
    }
    match chosen {
        UiTheme::Dark => Theme::Dark,
        UiTheme::Light => Theme::Light,
        UiTheme::Auto => {
            if os.apps_light {
                Theme::Light
            } else {
                Theme::Dark
            }
        }
    }
}

/// 사용자가 직접 고른 테마(`dark`·`light`)를 Windows 고대비가 이기고 있는가 — 화면의 "Windows 고대비가 켜져 있습니다" 안내 조건(D-8).
pub fn high_contrast_overrides(chosen: UiTheme, os: OsTheme) -> bool {
    os.high_contrast && chosen != UiTheme::Auto
}

#[cfg(test)]
mod tests {
    use super::*;

    /// 조합 표 전부: 설정 3 × 고대비 2 × 앱 모드 2 = 12 칸.
    #[test]
    fn every_combination_resolves_by_the_three_rules() {
        let table = [
            // (설정, 고대비, 앱 밝게) → 테마, 안내
            (UiTheme::Auto, false, false, Theme::Dark, false),
            (UiTheme::Auto, false, true, Theme::Light, false),
            (UiTheme::Auto, true, false, Theme::HighContrast, false),
            (UiTheme::Auto, true, true, Theme::HighContrast, false),
            (UiTheme::Dark, false, false, Theme::Dark, false),
            (UiTheme::Dark, false, true, Theme::Dark, false),
            (UiTheme::Dark, true, false, Theme::HighContrast, true),
            (UiTheme::Dark, true, true, Theme::HighContrast, true),
            (UiTheme::Light, false, false, Theme::Light, false),
            (UiTheme::Light, false, true, Theme::Light, false),
            (UiTheme::Light, true, false, Theme::HighContrast, true),
            (UiTheme::Light, true, true, Theme::HighContrast, true),
        ];
        assert_eq!(table.len(), UiTheme::ALL.len() * 2 * 2);
        for (chosen, hc, light, want, notice) in table {
            let os = OsTheme { high_contrast: hc, apps_light: light };
            assert_eq!(resolve(chosen, os), want, "{chosen:?} hc={hc} light={light}");
            assert_eq!(high_contrast_overrides(chosen, os), notice, "{chosen:?} hc={hc} light={light} 안내");
        }
    }

    /// 불변식 5(SPEC-R13 §3): 고대비가 켜져 있으면 설정 값과 상관없이 고대비.
    #[test]
    fn high_contrast_always_wins() {
        for chosen in UiTheme::ALL {
            for light in [false, true] {
                assert_eq!(resolve(chosen, OsTheme { high_contrast: true, apps_light: light }), Theme::HighContrast);
            }
        }
    }

    #[test]
    fn names_round_trip_and_high_contrast_is_not_a_choice() {
        for t in UiTheme::ALL {
            assert_eq!(UiTheme::parse(t.as_str()), Some(t));
        }
        for t in Theme::ALL {
            assert_eq!(Theme::parse(t.as_str()), Some(t));
        }
        assert_eq!(UiTheme::parse("high_contrast"), None, "고대비는 고르는 값이 아니다(D-8)");
        for bad in ["", "Auto", "DARK", " light", "system"] {
            assert_eq!(UiTheme::parse(bad), None, "{bad:?}");
        }
        assert_eq!(OsTheme::default(), OsTheme { high_contrast: false, apps_light: false }, "읽지 못하면 어두운 쪽");
    }
}
