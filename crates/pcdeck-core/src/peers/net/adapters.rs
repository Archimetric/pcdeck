//! 어댑터 주소 열거와 bind 계획 (PAIRING-SPEC §4.5·§4.6·§5.1·§10.3 필터, S7A E-3·E-13).
//!
//! - 열거: `GetAdaptersAddresses(AF_UNSPEC, 애니캐스트·멀티캐스트·DNS 서버·친근한 이름 생략)` — 문서 권장대로 15 KB 버퍼로 시작,
//!   `ERROR_BUFFER_OVERFLOW` 면 돌려준 크기로 다시(최대 3번). 유니캐스트 주소는 중복 주소 검사가 끝난 것(`DadState` = Preferred)만.
//! - **물리 어댑터** = `IfType` 6(이더넷) 또는 71(IEEE 802.11) **이면서** `GetIfEntry2` 의 `ConnectorPresent`(비트 2)가 켜진 것
//!   (사양 §10.3 O-#21). S7A E-13 실측: WSL vEthernet = 6·False, Tailscale = 53·False, 물리 유선 = 6·True, 물리 무선 = 71·True,
//!   WAN 미니포트 = 6·False — `IfType` 만으로는 WSL 을 못 거른다. (`collector::netif` 는 `HardwareInterface`(비트 0)를 본다 —
//!   목적이 다르다: 계측 이중 합산 방지. 이 판정과 섞지 않는다.)
//! - **Tailscale 주소** = 물리가 아닌, 켜진 어댑터의 100.64/10 IPv4 주소. 같은 대역을 쓰는 다른 VPN 도 여기 든다(이름으로 가리지
//!   않는다 — 어댑터 이름은 바뀔 수 있다). Tailscale IPv6(fd7a:115c:a1e0::/48)에는 기본으로 bind 하지 않는다(CTO 결정 ① 의 창이
//!   100.64/10 만 말하고, 수신 표면을 IPv4 하나로 줄인다 — 회차 보고의 사양 차이).
//! - **LAN 주소** = 물리 어댑터의, 켜진, 사설(RFC1918)·링크 로컬 IPv4 주소. IPv6 LAN 주소에는 bind 하지 않는다(발견은 IPv4 방송뿐,
//!   링크 로컬 IPv6 는 범위 ID 가 필요).

use std::io;
use std::net::{IpAddr, Ipv4Addr, Ipv6Addr, SocketAddr, SocketAddrV4};

use windows::Win32::NetworkManagement::IpHelper::{
    GAA_FLAG_SKIP_ANYCAST, GAA_FLAG_SKIP_DNS_SERVER, GAA_FLAG_SKIP_FRIENDLY_NAME, GAA_FLAG_SKIP_MULTICAST, GetAdaptersAddresses,
    GetIfEntry2, IP_ADAPTER_ADDRESSES_LH, MIB_IF_ROW2,
};
use windows::Win32::NetworkManagement::Ndis::IfOperStatusUp;
use windows::Win32::Networking::WinSock::{AF_UNSPEC, IpDadStatePreferred};

use super::SocketPlan;
use super::sock::from_sockaddr;
use crate::peers::addr::{self, LoopbackPolicy, PreAuth, Range};

/// `IF_TYPE_ETHERNET_CSMACD`.
pub const IF_TYPE_ETHERNET: u32 = 6;
/// `IF_TYPE_IEEE80211`.
pub const IF_TYPE_WIFI: u32 = 71;
/// `IF_TYPE_PROP_VIRTUAL` — Tailscale(Wintun) 가상 어댑터의 종류(R5-T9 실측 2026-11-19: 두 PC 모두 53 "Tailscale Tunnel").
pub const IF_TYPE_PROP_VIRTUAL: u32 = 53;
/// `MIB_IF_ROW2.InterfaceAndOperStatusFlags` 의 `ConnectorPresent` 비트(세 번째 비트 필드 — HardwareInterface·FilterInterface 다음).
pub const CONNECTOR_PRESENT_BIT: u8 = 0x04;

const WORKING_BUFFER_BYTES: usize = 15 * 1024;
const ERROR_BUFFER_OVERFLOW: u32 = 111;

/// 어댑터 하나(필요한 칸만).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct AdapterInfo {
    pub if_index: u32,
    pub luid: u64,
    pub if_type: u32,
    /// `OperStatus == IfOperStatusUp`.
    pub up: bool,
    /// `GetIfEntry2` 의 `ConnectorPresent`. 읽지 못하면 `None`(물리로 보지 않는다).
    pub connector_present: Option<bool>,
    /// 하드웨어 주소(길이 그대로 — 이더넷·Wi-Fi 는 6).
    pub mac: Vec<u8>,
    /// (주소, 접두 길이).
    pub ipv4: Vec<(Ipv4Addr, u8)>,
    pub ipv6: Vec<Ipv6Addr>,
}

impl AdapterInfo {
    /// 물리 어댑터인가(사양 §10.3 필터).
    pub fn is_physical(&self) -> bool {
        is_physical(self.if_type, self.connector_present)
    }
}

/// 물리 어댑터 판정(순수): `IfType` 6·71 이면서 `ConnectorPresent`.
pub fn is_physical(if_type: u32, connector_present: Option<bool>) -> bool {
    matches!(if_type, IF_TYPE_ETHERNET | IF_TYPE_WIFI) && connector_present == Some(true)
}

/// `MIB_IF_ROW2` 플래그 바이트에서 `ConnectorPresent`.
pub fn connector_present_from_flags(flags: u8) -> bool {
    flags & CONNECTOR_PRESENT_BIT != 0
}

/// 서브넷 브로드캐스트 주소. 접두 31·32(점대점·호스트 경로)와 0 은 없음.
pub fn subnet_broadcast(ip: Ipv4Addr, prefix: u8) -> Option<Ipv4Addr> {
    if prefix == 0 || prefix > 30 {
        return None;
    }
    let host_mask = u32::MAX >> prefix;
    Some(Ipv4Addr::from(u32::from(ip) | host_mask))
}

/// Tailscale(CGNAT) IPv4 주소 — **가상 어댑터(`IfType` 53)** 이면서 켜진 어댑터의 100.64/10.
/// T10 F-5: "물리가 아님" 만으로는 이동통신(WWAN, `IfType` 243·244)의 통신사 CGNAT 주소가 여기 들어 수신 소켓이 열릴 수 있었다.
pub fn tailscale_ipv4(adapters: &[AdapterInfo]) -> Vec<Ipv4Addr> {
    let mut out: Vec<Ipv4Addr> = adapters
        .iter()
        .filter(|a| a.up && !a.is_physical() && a.if_type == IF_TYPE_PROP_VIRTUAL)
        .flat_map(|a| a.ipv4.iter().map(|(ip, _)| *ip))
        .filter(|ip| addr::pre_auth(IpAddr::V4(*ip), LoopbackPolicy::PRODUCTION) == PreAuth::Pass(Range::Cgnat))
        .collect();
    out.sort();
    out.dedup();
    out
}

/// LAN IPv4 주소(주소, 접두) — 물리·켜짐·사설 또는 링크 로컬.
pub fn lan_ipv4(adapters: &[AdapterInfo]) -> Vec<(Ipv4Addr, u8)> {
    let mut out: Vec<(Ipv4Addr, u8)> = adapters
        .iter()
        .filter(|a| a.up && a.is_physical())
        .flat_map(|a| a.ipv4.iter().copied())
        .filter(|(ip, _)| {
            matches!(
                addr::pre_auth(IpAddr::V4(*ip), LoopbackPolicy::PRODUCTION),
                PreAuth::Pass(Range::Private | Range::LinkLocal)
            )
        })
        .collect();
    out.sort();
    out.dedup();
    out
}

/// 수신 소켓 계획(§4.6 제품 결정): TCP = Tailscale IPv4 (+ `lan_enabled` 면 LAN IPv4), UDP = `lan_enabled` 일 때만 LAN IPv4.
/// **`lan_enabled` 가 거짓이면 LAN 주소에 소켓이 없다**(방화벽 창 없음·카페 노출 없음).
pub fn plan(adapters: &[AdapterInfo], lan_enabled: bool) -> SocketPlan {
    let mut tcp: Vec<IpAddr> = tailscale_ipv4(adapters).into_iter().map(IpAddr::V4).collect();
    let mut udp = Vec::new();
    if lan_enabled {
        for (ip, _) in lan_ipv4(adapters) {
            tcp.push(IpAddr::V4(ip));
            udp.push(ip);
        }
    }
    SocketPlan { tcp, udp }
}

/// 방송 송신 계획(§4.5 "보내기도 어댑터 주소에 bind", §5.1 O-#20): 물리 LAN 주소마다 (그 주소에 bind 할 출발 주소, 목적지들 =
/// 서브넷 브로드캐스트 + 255.255.255.255, 같은 `port`). 주소 미지정 255.255.255.255 는 WSL 가상 어댑터로만 나갔다(S7A W-2).
pub fn broadcast_targets(adapters: &[AdapterInfo], port: u16) -> Vec<(Ipv4Addr, Vec<SocketAddr>)> {
    lan_ipv4(adapters)
        .into_iter()
        .map(|(ip, prefix)| {
            let mut dst = Vec::with_capacity(2);
            if let Some(b) = subnet_broadcast(ip, prefix) {
                dst.push(SocketAddr::V4(SocketAddrV4::new(b, port)));
            }
            dst.push(SocketAddr::V4(SocketAddrV4::new(Ipv4Addr::BROADCAST, port)));
            (ip, dst)
        })
        .collect()
}

/// 물리 어댑터의 MAC(6바이트)들 — `state_request` 의 `mac_addresses[]`·매직 패킷 대상(§10.3 "보낼 MAC = 물리 어댑터만", T6).
pub fn physical_macs(adapters: &[AdapterInfo]) -> Vec<[u8; 6]> {
    let mut out: Vec<[u8; 6]> = adapters
        .iter()
        .filter(|a| a.is_physical())
        .filter_map(|a| <[u8; 6]>::try_from(a.mac.as_slice()).ok())
        .filter(|m| m.iter().any(|b| *b != 0))
        .collect();
    out.sort();
    out.dedup();
    out
}

/// 이 PC 의 어댑터 목록(읽기 전용 조회).
pub fn enumerate() -> io::Result<Vec<AdapterInfo>> {
    // 정렬: IP_ADAPTER_ADDRESSES 는 8바이트 정렬 칸(u64)을 가진다 — u64 버퍼로 잡는다.
    let mut words = WORKING_BUFFER_BYTES.div_ceil(8);
    for _ in 0..3 {
        let mut buf: Vec<u64> = vec![0; words];
        let mut size = (words * 8) as u32;
        let flags = GAA_FLAG_SKIP_ANYCAST | GAA_FLAG_SKIP_MULTICAST | GAA_FLAG_SKIP_DNS_SERVER | GAA_FLAG_SKIP_FRIENDLY_NAME;
        // SAFETY: buf 는 size 바이트, 함수가 그 안에 연결 목록을 쓴다.
        let rc = unsafe {
            GetAdaptersAddresses(
                u32::from(AF_UNSPEC.0),
                flags,
                None,
                Some(buf.as_mut_ptr().cast::<IP_ADAPTER_ADDRESSES_LH>()),
                &mut size,
            )
        };
        if rc == ERROR_BUFFER_OVERFLOW {
            words = (size as usize).div_ceil(8) + 1;
            continue;
        }
        if rc != 0 {
            return Err(io::Error::from_raw_os_error(rc as i32));
        }
        // SAFETY: 성공 — buf 앞이 첫 원소, Next 로 이어진 목록은 모두 buf 안에 있다(buf 는 이 블록 끝까지 산다).
        return Ok(unsafe { walk(buf.as_ptr().cast::<IP_ADAPTER_ADDRESSES_LH>()) });
    }
    Err(io::Error::from_raw_os_error(ERROR_BUFFER_OVERFLOW as i32))
}

/// # Safety
/// `first` 는 `GetAdaptersAddresses` 가 채운 유효한 목록의 첫 원소(또는 널).
unsafe fn walk(first: *const IP_ADAPTER_ADDRESSES_LH) -> Vec<AdapterInfo> {
    let mut out = Vec::new();
    let mut p = first;
    while !p.is_null() {
        // SAFETY: 목록 원소.
        let a = unsafe { &*p };
        // SAFETY: 합집합 — Length·IfIndex 칸.
        let if_index = unsafe { a.Anonymous1.Anonymous.IfIndex };
        // SAFETY: 합집합 — 64비트 값.
        let luid = unsafe { a.Luid.Value };
        let mac_len = (a.PhysicalAddressLength as usize).min(a.PhysicalAddress.len());
        let mut info = AdapterInfo {
            if_index,
            luid,
            if_type: a.IfType,
            up: a.OperStatus == IfOperStatusUp,
            connector_present: connector_present(luid),
            mac: a.PhysicalAddress[..mac_len].to_vec(),
            ipv4: Vec::new(),
            ipv6: Vec::new(),
        };
        let mut u = a.FirstUnicastAddress;
        while !u.is_null() {
            // SAFETY: 유니캐스트 목록 원소.
            let ua = unsafe { &*u };
            if ua.DadState == IpDadStatePreferred {
                // SAFETY: SOCKET_ADDRESS 는 길이와 함께 온다.
                match unsafe { from_sockaddr(ua.Address.lpSockaddr, ua.Address.iSockaddrLength) } {
                    Some(SocketAddr::V4(v4)) => info.ipv4.push((*v4.ip(), ua.OnLinkPrefixLength.min(32))),
                    Some(SocketAddr::V6(v6)) => info.ipv6.push(*v6.ip()),
                    None => {}
                }
            }
            u = ua.Next;
        }
        out.push(info);
        p = a.Next;
    }
    out
}

fn connector_present(luid: u64) -> Option<bool> {
    // SAFETY: MIB_IF_ROW2 는 모두 0 이 유효한 입력 모양(LUID 만 채운다).
    let mut row: MIB_IF_ROW2 = unsafe { std::mem::zeroed() };
    row.InterfaceLuid.Value = luid;
    // SAFETY: 유효한 행 포인터.
    let rc = unsafe { GetIfEntry2(&mut row) };
    if rc.0 != 0 {
        return None;
    }
    Some(connector_present_from_flags(row.InterfaceAndOperStatusFlags._bitfield))
}
