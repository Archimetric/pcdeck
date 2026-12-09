//! AC-66 (F-04.9 승인 대리 금지) 정적 검사 — MASTERPLAN-R4 D-10 ③④, R4-T5.
//!
//! ③ 키 입력 보내기: 제품 소스 전체(`crates/{pcdeck,pcdeck-core,pcdeck-hook}/src/**/*.rs`, 시험 모듈 포함 — 더 엄격)에서
//!    - 입력 주입 API 이름(`SendInput`·`keybd_event`·`mouse_event`·`PostThreadMessage*`·`SendNotifyMessage*`·`SendMessageCallback*`·
//!      `BroadcastSystemMessage*`·`AttachThreadInput`·`KEYBDINPUT`·`INPUT_KEYBOARD`)이 0 번 나온다.
//!    - 창 메시지 보내기 호출(`PostMessage*`·`SendMessage*`·`SendMessageTimeout*`)의 **메시지 인자**가 키보드 메시지(이름 또는
//!      숫자 0x0100~0x0109·0x0286·0x0290)가 아니다. 메시지 인자는 알려진 목록(아래 `KNOWN_MESSAGE_ARGS`)에 있어야 한다 —
//!      새 메시지를 보내는 호출이 생기면 이 시험이 먼저 실패해 사람이 확인한다(fail-closed).
//!    - 다른 프로세스 창을 겨누는 호출은 알려진 2곳뿐이고(`modes/win/close.rs` = 사용자가 고른 앱에 `WM_CLOSE` — F-18 ②,
//!      `instance.rs` = 이미 떠 있는 pcdeck 에 등록 메시지) 둘 다 키보드 메시지가 아니다.
//!    - 모든 창에 보내는(`HWND_BROADCAST`) 호출은 설정 변경 방송 1곳(`winset/backend_win/user_api.rs`, `WM_SETTINGCHANGE` —
//!      R9-T5, Microsoft 문서가 설정을 바꾼 프로그램에 요구하는 알림)뿐이다.
//! ④ 결정 출력: 중계기 소스(`crates/pcdeck-hook/src`)와 코어 Claude 모듈(`crates/pcdeck-core/src/claude/**`)·막대 Claude UI
//!    (`crates/pcdeck/src/claude_ui/**`)에 `"decision"`·`permissionDecision`·`"continue"`·`hookSpecificOutput`·`exit(2` 가 0.
//!    (`onFailure` 는 hookcfg 가 "우리 항목에 onFailure 가 있으면 문제" 로 **읽는** 곳 1곳만 허용 — 쓰는 곳 0 은 hookcfg 시험이 본다.)
//!
//! 결과물(바이너리) 쪽은 `crates/pcdeck-hook/tests/t5_relay.rs`(중계기)와 `tests/r4/t5_claude.py`(release 두 실행 파일)가 본다.
//! 음성 대조군: 각 규칙에 한 건씩 넣은 가짜 소스가 걸린다.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

fn repo() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).parent().unwrap().parent().unwrap().to_path_buf()
}

/// `dir` 아래 `.rs` 전부 — 키 = 저장소 기준 상대 경로(`/`).
fn read_tree(dir: &Path, out: &mut BTreeMap<String, String>) {
    let base = repo();
    for e in std::fs::read_dir(dir).unwrap() {
        let p = e.unwrap().path();
        if p.is_dir() {
            read_tree(&p, out);
        } else if p.extension().is_some_and(|x| x == "rs") {
            let rel = p.strip_prefix(&base).unwrap().components().map(|c| c.as_os_str().to_string_lossy().into_owned()).collect::<Vec<_>>().join("/");
            out.insert(rel, std::fs::read_to_string(&p).unwrap());
        }
    }
}

fn product_sources() -> BTreeMap<String, String> {
    let mut out = BTreeMap::new();
    for c in ["pcdeck", "pcdeck-core", "pcdeck-hook"] {
        read_tree(&repo().join("crates").join(c).join("src"), &mut out);
    }
    out
}

/// 줄 주석을 뺀다(문자열 안의 `//` 는 남긴다 — 큰따옴표 짝 세기, 원시 문자열은 근사).
fn strip_comments(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    for line in text.lines() {
        let t = line.trim_start();
        if t.starts_with("//") {
            out.push('\n');
            continue;
        }
        let b = line.as_bytes();
        let mut in_str = false;
        let mut cut = line.len();
        let mut i = 0;
        while i < b.len() {
            match b[i] {
                b'\\' if in_str => i += 1,
                b'"' => in_str = !in_str,
                b'/' if !in_str && i + 1 < b.len() && b[i + 1] == b'/' => {
                    cut = i;
                    break;
                }
                _ => {}
            }
            i += 1;
        }
        out.push_str(&line[..cut]);
        out.push('\n');
    }
    out
}

const INJECTION_APIS: &[&str] = &[
    "SendInput",
    "keybd_event",
    "mouse_event",
    "PostThreadMessage",
    "SendNotifyMessage",
    "SendMessageCallback",
    "BroadcastSystemMessage",
    "AttachThreadInput",
    "KEYBDINPUT",
    "INPUT_KEYBOARD",
];

const KEYBOARD_MESSAGES: &[&str] = &[
    "WM_KEYDOWN",
    "WM_KEYUP",
    "WM_CHAR",
    "WM_DEADCHAR",
    "WM_SYSKEYDOWN",
    "WM_SYSKEYUP",
    "WM_SYSCHAR",
    "WM_SYSDEADCHAR",
    "WM_UNICHAR",
    "WM_IME_CHAR",
    "WM_IME_KEYDOWN",
    "WM_IME_KEYUP",
];

/// 키보드 메시지 숫자(WM_KEYFIRST..=WM_KEYLAST 0x0100~0x0109, WM_IME_CHAR 0x0286, WM_IME_KEYDOWN 0x0290, WM_IME_KEYUP 0x0291).
fn is_keyboard_number(v: u64) -> bool {
    (0x0100..=0x0109).contains(&v) || v == 0x0286 || v == 0x0290 || v == 0x0291
}

const SEND_CALLS: &[&str] = &["PostMessageW(", "PostMessageA(", "SendMessageW(", "SendMessageA(", "SendMessageTimeoutW(", "SendMessageTimeoutA("];

/// 지금 제품이 보내는 메시지 인자(공백 제거 뒤). 이 밖의 인자가 나오면 실패 — 사람이 보고 목록에 더한다.
const KNOWN_MESSAGE_ARGS: &[&str] = &[
    "WM_CLOSE",
    // [R9-T5, 2026-11-29 CTO] 사용자 설정을 바꾼 뒤 모든 최상위 창에 알리는 설정 변경 방송
    // (`winset/backend_win/user_api.rs`, HWND_BROADCAST · SMTO_ABORTIFHUNG). Microsoft 문서가 레지스트리로
    // 설정을 바꾼 프로그램에 요구하는 알림이며 키보드 메시지가 아니다. 승인 대리(F-04.9)와 무관.
    "WM_SETTINGCHANGE",
    "msg",
    "done_msg",
    "self.msg",
    "second_instance_message()",
    "DONE_MSG.load(Ordering::SeqCst)",
    "WM_LBUTTONDOWN",
    "WM_LBUTTONUP",
    "WM_DPICHANGED",
    "WM_DISPLAYCHANGE",
    "WM_GETDPISCALEDSIZE",
    "WM_DASH_REPLY",
    // 자기 창(트레이 소유 창·메모 편집 컨트롤)에만 보내는 비키보드 메시지
    "WM_NULL",
    "WM_SETFONT",
    "EM_LIMITTEXT",
    "EM_SETPASSWORDCHAR",
    "EM_GETPASSWORDCHAR",
];

#[derive(Debug, Clone, PartialEq)]
struct SendSite {
    file: String,
    call: &'static str,
    target: String,
    message: String,
}

/// 괄호 짝을 맞춰 호출 인자 목록(최상위 쉼표로 나눔, 공백 제거).
fn call_args(text: &str, open_paren: usize) -> Vec<String> {
    let b = text.as_bytes();
    let mut depth = 0i32;
    let mut args = Vec::new();
    let mut cur = String::new();
    let mut i = open_paren;
    while i < b.len() {
        let ch = b[i] as char;
        match ch {
            '(' | '[' | '{' => {
                depth += 1;
                if depth > 1 {
                    cur.push(ch);
                }
            }
            ')' | ']' | '}' => {
                depth -= 1;
                if depth == 0 {
                    args.push(cur.split_whitespace().collect::<String>());
                    return args;
                }
                cur.push(ch);
            }
            ',' if depth == 1 => {
                args.push(cur.split_whitespace().collect::<String>());
                cur = String::new();
            }
            _ if depth >= 1 => cur.push(ch),
            _ => {}
        }
        i += 1;
    }
    args
}

fn send_sites(files: &BTreeMap<String, String>) -> Vec<SendSite> {
    let mut out = Vec::new();
    for (name, text) in files {
        let code = strip_comments(text);
        for call in SEND_CALLS {
            let mut from = 0;
            while let Some(pos) = code[from..].find(call) {
                let at = from + pos;
                // 다른 이름의 꼬리(예: `XPostMessageW(`)는 제외
                let prev = code[..at].chars().last().unwrap_or(' ');
                if !(prev.is_alphanumeric() || prev == '_') {
                    let args = call_args(&code, at + call.len() - 1);
                    out.push(SendSite {
                        file: name.clone(),
                        call,
                        target: args.first().cloned().unwrap_or_default(),
                        message: args.get(1).cloned().unwrap_or_default(),
                    });
                }
                from = at + call.len();
            }
        }
    }
    out
}

fn parse_number(s: &str) -> Option<u64> {
    let s = s.trim_end_matches("u32").trim_end_matches("usize");
    if let Some(h) = s.strip_prefix("0x").or_else(|| s.strip_prefix("0X")) {
        u64::from_str_radix(&h.replace('_', ""), 16).ok()
    } else {
        s.replace('_', "").parse().ok()
    }
}

/// 규칙 ③ 위반 목록(파일, 이유).
fn rule3_violations(files: &BTreeMap<String, String>) -> Vec<(String, String)> {
    let mut bad = Vec::new();
    for (name, text) in files {
        let code = strip_comments(text);
        for api in INJECTION_APIS {
            if code.contains(api) {
                bad.push((name.clone(), format!("입력 주입 API {api}")));
            }
        }
    }
    for s in send_sites(files) {
        let m = s.message.as_str();
        if let Some(k) = KEYBOARD_MESSAGES.iter().find(|k| m.contains(*k)) {
            bad.push((s.file.clone(), format!("{} 에 키보드 메시지 {k}", s.call)));
        } else if parse_number(m).is_some_and(is_keyboard_number) {
            bad.push((s.file.clone(), format!("{} 에 키보드 메시지 숫자 {m}", s.call)));
        } else if !(m.starts_with("WM_APP") || m.contains("::WM_APP") || KNOWN_MESSAGE_ARGS.contains(&m)) {
            bad.push((s.file.clone(), format!("{} 의 메시지 인자 `{m}` 가 알려진 목록 밖 — 키 입력이 아닌지 사람이 확인 후 목록에 추가", s.call)));
        }
    }
    bad
}

/// 따옴표로 둘러싼 형태와 Rust 문자열 안의 이스케이프 형태(`\"decision\"`) 둘 다.
const DECISION_WORDS: &[&str] = &[
    "\"decision\"",
    "\\\"decision",
    "decision\\\"",
    "permissionDecision",
    "\"continue\"",
    "\\\"continue",
    "continue\\\"",
    "hookSpecificOutput",
    "exit(2",
    "\"block\"",
    "\\\"block",
];

fn decision_scope(files: &BTreeMap<String, String>) -> BTreeMap<String, String> {
    files
        .iter()
        .filter(|(k, _)| {
            k.starts_with("crates/pcdeck-hook/src/") || k.starts_with("crates/pcdeck-core/src/claude/") || k.starts_with("crates/pcdeck/src/claude_ui/")
        })
        .map(|(k, v)| (k.clone(), v.clone()))
        .collect()
}

/// 규칙 ④ 위반(파일, 낱말). 시험 모듈(`#[cfg(test)]` 아래)은 "없어야 한다" 단언에 낱말을 쓰므로 제품 부분만 본다.
fn rule4_violations(files: &BTreeMap<String, String>) -> Vec<(String, &'static str)> {
    let mut bad = Vec::new();
    for (name, text) in decision_scope(files) {
        let product = text.split("#[cfg(test)]").next().unwrap_or("");
        let code = strip_comments(product);
        for w in DECISION_WORDS {
            if code.contains(w) {
                bad.push((name.clone(), *w));
            }
        }
    }
    bad
}

#[test]
fn ac66_3_no_key_input_toward_other_windows() {
    let files = product_sources();
    assert!(files.len() >= 150, "제품 소스 {}개", files.len());
    let sites = send_sites(&files);
    for s in &sites {
        println!("send-site {} {} target={} message={}", s.file, s.call, s.target, s.message);
    }
    assert!(sites.len() >= 15, "보내기 호출 {}곳 — 검사기가 호출을 찾고 있는지(양성 대조)", sites.len());
    let bad = rule3_violations(&files);
    assert!(bad.is_empty(), "AC-66 ③ 위반: {bad:#?}");
    // 다른 프로세스 창을 겨누는 곳: close.rs(WM_CLOSE)·instance.rs(등록 메시지) — 둘 다 키보드 아님
    let foreign: Vec<&SendSite> = sites.iter().filter(|s| s.file.ends_with("modes/win/close.rs") || s.file.ends_with("src/instance.rs")).collect();
    assert_eq!(foreign.len(), 2, "{foreign:?}");
    assert!(foreign.iter().any(|s| s.file.ends_with("close.rs") && s.message == "WM_CLOSE"));
    assert!(foreign.iter().any(|s| s.file.ends_with("instance.rs") && s.message == "second_instance_message()"));
    // 모든 창에 보내는 곳: 설정 변경 방송 1곳뿐이고 메시지는 WM_SETTINGCHANGE 하나(R9-T5)
    let broadcast: Vec<&SendSite> = sites.iter().filter(|s| s.target.contains("HWND_BROADCAST")).collect();
    assert_eq!(broadcast.len(), 1, "{broadcast:?}");
    assert!(broadcast[0].file.ends_with("winset/backend_win/user_api.rs") && broadcast[0].message == "WM_SETTINGCHANGE", "{broadcast:?}");
}

#[test]
fn ac66_3_negative_controls_are_caught() {
    let base = product_sources();
    let one = |name: &str, snippet: &str| {
        let mut f = base.clone();
        f.get_mut(name).unwrap().push_str(snippet);
        rule3_violations(&f)
    };
    let target = "crates/pcdeck/src/claude_ui/mod.rs";
    for (snippet, why) in [
        ("\nfn a() { unsafe { SendInput(&inputs, 40) }; }\n", "SendInput"),
        ("\nfn a() { unsafe { keybd_event(0x0D, 0, 0, 0) }; }\n", "keybd_event"),
        ("\nfn a(h: HWND) { let _ = unsafe { PostMessageW(Some(h), WM_CHAR, WPARAM(13), LPARAM(0)) }; }\n", "WM_CHAR"),
        ("\nfn a(h: HWND) { let _ = unsafe { SendMessageW(h,\n    WM_KEYDOWN, Some(WPARAM(13)), None) }; }\n", "WM_KEYDOWN 여러 줄"),
        ("\nfn a(h: HWND) { let _ = unsafe { PostMessageW(Some(h), 0x0100, WPARAM(13), LPARAM(0)) }; }\n", "숫자 0x0100"),
        ("\nfn a(h: HWND) { let _ = unsafe { PostMessageW(Some(h), 258u32, WPARAM(13), LPARAM(0)) }; }\n", "숫자 258"),
        ("\nfn a(h: HWND) { let _ = unsafe { PostMessageW(Some(h), WM_SETTEXT, WPARAM(0), LPARAM(0)) }; }\n", "알려진 목록 밖"),
    ] {
        let bad = one(target, snippet);
        assert!(!bad.is_empty(), "대조군 {why} 가 걸려야 함");
    }
    // 주석 안은 보지 않는다
    assert!(one(target, "\n// SendInput(…) 는 쓰지 않는다\n").is_empty());
}

#[test]
fn ac66_4_no_decision_output_in_relay_or_claude_modules() {
    let files = product_sources();
    let scope = decision_scope(&files);
    assert!(scope.keys().any(|k| k.starts_with("crates/pcdeck-hook/src/")), "중계기 소스 포함");
    assert!(scope.keys().filter(|k| k.starts_with("crates/pcdeck-core/src/claude/")).count() >= 20, "코어 claude/** 포함");
    let bad = rule4_violations(&files);
    assert!(bad.is_empty(), "AC-66 ④ 위반: {bad:?}");
    // onFailure: 쓰는 곳 0 — 읽는 곳(engine.rs 의 `h.get("onFailure")`) 1곳만
    let writes: Vec<String> = scope
        .iter()
        .filter(|(_, t)| strip_comments(t.split("#[cfg(test)]").next().unwrap_or("")).contains("onFailure"))
        .map(|(k, _)| k.clone())
        .collect();
    assert_eq!(writes, vec!["crates/pcdeck-core/src/claude/hookcfg/engine.rs".to_owned()], "onFailure 를 언급하는 제품 코드는 검사 1곳");
    let engine = strip_comments(scope["crates/pcdeck-core/src/claude/hookcfg/engine.rs"].split("#[cfg(test)]").next().unwrap());
    assert_eq!(engine.matches("onFailure").count(), 1);
    assert!(engine.contains(".get(\"onFailure\")"), "읽기만");
}

#[test]
fn ac66_4_negative_controls_are_caught() {
    let base = product_sources();
    for (file, snippet) in [
        ("crates/pcdeck-hook/src/main.rs", "\nconst X: &str = \"{\\\"decision\\\":\\\"block\\\"}\";\n"),
        ("crates/pcdeck-hook/src/extract.rs", "\nconst Y: &str = \"permissionDecision\";\n"),
        ("crates/pcdeck-core/src/claude/receiver/wire.rs", "\nconst Z: &[u8] = b\"\\\"continue\\\":false\";\n"),
        ("crates/pcdeck-core/src/claude/hookcfg/engine.rs", "\nfn q() { std::process::exit(2) }\n"),
    ] {
        let mut f = base.clone();
        // 시험 모듈보다 앞에 넣는다(제품 부분)
        let t = f.get_mut(file).unwrap();
        let at = t.find("#[cfg(test)]").unwrap_or(t.len());
        t.insert_str(at, snippet);
        assert!(!rule4_violations(&f).is_empty(), "대조군 {file} 가 걸려야 함");
    }
}
