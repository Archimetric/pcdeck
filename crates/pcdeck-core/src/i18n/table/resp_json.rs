//! JSON 형식 오류의 사람용 문구 (R13 T-B4a, `json::parse` 의 `ParseErrorKind`) — 화면 요청의 형식 오류(INVALID_REQUEST)와,
//! 사용자 설정 파일(Claude Code 설정)의 형식 오류 문장 안 `{why}` 에 쓴다. 한국어는 옮기기 전 코어 글자 그대로다.

use crate::i18n::text::{Text, t};

pub const ENTRIES: &[Text] = &[
    t("json.error.too_large", "입력이 최대 크기를 넘습니다", "The input is larger than the maximum size"),
    t("json.error.invalid_utf8", "UTF-8 이 아닌 바이트가 있습니다", "There are bytes that are not UTF-8"),
    t("json.error.bom", "맨 앞에 BOM 이 있습니다", "There is a BOM at the start"),
    t("json.error.unexpected_end", "입력이 중간에 끝났습니다", "The input ended too early"),
    t("json.error.unexpected_char", "이 자리에 올 수 없는 글자입니다", "A character appears where it is not allowed"),
    t("json.error.trailing_data", "값 뒤에 남는 글자가 있습니다", "There are extra characters after the value"),
    t("json.error.too_deep", "중첩이 너무 깊습니다", "Nested too deeply"),
    t("json.error.invalid_literal", "true/false/null 이 아닌 낱말입니다", "A word that is not true, false or null"),
    t("json.error.invalid_number", "숫자 형식이 틀렸습니다", "Invalid number format"),
    t("json.error.number_out_of_range", "숫자가 받을 수 있는 범위를 넘습니다", "The number is out of range"),
    t("json.error.number_too_long", "숫자가 너무 깁니다", "The number is too long"),
    t("json.error.control_char", "문자열 안에 제어 문자가 그대로 있습니다", "A string contains a raw control character"),
    t("json.error.invalid_escape", "알 수 없는 이스케이프입니다", "Unknown escape sequence"),
    t("json.error.invalid_unicode_escape", "유니코드 이스케이프(u) 뒤에 16진수 4자리가 아닙니다", "A unicode escape (u) is not followed by 4 hex digits"),
    t("json.error.lone_surrogate", "짝이 없는 서로게이트입니다", "Unpaired surrogate"),
    t("json.error.duplicate_key", "같은 키가 두 번 나옵니다", "The same key appears twice"),
    t("json.error.expected_key", "객체 키(문자열)가 와야 합니다", "An object key (string) is expected"),
    t("json.error.expected_colon", "키 뒤에 ':' 가 와야 합니다", "':' is expected after a key"),
    t("json.error.expected_comma_or_end", "',' 또는 닫는 괄호가 와야 합니다", "',' or a closing bracket is expected"),
];
