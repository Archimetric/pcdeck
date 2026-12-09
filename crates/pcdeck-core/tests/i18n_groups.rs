//! R13 T-A1a 문구 표 묶음 — ① 폴더의 묶음 파일이 전부 `GROUPS` 에 등록됐는가 ② 대시보드 보충 표(`ui/dashboard/winset-strings.js` — T-B3 에서 격리)에서 옮긴
//! 114키가 코어 표에 있고 옛 파일이 되살아나지 않았는가(SPEC-R13 D-1). 지금 쓰는 언어(프로세스 전역)는 건드리지 않는다.

use pcdeck_core::i18n::{self, table};
use std::collections::BTreeSet;
use std::path::PathBuf;

fn table_dir() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("src").join("i18n").join("table")
}

/// 폴더의 묶음 파일 이름(`mod.rs` 빼고, 확장자 없이).
fn group_files() -> BTreeSet<String> {
    std::fs::read_dir(table_dir())
        .expect("문구 표 폴더")
        .map(|e| e.expect("폴더 항목").path())
        .filter(|p| p.extension().is_some_and(|x| x == "rs"))
        .filter_map(|p| p.file_stem().map(|s| s.to_string_lossy().into_owned()))
        .filter(|s| s != "mod")
        .collect()
}

#[test]
fn every_group_file_is_declared_and_registered_in_groups() {
    let mod_rs = std::fs::read_to_string(table_dir().join("mod.rs")).expect("mod.rs");
    let groups_src = {
        let start = mod_rs.find("pub static GROUPS").expect("GROUPS 정의");
        let end = start + mod_rs[start..].find("];").expect("GROUPS 끝");
        &mod_rs[start..end]
    };
    let files = group_files();
    assert!(files.len() >= 9, "묶음 파일: {files:?}");
    for name in &files {
        assert!(mod_rs.contains(&format!("pub mod {name};")), "{name}.rs 가 `pub mod {name};` 로 선언되지 않음");
        assert!(groups_src.contains(&format!("{name}::ENTRIES")), "{name}.rs 가 GROUPS 에 등록되지 않음(검사 도구는 읽는데 앱은 모름)");
        assert!(!name.contains("claude"), "새 묶음 파일 이름에 claude 금지(R4 F-04.1): {name}");
    }
    // 등록 수 = 파일 수(같은 묶음을 두 번 넣거나 없는 파일을 가리키지 않음)
    assert_eq!(table::GROUPS.len(), files.len(), "GROUPS 묶음 수 = 폴더 파일 수");
    // 이름 규칙(묶음 파일 머리말 표): 접두어 없는 공통 묶음은 이 목록뿐, 새 파일은 dash_·native_·resp_·notify 중 하나
    let common = ["errors", "language", "tools", "tools_ui", "winset", "winset_items"];
    for name in &files {
        let ok = common.contains(&name.as_str())
            || name == "notify"
            || ["dash_", "native_", "resp_"].iter().any(|p| name.strip_prefix(p).is_some_and(|rest| !rest.is_empty()));
        assert!(ok, "묶음 파일 이름 규칙 밖: {name}.rs (dash_<화면>·native_<화면>·notify·resp_<모듈>)");
    }
}

/// `'key': ['한국어', 'English'],` 항목(값이 여러 줄일 수 있다). 홑따옴표 문자열, 이스케이프 없음 — 있으면 실패시킨다(대조가 틀리지 않게).
fn parse_js_pairs(src: &str) -> Vec<(String, String, String)> {
    fn quoted(s: &str) -> Option<(&str, &str)> {
        let s = s.trim_start();
        let rest = s.strip_prefix('\'')?;
        let end = rest.find('\'')?;
        let value = &rest[..end];
        assert!(!value.contains('\\'), "보충 표 값에 이스케이프 — 이 대조기가 읽지 못함: {value}");
        Some((value, &rest[end + 1..]))
    }
    // 비운 표(`Object.freeze({})`, T-A1b)에는 여는 꼴이 없다 → 항목 0
    let Some(start) = src.find("global.PC.wsStrings = {") else { return Vec::new() };
    let body = &src[start..];
    let mut out = Vec::new();
    let mut rest = body;
    while let Some(i) = rest.find("\n    '") {
        rest = &rest[i + 1..];
        let Some((key, after)) = quoted(rest) else { continue };
        let Some(after) = after.trim_start().strip_prefix(':') else { continue };
        let Some(after) = after.trim_start().strip_prefix('[') else { continue };
        let (ko, after) = quoted(after).expect("한국어 칸");
        let after = after.trim_start().strip_prefix(',').expect("쉼표");
        let (en, after) = quoted(after).expect("영어 칸");
        assert!(after.trim_start().starts_with(']'), "{key}: 두 칸 뒤 `]`");
        out.push((key.to_owned(), ko.to_owned(), en.to_owned()));
        rest = after;
    }
    out
}

#[test]
fn moved_dashboard_pairs_equal_the_core_table_letter_for_letter() {
    let moved: Vec<_> = table::dash_winset::ENTRIES.iter().chain(table::dash_memory::ENTRIES).collect();
    // 114 → 113: R13 T-F 가 세션 표의 빈 보조 행("내역: 없음")을 없애면서 쓰이지 않게 된 `memory.claude.no_children` 한 줄을 뺐다(죽은 줄 0 원칙)
    assert_eq!(moved.len(), 113, "T-A1a 가 옮긴 키 수(winset.ui·winset.cat 79 + memory.claude 34 — T-F 에서 1줄 뺌)");
    // R13 T-B3: 빈 보충 표 파일(ui/dashboard/winset-strings.js)은 격리했고 index.html·assets.rs 에서 뺐다 — 옛 이름으로 다시 생기면(새 문구를 거기에 넣으면) 실패시킨다.
    // 새 문구는 코어 `table/dash_*.rs` 에만 둔다(SPEC-R13 D-1). 옮긴 114키는 같은 글자로 코어 표에 있다.
    let path = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../ui/dashboard/winset-strings.js");
    assert!(!path.exists(), "winset-strings.js 는 R13 T-B3 에서 격리됨 — 새 키는 코어 표에(옛 보충 표를 되살리지 않는다)");
    let moved_keys: BTreeSet<&str> = moved.iter().map(|e| e.key).collect();
    assert_eq!(moved_keys.len(), 113, "옮긴 113키가 모두 다른 키");
    // 음성 대조군: 한 글자 바꾼 보충 표는 대조에 걸린다(보충 표를 비웠으므로 옛 모양의 작은 예시로 대조기 자체를 확인)
    let lk = moved.iter().find(|e| e.en.contains('…') && !e.ko.contains('\'') && !e.en.contains('\'') && !e.ko.contains('\\') && !e.en.contains('\\')).expect("말줄임표가 든 옮긴 키");
    let tampered = format!("global.PC.wsStrings = {{\n    '{}': ['{}', '{}'],\n}};\n", lk.key, lk.ko, lk.en.replacen('…', "...", 1));
    let bad = parse_js_pairs(&tampered);
    assert!(
        bad.iter().any(|(k, _, en)| i18n::lookup(k).is_some_and(|e| e.en != en)),
        "글자를 바꾼 보충 표를 대조가 잡아야 함"
    );
}

/// R13 T-B4a: 묶음 파일의 줄을 이름 붙은 상수(`pub const X: Text = t(…)`)로도 쓴다(코어 모듈이 `X.ko`·`X.key` 로 가리킴).
/// 상수로 적고 그 묶음의 `ENTRIES` 에 넣지 않으면 검사 도구는 읽는데 앱은 모르는 줄이 생긴다 — 소스의 `t(` 호출 수 = 표의 줄 수로 막는다.
#[test]
fn every_t_call_in_the_table_folder_is_a_registered_entry() {
    let mut calls = 0usize;
    for name in group_files() {
        let src = std::fs::read_to_string(table_dir().join(format!("{name}.rs"))).expect("묶음 파일");
        // 주석 줄은 빼고, `t(` 바로 뒤(공백·줄바꿈 뒤 포함)에 키 문자열이 오는 호출만 센다
        let code: String = src.lines().filter(|l| !l.trim_start().starts_with("//")).collect::<Vec<_>>().join("\n");
        let bytes = code.as_bytes();
        let mut i = 0;
        while let Some(off) = code[i..].find("t(") {
            let at = i + off;
            let prev_ok = at == 0 || !(bytes[at - 1].is_ascii_alphanumeric() || bytes[at - 1] == b'_' || bytes[at - 1] == b'.');
            let rest = code[at + 2..].trim_start();
            if prev_ok && rest.starts_with('"') {
                calls += 1;
            }
            i = at + 2;
        }
    }
    assert_eq!(calls, i18n::entries().count(), "표 폴더의 t(…) 호출 수 = GROUPS 의 줄 수(이름 붙은 상수를 ENTRIES 에 넣었는가)");
}
