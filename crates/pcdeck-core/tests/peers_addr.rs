//! R5-T4 허용 주소 판정 (PAIRING-SPEC v0.2.3 §4.2·§4.6, MASTERPLAN-R5 반증 R-13·R-26) — 모든 범위의 시작−1·시작·끝·끝+1.
//! 순수 함수 시험(소켓·파일 없음).

use pcdeck_core::peers::addr::{
    Header, LoopbackPolicy, PreAuth, Range, Rejected, TailscaleGate, after_header, dial_allowed, normalize, pair_query_allowed,
    post_auth, pre_auth,
};
use pcdeck_core::peers::types::Transport;
use std::net::IpAddr;

fn ip(s: &str) -> IpAddr {
    s.parse().unwrap_or_else(|_| panic!("주소 {s}"))
}

use PreAuth::{Pass, Reject};

/// (주소, 운영 정책 기대값). 루프백 줄은 운영 = 거부.
const TABLE: &[(&str, PreAuth)] = &[
    // 0.0.0.0/8
    ("0.0.0.0", Reject(Rejected::Unspecified)),
    ("0.255.255.255", Reject(Rejected::Unspecified)),
    ("1.0.0.0", Reject(Rejected::Public)),
    // 10/8
    ("9.255.255.255", Reject(Rejected::Public)),
    ("10.0.0.0", Pass(Range::Private)),
    ("10.255.255.255", Pass(Range::Private)),
    ("11.0.0.0", Reject(Rejected::Public)),
    // 100.64/10 CGNAT
    ("100.63.255.255", Reject(Rejected::Public)),
    ("100.64.0.0", Pass(Range::Cgnat)),
    ("100.127.255.255", Pass(Range::Cgnat)),
    ("100.128.0.0", Reject(Rejected::Public)),
    // 127/8 루프백(운영 거부)
    ("126.255.255.255", Reject(Rejected::Public)),
    ("127.0.0.0", Reject(Rejected::Loopback)),
    ("127.0.0.1", Reject(Rejected::Loopback)),
    ("127.255.255.255", Reject(Rejected::Loopback)),
    ("128.0.0.0", Reject(Rejected::Public)),
    // 169.254/16
    ("169.253.255.255", Reject(Rejected::Public)),
    ("169.254.0.0", Pass(Range::LinkLocal)),
    ("169.254.255.255", Pass(Range::LinkLocal)),
    ("169.255.0.0", Reject(Rejected::Public)),
    // 172.16/12
    ("172.15.255.255", Reject(Rejected::Public)),
    ("172.16.0.0", Pass(Range::Private)),
    ("172.31.255.255", Pass(Range::Private)),
    ("172.32.0.0", Reject(Rejected::Public)),
    // 192.168/16
    ("192.167.255.255", Reject(Rejected::Public)),
    ("192.168.0.0", Pass(Range::Private)),
    ("192.168.255.255", Pass(Range::Private)),
    ("192.169.0.0", Reject(Rejected::Public)),
    // 224/4 · 240/4
    ("223.255.255.255", Reject(Rejected::Public)),
    ("224.0.0.0", Reject(Rejected::Multicast)),
    ("239.255.255.255", Reject(Rejected::Multicast)),
    ("240.0.0.0", Reject(Rejected::Reserved)),
    ("255.255.255.255", Reject(Rejected::Reserved)),
    ("8.8.8.8", Reject(Rejected::Public)),
    // IPv6 특수
    ("::", Reject(Rejected::Unspecified)),
    ("::1", Reject(Rejected::Loopback)),
    ("::2", Reject(Rejected::Ipv4Compatible)),
    ("::10.0.0.1", Reject(Rejected::Ipv4Compatible)), // to_ipv4 로 풀면 사설로 새는 모양 — 풀지 않는다
    ("::127.0.0.1", Reject(Rejected::Ipv4Compatible)),
    ("::255.255.255.255", Reject(Rejected::Ipv4Compatible)),
    ("::1:0:0", Reject(Rejected::Public)), // ::/96 바로 밖
    // IPv4 매핑 ::ffff:0:0/96 — 0단계에서 풀린다
    ("::fffe:ffff:ffff", Reject(Rejected::Public)), // 매핑 범위 바로 아래
    ("::ffff:0.0.0.0", Reject(Rejected::Unspecified)),
    ("::ffff:10.0.0.1", Pass(Range::Private)),
    ("::ffff:192.168.1.10", Pass(Range::Private)),
    ("::ffff:100.64.0.1", Pass(Range::Cgnat)),
    ("::ffff:127.0.0.1", Reject(Rejected::Loopback)),
    ("::ffff:169.254.1.1", Pass(Range::LinkLocal)),
    ("::ffff:8.8.8.8", Reject(Rejected::Public)),
    ("::ffff:255.255.255.255", Reject(Rejected::Reserved)),
    ("::1:0:0:0", Reject(Rejected::Public)), // 매핑 범위 바로 위
    // NAT64 64:ff9b::/96
    ("64:ff9a:ffff:ffff:ffff:ffff:ffff:ffff", Reject(Rejected::Public)),
    ("64:ff9b::", Reject(Rejected::Nat64)),
    ("64:ff9b::10.0.0.1", Reject(Rejected::Nat64)),
    ("64:ff9b::ffff:ffff", Reject(Rejected::Nat64)),
    ("64:ff9b::1:0:0", Reject(Rejected::Public)),
    // Teredo 2001::/32
    ("2000:ffff:ffff:ffff:ffff:ffff:ffff:ffff", Reject(Rejected::Public)),
    ("2001::", Reject(Rejected::Teredo)),
    ("2001:0:ffff:ffff:ffff:ffff:ffff:ffff", Reject(Rejected::Teredo)),
    ("2001:1::", Reject(Rejected::Public)),
    // 6to4 2002::/16
    ("2001:ffff:ffff:ffff:ffff:ffff:ffff:ffff", Reject(Rejected::Public)),
    ("2002::", Reject(Rejected::SixToFour)),
    ("2002:a00:1::", Reject(Rejected::SixToFour)), // 10.0.0.1 을 품은 모양 — 풀지 않는다
    ("2002:ffff:ffff:ffff:ffff:ffff:ffff:ffff", Reject(Rejected::SixToFour)),
    ("2003::", Reject(Rejected::Public)),
    // 고유 로컬 fc00::/7
    ("fbff:ffff:ffff:ffff:ffff:ffff:ffff:ffff", Reject(Rejected::Public)),
    ("fc00::", Pass(Range::UniqueLocal)),
    ("fd7a:115c:a1e0::1", Pass(Range::UniqueLocal)), // Tailscale IPv6 모양
    ("fdff:ffff:ffff:ffff:ffff:ffff:ffff:ffff", Pass(Range::UniqueLocal)),
    ("fe00::", Reject(Rejected::Public)),
    // 링크 로컬 fe80::/10
    ("fe7f:ffff:ffff:ffff:ffff:ffff:ffff:ffff", Reject(Rejected::Public)),
    ("fe80::", Pass(Range::LinkLocal)),
    ("febf:ffff:ffff:ffff:ffff:ffff:ffff:ffff", Pass(Range::LinkLocal)),
    ("fec0::", Reject(Rejected::Public)),
    // 멀티캐스트 ff00::/8
    ("feff:ffff:ffff:ffff:ffff:ffff:ffff:ffff", Reject(Rejected::Public)),
    ("ff00::", Reject(Rejected::Multicast)),
    ("ff02::1", Reject(Rejected::Multicast)),
    ("ffff:ffff:ffff:ffff:ffff:ffff:ffff:ffff", Reject(Rejected::Multicast)),
    ("2600::1", Reject(Rejected::Public)),
];

#[test]
fn boundary_table_production_policy() {
    let mut bad = Vec::new();
    for (a, want) in TABLE {
        let got = pre_auth(ip(a), LoopbackPolicy::PRODUCTION);
        if got != *want {
            bad.push(format!("{a}: 기대 {want:?} / 실제 {got:?}"));
        }
    }
    assert!(bad.is_empty(), "경계표 불일치 {}건:\n{}", bad.len(), bad.join("\n"));
    println!("경계표 {}행 통과(운영 정책)", TABLE.len());
}

/// 시험 정책은 루프백만 다르다 — 다른 줄은 운영과 같다.
#[test]
fn test_loopback_policy_only_changes_loopback() {
    assert!(!LoopbackPolicy::PRODUCTION.allows_loopback());
    assert!(LoopbackPolicy::TEST_LOOPBACK.allows_loopback());
    for (a, prod) in TABLE {
        let got = pre_auth(ip(a), LoopbackPolicy::TEST_LOOPBACK);
        let want = if *prod == Reject(Rejected::Loopback) { Pass(Range::Loopback) } else { *prod };
        assert_eq!(got, want, "{a}");
    }
    // 이 시험 빌드(기능 켬)의 정책은 시험 정책이다 — 운영 빌드는 PRODUCTION(검사기가 결과물에서 확인)
    assert_eq!(LoopbackPolicy::for_this_build(), LoopbackPolicy::TEST_LOOPBACK);
}

#[test]
fn stage0_unwraps_only_ipv4_mapped() {
    assert_eq!(normalize(ip("::ffff:10.1.2.3")), ip("10.1.2.3"));
    assert_eq!(normalize(ip("::10.1.2.3")), ip("::10.1.2.3"), "IPv4 호환은 풀지 않는다(to_ipv4 금지)");
    assert_eq!(normalize(ip("64:ff9b::10.1.2.3")), ip("64:ff9b::10.1.2.3"));
    assert_eq!(normalize(ip("10.1.2.3")), ip("10.1.2.3"));
}

#[test]
fn header_stage_td2_and_s16() {
    let ts = ip("100.101.102.103");
    let ts_v6 = ip("fd7a:115c:a1e0::5");
    let other_ts = ip("100.64.0.9");
    let lan = ip("192.168.0.5");
    // LAN·링크 로컬은 머리말과 무관하게 통과
    for h in [Header::Pairing, Header::Link] {
        assert!(after_header(Range::Private, lan, h, &TailscaleGate::CLOSED));
        assert!(after_header(Range::LinkLocal, ip("fe80::1"), h, &TailscaleGate::CLOSED));
    }
    // 목록 없음 = 닫힘(TD-2)
    for h in [Header::Pairing, Header::Link] {
        assert!(!after_header(Range::Cgnat, ts, h, &TailscaleGate::CLOSED));
        assert!(!after_header(Range::UniqueLocal, ts_v6, h, &TailscaleGate::CLOSED));
    }
    // ① trusted 기기의 마지막 주소 → 연결 머리말 통과, 다른 Tailscale 주소는 닫힘
    let trusted = [ts, ts_v6];
    let g = TailscaleGate { trusted_last_addresses: &trusted, manual_pairing_peers: &[], tailscale_pairing_enabled: false };
    assert!(after_header(Range::Cgnat, ts, Header::Link, &g));
    assert!(after_header(Range::UniqueLocal, ts_v6, Header::Link, &g));
    assert!(after_header(Range::Cgnat, ip("::ffff:100.101.102.103"), Header::Link, &g), "매핑 모양도 같은 주소");
    assert!(!after_header(Range::Cgnat, other_ts, Header::Link, &g));
    // 페어링 머리말은 S-16 체크 상자가 꺼져 있으면 목록에 있어도 닫힘
    assert!(!after_header(Range::Cgnat, ts, Header::Pairing, &g));
    // ② 직접 입력 시도 상대 + 체크 상자 켬 → 페어링 통과, 목록 밖은 체크 상자를 켜도 닫힘
    let manual = [other_ts];
    let g2 = TailscaleGate { trusted_last_addresses: &[], manual_pairing_peers: &manual, tailscale_pairing_enabled: true };
    assert!(after_header(Range::Cgnat, other_ts, Header::Pairing, &g2));
    assert!(!after_header(Range::Cgnat, ts, Header::Pairing, &g2));
    let g3 = TailscaleGate { trusted_last_addresses: &[], manual_pairing_peers: &manual, tailscale_pairing_enabled: false };
    assert!(!after_header(Range::Cgnat, other_ts, Header::Pairing, &g3));
}

#[test]
fn post_auth_cgnat_and_ula_need_manual_address() {
    for r in [Range::Cgnat, Range::UniqueLocal] {
        assert!(post_auth(r, Transport::ManualAddress));
        assert!(!post_auth(r, Transport::Lan));
        assert!(!post_auth(r, Transport::Relay));
    }
    for r in [Range::Private, Range::LinkLocal, Range::Loopback] {
        for t in Transport::ALL {
            assert!(post_auth(r, *t));
        }
    }
}

#[test]
fn pair_query_and_dial() {
    let p = LoopbackPolicy::PRODUCTION;
    assert!(pair_query_allowed(ip("192.168.1.2"), p));
    assert!(pair_query_allowed(ip("169.254.3.4"), p));
    assert!(!pair_query_allowed(ip("100.64.1.1"), p), "브로드캐스트는 Tailscale 을 건너가지 않는다");
    assert!(!pair_query_allowed(ip("fd7a:115c:a1e0::1"), p));
    assert!(!pair_query_allowed(ip("127.0.0.1"), p));
    assert!(pair_query_allowed(ip("127.0.0.1"), LoopbackPolicy::TEST_LOOPBACK));
    assert!(dial_allowed(&[ip("10.0.0.2"), ip("100.100.1.1")], p));
    assert!(!dial_allowed(&[ip("10.0.0.2"), ip("8.8.8.8")], p), "해석한 주소 중 하나라도 거부 범위면 걸지 않는다");
    assert!(!dial_allowed(&[], p));
    assert!(!dial_allowed(&[ip("::ffff:127.0.0.1")], p));
}
