//! 허용 주소 판정 (PAIRING-SPEC v0.2.3 §4.2·§4.6, 03 IF-03 표, MASTERPLAN-R5 D-6) — 순수 함수(소켓·DB 없음).
//!
//! 단계(검토서 1b N-11 ① 의 나눔 그대로):
//! - **0단계 정규화** [`normalize`]: IPv4 매핑 IPv6(`::ffff:0:0/96`)를 IPv4 로 푼다(듀얼 스택 소켓에서 IPv4 상대가 이 모양으로
//!   온다 — DOC-ORACLE W-3, 사양 O-#18). `Ipv6Addr::to_ipv4_mapped` 만 쓴다 — `to_ipv4` 는 IPv4 호환 `::a.b.c.d` 까지 풀어
//!   거부 범위가 통과 범위로 새기 때문이다.
//! - **1단계 사전 판정** [`pre_auth`]: 연결 수락 직후, **바이트를 하나도 읽기 전**. 범위만 본다.
//! - **2단계 머리말 판정** [`after_header`]: 6바이트 머리말(`P` 페어링 / `L` 연결) 직후. CGNAT(100.64/10)·고유 로컬(fc00::/7)
//!   출발은 TD-2(제품 결정 2026-11-18 — "연결된 내 기기만": `trusted` 기기의 마지막 주소 또는 [주소 직접 입력]으로 시작한
//!   페어링 시도의 상대 주소)와 S-16(페어링 머리말은 호스트가 "Tailscale 주소로 받기" 를 켠 대기에서만)을 함께 적용한다.
//! - **인증 뒤 판정** [`post_auth`]: IK 로 상대 키를 안 뒤. CGNAT·고유 로컬은 그 기기의 `transport='manual_address'` 만.
//!
//! 범위 표(경계값 시험 = `tests/peers_addr.rs` — 모든 범위의 시작−1·시작·끝·끝+1):
//!
//! | 범위 | 사전 판정 |
//! |---|---|
//! | RFC1918 10/8 · 172.16/12 · 192.168/16 | 통과 [`Range::Private`] |
//! | 링크 로컬 169.254/16 · fe80::/10 | 통과 [`Range::LinkLocal`] |
//! | 고유 로컬 fc00::/7 | 통과 [`Range::UniqueLocal`] (2단계·인증 뒤 판정 = CGNAT 과 같은 규칙 — 사양 P-4, security-head 동의) |
//! | CGNAT 100.64/10 | 통과 [`Range::Cgnat`] |
//! | 루프백 127/8 · ::1 · (매핑된 ::ffff:127/104) | 운영 빌드 **거부**, 시험 기능 `test-loopback` 빌드의 시험 정책만 통과 |
//! | NAT64 64:ff9b::/96 · 6to4 2002::/16 · Teredo 2001::/32 · IPv4 호환 ::/96(:: · ::1 제외) | **거부**(안에 사설 IPv4 를 품어도 풀지 않음 — T10-9) |
//! | 0.0.0.0/8 · :: · 멀티캐스트 224/4 · ff00::/8 · 240/4(255.255.255.255 포함) · 그 밖(공인) | **거부** |
//!
//! 루프백 허용은 판정 함수의 **인자**([`LoopbackPolicy`])다 — 허용 값([`LoopbackPolicy::TEST_LOOPBACK`])은 cargo 기능
//! `test-loopback` 빌드에만 있다(R2c `fake-judge` 와 같은 방식, 검사기가 release 결과물에 흔적이 없음을 확인). 그래서 기능이
//! 켜진 `cargo test` 에서도 운영 정책([`LoopbackPolicy::PRODUCTION`])의 거부를 시험할 수 있다.

use std::net::{IpAddr, Ipv4Addr, Ipv6Addr};

use super::types::Transport;

/// 사전 판정을 통과한 범위.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Range {
    /// RFC1918.
    Private,
    /// 169.254/16 · fe80::/10.
    LinkLocal,
    /// fc00::/7 (Tailscale IPv6 포함).
    UniqueLocal,
    /// 100.64/10 (CGNAT·Tailscale).
    Cgnat,
    /// 127/8 · ::1 — 시험 정책에서만 통과.
    Loopback,
}

/// 사전 판정 거부 이유(기록은 `peer_rejected{reason:'address'}` 하나로 묶인다 — 이 구분은 시험·진단용).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Rejected {
    /// 공인 주소·그 밖.
    Public,
    /// 0.0.0.0/8 · `::`.
    Unspecified,
    /// 224/4 · ff00::/8.
    Multicast,
    /// 240/4 (255.255.255.255 포함).
    Reserved,
    /// 운영 빌드의 루프백.
    Loopback,
    /// 64:ff9b::/96.
    Nat64,
    /// 2002::/16.
    SixToFour,
    /// 2001::/32.
    Teredo,
    /// ::/96 (`::`·`::1` 제외).
    Ipv4Compatible,
}

/// 사전 판정 결과.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum PreAuth {
    Pass(Range),
    Reject(Rejected),
}

/// 루프백을 받는가. 운영 값만 늘 있고, 허용 값은 `test-loopback` 기능 빌드에만 있다.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct LoopbackPolicy {
    allow: bool,
}

impl LoopbackPolicy {
    /// 운영: 루프백 거부(사양 §4.2).
    pub const PRODUCTION: LoopbackPolicy = LoopbackPolicy { allow: false };
    /// 시험 전용: 한 PC 두 인스턴스 시험의 루프백 허용(사양 §19).
    #[cfg(feature = "test-loopback")]
    pub const TEST_LOOPBACK: LoopbackPolicy = LoopbackPolicy { allow: true };

    /// 이 빌드의 정책 — 운영 결과물은 언제나 [`Self::PRODUCTION`].
    pub const fn for_this_build() -> LoopbackPolicy {
        #[cfg(feature = "test-loopback")]
        return Self::TEST_LOOPBACK;
        #[cfg(not(feature = "test-loopback"))]
        return Self::PRODUCTION;
    }

    pub const fn allows_loopback(self) -> bool {
        self.allow
    }
}

/// 0단계: IPv4 매핑 IPv6 → IPv4. 그 밖은 그대로.
pub fn normalize(addr: IpAddr) -> IpAddr {
    match addr {
        IpAddr::V6(v6) => match v6.to_ipv4_mapped() {
            Some(v4) => IpAddr::V4(v4),
            None => IpAddr::V6(v6),
        },
        v4 => v4,
    }
}

/// 0~1단계: 정규화한 뒤 범위 판정. 바이트를 읽기 전에 부른다.
pub fn pre_auth(addr: IpAddr, policy: LoopbackPolicy) -> PreAuth {
    let verdict = match normalize(addr) {
        IpAddr::V4(v4) => classify_v4(v4),
        IpAddr::V6(v6) => classify_v6(v6),
    };
    match verdict {
        PreAuth::Pass(Range::Loopback) if !policy.allows_loopback() => PreAuth::Reject(Rejected::Loopback),
        v => v,
    }
}

fn v4_in(a: Ipv4Addr, net: [u8; 4], prefix: u32) -> bool {
    let mask = if prefix == 0 { 0 } else { u32::MAX << (32 - prefix) };
    (u32::from(a) & mask) == (u32::from(Ipv4Addr::from(net)) & mask)
}

fn v6_in(a: Ipv6Addr, net: Ipv6Addr, prefix: u32) -> bool {
    let mask = if prefix == 0 { 0 } else { u128::MAX << (128 - prefix) };
    (u128::from(a) & mask) == (u128::from(net) & mask)
}

fn classify_v4(a: Ipv4Addr) -> PreAuth {
    use PreAuth::{Pass, Reject};
    if v4_in(a, [0, 0, 0, 0], 8) {
        Reject(Rejected::Unspecified)
    } else if v4_in(a, [10, 0, 0, 0], 8) || v4_in(a, [172, 16, 0, 0], 12) || v4_in(a, [192, 168, 0, 0], 16) {
        Pass(Range::Private)
    } else if v4_in(a, [100, 64, 0, 0], 10) {
        Pass(Range::Cgnat)
    } else if v4_in(a, [127, 0, 0, 0], 8) {
        Pass(Range::Loopback)
    } else if v4_in(a, [169, 254, 0, 0], 16) {
        Pass(Range::LinkLocal)
    } else if v4_in(a, [224, 0, 0, 0], 4) {
        Reject(Rejected::Multicast)
    } else if v4_in(a, [240, 0, 0, 0], 4) {
        Reject(Rejected::Reserved)
    } else {
        Reject(Rejected::Public)
    }
}

fn classify_v6(a: Ipv6Addr) -> PreAuth {
    use PreAuth::{Pass, Reject};
    if a == Ipv6Addr::UNSPECIFIED {
        Reject(Rejected::Unspecified)
    } else if a == Ipv6Addr::LOCALHOST {
        Pass(Range::Loopback)
    } else if v6_in(a, Ipv6Addr::UNSPECIFIED, 96) {
        Reject(Rejected::Ipv4Compatible)
    } else if v6_in(a, Ipv6Addr::new(0x64, 0xff9b, 0, 0, 0, 0, 0, 0), 96) {
        Reject(Rejected::Nat64)
    } else if v6_in(a, Ipv6Addr::new(0x2002, 0, 0, 0, 0, 0, 0, 0), 16) {
        Reject(Rejected::SixToFour)
    } else if v6_in(a, Ipv6Addr::new(0x2001, 0, 0, 0, 0, 0, 0, 0), 32) {
        Reject(Rejected::Teredo)
    } else if v6_in(a, Ipv6Addr::new(0xfc00, 0, 0, 0, 0, 0, 0, 0), 7) {
        Pass(Range::UniqueLocal)
    } else if v6_in(a, Ipv6Addr::new(0xfe80, 0, 0, 0, 0, 0, 0, 0), 10) {
        Pass(Range::LinkLocal)
    } else if v6_in(a, Ipv6Addr::new(0xff00, 0, 0, 0, 0, 0, 0, 0), 8) {
        Reject(Rejected::Multicast)
    } else {
        Reject(Rejected::Public)
    }
}

/// 연결 머리말 종류(사양 §4.3 — `P` 페어링 / `L` 연결).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Header {
    Pairing,
    Link,
}

/// 2단계 판정 입력 — Tailscale 대역(CGNAT·고유 로컬) 출발 연결의 허용 근거. 값은 호출자(T5·T6)가 DB·대기 상태에서 채운다.
#[derive(Clone, Copy, Debug)]
pub struct TailscaleGate<'a> {
    /// `trusted` 기기의 `last_address` 들(TD-2 ①). `pending`·`revoked` 는 넣지 않는다(사양 §4.6).
    pub trusted_last_addresses: &'a [IpAddr],
    /// 사용자가 [주소 직접 입력]으로 시작한 진행 중 페어링 시도의 상대 주소들(TD-2 ②).
    pub manual_pairing_peers: &'a [IpAddr],
    /// 호스트가 이번 대기에서 "Tailscale 주소로 받기" 를 켰는가(S-16 — 페어링 머리말에만 적용).
    pub tailscale_pairing_enabled: bool,
}

impl TailscaleGate<'_> {
    pub const CLOSED: TailscaleGate<'static> =
        TailscaleGate { trusted_last_addresses: &[], manual_pairing_peers: &[], tailscale_pairing_enabled: false };
}

/// 2단계: 머리말을 읽은 직후. `range` 는 [`pre_auth`] 가 통과시킨 범위, `addr` 는 같은 주소(정규화 전후 무관).
/// - 사설·링크 로컬·(시험)루프백: 통과.
/// - CGNAT·고유 로컬: TD-2 — 주소가 `trusted_last_addresses` 또는 `manual_pairing_peers` 에 있어야 하고, 페어링 머리말이면
///   추가로 `tailscale_pairing_enabled`(S-16). 둘 다 만족하지 않으면 무응답(§13).
pub fn after_header(range: Range, addr: IpAddr, header: Header, gate: &TailscaleGate<'_>) -> bool {
    match range {
        Range::Private | Range::LinkLocal | Range::Loopback => true,
        Range::Cgnat | Range::UniqueLocal => {
            let a = normalize(addr);
            let listed = gate.trusted_last_addresses.iter().chain(gate.manual_pairing_peers).any(|x| normalize(*x) == a);
            listed && (header == Header::Link || gate.tailscale_pairing_enabled)
        }
    }
}

/// 머리말 판정 전체 = [`after_header`] + 대기 조건 + **Tailscale 첫 페어링 창**(CTO 결정 2026-11-18 ① — T5 가 `net::tcp::header_allowed`
/// 에서 `after_header` 위에 얹은 규칙을 R5-T6 에서 이 파일로 합침. R5-T6b 부터 `header_allowed` 는 이 함수를 부르기만 한다 —
/// 수신기의 실제 판정 경로가 이 함수 하나):
/// - 페어링 머리말은 유효한 페어링 대기(`pairing_wait`)가 있을 때만(§4.3).
/// - 대기 중이고 그 대기에서 "Tailscale 주소로 받기" 를 켰으면(`gate.tailscale_pairing_enabled`) **미등록 100.64/10** 의 페어링
///   머리말도 받는다 — 호스트는 Tailscale 로 처음 페어링하는 상대의 주소를 미리 알 수 없다. 대기가 끝나면 다시 "연결된 내 기기만"
///   (TD-2). fc00::/7 에는 적용하지 않는다(결정문이 100.64/10 만 말한다 — 더 엄격).
/// - 그 밖은 [`after_header`] 그대로.
///
/// [`after_header`] 의 의미는 바꾸지 않았다(T4 시험이 "미등록 + 받기 켬 = 거부" 를 그 함수의 단독 의미로 고정한다).
pub fn header_gate(range: Range, addr: IpAddr, header: Header, gate: &TailscaleGate<'_>, pairing_wait: bool) -> bool {
    if header == Header::Pairing && !pairing_wait {
        return false;
    }
    if header == Header::Pairing && range == Range::Cgnat && gate.tailscale_pairing_enabled {
        return true;
    }
    after_header(range, addr, header, gate)
}

/// 인증 뒤 판정(처리 순서 ④): CGNAT·고유 로컬 출발은 그 기기가 `transport='manual_address'` 일 때만.
pub fn post_auth(range: Range, device_transport: Transport) -> bool {
    match range {
        Range::Cgnat | Range::UniqueLocal => device_transport == Transport::ManualAddress,
        Range::Private | Range::LinkLocal | Range::Loopback => true,
    }
}

/// UDP `PAIR_QUERY` 에 응답해도 되는 발신자인가 — 사설·링크 로컬만(사양 §4.2 — 브로드캐스트는 Tailscale 을 건너가지 않는다).
pub fn pair_query_allowed(addr: IpAddr, policy: LoopbackPolicy) -> bool {
    matches!(pre_auth(addr, policy), PreAuth::Pass(Range::Private | Range::LinkLocal | Range::Loopback))
}

/// 걸 때(사양 §4.2 "걸 때도 같은 표"): 대상이 거부 범위면 연결하지 않는다(`ADDRESS_NOT_ALLOWED`). 이름을 해석한 주소가
/// 여럿이면 **모두** 허용 범위여야 한다. 빈 목록은 거짓.
pub fn dial_allowed(addrs: &[IpAddr], policy: LoopbackPolicy) -> bool {
    !addrs.is_empty() && addrs.iter().all(|a| matches!(pre_auth(*a, policy), PreAuth::Pass(_)))
}
