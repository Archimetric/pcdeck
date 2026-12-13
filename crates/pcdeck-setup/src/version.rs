//! 버전 `x.y.z` — 업데이트 목록 쪽 규칙(SPEC-R6 §4.2 ③)과 **같은 파일 한 벌**을 쓴다(R-045): 코어 `update/version.rs` 를 `#[path]` 로
//! 끼워 넣는다. 설치기는 코어 크레이트에 기대지 않으므로(Cargo.toml 머리말) 크레이트 의존 대신 파일을 같이 쓴다 — 앱이 받은 버전과 설치기
//! 판정(`/update <버전>` 인자·설치 목록·제거 항목 `DisplayVersion`)이 같은 규칙에서 갈라질 수 없다. 코어 파일은 std 만 쓴다.

#[path = "../../pcdeck-core/src/update/version.rs"]
mod shared;

pub use shared::Version;

/// 설치기 쪽에서 더 보던 사례(코어 파일 안 시험은 위 `shared::tests` 로 함께 돈다).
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
