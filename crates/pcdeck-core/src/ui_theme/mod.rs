//! 화면 테마 (F-39.2, SPEC-R13 D-8) — 설정 `ui_theme`(`auto`/`dark`/`light`)와 Windows 상태(고대비·앱 모드)로 **지금 테마**
//! (`dark`/`light`/`high_contrast`)를 정한다.
//!
//! | 파일 | 역할 |
//! |---|---|
//! | [`choice`] | 값 이름과 판정(순수) — 고대비가 켜져 있으면 무엇을 골랐든 고대비(CQ-12), 아니면 고른 값, `auto` 면 앱 모드 |
//! | [`os`] | Windows 에서 읽는 자리 하나(`SPI_GETHIGHCONTRAST` + `AppsUseLightTheme`) — 읽기만, OS 설정을 바꾸지 않는다 |
//! | [`setting`] | 설정 `ui_theme` 의 소비 모듈 쪽 — 저장 값 읽기·지금 테마로 ack·바뀔 때 `ui_theme_changed` 기록 |
//!
//! 고대비는 고르는 값이 아니다(D-8 — 03 §4.6 `ui_theme` 행의 `high_contrast` 는 SPEC-R13 §9 개정 제안 3 대상). 색 표는 앱 크레이트
//! `theme/table.rs`(D-6)이고, 지금 테마를 붙잡아 두는 자리도 앱이다 — 코어는 판정과 기록만 한다.

pub mod choice;
pub mod os;
pub mod setting;

pub use choice::{OsTheme, Theme, UiTheme, high_contrast_overrides, resolve};
pub use os::read_os_theme;
