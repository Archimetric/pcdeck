//! 일괄 최적화 카드 문구 — 코어 `modes::optimize::text`(03 원문 한국어 상수)를 지금 언어로 다시 찾는 길 (R13 T-B1).
//!
//! 코어는 한국어 상수만 준다. 카드는 같은 뜻의 문구 표 키(`native.optimize.*`)를 그릴 때마다 지금 언어로 찾는다. 한국어 열이 코어 상수와
//! 글자 단위로 같다는 것은 아래 시험이 지킨다(한쪽만 고치면 실패 — 03 원문과의 대조는 코어 `tests/optimize_text.rs` 가 한다).

use crate::ui_text;
use pcdeck_core::modes::optimize::TrimBlock;

pub fn trim_title() -> &'static str {
    ui_text::text("native.optimize.trim_title")
}

pub fn close_title() -> &'static str {
    ui_text::text("native.optimize.close_title")
}

pub fn trim_notice() -> &'static str {
    ui_text::text("native.optimize.trim_notice")
}

pub fn meeting_warning() -> &'static str {
    ui_text::text("native.optimize.meeting_warning")
}

pub fn row_warning() -> &'static str {
    ui_text::text("native.optimize.row_warning")
}

pub fn empty_list() -> &'static str {
    ui_text::text("native.optimize.empty_list")
}

/// ① 을 쓸 수 없는 이유 한 줄.
pub fn blocked_text(b: &TrimBlock) -> String {
    match b {
        TrimBlock::ModeActive(name) => ui_text::format("native.optimize.blocked_by_mode", &[("name", name)]),
    }
}

/// ② 목록에서 건너뛰는 이유(보호 근거 코드 → 쉬운 말).
pub fn protect_label(label: &str) -> &'static str {
    ui_text::text(match label {
        "protected_camera_in_use" | "protected_audio_capture" => "native.optimize.protect.meeting",
        "protected_audio_playback" => "native.optimize.protect.playback",
        "protected_child" => "native.optimize.protect.child",
        "protected_parent" => "native.optimize.protect.parent",
        "protected_user_name" => "native.optimize.protect.user_name",
        "protected_system" => "native.optimize.protect.system",
        "protected_self" => "native.optimize.protect.self",
        "protected_trigger" => "native.optimize.protect.trigger",
        "protected_builtin_name" => "native.optimize.protect.builtin_name",
        _ => "native.optimize.protect.other",
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ui_text::with_lang;
    use pcdeck_core::i18n::Lang;
    use pcdeck_core::modes::optimize::text as otext;

    /// 한국어 열 = 코어 상수 글자 그대로.
    #[test]
    fn korean_column_equals_core_constants() {
        with_lang(Lang::Ko, || {
            assert_eq!(trim_title(), otext::TRIM_TITLE);
            assert_eq!(close_title(), otext::CLOSE_TITLE);
            assert_eq!(trim_notice(), otext::TRIM_NOTICE);
            assert_eq!(meeting_warning(), otext::MEETING_WARNING);
            assert_eq!(row_warning(), otext::ROW_WARNING);
            assert_eq!(empty_list(), otext::EMPTY_LIST);
            assert_eq!(blocked_text(&TrimBlock::ModeActive("수업".into())), otext::trim_blocked_by_mode("수업"));
            for label in [
                "protected_camera_in_use",
                "protected_audio_capture",
                "protected_audio_playback",
                "protected_child",
                "protected_parent",
                "protected_user_name",
                "protected_system",
                "protected_self",
                "protected_trigger",
                "protected_builtin_name",
                "no_such_label",
            ] {
                assert_eq!(protect_label(label), otext::protect_label_ko(label), "{label}");
            }
        });
    }

    /// 영어 열: 위험·손실 문장이 약해지지 않았는지 눈으로 읽기 쉽게 핵심어를 못 박는다(F-36.5).
    #[test]
    fn english_keeps_loss_and_risk_words() {
        with_lang(Lang::En, || {
            assert!(row_warning().contains("loses its unsaved work"), "{}", row_warning());
            assert!(!row_warning().contains(" may "));
            assert!(trim_notice().contains("barely drops"));
            assert!(meeting_warning().contains("not recommended"));
            assert!(blocked_text(&TrimBlock::ModeActive("Class".into())).contains("[Class]"));
        });
    }
}
