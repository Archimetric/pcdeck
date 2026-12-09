//! 버전 `x.y.z` — 모양은 업데이트 목록과 같은 규칙(SPEC-R6 §4.2 ③): `^(0|[1-9][0-9]{0,3})(\.(0|[1-9][0-9]{0,3})){2}$`,
//! 비교 = 세 정수 사전식.

use std::fmt;

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct Version(pub u16, pub u16, pub u16);

impl Version {
    pub fn parse(s: &str) -> Option<Version> {
        let mut parts = s.split('.');
        let a = part(parts.next()?)?;
        let b = part(parts.next()?)?;
        let c = part(parts.next()?)?;
        if parts.next().is_some() {
            return None;
        }
        Some(Version(a, b, c))
    }
}

/// `0` 또는 `[1-9][0-9]{0,3}`.
fn part(p: &str) -> Option<u16> {
    let b = p.as_bytes();
    let ok = match b {
        [b'0'] => true,
        [first, rest @ ..] => (b'1'..=b'9').contains(first) && rest.len() <= 3 && rest.iter().all(u8::is_ascii_digit),
        [] => false,
    };
    if ok { p.parse().ok() } else { None }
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
    fn shapes() {
        assert_eq!(Version::parse("0.1.0"), Some(Version(0, 1, 0)));
        assert_eq!(Version::parse("9999.0.10"), Some(Version(9999, 0, 10)));
        for bad in ["", "1", "1.2", "1.2.3.4", "01.2.3", "1.02.3", "10000.0.0", "1.2.-3", "+1.2.3", "1.2.3 ", " 1.2.3", "1..3", "a.b.c", "1.2.3\0"] {
            assert_eq!(Version::parse(bad), None, "{bad:?}");
        }
        assert_eq!(Version::parse("1.2.3").unwrap().to_string(), "1.2.3");
    }

    #[test]
    fn order_is_numeric() {
        let v = |s| Version::parse(s).unwrap();
        assert!(v("0.10.0") > v("0.9.9"));
        assert!(v("1.0.0") > v("0.999.999"));
        assert!(v("0.1.1") > v("0.1.0"));
        assert_eq!(v("0.1.0"), v("0.1.0"));
    }
}
