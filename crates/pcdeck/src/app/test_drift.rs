//! 시험 명령 `drift inject <n>` (R13 T-P — 마지막 게이트에서 T-C 화면을 캡처하려고). `test_control.rs` 의 `drift` 갈래가 부른다.
//!
//! - `drift inject <n>`: 가짜 Windows 설정 뒷단에서 "적용됨" 으로 기록된 내 계정 항목 `n` 개의 값을 바꿔 "Windows 가 되돌렸다" 상태로 만들고
//!   (`dashboard::winset_inject`), 되돌려짐 점검을 지금 한 번 걸어 둔다(`drift::request_check_now` — 다음 틱이 운영과 같은 `check_drift` 로 돈다).
//!   그러면 막대 알림 말풍선·대시보드 Windows 설정 탭 "원래대로 돌아간 설정" 줄이 보인다.
//!
//! ## 운영 빌드에 없다는 것
//! 이 파일·`winset_inject.rs`·`request_check_now`·`test_control.rs` 의 `drift` 갈래·시작 프로그램 가짜 항목 심기(`startup_demo.rs`)는 모두
//! `#[cfg(any(test, feature = "test-winset"))]` 뒤에 있다 — 운영 결과물(기능 없이 빌드)에는 컴파일되지 않고, 그 기능을 켠 빌드는 `PCDECK_TEST_WINSET_BUILD`
//! 표식이 남아 `tools/build_release.py` 가 막는다. 아래 시험이 소스에서 그 앞 줄이 정확히 그 속성인지 고정한다(한 줄이라도 속성이 빠지면 실패).
//! 그리고 명령은 가짜 뒷단일 때만 쓴다(`InjectError::NotFake` 거절) — 시험 모드는 어느 빌드에서도 실제 뒷단을 만들지 않는다(`winset_job` 시험).

use super::{drift, log};
use crate::dashboard::winset_inject::{self, InjectError};

/// 범위 — 내장 카탈로그의 내 계정 항목 수 안(한 번에 너무 많이 바꾸지 않는다).
const MAX_N: usize = 13;

pub(super) fn drift_command(rest: &str) {
    let (sub, arg) = rest.split_once(' ').map(|(a, b)| (a, b.trim())).unwrap_or((rest, ""));
    match (sub, arg.parse::<usize>()) {
        ("inject", Ok(n)) if (1..=MAX_N).contains(&n) => match winset_inject::inject(n) {
            Ok(changed) => {
                let queued = changed > 0 && drift::request_check_now();
                log(&format!("drift-inject requested={n} changed={changed} check_queued={queued}"));
            }
            Err(e) => log(&format!("drift-inject-refused requested={n} reason={}", reason(e))),
        },
        _ => log("command-error drift inject <1~13>"), // text-exempt: 시험 제어 로그·dump(시험 하네스가 읽는 글자 — 화면 아님)
    }
}

fn reason(e: InjectError) -> &'static str {
    match e {
        InjectError::NoService => "no_service",
        InjectError::NotFake => "not_fake_backend",
        InjectError::Db => "db",
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const GATE: &str = r#"#[cfg(any(test, feature = "test-winset"))]"#;

    /// `needle` 이 든 코드 줄(주석 아님) **모두**의 바로 앞 줄(빈 줄·`///` 문서 줄은 건너뜀)이 시험 기능 속성이다.
    fn assert_gated(file: &str, src: &str, needle: &str) {
        let lines: Vec<&str> = src.lines().collect();
        let mut seen = 0;
        for (i, l) in lines.iter().enumerate() {
            let t = l.trim_start();
            if !t.contains(needle) || t.starts_with("//") {
                continue;
            }
            seen += 1;
            let prev = lines[..i].iter().rev().map(|p| p.trim()).find(|p| !p.is_empty() && !p.starts_with("///") && !p.starts_with("//"));
            assert_eq!(prev, Some(GATE), "{file}:{} `{needle}` 앞에 시험 기능 속성이 없다 — 운영 결과물에 새어 들어간다", i + 1);
        }
        assert!(seen > 0, "{file}: `{needle}` 를 찾지 못했다 — 문지기 시험이 낡았다");
    }

    /// 함수 안의 줄(`needle`)이 시험 기능 속성이 붙은 함수 안에 있다: 그 줄 앞의 가장 가까운 `#[cfg(` 줄이 시험 기능 속성이고, 그 사이에 `fn ` 이
    /// 정확히 하나(그 함수의 머리)뿐이다.
    fn assert_inside_gated_fn(file: &str, src: &str, needle: &str) {
        let lines: Vec<&str> = src.lines().collect();
        let at = lines.iter().position(|l| !l.trim_start().starts_with("//") && l.contains(needle)).unwrap_or_else(|| panic!("{file}: `{needle}` 없음"));
        let cfg = lines[..at].iter().rposition(|l| l.trim().starts_with("#[cfg(")).unwrap_or_else(|| panic!("{file}: `{needle}` 앞에 cfg 속성 없음"));
        assert_eq!(lines[cfg].trim(), GATE, "{file}:{} `{needle}` 가 시험 기능 속성 밖에 있다", at + 1);
        let fns = lines[cfg..=at].iter().filter(|l| l.trim_start().starts_with("fn ") || l.trim_start().starts_with("pub fn ")).count();
        assert_eq!(fns, 1, "{file}:{} 속성이 붙은 함수 밖으로 나왔다", at + 1);
    }

    /// 운영 빌드에 새면 안 되는 자리마다 시험 기능 속성이 바로 앞에 있다(소스 고정).
    #[test]
    fn test_only_pieces_are_behind_the_test_feature_gate() {
        assert_gated("app.rs", include_str!("../app.rs"), "mod test_drift;");
        assert_gated("app/test_control.rs", include_str!("test_control.rs"), r#"("drift", rest)"#);
        assert_gated("app/drift.rs", include_str!("drift.rs"), "fn request_check_now");
        assert_gated("dashboard/mod.rs", include_str!("../dashboard/mod.rs"), "mod winset_inject;");
        assert_gated("dashboard/winset_job.rs", include_str!("../dashboard/winset_job.rs"), "fn with_test_engine");
        assert_gated("dashboard/mod.rs", include_str!("../dashboard/mod.rs"), "mod startup_demo;");
        assert_inside_gated_fn("dashboard/startup_job.rs", include_str!("../dashboard/startup_job.rs"), "startup_demo::seed");
    }

    /// 운영 코드(속성 없는 곳)에 명령 이름 글자가 없다: `drift inject` 가 든 소스 파일은 시험 전용 파일뿐이다.
    #[test]
    fn command_name_appears_only_in_test_only_files() {
        let files = [
            ("app/test_control.rs", include_str!("test_control.rs")),
            ("app/drift.rs", include_str!("drift.rs")),
            ("app/startup.rs", include_str!("startup.rs")),
            ("dashboard/startup_job.rs", include_str!("../dashboard/startup_job.rs")),
            ("dashboard/winset_job.rs", include_str!("../dashboard/winset_job.rs")),
            ("dashboard/bridge.rs", include_str!("../dashboard/bridge.rs")),
        ];
        for (name, src) in files {
            for (i, l) in src.lines().enumerate() {
                let t = l.trim_start();
                assert!(t.starts_with("//") || !t.contains("drift inject"), "{name}:{} 운영 코드에 시험 명령 글자: {l}", i + 1);
            }
        }
    }

    /// 범위 밖·모르는 형식은 거절 로그뿐(앱 상태 없이도 패닉하지 않는다).
    #[test]
    fn bad_arguments_do_not_panic() {
        for bad in ["", "inject", "inject 0", "inject 14", "inject x", "other 1", "inject -1"] {
            drift_command(bad);
        }
    }
}
