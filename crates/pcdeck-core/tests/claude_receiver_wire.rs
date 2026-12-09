//! R4-T2 수신기 메시지 형식·속도 제한·거부 집계 (순수 — 파이프·DB 없음).
//! 게이트 3 의 수신기 거부 종류 중 형식 쪽(토큰·크기·형식·알 수 없는 필드·이벤트 이름·판)과 속도·집계.

use pcdeck_core::claude::ingest::HookSignal;
use pcdeck_core::claude::receiver::wire::{self, ALLOWED_KEYS, MAX_MESSAGE, Reject};
use pcdeck_core::claude::receiver::{RateWindow, RejectTally};
use pcdeck_core::claude::state::HookEvent;
use pcdeck_core::claude::token::InstallToken;

fn sig() -> HookSignal {
    HookSignal {
        session_id: "0b5c-sess".into(),
        event: HookEvent::Notification,
        notification_type: Some("permission_prompt".into()),
        sub_agent: false,
        source: None,
        reason: None,
        cwd_label: Some("한글 폴더".into()),
        ts_ms: 1_700_000_000_000,
    }
}

fn text(v: &[u8]) -> String {
    String::from_utf8(v.to_vec()).unwrap()
}

#[test]
fn roundtrip_and_token_first() {
    let t = InstallToken::generate().unwrap();
    let msg = wire::encode(&t, &sig()).unwrap();
    assert!(msg.starts_with(b"{\"token\":\""));
    assert!(msg.len() <= MAX_MESSAGE);
    assert_eq!(wire::decode(&msg, &t).unwrap(), sig());
}

#[test]
fn allowed_keys_are_exactly_ten() {
    let mut keys = ALLOWED_KEYS.to_vec();
    keys.sort_unstable();
    assert_eq!(
        keys,
        ["cwd_label", "event", "notification_type", "reason", "session_id", "source", "sub_agent", "token", "ts_ms", "v"]
    );
    for forbidden in ["prompt", "tool_input", "tool_response", "last_assistant_message", "transcript_path", "message", "agent_id"] {
        assert!(!ALLOWED_KEYS.contains(&forbidden), "{forbidden}");
    }
}

#[test]
fn reject_matrix() {
    let t = InstallToken::generate().unwrap();
    let other = InstallToken::generate().unwrap();
    let good = text(&wire::encode(&t, &sig()).unwrap());
    let body = good.split_once(',').unwrap().1.to_owned(); // 토큰 뒤 나머지
    let with_token = |b: &str| {
        let mut v = Vec::new();
        v.extend_from_slice(b"{\"token\":\"");
        t.append_hex(&mut v);
        v.extend_from_slice(b"\",");
        v.extend_from_slice(b.as_bytes());
        v
    };
    // 토큰
    assert_eq!(wire::decode(good.as_bytes(), &other), Err(Reject::BadToken));
    assert_eq!(wire::decode(format!("{{{body}").as_bytes(), &t), Err(Reject::BadToken), "토큰 없음");
    // 크기·JSON
    assert_eq!(wire::decode(&vec![b' '; MAX_MESSAGE + 1], &t), Err(Reject::TooLarge));
    assert_eq!(wire::decode(b"", &t), Err(Reject::NotJson));
    assert_eq!(wire::decode(b"not json", &t), Err(Reject::NotJson));
    assert_eq!(wire::decode(b"[1]", &t), Err(Reject::BadField));
    // 모르는 키(프롬프트 자리) — 토큰이 맞아도 거부, 토큰 검사보다 먼저
    let prompt = with_token(&format!("\"prompt\":\"CANARY\",{body}"));
    assert_eq!(wire::decode(&prompt, &t), Err(Reject::UnknownField));
    assert_eq!(wire::decode(&prompt, &other), Err(Reject::UnknownField));
    // 판·이벤트·필드
    assert_eq!(wire::decode(&with_token(&body.replace("\"v\":1", "\"v\":2")), &t), Err(Reject::BadVersion));
    assert_eq!(wire::decode(&with_token(&body.replace("\"Notification\"", "\"PostToolUse\"")), &t), Err(Reject::UnknownEvent));
    assert_eq!(wire::decode(&with_token(&body.replace("0b5c-sess", "has space")), &t), Err(Reject::BadField));
    assert_eq!(wire::decode(&with_token(&body.replace("\"sub_agent\":false", "\"sub_agent\":0")), &t), Err(Reject::BadField));
    assert_eq!(
        wire::decode(&with_token(&body.replace("\"permission_prompt\"", "\"perm prompt\"")), &t),
        Err(Reject::BadField)
    );
    assert_eq!(wire::decode(&with_token(&body.replace("\"permission_prompt\"", "null")), &t), Err(Reject::BadField));
    // 중복 키(파서가 거부)
    let dup = with_token(&format!("\"v\":1,{body}"));
    assert_eq!(wire::decode(&dup, &t), Err(Reject::NotJson));
}

#[test]
fn http_status_mapping_matches_03_if01() {
    let m: Vec<(Reject, i64)> = Reject::ALL.iter().map(|r| (*r, r.http_status())).collect();
    for (r, s) in m {
        let want = match r {
            Reject::BadToken => 401,
            Reject::TooLarge => 413,
            Reject::NotJson => 415,
            Reject::RateLimited => 429,
            _ => 400,
        };
        assert_eq!(s, want, "{r:?}");
    }
}

#[test]
fn encode_refuses_bad_signals() {
    let t = InstallToken::generate().unwrap();
    let mut s = sig();
    s.session_id = "x".repeat(200);
    assert!(wire::encode(&t, &s).is_none());
    let mut s = sig();
    s.cwd_label = Some("a\nb".into());
    assert!(wire::encode(&t, &s).is_none());
    let mut s = sig();
    s.ts_ms = 0;
    assert!(wire::encode(&t, &s).is_none());
}

#[test]
fn rate_window_is_not_a_latch() {
    let mut r = RateWindow::default();
    let t0 = 10_000;
    for i in 0..50 {
        assert!(r.admit(t0 + i), "{i}");
    }
    assert!(!r.admit(t0 + 500), "51번째 거부");
    assert!(!r.admit(t0 + 999));
    assert!(r.admit(t0 + 1_000), "다음 1초 창에서 바로 풀림");
}

#[test]
fn reject_tally_aggregates_per_minute() {
    let mut t = RejectTally::default();
    let m0 = 1_700_000_040_000; // 분 경계(60000 의 배수)
    assert_eq!(m0 % 60_000, 0);
    assert!(t.record(Reject::BadToken, m0 + 1).is_empty());
    assert!(t.record(Reject::BadToken, m0 + 2).is_empty());
    assert!(t.record(Reject::UnknownField, m0 + 3).is_empty());
    assert!(t.record(Reject::BadField, m0 + 4).is_empty());
    assert!(t.flush_due(m0 + 59_999).is_empty());
    let rows = t.record(Reject::RateLimited, m0 + 60_000);
    let got: Vec<(i64, i64, i64)> = rows.iter().map(|r| (r.http_status, r.count, r.window_start_ms)).collect();
    assert_eq!(got, vec![(400, 2, m0), (401, 2, m0)], "같은 분·같은 상태는 한 행");
    let rest = t.flush_all();
    assert_eq!(rest.len(), 1);
    assert_eq!((rest[0].http_status, rest[0].count, rest[0].window_start_ms), (429, 1, m0 + 60_000));
    assert!(t.flush_all().is_empty());
}
