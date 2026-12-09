//! 요약 파일의 별칭 (SPEC-R6 §6 `[R-14]`, 03 F-17.1·F-17.5) — 데이터에서 온 글자가 파일에 그대로 들어가는 **유일한 길**이다.
//!
//! 규칙: 글자는 `char::is_alphanumeric` 이거나 `-` · `_` · 공백(U+0020), NFC, 앞뒤 공백을 뗀 뒤 1~[`MAX_CHARS`]글자, 비우면 [`DEFAULT`].
//! 규칙에 안 맞으면 고쳐 주지 않고 **거절**한다(말없이 바꾸면 미리본 별칭과 저장되는 별칭이 달라진다).
//!
//! 순서: ① 입력 길이 상한(바이트) ② 보이지 않는 글자(제어·방향·제로폭 — `peers::text::is_stripped` 와 같은 목록)가 있으면 거절
//! ③ NFC ④ 앞뒤 공백 정리 ⑤ 글자 수 ⑥ 글자 종류.
//!
//! NFC 는 `peers::text` 가 쓰는 것과 같은 Windows `NormalizeString(NormalizationC, …)` 이다. 그쪽 정규화 함수는 결과를 64바이트에서
//! 자르는데(기기 이름용) 별칭은 한글 24글자 = 72바이트가 정상이라 그대로 쓰면 말없이 잘리므로 같은 호출 방식을 여기에 따로 둔다
//! (공식 문서 대조는 `peers/text.rs` 머리말 — learn.microsoft.com `nf-winnls-normalizestring`, 2026-11-18: 길이를 명시하면 NUL 을
//! 붙이지 않는다 · 목적지 길이 0 = 추정 길이 · 반환 ≤ 0 = 실패이고 `ERROR_INSUFFICIENT_BUFFER` 면 반환값의 음수가 새 추정 크기).
//! 이번 회차에 같은 문서를 다시 대조했다(S2-RESULT 의 evidence).

use crate::peers::text::is_stripped;
use std::fmt;
use windows::Win32::Foundation::{ERROR_INSUFFICIENT_BUFFER, GetLastError};
use windows::Win32::Globalization::{NormalizationC, NormalizeString};

/// 별칭 글자 수 상한.
pub const MAX_CHARS: usize = 24;
/// 비웠을 때의 별칭.
pub const DEFAULT: &str = "pc1";
/// 입력 바이트 상한 — 그보다 긴 입력은 NFC 를 부르기 전에 거절한다.
const MAX_INPUT_BYTES: usize = 512;
/// 추정 → 호출 반복 상한(문서 예제의 `maxIterations`).
const NFC_MAX_TRIES: usize = 10;

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Alias(String);

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum AliasError {
    /// 24글자를 넘는다(또는 입력이 너무 길다)
    TooLong,
    /// 글자·숫자·`-`·`_`·공백 밖의 글자가 있다
    BadChar,
}

impl AliasError {
    /// 화면 문구 (03 `[R6 S2 화면]` 원문).
    pub fn message_ko(self) -> &'static str {
        crate::i18n::table::resp_history::ALIAS_RULE.ko
    }
}

impl fmt::Display for AliasError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.message_ko())
    }
}

impl std::error::Error for AliasError {}

impl Alias {
    /// 기본 별칭 `pc1`.
    pub fn default_alias() -> Alias {
        Alias(DEFAULT.to_owned())
    }

    /// 입력 → 별칭. 비어 있으면(공백뿐 포함) 기본 별칭.
    pub fn parse(raw: &str) -> Result<Alias, AliasError> {
        if raw.len() > MAX_INPUT_BYTES {
            return Err(AliasError::TooLong);
        }
        if raw.chars().any(is_stripped) {
            return Err(AliasError::BadChar);
        }
        let nfc = nfc(raw).unwrap_or_else(|| raw.to_owned());
        let trimmed = nfc.trim();
        if trimmed.is_empty() {
            return Ok(Alias::default_alias());
        }
        if trimmed.chars().count() > MAX_CHARS {
            return Err(AliasError::TooLong);
        }
        if !trimmed.chars().all(allowed_char) {
            return Err(AliasError::BadChar);
        }
        Ok(Alias(trimmed.to_owned()))
    }

    pub fn as_str(&self) -> &str {
        &self.0
    }
}

/// 별칭에 쓸 수 있는 글자인가.
pub fn allowed_char(c: char) -> bool {
    c.is_alphanumeric() || c == '-' || c == '_' || c == ' '
}

/// 이미 만들어진 글자가 별칭 규칙을 지키는가(출력 검사용 — `Alias::parse` 를 거친 값은 늘 참).
pub fn is_valid(s: &str) -> bool {
    !s.is_empty() && s.chars().count() <= MAX_CHARS && s == s.trim() && s.chars().all(allowed_char)
}

/// NFC. 빈 입력은 그대로. 실패하면 `None`(호출자가 이 단계를 건너뛴다 — 글자 종류 검사는 그대로 한다).
fn nfc(s: &str) -> Option<String> {
    if s.is_empty() {
        return Some(String::new());
    }
    let src: Vec<u16> = s.encode_utf16().collect();
    if i32::try_from(src.len()).is_err() {
        return None;
    }
    // SAFETY: src 는 유효한 UTF-16 버퍼(길이 명시 — NUL 없음), 출력 없음(크기 추정 요청).
    let mut estimate = unsafe { NormalizeString(NormalizationC, &src, None) };
    for _ in 0..NFC_MAX_TRIES {
        if estimate <= 0 {
            return None;
        }
        let mut dst = vec![0u16; usize::try_from(estimate).ok()?];
        // SAFETY: src 는 위와 같고, dst 는 estimate 글자의 쓰기 버퍼(길이를 함수에 그대로 준다).
        let n = unsafe { NormalizeString(NormalizationC, &src, Some(&mut dst)) };
        if n > 0 {
            dst.truncate(usize::try_from(n).ok()?);
            return String::from_utf16(&dst).ok();
        }
        // SAFETY: 바로 앞 호출의 스레드 오류 값을 읽기만 한다.
        if unsafe { GetLastError() } != ERROR_INSUFFICIENT_BUFFER {
            return None;
        }
        estimate = n.checked_neg()?;
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;

    fn ok(s: &str) -> String {
        Alias::parse(s).unwrap().as_str().to_owned()
    }

    #[test]
    fn default_trim_and_allowed_characters() {
        assert_eq!(ok(""), "pc1");
        assert_eq!(ok("   "), "pc1");
        assert_eq!(ok("  내 노트북_2-a  "), "내 노트북_2-a");
        assert_eq!(ok("a b"), "a b");
        let max: String = "가".repeat(MAX_CHARS);
        assert_eq!(ok(&max), max, "한글 24글자(72바이트)가 잘리지 않는다");
    }

    #[test]
    fn rejects_instead_of_rewriting() {
        for bad in ["a/b", "a\\b", "C:\\x", "a.b", "a@b", "a\tb", "a\nb", "a\u{200B}b", "a\u{202E}b", "a\u{00A0}b", "a\u{3000}b", "<b>", "a,b", "a'b"] {
            assert_eq!(Alias::parse(bad), Err(AliasError::BadChar), "{bad:?}");
        }
        let long = "x".repeat(MAX_CHARS + 1);
        assert_eq!(Alias::parse(&long), Err(AliasError::TooLong));
        assert_eq!(Alias::parse(&"x".repeat(MAX_INPUT_BYTES + 1)), Err(AliasError::TooLong));
    }

    #[test]
    fn nfc_is_applied_before_counting() {
        // 한글 자모 3개(NFD) → 음절 1개
        let nfd = "\u{1112}\u{1161}\u{11AB}";
        let a = Alias::parse(nfd).unwrap();
        assert_eq!(a.as_str(), "한");
        // e + 결합 악센트 → é 한 글자(결합 글자 하나만 따로 있으면 글자·숫자가 아니라 거절)
        assert_eq!(ok("e\u{0301}"), "\u{00E9}");
        assert_eq!(Alias::parse("\u{0301}"), Err(AliasError::BadChar));
        // 24글자 한도는 NFC 뒤 기준: 분해된 한글 24음절(72 코드 포인트)도 통과
        let nfd24: String = "\u{1112}\u{1161}\u{11AB}".repeat(MAX_CHARS);
        assert_eq!(ok(&nfd24).chars().count(), MAX_CHARS);
    }

    #[test]
    fn is_valid_matches_parse_output() {
        for s in ["pc1", "내 PC", "a-b_c"] {
            assert!(is_valid(&ok(s)));
        }
        for s in ["", " a", "a ", "a/b", &"x".repeat(25)] {
            assert!(!is_valid(s), "{s:?}");
        }
    }
}
