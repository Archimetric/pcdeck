// 양성 대조군 — 허구 입력. 이름이 비슷하지만 위험 호출이 아닌 것들과 주석·문서 속 언급.
//! 이 모듈은 `std::fs::remove_dir_all`·`DeleteFileW`·`remove_regenerable` 을 쓰지 않는다 (문서 주석 — 코드 아님).
// std::fs::remove_file(p) — 주석 처리된 호출
/* SetFileAttributesW(p, 0); /* 중첩 */ MoveFileExW(a, b, MOVEFILE_REPLACE_EXISTING); */
use std::io::copy;
use std::ptr::copy as ptr_copy;

pub struct RegenerableProofKind(pub u8);

pub fn remove_file_list(names: &[String]) -> usize {
    names.len()
}

pub fn remove_dir_entries() -> usize {
    0
}

pub fn delete_file_count() -> usize {
    0
}

pub fn rename_label(s: &str) -> String {
    format!("{s}-renamed")
}

pub fn stream(a: &mut std::io::Empty, b: &mut std::io::Sink) -> std::io::Result<u64> {
    copy(a, b)
}

pub fn lifetime_and_chars<'a>(s: &'a str) -> (&'a str, char, char) {
    (s, '"', '\'')
}

pub fn raw() -> &'static str {
    r#"// 문자열 안의 슬래시 두 개와 "따옴표" 는 주석이 아니다"#
}

pub fn takes_proof(_p: &RegenerableProofKind) -> Option<RegenerableProofKind> {
    None
}

pub fn unsafe_ptr(a: *const u8, b: *mut u8) {
    unsafe { ptr_copy(a, b, 0) }
}
