//! 테마 표 하나 (SPEC-R13 D-6 · 03 F-39.3) — 색 이름 → (어두운, 밝은) 값 + 고대비 칸(어느 Windows 시스템 색인가, D-7).
//!
//! **이 파일은 다른 모듈에 기대지 않는다**(`use`·`crate::`·`super::` 없음) — 설치기가 `#[path]` 로 같은 파일을 읽는다(T-B5, 크레이트
//! 의존 없이 원본 하나). 지금 테마의 값을 고르는 일·시스템 색 읽기는 `theme/mod.rs` 가 한다.
//!
//! 규칙
//! - 어두운 값 = R7 C안 팔레트(`docs/r7/design/Deck.dc.html`) 그대로 — R13 이전의 `theme.rs` 상수 27개와 theme 밖 직접 색 3곳(작업 중
//!   파랑·링 바탕 흰색)을 옮겼다. 시안의 반투명 색은 GDI 에 알파가 없어 미리 섞은 값이다(옛 `blend` 결과와 같은지 `theme/mod.rs` 시험).
//! - 밝은 값 = 같은 이름의 대시보드 CSS 변수 밝은 값(`ui/dashboard/style.css` `:root`)을 먼저 쓰고, 없는 이름은 새로 정했다.
//! - 고대비 칸 = `GetSysColor` 번호(winuser.h `COLOR_*`). learn.microsoft.com GetSysColor 표에서 "Windows 10 or greater: This value is not
//!   supported" 가 붙지 않은 것만 쓴다 — 창·글자·강조·강조 글자·흐린 글자·하이퍼링크. `COLOR_BTNFACE`(단추)는 같은 표에서 지원 안 됨으로
//!   적혀 있어 쓰지 않는다(단추 바탕 = 창 바탕). 고대비 사용자의 색을 덮어쓰지 않는다(D-7).
//! - 이름(두 번째 칸)은 대시보드 CSS 변수와 같은 글자로 짓는다(`--` 없이). `tools/check_theme.py` 가 이 파일을 글자로 읽는다 —
//!   한 항목 = 한 줄 `e(Color::…, "이름", 0xRRGGBB, 0xRRGGBB, Sys::…),`, 한 짝 = 한 줄 `p(Color::…, Color::…, Grade::…),` 모양을 지킨다.
//! - 명암비 짝([`PAIRS`]) = 실제로 겹쳐 그리는 (글자·도형, 바탕). D-9: 본문 4.5:1, 큰 글자·화면 요소 3:1 — 어두운·밝은 둘 다.
//!   누를 수 없는 버튼 글자(`dim`)는 WCAG 1.4.3 예외(비활성 요소)라 짝에 넣지 않는다. 타일 테두리(`hair`)·입력 칸 테두리(`field-line`)·
//!   링·진행 막대 바탕은 꾸밈(글자가 그 자리를 알려 준다)이라 넣지 않는다 — 어두운 값이 3:1 미만이다(R13-T-A2a 보고).

// 두 크레이트(앱·설치기)가 이 파일을 읽고 각자 일부만 쓴다 — 명암비 짝은 시험·검사 도구만 읽는다. 쓰지 않는 항목 경고를 끈다.
#![allow(dead_code)]

/// (빨강, 초록, 파랑).
pub type Rgb = (u8, u8, u8);

/// 고대비 칸 — `GetSysColor` 의 색 번호(winuser.h). 머리말 "고대비 칸".
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Sys {
    /// `COLOR_WINDOW`(5) — 창 바탕. 짝 글자 = `COLOR_WINDOWTEXT`·`COLOR_HOTLIGHT`
    Window = 5,
    /// `COLOR_WINDOWTEXT`(8) — 창 글자
    WindowText = 8,
    /// `COLOR_HIGHLIGHT`(13) — 고른 항목 바탕. 짝 글자 = `COLOR_HIGHLIGHTTEXT`
    Highlight = 13,
    /// `COLOR_HIGHLIGHTTEXT`(14) — 고른 항목 글자
    HighlightText = 14,
    /// `COLOR_GRAYTEXT`(17) — 흐린(누를 수 없는) 글자
    GrayText = 17,
    /// `COLOR_HOTLIGHT`(26) — 하이퍼링크·강조 항목. 짝 바탕 = `COLOR_WINDOW`
    HotLight = 26,
}

impl Sys {
    /// `GetSysColor(nIndex)` 에 넘길 번호.
    pub const fn index(self) -> i32 {
        self as i32
    }
}

/// 색 이름 — [`TABLE`] 의 줄 순서와 같다(`TABLE[c as usize].color == c`, 시험).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Color {
    Bg,
    Card,
    Hair,
    Text,
    Muted,
    Dim,
    Soft,
    Accent,
    OnAccent,
    AccentFill,
    OnAccentFill,
    ChipFill,
    ArtFill,
    Btn,
    Normal,
    Caution,
    CautionStrong,
    Danger,
    Unknown,
    NextRow,
    Field,
    FieldLine,
    Track,
    RingTrack,
    Flash,
    CardBtn,
    CardAccent,
    OnCardAccent,
    Working,
}

/// 표 한 줄.
#[derive(Clone, Copy, Debug)]
pub struct Entry {
    pub color: Color,
    /// 대시보드 CSS 변수와 같은 이름(`--` 없이)
    pub name: &'static str,
    pub dark: Rgb,
    pub light: Rgb,
    pub hc: Sys,
}

/// `0xRRGGBB` → (빨강, 초록, 파랑).
const fn hex(v: u32) -> Rgb {
    (((v >> 16) & 0xff) as u8, ((v >> 8) & 0xff) as u8, (v & 0xff) as u8)
}

const fn e(color: Color, name: &'static str, dark: u32, light: u32, hc: Sys) -> Entry {
    Entry { color, name, dark: hex(dark), light: hex(light), hc }
}

/// 테마 표. 한 줄 = (이름, 어두운, 밝은, 고대비 시스템 색). 괄호 안은 쓰는 곳.
pub const TABLE: [Entry; 29] = [
    // 바탕 — 막대·덱·말풍선·카드 바탕(시안 rgba(12,14,22,.82) 의 불투명 값)
    e(Color::Bg, "bg", 0x0c0e16, 0xf3f5f8, Sys::Window),
    // 덱 타일 채움
    e(Color::Card, "card", 0x161922, 0xffffff, Sys::Window),
    // 타일 테두리 선(꾸밈)
    e(Color::Hair, "hair", 0x1e212b, 0xe8ecf1, Sys::WindowText),
    // 본문 글자
    e(Color::Text, "text", 0xedf1f8, 0x151a20, Sys::WindowText),
    // 보조 글자(머리글·설명)
    e(Color::Muted, "muted", 0x8f9bb3, 0x4f5a67, Sys::WindowText),
    // 누를 수 없는 버튼 글자(상태는 접근성 이름 "(누를 수 없음)" 이 전한다)
    e(Color::Dim, "dim", 0x555e72, 0x9aa3b0, Sys::GrayText),
    // 다음 일정이 아닌 시각 글자(시안 #CFD7E6)
    e(Color::Soft, "soft", 0xcfd7e6, 0x2e3744, Sys::WindowText),
    // 강조(재생 중 글자·진행 막대·CPU 링·주 버튼 채움)
    e(Color::Accent, "accent", 0xa9d6ff, 0x1b6fb8, Sys::HotLight),
    // 강조 채움 위 글자·그림(재생/일시정지 버튼)
    e(Color::OnAccent, "on-accent", 0x0b1624, 0xffffff, Sys::Window),
    // 고른 버튼 바탕(작업 모드 적용 중·고정됨·기본 타이머) = 타일 위 강조색 18%
    e(Color::AccentFill, "accent-fill", 0x313b4a, 0xe3eef9, Sys::Highlight),
    // 고른 버튼·막대 모드 자리 위 글자(어두운 = 강조색)
    e(Color::OnAccentFill, "on-accent-fill", 0xa9d6ff, 0x165a96, Sys::HighlightText),
    // 막대 ② 모드 자리 바탕 = 막대 바탕 위 강조색 16%
    e(Color::ChipFill, "chip-fill", 0x252e3b, 0xdde9f6, Sys::Highlight),
    // 음악 앨범 자리(이퀄라이저 막대 바탕 — 어두운 = 강조 채움과 같은 값)
    e(Color::ArtFill, "art-fill", 0x313b4a, 0xdce9f5, Sys::Window),
    // 덱 버튼 채움 = 타일 위 흰색 7%
    e(Color::Btn, "btn", 0x262932, 0xd3dae4, Sys::Window),
    // 상태 정상(점·링·글자 — 언제나 "● 정상" 글자와 함께)
    e(Color::Normal, "normal", 0x7ee0b5, 0x0b7a5e, Sys::WindowText),
    // 상태 주의
    e(Color::Caution, "caution", 0xffcf8f, 0x8a5a00, Sys::WindowText),
    // 강한 주의(다음 일정 줄 표시선·타이머 링)
    e(Color::CautionStrong, "caution-strong", 0xffb86b, 0xb35a00, Sys::HotLight),
    // 상태 위험
    e(Color::Danger, "danger", 0xff9b8f, 0xb3261e, Sys::WindowText),
    // 상태 알 수 없음(= 보조 글자 색)
    e(Color::Unknown, "unknown", 0x8f9bb3, 0x4f5a67, Sys::WindowText),
    // 다음 일정 줄 바탕 = 타일 위 강한 주의 12%
    e(Color::NextRow, "next-row", 0x322c2b, 0xfbeee1, Sys::Window),
    // 메모 입력 칸 바탕 = 타일 위 검정 30%
    e(Color::Field, "field", 0x0f1118, 0xffffff, Sys::Window),
    // 메모 입력 칸 테두리 = 타일 위 흰색 10%(꾸밈)
    e(Color::FieldLine, "field-line", 0x2e3039, 0x7c8696, Sys::WindowText),
    // 진행 막대 바탕 = 타일 위 흰색 10%(꾸밈)
    e(Color::Track, "track", 0x2e3039, 0xdde2ea, Sys::GrayText),
    // 링 바탕 원 — 어두운·밝은은 이 색을 [`RING_TRACK_ALPHA`] 로 겹친다(고대비는 불투명)
    e(Color::RingTrack, "ring-track", 0xffffff, 0x000000, Sys::GrayText),
    // 막대 깜빡임 글자
    e(Color::Flash, "flash", 0xffffff, 0x000000, Sys::HotLight),
    // 카드·말풍선 버튼 채움
    e(Color::CardBtn, "card-btn", 0x2d3445, 0xd3dae4, Sys::Window),
    // 카드·말풍선 주 버튼 채움
    e(Color::CardAccent, "card-accent", 0x6b4bd6, 0xd6cdf7, Sys::Highlight),
    // 카드·말풍선 주 버튼 글자(어두운 = 본문 글자)
    e(Color::OnCardAccent, "on-card-accent", 0xedf1f8, 0x151a20, Sys::HighlightText),
    // Claude 칩 "작업 중" 점(바탕 위 점으로만 — 글자색 아님)
    e(Color::Working, "working", 0x4da3ff, 0x1765c6, Sys::HotLight),
];

/// 링 바탕 원의 알파(타일 위 8% — 0x14 = 20/255). 어두운·밝은 테마에서만.
pub const RING_TRACK_ALPHA: u8 = 0x14;

/// 명암비 등급(D-9).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Grade {
    /// 본문 글자 4.5:1
    Body,
    /// 큰 글자(18pt 또는 굵은 14pt 이상) 3:1
    Large,
    /// 화면 요소(점·링·막대·아이콘) 3:1
    Ui,
}

impl Grade {
    /// 최소 명암비 × 10(정수 — 이 파일은 실수 상수를 두지 않는다).
    pub const fn min_x10(self) -> u32 {
        match self {
            Grade::Body => 45,
            Grade::Large | Grade::Ui => 30,
        }
    }
}

/// 명암비 짝 한 줄 = (앞 색, 바탕 색, 등급).
#[derive(Clone, Copy, Debug)]
pub struct Pair {
    pub fore: Color,
    pub back: Color,
    pub grade: Grade,
}

const fn p(fore: Color, back: Color, grade: Grade) -> Pair {
    Pair { fore, back, grade }
}

/// 실제로 겹쳐 그리는 짝(쓰는 곳 = 괄호). `tools/check_theme.py` 와 `theme` 시험이 어두운·밝은 둘 다 계산한다.
pub const PAIRS: &[Pair] = &[
    // 막대 (bar/paint.rs)
    p(Color::Text, Color::Bg, Grade::Body),
    p(Color::Muted, Color::Bg, Grade::Body),
    p(Color::Flash, Color::Bg, Grade::Body),
    p(Color::Normal, Color::Bg, Grade::Body),
    p(Color::Caution, Color::Bg, Grade::Body),
    p(Color::Danger, Color::Bg, Grade::Body),
    p(Color::Unknown, Color::Bg, Grade::Body),
    p(Color::OnAccentFill, Color::ChipFill, Grade::Body),
    p(Color::Working, Color::Bg, Grade::Ui),
    // 덱 타일 (panel/tiles.rs · systile.rs)
    p(Color::Text, Color::Card, Grade::Body),
    p(Color::Muted, Color::Card, Grade::Body),
    p(Color::Soft, Color::Card, Grade::Body),
    p(Color::Accent, Color::Card, Grade::Body),
    p(Color::Caution, Color::Card, Grade::Body),
    p(Color::Normal, Color::Card, Grade::Body),
    p(Color::Danger, Color::Card, Grade::Body),
    p(Color::Unknown, Color::Card, Grade::Body),
    p(Color::Working, Color::Card, Grade::Ui),
    p(Color::CautionStrong, Color::Card, Grade::Ui),
    p(Color::Text, Color::Btn, Grade::Body),
    p(Color::OnAccent, Color::Accent, Grade::Ui),
    p(Color::OnAccentFill, Color::AccentFill, Grade::Body),
    p(Color::Accent, Color::ArtFill, Grade::Ui),
    p(Color::Muted, Color::ArtFill, Grade::Ui),
    p(Color::Accent, Color::Track, Grade::Ui),
    p(Color::Caution, Color::NextRow, Grade::Body),
    p(Color::Text, Color::NextRow, Grade::Body),
    p(Color::Muted, Color::NextRow, Grade::Body),
    p(Color::CautionStrong, Color::NextRow, Grade::Ui),
    p(Color::Text, Color::Field, Grade::Body),
    // 카드·알림 말풍선 (modes_ui/card.rs · claude_ui/card.rs · notify/mod.rs)
    p(Color::Text, Color::CardBtn, Grade::Body),
    p(Color::OnCardAccent, Color::CardAccent, Grade::Body),
];
