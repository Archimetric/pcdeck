//! 카탈로그 등록부 (SPEC-R9 §1 `winset/items/`) — 전체 항목 목록과 카탈로그 버전.
//!
//! 범주별 파일(`perf.rs`·`ux.rs`·`privacy.rs`·`custom_desktop.rs`·`custom_shell.rs`)의 항목을 여기에 이어 붙인다. R9-T5 = SPEC-R9 §5
//! "R9 에 넣는 항목" 13개(P-05 는 숫자가 둘이라 두 항목). 시험의 가짜 항목은 시험 쪽(`tests/winset_support`)에 있다. 항목을 바꾸면
//! `CATALOG_VERSION` 을 올린다(`setting_changes.catalog_version` 과 도우미 일치 검사 F-25.12 의 기준).
//!
//! 실제 Windows 에서의 왕복(적용 → 다시 읽기 → 되돌리기)은 원격 시험 PC 시험 계정의 실측 실행 파일(`examples/winset_roundtrip.rs`)로 확인한
//! 뒤에만 "확인됨" 이다(SPEC-R9 §5 — 그 전에는 카탈로그에 넣되 게이트를 닫지 않는다).

mod common;
pub mod custom_desktop;
pub mod custom_shell;
pub mod perf;
pub mod privacy;
pub mod ux;

use super::catalog::Item;

/// 카탈로그 버전(정수, 올리기만 한다). 1 = R9-T1 빈 목록, 2 = R9-T5 실제 항목 13개.
pub const CATALOG_VERSION: i64 = 2;

/// 전체 항목(카탈로그 순서 = 화면 기본 순서).
pub static ITEMS: &[Item] = &[
    perf::KEYBOARD_REPEAT_DELAY,
    perf::KEYBOARD_REPEAT_SPEED,
    perf::ACCESSIBILITY_HOTKEYS,
    ux::MENU_SHOW_DELAY,
    ux::START_RECENT_FILES,
    ux::UI_EFFECTS,
    privacy::INKING_TYPING_PERSONALIZATION,
    privacy::FEEDBACK_FREQUENCY,
    custom_desktop::COLOR_MODE,
    custom_desktop::TRANSPARENCY,
    custom_shell::WINDOW_ARRANGING,
    custom_shell::FILE_EXTENSIONS,
    custom_shell::HIDDEN_FILES,
];
