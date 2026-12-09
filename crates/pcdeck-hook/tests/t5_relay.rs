//! R4-T5 중계기 시험 — AC-66 ①②(모든 이벤트 × 오류 주입 조합 → 종료 코드 0·표준 출력·오류 0바이트), AC-66 ③④ 결과물 쪽
//! (중계기 바이너리에 결정 출력 문자열·키 입력 API 가져오기 0 + 음성 대조군), AC-20 중계기 쪽(비밀 자리의 카나리·토큰 모양
//! 문자열이 수신기에 도달한 신호에 0).
//!
//! 엄격한 시간(오류 주입 → 800 ms 이내)은 부하가 섞이는 `cargo test` 병렬 실행이 아니라 `t5_latency.rs`(#[ignore], release
//! 결과물, 단독 실행)가 잰다. 여기서는 "끝난다"(2.5초 안 — 800 ms 자체 상한 + 생성·병렬 부하 여유)만 본다.

mod t5_common;

use pcdeck_core::claude::receiver::{self, Reject, client};
use pcdeck_core::claude::token;
use std::collections::BTreeMap;
use std::time::Duration;
use t5_common::*;

const SESSION: &str = "5f2d1c9e-t5t5-4a4a-9b9b-000000000005";

fn body(event: &str, c: &Canaries) -> Vec<u8> {
    let extra = match event {
        "SessionStart" => ",\"source\":\"startup\"",
        "SessionEnd" => ",\"reason\":\"other\"",
        "Notification" => ",\"notification_type\":\"permission_prompt\"",
        _ => "",
    };
    hook_json(event, SESSION, r"C:\fake\work\t5-proj", c, extra)
}

fn oversized(event: &str, c: &Canaries) -> Vec<u8> {
    let mut big = body(event, c);
    big.truncate(big.len() - 1);
    big.extend_from_slice(b",\"pad\":\"");
    big.resize(16 * 1024 * 1024 + 64, b'a');
    big.extend_from_slice(b"\"}");
    big
}

#[test]
fn ac66_fault_matrix_every_event_silent_zero() {
    let c = Canaries::new();
    let (live_home, live_r, live_c) = live("t5-live", |_| {});
    // 토큰 없는 설치 → 살아 있는 수신기 이름을 가리킴
    let no_token = fresh("t5-notoken");
    std::fs::create_dir_all(receiver::run_dir(&no_token)).unwrap();
    receiver::write_pipe_name(&receiver::run_dir(&no_token), live_r.pipe_name()).unwrap();
    // 자기 토큰을 가진 다른 설치 → 같은 수신기(401 거부)
    let foreign = fresh("t5-foreign");
    std::fs::create_dir_all(receiver::run_dir(&foreign)).unwrap();
    token::load_or_create(&receiver::run_dir(&foreign)).unwrap();
    receiver::write_pipe_name(&receiver::run_dir(&foreign), live_r.pipe_name()).unwrap();
    // 서버 없음(연결 정보 없음) · 이름 남음(멈춘 수신기)
    let none = fresh("t5-none");
    let (stale, stale_r, _sc) = live("t5-stale", |_| {});
    stale_r.stop();
    // 토큰 파일이 깨짐(DPAPI 로 풀리지 않음)
    let bad_token = fresh("t5-badtoken");
    std::fs::create_dir_all(receiver::run_dir(&bad_token)).unwrap();
    std::fs::write(token::token_path(&receiver::run_dir(&bad_token)), b"not a dpapi blob").unwrap();
    receiver::write_pipe_name(&receiver::run_dir(&bad_token), live_r.pipe_name()).unwrap();

    let mut worst: BTreeMap<&str, f64> = BTreeMap::new();
    let mut runs = 0;
    for ev in EVENTS {
        let args = ["--event", ev];
        let other = if ev == "Stop" { "SessionEnd" } else { "Stop" };
        let cases: Vec<(&str, Vec<&str>, Option<&std::path::Path>, Stdin, Vec<(&str, &str)>)> = vec![
            ("정상(카나리)", args.to_vec(), Some(live_home.as_path()), Stdin::Bytes(body(ev, &c)), vec![]),
            ("이벤트 이름 불일치", vec!["--event", other], Some(live_home.as_path()), Stdin::Bytes(body(ev, &c)), vec![]),
            ("깨진 JSON", args.to_vec(), Some(live_home.as_path()), Stdin::Bytes(b"{\"hook_event_name\":".to_vec()), vec![]),
            ("빈 입력", args.to_vec(), Some(live_home.as_path()), Stdin::Bytes(Vec::new()), vec![]),
            ("UTF-8 아님", args.to_vec(), Some(live_home.as_path()), Stdin::Bytes(vec![0xff, 0xfe, 0x00, 0xc3, 0x28, b'{']), vec![]),
            ("깊은 중첩", args.to_vec(), Some(live_home.as_path()), Stdin::Bytes(vec![b'['; 300_000]), vec![]),
            ("16 MiB 초과", args.to_vec(), Some(live_home.as_path()), Stdin::Bytes(oversized(ev, &c)), vec![]),
            ("홈 없음", args.to_vec(), None, Stdin::Bytes(body(ev, &c)), vec![]),
            ("서버 없음", args.to_vec(), Some(none.as_path()), Stdin::Bytes(body(ev, &c)), vec![]),
            ("이름 남음", args.to_vec(), Some(stale.as_path()), Stdin::Bytes(body(ev, &c)), vec![]),
            ("토큰 파일 없음", args.to_vec(), Some(no_token.as_path()), Stdin::Bytes(body(ev, &c)), vec![]),
            ("토큰 파일 깨짐", args.to_vec(), Some(bad_token.as_path()), Stdin::Bytes(body(ev, &c)), vec![]),
            ("남의 토큰", args.to_vec(), Some(foreign.as_path()), Stdin::Bytes(body(ev, &c)), vec![]),
            ("패닉 주입", args.to_vec(), Some(live_home.as_path()), Stdin::Bytes(body(ev, &c)), vec![("PCDECK_HOOK_FAULT", "panic")]),
            ("입력이 닫히지 않음", args.to_vec(), Some(live_home.as_path()), Stdin::HoldOpen, vec![]),
            ("인자 여분", vec!["--event", ev, "--x"], Some(live_home.as_path()), Stdin::Bytes(body(ev, &c)), vec![]),
        ];
        for (what, a, home, input, env) in cases {
            let o = run_hook(&a, home, input, &env);
            runs += 1;
            assert!(o.silent_zero(), "{ev} {what}: 종료 코드 {:?} · 출력 {}+{} 바이트", o.code, o.out_bytes, o.err_bytes);
            assert!(o.took < Duration::from_millis(2_500), "{ev} {what}: {:?}", o.took);
            let w = worst.entry(what).or_insert(0.0);
            *w = w.max(o.ms());
            // 초당 50건 제한 아래로(정상 전달이 속도 제한에 걸리지 않게)
            std::thread::sleep(Duration::from_millis(25));
        }
    }
    // 바쁨(인스턴스 1개를 붙잡음)은 이벤트마다 한 번
    let (busy_home, busy_r, busy_c) = live("t5-busy", |cfg| {
        cfg.instances = 1;
        cfg.read_deadline_ms = 60_000;
    });
    let hold = client::connect(busy_r.pipe_name()).unwrap();
    for ev in EVENTS {
        let o = run_hook(&["--event", ev], Some(&busy_home), Stdin::Bytes(body(ev, &c)), &[]);
        runs += 1;
        assert!(o.silent_zero(), "{ev} 바쁨: {o:?}");
        let w = worst.entry("바쁨").or_insert(0.0);
        *w = w.max(o.ms());
    }
    drop(hold);
    std::thread::sleep(Duration::from_millis(100));
    busy_r.stop();
    assert!(busy_c.0.lock().unwrap().iter().all(|g| !matches!(g, Got::Accepted(_))), "바쁨이면 버린다");

    let got = live_c.settle(16, Duration::from_secs(5));
    live_r.stop();
    for (what, ms) in &worst {
        println!("t5-fault worst {what}: {ms:.1} ms");
    }
    println!("t5-fault runs={runs}");
    // 수신기가 받은 것: 정상 8건 수락 + 남의 토큰 8건 거부(BadToken). 그 밖(불일치·깨짐·토큰 없음·토큰 깨짐·패닉·닫히지 않음)은 0건.
    let accepted: Vec<_> = got.iter().filter_map(|g| if let Got::Accepted(s) = g { Some(s) } else { None }).collect();
    let rejected: Vec<_> = got.iter().filter_map(|g| if let Got::Rejected(r) = g { Some(*r) } else { None }).collect();
    assert_eq!(accepted.len(), 8, "정상 8건만 수락: {got:?}");
    assert!(rejected.iter().all(|r| *r == Reject::BadToken) && rejected.len() == 8, "남의 토큰 8건 거부: {rejected:?}");
    let mut events: Vec<&str> = accepted.iter().map(|s| s.event.as_str()).collect();
    events.sort_unstable();
    let mut want = EVENTS.to_vec();
    want.sort_unstable();
    assert_eq!(events, want, "8개 이벤트 모두 한 번씩");
    // AC-20 중계기 쪽: 도달한 신호에 카나리·토큰 모양 문자열 0, 경로 조각 0
    for s in &accepted {
        let shown = format!("{s:?}");
        assert!(c.found_in(shown.as_bytes()).is_empty(), "{}: 신호에 카나리", s.event.as_str());
        assert!(!shown.contains("fake\\\\work") && !shown.contains("jsonl"), "{}: 전체 경로·대화 기록 경로 0", s.event.as_str());
        assert_eq!(s.cwd_label.as_deref(), Some("t5-proj"));
    }
}

/// 바이너리에서 찾을 낱말(결정 출력·키 입력·창 메시지 보내기). 중계기는 창이 없으므로 메시지 보내기 가져오기도 0 이어야 한다.
const BINARY_NEEDLES: &[&str] = &[
    "permissionDecision",
    "\"decision\"",
    "hookSpecificOutput",
    "\"continue\"",
    "decision",
    "SendInput",
    "keybd_event",
    "mouse_event",
    "PostMessageW",
    "SendMessageW",
    "PostThreadMessageW",
];

fn binary_hits(bytes: &[u8]) -> Vec<&'static str> {
    BINARY_NEEDLES.iter().copied().filter(|n| contains(bytes, n.as_bytes())).collect()
}

#[test]
fn ac66_relay_binary_has_no_decision_or_input_strings() {
    let exe = std::path::PathBuf::from(env!("CARGO_BIN_EXE_pcdeck-hook"));
    let bytes = std::fs::read(&exe).unwrap();
    assert!(bytes.len() > 50_000, "결과물 읽음 {}", bytes.len());
    // 양성 대조: 실제로 가져오는 API 이름은 보인다(검색이 가져오기 표를 본다)
    assert!(contains(&bytes, b"CreateFileW") && contains(&bytes, b"WriteFile"), "가져오기 이름 양성 대조");
    let hits = binary_hits(&bytes);
    assert!(hits.is_empty(), "중계기 결과물에 {hits:?}");
    // 음성 대조군: 낱말 하나씩 넣은 사본이 걸린다
    for n in BINARY_NEEDLES {
        let mut copy = bytes.clone();
        let at = copy.len() / 2;
        copy.splice(at..at, n.as_bytes().iter().copied());
        assert!(binary_hits(&copy).contains(n), "대조군 {n}");
    }
}
