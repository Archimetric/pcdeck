//! 버전 `x.y.z` (SPEC-R6 §4.2 3) — 모양 `^(0|[1-9][0-9]{0,3})(\.(0|[1-9][0-9]{0,3})){2}$`, 비교 = 세 정수 사전식.
//! 정규식 크레이트 없이 손으로 검사한다(새 크레이트 0).

use std::fmt;

/// 검사를 통과한 버전. 표시·파일 이름·`event_log` 값은 [`fmt::Display`](원문과 같은 정규 표기).
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct Version(pub u16, pub u16, pub u16);

/// 한 조각: `0` 또는 `[1-9][0-9]{0,3}`.
fn part(s: &str) -> Option<u16> {
    let b = s.as_bytes();
    let ok = match b {
        [b'0'] => true,
        [first, rest @ ..] => (b'1'..=b'9').contains(first) && rest.len() <= 3 && rest.iter().all(u8::is_ascii_digit),
        [] => false,
    };
    if ok { s.parse().ok() } else { None }
}

impl Version {
    /// 정확한 모양만(앞뒤 공백·`v` 접두·네 번째 조각·앞자리 0 거부).
    pub fn parse(s: &str) -> Option<Version> {
        let mut it = s.split('.');
        let (a, b, c) = (part(it.next()?)?, part(it.next()?)?, part(it.next()?)?);
        if it.next().is_some() {
            return None;
        }
        Some(Version(a, b, c))
    }
}

impl fmt::Display for Version {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}.{}.{}", self.0, self.1, self.2)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn shape_and_order() {
        for ok in ["0.0.0", "0.1.0", "1.2.3", "9999.9999.9999", "10.0.1"] {
            let v = Version::parse(ok).unwrap();
            assert_eq!(v.to_string(), ok);
        }
        for bad in ["", "1", "1.2", "1.2.3.4", "01.2.3", "1.02.3", "10000.0.0", "1.2.-3", "+1.2.3", "v1.2.3", " 1.2.3", "1.2.3 ",
            "1..3", "1.2.3a", "１.2.3", "1.2.3\n"]
        {
            assert!(Version::parse(bad).is_none(), "{bad:?}");
        }
        assert!(Version::parse("1.10.0").unwrap() > Version::parse("1.9.9").unwrap());
        assert!(Version::parse("2.0.0").unwrap() > Version::parse("1.9999.9999").unwrap());
        assert_eq!(Version::parse("1.2.3"), Version::parse("1.2.3"));
    }
}
