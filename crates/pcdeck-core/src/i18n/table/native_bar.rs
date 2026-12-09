//! 막대(상단 알약·띠)의 문구 (R13 T-B1 — `crates/pcdeck/src/bar/`). 칩 글자는 다른 묶음(`native_common`·`native_modes`)이 만든다.

use crate::i18n::text::{Text, t};

pub const ENTRIES: &[Text] = &[
    t("native.bar.title", "pcdeck 막대", "pcdeck bar"),
    t("native.bar.accessible", "pcdeck 막대 — {mem} {level}", "pcdeck bar — {mem} {level}"),
    t("native.bar.accessible_check", "직접 확인: {a}", "Needs your check: {a}"),
    t("native.bar.presentation", "발표 모드", "Presentation mode"),
    t("native.bar.hidden_title", "pcdeck 막대를 숨겼습니다", "pcdeck bar hidden"),
    t(
        "native.bar.hidden_body",
        "막대가 주변 클릭을 가로챌 수 있어 숨겼습니다. 트레이 메뉴 '{retry}'로 다시 켤 수 있습니다.",
        "The bar could block clicks around it, so it was hidden. Turn it back on with '{retry}' in the tray menu.",
    ),
];
