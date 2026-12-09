//! 깨우기·켜짐 확인 (R5-T6 — PAIRING-SPEC v0.2.3 §10, §4.5, §8.1 `wake_relay_request`·`neighbor_probe_request`, MASTERPLAN-R5 D-9).
//!
//! - **매직 패킷**(§10.3, AMD 백서 원문 대조 DOC-ORACLE X-2): `0xFF`×6 ‖ MAC×16 = 102바이트, UDP 포트 9, 대상 서브넷 어댑터 주소에
//!   bind 한 소켓에서 그 서브넷 브로드캐스트 + 255.255.255.255(§4.5 — 주소 미지정 방송은 가상 어댑터로 샌다), 1초 간격 3회,
//!   MAC 이 여럿이면 전부. 보낼 MAC = 대상이 `state_request` 로 알려 준 **물리 어댑터** MAC 만(§10.3 O-#21 — 보내는 쪽이 고른다).
//! - **경로**(§10.1): 직접(이 PC 의 LAN 주소가 대상 `last_address` 와 같은 IPv4 서브넷) → 대행(`trusted`·지금 연결됨·상대가 이 PC 에
//!   `relay` 이상을 준 기기에 `wake_relay_request{target_device_id}` — MAC 을 싣지 않는다, P-13) → 둘 다 없으면 "깨울 수 있는 PC 가
//!   같은 네트워크에 없습니다"(AC-26).
//! - **대행 PC 규칙**(§10.2 — 남의 장비 조작 금지의 구조적 근거 G-5): 대상이 **대행 PC 자신의** `trusted` 기기여야 하고
//!   (`not_trusted_target`), MAC 은 **대행 PC 가 스스로 받아 둔 값만**(`no_mac_known`), 같은 서브넷 어댑터가 있어야 한다
//!   (`not_same_subnet`). 서브넷 훑기 없음.
//! - **켜짐 판정**(§10.4 ① — `ResolveIpNetEntry2` 1순위, 원문 대조는 아래): 성공 + 돌려받은 MAC = 대상 MAC → `yes` /
//!   `ERROR_BAD_NET_NAME` → `no` / 접근 거부 → `SendARP` 로 내려가되 **성공은 `unknown`**(캐시 거짓 양성), `ERROR_BAD_NET_NAME` → `no`
//!   / 그 밖 → `unknown`. 같은 서브넷임을 먼저 확인한 뒤에만 부른다.
//! - **켜짐 확인 90초**(§10.4): 10초마다 ① 켜짐(직접 = 판정, 대행 = `neighbor_probe_request`) ② pcdeck 응답(`state_request`).
//!   ①② 참 → `connected`, ① 만 → `powered_no_session`("켜짐 · 로그인 대기" — TD-5), 둘 다 확인 못 함 → `no_signal`, ① 을 얻을
//!   방법이 없음 → `unknown`. `wake_result` 1행.
//!
//! 공식 문서 대조(learn.microsoft.com, 2026-11-18 이 회차에 원문을 받아 대조 — **evidence=3**):
//! 1. `ResolveIpNetEntry2`(netioapi.h): "This function flushes any existing neighbor entry that matches the IP address on the
//!    interface and then resolves the physical address (MAC) address by sending ARP requests" · 입력은 `Address` 와 함께
//!    "at least one of … the InterfaceLuid or InterfaceIndex" · `SourceAddress` "used to select the interface to send the
//!    requests on" · 반환 `ERROR_BAD_NET_NAME` "returned if the network with the neighbor IP address is unreachable",
//!    `ERROR_INVALID_PARAMETER` 는 루프백 주소에도 · 성공 시 "PhysicalAddress and PhysicalAddressLength … initialized".
//!    권한 문구는 원문에 없다([미문서] — 접근 거부면 `SendARP` 로 내려간다, 사양 §10.4).
//! 2. `SendARP`(iphlpapi.h): "If the information requested is not in the ARP table on the local computer, then the SendARP
//!    function will cause an ARP request to be sent" — 표에 있으면 보내지 않는다(캐시 거짓 양성의 근거) · `ERROR_BAD_NET_NAME`
//!    "returned on Windows Vista and later when an ARP reply to the SendARP request was not received" · `pMacAddr` 는 ULONG 2개
//!    이상, `PhyAddrLen` 입력 = 버퍼 크기(6 이상) · `DestIP`·`SrcIP` 는 `IPAddr`(네트워크 바이트 순서).
//! 3. `MIB_IPNET_ROW2`: `Address`(SOCKADDR_INET)·`InterfaceIndex`·`InterfaceLuid`·`PhysicalAddress[32]`·`PhysicalAddressLength`
//!    ("The maximum value supported is 32 bytes")·`State`.

use std::io;
use std::net::{IpAddr, Ipv4Addr, SocketAddr, SocketAddrV4};
use std::time::Duration;

use windows::Win32::Foundation::{ERROR_ACCESS_DENIED, ERROR_BAD_NET_NAME, NO_ERROR};
use windows::Win32::NetworkManagement::IpHelper::{MIB_IPNET_ROW2, ResolveIpNetEntry2, SendARP};
use windows::Win32::Networking::WinSock::{AF_INET, IN_ADDR, IN_ADDR_0, SOCKADDR_IN, SOCKADDR_INET};

use crate::event_log::{self, Actor, EventKind, EventRecord, Level};
use crate::json::{Object, Value};
use crate::peers::handler::{Notice, parse_mac};
use crate::peers::net::{sock, udp};
use crate::peers::store::{self, DeviceRow};
use crate::peers::types::{MsgType, TrustState};
use crate::peers::{LanAddr, Permission, PeerCore, PeerError, Powered, lock, parse_addr, poll};

/// 매직 패킷 포트(§10.3 — UDP 9, RFC 863 버림).
pub const MAGIC_PORT: u16 = 9;
/// 보내는 횟수·간격(§10.3 — 1초 간격 3회).
pub const MAGIC_REPEAT: u32 = 3;
pub const MAGIC_GAP: Duration = Duration::from_secs(1);
/// 켜짐 확인(§10.4 — 90초, 10초마다).
pub const CONFIRM_MS: u64 = 90_000;
pub const CONFIRM_EVERY_MS: u64 = 10_000;

/// 매직 패킷 102바이트.
pub fn magic_packet(mac: &[u8; 6]) -> [u8; 102] {
    let mut p = [0xFFu8; 102];
    for i in 0..16 {
        p[6 + i * 6..12 + i * 6].copy_from_slice(mac);
    }
    p
}

/// 대행 거절 이유(§8.1 — 응답 `reason`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum RelayFail {
    NotTrustedTarget,
    NoMacKnown,
    NotSameSubnet,
}

impl RelayFail {
    pub const fn as_str(self) -> &'static str {
        match self {
            RelayFail::NotTrustedTarget => "not_trusted_target",
            RelayFail::NoMacKnown => "no_mac_known",
            RelayFail::NotSameSubnet => "not_same_subnet",
        }
    }
}

/// 기기의 저장 MAC(`mac_addresses_json` — 정확한 모양만. T4 `DeviceRow` 에는 이 열이 없어 따로 읽는다).
pub fn macs_of(core: &PeerCore, device_id: &str) -> Vec<[u8; 6]> {
    let raw: Option<String> = core.with_db(|db| {
        db.conn()
            .query_row("SELECT mac_addresses_json FROM devices WHERE device_id = ?1", [device_id], |r| r.get(0))
            .ok()
            .flatten()
    });
    let Some(raw) = raw else { return Vec::new() };
    let Ok(v) = crate::json::parse(&raw) else { return Vec::new() };
    v.as_array().map(|a| a.iter().filter_map(|x| x.as_str().and_then(parse_mac)).collect()).unwrap_or_default()
}

fn target_ipv4(row: &DeviceRow) -> Option<Ipv4Addr> {
    match row.last_address.as_deref().and_then(parse_addr)?.0 {
        IpAddr::V4(v) => Some(v),
        IpAddr::V6(v) => v.to_ipv4_mapped(),
    }
}

/// 같은 서브넷의 이 PC LAN 주소.
fn same_subnet(core: &PeerCore, ip: Ipv4Addr) -> Option<LanAddr> {
    core.env.lan_addrs().into_iter().find(|l| l.contains(ip))
}

/// 매직 패킷을 `src`(어댑터 주소)에서 보낸다 — 운영 [`crate::peers::SystemEnv`]. 시험 빌드 관문을 지난다.
pub(crate) fn send_datagrams(src: Ipv4Addr, targets: &[SocketAddr], packet: &[u8]) -> io::Result<usize> {
    let s = sock::bind_udp(SocketAddrV4::new(src, 0), true)?;
    Ok(targets.iter().filter(|t| udp::send_to(&s, packet, **t).is_ok()).count())
}

fn magic_targets(lan: &LanAddr) -> Vec<SocketAddr> {
    let mut v = Vec::with_capacity(2);
    if let Some(b) = lan.broadcast() {
        v.push(SocketAddr::V4(SocketAddrV4::new(b, MAGIC_PORT)));
    }
    v.push(SocketAddr::V4(SocketAddrV4::new(Ipv4Addr::BROADCAST, MAGIC_PORT)));
    v
}

/// 매직 패킷 3회(MAC 마다). 반환 = 보낸 어댑터 수(지금은 같은 서브넷 어댑터 1개).
fn send_magic_all(core: &PeerCore, lan: &LanAddr, macs: &[[u8; 6]]) -> usize {
    let targets = magic_targets(lan);
    let mut any = false;
    for round in 0..MAGIC_REPEAT {
        if round > 0 {
            std::thread::sleep(core.cfg.magic_gap);
        }
        for m in macs {
            if core.env.send_magic(lan.ip, &targets, &magic_packet(m)).is_ok_and(|n| n > 0) {
                any = true;
            }
        }
    }
    usize::from(any)
}

// ---------------------------------------------------------------- 대행 PC 쪽 (받는 쪽 ⑪)

/// `wake_relay_request` 실행(§10.2).
pub(crate) fn relay(core: &PeerCore, target_id: &str) -> Result<usize, RelayFail> {
    let row = core.with_db(|db| store::load_device(db.conn(), target_id)).ok().flatten();
    let row = match row {
        Some(r) if r.trust_state == TrustState::Trusted && !r.is_self => r,
        _ => return Err(RelayFail::NotTrustedTarget),
    };
    let macs = macs_of(core, target_id);
    if macs.is_empty() {
        return Err(RelayFail::NoMacKnown);
    }
    let lan = target_ipv4(&row).and_then(|ip| same_subnet(core, ip)).ok_or(RelayFail::NotSameSubnet)?;
    Ok(send_magic_all(core, &lan, &macs))
}

/// `neighbor_probe_request` 실행 — 대상이 자기 신뢰 기기이고 같은 서브넷일 때만 판정, 아니면 `unknown`.
pub(crate) fn probe_for_peer(core: &PeerCore, target_id: &str) -> Powered {
    let row = core.with_db(|db| store::load_device(db.conn(), target_id)).ok().flatten();
    let Some(row) = row.filter(|r| r.trust_state == TrustState::Trusted && !r.is_self) else { return Powered::Unknown };
    let Some(ip) = target_ipv4(&row) else { return Powered::Unknown };
    let Some(lan) = same_subnet(core, ip) else { return Powered::Unknown };
    core.env.probe_power(&lan, ip, &macs_of(core, target_id))
}

// ---------------------------------------------------------------- 운영 켜짐 판정 (§10.4)

fn sockaddr_v4(ip: Ipv4Addr) -> SOCKADDR_IN {
    SOCKADDR_IN {
        sin_family: AF_INET,
        sin_port: 0,
        sin_addr: IN_ADDR { S_un: IN_ADDR_0 { S_addr: u32::from_ne_bytes(ip.octets()) } },
        sin_zero: [0; 8],
    }
}

/// `ResolveIpNetEntry2` 1순위 → 접근 거부면 `SendARP`(성공 = `unknown`). 실제 ARP 를 낸다 — 시험 빌드는 관문이 막는다.
pub(crate) fn system_probe(via: &LanAddr, target: Ipv4Addr, macs: &[[u8; 6]]) -> Powered {
    if sock::check_target(IpAddr::V4(target)).is_err() || sock::check_target(IpAddr::V4(via.ip)).is_err() {
        return Powered::Unknown;
    }
    let mut row = MIB_IPNET_ROW2::default();
    row.Address = SOCKADDR_INET { Ipv4: sockaddr_v4(target) };
    row.InterfaceIndex = via.if_index;
    let src = SOCKADDR_INET { Ipv4: sockaddr_v4(via.ip) };
    // SAFETY: row 는 Address·InterfaceIndex 를 채운 유효한 구조체, src 는 호출 동안 살아 있는 출발 주소.
    let rc = unsafe { ResolveIpNetEntry2(&mut row, Some(&src)) };
    if rc == NO_ERROR {
        let len = (row.PhysicalAddressLength as usize).min(row.PhysicalAddress.len());
        let got = &row.PhysicalAddress[..len];
        return if len == 6 && macs.iter().any(|m| m[..] == *got) { Powered::Yes } else { Powered::Unknown };
    }
    if rc == ERROR_BAD_NET_NAME {
        return Powered::No;
    }
    if rc != ERROR_ACCESS_DENIED {
        return Powered::Unknown;
    }
    let mut buf = [0u32; 2];
    let mut len: u32 = 8;
    // SAFETY: 8바이트 출력 버퍼(ULONG 2개 — 원문 "at least two ULONG elements")와 그 크기.
    let rc = unsafe {
        SendARP(
            u32::from_ne_bytes(target.octets()),
            u32::from_ne_bytes(via.ip.octets()),
            buf.as_mut_ptr().cast(),
            &mut len,
        )
    };
    if rc == ERROR_BAD_NET_NAME.0 { Powered::No } else { Powered::Unknown }
}

// ---------------------------------------------------------------- 요청자 쪽 (§10.1·§10.4)

/// 깨우기 경로.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Route {
    Direct(LanAddr),
    Relay(String),
}

impl Route {
    pub fn name(&self) -> &'static str {
        match self {
            Route::Direct(_) => "direct",
            Route::Relay(_) => "relay",
        }
    }
}

/// 진행 중·끝난 깨우기(화면 — `peers.list` 의 `wake`).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct WakeState {
    pub route: &'static str,
    pub started_ms: u64,
    /// 끝나면 `connected`·`powered_no_session`·`no_signal`·`unknown`.
    pub outcome: Option<&'static str>,
}

/// 경로 고르기(§10.1). MAC 을 모르면 `Err`("한 번 켜져 연결된 뒤에야 깨울 수 있습니다"), 경로가 없으면 `Err`(AC-26).
pub fn route_for(core: &PeerCore, target: &DeviceRow) -> Result<Route, PeerError> {
    if macs_of(core, &target.device_id).is_empty() {
        return Err(PeerError::WrongState("peers.err.wake_not_yet"));
    }
    if let Some(lan) = target_ipv4(target).and_then(|ip| same_subnet(core, ip)) {
        return Ok(Route::Direct(lan));
    }
    let rows = core.with_db(|db| store::load_all(db.conn())).unwrap_or_default();
    let relay = rows.iter().find(|r| {
        !r.is_self
            && r.device_id != target.device_id
            && r.trust_state == TrustState::Trusted
            && r.perm_me_to_peer.allows(Permission::Relay)
            && poll::status_of(core, &r.device_id).online == Some(true)
    });
    match relay {
        Some(r) => Ok(Route::Relay(r.device_id.clone())),
        None => Err(PeerError::WrongState("peers.err.wake_none")),
    }
}

fn target_obj(target_id: &str) -> Object {
    let mut o = Object::new();
    o.insert("target_device_id".into(), Value::from(target_id));
    o
}

/// ① 켜짐 한 번(직접 = 판정, 대행 = `neighbor_probe_request`).
fn powered_once(core: &PeerCore, route: &Route, target: &DeviceRow) -> Option<Powered> {
    match route {
        Route::Direct(lan) => target_ipv4(target).map(|ip| core.env.probe_power(lan, ip, &macs_of(core, &target.device_id))),
        Route::Relay(r) => poll::request(core, r, MsgType::NeighborProbeRequest, target_obj(&target.device_id))
            .ok()
            .and_then(|rep| rep.payload.get("powered").and_then(Value::as_str).and_then(Powered::parse)),
    }
}

/// [켜져 있는지 확인](§11 — 사용자가 눌렀을 때만).
pub fn probe_power(core: &PeerCore, target_id: &str) -> Result<(Powered, &'static str), PeerError> {
    let row = core.with_db(|db| store::load_device(db.conn(), target_id)).ok().flatten().ok_or(PeerError::NotFound)?;
    let route = route_for(core, &row)?;
    Ok((powered_once(core, &route, &row).unwrap_or(Powered::Unknown), route.name()))
}

/// [깨우기] — 보내고(직접·대행) 90초 확인을 배경에서 돈다. 반환 = 경로 이름.
pub fn wake(core: &PeerCore, target_id: &str) -> Result<&'static str, PeerError> {
    let row = core.with_db(|db| store::load_device(db.conn(), target_id)).ok().flatten().ok_or(PeerError::NotFound)?;
    if row.trust_state != TrustState::Trusted || row.is_self {
        return Err(PeerError::WrongState("peers.err.wake_connected_only"));
    }
    let route = route_for(core, &row)?;
    match &route {
        Route::Direct(lan) => {
            let macs = macs_of(core, target_id);
            if send_magic_all(core, lan, &macs) == 0 {
                return Err(PeerError::Unreachable);
            }
        }
        Route::Relay(r) => {
            let rep = poll::request(core, r, MsgType::WakeRelayRequest, target_obj(target_id))?;
            if rep.payload.get("sent").and_then(Value::as_bool) != Some(true) {
                return Err(PeerError::WrongState("peers.err.wake_relay_failed"));
            }
        }
    }
    let name = route.name();
    let started = core.mono_ms();
    lock(&core.wakes).insert(target_id.to_owned(), WakeState { route: name, started_ms: started, outcome: None });
    let Some(me) = core.arc() else { return Ok(name) };
    let id = target_id.to_owned();
    let _ = std::thread::Builder::new().name("pcdeck-peer-wake".into()).spawn(move || confirm(&me, &id, route, row, started));
    Ok(name)
}

/// 켜짐 확인 90초(§10.4) — 단조 시계로 잰다(시험은 주입 시계를 앞으로 민다).
fn confirm(core: &PeerCore, target_id: &str, route: Route, row: DeviceRow, started: u64) {
    let mut powered_seen = false;
    let mut probe_possible = false;
    let mut next = started;
    let outcome = loop {
        if core.is_stopping() {
            return;
        }
        let now = core.mono_ms();
        if now >= next {
            next = now + CONFIRM_EVERY_MS;
            if let Some(p) = powered_once(core, &route, &row) {
                probe_possible |= p != Powered::Unknown;
                powered_seen |= p == Powered::Yes;
            }
            if poll::poll_now(core, target_id).is_ok() {
                break "connected";
            }
        }
        if now.saturating_sub(started) >= CONFIRM_MS {
            break if powered_seen {
                "powered_no_session"
            } else if probe_possible {
                "no_signal"
            } else {
                "unknown"
            };
        }
        std::thread::sleep(Duration::from_millis(50));
    };
    let waited = i64::try_from(core.mono_ms().saturating_sub(started) / 1000).unwrap_or(0);
    let rec = EventRecord::new(EventKind::WakeResult, if outcome == "connected" { Level::Info } else { Level::Warn }, Actor::User, core.wall_ms())
        .subject(format!("device:{target_id}"))
        .detail("route", route.name())
        .detail("outcome", outcome)
        .detail("waited_sec", waited);
    core.with_db(|db| {
        let _ = event_log::write(db.conn(), &rec);
    });
    if let Some(w) = lock(&core.wakes).get_mut(target_id) {
        w.outcome = Some(outcome);
    }
    core.notify(Notice::WakeResult { outcome, route: route.name() }, Some(target_id));

}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn magic_packet_layout() {
        let mac = [0x02, 0x11, 0x22, 0x33, 0x44, 0x55];
        let p = magic_packet(&mac);
        assert_eq!(p.len(), 102);
        assert_eq!(&p[..6], &[0xFF; 6]);
        for i in 0..16 {
            assert_eq!(&p[6 + i * 6..12 + i * 6], &mac);
        }
    }
}
