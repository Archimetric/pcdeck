//! 공개 키 16진 — 65바이트 비압축 점(`04 ‖ X ‖ Y`) = 16진 130자. 공개 키는 비밀이 아니다(화면·`.pub` 파일에 그대로 쓴다).

use crate::{Fail, ecdsa};
use pcdeck_core::update::keys::{PUBLIC_KEY_LEN, PublicKey};
use std::io::Read;
use std::path::Path;

/// `.pub` 파일 읽기 상한(16진 130자 + 줄바꿈이면 충분하다).
const PUB_FILE_MAX: u64 = 1024;

/// 소문자 16진.
pub fn to_hex(bytes: &[u8]) -> String {
    const DIGITS: &[u8; 16] = b"0123456789abcdef";
    let mut s = String::with_capacity(bytes.len() * 2);
    for b in bytes {
        s.push(DIGITS[usize::from(b >> 4)] as char);
        s.push(DIGITS[usize::from(b & 0x0f)] as char);
    }
    s
}

/// 16진 글자열 → 바이트(대소문자 허용, 길이 짝수, 그 밖 글자 거부).
pub fn from_hex(text: &str) -> Option<Vec<u8>> {
    let b = text.as_bytes();
    if b.len() % 2 != 0 {
        return None;
    }
    let digit = |c: u8| (c as char).to_digit(16).map(|d| d as u8);
    b.chunks_exact(2).map(|p| Some(digit(p[0])? << 4 | digit(p[1])?)).collect()
}

/// 16진 130자 → 공개 키(첫 바이트 `04` + CNG 가 곡선 위 점으로 받아들임).
pub fn parse_public(text: &str) -> Option<PublicKey> {
    let bytes = from_hex(text.trim())?;
    let key: PublicKey = bytes.try_into().ok()?;
    (key[0] == 0x04 && ecdsa::public_key_valid(&key)).then_some(key)
}

/// `--pub` 인자: 16진 130자이면 그 값, 아니면 `.pub` 파일 경로로 보고 읽는다.
pub fn read_public_arg(arg: &str) -> Result<PublicKey, Fail> {
    let t = arg.trim();
    if t.len() == PUBLIC_KEY_LEN * 2 && t.bytes().all(|c| c.is_ascii_hexdigit()) {
        return parse_public(t).ok_or_else(|| Fail::usage("공개 키 16진이 P-256 비압축 점이 아닙니다(04 로 시작하는 65바이트, 곡선 위 점)"));
    }
    let path = Path::new(t);
    let f = std::fs::File::open(path).map_err(|e| Fail::usage(format!("공개 키 파일을 열지 못했습니다: {} ({e})", path.display())))?;
    let mut text = String::new();
    f.take(PUB_FILE_MAX + 1)
        .read_to_string(&mut text)
        .map_err(|e| Fail::usage(format!("공개 키 파일을 읽지 못했습니다: {} ({e})", path.display())))?;
    if text.len() as u64 > PUB_FILE_MAX {
        return Err(Fail::usage(format!("공개 키 파일이 너무 큽니다: {}", path.display())));
    }
    parse_public(&text).ok_or_else(|| Fail::usage(format!("공개 키 파일 모양이 틀렸습니다(16진 130자): {}", path.display())))
}

/// 사람이 대조하기 쉬운 짧은 지문 = SHA-256(공개 키 65바이트) 앞 8바이트 16진.
pub fn fingerprint(key: &PublicKey) -> String {
    match pcdeck_core::storage::fsops::hash::sha256(key) {
        Ok(d) => to_hex(&d[..8]),
        Err(_) => "(지문 계산 실패)".to_owned(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn hex_round_trip_and_rejects() {
        assert_eq!(to_hex(&[0x00, 0xab, 0xff]), "00abff");
        assert_eq!(from_hex("00ABff"), Some(vec![0x00, 0xab, 0xff]));
        for bad in ["0", "0g", "xx", " 0a"] {
            assert_eq!(from_hex(bad), None, "{bad}");
        }
        // 길이·첫 바이트·곡선 밖 점
        assert!(parse_public("04").is_none());
        assert!(parse_public(&format!("05{}", "11".repeat(64))).is_none());
        assert!(parse_public(&format!("04{}", "11".repeat(64))).is_none(), "곡선 밖 점");
    }
}
