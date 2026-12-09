//! 언어 선택 표시 문구 (F-36.1 — 설정의 "자동(한국어)" 표시와 선택지 이름).

use crate::i18n::text::{Text, t};

pub const ENTRIES: &[Text] = &[
    t("i18n.language.auto", "자동({language})", "Auto ({language})"),
    t("i18n.language.ko", "한국어", "한국어"),
    t("i18n.language.en", "English", "English"),
];
