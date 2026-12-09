//! 문구 표 (IF-13, F-36 · R-035 구조) — 문구 키 → `{ko, en}` 코드 상수, 언어 결정, 자리 표시자.
//!
//! | 파일 | 내용 |
//! |---|---|
//! | [`lang`] | `ui_language`(`auto`/`ko`/`en`) → 실제 언어, 프로세스의 지금 언어. `auto` 판정은 언어 번호를 입력으로 받는 순수 함수 |
//! | [`os`] | Windows 표시 언어를 읽는 자리(`GetUserDefaultUILanguage`) 하나 |
//! | [`text`] | 표의 한 줄(`t(키, 한국어, English)`)·키 형식·자리 표시자 `{name}` 검사와 채우기 |
//! | [`table`] | 문구 묶음(공통·`dash_*`·`native_*`·`notify`·`resp_*` — 이름 규칙은 그 머리말)과 찾기 |
//! | [`message`] | 응답 `message` 틀(SPEC-R13 D-2) — 키 + 인자를 들고 다니다가 직렬화 때 지금 언어로 푼다 |
//! | [`setting`] | 설정 `ui_language` 의 소비 모듈 쪽 — 지금 언어 갱신 + ack, 바뀔 때 `ui_language_changed` 기록 |
//!
//! 기존 화면 문구 이전은 R13(T-A1a 가 대시보드 보충 표 114키를 옮겼고, 나머지는 T-B*), 항목별 문구는 R9-T5. 검사: `tools/check_text_keys.py`
//! (키 집합·빈 문자열·자리 표시자·키 형식, AC-79 의 정적 절반)·`tools/check_hardcoded_text.py`(표 밖 한글 문자열, AC-103)와
//! `tests/i18n_table.rs`·`tests/i18n_groups.rs`.

pub mod catalog_keys;
pub mod lang;
pub mod message;
pub mod os;
pub mod setting;
pub mod table;
pub mod text;

pub use lang::{Lang, UiLanguage, current, lang_from_langid, resolve, set_current};
pub use message::Msg;
pub use os::os_ui_language_id;
pub use table::{TABLE_VERSION, entries, format, lookup, text, text_or_key};
pub use text::{Text, is_key, placeholders, render};

use crate::error::ErrorCode;

/// 오류 코드의 문구 키(`error.<코드를 소문자로>`).
pub fn error_key(code: ErrorCode) -> String {
    format!("error.{}", code.as_str().to_ascii_lowercase())
}

/// IF-09 오류 응답의 `message` — 그 언어의 코드 기본 문구. 표에 없으면(새 코드를 표에 더하기 전) 한국어 기본 문구.
pub fn error_message(code: ErrorCode, lang: Lang) -> &'static str {
    table::text(&error_key(code), lang).unwrap_or_else(|| code.message_ko())
}

/// 지금 언어로 푼 문구(표에 없으면 키 그대로 — 누락이 보이게). 응답의 언어 중립 칸(`message`·`reason` …, SPEC-R13 D-2)에 쓴다.
pub fn tr(key: &str) -> String {
    text_or_key(key, current())
}

/// 지금 언어의 문구(표의 상수 글자 — `&'static str` 이 필요한 곳). 표에 없으면 키 그대로.
pub fn tr_static(key: &'static str) -> &'static str {
    text(key, current()).unwrap_or(key)
}

/// 지금 언어로 푼 문구 + 자리 표시자.
pub fn tr_with(key: &str, params: &[(&str, &str)]) -> String {
    format(key, current(), params)
}

/// 한국어 문구(표에 없으면 키 그대로). 한 판 동안 함께 싣는 `*_ko` 호환 칸과, 한국어로 저장하는 곳(알림·기록 — D-3 전까지)에 쓴다.
pub fn ko(key: &'static str) -> &'static str {
    text(key, Lang::Ko).unwrap_or(key)
}

/// 한국어 문구 + 자리 표시자.
pub fn ko_with(key: &str, params: &[(&str, &str)]) -> String {
    format(key, Lang::Ko, params)
}
