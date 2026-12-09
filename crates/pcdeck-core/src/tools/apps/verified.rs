//! 재설치 확인 앱 목록 `verified_reinstall` (03 F-33.2 · AC-80 · 카탈로그 §5.13 `verified_reinstall` 칸, SPEC-R12 §2 기본 앱 행·§1 D-9).
//!
//! **코드 상수**다(DB·설정이 아님 — 같은 계정이 DB 를 고쳐 미확인 앱을 "주의" 로 낮출 수 없다). 항목마다 Store ProductId(D-9 — 설치 패키지에서는
//! 알 수 없어 실측 때 Store 에서 확인해 적는다)와 실측 기록 파일 이름을 함께 적는다.
//!
//! **지금은 비어 있다** — S-14(시험 계정에서 `RemovePackageAsync` 로 제거 → Store 재설치, 개발자가 함께 하는 대화형 실측) 전이라 모든 앱이 미확인(위험 I)이다.
//! 항목을 넣으려면 같은 커밋에 `docs/r12/evidence/reinstall-<패밀리 이름>.json`(형식 = `docs/r12/evidence/README.md`)을 넣어야 하고, 시험
//! `tests/tools_apps_verified.rs` 가 항목마다 그 파일이 있고 형식(날짜·Windows 빌드·ProductId·`result="reinstalled"`)이 맞는지, 파일의
//! 패밀리 이름·ProductId 가 이 상수와 같은지 대조한다 — 증거 없는 항목이 들어가면 빌드 시험이 실패한다(AC-80 "기록이 없는 앱은 확인 목록에 들 수 없다").

use super::model::{valid_family, valid_product_id};

/// 재설치 확인 앱 하나.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Verified {
    /// 패키지 패밀리 이름(`PackageId.FamilyName`)
    pub family: &'static str,
    /// Store ProductId(12자 대문자·숫자) — Store 링크의 권장 형식(D-9)
    pub product_id: &'static str,
    /// 실측 기록 파일 이름(`docs/r12/evidence/` 아래)
    pub evidence: &'static str,
}

/// 재설치 확인 앱 목록 — S-14 실측(2026-11-30, 원격 시험 PC 의 시험 계정: 제품 경로로 제거 → Store 재설치 → 실행 확인)을 통과한 앱만.
/// ProductId 는 apps.microsoft.com 공식 상세 페이지로 확인했다(계산기 9WZDNCRFHVN5, 시계 9WZDNCRFJ3PR).
pub const VERIFIED_REINSTALL: &[Verified] = &[
    Verified {
        family: "Microsoft.WindowsCalculator_8wekyb3d8bbwe",
        product_id: "9WZDNCRFHVN5",
        evidence: "reinstall-Microsoft.WindowsCalculator_8wekyb3d8bbwe.json",
    },
    Verified {
        family: "Microsoft.WindowsAlarms_8wekyb3d8bbwe",
        product_id: "9WZDNCRFJ3PR",
        evidence: "reinstall-Microsoft.WindowsAlarms_8wekyb3d8bbwe.json",
    },
];

/// 실측 기록 파일 이름 규칙: `reinstall-<패밀리 이름>.json`.
pub fn evidence_file_name(family: &str) -> String {
    format!("reinstall-{family}.json")
}

/// 패밀리 이름으로 찾는다(대소문자 무시 — 패밀리 이름 비교 규칙).
pub fn lookup(family: &str) -> Option<&'static Verified> {
    lookup_in(VERIFIED_REINSTALL, family)
}

/// 주어진 목록에서 찾는다(시험이 가짜 목록으로 부른다).
pub fn lookup_in(list: &'static [Verified], family: &str) -> Option<&'static Verified> {
    list.iter().find(|v| v.family.eq_ignore_ascii_case(family))
}

/// 목록 자체의 모양 검사(패밀리·ProductId 모양, 파일 이름 규칙, 중복 없음) — 어긋난 항목의 설명 목록.
pub fn shape_problems(list: &[Verified]) -> Vec<String> {
    let mut out = Vec::new();
    for (i, v) in list.iter().enumerate() {
        if !valid_family(v.family) {
            out.push(format!("{i}: family name shape"));
        }
        if !valid_product_id(v.product_id) {
            out.push(format!("{i}: ProductId shape"));
        }
        if v.evidence != evidence_file_name(v.family) {
            out.push(format!("{i}: evidence file name rule"));
        }
        if list[..i].iter().any(|w| w.family.eq_ignore_ascii_case(v.family)) {
            out.push(format!("{i}: duplicate"));
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    static SAMPLE: &[Verified] =
        &[Verified { family: "Microsoft.WindowsCalculator_8wekyb3d8bbwe", product_id: "9WZDNCRFHVJL", evidence: "reinstall-Microsoft.WindowsCalculator_8wekyb3d8bbwe.json" }];

    #[test]
    fn the_constant_holds_only_s14_verified_apps_and_is_well_shaped() {
        // S-14 (2026-11-30) 통과 앱 2개 — 늘리려면 증거 파일과 함께(머리말, tests/tools_apps_verified.rs 가 대조)
        assert_eq!(VERIFIED_REINSTALL.len(), 2);
        assert!(shape_problems(VERIFIED_REINSTALL).is_empty());
        assert_eq!(lookup("microsoft.windowscalculator_8wekyb3d8bbwe").map(|v| v.product_id), Some("9WZDNCRFHVN5"));
        assert_eq!(lookup("Microsoft.WindowsAlarms_8wekyb3d8bbwe").map(|v| v.product_id), Some("9WZDNCRFJ3PR"));
        assert!(lookup("Microsoft.BingWeather_8wekyb3d8bbwe").is_none());
    }

    #[test]
    fn lookup_and_shape_rules() {
        assert_eq!(lookup_in(SAMPLE, "microsoft.windowscalculator_8wekyb3d8bbwe").map(|v| v.product_id), Some("9WZDNCRFHVJL"));
        assert!(shape_problems(SAMPLE).is_empty());
        let bad = [
            Verified { family: "bad family_8wekyb3d8bbwe", product_id: "9WZDNCRFHVJL", evidence: "reinstall-bad family_8wekyb3d8bbwe.json" },
            Verified { family: "A_0123456789abc", product_id: "short", evidence: "other.json" },
        ];
        let p = shape_problems(&bad);
        assert!(p.iter().any(|s| s.starts_with("0: family")) && p.iter().any(|s| s.starts_with("1: ProductId")) && p.iter().any(|s| s.starts_with("1: evidence")), "{p:?}");
    }
}
