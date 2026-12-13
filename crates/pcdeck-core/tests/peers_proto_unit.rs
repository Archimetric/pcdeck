//! R5-T6 받는 쪽 처리·봉투·글자 시험 — 소켓 없이 처리 순서 ⑤~⑪ 을 한 단계씩(PAIRING-SPEC v0.2.3 §7.2·§7.3·§8.1~§8.4·§9·§10.2,
//! MASTERPLAN-R5 반증 R-9·R-10(정당 키 재전송)·R-14·R-15·R-16(속도)·R-25(시계)·AC-31 첫째 경우·AC-38·AC-39 ②③, S-10·S-21·S-23).
//!
//! 인스턴스 하나(시험 홈 + 주입 시계·주변)에 상대 기기 행을 시험이 직접 만들고(T4 `record_pairing_success` — 카운터 0) 봉투 바이트를
//! `handler::process` 에 넣는다. 매직 패킷·켜짐 판정은 시험 주변이 기록만 한다(실제 송신 0).

#[path = "peers_proto_support.rs"]
mod support;

use std::net::{IpAddr, Ipv4Addr, SocketAddr};


use pcdeck_core::error::ErrorCode;
use pcdeck_core::json::{self, Value};
use pcdeck_core::peers::addr::{self, Header, Range, TailscaleGate};
use pcdeck_core::peers::crypto::cng::X25519KeyPair;
use pcdeck_core::peers::discover::WaitTag;
use pcdeck_core::peers::handler::{self, Notice};
use pcdeck_core::peers::net::tcp::{GateInputs, PairingWait, header_allowed};
use pcdeck_core::peers::pairing::joiner::mark_duplicates;
use pcdeck_core::peers::poll::decode_state;
use pcdeck_core::peers::store::{self, DeviceRow, PairedPeer};
use pcdeck_core::peers::text::normalize_str;
use pcdeck_core::peers::types::{MsgType, PairingRole, PermLevel, STATE_RESPONSE_KEYS, Transport, TrustState};
use pcdeck_core::peers::wire::{self, PairCode, PairMsg};
use pcdeck_core::peers::{Permission, confirm_value, fingerprint, wake};
use support::*;

const PEER_IP: IpAddr = IpAddr::V4(Ipv4Addr::new(127, 77, 200, 1));

/// 키를 만든 인스턴스(첫 [새 기기 추가] → 취소).
fn ready(name: &str) -> Node {
    let n = node(name);
    start_host(&n, false);
    n.ok("pairing.cancel", r#"{"role":"host"}"#);
    n
}

/// 상대 기기 행을 만든다(이 PC 가 그 기기에 준 권한 = `perm`).
fn fabricate(n: &Node, name: &str, perm: Permission, last: Option<&str>) -> (DeviceRow, X25519KeyPair) {
    let kp = X25519KeyPair::generate().unwrap();
    let mut db = n.db();
    let t = normalize_str(name);
    let saved = store::record_pairing_success(
        db.conn_mut(),
        PairingRole::Host,
        None,
        &PairedPeer {
            public_key: *kp.public_key(),
            display_name: &t,
            app_version: None,
            transport: Transport::Lan,
            manual_address: None,
            last_address: last,
            perm_peer_to_me: perm,
            perm_me_to_peer: Permission::View,
        },
        WALL0,
    )
    .unwrap();
    (n.row(&saved.device_id), kp)
}

/// 봉투 하나를 처리기에.
fn send(n: &Node, from: &DeviceRow, counter: i64, ts: i64, ty: &str, payload: &str) -> wire::Response {
    let me = n.self_id();
    let req = envelope(&from.device_id, &me, counter, ts, ty, payload);
    let row = n.row(&from.device_id);
    handler::process(n.core(), &row, &me, PEER_IP, &wire::encode_request(&req), &|| {})
}

/// [`send`] — 단조 시계를 31초 민 뒤(기기당 초당 5건·대상당 30초 제한을 피해 다른 단계만 본다).
fn send_t(n: &Node, from: &DeviceRow, counter: i64, ts: i64, ty: &str, payload: &str) -> wire::Response {
    n.clock.advance(31_000);
    send(n, from, counter, ts, ty, payload)
}

fn code(r: &wire::Response) -> Option<ErrorCode> {
    r.result.as_ref().err().copied()
}

fn counter_in(n: &Node, id: &str) -> i64 {
    n.row(id).last_msg_counter_in
}

fn remote_requests(n: &Node) -> Vec<(String, String)> {
    let db = n.db();
    let mut st = db.conn().prepare("SELECT detail_json FROM event_log WHERE kind = 'remote_request' ORDER BY id").unwrap();
    st.query_map([], |r| r.get::<_, String>(0))
        .unwrap()
        .map(|d| {
            let v = json::parse(&d.unwrap()).unwrap();
            (s(&v, "type"), s(&v, "result"))
        })
        .collect()
}

// ---------------------------------------------------------------- 봉투 (S-21)

#[test]
fn envelope_strictness() {
    let base = r#"{"v":1,"msg_id":"0123456789abcdef0123456789abcdef","from":"aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa","to":"bbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbb","counter":1,"ts_ms":5,"type":"ping","payload":{}}"#;
    assert!(wire::decode_request(base.as_bytes()).is_ok());
    let cases: &[(&str, ErrorCode)] = &[
        (&base.replace(r#""v":1"#, r#""v":2"#), ErrorCode::UnsupportedVersion),
        (&base.replace(r#""counter":1"#, r#""counter":1,"counter":2"#), ErrorCode::InvalidRequest),
        (&base.replace(r#""counter":1"#, r#""counter":9007199254740992"#), ErrorCode::InvalidRequest),
        (&base.replace(r#""counter":1"#, r#""counter":-1"#), ErrorCode::InvalidRequest),
        (&base.replace(r#""counter":1"#, r#""counter":1.0"#), ErrorCode::InvalidRequest),
        (&base.replace(r#""counter":1"#, r#""counter":"1""#), ErrorCode::InvalidRequest),
        (&base.replace("0123456789abcdef0123456789abcdef", "0123456789abcdef0123456789abcde"), ErrorCode::InvalidRequest),
        (&base.replace("0123456789abcdef0123456789abcdef", "0123456789ABCDEF0123456789abcdef"), ErrorCode::InvalidRequest),
        (&base.replace(r#""payload":{}"#, r#""payload":{},"extra":1"#), ErrorCode::InvalidRequest),
        (&base.replace(r#","payload":{}"#, ""), ErrorCode::InvalidRequest),
        (&base.replace(r#""payload":{}"#, r#""payload":[]"#), ErrorCode::InvalidRequest),
        (&base.replace(r#""ts_ms":5"#, r#""ts_ms":9007199254740991"#), ErrorCode::InvalidRequest), // 통과 대조는 아래
    ];
    for (text, want) in &cases[..cases.len() - 1] {
        assert_eq!(wire::decode_request(text.as_bytes()).map_err(|e| e.code), Err(*want), "{text}");
    }
    assert!(wire::decode_request(cases[cases.len() - 1].0.as_bytes()).is_ok(), "2^53−1 은 통과");
    // 16 KiB 초과·잘못된 UTF-8.
    let big = base.replace(r#""payload":{}"#, &format!(r#""payload":{{"x":"{}"}}"#, "a".repeat(17 * 1024)));
    assert_eq!(wire::decode_request(big.as_bytes()).unwrap_err().code, ErrorCode::InvalidRequest);
    let mut bad = base.as_bytes().to_vec();
    bad[60] = 0xFF;
    assert_eq!(wire::decode_request(&bad).unwrap_err().code, ErrorCode::InvalidRequest);
    // 응답 왕복.
    let r = wire::Response {
        re: "0123456789abcdef0123456789abcdef".into(),
        from: "a".repeat(32),
        to: "b".repeat(32),
        ts_ms: 9,
        result: Err(ErrorCode::ClockSkew),
    };
    assert_eq!(wire::decode_response(&wire::encode_response(&r)), Some(r));
}

#[test]
fn pairing_messages_strict_and_payload_fixed() {
    assert!(wire::is_proto_payload(br#"{"proto":1}"#));
    for bad in [&br#"{"proto":1,"name":"x"}"#[..], br#"{"proto":2}"#, br#"{}"#, br#"{"proto":1,"proto":1}"#] {
        assert!(!wire::is_proto_payload(bad), "N-06: XX·IK 페이로드는 {{proto:1}} 고정");
    }
    for m in [
        PairMsg::Hello { name: "a".into(), app_version: "1".into() },
        PairMsg::Approve { perm: Permission::Relay },
        PairMsg::Commit { perm: Permission::Control },
        PairMsg::Ack,
        PairMsg::Done,
        PairMsg::Reject { code: PairCode::LocalRefused },
        PairMsg::Abort { code: PairCode::Internal },
    ] {
        assert_eq!(PairMsg::decode(&m.encode()), Some(m));
    }
    for bad in [
        &br#"{"type":"approve","perm_granted":"none"}"#[..],
        br#"{"type":"approve","perm_granted":"admin"}"#,
        br#"{"type":"ack","x":1}"#,
        br#"{"type":"hello","name":"a"}"#,
        br#"{"type":"commit","perm_granted":"view","perm_granted":"control"}"#,
        br#"{"type":"screen_capture"}"#,
    ] {
        assert_eq!(PairMsg::decode(bad), None, "{}", String::from_utf8_lossy(bad));
    }
}

#[test]
fn confirm_value_and_fingerprint_shape() {
    let h1 = [7u8; 32];
    let mut h2 = h1;
    h2[31] ^= 1;
    let a = confirm_value(&h1).unwrap();
    assert_eq!(a.len(), 8);
    assert!(a.bytes().all(|b| pcdeck_core::peers::discover::WAIT_TAG_ALPHABET.contains(&b)));
    assert_eq!(a, confirm_value(&h1).unwrap(), "같은 h → 같은 값(두 화면 대조)");
    assert_ne!(a, confirm_value(&h2).unwrap(), "h 가 다르면(중간자) 다른 값");
    assert_eq!(fingerprint("ab12cd34ef0000000000000000000000"), "ab12 cd34");
}

/// T5 `tcp::header_allowed` 와 합친 `addr::header_gate` 가 같은 판정을 낸다(CTO 결정 ① 합치기).
#[test]
fn header_gate_matches_t5_header_allowed() {
    let tag = WaitTag::from_bytes(*b"K7QD").unwrap();
    let ips: [IpAddr; 5] = [
        "192.168.0.5".parse().unwrap(),
        "100.64.1.2".parse().unwrap(),
        "100.70.0.9".parse().unwrap(),
        "fd7a::5".parse().unwrap(),
        "127.0.0.1".parse().unwrap(),
    ];
    let listed: Vec<IpAddr> = vec!["100.70.0.9".parse().unwrap(), "fd7a::5".parse().unwrap()];
    for wait in [None, Some(false), Some(true)] {
        for trusted in [Vec::new(), listed.clone()] {
            let inputs = GateInputs {
                trusted_last_addresses: trusted.clone(),
                manual_pairing_peers: Vec::new(),
                pairing_wait: wait.map(|ts| PairingWait { started_ms: 0, tailscale: ts, tag }),
            };
            for ip in ips {
                let addr::PreAuth::Pass(range) = addr::pre_auth(ip, POLICY) else { continue };
                for h in [Header::Pairing, Header::Link] {
                    let t5 = header_allowed(range, ip, h, &inputs, 10, 120_000);
                    let gate = TailscaleGate {
                        trusted_last_addresses: &trusted,
                        manual_pairing_peers: &[],
                        tailscale_pairing_enabled: wait == Some(true),
                    };
                    assert_eq!(addr::header_gate(range, ip, h, &gate, wait.is_some()), t5, "{ip} {h:?} wait={wait:?}");
                }
            }
        }
    }
    let unlisted: IpAddr = "100.64.1.2".parse().unwrap();
    let on = TailscaleGate { trusted_last_addresses: &[], manual_pairing_peers: &[], tailscale_pairing_enabled: true };
    assert!(addr::header_gate(Range::Cgnat, unlisted, Header::Pairing, &on, true), "대기 + 받기 켬 = 미등록 100.64 페어링 머리말");
    assert!(!addr::header_gate(Range::UniqueLocal, "fd00::1".parse().unwrap(), Header::Pairing, &on, true), "fc00::/7 에는 창 없음");
    assert!(!addr::header_gate(Range::Cgnat, unlisted, Header::Pairing, &on, false), "대기가 끝나면 닫힘");
    assert!(!addr::after_header(Range::Cgnat, unlisted, Header::Pairing, &on), "after_header 의 단독 의미는 그대로(T4)");
}

/// N-07: 같은 꼬리표가 두 주소에서 오면 고를 수 없다.
#[test]
fn duplicate_wait_tag_is_not_selectable() {
    use pcdeck_core::peers::discover::PairCandidate;
    let t = WaitTag::from_bytes(*b"K7QD").unwrap();
    let u = WaitTag::from_bytes(*b"ABCD").unwrap();
    let a: IpAddr = "192.168.0.5".parse().unwrap();
    let b: IpAddr = "192.168.0.6".parse().unwrap();
    let found = [
        PairCandidate { addr: a, port: 46410, tag: t },
        PairCandidate { addr: b, port: 46410, tag: t },
        PairCandidate { addr: b, port: 46410, tag: u },
        PairCandidate { addr: a, port: 46411, tag: u },
    ];
    let c = mark_duplicates(&found);
    assert!(!c[0].selectable && !c[1].selectable, "같은 꼬리표 두 주소 = 선택 불가");
    assert!(!c[2].selectable && !c[3].selectable, "u 도 두 주소");
    let one = mark_duplicates(&[PairCandidate { addr: a, port: 46410, tag: t }, PairCandidate { addr: a, port: 46411, tag: t }]);
    assert!(one.iter().all(|x| x.selectable), "같은 주소의 두 포트는 같은 PC");
}

// ---------------------------------------------------------------- 처리 순서 ⑤~⑪

#[test]
fn step5_order_version_auth_counter() {
    let n = ready("h5");
    let (p, _) = fabricate(&n, "peer", Permission::Control, None);
    let me = n.self_id();
    let now = WALL0;
    // v → UNSUPPORTED_VERSION(카운터 그대로).
    let raw = wire::encode_request(&envelope(&p.device_id, &me, 1, now, "ping", "{}"));
    let v2 = String::from_utf8(raw).unwrap().replace(r#""v":1"#, r#""v":2"#);
    let r = handler::process(n.core(), &p, &me, PEER_IP, v2.as_bytes(), &|| {});
    assert_eq!(code(&r), Some(ErrorCode::UnsupportedVersion));
    // 중복 키 → INVALID_REQUEST.
    let raw = wire::encode_request(&envelope(&p.device_id, &me, 1, now, "ping", "{}"));
    let dup = String::from_utf8(raw).unwrap().replace(r#""counter":1"#, r#""counter":1,"counter":2"#);
    let r = handler::process(n.core(), &p, &me, PEER_IP, dup.as_bytes(), &|| {});
    assert_eq!(code(&r), Some(ErrorCode::InvalidRequest));
    assert_eq!(counter_in(&n, &p.device_id), 0, "INVALID 는 카운터를 갱신하지 않는다");
    // from ≠ 인증된 상대 → AUTH_FAILED.
    let req = envelope(&"c".repeat(32), &me, 1, now, "ping", "{}");
    let r = handler::process(n.core(), &p, &me, PEER_IP, &wire::encode_request(&req), &|| {});
    assert_eq!(code(&r), Some(ErrorCode::AuthFailed));
    let req = envelope(&p.device_id, &"d".repeat(32), 1, now, "ping", "{}");
    assert_eq!(code(&handler::process(n.core(), &p, &me, PEER_IP, &wire::encode_request(&req), &|| {})), Some(ErrorCode::AuthFailed));
    assert_eq!(counter_in(&n, &p.device_id), 0);
    // 카운터: 1 통과(처리 전 갱신) → 같은 1 = REPLAY → 0 = REPLAY → 2 통과(AC-31 첫째 경우 — 정당 키 재전송).
    assert!(send(&n, &p, 1, now, "ping", "{}").result.is_ok());
    assert_eq!(counter_in(&n, &p.device_id), 1);
    assert_eq!(code(&send(&n, &p, 1, now, "ping", "{}")), Some(ErrorCode::Replay));
    assert_eq!(code(&send(&n, &p, 0, now, "ping", "{}")), Some(ErrorCode::Replay));
    assert!(send(&n, &p, 2, now, "ping", "{}").result.is_ok());
    // re 는 요청 msg_id.
    let req = envelope(&p.device_id, &me, 3, now, "ping", "{}");
    let r = handler::process(n.core(), &n.row(&p.device_id), &me, PEER_IP, &wire::encode_request(&req), &|| {});
    assert_eq!(r.re, req.msg_id);
    assert_eq!((r.from.as_str(), r.to.as_str()), (me.as_str(), p.device_id.as_str()));
}

/// R-15·R-25: 제어성 요청만 ±10분, 경계 ±1초, `CLOCK_SKEW` 때 카운터 불변. 비제어 요청은 1시간 차이도 통과. 시스템 시계는 건드리지
/// 않는다(가짜 벽시계).
#[test]
fn clock_skew_only_for_control_class() {
    let n = ready("hclk");
    let (p, _) = fabricate(&n, "peer", Permission::Control, Some("127.77.200.1:46410"));
    let now = WALL0;
    let ten = 600_000;
    let mut c = 0;
    let mut next = || {
        c += 1;
        c
    };
    for off in [ten + 1_000, -(ten + 1_000)] {
        let k = next();
        let r = send_t(&n, &p, k, now + off, "cleanup_summary_request", r#"{"scope":"rules"}"#);
        assert_eq!(code(&r), Some(ErrorCode::ClockSkew), "±10분+1초");
        assert_eq!(counter_in(&n, &p.device_id), 0, "CLOCK_SKEW 는 카운터를 갱신하지 않는다(k={k})");
        assert!(r.ts_ms == now, "응답 ts_ms = 받는 쪽 시계(요청자가 차이를 계산)");
    }
    for off in [ten - 1_000, -(ten - 1_000)] {
        let k = next();
        assert!(send_t(&n, &p, k, now + off, "cleanup_summary_request", r#"{"scope":"rules"}"#).result.is_ok(), "±10분−1초 통과");
    }
    // relay 종류도 제어성.
    let k = next();
    assert_eq!(code(&send_t(&n, &p, k, now + ten + 1_000, "neighbor_probe_request", &format!(r#"{{"target_device_id":"{}"}}"#, "e".repeat(32)))), Some(ErrorCode::ClockSkew));
    // 비제어 — 1시간 차이도 통과.
    for ty in ["ping", "state_request", "preset_list_request"] {
        let k = next();
        assert!(send_t(&n, &p, k, now + 3_600_000, ty, "{}").result.is_ok(), "{ty}");
        let k = next();
        assert!(send_t(&n, &p, k, now - 3_600_000, ty, "{}").result.is_ok(), "{ty}");
    }
    // 벽시계를 뒤로 돌려도(받는 쪽) 같은 규칙.
    n.wall.add(-3_600_000);
    let k = next();
    assert!(send_t(&n, &p, k, now, "ping", "{}").result.is_ok());
    let k = next();
    assert_eq!(code(&send_t(&n, &p, k, now, "cleanup_summary_request", r#"{"scope":"rules"}"#)), Some(ErrorCode::ClockSkew));
}

/// R-14 권한 행렬(순위 비교 — N-12) + R5b 는 ⑧ 까지(D-11) + 닫힌 목록.
#[test]
fn permission_matrix_and_closed_list() {
    let n = ready("hperm");
    let target = "f".repeat(32);
    let payload = |ty: MsgType| -> String {
        match ty {
            MsgType::HqAnnounce => format!(r#"{{"hq_device_id":"{target}"}}"#),
            MsgType::WakeRelayRequest | MsgType::NeighborProbeRequest => format!(r#"{{"target_device_id":"{target}"}}"#),
            MsgType::CleanupSummaryRequest => r#"{"scope":"rules"}"#.into(),
            MsgType::ModeApplyRequest => r#"{"preset_id":1}"#.into(),
            MsgType::ModeRevertRequest => r#"{"run_id":1}"#.into(),
            MsgType::CleanupExecuteRequest => r#"{"preview_token":"t","categories":["regenerable"]}"#.into(),
            MsgType::PowerRequest => r#"{"action":"restart"}"#.into(),
            _ => "{}".into(),
        }
    };
    for perm in [Permission::View, Permission::Relay, Permission::Control] {
        let (p, _) = fabricate(&n, "peer", perm, None);
        let mut k = 0;
        for ty in MsgType::ALL.iter().copied().filter(|t| *t != MsgType::UnpairNotice) {
            k += 1;
            let r = send_t(&n, &p, k, WALL0, ty.as_str(), &payload(ty));
            let want: Option<ErrorCode> = match (ty, perm) {
                (MsgType::Ping | MsgType::StateRequest | MsgType::PresetListRequest | MsgType::HqAnnounce, _) => None,
                (MsgType::WakeRelayRequest | MsgType::NeighborProbeRequest, Permission::View) => Some(ErrorCode::PermissionDenied),
                (MsgType::WakeRelayRequest | MsgType::NeighborProbeRequest, _) => None,
                (MsgType::CleanupSummaryRequest, Permission::Control) => None,
                (MsgType::CleanupSummaryRequest, _) => Some(ErrorCode::PermissionDenied),
                // R5b: control 이 아니면 권한 거부, control 이면 스위치(정리·전원 — 꺼짐) 또는 R5 게이트(모드 — 스위치 없음).
                (_, Permission::View | Permission::Relay) => Some(ErrorCode::PermissionDenied),
                (MsgType::CleanupExecuteRequest | MsgType::PowerRequest, Permission::Control) => Some(ErrorCode::NotAllowedByPeer),
                (_, Permission::Control) => Some(ErrorCode::UnsupportedType),
            };
            assert_eq!(code(&r), want, "{ty:?} @ {perm:?}");
        }
        // 닫힌 목록 — 없는 종류 10개(권한과 무관하게 UNSUPPORTED_TYPE, 스위치·권한 열 불변).
        for bad in [
            "screen_capture",
            "input_inject",
            "file_open",
            "file_send",
            "process_spawn",
            "run_command",
            "set_allow",
            "set_permission",
            "pairing_start",
            "bulk_optimize",
        ] {
            k += 1;
            assert_eq!(code(&send_t(&n, &p, k, WALL0, bad, "{}")), Some(ErrorCode::UnsupportedType), "{bad}");
        }
        let after = n.row(&p.device_id);
        assert_eq!(after.perm_peer_to_me, PermLevel::from_permission(perm));
        assert_eq!(after.allows, p.allows, "원격으로 스위치·권한이 바뀌지 않음(G-7)");
    }
    // 스위치를 켜도(control) R5b 종류는 R5 게이트에서 UNSUPPORTED_TYPE(D-11).
    let (p, _) = fabricate(&n, "sw", Permission::Control, None);
    store::write_permission(n.db().conn(), &p.device_id, PermLevel::Control, pcdeck_core::peers::types::Allows { cleanup: true, power: true }).unwrap();
    let p = n.row(&p.device_id);
    assert_eq!(code(&send_t(&n, &p, 1, WALL0, "cleanup_execute_request", &payload(MsgType::CleanupExecuteRequest))), Some(ErrorCode::UnsupportedType));
    assert_eq!(code(&send_t(&n, &p, 2, WALL0, "power_request", &payload(MsgType::PowerRequest))), Some(ErrorCode::UnsupportedType));
}

/// R-15 금지 필드·⑩ · R-9 MAC 주입 · R-16 속도.
#[test]
fn payload_rules_and_rates() {
    let n = ready("hpay");
    let (p, _) = fabricate(&n, "peer", Permission::Control, None);
    let t = "f".repeat(32);
    let mut k = 0;
    let mut go = |ty: &str, payload: &str| {
        k += 1;
        // 기기당 초당 5건 제한을 피하려고 단조 시계를 1초씩.
        n.clock.advance(1_000);
        code(&send(&n, &p, k, WALL0, ty, payload))
    };
    assert_eq!(go("ping", r#"{"x":1}"#), Some(ErrorCode::InvalidRequest));
    assert_eq!(go("cleanup_summary_request", r#"{"scope":"rules","path":"C:/x"}"#), Some(ErrorCode::InvalidRequest), "경로 필드");
    assert_eq!(go("cleanup_summary_request", r#"{"scope":"all"}"#), Some(ErrorCode::InvalidRequest));
    assert_eq!(
        go("wake_relay_request", &format!(r#"{{"target_device_id":"{t}","target_macs":["02:00:00:00:00:01"]}}"#)),
        Some(ErrorCode::InvalidRequest),
        "R-9: MAC 필드 주입"
    );
    assert_eq!(go("wake_relay_request", r#"{"target_device_id":"short"}"#), Some(ErrorCode::InvalidRequest));
    assert_eq!(go("hq_announce", r#"{"hq_device_id":7}"#), Some(ErrorCode::InvalidRequest));
    // 기기당 초당 6번째 → RATE_LIMITED, 1초 뒤 풀림(래치 아님).
    n.clock.advance(5_000);
    for i in 0..5 {
        k += 1;
        assert!(send(&n, &p, k, WALL0, "ping", "{}").result.is_ok(), "{i}");
    }
    k += 1;
    assert_eq!(code(&send(&n, &p, k, WALL0, "ping", "{}")), Some(ErrorCode::RateLimited));
    n.clock.advance(1_000);
    k += 1;
    assert!(send(&n, &p, k, WALL0, "ping", "{}").result.is_ok());
    // 이웃 확인 — 대상당 5초 1회.
    n.clock.advance(1_000);
    let probe = format!(r#"{{"target_device_id":"{t}"}}"#);
    k += 1;
    assert!(send(&n, &p, k, WALL0, "neighbor_probe_request", &probe).result.is_ok());
    k += 1;
    n.clock.advance(4_999);
    assert_eq!(code(&send(&n, &p, k, WALL0, "neighbor_probe_request", &probe)), Some(ErrorCode::RateLimited));
    k += 1;
    n.clock.advance(1);
    assert!(send(&n, &p, k, WALL0, "neighbor_probe_request", &probe).result.is_ok());
    // 기록: 오류는 remote_request{type,result}, ping 성공은 기록 없음.
    let recs = remote_requests(&n);
    assert!(recs.contains(&("ping".into(), "INVALID_REQUEST".into())));
    assert!(recs.contains(&("ping".into(), "RATE_LIMITED".into())));
    assert!(!recs.iter().any(|(t, r)| t == "ping" && r == "ok"), "ping 성공은 기록하지 않음(D-14)");
}

/// ⑪ 실행 직전 ③⑦⑧ 재검사(S-10) — 처리 중 해제·권한 낮추기.
#[test]
fn recheck_right_before_execution() {
    let n = ready("hre");
    let (p, _) = fabricate(&n, "peer", Permission::Control, None);
    let me = n.self_id();
    let id = p.device_id.clone();
    let home = n.home.clone();
    let lower = || {
        let db = pcdeck_core::db::Database::open(&home, "t", 1).unwrap();
        store::write_permission(db.conn(), &id, PermLevel::View, pcdeck_core::peers::types::Allows::OFF).unwrap();
    };
    let req = envelope(&p.device_id, &me, 1, WALL0, "cleanup_summary_request", r#"{"scope":"rules"}"#);
    let r = handler::process(n.core(), &p, &me, PEER_IP, &wire::encode_request(&req), &lower);
    assert_eq!(code(&r), Some(ErrorCode::PermissionDenied), "확인을 기다리는 사이 권한을 낮춤 → 실행 0");
    let (p2, _) = fabricate(&n, "peer2", Permission::Control, None);
    let id2 = p2.device_id.clone();
    let home2 = n.home.clone();
    let revoke = || {
        let mut db = pcdeck_core::db::Database::open(&home2, "t", 1).unwrap();
        store::revoke_device(db.conn_mut(), &id2, false, WALL0).unwrap();
    };
    let req = envelope(&p2.device_id, &me, 1, WALL0, "ping", "{}");
    let r = handler::process(n.core(), &p2, &me, PEER_IP, &wire::encode_request(&req), &revoke);
    assert_eq!(code(&r), Some(ErrorCode::Revoked));
}

/// 받는 쪽의 일시적인 DB 오류는 `REVOKED` 가 아니다 — 요청 기기는 `REVOKED` 를 받으면 이 PC 를 영구 해제하므로, 쓰기 잠금이
/// 길어지거나 읽기가 실패한 순간을 해제로 답하면 한 번의 일시 오류로 페어링이 끊어진다.
#[test]
fn local_db_error_is_not_revoked() {
    let n = ready("hdb");
    let (p, _) = fabricate(&n, "peer", Permission::View, None);
    // ⑤ 카운터: 다른 연결이 쓰기 잠금을 busy_timeout 보다 오래 쥔다.
    let blocker = pcdeck_core::db::Database::open(&n.home, "t", 1).unwrap();
    blocker.conn().execute_batch("BEGIN IMMEDIATE").unwrap();
    let r = send(&n, &p, 1, WALL0, "ping", "{}");
    blocker.conn().execute_batch("ROLLBACK").unwrap();
    drop(blocker);
    assert_eq!(code(&r), Some(ErrorCode::Busy), "쓰기 잠금 = 일시 오류");
    assert_eq!(n.row(&p.device_id).trust_state, TrustState::Trusted);
    assert_eq!(counter_in(&n, &p.device_id), 0, "카운터는 갱신되지 않았다");
    n.clock.advance(1_000);
    assert!(send(&n, &p, 1, WALL0, "ping", "{}").result.is_ok(), "잠금이 풀리면 같은 카운터로 다시 받는다");
    // ⑪ 재검사: 실행 직전 기기 행을 읽지 못한다(표가 사라진 것처럼) → 해제가 아니라 내부 오류.
    let (p2, _) = fabricate(&n, "peer2", Permission::View, None);
    let me = n.self_id();
    let home = n.home.clone();
    let hide = || {
        let db = pcdeck_core::db::Database::open(&home, "t", 1).unwrap();
        db.conn().execute_batch("ALTER TABLE devices RENAME TO devices_hidden").unwrap();
    };
    let req = envelope(&p2.device_id, &me, 1, WALL0, "ping", "{}");
    n.clock.advance(1_000);
    let r = handler::process(n.core(), &p2, &me, PEER_IP, &wire::encode_request(&req), &hide);
    assert_eq!(code(&r), Some(ErrorCode::Internal), "재검사 읽기 실패 = 내부 오류");
}

/// `state_request` 응답 = 허용 키 전부 + `perm_granted`(N-09) — 요청자 쪽 엄격 해석이 받는다.
#[test]
fn state_response_shape_and_perm_granted() {
    let n = ready("hst");
    for perm in [Permission::View, Permission::Relay, Permission::Control] {
        let (p, _) = fabricate(&n, "peer", perm, None);
        let r = send(&n, &p, 1, WALL0, "state_request", "{}");
        let payload = r.result.unwrap();
        let mut keys: Vec<&str> = payload.keys().map(String::as_str).collect();
        keys.sort_unstable();
        let mut want = STATE_RESPONSE_KEYS.to_vec();
        want.sort_unstable();
        assert_eq!(keys, want);
        let st = decode_state(&payload).expect("엄격 해석 통과");
        assert_eq!(st.perm_granted, perm, "받는 쪽이 준 단계");
        assert_eq!(st.macs.len(), 1, "물리 어댑터 MAC 만(시험 주변 1개)");
        let text = json::to_string(&Value::Object(payload));
        assert!(!text.contains(":\\") && !text.contains("C:/"), "경로 없음");
    }
    // 허용 키 밖 하나라도 → 버림.
    let (p, _) = fabricate(&n, "peer", Permission::View, None);
    let mut payload = send(&n, &p, 1, WALL0, "state_request", "{}").result.unwrap();
    payload.insert("extra".into(), Value::from(1));
    assert!(decode_state(&payload).is_none());
}

/// `hq_announce` — 모르는 id 무시, 아는 id 는 기록 + 알림(자동 적용 안 함 — P-12). 상대발 알림 1분 합치기(S-23).
#[test]
fn hq_announce_and_notice_merging() {
    let n = ready("hhq");
    let (p, _) = fabricate(&n, "peer", Permission::View, None);
    let (other, _) = fabricate(&n, "other", Permission::View, None);
    assert!(send(&n, &p, 1, WALL0, "hq_announce", &format!(r#"{{"hq_device_id":"{}"}}"#, "9".repeat(32))).result.is_ok());
    assert!(n.events().iter().all(|e| s(e, "kind") != "hq_announced"), "모르는 id 는 무시");
    for k in 2..5 {
        assert!(send(&n, &p, k, WALL0, "hq_announce", &format!(r#"{{"hq_device_id":"{}"}}"#, other.device_id)).result.is_ok());
    }
    let ev = n.events();
    let hq: Vec<&Value> = ev.iter().filter(|e| s(e, "kind") == "hq_announced").collect();
    assert_eq!(hq.len(), 1, "1분 창 안에서는 첫 1건만");
    assert_eq!(s(hq[0], "device_name"), "peer");
    n.clock.advance(60_000);
    n.svc.tick();
    let merged: Vec<Value> = n.events().into_iter().filter(|e| s(e, "kind") == "hq_announced").collect();
    assert_eq!(merged.len(), 1);
    assert_eq!(merged[0].get("more").and_then(Value::as_i64), Some(2), "외 2건");
    assert!(!n.row(&other.device_id).is_hq, "자동 적용 안 함");
    let db = n.db();
    let c: i64 = db
        .conn()
        .query_row("SELECT COUNT(*) FROM event_log WHERE kind = 'peer_event' AND detail_json LIKE '%hq_announced%'", [], |r| r.get(0))
        .unwrap();
    assert_eq!(c, 3);
}

/// `unpair_notice` → 해제당함(§12.2) + 알림.
#[test]
fn unpair_notice_revokes() {
    let n = ready("hun");
    let (p, _) = fabricate(&n, "peer", Permission::View, Some("127.77.200.1:46410"));
    assert!(send(&n, &p, 1, WALL0, "unpair_notice", "{}").result.is_ok());
    let r = n.row(&p.device_id);
    assert_eq!(r.trust_state, TrustState::Revoked);
    assert_eq!(r.perm_peer_to_me, PermLevel::None);
    assert!(r.last_address.is_none(), "주소 지움(§12.1)");
    assert!(n.events().iter().any(|e| s(e, "kind") == "revoked_by_peer"));
    // 해제 뒤 그 기기의 요청 → REVOKED(⑪ 재검사·카운터 경로 모두 활성 행만).
    let r2 = send(&n, &n.row(&p.device_id), 2, WALL0, "ping", "{}");
    assert_eq!(code(&r2), Some(ErrorCode::Revoked));
}

/// R-9·§10.2: 대행 PC 는 자기 신뢰 기기 + 자기가 받아 둔 MAC + 같은 서브넷일 때만 보낸다. 매직 패킷 모양·목적지(시험 주변 기록 —
/// 실제 송신 0).
#[test]
fn wake_relay_rules_on_relay_pc() {
    let n = ready("hwake");
    let (req, _) = fabricate(&n, "requester", Permission::Relay, None);
    let mut k = 0;
    let mut relay = |target: &str| {
        k += 1;
        n.clock.advance(31_000);
        send(&n, &req, k, WALL0, "wake_relay_request", &format!(r#"{{"target_device_id":"{target}"}}"#)).result.unwrap()
    };
    let reason = |o: &pcdeck_core::json::Object| o.get("reason").and_then(Value::as_str).map(str::to_owned);
    assert_eq!(reason(&relay(&"a".repeat(32))).as_deref(), Some("not_trusted_target"), "대행 PC 가 모르는 대상");
    let (no_mac, _) = fabricate(&n, "nomac", Permission::View, Some("127.77.9.9:46410"));
    assert_eq!(reason(&relay(&no_mac.device_id)).as_deref(), Some("no_mac_known"));
    let (far, _) = fabricate(&n, "far", Permission::View, Some("10.9.9.9:46410"));
    n.db().conn().execute("UPDATE devices SET mac_addresses_json = '[\"02:00:00:00:00:09\"]' WHERE device_id = ?1", [&far.device_id]).unwrap();
    assert_eq!(reason(&relay(&far.device_id)).as_deref(), Some("not_same_subnet"));
    assert!(n.env.magic.lock().unwrap().is_empty(), "여기까지 송신 0");
    let (tgt, _) = fabricate(&n, "target", Permission::View, Some("127.77.9.10:46410"));
    n.db()
        .conn()
        .execute("UPDATE devices SET mac_addresses_json = '[\"02:00:00:00:00:0a\",\"02:00:00:00:00:0b\"]' WHERE device_id = ?1", [&tgt.device_id])
        .unwrap();
    let o = relay(&tgt.device_id);
    assert_eq!(o.get("sent").and_then(Value::as_bool), Some(true));
    let sent = n.env.magic.lock().unwrap().clone();
    assert_eq!(sent.len(), 6, "MAC 2개 × 3회");
    let want = wake::magic_packet(&[2, 0, 0, 0, 0, 0x0a]);
    assert!(sent.iter().any(|(_, _, p)| p.as_slice() == want.as_slice()));
    for (src, dst, p) in &sent {
        assert_eq!(*src, n.ip(), "같은 서브넷 어댑터 주소에서");
        assert_eq!(p.len(), 102);
        assert!(dst.iter().all(|d| d.port() == wake::MAGIC_PORT));
        assert!(dst.contains(&"255.255.255.255:9".parse::<SocketAddr>().unwrap()));
        assert!(dst.contains(&"127.77.255.255:9".parse::<SocketAddr>().unwrap()), "서브넷 브로드캐스트");
    }
    // 같은 대상 30초 안 두 번째 → RATE_LIMITED.
    k += 1;
    n.clock.advance(1_000);
    let r = send(&n, &req, k, WALL0, "wake_relay_request", &format!(r#"{{"target_device_id":"{}"}}"#, tgt.device_id));
    assert_eq!(code(&r), Some(ErrorCode::RateLimited));
    let recs = remote_requests(&n);
    assert!(recs.contains(&("wake_relay_request".into(), "ok".into())), "제어성 요청은 기록(AC-38)");
    assert!(n.events().iter().any(|e| s(e, "kind") == "remote_request"));
}

/// 새 홈: 키·소켓·DB 행 0(§3.1 P-1·AC-70 코어 쪽).
#[test]
fn fresh_home_is_inert() {
    let n = node("fresh");
    let list = n.ok("peers.list", "{}");
    assert_eq!(s(list.get("self").unwrap(), "key_state"), "not_created");
    assert_eq!(list.get("listen").and_then(|l| l.get("open")).and_then(Value::as_bool), Some(false), "열린 포트 0");
    assert!(store::load_all(n.db().conn()).unwrap().is_empty(), "자기 행도 없음");
    assert!(!pcdeck_core::peers::keys::key_path(&n.home).unwrap().exists(), "키 파일 없음");
    // 대기를 켜면 소켓이 생기고, 만료되면 0 으로(R-18).
    start_host(&n, false);
    assert!(n.core().listen_info().open);
    n.clock.advance(120_000);
    n.svc.tick();
    assert!(!n.core().listen_info().open, "대기 만료 → 소켓 0");
    assert_eq!(s(&n.host_status(), "phase"), "idle");
    assert_loopback_only();
}

/// 열쇠를 읽을 수 없음(AC-72 코어 쪽): 다른 시험 홈의 키 파일 → 조용한 재생성 0·소켓 0·[새 열쇠 만들기] → 새 키.
#[test]
fn unreadable_key_then_replace() {
    let a = ready("ka");
    let b = ready("kb");
    let (p, _) = fabricate(&a, "peer", Permission::View, None);
    let a_id = a.self_id();
    let a_path = pcdeck_core::peers::keys::key_path(&a.home).unwrap();
    let b_path = pcdeck_core::peers::keys::key_path(&b.home).unwrap();
    // 같은 사용자 DPAPI 라 풀리지만 공개 키가 다르다(N-04 Mismatch).
    std::fs::write(&a_path, std::fs::read(&b_path).unwrap()).unwrap();


    let a2 = restart(a);
    let list = a2.ok("peers.list", "{}");
    assert_eq!(s(list.get("self").unwrap(), "key_state"), "unreadable");
    assert_eq!(list.get("self").and_then(|v| v.get("replace_offered")).and_then(Value::as_bool), Some(true));
    assert_eq!(list.get("listen").and_then(|l| l.get("open")).and_then(Value::as_bool), Some(false), "소켓 0");
    assert_eq!(a2.ipc("pairing.start_host", "{}").unwrap_err().code, ErrorCode::LocalRefused, "읽을 수 없으면 대기 불가");
    let r = a2.ok("peers.replace_key", r#"{"confirm":true}"#);
    assert_eq!(r.get("revoked").and_then(Value::as_i64), Some(1));
    assert_ne!(s(&r, "new_device_id"), a_id);
    assert_eq!(a2.row(&p.device_id).trust_state, TrustState::Revoked);
    assert_eq!(s(a2.ok("peers.list", "{}").get("self").unwrap(), "key_state"), "ready");
    assert_eq!(a2.ipc("peers.replace_key", r#"{"confirm":true}"#).unwrap_err().code, ErrorCode::LocalRefused, "읽을 수 있으면 버튼 없음");
}

/// 알림 종류 이름(T7b 계약 고정).
#[test]
fn notice_kinds_are_fixed() {
    let all = [
        Notice::PairIncoming { source: "x".into() },
        Notice::PairWrongCode { source: "x".into(), wrong_count: 1, locked: false },
        Notice::PairCodeOkNotApproved { source: "x".into(), wrong_count: 1, locked: false },
        Notice::Paired,
        Notice::RemoteRequest { type_name: "wake_relay_request", target: None },
        Notice::RevokedByPeer,
        Notice::HqAnnounced { hq_device_id: "x".into() },
        Notice::PendingFailed,
        Notice::ListenFailed,
        Notice::WakeResult { outcome: "connected", route: "direct" },
    ];
    let kinds: Vec<&str> = all.iter().map(Notice::kind).collect();
    assert_eq!(
        kinds,
        [
            "pair_incoming",
            "pair_wrong_code",
            "pair_code_ok_not_approved",
            "paired",
            "remote_request",
            "revoked_by_peer",
            "hq_announced",
            "pending_failed",
            "listen_failed",
            "wake_result"
        ]
    );
}
