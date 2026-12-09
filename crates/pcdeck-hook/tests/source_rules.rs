//! 중계기 소스·결과물 규칙 (MASTERPLAN-R4 §0 "Claude Code 를 막지 않음", D-10 AC-66 ①②④ 의 소스 쪽).
//!
//! clippy 가 이 PC 에 없어 `#![deny(clippy::unwrap_used, …)]` 는 문서 역할만 한다 → 같은 약속을 이 시험이 문자열 검사로
//! 잠근다. 검사 범위 = `crates/pcdeck-hook/src/*.rs` 의 `#[cfg(test)]` 줄 **앞부분**(시험 모듈 제외), 주석 줄 제외.
//! 음성 대조군: 금지 낱말을 하나씩 넣은 가짜 소스가 모두 걸리는지 같은 함수로 확인한다.

use std::path::PathBuf;

/// (이름, 찾을 글자) — 패닉·출력·0 이 아닌 종료·결정 출력·키 입력 보내기.
const FORBIDDEN: &[(&str, &str)] = &[
    ("unwrap", ".unwrap()"),
    ("expect", ".expect("),
    ("panic!", "panic!("),
    ("unreachable!", "unreachable!("),
    ("todo!", "todo!("),
    ("unimplemented!", "unimplemented!("),
    ("print!", "print!("),
    ("println!", "println!("),
    ("eprint!", "eprint!("),
    ("eprintln!", "eprintln!("),
    ("dbg!", "dbg!("),
    ("write to stdout", "stdout()"),
    ("write to stderr", "stderr()"),
    ("exit non-zero", "exit(1"),
    ("exit 2", "exit(2"),
    ("ExitProcess", "ExitProcess"),
    ("decision field", "\"decision\""),
    ("permission decision", "permissionDecision"),
    ("continue field", "\"continue\""),
    ("hook output", "hookSpecificOutput"),
    ("SendInput", "SendInput"),
    ("keybd_event", "keybd_event"),
    ("WM_CHAR", "WM_CHAR"),
    ("WM_KEYDOWN", "WM_KEYDOWN"),
];

fn src_dir() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("src")
}

/// 제품 부분(시험 모듈 앞)의 주석 아닌 줄에서 금지 낱말을 찾는다. 반환 = (줄 번호, 이름).
fn scan(text: &str) -> Vec<(usize, &'static str)> {
    let mut hits = Vec::new();
    for (i, line) in text.lines().enumerate() {
        let t = line.trim_start();
        if t.starts_with("#[cfg(test)]") {
            break;
        }
        if t.starts_with("//") {
            continue;
        }
        let code = t.split("//").next().unwrap_or("");
        for (name, pat) in FORBIDDEN {
            if code.contains(pat) {
                hits.push((i + 1, *name));
            }
        }
    }
    hits
}

#[test]
fn hook_sources_have_no_forbidden_calls() {
    let mut files = 0;
    for e in std::fs::read_dir(src_dir()).unwrap() {
        let p = e.unwrap().path();
        if p.extension().is_some_and(|x| x == "rs") {
            files += 1;
            let text = std::fs::read_to_string(&p).unwrap();
            let hits = scan(&text);
            assert!(hits.is_empty(), "{}: {hits:?}", p.display());
            // 모든 끝은 finish() 하나 — exit 호출은 exit(0) 1곳뿐
            let exits = text.matches("std::process::exit(").count();
            let zero = text.matches("std::process::exit(0)").count();
            assert_eq!(exits, zero, "{}: exit 는 0 만", p.display());
        }
    }
    assert!(files >= 3, "main.rs·extract.rs·input.rs");
    let main = std::fs::read_to_string(src_dir().join("main.rs")).unwrap();
    assert_eq!(main.matches("std::process::exit(0)").count(), 1, "끝은 finish() 한 곳");
    assert!(main.contains("std::panic::set_hook(Box::new(|_| finish()))"), "패닉 처리기 교체");
    assert!(main.contains("DEADLINE_MS: u64 = 800"), "800 ms 상한");
}

#[test]
fn negative_controls_are_caught() {
    for (name, pat) in FORBIDDEN {
        let fake = format!("fn f() {{\n    let x = {pat};\n}}\n");
        let hits = scan(&fake);
        assert!(hits.iter().any(|(_, n)| n == name), "대조군 {name} 이 걸려야 함");
    }
    // 주석·시험 모듈 안은 보지 않는다
    assert!(scan("// .unwrap()\n#[cfg(test)]\nmod t { fn a() { x.unwrap(); } }\n").is_empty());
}

#[test]
fn built_binary_has_no_decision_output_strings() {
    let exe = PathBuf::from(env!("CARGO_BIN_EXE_pcdeck-hook"));
    let bytes = std::fs::read(&exe).unwrap();
    for needle in [&b"permissionDecision"[..], b"hookSpecificOutput"] {
        assert!(!bytes.windows(needle.len()).any(|w| w == needle), "{}", String::from_utf8_lossy(needle));
    }
}
