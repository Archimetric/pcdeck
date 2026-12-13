//! `common/design_docs.rs`(내부 설계 문서 읽기 도우미, 원장 R-044 ⓒ)의 자체 시험.
//!
//! 판정 기준은 `docs/plan` 폴더 하나다 — 통째로 없으면 `None`(공개 소스 트리), 있으면 문서가 반드시 읽혀야 한다(개발 트리).
//! 임시 폴더는 `common` 가드(`fresh_guard`)가 쥔다 — 시험이 끝나면(성공·실패·패닉 무관) 지워진다.

mod common;
#[path = "common/design_docs.rs"]
mod design_docs;

use design_docs::{read, read_from, repo_root};
use std::fs;

/// 임시 루트(만들어 둔다) — 가드를 쥔 동안만 폴더가 있다.
fn root(name: &str) -> common::TestDir {
    let g = common::fresh_guard(name);
    fs::create_dir_all(g.path()).unwrap();
    g
}

fn put(root: &std::path::Path, rel: &str, text: &str) {
    let p = root.join(rel);
    fs::create_dir_all(p.parent().unwrap()).unwrap();
    fs::write(p, text).unwrap();
}

#[test]
fn no_docs_plan_folder_means_none() {
    let g = root("design-docs-none");
    assert_eq!(read_from(g.path(), "docs/plan/03-features.md"), None);
    // docs 폴더 자체가 없는 경우뿐 아니라 다른 상대 경로를 물어도 같다
    assert_eq!(read_from(g.path(), "docs/r4/MASTERPLAN-R4.md"), None);
}

#[test]
#[should_panic(expected = "cannot be read")]
fn docs_plan_exists_but_the_file_is_missing_panics() {
    let g = root("design-docs-missing");
    fs::create_dir_all(g.path().join("docs").join("plan")).unwrap();
    let _ = read_from(g.path(), "docs/plan/03-features.md");
}

#[test]
fn docs_plan_exists_and_the_file_exists_returns_the_text() {
    let g = root("design-docs-some");
    put(g.path(), "docs/plan/03-features.md", "본문 하나\n둘째 줄\n");
    put(g.path(), "docs/r7/x.md", "다른 문서");
    assert_eq!(read_from(g.path(), "docs/plan/03-features.md").as_deref(), Some("본문 하나\n둘째 줄\n"));
    assert_eq!(read_from(g.path(), "docs/r7/x.md").as_deref(), Some("다른 문서"));
}

#[test]
#[should_panic(expected = "cannot be read")]
fn docs_plan_exists_but_another_docs_file_is_missing_panics() {
    let g = root("design-docs-other-missing");
    put(g.path(), "docs/plan/03-features.md", "x");
    let _ = read_from(g.path(), "docs/r7/SPEC-R7.md");
}

#[test]
fn only_docs_plan_decides_other_docs_folders_do_not() {
    let g = root("design-docs-r7-only");
    put(g.path(), "docs/r7/x.md", "있어도 판정 기준이 아니다");
    assert_eq!(read_from(g.path(), "docs/r7/x.md"), None);
    assert_eq!(read_from(g.path(), "docs/plan/03-features.md"), None);
}

/// 실제 저장소 루트: 개발 트리(`docs/plan` 있음)에서는 건너뛰지 않고 읽힌다 — 이 단언이 "개발 트리에서 건너뜀 0건" 을 고정한다.
/// (`docs/plan` 이 없는 공개 소스 트리에서는 이 단언만 건너뛴다.)
#[test]
fn real_repository_reads_the_plan_when_the_folder_exists() {
    if !repo_root().join("docs").join("plan").is_dir() {
        return;
    }
    let text = read("docs/plan/03-features.md").expect("docs/plan 이 있으면 건너뛰지 않는다");
    assert!(!text.trim().is_empty(), "03-features.md 가 비어 있다");
    assert_eq!(read_from(&repo_root(), "docs/plan/03-features.md"), Some(text));
}
