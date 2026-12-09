//! 색 (막대·덱·말풍선·카드·트레이 공용) — **지금 테마의 색**을 돌려준다. 색만으로 상태를 전하지 않는다 — 언제나 "정상/주의/위험"
//! 글자와 함께 쓴다(03 §2.1·F-39.4).
//!
//! | 파일 | 역할 |
//! |---|---|
//! | `table.rs` | 테마 표 하나(SPEC-R13 D-6) — 색 이름 → 어두운·밝은 값 + 고대비 시스템 색. 다른 모듈에 기대지 않는다(설치기가 `#[path]` 로 읽음) |
//! | `contrast.rs` | WCAG 상대 휘도·명암비(시험 전용 — 표의 짝이 D-9 수치를 넘는지) |
//! | 이 파일 | 지금 테마 자리(프로세스에 하나) · 색 찾기 · 고대비 시스템 색 읽기(`GetSysColor`) |
//!
//! 그리는 쪽은 그릴 때마다 [`get`] 을 부른다(값을 붙잡아 두지 않는다 — SPEC-R13 D-4 와 같은 방식). 테마가 바뀌면 주 창이 모든 자기 창에
//! 다시 그리기를 보낸다(`app/theme_switch.rs`). 지금 테마를 바꾸는 쪽은 그 파일 하나다.
//!
//! `[문서 대조]` `GetSysColor`(learn.microsoft.com nf-winuser-getsyscolor): 돌려주는 값은 RGB 색 값(COLORREF — 0x00BBGGRR). 번호가
//! 범위 밖이면 0. 표의 고대비 칸은 Windows 10 이상에서 지원되는 번호만 쓴다(`table.rs` 머리말).

mod table;

#[cfg(test)]
mod contrast;

pub use table::Color;
use table::{RING_TRACK_ALPHA, Sys, TABLE};

use crate::win::rgb;
use pcdeck_core::model::GaugeLevel;
use pcdeck_core::ui_theme::Theme;
use std::sync::atomic::{AtomicU8, Ordering};
use windows::Win32::Foundation::COLORREF;
use windows::Win32::Graphics::Gdi::{GetSysColor, SYS_COLOR_INDEX};

/// 지금 테마(0 = 어두운 — 시작 값, F-39.1 기본 / 1 = 밝은 / 2 = 고대비).
static CURRENT: AtomicU8 = AtomicU8::new(0);

const fn code(t: Theme) -> u8 {
    match t {
        Theme::Dark => 0,
        Theme::Light => 1,
        Theme::HighContrast => 2,
    }
}

fn read_slot(slot: &AtomicU8) -> Theme {
    match slot.load(Ordering::Acquire) {
        1 => Theme::Light,
        2 => Theme::HighContrast,
        _ => Theme::Dark,
    }
}

/// 자리에 테마를 넣고 바뀌었는가를 돌려준다(시험은 자기 자리로 — 프로세스 전역 [`CURRENT`] 를 건드리지 않는다).
fn swap_slot(slot: &AtomicU8, t: Theme) -> bool {
    slot.swap(code(t), Ordering::AcqRel) != code(t)
}

/// 지금 테마.
pub fn current() -> Theme {
    read_slot(&CURRENT)
}

/// 지금 테마를 바꾼다. 돌려주는 값 = 바뀌었는가. 부르는 쪽은 `app/theme_switch.rs` 하나(바뀌었으면 다시 그리기를 보낸다).
pub fn set_current(t: Theme) -> bool {
    swap_slot(&CURRENT, t)
}

/// 지금 테마에서 그 이름의 색.
pub fn get(c: Color) -> (u8, u8, u8) {
    value_in(current(), c)
}

/// 주어진 테마에서 그 이름의 색(고대비 = 지금 Windows 시스템 색).
pub fn value_in(theme: Theme, c: Color) -> (u8, u8, u8) {
    let e = &TABLE[c as usize];
    match theme {
        Theme::Dark => e.dark,
        Theme::Light => e.light,
        Theme::HighContrast => system_color(e.hc),
    }
}

/// Windows 시스템 색(`GetSysColor` — COLORREF 0x00BBGGRR 를 풀어 (빨강, 초록, 파랑)).
fn system_color(s: Sys) -> (u8, u8, u8) {
    // SAFETY: 번호 하나를 받아 값만 돌려주는 조회 함수(포인터·핸들 없음). 번호는 표의 지원 목록뿐.
    let v = unsafe { GetSysColor(SYS_COLOR_INDEX(s.index())) };
    ((v & 0xff) as u8, ((v >> 8) & 0xff) as u8, ((v >> 16) & 0xff) as u8)
}

/// 상태 색 (막대 점·트레이 아이콘·Claude 칩 점·덱). 색만으로 상태를 전하지 않는다 — 언제나 "● 정상/주의/위험" 글자와 함께.
pub fn level_rgb(level: GaugeLevel) -> (u8, u8, u8) {
    level_rgb_in(current(), level)
}

/// 주어진 테마에서의 상태 색 — 트레이 아이콘은 앱 테마가 아니라 작업 표시줄 모드의 테마를 따른다(`tray/taskbar.rs`, SPEC-R13 D-19).
pub fn level_rgb_in(theme: Theme, level: GaugeLevel) -> (u8, u8, u8) {
    value_in(
        theme,
        match level {
            GaugeLevel::Normal => Color::Normal,
            GaugeLevel::Caution => Color::Caution,
            GaugeLevel::Danger => Color::Danger,
            GaugeLevel::Unknown => Color::Unknown,
        },
    )
}

/// 버튼·막대·카드 가장자리 1px 선 색(SPEC-R13 D-18). 어두운 테마는 선이 없다(`None` — 모습을 바꾸지 않는다). 밝은 테마는 `field-line`
/// (`hair` 는 밝은 값이 바탕과 1.1:1 이라 가장자리가 안 보인다), 고대비는 같은 이름의 고대비 칸 = `COLOR_WINDOWTEXT` — 사용자의 글자 색.
pub fn edge() -> Option<(u8, u8, u8)> {
    edge_in(current())
}

pub fn edge_in(theme: Theme) -> Option<(u8, u8, u8)> {
    (theme != Theme::Dark).then(|| value_in(theme, Color::FieldLine))
}

/// 버튼 상태 — 가장자리 모양이 달라진다(SPEC-R13 D-10·D-18, 감사 결함 1).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum BtnState {
    /// 누를 수 있는 보통 버튼
    Normal,
    /// 고른 버튼(타이머 기본 길이·고정됨·적용 중 모드)
    Selected,
    /// 누를 수 없는 버튼
    Disabled,
}

/// 버튼 가장자리 한 줄 — 색과 점선 여부.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct BtnEdge {
    pub color: (u8, u8, u8),
    pub dashed: bool,
}

/// 지금 테마에서 버튼 가장자리(없으면 `None` = 채움만).
///
/// | 테마 | 보통 | 고른 | 누를 수 없음 |
/// |---|---|---|---|
/// | 어두운 | 선 없음 | 선 없음 | 속 빈 + 흐린 글자색 실선(지금 모양 그대로) |
/// | 밝은 | 선 없음(진한 채움 `btn` 만) | `on-accent-fill` 실선 | 속 빈 + `muted` 점선 |
/// | 고대비 | `field-line`(=WINDOWTEXT) 실선 | 같음(채움이 `COLOR_HIGHLIGHT`) | 속 빈 + WINDOWTEXT 점선 + 글자는 `COLOR_GRAYTEXT` |
pub fn button_edge(state: BtnState) -> Option<BtnEdge> {
    button_edge_in(current(), state)
}

pub fn button_edge_in(theme: Theme, state: BtnState) -> Option<BtnEdge> {
    let solid = |c: Color| Some(BtnEdge { color: value_in(theme, c), dashed: false });
    match (theme, state) {
        (Theme::Dark, BtnState::Disabled) => solid(Color::Muted),
        (Theme::Dark, _) | (Theme::Light, BtnState::Normal) => None,
        (Theme::Light, BtnState::Selected) => solid(Color::OnAccentFill),
        (Theme::Light, BtnState::Disabled) | (Theme::HighContrast, BtnState::Disabled) => {
            Some(BtnEdge { color: value_in(theme, Color::Muted), dashed: true })
        }
        (Theme::HighContrast, _) => solid(Color::FieldLine),
    }
}

/// 링 바탕 원의 GDI+ 색(ARGB). 어두운·밝은 = 표의 색을 8% 로 겹침, 고대비 = 흐린 글자 시스템 색 불투명.
pub fn ring_track_argb() -> u32 {
    ring_track_argb_in(current())
}

fn ring_track_argb_in(theme: Theme) -> u32 {
    let alpha = if theme == Theme::HighContrast { 0xff } else { RING_TRACK_ALPHA };
    crate::gfx::argb(value_in(theme, Color::RingTrack), alpha)
}

pub fn c(t: (u8, u8, u8)) -> COLORREF {
    rgb(t.0, t.1, t.2)
}

#[cfg(test)]
mod tests {
    use super::table::{Grade, PAIRS};
    use super::*;

    /// `top` 을 `alpha`(0~255) 만큼 `base` 위에 섞은 불투명 색 — R13 이전 `theme.rs` 의 `blend` 그대로(옛 상수를 다시 계산해 대조).
    fn blend(top: (u8, u8, u8), base: (u8, u8, u8), alpha_255: u16) -> (u8, u8, u8) {
        let a = u32::from(alpha_255);
        let mix = |t: u8, b: u8| ((u32::from(t) * a + u32::from(b) * (255 - a) + 127) / 255) as u8;
        (mix(top.0, base.0), mix(top.1, base.1), mix(top.2, base.2))
    }

    fn dark(c: Color) -> (u8, u8, u8) {
        value_in(Theme::Dark, c)
    }

    /// 버튼 가장자리 표(감사 결함 1·제품 결정 B): 어두운 = 지금 모양(보통·고른 = 선 없음, 누를 수 없음 = 실선), 밝은 = 보통 선 없음·고른 강조색 실선·
    /// 누를 수 없음 점선, 고대비 = 보통·고른 실선(WINDOWTEXT 칸)·누를 수 없음 점선. 누를 수 없는 버튼은 어느 테마에서도 보통 버튼과 모양이 다르다.
    #[test]
    fn button_edge_table() {
        use BtnState::{Disabled, Normal, Selected};
        let e = |t, s| button_edge_in(t, s);
        assert_eq!((e(Theme::Dark, Normal), e(Theme::Dark, Selected)), (None, None));
        assert_eq!(e(Theme::Dark, Disabled), Some(BtnEdge { color: value_in(Theme::Dark, Color::Muted), dashed: false }));
        assert_eq!(e(Theme::Light, Normal), None, "밝은 테마 보통 버튼은 선 없이 진한 채움만");
        assert_eq!(e(Theme::Light, Selected), Some(BtnEdge { color: value_in(Theme::Light, Color::OnAccentFill), dashed: false }));
        assert_eq!(e(Theme::Light, Disabled), Some(BtnEdge { color: value_in(Theme::Light, Color::Muted), dashed: true }));
        assert_eq!(e(Theme::HighContrast, Normal), e(Theme::HighContrast, Selected));
        assert_eq!(e(Theme::HighContrast, Normal).map(|x| x.dashed), Some(false));
        assert_eq!(e(Theme::HighContrast, Disabled).map(|x| x.dashed), Some(true));
        for t in [Theme::Dark, Theme::Light, Theme::HighContrast] {
            assert_ne!(e(t, Disabled), e(t, Normal), "{t:?}: 누를 수 없는 버튼은 보통 버튼과 모양이 다르다");
        }
    }

    /// 밝은 테마 버튼 채움이 바탕보다 눈에 보일 만큼 진하다(선이 없으므로): `btn` 은 타일(`card`) 대비 ≥ 1.35, 막대 바탕(`bg`) 위에서도 ≥ 1.25.
    #[test]
    fn light_button_fill_is_visible_without_a_line() {
        let ratio = |a: (u8, u8, u8), b: (u8, u8, u8)| {
            let (x, y) = (contrast::luminance(a), contrast::luminance(b));
            (x.max(y) + 0.05) / (x.min(y) + 0.05)
        };
        let l = |c| value_in(Theme::Light, c);
        assert!(ratio(l(Color::Btn), l(Color::Card)) >= 1.35, "btn/card {}", ratio(l(Color::Btn), l(Color::Card)));
        assert!(ratio(l(Color::Btn), l(Color::Bg)) >= 1.25);
        assert!(ratio(l(Color::CardBtn), l(Color::Bg)) >= 1.25);
        assert!(ratio(l(Color::OnAccentFill), l(Color::Card)) >= 3.0, "고른 버튼 강조색 선");
    }

    #[test]
    fn rows_are_in_enum_order_and_names_are_unique_css_style() {
        for (i, e) in TABLE.iter().enumerate() {
            assert_eq!(e.color as usize, i, "{:?} 줄 순서", e.color);
            assert!(!e.name.is_empty() && e.name.bytes().all(|b| b.is_ascii_lowercase() || b == b'-'), "{} 이름 모양", e.name);
            assert!(!e.name.contains("claude"), "새 이름에 claude 를 넣지 않는다(R4 F-04.1)");
        }
        let mut names: Vec<&str> = TABLE.iter().map(|e| e.name).collect();
        names.sort_unstable();
        names.dedup();
        assert_eq!(names.len(), TABLE.len(), "이름 중복");
    }

    /// 어두운 값 = R13 이전 화면 그대로(상수 27개 + theme 밖 직접 색 3곳). 바뀌면 화면이 바뀐 것이다.
    #[test]
    fn dark_values_equal_the_pre_r13_constants() {
        let white = (0xff, 0xff, 0xff);
        let tile = (0x16, 0x19, 0x22);
        let ground = (0x0c, 0x0e, 0x16);
        let accent = (0xa9, 0xd6, 0xff);
        let old = [
            (Color::Bg, ground),
            (Color::Card, tile),
            (Color::Hair, (0x1e, 0x21, 0x2b)),
            (Color::Text, (0xed, 0xf1, 0xf8)),
            (Color::Muted, (0x8f, 0x9b, 0xb3)),
            (Color::Dim, (0x55, 0x5e, 0x72)),
            (Color::Soft, (0xcf, 0xd7, 0xe6)),
            (Color::Accent, accent),
            (Color::OnAccent, (0x0b, 0x16, 0x24)),
            (Color::Normal, (0x7e, 0xe0, 0xb5)),
            (Color::Caution, (0xff, 0xcf, 0x8f)),
            (Color::CautionStrong, (0xff, 0xb8, 0x6b)),
            (Color::Danger, (0xff, 0x9b, 0x8f)),
            (Color::Unknown, (0x8f, 0x9b, 0xb3)), // 옛 level_rgb(Unknown) = MUTED
            (Color::Btn, blend(white, tile, 18)),
            (Color::AccentFill, blend(accent, tile, 46)),
            (Color::OnAccentFill, accent), // 옛 막대 모드 자리·고른 버튼 글자 = deck::ACCENT
            (Color::ChipFill, blend(accent, ground, 41)),
            (Color::ArtFill, blend(accent, tile, 46)), // 옛 앨범 자리 = deck::ACCENT_FILL
            (Color::NextRow, blend((0xff, 0xb8, 0x6b), tile, 31)),
            (Color::Field, blend((0, 0, 0), tile, 77)),
            (Color::FieldLine, blend(white, tile, 26)),
            (Color::Track, blend(white, tile, 26)),
            (Color::RingTrack, white), // 옛 systile.rs 직접 색(흰색 + RING_TRACK_ALPHA)
            (Color::Flash, white),
            (Color::CardBtn, (0x2d, 0x34, 0x45)), // 옛 theme::BUTTON
            (Color::CardAccent, (0x6b, 0x4b, 0xd6)), // 옛 theme::ACCENT
            (Color::OnCardAccent, (0xed, 0xf1, 0xf8)), // 옛 카드 주 버튼 글자 = theme::TEXT
            (Color::Working, (0x4d, 0xa3, 0xff)), // 옛 claude_ui/model.rs WORKING_BLUE
        ];
        assert_eq!(old.len(), TABLE.len(), "표의 모든 이름을 대조");
        for (c, want) in old {
            assert_eq!(dark(c), want, "{c:?}");
        }
        assert_eq!(RING_TRACK_ALPHA, 0x14);
        assert_eq!(blend((0xff, 0xb8, 0x6b), tile, 31), (0x32, 0x2c, 0x2b), "시안 rgba(255,184,107,.12) 위 #161922");
    }

    /// 불변식 4(SPEC-R13 §3) · D-9: 어두운·밝은 테마의 짝 전부 기준 이상(고대비는 사용자 색이라 계산하지 않는다).
    #[test]
    fn every_pair_meets_d9_in_dark_and_light() {
        assert!(PAIRS.len() >= 20, "짝 목록이 비었거나 줄었다");
        let mut worst = (f64::MAX, String::new());
        for pair in PAIRS {
            for theme in [Theme::Dark, Theme::Light] {
                let r = contrast::ratio(value_in(theme, pair.fore), value_in(theme, pair.back));
                let min = f64::from(pair.grade.min_x10()) / 10.0;
                assert!(r >= min, "{theme:?} {:?} on {:?} = {r:.2} < {min}", pair.fore, pair.back);
                if pair.grade == Grade::Body && r < worst.0 {
                    worst = (r, format!("{theme:?} {:?}/{:?}", pair.fore, pair.back));
                }
            }
        }
        assert!(worst.0 >= 4.5, "본문 최저 {worst:?}");
    }

    /// 음성 대조군: 일부러 낮은 짝은 기준을 넘지 못한다(계산이 늘 통과하는 것이 아님).
    #[test]
    fn a_low_contrast_pair_fails_the_check() {
        assert!(contrast::ratio(value_in(Theme::Dark, Color::Hair), value_in(Theme::Dark, Color::Card)) < 3.0);
        assert!(contrast::ratio(value_in(Theme::Dark, Color::Dim), value_in(Theme::Dark, Color::Btn)) < 4.5);
    }

    /// 테마 자리: 바꾸면 "바뀜", 같은 값으로 다시 바꾸면 "바뀌지 않음". 프로세스 전역 자리는 건드리지 않는다(병렬로 도는 다른 시험이
    /// 색을 읽는다) — 시험 자기 자리로 본다. 시작 값은 어두운 쪽(F-39.1).
    #[test]
    fn theme_slot_switch() {
        let slot = AtomicU8::new(0);
        assert_eq!(read_slot(&slot), Theme::Dark);
        assert!(!swap_slot(&slot, Theme::Dark));
        assert!(swap_slot(&slot, Theme::Light));
        assert!(!swap_slot(&slot, Theme::Light), "같은 값 = 바뀌지 않음");
        assert_eq!(read_slot(&slot), Theme::Light);
        assert!(swap_slot(&slot, Theme::HighContrast));
        assert_eq!(read_slot(&slot), Theme::HighContrast);
        assert_eq!(current(), Theme::Dark, "시험은 전역 자리를 바꾸지 않는다 — 단위 시험 프로세스의 지금 테마는 시작 값");
    }

    /// 테마마다 값: 밝은 = 표의 밝은 칸, 고대비 = 지금 Windows 시스템 색(이 PC 의 값 — 읽기만), 링 바탕 알파.
    #[test]
    fn lookup_per_theme() {
        assert_eq!(value_in(Theme::Light, Color::Bg), (0xf3, 0xf5, 0xf8));
        assert_eq!(value_in(Theme::Light, Color::Danger), (0xb3, 0x26, 0x1e));
        assert_eq!(value_in(Theme::HighContrast, Color::Text), system_color(Sys::WindowText));
        assert_eq!(value_in(Theme::HighContrast, Color::Bg), system_color(Sys::Window));
        assert_eq!(value_in(Theme::HighContrast, Color::OnAccentFill), system_color(Sys::HighlightText));
        assert_eq!(ring_track_argb_in(Theme::Dark), 0x14ff_ffff);
        assert_eq!(ring_track_argb_in(Theme::Light) >> 24, u32::from(RING_TRACK_ALPHA));
        assert_eq!(ring_track_argb_in(Theme::HighContrast) >> 24, 0xff, "고대비는 불투명");
        assert_eq!(level_rgb(GaugeLevel::Normal), (0x7e, 0xe0, 0xb5), "단위 시험 프로세스 = 어두운 테마");
    }
}
