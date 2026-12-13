//! 일괄 최적화 화면 문구 = 03-features.md 원문 글자 그대로 (F-18.1·F-18.2·F-18.4·F-18.8·F-18.10·§3.3.1 브라우저 주의,
//! R2c-T2). 03 을 **읽기만** 한다. 한쪽만 고치면 이 시험이 실패한다.

use pcdeck_core::modes::optimize::text;

#[path = "common/design_docs.rs"]
mod design_docs;

/// 공개 소스 트리(내부 설계 문서 폴더 없음)에서는 `None` — 시험이 건너뛴다(`common/design_docs.rs`).
fn doc() -> Option<String> {
    design_docs::read("docs/plan/03-features.md")
}

/// 03 에 큰따옴표로 인용된 문구 그대로 있는가.
fn quoted(d: &str, s: &str) -> bool {
    d.contains(&format!("\"{s}\""))
}

#[test]
fn every_optimize_phrase_is_quoted_verbatim_in_03() {
    let Some(d) = doc() else { return };
    for (name, s) in [
        ("TRIM_TITLE (F-18.1 ①)", text::TRIM_TITLE),
        ("CLOSE_TITLE (F-18.1 ②)", text::CLOSE_TITLE),
        ("MEETING_WARNING (F-18.10)", text::MEETING_WARNING),
        ("ROW_WARNING (F-18.8)", text::ROW_WARNING),
        ("EMPTY_LIST (F-18.8)", text::EMPTY_LIST),
        ("PROTECTED_NOTICE (F-18.2)", text::PROTECTED_NOTICE),
        ("SKIP_MEETING (§3.3.1)", text::SKIP_MEETING),
        ("BROWSER_NOTE (§3.3.1)", text::BROWSER_NOTE),
    ] {
        assert!(quoted(&d, s), "{name} 가 03 원문과 다름: {s}");
    }
}

/// F-18.4: 03 원문에서 굵게 표시(`**`)만 뺀 글자와 같다. 굵게 표시된 부분은 강조 상수와 같다.
#[test]
fn trim_notice_matches_f_18_4_letter_for_letter() {
    let Some(d) = doc() else { return };
    let line = d.lines().find(|l| l.starts_with("- **F-18.4**")).expect("F-18.4 줄");
    let start = line.find("그대로 둔다: \"").expect("인용 시작") + "그대로 둔다: \"".len();
    let quoted = &line[start..line.rfind('"').expect("인용 끝")];
    assert_eq!(quoted.replace("**", ""), text::TRIM_NOTICE);
    assert!(quoted.contains(&format!("**{}**", text::TRIM_NOTICE_EMPHASIS)));
    assert!(text::TRIM_NOTICE.contains(text::TRIM_NOTICE_EMPHASIS));
}

/// 03 에 없는 문구(코어가 정한 것)는 03 원문 상수와 섞이지 않는다 — [수업] 비활성 안내는 모드 이름을 넣는다.
#[test]
fn core_only_phrases_are_not_claimed_as_03_text() {
    let s = text::trim_blocked_by_mode("수업");
    assert!(s.starts_with("[수업] 모드가 켜져 있는 동안에는 ① 을 쓸 수 없습니다"));
    let Some(d) = doc() else { return };
    assert!(!quoted(&d, &s));
}
