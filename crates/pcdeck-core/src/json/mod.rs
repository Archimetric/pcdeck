//! 직접 만든 JSON (RFC 8259) — 설정·`event_log.detail_json`·IF-09 메시지 공용.
//!
//! serde 계열을 쓰지 않는다(MASTERPLAN-R1 §0). **보안 경계 코드**이므로 이 모듈 안의 모든
//! 경로는 패닉 없이 `Result` 로 끝난다. 아래 clippy 거부 목록이 그 약속을 코드로 잠근다
//! (clippy 가 설치된 환경에서 검사 — 없으면 시험의 악성 입력 묶음이 대신 지킨다).
//!
//! 정책 요약 (자세한 것은 각 파일 머리말):
//! - 입력 크기 상한 기본 1 MiB, 중첩 깊이 상한 기본 64 (하드 상한 512 — 옵션으로도 못 넘긴다)
//! - 중복 키는 **거부**한다(파서마다 해석이 갈리는 것을 막기 위해 — RFC 8259 §4 의 SHOULD 를 MUST 로)
//! - 정수(소수점·지수 없음)는 i64 범위만, 실수는 유한한 f64 만. 숫자 글자 수 상한 100
//! - BOM(U+FEFF)은 기본 거부, `allow_bom` 옵션일 때만 앞의 하나를 건너뛴다(RFC 8259 §8.1)
//! - 직렬화는 키를 바이트 순으로 정렬(BTreeMap)해 언제나 같은 문자열을 낸다. 한글은 그대로 UTF-8

#![deny(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    clippy::indexing_slicing,
    clippy::unreachable,
    clippy::todo,
    clippy::unimplemented
)]

mod number;
mod parse;
mod value;
mod write;

pub use number::Number;
pub use parse::{
    DEFAULT_MAX_BYTES, DEFAULT_MAX_DEPTH, HARD_MAX_DEPTH, MAX_NUMBER_LEN, ParseError,
    ParseErrorKind, ParseOptions, parse, parse_bytes, parse_with,
};
pub use value::{Object, Value};
pub use write::{to_string, to_string_pretty};
