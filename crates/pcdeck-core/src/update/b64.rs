//! 표준 base64 (RFC 4648 §4) — 엄격한 해독 (SPEC-R6 §4.2 1 "표준 알파벳·패딩 포함, 비정규 인코딩 거부").
//!
//! 거부: 길이가 4 의 배수가 아님 · 알파벳 밖 글자(공백·줄바꿈·URL 안전 `-`·`_` 포함) · 패딩 `=` 가 끝 두 자리 밖 · 패딩 뒤 글자 ·
//! **비정규 끝 비트**(RFC 4648 §3.5 — 마지막 글자의 쓰이지 않는 비트가 0 이 아님. 같은 바이트열을 두 글자열로 쓸 수 있게 되는 것을 막는다) ·
//! 빈 입력. 결과 = 바이트열. 패닉 경로 없음.

const ALPHABET: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";

fn value(c: u8) -> Option<u8> {
    match c {
        b'A'..=b'Z' => Some(c - b'A'),
        b'a'..=b'z' => Some(c - b'a' + 26),
        b'0'..=b'9' => Some(c - b'0' + 52),
        b'+' => Some(62),
        b'/' => Some(63),
        _ => None,
    }
}

/// 엄격한 해독. 실패 = `None`(이유는 구분하지 않는다 — 호출자 사유는 모두 `SIGNATURE_INVALID`).
pub fn decode(text: &str) -> Option<Vec<u8>> {
    let b = text.as_bytes();
    if b.is_empty() || b.len() % 4 != 0 {
        return None;
    }
    let pad = b.iter().rev().take_while(|&&c| c == b'=').count();
    if pad > 2 {
        return None;
    }
    let body = b.get(..b.len() - pad)?;
    let mut out = Vec::with_capacity(b.len() / 4 * 3);
    let mut acc: u32 = 0;
    let mut bits: u32 = 0;
    for &c in body {
        acc = (acc << 6) | u32::from(value(c)?);
        bits += 6;
        if bits >= 8 {
            bits -= 8;
            out.push(((acc >> bits) & 0xFF) as u8);
            acc &= (1u32 << bits) - 1;
        }
    }
    // 남은 비트(패딩 1 → 2비트, 패딩 2 → 4비트)는 0 이어야 정규 인코딩이다.
    if acc != 0 {
        return None;
    }
    // 끝 조각의 글자 수 대 패딩 수 일관성(예: "AA==" 는 1바이트, "A===" 는 위에서 걸림).
    let tail = body.len() % 4;
    let expected_pad = match tail {
        0 => 0,
        2 => 2,
        3 => 1,
        _ => return None,
    };
    if pad != expected_pad {
        return None;
    }
    Some(out)
}

/// 표준 인코딩(패딩 포함). 시험 벡터 만들기·서명 도구(S7)용 — 검증 경로는 쓰지 않는다.
pub fn encode(data: &[u8]) -> String {
    let mut out = String::with_capacity(data.len().div_ceil(3) * 4);
    for chunk in data.chunks(3) {
        let n = chunk.iter().enumerate().fold(0u32, |acc, (i, &v)| acc | (u32::from(v) << (16 - 8 * i)));
        for i in 0..4 {
            if i <= chunk.len() {
                let idx = ((n >> (18 - 6 * i)) & 0x3F) as usize;
                out.push(char::from(ALPHABET.get(idx).copied().unwrap_or(b'A')));
            } else {
                out.push('=');
            }
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rfc4648_vectors_round_trip() {
        // RFC 4648 §10 시험 벡터
        for (plain, enc) in [("f", "Zg=="), ("fo", "Zm8="), ("foo", "Zm9v"), ("foob", "Zm9vYg=="), ("fooba", "Zm9vYmE="), ("foobar", "Zm9vYmFy")] {
            assert_eq!(encode(plain.as_bytes()), enc);
            assert_eq!(decode(enc).unwrap(), plain.as_bytes());
        }
        let all: Vec<u8> = (0..=255u8).collect();
        assert_eq!(decode(&encode(&all)).unwrap(), all);
    }

    #[test]
    fn rejects_non_canonical_and_variants() {
        for bad in [
            "", "Zg", "Zg=", "Zg===", "Zh==", "Zm9=", "Zm9vYg", "Zm9v\n", " Zm9v", "Zm-v", "Zm_v", "Zm9v====", "=Zm9", "Zg==Zm9v",
            "Z===", "Zm9vY===",
        ] {
            assert!(decode(bad).is_none(), "{bad:?}");
        }
    }
}
