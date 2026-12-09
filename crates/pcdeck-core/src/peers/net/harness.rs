//! 한 PC 두 인스턴스 루프백 시험 하네스 기반 (PAIRING-SPEC §19, MASTERPLAN-R5 R5-T5) — **`test-loopback` 기능 빌드에만 있다**
//! (`net/mod.rs` 의 `mod` 줄이 기능 문지기. release 결과물에 없음 — `tools/check_forbidden_calls.py`).
//!
//! - 인스턴스마다 127.77.x.y 루프백 주소 하나 — 두 인스턴스가 **같은 포트 번호**를 서로 다른 특정 주소에 독점 bind 한다(문서:
//!   "two sockets are bound to the same port number but on different explicit interfaces, there is no conflict"). 실제 두 PC 의
//!   같은 기본 포트와 같은 모양.
//! - 가짜 단조 시계·벽시계(대기 120초·무시 1분을 기다리지 않고 시험).
//! - 루프백 밖 송신 0 확인: ① `sock` 관문이 거부한 횟수([`blocked_non_loopback`]) ② 이 프로세스가 가진 TCP·UDP 소켓 목록
//!   (`GetExtendedTcpTable`·`GetExtendedUdpTable` — 읽기 전용)에서 로컬·원격 주소가 모두 루프백인지([`external_sockets`]).
//! - 시험은 DB·파일을 만들지 않는다(이 회차 범위는 소켓뿐 — `PCDECK_HOME` 두 개는 T6 가 이 위에 얹는다).

use std::io;
use std::net::{IpAddr, Ipv4Addr, Ipv6Addr, SocketAddr, SocketAddrV4, SocketAddrV6};
use std::sync::Arc;
use std::sync::atomic::{AtomicU32, AtomicU64, Ordering};

use windows::Win32::NetworkManagement::IpHelper::{
    GetExtendedTcpTable, GetExtendedUdpTable, MIB_TCP6ROW_OWNER_PID, MIB_TCPROW_OWNER_PID, MIB_UDP6ROW_OWNER_PID,
    MIB_UDPROW_OWNER_PID, TCP_TABLE_OWNER_PID_ALL, UDP_TABLE_OWNER_PID,
};
use windows::Win32::Networking::WinSock::{AF_INET, AF_INET6};

use super::tcp::{ConnHandler, Gate, ListenerConfig, PeerListener};
use super::udp::UdpReceiver;
use super::{BindError, Limits, MonoClock, SocketPlan, WallClock, bind_plan};
use crate::peers::discover::{Responder, ResponderLimits};

pub use super::sock::{blocked_non_loopback, is_guard_error};

/// 가짜 단조 시계.
#[derive(Debug)]
pub struct FakeClock(AtomicU64);

impl FakeClock {
    pub fn new(start_ms: u64) -> Arc<FakeClock> {
        Arc::new(FakeClock(AtomicU64::new(start_ms)))
    }

    pub fn advance(&self, ms: u64) {
        self.0.fetch_add(ms, Ordering::SeqCst);
    }
}

impl MonoClock for FakeClock {
    fn now_ms(&self) -> u64 {
        self.0.load(Ordering::SeqCst)
    }
}

/// 가짜 벽시계(유닉스 초).
#[derive(Debug)]
pub struct FakeWall(AtomicU64);

impl FakeWall {
    pub fn new(unix_secs: u64) -> Arc<FakeWall> {
        Arc::new(FakeWall(AtomicU64::new(unix_secs)))
    }

    pub fn set(&self, unix_secs: u64) {
        self.0.store(unix_secs, Ordering::SeqCst);
    }
}

impl WallClock for FakeWall {
    fn unix_secs(&self) -> u64 {
        self.0.load(Ordering::SeqCst)
    }
}

/// 127.77.x.y 대역의 주소 수(x = 0~255, y = 1~254).
const SPAN_77: u32 = 256 * 254;

/// 다음 번호(0 = 아직 시작 번호를 정하지 않음 — 첫 호출이 프로세스 번호로 정한다).
static NEXT_IP: AtomicU32 = AtomicU32::new(0);

/// 프로세스마다 다른 시작 번호(R5-T7c — T6b 보고: 모든 프로세스가 같은 번호부터 나눠 동시에 도는 두 시험 프로세스가 같은
/// 주소·포트를 다퉜다). 프로세스 번호를 섞어 127.77 대역 안의 한 점에서 시작한다 — 두 프로세스가 각각 N 개를 쓸 때 겹칠 확률은
/// 약 2N / 65024. 겹쳐도 bind 는 독점(SO_EXCLUSIVEADDRUSE)이라 다음 포트로 밀릴 뿐 남의 소켓에 붙지 않는다.
fn process_start() -> u32 {
    let mixed = std::process::id().wrapping_mul(0x9E37_79B1).rotate_left(13);
    mixed % SPAN_77 + 1
}

/// 이 프로세스에서 아직 쓰지 않은 루프백 주소 127.77.x.y(y = 1~254). 시작 번호는 프로세스마다 다르다([`process_start`]).
/// 시험 주변(`TestEnv`)이 127.77.0.0/16 을 한 "서브넷" 으로 보므로 이 대역 밖으로 나가지 않는다.
pub fn loopback_ip() -> Ipv4Addr {
    if NEXT_IP.load(Ordering::SeqCst) == 0 {
        // 처음 부른 스레드들 중 하나만 시작 번호를 넣는다(나머지는 실패하고 그 값을 이어 쓴다). 시작 번호는 0 이 아니다.
        let _ = NEXT_IP.compare_exchange(0, process_start(), Ordering::SeqCst, Ordering::SeqCst);
    }
    let n = NEXT_IP.fetch_add(1, Ordering::SeqCst);
    ip_77(n)
}

fn ip_77(n: u32) -> Ipv4Addr {
    let i = n % SPAN_77;
    let x = i / 254;
    let y = i % 254 + 1;
    Ipv4Addr::new(127, 77, x as u8, y as u8)
}

/// 앱 인스턴스(한 PC 두 인스턴스 화면 시험 — R5-T7c)의 루프백 주소 127.78.x.y(y = 1~254). 데이터 폴더(`PCDECK_HOME`) 경로를
/// 소문자·끝 구분자 없앰으로 맞춘 뒤 FNV-1a 로 섞는다(앱의 단일 인스턴스 열쇠 `instance::key_for` 와 같은 정규화) — 같은 폴더면
/// 다시 시작해도 같은 주소, 다른 폴더면 거의 언제나 다른 주소(겹칠 확률 1/65024 — 겹치면 bind 가 다음 포트로 밀린다).
/// 프로세스 안 시험 주소(127.77 — [`loopback_ip`])와 대역이 달라 동시에 도는 `cargo test` 와 다투지 않는다.
pub fn instance_ip(home_root: &std::path::Path) -> Ipv4Addr {
    let norm = home_root.to_string_lossy().trim_end_matches(['\\', '/']).to_lowercase();
    let mut h: u64 = 0xcbf2_9ce4_8422_2325;
    for b in norm.as_bytes() {
        h ^= u64::from(*b);
        h = h.wrapping_mul(0x0000_0100_0000_01b3);
    }
    let i = (h % u64::from(SPAN_77)) as u32;
    Ipv4Addr::new(127, 78, (i / 254) as u8, (i % 254 + 1) as u8)
}

/// 앱 인스턴스용 주변(R5-T7c) — 루프백만 낸다. 시험 하네스(`tests/peers_proto_support.rs` 의 `TestEnv`)와 같은 뜻을 앱이 쓸 수
/// 있게 라이브러리에 둔 것(이 파일 = `test-loopback` 기능 빌드에만 있음).
///
/// - 수신 계획 = 자기 주소 하나(TCP·UDP). "같은 공유기에서도 연결 받기" 값과 관계없이 같다(실제 어댑터를 보지 않는다).
/// - 발견 방송 = 실제 방송 없음. `peers` 로 준 다른 인스턴스 주소들에만 유니캐스트(시험이 호스트 주소를 알려 준다 — 없으면
///   대상 0 → 발견은 빈 목록).
/// - LAN 주소·MAC 없음, 매직 패킷은 보내지 않고 0 을 돌려준다, 켜짐 판정 = 모름, 이름 해석 없음(IP 글자만).
/// - 거는 연결의 출발 주소 = 자기 주소(받는 쪽 문이 이 인스턴스를 그 주소로 본다).
///
/// 소켓 계층 관문(`sock::check_target`)이 이 빌드에서 루프백 밖 bind·연결·송신을 소켓을 만들기 전에 거부하므로, 이 주변이
/// 잘못된 주소를 내도 실제 LAN·Tailscale 로는 나가지 않는다.
#[derive(Debug)]
pub struct LoopbackEnv {
    ip: Ipv4Addr,
    peers: Vec<Ipv4Addr>,
}

impl LoopbackEnv {
    /// `peers` 중 루프백이 아니거나 자기 주소인 것은 버린다.
    pub fn new(ip: Ipv4Addr, peers: Vec<Ipv4Addr>) -> LoopbackEnv {
        let peers = peers.into_iter().filter(|p| p.is_loopback() && *p != ip).collect();
        LoopbackEnv { ip, peers }
    }

    pub fn ip(&self) -> Ipv4Addr {
        self.ip
    }

    pub fn peers(&self) -> &[Ipv4Addr] {
        &self.peers
    }

    /// `"127.78.1.2,127.78.3.4"` 꼴 — 공백 허용, 해석되지 않거나 루프백이 아닌 항목은 버린다.
    pub fn parse_peers(text: &str) -> Vec<Ipv4Addr> {
        text.split(',').filter_map(|s| s.trim().parse::<Ipv4Addr>().ok()).filter(Ipv4Addr::is_loopback).collect()
    }
}

impl crate::peers::NetEnv for LoopbackEnv {
    fn socket_plan(&self, _lan: bool) -> SocketPlan {
        SocketPlan { tcp: vec![IpAddr::V4(self.ip)], udp: vec![self.ip] }
    }

    fn broadcast_targets(&self, port: u16) -> Vec<(Ipv4Addr, Vec<SocketAddr>)> {
        if self.peers.is_empty() {
            return Vec::new();
        }
        vec![(self.ip, self.peers.iter().map(|p| SocketAddr::V4(SocketAddrV4::new(*p, port))).collect())]
    }

    fn lan_addrs(&self) -> Vec<crate::peers::LanAddr> {
        Vec::new()
    }

    fn physical_macs(&self) -> Vec<[u8; 6]> {
        Vec::new()
    }

    fn dial_source(&self, _remote: IpAddr) -> Option<IpAddr> {
        Some(IpAddr::V4(self.ip))
    }

    fn send_magic(&self, _src: Ipv4Addr, _targets: &[SocketAddr], _packet: &[u8]) -> io::Result<usize> {
        Ok(0)
    }

    fn probe_power(&self, _via: &crate::peers::LanAddr, _target: Ipv4Addr, _macs: &[[u8; 6]]) -> crate::peers::Powered {
        crate::peers::Powered::Unknown
    }

    fn resolve(&self, host: &str, port: u16) -> io::Result<Vec<SocketAddr>> {
        host.parse::<IpAddr>()
            .map(|ip| vec![SocketAddr::new(ip, port)])
            .map_err(|_| io::Error::new(io::ErrorKind::NotFound, "the loopback test instance does not resolve names"))
    }
}

/// 시험 인스턴스 하나 — 같은 주소에 TCP 수신기 + UDP 응답기, 가짜 시계, 문.
pub struct Instance {
    pub ip: Ipv4Addr,
    pub port: u16,
    pub clock: Arc<FakeClock>,
    pub wall: Arc<FakeWall>,
    pub gate: Arc<Gate>,
    pub responder: Arc<Responder>,
    pub listener: PeerListener,
    pub udp: UdpReceiver,
}

impl Instance {
    /// `ip` 에 `base` 포트부터(+1 규칙) TCP·UDP 를 열고 수신을 시작한다.
    pub fn spawn_at(ip: Ipv4Addr, base: u16, limits: Limits, cfg: ListenerConfig, handler: ConnHandler) -> Result<Instance, BindError> {
        let plan = SocketPlan { tcp: vec![IpAddr::V4(ip)], udp: vec![ip] };
        let bound = bind_plan(&plan, base, limits.backlog)?;
        let clock = FakeClock::new(1_000_000);
        let wall = FakeWall::new(1_800_000_000);
        let gate = Gate::new(clock.clone(), &limits);
        let responder = Responder::new(Arc::clone(&gate), bound.port, ResponderLimits::PRODUCTION);
        let listener = PeerListener::start(bound.tcp, Arc::clone(&gate), handler, cfg).map_err(BindError::Io)?;
        let udp = UdpReceiver::start(bound.udp, responder.handler(wall.clone()), limits.poll_ms).map_err(BindError::Io)?;
        Ok(Instance { ip, port: bound.port, clock, wall, gate, responder, listener, udp })
    }

    /// 새 루프백 주소에.
    pub fn spawn(base: u16, limits: Limits, handler: ConnHandler) -> Result<Instance, BindError> {
        Self::spawn_at(loopback_ip(), base, limits, ListenerConfig::new(limits), handler)
    }

    pub fn tcp_addr(&self) -> SocketAddr {
        SocketAddr::V4(SocketAddrV4::new(self.ip, self.port))
    }
}

/// 이 프로세스가 가진 소켓 하나.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct OwnSocket {
    pub proto: &'static str,
    pub local: SocketAddr,
    /// TCP 연결의 상대(듣는 소켓·UDP 는 `None`).
    pub remote: Option<SocketAddr>,
}

fn port_of(dw: u32) -> u16 {
    u16::from_be((dw & 0xFFFF) as u16)
}

fn table(fetch: impl Fn(Option<*mut core::ffi::c_void>, &mut u32) -> u32) -> io::Result<Vec<u64>> {
    let mut size = 0u32;
    let _ = fetch(None, &mut size);
    for _ in 0..4 {
        let words = (size as usize).div_ceil(8) + 64;
        let mut buf: Vec<u64> = vec![0; words];
        let mut sz = (words * 8) as u32;
        let rc = fetch(Some(buf.as_mut_ptr().cast()), &mut sz);
        if rc == 0 {
            return Ok(buf);
        }
        if rc != 122 {
            return Err(io::Error::from_raw_os_error(rc as i32));
        }
        size = sz;
    }
    Err(io::Error::from_raw_os_error(122))
}

/// # Safety
/// `buf` 는 `dwNumEntries`(u32) 뒤에 `T` 배열이 오는 표(정렬 = `T` 의 정렬, 첫 원소는 4바이트 뒤 — 이 표들의 원소는 4바이트 정렬).
unsafe fn rows<T: Copy>(buf: &[u64]) -> Vec<T> {
    let base = buf.as_ptr().cast::<u8>();
    // SAFETY: 표 머리 = 원소 수(u32).
    let n = unsafe { std::ptr::read_unaligned(base.cast::<u32>()) } as usize;
    let first = unsafe { base.add(4) }.cast::<T>();
    let cap = (buf.len() * 8 - 4) / std::mem::size_of::<T>();
    // SAFETY: 원소 수가 버퍼 안에 있음을 cap 으로 확인하고 읽는다.
    (0..n.min(cap)).map(|i| unsafe { std::ptr::read_unaligned(first.add(i)) }).collect()
}

/// 이 프로세스(PID)가 가진 TCP·UDP 소켓(IPv4·IPv6). 읽기 전용 조회.
pub fn own_sockets() -> io::Result<Vec<OwnSocket>> {
    let pid = std::process::id();
    let mut out = Vec::new();
    // SAFETY(아래 네 호출): 크기 조회 → 그 크기 버퍼에 표를 받는다.
    let t4 = table(|p, sz| unsafe { GetExtendedTcpTable(p, sz, false, u32::from(AF_INET.0), TCP_TABLE_OWNER_PID_ALL, 0) })?;
    // SAFETY: MIB_TCPTABLE_OWNER_PID 모양.
    for r in unsafe { rows::<MIB_TCPROW_OWNER_PID>(&t4) }.into_iter().filter(|r| r.dwOwningPid == pid) {
        let l = SocketAddr::V4(SocketAddrV4::new(Ipv4Addr::from(r.dwLocalAddr.to_ne_bytes()), port_of(r.dwLocalPort)));
        let rem = SocketAddr::V4(SocketAddrV4::new(Ipv4Addr::from(r.dwRemoteAddr.to_ne_bytes()), port_of(r.dwRemotePort)));
        out.push(OwnSocket { proto: "tcp", local: l, remote: (rem.port() != 0).then_some(rem) });
    }
    let t6 = table(|p, sz| unsafe { GetExtendedTcpTable(p, sz, false, u32::from(AF_INET6.0), TCP_TABLE_OWNER_PID_ALL, 0) })?;
    // SAFETY: MIB_TCP6TABLE_OWNER_PID 모양.
    for r in unsafe { rows::<MIB_TCP6ROW_OWNER_PID>(&t6) }.into_iter().filter(|r| r.dwOwningPid == pid) {
        let l = SocketAddr::V6(SocketAddrV6::new(Ipv6Addr::from(r.ucLocalAddr), port_of(r.dwLocalPort), 0, r.dwLocalScopeId));
        let rem = SocketAddr::V6(SocketAddrV6::new(Ipv6Addr::from(r.ucRemoteAddr), port_of(r.dwRemotePort), 0, r.dwRemoteScopeId));
        out.push(OwnSocket { proto: "tcp6", local: l, remote: (rem.port() != 0).then_some(rem) });
    }
    let u4 = table(|p, sz| unsafe { GetExtendedUdpTable(p, sz, false, u32::from(AF_INET.0), UDP_TABLE_OWNER_PID, 0) })?;
    // SAFETY: MIB_UDPTABLE_OWNER_PID 모양.
    for r in unsafe { rows::<MIB_UDPROW_OWNER_PID>(&u4) }.into_iter().filter(|r| r.dwOwningPid == pid) {
        let l = SocketAddr::V4(SocketAddrV4::new(Ipv4Addr::from(r.dwLocalAddr.to_ne_bytes()), port_of(r.dwLocalPort)));
        out.push(OwnSocket { proto: "udp", local: l, remote: None });
    }
    let u6 = table(|p, sz| unsafe { GetExtendedUdpTable(p, sz, false, u32::from(AF_INET6.0), UDP_TABLE_OWNER_PID, 0) })?;
    // SAFETY: MIB_UDP6TABLE_OWNER_PID 모양.
    for r in unsafe { rows::<MIB_UDP6ROW_OWNER_PID>(&u6) }.into_iter().filter(|r| r.dwOwningPid == pid) {
        let l = SocketAddr::V6(SocketAddrV6::new(Ipv6Addr::from(r.ucLocalAddr), port_of(r.dwLocalPort), 0, r.dwLocalScopeId));
        out.push(OwnSocket { proto: "udp6", local: l, remote: None });
    }
    Ok(out)
}

/// 루프백 밖 주소에 묶이거나 루프백 밖과 연결된 소켓(시험은 빈 목록을 단언한다).
pub fn external_sockets() -> io::Result<Vec<OwnSocket>> {
    Ok(own_sockets()?
        .into_iter()
        .filter(|s| !s.local.ip().is_loopback() || s.remote.is_some_and(|r| !r.ip().is_loopback()))
        .collect())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::peers::NetEnv;
    use std::path::Path;

    #[test]
    fn process_addresses_stay_in_127_77_and_do_not_repeat() {
        let mut seen = std::collections::HashSet::new();
        for _ in 0..600 {
            let ip = loopback_ip();
            let o = ip.octets();
            assert_eq!((o[0], o[1]), (127, 77), "{ip}");
            assert!((1..=254).contains(&o[3]), "{ip}");
            assert!(seen.insert(ip), "같은 프로세스에서 같은 주소 두 번: {ip}");
        }
    }

    #[test]
    fn wrap_stays_in_range() {
        for n in [0, 1, 253, 254, SPAN_77 - 1, SPAN_77, SPAN_77 + 5, u32::MAX] {
            let o = ip_77(n).octets();
            assert_eq!((o[0], o[1]), (127, 77));
            assert!((1..=254).contains(&o[3]), "n={n}");
        }
    }

    /// 시작 번호는 프로세스 번호에서 나온다 — 서로 다른 프로세스 번호 여럿이 모두 같은 시작점을 내지 않는다(T6b: 모두 1 에서 시작).
    #[test]
    fn process_start_depends_on_pid_and_is_never_zero() {
        let mine = process_start();
        assert!(mine >= 1 && mine <= SPAN_77);
        let starts: std::collections::HashSet<u32> =
            (1000u32..1064).map(|pid| pid.wrapping_mul(0x9E37_79B1).rotate_left(13) % SPAN_77 + 1).collect();
        assert!(starts.len() > 60, "프로세스 번호 64개 → 시작점 {}개", starts.len());
    }

    #[test]
    fn instance_address_is_stable_per_folder_and_differs_between_folders() {
        let a = instance_ip(Path::new(r"C:\Users\x\AppData\Local\Temp\pcdeck-r1\r5-t7c-host-1"));
        let a2 = instance_ip(Path::new(r"c:\users\x\appdata\local\temp\pcdeck-r1\r5-t7c-host-1\"));
        let b = instance_ip(Path::new(r"C:\Users\x\AppData\Local\Temp\pcdeck-r1\r5-t7c-join-1"));
        assert_eq!(a, a2, "대소문자·끝 구분자는 같은 폴더");
        assert_ne!(a, b);
        for ip in [a, b] {
            let o = ip.octets();
            assert_eq!((o[0], o[1]), (127, 78), "앱 인스턴스 대역은 시험 프로세스 대역(127.77)과 다르다: {ip}");
            assert!((1..=254).contains(&o[3]));
        }
    }

    #[test]
    fn loopback_env_only_gives_loopback_addresses() {
        let me = Ipv4Addr::new(127, 78, 1, 2);
        let peers = LoopbackEnv::parse_peers(" 127.78.3.4, 192.168.0.5,abc, 127.78.1.2 ,10.0.0.1");
        assert_eq!(peers, vec![Ipv4Addr::new(127, 78, 3, 4), Ipv4Addr::new(127, 78, 1, 2)], "루프백 아닌 항목은 버린다");
        let env = LoopbackEnv::new(me, peers);
        assert_eq!(env.peers(), &[Ipv4Addr::new(127, 78, 3, 4)], "자기 주소는 발견 대상이 아니다");
        let plan = env.socket_plan(true);
        assert_eq!(plan.tcp, vec![IpAddr::V4(me)]);
        assert_eq!(plan.udp, vec![me]);
        assert_eq!(env.broadcast_targets(46410), vec![(me, vec!["127.78.3.4:46410".parse().unwrap()])]);
        assert!(env.lan_addrs().is_empty() && env.physical_macs().is_empty());
        assert_eq!(env.dial_source("127.78.3.4".parse().unwrap()), Some(IpAddr::V4(me)));
        assert_eq!(env.send_magic(me, &["127.78.3.4:9".parse().unwrap()], &[0u8; 102]).unwrap(), 0, "매직 패킷은 보내지 않는다");
        assert!(env.resolve("some-pc", 46410).is_err(), "이름 해석 없음");
        assert_eq!(env.resolve("127.78.3.4", 46411).unwrap(), vec!["127.78.3.4:46411".parse::<SocketAddr>().unwrap()]);
        let none = LoopbackEnv::new(me, Vec::new());
        assert!(none.broadcast_targets(46410).is_empty(), "알려 준 주소가 없으면 발견 대상 0");
    }
}
