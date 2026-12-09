//! R4-T1 `cwd`·`name` 비밀 모양 가림 (mask.rs 규칙 1~5).
//! 토큰 모양 시험 값은 **가짜**다 — 실행 중에 조각을 이어 붙여 만든다(실제 키 모양의 실값을 소스에 두지 않음, 개발 규칙 §16).

use pcdeck_core::claude::mask::{self, MASKED};

fn rep(s: &str, n: usize) -> String {
    s.repeat(n)
}

#[test]
fn ordinary_names_pass_through() {
    for s in [
        "pcdeck",
        "내 프로젝트",
        "my-project",
        "node_modules",
        "2024-11-12",
        "heyJude",           // 낱말 속 eyJ — 경계 아님
        "sk-learn",          // 짧은 sk- 낱말
        "risk-assessment",   // 낱말 속 sk-
        "AKIA",              // 접두사만
        "project-2024-11-12-backup-of-old-version", // 40자, 대문자 없음
        "v1.2.3-beta.4",
        "Claude Code 세션",
    ] {
        assert_eq!(mask::mask(s), s, "{s:?} 는 그대로");
    }
}

#[test]
fn length_over_64_chars_is_masked_by_char_count() {
    let ok = rep("가", 64);
    assert_eq!(mask::mask(&ok), ok, "한글 64자(192바이트)는 그대로 — 글자 수 기준");
    assert_eq!(mask::mask(&rep("가", 65)), MASKED);
    assert_eq!(mask::mask(&rep("a", 64)), rep("a", 64));
    assert_eq!(mask::mask(&rep("a", 65)), MASKED);
}

#[test]
fn control_characters_are_masked() {
    for s in ["a\nb", "tab\there", "nul\0x", "esc\u{1b}[0m"] {
        assert_eq!(mask::mask(s), MASKED, "{s:?}");
    }
}

#[test]
fn anthropic_style_key_is_masked() {
    let fake = format!("{}{}", "sk-ant-", "api03-FAKEfake0000");
    assert_eq!(mask::mask(&fake), MASKED);
    assert_eq!(mask::mask(&format!("work_{fake}")), MASKED, "경계(밑줄) 뒤에 와도");
    assert_eq!(mask::mask(&format!("{}{}", "sk-ant-", "x")), "sk-ant-x", "꼬리가 짧으면 키 모양이 아님");
}

#[test]
fn github_style_tokens_are_masked() {
    for prefix in ["ghp_", "gho_", "ghu_", "ghs_", "ghr_", "github_pat_"] {
        let fake = format!("{prefix}{}", rep("A1b2", 9));
        assert_eq!(mask::mask(&fake), MASKED, "{prefix}");
    }
    assert_eq!(mask::mask("ghp_short"), "ghp_short");
}

#[test]
fn other_known_prefixes_are_masked() {
    let cases = [
        format!("{}{}", "AKIA", rep("Z9", 8)),
        format!("{}{}", "AIza", rep("Qx7_", 6)),
        format!("{}{}", "glpat-", rep("ab12", 5)),
        format!("{}{}", "xoxb-", rep("1234-", 3)),
        format!("{}{}", "sk-proj-", rep("Ab3", 4)),
        format!("{}{}", "sk-", rep("Ab3", 8)),
        format!("{}.{}", "eyJhbGciOiJIUzI1NiJ9", "eyJzdWIiOiIxIn0"),
        format!("{} PRIVATE KEY", "-----BEGIN"),
    ];
    for c in &cases {
        assert_eq!(mask::mask(c), MASKED, "{c:?}");
    }
}

#[test]
fn long_base64_and_hex_shapes_are_masked() {
    // base64 모양(대·소문자·숫자, 끝 =)
    let b64 = format!("{}==", rep("QUJD4567xyzW", 4));
    assert_eq!(mask::mask(&b64), MASKED);
    // 16진수 40자(커밋 해시·키)
    let hex = rep("0a1b2c3d4e", 4);
    assert_eq!(mask::mask(&hex), MASKED);
    // base64url — `-`·`_` 가 조각을 끊어도 줄 전체(40+)가 대·소·숫자를 다 가지면
    let url = rep("Ab1-Cd2_Ef", 5);
    assert_eq!(mask::mask(&url), MASKED);
    // 23자 조각은 그대로(문턱 24)
    let short = format!("{}{}", rep("ab", 11), "1");
    assert_eq!(short.len(), 23);
    assert_eq!(mask::mask(&short), short);
    // 숫자 없는 긴 낱말은 그대로
    let letters = rep("abcdefgh", 4);
    assert_eq!(mask::mask(&letters), letters);
}

#[test]
fn cwd_label_keeps_only_last_folder_then_masks() {
    assert_eq!(mask::cwd_label(r"C:\Users\someone\work\pcdeck").as_deref(), Some("pcdeck"));
    assert_eq!(mask::cwd_label(r"C:\work\pcdeck\").as_deref(), Some("pcdeck"), "끝 구분자 무시");
    assert_eq!(mask::cwd_label("/home/a/프로젝트").as_deref(), Some("프로젝트"));
    assert_eq!(mask::cwd_label("pcdeck").as_deref(), Some("pcdeck"));
    assert_eq!(mask::cwd_label(r"\"), None);
    assert_eq!(mask::cwd_label(""), None);
    let fake = format!("{}{}", "ghp_", rep("A1b2", 9));
    assert_eq!(mask::cwd_label(&format!(r"C:\keys\{fake}")).as_deref(), Some(MASKED));
    // 전체 경로의 앞부분(사용자 이름 등)은 결과에 없다
    assert!(!mask::cwd_label(r"C:\Users\someone\work\pcdeck").unwrap().contains("someone"));
    assert_eq!(mask::mask_opt(Some("")), None);
    assert_eq!(mask::mask_opt(None), None);
}
