//! 허구 고정 입력(R12-T8 양성 대조군) — 범위 안 앱 파일: 주석 안 ShellExecuteW·CreateProcessW 는 보지 않는다.
/* 블록 주석 안 WinVerifyTrust 와 /* 겹친 주석 안 RunEx */ 도 주석이다 */
fn link() {
    let u = "https://example.invalid/a"; let n = 1; // LookupAccountNameW 는 쓰지 않는다
    let c = '"'; let s = "\"//"; let t = 2; // DeleteFolder 없음
    let q = '\''; let r = r#"a // b"#; let lt: &'static str = "x"; // RunEx 없음
}
