//! 설치기 색 (SPEC-R13 D-6·D-7·D-17 · R-037) — **색 값은 이 크레이트에 하나도 없다.** 앱의 테마 표 `crates/pcdeck/src/theme/table.rs` 를
//! `#[path]` 로 같은 파일 그대로 읽는다(크레이트 의존 없이 원본 하나 — 그 파일은 다른 모듈에 기대지 않게 짜여 있고
//! `tools/check_theme.py` 4번 검사가 지킨다). 설치기는 그 표에서 이름으로 색을 고르고, 가리는 뜻이 같은 변형(눌렀을 때 색 등)은 표의 색을
//! 섞어서 만든다 — 섞는 식은 앱 `theme/mod.rs` 시험의 `blend` 와 같다.
//!
//! **지금 테마 판정** — 설치 시점에는 pcdeck 설정이 없으므로(설치기는 데이터 폴더를 읽지 않는다) 설정값이 아니라 Windows 상태만 본다:
//! 고대비(`SPI_GETHIGHCONTRAST`)가 켜져 있으면 [`Theme::HighContrast`](표의 고대비 칸 = Windows 시스템 색, D-7), 아니면 [`Theme::Dark`]
//! (D-17 기본 — 제품 결정 2026-12-07 "어두운 색 고정"). **밝은 테마는 설치기가 고르지 않는다**(Windows 앱 모드를 따르지 않는다 — 설치 뒤 앱이
//! 설정으로 정한다). 밝은 값의 계산은 시험이 표 전체로 확인한다.
//!
//! `[문서 대조]` `SystemParametersInfoW(SPI_GETHIGHCONTRAST)`: pvParam = HIGHCONTRAST 구조(cbSize·uiParam = 구조 크기), `dwFlags &
//! HCF_HIGHCONTRASTON(0x1)` = 켜짐(앱 `pcdeck-core/src/ui_theme/os.rs` 머리말과 같은 출처). `GetSysColor(번호)` = COLORREF 0x00BBGGRR.
//! 표의 고대비 칸이 쓰는 번호는 `table.rs` 머리말이 정한 Windows 10 지원 목록뿐. 읽기만 하고 OS 설정을 바꾸는 호출은 없다.

#[path = "../../pcdeck/src/theme/table.rs"]
mod table;

use table::{Color, Sys, TABLE};
use windows::Win32::Graphics::Gdi::{GetSysColor, SYS_COLOR_INDEX};
use windows::Win32::UI::WindowsAndMessaging::{SPI_GETHIGHCONTRAST, SYSTEM_PARAMETERS_INFO_UPDATE_FLAGS, SystemParametersInfoW};

pub type Rgb = (u8, u8, u8);

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Theme {
    Dark,
    /// 설치기는 고르지 않는다(머리말) — 시험·`/test-theme` 만 쓴다.
    #[cfg_attr(not(any(test, feature = "test-root")), allow(dead_code))]
    Light,
    HighContrast,
}

impl Theme {
    /// 시험 기능의 `/test-theme` 값(`parse` 의 반대).
    #[cfg(feature = "test-root")]
    pub fn code(self) -> &'static str {
        match self {
            Theme::Dark => "dark",
            Theme::Light => "light",
            Theme::HighContrast => "hc",
        }
    }

    /// 시험 기능의 `/test-theme dark|light|hc` 값.
    #[cfg(feature = "test-root")]
    pub fn parse(s: &str) -> Option<Theme> {
        match s {
            "dark" => Some(Theme::Dark),
            "light" => Some(Theme::Light),
            "hc" => Some(Theme::HighContrast),
            _ => None,
        }
    }
}

/// winuser.h `HIGHCONTRASTW` — 모양은 머리말 `[문서 대조]`(windows 크레이트는 이 구조를 `Win32_UI_Accessibility` 기능에 두는데, UI 자동화
/// 바인딩 전체가 따라오므로 켜지 않고 같은 모양을 적는다).
#[repr(C)]
struct HighContrastW {
    cb_size: u32,
    dw_flags: u32,
    lpsz_default_scheme: *mut u16,
}

/// winuser.h `HCF_HIGHCONTRASTON`.
const HCF_HIGHCONTRASTON: u32 = 0x1;

/// Windows 고대비가 켜져 있는가. 읽지 못하면 false(= 어두운 테마). `lpszDefaultScheme` 칸은 읽지도 해제하지도 않는다 — 문서는 LocalFree 로 풀라고 하지만 실측에서 풀면 프로세스가 죽었다(코어 `ui_theme/os.rs` 주석, SPEC D-20).
pub fn high_contrast_on() -> bool {
    let size = std::mem::size_of::<HighContrastW>() as u32;
    let mut hc = HighContrastW { cb_size: size, dw_flags: 0, lpsz_default_scheme: std::ptr::null_mut() };
    // SAFETY: pvParam 은 이 함수 안의 지역 구조(크기 = cbSize = uiParam), 호출 동안 살아 있다. 읽기 동작(GET)이라 OS 설정을 바꾸지 않는다.
    let ok = unsafe {
        SystemParametersInfoW(SPI_GETHIGHCONTRAST, size, Some((&raw mut hc).cast()), SYSTEM_PARAMETERS_INFO_UPDATE_FLAGS(0))
    };
    ok.is_ok() && hc.dw_flags & HCF_HIGHCONTRASTON != 0
}

/// 지금 설치기 테마 — 고대비면 고대비, 아니면 어두운.
pub fn detect() -> Theme {
    if high_contrast_on() { Theme::HighContrast } else { Theme::Dark }
}

fn system_color(s: Sys) -> Rgb {
    // SAFETY: 번호 하나를 받아 값만 돌려주는 조회 함수(포인터·핸들 없음). 번호는 표의 지원 목록뿐.
    let v = unsafe { GetSysColor(SYS_COLOR_INDEX(s.index())) };
    ((v & 0xff) as u8, ((v >> 8) & 0xff) as u8, ((v >> 16) & 0xff) as u8)
}

/// 표에서 그 이름의 색(고대비 = 지금 Windows 시스템 색).
fn value(theme: Theme, c: Color) -> Rgb {
    let e = &TABLE[c as usize];
    match theme {
        Theme::Dark => e.dark,
        Theme::Light => e.light,
        Theme::HighContrast => system_color(e.hc),
    }
}

/// `top` 을 `alpha`(0~255) 만큼 `base` 위에 섞은 불투명 색 — 앱 `theme/mod.rs` 시험의 `blend`(= R13 이전 `theme.rs` 의 덱 색 만들기)와 같은 식.
fn mix(top: Rgb, base: Rgb, alpha: u16) -> Rgb {
    let a = u32::from(alpha);
    let m = |t: u8, b: u8| ((u32::from(t) * a + u32::from(b) * (255 - a) + 127) / 255) as u8;
    (m(top.0, base.0), m(top.1, base.1), m(top.2, base.2))
}

/// 한 단추의 모양 — 채움·글자·테두리(없으면 `None` = 채움만).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ButtonLook {
    pub fill: Rgb,
    pub fg: Rgb,
    pub edge: Option<Rgb>,
}

/// 설치기가 쓰는 색 전부 — 테마 하나에서 한 번 만든다(`State` 가 들고 있다가 그릴 때 읽는다).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Palette {
    pub theme: Theme,
    /// 창 바탕
    pub ground: Rgb,
    /// 타일(칸) 채움
    pub tile: Rgb,
    /// 타일 테두리 선
    pub hairline: Rgb,
    pub text: Rgb,
    pub muted: Rgb,
    pub normal: Rgb,
    pub caution: Rgb,
    pub danger: Rgb,
    /// 문서 링크 글자(눌러 볼 수 있는 글자) — 평소·포인터 위
    pub link: Rgb,
    pub link_hot: Rgb,
    /// 주 단추(평소·포인터 위)
    pub primary: ButtonLook,
    pub primary_hot: ButtonLook,
    /// 보조 단추(평소·포인터 위)
    pub secondary: ButtonLook,
    pub secondary_hot: ButtonLook,
    /// 체크 상자: 켜짐(평소·포인터 위) — 칸 채움·표시 색, 꺼짐(평소·포인터 위) — 칸 채움·테두리
    pub check_on: ButtonLook,
    pub check_on_hot: ButtonLook,
    pub check_off: ButtonLook,
    pub check_off_hot: ButtonLook,
}

impl Palette {
    pub fn of(theme: Theme) -> Palette {
        let v = |c: Color| value(theme, c);
        let (ground, tile, text) = (v(Color::Bg), v(Color::Card), v(Color::Text));
        let (accent, on_accent) = (v(Color::Accent), v(Color::OnAccent));
        let (btn, field_line) = (v(Color::Btn), v(Color::FieldLine));
        // 포인터를 올렸을 때 색: 표의 `ring-track`(어두운 = 흰색, 밝은 = 검정 — "타일 위에 알파로 겹치는 색")을 얹는다 = 어두운은 밝게, 밝은은
        // 어둡게. 고대비 = 시스템 "고른 항목" 색(바탕·글자 둘 다). 알파는 R6 때 손으로 고른 값(18/255 ≈ 7%, 80/255 ≈ 31%)에 맞췄다.
        let overlay = v(Color::RingTrack);
        let hot = |base: Rgb, dark_alpha: u16, light_alpha: u16| match theme {
            Theme::Dark => mix(overlay, base, dark_alpha),
            Theme::Light => mix(overlay, base, light_alpha),
            Theme::HighContrast => v(Color::AccentFill),
        };
        let hot_fg = |fg: Rgb| if theme == Theme::HighContrast { v(Color::OnAccentFill) } else { fg };
        // 고대비는 모든 단추·칸에 사용자 글자 색 테두리(앱 `theme::button_edge` 와 같은 약속), 어두운·밝은은 채움만
        let edge = (theme == Theme::HighContrast).then_some(field_line);
        let look = |fill: Rgb, fg: Rgb| ButtonLook { fill, fg, edge };
        let accent_hot = hot(accent, 80, 51);
        let btn_hot = hot(btn, 18, 20);
        // 꺼진 체크 상자 테두리: 어두운 = 글자색을 칸 위에 16.5% 얹은 값(R6 때부터 쓴 모습), 그 밖 = 표의 입력 칸 테두리(`field-line`)
        let box_edge = if theme == Theme::Dark { mix(text, tile, 42) } else { field_line };
        Palette {
            theme,
            ground,
            tile,
            hairline: v(Color::Hair),
            text,
            muted: v(Color::Muted),
            normal: v(Color::Normal),
            caution: v(Color::Caution),
            danger: v(Color::Danger),
            link: accent,
            // 고대비는 글자 색을 시스템이 정한 한 가지로 두고(밑줄이 링크임을 알린다) 포인터 위 색 바꿈은 하지 않는다
            link_hot: if theme == Theme::HighContrast { accent } else { accent_hot },
            primary: look(accent, on_accent),
            primary_hot: look(accent_hot, hot_fg(on_accent)),
            secondary: look(btn, text),
            secondary_hot: look(btn_hot, hot_fg(text)),
            check_on: look(accent, on_accent),
            check_on_hot: look(accent_hot, hot_fg(on_accent)),
            check_off: ButtonLook { fill: tile, fg: text, edge: Some(box_edge) },
            check_off_hot: ButtonLook { fill: btn_hot, fg: hot_fg(text), edge: Some(box_edge) },
        }
    }
}

#[cfg(test)]
mod tests {
    use super::table::PAIRS;
    use super::*;

    fn lum(c: Rgb) -> f64 {
        let ch = |v: u8| {
            let x = f64::from(v) / 255.0;
            if x <= 0.04045 { x / 12.92 } else { ((x + 0.055) / 1.055).powf(2.4) }
        };
        0.2126 * ch(c.0) + 0.7152 * ch(c.1) + 0.0722 * ch(c.2)
    }

    fn ratio(a: Rgb, b: Rgb) -> f64 {
        let (la, lb) = (lum(a), lum(b));
        (la.max(lb) + 0.05) / (la.min(lb) + 0.05)
    }

    /// 어두운 팔레트 = 설치기가 R6 때부터 쓰던 색 그대로(`ui.rs` 의 옛 상수 14개 — 같은 값인지 다시 적어 대조한다).
    #[test]
    fn dark_palette_keeps_the_old_look() {
        let p = Palette::of(Theme::Dark);
        assert_eq!(p.ground, (0x0c, 0x0e, 0x16));
        assert_eq!(p.tile, (0x16, 0x19, 0x22));
        assert_eq!(p.hairline, (0x1e, 0x21, 0x2b));
        assert_eq!(p.text, (0xed, 0xf1, 0xf8));
        assert_eq!(p.muted, (0x8f, 0x9b, 0xb3));
        assert_eq!(p.primary.fill, (0xa9, 0xd6, 0xff), "ACCENT");
        assert_eq!(p.primary.fg, (0x0b, 0x16, 0x24), "ON_ACCENT");
        assert_eq!(p.normal, (0x7e, 0xe0, 0xb5));
        assert_eq!(p.caution, (0xff, 0xcf, 0x8f));
        assert_eq!(p.danger, (0xff, 0x9b, 0x8f));
        // 옛 BUTTON 은 (0x26,0x29,0x31) — 표의 `btn` 은 (0x26,0x29,0x32) 로 파랑 1 단계 다르다(표 값을 따른다)
        assert_eq!(p.secondary.fill, (0x26, 0x29, 0x32));
        assert_eq!(p.secondary_hot.fill, (0x35, 0x38, 0x40), "옛 BUTTON_HOT 과 같다(표 `btn` 위에 흰색 18/255)");
        assert_eq!(p.primary_hot.fill, (0xc4, 0xe3, 0xff), "옛 ACCENT_HOT");
        assert_eq!(p.check_off.edge, Some((0x39, 0x3d, 0x45)), "옛 BOX_BORDER (0x3a,0x3d,0x45) 와 빨강 1 단계 차이 — 글자색 42/255 를 칸 위에 얹은 값");
        assert!(p.primary.edge.is_none() && p.secondary.edge.is_none(), "어두운 테마는 단추 테두리 없음(지금 모습)");
    }

    /// 어두운·밝은 팔레트의 글자 짝이 D-9 수치(본문 4.5:1)를 넘는다 — 설치기가 실제로 겹쳐 그리는 짝만.
    #[test]
    fn dark_and_light_text_pairs_meet_d9() {
        for theme in [Theme::Dark, Theme::Light] {
            let p = Palette::of(theme);
            let body = [
                ("text/ground", p.text, p.ground),
                ("muted/ground", p.muted, p.ground),
                ("text/tile", p.text, p.tile),
                ("muted/tile", p.muted, p.tile),
                ("normal/tile", p.normal, p.tile),
                ("caution/tile", p.caution, p.tile),
                ("danger/tile", p.danger, p.tile),
                ("link/ground", p.link, p.ground),
                ("primary", p.primary.fg, p.primary.fill),
                ("primary hot", p.primary_hot.fg, p.primary_hot.fill),
                ("secondary", p.secondary.fg, p.secondary.fill),
                ("secondary hot", p.secondary_hot.fg, p.secondary_hot.fill),
                ("check label", p.text, p.ground),
            ];
            for (name, fg, bg) in body {
                let r = ratio(fg, bg);
                assert!(r >= 4.5, "{theme:?} {name} = {r:.2} < 4.5");
            }
            // 체크 표시(켜짐)와 상자 테두리는 화면 요소 3:1 (D-9). 어두운 테마의 꺼진 상자 테두리는 R6 때부터의 모습(표의 `field-line` 은 꾸밈이라
            // 3:1 미만 — table.rs 머리말)이라 밝은 테마만 단언한다.
            assert!(ratio(p.check_on.fg, p.check_on.fill) >= 3.0, "{theme:?} 체크 표시");
            if theme == Theme::Light {
                assert!(ratio(p.check_off.edge.unwrap(), p.tile) >= 3.0, "밝은 상자 테두리");
            }
        }
    }

    /// 표 전체의 짝(앱이 겹쳐 그리는 것)도 밝은·어두운 모두 기준 이상 — 설치기가 같은 파일을 읽으므로 표가 깨지면 여기서도 잡힌다.
    #[test]
    fn shared_table_pairs_hold() {
        for theme in [Theme::Dark, Theme::Light] {
            for p in PAIRS {
                let fg = value(theme, p.fore);
                let bg = value(theme, p.back);
                let min = f64::from(p.grade.min_x10()) / 10.0;
                assert!(ratio(fg, bg) >= min, "{theme:?} {:?}/{:?} {:?}", p.fore, p.back, p.grade);
            }
        }
    }

    /// 고대비 팔레트의 모든 색은 표의 고대비 칸이 가리키는 Windows 시스템 색 — 값이 그 자리의 `GetSysColor` 와 같다.
    #[test]
    fn high_contrast_uses_system_colors_only() {
        let p = Palette::of(Theme::HighContrast);
        let sys = |s: Sys| system_color(s);
        assert_eq!(p.ground, sys(Sys::Window));
        assert_eq!(p.tile, sys(Sys::Window));
        assert_eq!(p.text, sys(Sys::WindowText));
        assert_eq!(p.muted, sys(Sys::WindowText));
        assert_eq!(p.primary.fill, sys(Sys::HotLight));
        assert_eq!(p.primary.fg, sys(Sys::Window));
        assert_eq!(p.primary_hot.fill, sys(Sys::Highlight));
        assert_eq!(p.primary_hot.fg, sys(Sys::HighlightText));
        assert_eq!(p.secondary_hot.fill, sys(Sys::Highlight));
        // 모든 단추·체크 상자에 사용자 글자 색 테두리
        for l in [p.primary, p.secondary, p.check_on, p.check_off] {
            assert_eq!(l.edge, Some(sys(Sys::WindowText)));
        }
        assert_eq!(p.theme, Theme::HighContrast);
        // 어조 색(정상·주의·위험)이 모두 같은 시스템 글자 색이 된다 — 상태는 문구가 전한다(D-7)
        assert_eq!((p.normal, p.caution, p.danger), (p.text, p.text, p.text));
    }

    /// 눌렀을 때 색 만들기: 어두운 = 밝아짐, 밝은 = 어두워짐(같은 쪽으로 가지 않는다).
    #[test]
    fn hover_moves_in_the_visible_direction() {
        let d = Palette::of(Theme::Dark);
        assert!(lum(d.secondary_hot.fill) > lum(d.secondary.fill));
        assert!(lum(d.primary_hot.fill) > lum(d.primary.fill));
        let l = Palette::of(Theme::Light);
        assert!(lum(l.secondary_hot.fill) < lum(l.secondary.fill));
        assert!(lum(l.primary_hot.fill) < lum(l.primary.fill));
    }

    #[test]
    fn mix_matches_the_apps_blend() {
        assert_eq!(mix((255, 255, 255), (0, 0, 0), 255), (255, 255, 255));
        assert_eq!(mix((255, 255, 255), (0, 0, 0), 0), (0, 0, 0));
        assert_eq!(mix((200, 100, 0), (0, 100, 200), 128), (100, 100, 100));
    }

    /// 지금 테마 판정은 고대비 켜짐 여부뿐 — 밝은 테마는 고르지 않는다. (이 PC 의 상태에 따라 어느 쪽이든, 읽기만 하며 두 번 읽어도 같다.)
    #[test]
    fn detect_is_dark_or_high_contrast_only() {
        let t = detect();
        assert!(matches!(t, Theme::Dark | Theme::HighContrast));
        assert_eq!(t, detect());
        assert_eq!(t == Theme::HighContrast, high_contrast_on());
    }

    #[test]
    fn struct_layout_matches_winuser() {
        assert_eq!(std::mem::size_of::<HighContrastW>(), 8 + std::mem::size_of::<*mut u16>());
        assert_eq!(std::mem::offset_of!(HighContrastW, lpsz_default_scheme), 8);
    }
}
