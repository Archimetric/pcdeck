//! 기본 앱 제거의 순수 판정 — 목록에 넣을 패키지(D-3), 등급(F-33.2·F-33.3), 패키지 패밀리 이름 모양(L-3), Store 링크 만들기(D-9·L-3),
//! 변경 값 JSON(03 §4.1 변경 값 규약). OS 를 부르지 않는다.
//!
//! ## 목록 조건 (SPEC-R12 §1 D-3 · R12-DOC-EVIDENCE #8a·#8b)
//! `FindPackagesForUser("")` 가 돌려준 패키지 중 `IsFramework == false`·`IsResourcePackage == false`·`IsBundle == false` 이고
//! **`SignatureKind == Store`(3)** 인 것만 목록에 든다. `System`(4, Windows 구성 요소)·`Developer`(1)·`Enterprise`(2)·`None`(0)·모르는 값은 나오지 않고,
//! 그런 패키지를 가리키는 제거 요청은 목록 식별자가 없어 `INVALID_REQUEST`(불변식 3)다. 패밀리 이름이 [`valid_family`] 모양이 아닌 패키지도
//! 넣지 않는다(Store 링크·기록 칸에 쓸 수 없다).
//!
//! ## Store 링크 (D-9 · L-3 — launch-store-app 문서 #9)
//! 재설치 확인 앱 = `ms-windows-store://pdp/?ProductId=<12자 대문자·숫자>`(문서 "recommended"), 그 밖 = `ms-windows-store://pdp/?PFN=<패밀리>`
//! (문서 "deprecated" 지만 설치 패키지에서 얻을 수 있는 유일한 값). 값은 모양 검사를 통과한 것만 고정 접두 뒤에 붙인다. 표시 이름은 링크에 넣지
//! 않는다(검색 링크 대안은 쓰지 않는다 — 표시 이름은 다른 프로그램이 정한 글자).

use crate::json::{self, Value};

/// 변경 기록의 `catalog_key`(도구 동작 키 — winset 은 `tools.%` 행을 보지 않는다, `winset::store::WINSET_ROWS`).
pub const CATALOG_KEY_REMOVE: &str = "tools.apps.remove";
/// 변경 기록의 `catalog_version`(이 도구 동작 정의의 판).
pub const CATALOG_VERSION: i64 = 1;
/// 변경 기록의 방향 이름.
pub const DIRECTION_REMOVE: &str = "remove";
/// 위험 I 행의 `risk_reasons`(되돌릴 수 없음).
pub const RISK_REASON_IRREVERSIBLE: &str = "I";

/// 표시 상한(H-1 ①): 이름·게시자 128바이트.
pub const NAME_MAX_BYTES: usize = 128;
/// 패키지 패밀리 이름의 이름 부분 최대 길이(패키지 이름 3~50자 — 여유를 두고 64).
pub const FAMILY_NAME_PART_MAX: usize = 64;

/// Store 링크 고정 접두(D-9).
pub const STORE_PRODUCT_PREFIX: &str = "ms-windows-store://pdp/?ProductId=";
pub const STORE_PFN_PREFIX: &str = "ms-windows-store://pdp/?PFN=";

/// `PackageSignatureKind`(WRT windows.applicationmodel.packagesignaturekind — None 0 · Developer 1 · Enterprise 2 · Store 3 · System 4).
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum SignatureKind {
    None,
    Developer,
    Enterprise,
    Store,
    System,
    /// 문서에 없는 값(그대로 보관 — 목록에 넣지 않는다)
    Other(i32),
}

impl SignatureKind {
    pub fn from_raw(v: i32) -> SignatureKind {
        match v {
            0 => SignatureKind::None,
            1 => SignatureKind::Developer,
            2 => SignatureKind::Enterprise,
            3 => SignatureKind::Store,
            4 => SignatureKind::System,
            n => SignatureKind::Other(n),
        }
    }

    /// 분포 출력용 이름.
    pub fn code(self) -> &'static str {
        match self {
            SignatureKind::None => "none",
            SignatureKind::Developer => "developer",
            SignatureKind::Enterprise => "enterprise",
            SignatureKind::Store => "store",
            SignatureKind::System => "system",
            SignatureKind::Other(_) => "other",
        }
    }
}

/// 뒷단이 읽은 패키지 하나(속성을 못 읽은 칸은 목록 조건에서 "아님" 으로 떨어지도록 보수적인 값으로 채운다 — 뒷단 주석).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RawPackage {
    /// `PackageId.FullName` — 제거 호출의 인자
    pub full_name: String,
    /// `PackageId.FamilyName` — 기록 칸·Store 링크·재설치 감지
    pub family_name: String,
    /// `PackageId.Version` 를 `a.b.c.d` 로
    pub version: String,
    /// `Package.DisplayName` — 다른 프로그램이 정한 글자(H-1 정규화 대상)
    pub display_name: String,
    /// `Package.PublisherDisplayName` — 다른 프로그램이 정한 글자(H-1 정규화 대상)
    pub publisher: String,
    pub is_framework: bool,
    pub is_resource: bool,
    pub is_bundle: bool,
    pub signature: SignatureKind,
    /// `Package.InstalledPath` — 크기 계산에만(응답·DB 에 싣지 않는다)
    pub installed_path: Option<String>,
}

/// D-3 목록 조건.
pub fn eligible(p: &RawPackage) -> bool {
    !p.is_framework && !p.is_resource && !p.is_bundle && p.signature == SignatureKind::Store && valid_family(&p.family_name) && !p.full_name.is_empty()
}

/// 패밀리 이름 모양(L-3): `^[A-Za-z0-9.\-]+_[a-z0-9]{13}$` — 이름 부분은 1~[`FAMILY_NAME_PART_MAX`] 자.
pub fn valid_family(s: &str) -> bool {
    let Some((name, publisher_id)) = s.rsplit_once('_') else { return false };
    let name_ok = !name.is_empty() && name.len() <= FAMILY_NAME_PART_MAX && name.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'.' || b == b'-');
    let id_ok = publisher_id.len() == 13 && publisher_id.bytes().all(|b| b.is_ascii_lowercase() || b.is_ascii_digit());
    name_ok && id_ok
}

/// Store ProductId 모양: 대문자·숫자 12자(L-3).
pub fn valid_product_id(s: &str) -> bool {
    s.len() == 12 && s.bytes().all(|b| b.is_ascii_uppercase() || b.is_ascii_digit())
}

/// Store 링크(D-9·L-3). ProductId 가 있으면(재설치 확인 앱) 그것으로, 없으면 패밀리 이름으로. 모양이 틀리면 `None`(링크를 만들지 않는다).
pub fn store_uri(family: &str, product_id: Option<&str>) -> Option<String> {
    match product_id {
        Some(id) => valid_product_id(id).then(|| format!("{STORE_PRODUCT_PREFIX}{id}")),
        None => valid_family(family).then(|| format!("{STORE_PFN_PREFIX}{family}")),
    }
}

/// 등급(F-33.2·F-33.3).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum AppGrade {
    /// 재설치 확인 앱 — 주의
    Caution,
    /// 재설치 미확인 앱 — 위험 I(경고 창 + 위험 확인 토큰)
    RiskIrreversible,
}

impl AppGrade {
    pub fn of(verified: bool) -> AppGrade {
        if verified { AppGrade::Caution } else { AppGrade::RiskIrreversible }
    }

    pub fn code(self) -> &'static str {
        match self {
            AppGrade::Caution => "caution",
            AppGrade::RiskIrreversible => "risk",
        }
    }

    pub fn is_risk(self) -> bool {
        self == AppGrade::RiskIrreversible
    }
}

/// `before_json` — 제거 전 패키지(전체 이름·버전). 경로·계정 이름 없음(03 §4.1).
pub fn encode_present(full_name: &str, version: &str) -> String {
    json::to_string(&Value::object([("full_name", Value::from(full_name)), ("version", Value::from(version))]))
}

/// `after_json`·제거 뒤 `verified_json` — 값이 없음(03 §4.1 "값이 없었음" 규약 `{"absent":true}`).
pub fn encode_absent() -> String {
    json::to_string(&Value::object([("absent", Value::from(true))]))
}

/// 변경 값 JSON 이 `{"absent":true}` 인가.
pub fn is_absent_json(s: &str) -> bool {
    json::parse(s).ok().is_some_and(|v| v.get("absent").and_then(Value::as_bool) == Some(true))
}

/// 설치 폴더가 고정 드라이브에 있는가를 묻는 데 쓰는 `X:\` 루트(그 밖 모양은 `None` — 크기를 읽지 않는다, 불변식 10).
pub fn fixed_root_candidate(path: &str) -> Option<String> {
    let b = path.as_bytes();
    (b.len() >= 3 && b[0].is_ascii_alphabetic() && b[1] == b':' && (b[2] == b'\\' || b[2] == b'/')).then(|| format!("{}:\\", char::from(b[0])))
}

/// HRESULT 를 기록 칸 글자로(닫힌 모양 `0x` + 대문자 16진 8자리 — 메시지 원문 없음).
pub fn hresult_text(hr: u32) -> String {
    format!("0x{hr:08X}")
}

/// `E_ACCESSDENIED`(0x80070005) — 내 몫이 아닌 대상(`ELEVATION_REQUIRED` 로 바꿔 기록).
pub const E_ACCESSDENIED: u32 = 0x8007_0005;

#[cfg(test)]
mod tests {
    use super::*;

    fn pkg(sig: SignatureKind) -> RawPackage {
        RawPackage {
            full_name: "Vendor.App_1.0.0.0_x64__abcdefghjkmnp".into(),
            family_name: "Vendor.App_abcdefghjkmnp".into(),
            version: "1.0.0.0".into(),
            display_name: "App".into(),
            publisher: "Vendor".into(),
            is_framework: false,
            is_resource: false,
            is_bundle: false,
            signature: sig,
            installed_path: None,
        }
    }

    #[test]
    fn only_store_signed_main_packages_are_eligible() {
        assert!(eligible(&pkg(SignatureKind::Store)));
        for s in [SignatureKind::System, SignatureKind::Developer, SignatureKind::Enterprise, SignatureKind::None, SignatureKind::Other(9)] {
            assert!(!eligible(&pkg(s)), "{s:?}");
        }
        for f in [|p: &mut RawPackage| p.is_framework = true, |p: &mut RawPackage| p.is_resource = true, |p: &mut RawPackage| p.is_bundle = true] {
            let mut p = pkg(SignatureKind::Store);
            f(&mut p);
            assert!(!eligible(&p));
        }
        let mut odd = pkg(SignatureKind::Store);
        odd.family_name = "Vendor App_abcdefghjkmnp".into();
        assert!(!eligible(&odd), "모양이 틀린 패밀리 이름");
    }

    #[test]
    fn family_and_product_id_shapes() {
        for ok in ["Microsoft.WindowsCalculator_8wekyb3d8bbwe", "a_0123456789abc", "A.b-C_zzzzzzzzzzzzz"] {
            assert!(valid_family(ok), "{ok}");
        }
        for bad in [
            "",
            "_8wekyb3d8bbwe",
            "Microsoft.WindowsCalculator_8WEKYB3D8BBWE",
            "Microsoft.WindowsCalculator_8wekyb3d8bbw",
            "Microsoft WindowsCalculator_8wekyb3d8bbwe",
            "x&query=evil_8wekyb3d8bbwe",
            "x/../y_8wekyb3d8bbwe",
            "x_8wekyb3d8bbwe\u{0}",
            "Calc",
        ] {
            assert!(!valid_family(bad), "{bad:?}");
        }
        assert!(valid_product_id("9WZDNCRFHVJL"));
        for bad in ["9wzdncrfhvjl", "9WZDNCRFHVJ", "9WZDNCRFHVJL0", "9WZDNCRF&VJL"] {
            assert!(!valid_product_id(bad), "{bad}");
        }
    }

    #[test]
    fn store_uri_is_a_fixed_prefix_plus_a_checked_value() {
        assert_eq!(store_uri("Microsoft.WindowsCalculator_8wekyb3d8bbwe", None).as_deref(), Some("ms-windows-store://pdp/?PFN=Microsoft.WindowsCalculator_8wekyb3d8bbwe"));
        assert_eq!(store_uri("ignored", Some("9WZDNCRFHVJL")).as_deref(), Some("ms-windows-store://pdp/?ProductId=9WZDNCRFHVJL"));
        assert_eq!(store_uri("x&mode=mini_8wekyb3d8bbwe", None), None);
        assert_eq!(store_uri("Microsoft.WindowsCalculator_8wekyb3d8bbwe", Some("bad id")), None);
    }

    #[test]
    fn change_values_and_small_helpers() {
        assert_eq!(encode_absent(), r#"{"absent":true}"#);
        assert!(is_absent_json(&encode_absent()));
        assert!(!is_absent_json(&encode_present("A_1_x64__abcdefghjkmnp", "1.0.0.0")));
        assert_eq!(hresult_text(0x80073CFA), "0x80073CFA");
        assert_eq!(fixed_root_candidate(r"C:\Program Files\WindowsApps\x").as_deref(), Some("C:\\"));
        assert_eq!(fixed_root_candidate(r"\\server\share\x"), None);
        assert_eq!(fixed_root_candidate("relative"), None);
        assert_eq!((AppGrade::of(true), AppGrade::of(false)), (AppGrade::Caution, AppGrade::RiskIrreversible));
    }
}
