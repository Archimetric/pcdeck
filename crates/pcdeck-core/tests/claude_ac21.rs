//! AC-21 (F-04.6 `.key` 를 열지 않음) 정적 검사 보강 — R4-T5.
//!
//! 코어 `claude/**` 의 열기 지점 1곳 검사는 `claude_sessions.rs::single_open_point_static_check`(T1·T5a)가 한다. 이 시험은 그 밖에서
//! Claude 홈·세션 폴더를 만지는 소스 — 본체의 `claude_ui/**`(칩·카드·폴링·Claude 홈 결정), 대시보드 `claude_job.rs`, 중계기
//! `crates/pcdeck-hook/src/**` — 의 **제품 코드**(`#[cfg(test)]` 앞)에 파일 열기·읽기·쓰기·폴더 목록 호출이 0 인지 본다. 세션 폴더를
//! 여는 길이 코어 `sessions::open_limited` 하나뿐이어야 `.key` 가 열리지 않는다는 약속이 성립한다.
//! 음성 대조군: 각 파일 묶음에 열기 호출을 하나 넣으면 걸린다.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

fn repo() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).parent().unwrap().parent().unwrap().to_path_buf()
}

fn read_tree(dir: &Path, out: &mut BTreeMap<String, String>) {
    let base = repo();
    if dir.is_file() {
        let rel = dir.strip_prefix(&base).unwrap().to_string_lossy().replace('\\', "/");
        out.insert(rel, std::fs::read_to_string(dir).unwrap());
        return;
    }
    for e in std::fs::read_dir(dir).unwrap() {
        let p = e.unwrap().path();
        if p.is_dir() {
            read_tree(&p, out);
        } else if p.extension().is_some_and(|x| x == "rs") {
            let rel = p.strip_prefix(&base).unwrap().to_string_lossy().replace('\\', "/");
            out.insert(rel, std::fs::read_to_string(&p).unwrap());
        }
    }
}

const OPEN_PATTERNS: &[&str] = &[
    "File::open",
    "File::create",
    "OpenOptions",
    "fs::read(",
    "fs::read_to_string",
    "read_to_string(",
    "fs::write(",
    "read_dir(",
    "CreateFile",
    // 이동·복사 계열은 저장소 전체를 보는 정리 경로 검사기(tools/check_cleanup_paths.py ②)의 몫 — 여기에 이름을 적으면 그 검사기가
    // 시험 코드의 문자열로 걸린다.
    "NtCreateFile",
    "OpenFile",
];

fn product_code(text: &str) -> String {
    let head = text.split("#[cfg(test)]").next().unwrap_or("");
    head.lines()
        .filter(|l| !l.trim_start().starts_with("//") && !l.trim_start().starts_with("use "))
        .map(|l| l.split(" // ").next().unwrap_or(""))
        .collect::<Vec<_>>()
        .join("\n")
}

fn scan(files: &BTreeMap<String, String>) -> Vec<(String, &'static str)> {
    let mut hits = Vec::new();
    for (name, text) in files {
        let code = product_code(text);
        for p in OPEN_PATTERNS {
            if code.contains(p) {
                hits.push((name.clone(), *p));
            }
        }
    }
    hits
}

fn scope() -> BTreeMap<String, String> {
    let mut out = BTreeMap::new();
    read_tree(&repo().join("crates/pcdeck/src/claude_ui"), &mut out);
    read_tree(&repo().join("crates/pcdeck/src/dashboard/claude_job.rs"), &mut out);
    read_tree(&repo().join("crates/pcdeck-hook/src"), &mut out);
    out
}

#[test]
fn ac21_no_file_open_outside_core_session_reader() {
    let files = scope();
    assert!(files.keys().any(|k| k.ends_with("claude_ui/poller.rs")), "{:?}", files.keys());
    assert!(files.keys().any(|k| k.ends_with("claude_job.rs")));
    assert!(files.keys().any(|k| k.starts_with("crates/pcdeck-hook/src/")));
    assert!(files.len() >= 8, "파일 {}개", files.len());
    let hits = scan(&files);
    assert!(hits.is_empty(), "Claude 홈·세션 폴더를 만지는 본체·중계기 제품 코드에 열기 호출: {hits:?}");
    // 폴링은 코어 sessions 를 부른다(열기 지점 1곳 경유) — 양성 대조
    let poller = product_code(&files[files.keys().find(|k| k.ends_with("claude_ui/poller.rs")).unwrap()]);
    assert!(poller.contains("sessions::"), "폴링이 코어 sessions 모듈을 쓴다");
}

#[test]
fn ac21_negative_controls_are_caught() {
    let base = scope();
    for key in base.keys().cloned().collect::<Vec<_>>() {
        if !(key.ends_with("poller.rs") || key.ends_with("claude_job.rs") || key.ends_with("pcdeck-hook/src/main.rs")) {
            continue;
        }
        let mut f = base.clone();
        let t = f.get_mut(&key).unwrap();
        let at = t.find("#[cfg(test)]").unwrap_or(t.len());
        t.insert_str(at, "\nfn sneaky(p: &std::path::Path) { let _ = std::fs::read(p.join(\"4242.key\")); }\n");
        assert!(scan(&f).iter().any(|(k, _)| *k == key), "{key} 에 넣은 열기 호출이 걸려야 함");
    }
    // 시험 모듈 안은 면제
    let mut f = BTreeMap::new();
    f.insert("x.rs".to_owned(), "fn a() {}\n#[cfg(test)]\nmod t { fn b() { std::fs::read(\"x\").unwrap(); } }\n".to_owned());
    assert!(scan(&f).is_empty());
}
