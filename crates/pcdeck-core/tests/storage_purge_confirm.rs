//! R13 T-B4a — 영구 비우기 확인 문구(F-03.10)의 두 언어 판정. 위험 동작이라 정확히 같아야 하고 공백만 정규화한다.
//! 받는 글자 = **응답을 낸 언어(지금 언어)의 문구** 또는 **한국어 원문**. 증서는 언제나 한국어 원문으로 만든다(`PURGE_CONFIRM_TEXT`).
//! 프로세스 전역 언어는 건드리지 않는다(언어를 인자로 받는 판정 함수를 직접 부른다).

use pcdeck_core::i18n::{self, Lang};
use pcdeck_core::storage::fsops::remove::PURGE_CONFIRM_TEXT;
use pcdeck_core::storage::quarantine::purge::accept_confirm_text;

/// 03 F-10.3 원문 — 시험의 기준값.
const KO: &str = "영구 삭제";
const EN: &str = "Permanent deletion";

#[test]
fn korean_screen_accepts_only_the_korean_phrase() {
    assert_eq!(PURGE_CONFIRM_TEXT, KO, "증서가 쓰는 한국어 원문");
    assert_eq!(accept_confirm_text(KO, Lang::Ko), Some(KO));
    assert_eq!(accept_confirm_text(EN, Lang::Ko), None, "한국어 화면에 영어 문구는 받지 않는다(낸 적 없는 문구)");
}

#[test]
fn english_screen_accepts_the_english_phrase_or_the_korean_original() {
    assert_eq!(accept_confirm_text(EN, Lang::En), Some(KO), "영어 문구 → 증서는 한국어 원문");
    assert_eq!(accept_confirm_text(KO, Lang::En), Some(KO), "한국어 원문도 받는다");
}

#[test]
fn wrong_text_and_case_differences_are_refused() {
    for lang in [Lang::Ko, Lang::En] {
        for bad in ["", " ", "영구", "영구삭제", "삭제", "permanent deletion", "PERMANENT DELETION", "Permanent Deletion", "Permanent deletion.", "Permanent"] {
            assert_eq!(accept_confirm_text(bad, lang), None, "{lang:?} {bad:?}");
        }
    }
}

#[test]
fn only_whitespace_is_normalized() {
    assert_eq!(accept_confirm_text("  영구   삭제 ", Lang::Ko), Some(KO));
    assert_eq!(accept_confirm_text("Permanent\tdeletion\n", Lang::En), Some(KO));
    assert_eq!(accept_confirm_text("Permanent  deletion", Lang::En), Some(KO));
}

#[test]
fn core_phrase_equals_the_dashboard_phrase_in_both_languages() {
    for lang in [Lang::Ko, Lang::En] {
        assert_eq!(i18n::text("quarantine.purge_confirm", lang), i18n::text("dash.quarantine.purge_phrase", lang), "{lang:?}");
    }
    assert_eq!(i18n::text("quarantine.purge_confirm", Lang::En), Some(EN));
}
