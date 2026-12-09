//! R5-T5 전송 시험 — 루프백 두 인스턴스 하네스(`peers::net::harness`, `test-loopback` 기능)로 실제 소켓을 열어 확인한다
//! (PAIRING-SPEC v0.2.3 §4.1~§4.6, MASTERPLAN-R5 R5-T5 반증 목록).
//!
//! - **루프백 밖 송신 0**: 모든 IO 시험이 끝에 [`assert_loopback_only`] — ① `sock` 관문이 거부한 횟수 0(이 묶음에는 관문을
//!   일부러 건드리는 시험이 없다 — 그 시험은 `peers_net_guard.rs` 따로) ② 이 프로세스의 TCP·UDP 소켓 표에 루프백 밖 주소 0.
//!   공인·CGNAT·NAT64 출발 판정은 하네스의 출발 주소 바꿔 보이기 훅(`with_peer_map`)으로 — 패킷은 루프백 밖으로 나가지 않는다.
//! - 시험은 와일드카드 bind 를 하지 않는다(방화벽 이벤트 위험). 선점 소켓도 같은 127.x 특정 주소에 연다.
//! - 파일·폴더를 만들지 않는다(%TEMP% 잔여 없음).

use std::io::{Read, Write};
use std::net::{IpAddr, Ipv4Addr, SocketAddr, SocketAddrV4, TcpListener, TcpStream, UdpSocket};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use pcdeck_core::peers::addr::{Header, LoopbackPolicy, Range};
use pcdeck_core::peers::crypto::cng::X25519KeyPair;
use pcdeck_core::peers::crypto::kloc;
use pcdeck_core::peers::crypto::noise::{HandshakeState, PROLOGUE_LINK, Pattern, Role};
use pcdeck_core::peers::discover::{self, Datagram, QueryTiming, Responder, ResponderLimits, Sender, WaitTag};
use pcdeck_core::peers::net::adapters::{self, AdapterInfo};
use pcdeck_core::peers::net::frame::{self, FrameError};
use pcdeck_core::peers::net::harness::{self, Instance};
use pcdeck_core::peers::net::tcp::{
    self, ConnHandler, GateInputs, IncomingConn, ListenerConfig, PairingWait, PeerMap, Phase, header_allowed,
};
use pcdeck_core::peers::net::udp::{self, Recv};
use pcdeck_core::peers::net::{self, BindError, DEFAULT_PEER_PORT, Limits, SocketPlan, bind_plan, sock};
use pcdeck_core::peers::types::RejectReason;

const POLICY: LoopbackPolicy = LoopbackPolicy::TEST_LOOPBACK;
const BASE: u16 = DEFAULT_PEER_PORT;

fn assert_loopback_only() {
    assert_eq!(harness::blocked_non_loopback(), 0, "시험 빌드 관문이 루프백 밖 주소를 거부한 적이 있음");
    let ext = harness::external_sockets().expect("소켓 표 조회");
    assert!(ext.is_empty(), "루프백 밖 소켓: {ext:?}");
}

fn wait_for(cond: impl Fn() -> bool, within: Duration) -> bool {
    let end = Instant::now() + within;
    while Instant::now() < end {
        if cond() {
            return true;
        }
        std::thread::sleep(Duration::from_millis(5));
    }
    cond()
}

/// 상대가 아무 바이트도 보내지 않고 닫았는가(시한 안에 EOF 또는 리셋). 바이트가 오면 거짓.
fn closed_silently(s: &mut TcpStream, within: Duration) -> bool {
    s.set_read_timeout(Some(within)).unwrap();
    let mut b = [0u8; 1];
    match s.read(&mut b) {
        Ok(0) => true,
        Ok(_) => false,
        Err(e) => matches!(
            e.kind(),
            std::io::ErrorKind::ConnectionReset | std::io::ErrorKind::ConnectionAborted | std::io::ErrorKind::BrokenPipe
        ),
    }
}

fn connect(to: SocketAddr, from: Ipv4Addr, h: Header) -> TcpStream {
    tcp::dial(to, Some(IpAddr::V4(from)), h, Duration::from_secs(2), POLICY).expect("연결")
}

fn tag() -> WaitTag {
    WaitTag::from_bytes(*b"K7QD").unwrap()
}

/// 처리기에 넘어간 연결을 그냥 닫는다(넘어간 횟수는 수신기가 센다).
fn drop_handler() -> ConnHandler {
    Arc::new(|_c: IncomingConn| {})
}

/// 연결을 쥐고 있는다(한도 시험).
fn hold_handler(store: Arc<Mutex<Vec<IncomingConn>>>) -> ConnHandler {
    Arc::new(move |c: IncomingConn| store.lock().unwrap().push(c))
}

fn mapped_instance(limits: Limits, handler: ConnHandler) -> (Instance, Arc<Mutex<Option<IpAddr>>>) {
    let fake: Arc<Mutex<Option<IpAddr>>> = Arc::new(Mutex::new(None));
    let f2 = Arc::clone(&fake);
    let map: PeerMap = Arc::new(move |ip| f2.lock().unwrap().unwrap_or(ip));
    let cfg = ListenerConfig::new(limits).with_peer_map(map);
    let inst = Instance::spawn_at(harness::loopback_ip(), BASE, limits, cfg, handler).expect("인스턴스");
    (inst, fake)
}

// ---- 운영 값 고정 ----

#[test]
fn production_values_are_fixed() {
    let l = Limits::PRODUCTION;
    assert_eq!((l.unauth_total, l.unauth_per_source, l.trusted_reserved), (4, 2, 1), "§4.4 + CTO 결정 ②");
    assert_eq!(l.handshake_ms, 5_000, "XX·IK 5초(S-19)");
    assert_eq!((l.strike_window_ms, l.prefilter_strikes, l.handshake_strikes, l.ignore_ms), (60_000, 10, 10, 60_000));
    assert_eq!(l.pairing_wait_ms, 120_000);
    assert_eq!(tcp::AUTH_LIFETIME, Duration::from_secs(30));
    assert_eq!(tcp::AUTH_LIFETIME_CONFIRM, Duration::from_secs(90));
    let r = ResponderLimits::PRODUCTION;
    assert_eq!((r.pair_answer_interval_ms, r.locate_nonce_ttl_ms), (1_000, 120_000), "§5.1 초당 1회·§5.2 2분");
    assert_eq!(QueryTiming::PRODUCTION, QueryTiming { rounds: 3, interval: Duration::from_secs(2) });
    assert_eq!(DEFAULT_PEER_PORT, 46410);
    assert!(net::port_candidates(DEFAULT_PEER_PORT).iter().all(|p| (1024..=49151).contains(p)));
    assert_eq!(net::port_candidates(DEFAULT_PEER_PORT).len(), 10, "처음 + 9번");
}

// ---- 어댑터·계획 ----

fn adapter(if_type: u32, connector: Option<bool>, up: bool, v4: &[(&str, u8)]) -> AdapterInfo {
    AdapterInfo {
        if_index: 1,
        luid: 1,
        if_type,
        up,
        connector_present: connector,
        mac: vec![2, 0, 0, 0, 0, if_type as u8],
        ipv4: v4.iter().map(|(a, p)| (a.parse().unwrap(), *p)).collect(),
        ipv6: vec![],
    }
}

#[test]
fn plan_lan_off_has_no_lan_socket() {
    let mut list = vec![
        adapter(6, Some(true), true, &[("192.168.1.10", 24)]),       // 물리 유선
        adapter(6, Some(false), true, &[("172.20.16.1", 20)]),       // WSL vEthernet(S7A E-13: 6·False)
        adapter(53, Some(false), true, &[("100.101.2.3", 32)]),      // Tailscale(53·False)
        adapter(71, Some(true), false, &[("10.0.0.5", 24)]),         // 꺼진 무선
        adapter(6, None, true, &[("192.168.50.2", 24)]),             // ConnectorPresent 를 못 읽음 → 물리 아님
        adapter(6, Some(true), true, &[("100.70.0.9", 10)]),         // 물리 어댑터의 CGNAT(통신사) → Tailscale 아님·LAN 아님
        adapter(243, Some(false), true, &[("100.72.0.4", 10)]),      // 이동통신(WWAN)의 통신사 CGNAT → Tailscale 아님(T10 F-5)
    ];
    for (i, a) in list.iter_mut().enumerate() {
        a.mac = vec![2, 0, 0, 0, 0, i as u8 + 1];
    }
    let off = adapters::plan(&list, false);
    assert_eq!(off, SocketPlan { tcp: vec!["100.101.2.3".parse().unwrap()], udp: vec![] }, "LAN 받기 꺼짐 = LAN 주소에 소켓 없음");
    let on = adapters::plan(&list, true);
    assert_eq!(on.tcp, vec!["100.101.2.3".parse::<IpAddr>().unwrap(), "192.168.1.10".parse().unwrap()]);
    assert_eq!(on.udp, vec!["192.168.1.10".parse::<Ipv4Addr>().unwrap()], "WSL·꺼진·판정 불가 어댑터 제외");
    for p in [&off, &on] {
        assert!(p.tcp.iter().all(|a| !a.is_unspecified()), "와일드카드 없음");
    }
    let bt = adapters::broadcast_targets(&list, BASE);
    assert_eq!(bt.len(), 1);
    assert_eq!(bt[0].0, "192.168.1.10".parse::<Ipv4Addr>().unwrap());
    assert_eq!(bt[0].1, vec!["192.168.1.255:46410".parse().unwrap(), "255.255.255.255:46410".parse::<SocketAddr>().unwrap()]);
    assert_eq!(adapters::physical_macs(&list).len(), 3, "물리(유선·꺼진 무선·통신사 CGNAT 유선)만 — WSL·Tailscale·판정 불가 제외");
    assert_eq!(adapters::subnet_broadcast("10.1.2.3".parse().unwrap(), 8), Some("10.255.255.255".parse().unwrap()));
    assert_eq!(adapters::subnet_broadcast("10.1.2.3".parse().unwrap(), 31), None);
    assert_eq!(adapters::subnet_broadcast("10.1.2.3".parse().unwrap(), 32), None);
    assert!(adapters::connector_present_from_flags(0x04));
    assert!(!adapters::connector_present_from_flags(0x01), "HardwareInterface(비트 0)와 섞지 않음");
    assert!(adapters::is_physical(71, Some(true)) && !adapters::is_physical(53, Some(true)));
    assert_eq!(bind_plan(&SocketPlan::default(), BASE, 16).unwrap_err().to_string(), BindError::NothingToBind.to_string());
    let wild = SocketPlan { tcp: vec![IpAddr::V4(Ipv4Addr::UNSPECIFIED)], udp: vec![] };
    assert!(matches!(bind_plan(&wild, BASE, 16), Err(BindError::Wildcard)));
}

/// 실제 어댑터 열거(읽기만 — 소켓을 열지 않는다). 주소는 출력하지 않는다(누출 검사).
#[test]
fn real_adapters_read_only() {
    let list = adapters::enumerate().expect("GetAdaptersAddresses");
    let plan = adapters::plan(&list, false);
    assert!(plan.udp.is_empty());
    for a in &plan.tcp {
        assert!(matches!(a, IpAddr::V4(v4) if v4.octets()[0] == 100 && (64..128).contains(&v4.octets()[1])), "기본 계획은 CGNAT 만");
    }
    let physical = list.iter().filter(|a| a.is_physical()).count();
    eprintln!("어댑터 {}개 · 물리 {}개 · 기본 계획 TCP {}개 · LAN 켜면 {}개", list.len(), physical, plan.tcp.len(), adapters::plan(&list, true).tcp.len());
}

// ---- bind·포트 ----

#[test]
fn instance_binds_exactly_its_address() {
    let inst = Instance::spawn(BASE, Limits::PRODUCTION, drop_handler()).unwrap();
    assert_eq!(inst.listener.local_addrs(), &[inst.tcp_addr()]);
    assert_eq!(inst.udp.local_addrs(), &[inst.tcp_addr()], "UDP 수신 = TCP 와 같은 번호");
    let mine: Vec<_> = harness::own_sockets().unwrap().into_iter().filter(|s| s.local.ip() == IpAddr::V4(inst.ip)).collect();
    assert!(mine.iter().any(|s| s.proto == "tcp" && s.local == inst.tcp_addr() && s.remote.is_none()));
    assert!(mine.iter().any(|s| s.proto == "udp" && s.local == inst.tcp_addr()));
    assert_loopback_only();
}

/// IPv6 주소의 수신 소켓 경로(`AF_INET6` + `IPV6_V6ONLY = 0` + 독점) — 이 묶음에서 `::1` 을 쓰는 시험은 이것 하나.
#[test]
fn ipv6_listener_path() {
    let lo6: IpAddr = "::1".parse().unwrap();
    let b = bind_plan(&SocketPlan { tcp: vec![lo6], udp: vec![] }, 45110, 16).unwrap();
    let limits = Limits::PRODUCTION;
    let gate = pcdeck_core::peers::net::tcp::Gate::new(harness::FakeClock::new(0), &limits);
    let l = tcp::PeerListener::start(b.tcp, gate, drop_handler(), ListenerConfig::new(limits)).unwrap();
    let to = SocketAddr::new(lo6, l.port());
    let own = harness::own_sockets().unwrap();
    assert!(own.iter().any(|s| s.proto == "tcp6" && s.local == to && s.remote.is_none()), "IPv6 소켓 표도 읽힘(양성 대조)");
    let mut s = tcp::dial(to, Some(lo6), Header::Link, Duration::from_secs(2), POLICY).unwrap();
    assert!(wait_for(|| l.handed_off() == 1, Duration::from_secs(3)));
    assert!(closed_silently(&mut s, Duration::from_secs(3)));
    drop(l);
    assert_loopback_only();
}

#[test]
fn port_taken_moves_whole_bundle_plus_one_and_advertises_it() {
    // ① TCP 선점(같은 특정 주소, 독점 아님) → 묶음 전체 +1.
    let ip = harness::loopback_ip();
    let blocker = TcpListener::bind((ip, BASE)).unwrap();
    let plan = SocketPlan { tcp: vec![IpAddr::V4(ip)], udp: vec![ip] };
    let b = bind_plan(&plan, BASE, 16).unwrap();
    assert_eq!(b.port, BASE + 1);
    assert_eq!(b.skipped.len(), 1);
    assert_eq!(b.skipped[0].0, BASE);
    assert!(matches!(b.skipped[0].1, 10048 | 10013));
    assert_eq!(b.tcp[0].local_addr().unwrap().port(), BASE + 1);
    assert_eq!(b.udp[0].local_addr().unwrap().port(), BASE + 1);
    drop((b, blocker));

    // ② UDP 만 선점 → TCP 는 그 번호를 잡을 수 있어도 묶음 전체 +1, 발견 응답의 포트 = 실제 포트.
    let ip2 = harness::loopback_ip();
    let ublocker = UdpSocket::bind((ip2, BASE)).unwrap();
    let inst = Instance::spawn_at(ip2, BASE, Limits::PRODUCTION, ListenerConfig::new(Limits::PRODUCTION), drop_handler()).unwrap();
    assert_eq!(inst.port, BASE + 1);
    assert_eq!(inst.listener.port(), BASE + 1);
    inst.gate.start_pairing_wait(false, tag());
    let joiner = Sender::open(harness::loopback_ip(), vec![SocketAddr::V4(SocketAddrV4::new(ip2, inst.port))]).unwrap();
    let found = discover::pair_query(&[joiner], QueryTiming { rounds: 1, interval: Duration::from_millis(400) }, POLICY).unwrap();
    assert_eq!(found.len(), 1);
    assert_eq!(found[0].port, inst.port, "광고 포트 = 실제로 연 포트");
    drop((inst, ublocker));

    // ③ 열 개 번호 모두 선점 → AllPortsTaken(래치 아님 — 호출자가 30초 뒤 다시).
    let ip3 = harness::loopback_ip();
    let blockers: Vec<TcpListener> = (0..10).map(|i| TcpListener::bind((ip3, BASE + i)).unwrap()).collect();
    match bind_plan(&SocketPlan { tcp: vec![IpAddr::V4(ip3)], udp: vec![] }, BASE, 16) {
        Err(BindError::AllPortsTaken { tried }) => assert_eq!(tried.len(), 10),
        other => panic!("{other:?}"),
    }
    drop(blockers);
    assert_loopback_only();
}

/// 독점 bind 뒤에는 `SO_REUSEADDR` 로도 같은 주소·포트를 가로채지 못한다(문서 표 — §4.1 W-5).
#[test]
fn exclusive_bind_blocks_reuseaddr_hijack() {
    use windows::Win32::Networking::WinSock as ws;
    let ip = harness::loopback_ip();
    let b = bind_plan(&SocketPlan { tcp: vec![IpAddr::V4(ip)], udp: vec![ip] }, BASE, 16).unwrap();
    for (ty, proto) in [(ws::SOCK_STREAM, ws::IPPROTO_TCP), (ws::SOCK_DGRAM, ws::IPPROTO_UDP)] {
        // SAFETY: 시험 — 소켓 하나를 만들고 끝에 닫는다(std 가 이미 Winsock 을 초기화했다).
        unsafe {
            let s = ws::socket(i32::from(ws::AF_INET.0), ty, proto.0).unwrap();
            assert_eq!(ws::setsockopt(s, ws::SOL_SOCKET, ws::SO_REUSEADDR, Some(&1u32.to_ne_bytes())), 0);
            let sa = ws::SOCKADDR_IN {
                sin_family: ws::AF_INET,
                sin_port: b.port.to_be(),
                sin_addr: ws::IN_ADDR { S_un: ws::IN_ADDR_0 { S_addr: u32::from_ne_bytes(ip.octets()) } },
                sin_zero: [0; 8],
            };
            let rc = ws::bind(s, (&sa as *const ws::SOCKADDR_IN).cast(), std::mem::size_of::<ws::SOCKADDR_IN>() as i32);
            let err = ws::WSAGetLastError().0;
            ws::closesocket(s);
            assert_eq!(rc, ws::SOCKET_ERROR, "가로채기 bind 가 성공하면 안 됨");
            assert!(matches!(err, 10013 | 10048), "{err}");
        }
    }
    drop(b);
    assert_loopback_only();
}

/// 독점 소켓을 닫은 직후 재bind 가 실패해도(문서 "cannot necessarily be reused immediately") +1 로 넘어간다.
#[test]
fn rebind_after_close_lands_on_same_or_next_port() {
    let ip = harness::loopback_ip();
    let plan = SocketPlan { tcp: vec![IpAddr::V4(ip)], udp: vec![] };
    let b = bind_plan(&plan, BASE, 16).unwrap();
    let port = b.port;
    let client = TcpStream::connect((ip, port)).unwrap();
    let (server_side, _) = b.tcp[0].accept().unwrap();
    drop(b);
    let again = bind_plan(&plan, BASE, 16).unwrap();
    assert!(again.port == port || (again.port == port + 1 && again.skipped[0].0 == port), "{} {:?}", again.port, again.skipped);
    eprintln!("닫은 직후 재bind: {}", if again.port == port { "같은 번호" } else { "+1" });
    drop((client, server_side, again));
    assert_loopback_only();
}

// ---- UDP 리셋 ----

/// `SIO_UDP_CONNRESET`·`NETRESET` 을 끈 소켓은 닫힌 포트로 보낸 뒤 수신이 10054 로 깨지지 않는다. 대조군(std 기본 소켓)은
/// 10054 가 난다(S7A O-#27 ⑧ 루프백 실측과 같은 모양) — 시험이 차이를 볼 수 있음을 함께 확인.
#[test]
fn udp_reset_reports_disabled() {
    let closed = {
        let tmp = UdpSocket::bind((harness::loopback_ip(), 0)).unwrap();
        tmp.local_addr().unwrap()
    };
    let ours = sock::bind_udp(SocketAddrV4::new(harness::loopback_ip(), 0), false).unwrap();
    let control = UdpSocket::bind((harness::loopback_ip(), 0)).unwrap();
    udp::send_to(&ours, b"x", closed).unwrap();
    control.send_to(b"x", closed).unwrap();
    std::thread::sleep(Duration::from_millis(150));
    ours.set_nonblocking(true).unwrap();
    control.set_nonblocking(true).unwrap();
    let mut buf = [0u8; 8];
    assert_eq!(udp::try_recv(&ours, &mut buf).unwrap(), Recv::Empty, "리셋 보고가 꺼져 있어야 함");
    let c = control.recv_from(&mut buf).unwrap_err();
    assert_eq!(c.raw_os_error(), Some(10054), "대조군 = 기본 켜짐");
    // 수신 루프가 쓰는 판정은 그 오류를 '버리고 계속' 으로 다룬다.
    control.send_to(b"x", closed).unwrap();
    std::thread::sleep(Duration::from_millis(150));
    assert_eq!(udp::try_recv(&control, &mut buf).unwrap(), Recv::Skipped);
    assert_loopback_only();
}

// ---- 사전 판정·머리말 판정(실제 연결, 응답 0바이트) ----

#[test]
fn prefilter_rejects_with_zero_bytes() {
    let (inst, fake) = mapped_instance(Limits::PRODUCTION, drop_handler());
    let src = harness::loopback_ip();
    let cases = [
        "8.8.8.8",              // 공인
        "::ffff:8.8.8.8",       // 매핑된 공인
        "64:ff9b::c0a8:101",    // NAT64(안에 사설 IPv4)
        "2002:c0a8:101::1",     // 6to4
        "2001:0:4136:e378::1",  // Teredo
        "::c0a8:101",           // IPv4 호환
        "224.0.0.251",          // 멀티캐스트
        "0.1.2.3",              // 0.0.0.0/8
        "240.0.0.1",            // 예약
        "2400:cb00::1",         // 공인 IPv6
    ];
    for c in cases {
        *fake.lock().unwrap() = Some(c.parse().unwrap());
        let mut s = connect(inst.tcp_addr(), src, Header::Link);
        assert!(closed_silently(&mut s, Duration::from_secs(3)), "{c}: 응답 0바이트로 닫혀야 함");
    }
    // 매핑된 CGNAT·CGNAT 미등록 → 사전 판정은 통과, 머리말 판정(TD-2)에서 닫힘.
    for c in ["100.64.1.1", "::ffff:100.64.1.2", "fd7a:115c:a1e0::5"] {
        *fake.lock().unwrap() = Some(c.parse().unwrap());
        let mut s = connect(inst.tcp_addr(), src, Header::Link);
        assert!(closed_silently(&mut s, Duration::from_secs(3)), "{c}");
    }
    assert_eq!(inst.listener.handed_off(), 0);
    let r = inst.listener.take_rejections();
    assert_eq!(r.address, (cases.len() + 3) as u64, "{r:?}");
    assert_eq!(r.peer_rejected()[0], (RejectReason::Address, (cases.len() + 3) as u64));
    // 등록된 CGNAT(trusted 마지막 주소)의 연결 머리말 → 넘어감.
    inst.gate.set_trusted_last_addresses(vec!["100.64.1.1".parse().unwrap()]);
    *fake.lock().unwrap() = Some("::ffff:100.64.1.1".parse().unwrap());
    let _s = connect(inst.tcp_addr(), src, Header::Link);
    assert!(wait_for(|| inst.listener.handed_off() == 1, Duration::from_secs(3)), "등록된 CGNAT 은 통과");
    assert_loopback_only();
}

/// 운영 정책(루프백 거부)은 기능 빌드에서도 인자로 확인한다 — 루프백 출발 연결이 응답 0바이트로 닫힌다.
#[test]
fn production_policy_rejects_loopback() {
    let limits = Limits::PRODUCTION;
    let cfg = ListenerConfig::new(limits).with_policy(LoopbackPolicy::PRODUCTION);
    let inst = Instance::spawn_at(harness::loopback_ip(), BASE, limits, cfg, drop_handler()).unwrap();
    for _ in 0..2 {
        let mut s = connect(inst.tcp_addr(), harness::loopback_ip(), Header::Link);
        assert!(closed_silently(&mut s, Duration::from_secs(3)));
    }
    assert_eq!(inst.listener.handed_off(), 0);
    assert_eq!(inst.listener.take_rejections().address, 2);
    // 응답기도 운영 정책이면 루프백 질의에 응답하지 않는다.
    inst.gate.start_pairing_wait(false, tag());
    let r = Responder::with_policy(inst.gate.clone(), inst.port, ResponderLimits::PRODUCTION, LoopbackPolicy::PRODUCTION);
    let q = Datagram::PairQuery { nonce: [1; 16] }.encode();
    assert_eq!(r.respond(&q, "127.0.0.1:5000".parse().unwrap(), 0), None);
    assert_eq!(r.respond(&q, "[::ffff:127.0.0.1]:5000".parse().unwrap(), 0), None);
    assert_loopback_only();
}

/// 머리말 판정 표(순수) — CTO 결정 ①·S-16·TD-2·§4.3.
#[test]
fn header_gate_table() {
    let w = 120_000;
    let cg: IpAddr = "100.100.1.1".parse().unwrap();
    let ula: IpAddr = "fd7a:115c:a1e0::9".parse().unwrap();
    let lan: IpAddr = "192.168.1.20".parse().unwrap();
    let wait = |ts: bool| GateInputs { pairing_wait: Some(PairingWait { started_ms: 1_000, tailscale: ts, tag: tag() }), ..Default::default() };
    let none = GateInputs::default();
    // 페어링 머리말 — 대기 밖이면 어디서든 닫힘.
    for (r, a) in [(Range::Private, lan), (Range::Cgnat, cg), (Range::Loopback, "127.0.0.1".parse().unwrap())] {
        assert!(!header_allowed(r, a, Header::Pairing, &none, 5_000, w));
    }
    // 미등록 100.64/10: 꺼짐 = 닫힘, 켜짐 120초 안 = 열림, 지나면 닫힘.
    assert!(!header_allowed(Range::Cgnat, cg, Header::Pairing, &wait(false), 1_000, w));
    assert!(header_allowed(Range::Cgnat, cg, Header::Pairing, &wait(true), 1_000, w));
    assert!(header_allowed(Range::Cgnat, cg, Header::Pairing, &wait(true), 1_000 + 119_999, w));
    assert!(!header_allowed(Range::Cgnat, cg, Header::Pairing, &wait(true), 1_000 + 120_000, w));
    // 같은 창에서도 연결 머리말은 TD-2(등록된 주소만).
    assert!(!header_allowed(Range::Cgnat, cg, Header::Link, &wait(true), 2_000, w));
    // fc00::/7 에는 CTO 결정 ① 을 넓히지 않는다(미등록이면 켜져 있어도 닫힘).
    assert!(!header_allowed(Range::UniqueLocal, ula, Header::Pairing, &wait(true), 2_000, w));
    // [주소 직접 입력] 상대(TD-2 ②)의 고유 로컬은 켜짐에서 열림(S-16 + TD-2 — T4 규칙 그대로).
    let mut manual = wait(true);
    manual.manual_pairing_peers = vec![ula];
    assert!(header_allowed(Range::UniqueLocal, ula, Header::Pairing, &manual, 2_000, w));
    // 사설: 대기 중이면 켜짐과 무관하게 페어링 열림, 연결은 늘 열림.
    assert!(header_allowed(Range::Private, lan, Header::Pairing, &wait(false), 2_000, w));
    assert!(header_allowed(Range::Private, lan, Header::Link, &none, 2_000, w));
    // 등록된 CGNAT 의 연결 머리말.
    let trusted = GateInputs { trusted_last_addresses: vec![cg], ..Default::default() };
    assert!(header_allowed(Range::Cgnat, cg, Header::Link, &trusted, 0, w));
}

/// 같은 표를 실제 연결로 — 미등록 100.64/10 페어링 머리말(가짜 시계).
#[test]
fn tailscale_pairing_window_over_real_connections() {
    let (inst, fake) = mapped_instance(Limits::PRODUCTION, drop_handler());
    let src = harness::loopback_ip();
    let try_pair = |addr: &str| -> bool {
        *fake.lock().unwrap() = Some(addr.parse().unwrap());
        let before = inst.listener.handed_off();
        let mut s = connect(inst.tcp_addr(), src, Header::Pairing);
        let silent = closed_silently(&mut s, Duration::from_secs(3));
        assert!(silent, "넘어가도 처리기가 바로 닫으므로 바이트 0");
        inst.listener.handed_off() > before
    };
    assert!(!try_pair("100.88.1.1"), "대기 없음 = 닫힘");
    inst.gate.start_pairing_wait(false, tag());
    assert!(!try_pair("100.88.1.1"), "'Tailscale 주소로 받기' 꺼짐 = 닫힘");
    assert!(try_pair("192.168.1.20"), "사설은 대기 중이면 열림");
    inst.gate.start_pairing_wait(true, tag());
    assert!(try_pair("100.88.1.1"), "켜짐 120초 안 = 열림");
    inst.clock.advance(119_999);
    assert!(try_pair("100.88.1.1"));
    assert!(!try_pair("fd7a:115c:a1e0::7"), "fc00::/7 미등록은 열지 않음");
    inst.clock.advance(1);
    assert!(!try_pair("100.88.1.1"), "120초 지나면 닫힘");
    assert!(!try_pair("192.168.1.20"), "대기가 끝나면 사설도 페어링 닫힘");
    let r = inst.listener.take_rejections();
    assert_eq!((r.address, r.frame), (4, 1), "Tailscale 대역 닫힘 = address, 사설 대기 밖 = frame: {r:?}");
    assert_loopback_only();
}

// ---- 한도 ----

#[test]
fn unauthenticated_limits_and_trusted_reservation() {
    let limits = Limits { handshake_ms: 30_000, ..Limits::PRODUCTION };
    let store: Arc<Mutex<Vec<IncomingConn>>> = Arc::new(Mutex::new(Vec::new()));
    let inst = Instance::spawn(BASE, limits, hold_handler(Arc::clone(&store))).unwrap();
    let (s1, s2, s3, t) = (harness::loopback_ip(), harness::loopback_ip(), harness::loopback_ip(), harness::loopback_ip());
    inst.gate.set_trusted_last_addresses(vec![IpAddr::V4(t)]);
    let mut kept = Vec::new();
    let mut admit = |from: Ipv4Addr, expect: bool| {
        let before = inst.listener.handed_off();
        let mut s = connect(inst.tcp_addr(), from, Header::Link);
        if expect {
            assert!(wait_for(|| inst.listener.handed_off() == before + 1, Duration::from_secs(3)), "받아야 함");
            kept.push(s);
        } else {
            assert!(closed_silently(&mut s, Duration::from_secs(3)), "즉시 닫혀야 함");
            assert_eq!(inst.listener.handed_off(), before);
        }
    };
    admit(s1, true);
    admit(s1, true);
    admit(s1, false); // 같은 주소 2개까지
    admit(s2, true); // 일반 3개째
    admit(s3, false); // 4번째 칸은 신뢰 기기 몫(CTO 결정 ②)
    admit(t, true); // 신뢰 기기 마지막 주소는 예약 칸으로
    admit(t, false); // 전체 4
    assert_eq!(inst.listener.open_unauthenticated(), 4);
    assert_eq!(inst.listener.take_rejections().limit, 3);
    // 처리기가 인증 완료로 옮기면 한도에서 빠진다.
    {
        let mut held = store.lock().unwrap();
        assert!(held[0].mark_authenticated(tcp::AUTH_LIFETIME));
        assert_eq!(held[0].phase(), Phase::Authenticated);
    }
    assert_eq!(inst.listener.open_unauthenticated(), 3);
    admit(t, true);
    assert!(wait_for(|| store.lock().unwrap().len() == 5, Duration::from_secs(2)));
    store.lock().unwrap().clear(); // 버리면 슬롯이 돌아온다
    assert!(wait_for(|| inst.listener.open_unauthenticated() == 0, Duration::from_secs(2)));
    admit(s3, true);
    drop(kept);
    assert_loopback_only();
}

/// 5초 시한 — 처리기가 시한을 쓰지 않고 막혀 있어도 감시가 끊는다(운영 한도 그대로). 머리말을 안 보내는 연결도 5초에 닫힌다.
#[test]
fn handshake_deadline_five_seconds() {
    let handler: ConnHandler = Arc::new(|mut c: IncomingConn| {
        let s = c.stream();
        s.set_read_timeout(None).unwrap();
        let mut b = [0u8; 1];
        let _ = s.read(&mut b); // 시한을 쓰지 않는 처리기
    });
    let inst = Instance::spawn(BASE, Limits::PRODUCTION, handler).unwrap();
    let addr = inst.tcp_addr();
    let silent_after_header = std::thread::spawn(move || {
        let t0 = Instant::now();
        let mut s = connect(addr, harness::loopback_ip(), Header::Link);
        assert!(closed_silently(&mut s, Duration::from_secs(10)));
        t0.elapsed()
    });
    let no_header = std::thread::spawn(move || {
        let t0 = Instant::now();
        let mut s = sock::connect_from(IpAddr::V4(harness::loopback_ip()), addr, Duration::from_secs(2)).unwrap();
        assert!(closed_silently(&mut s, Duration::from_secs(10)));
        t0.elapsed()
    });
    for (name, t) in [("머리말 뒤 침묵", silent_after_header.join().unwrap()), ("머리말 없음", no_header.join().unwrap())] {
        eprintln!("{name}: {} ms 에 닫힘", t.as_millis());
        assert!(t >= Duration::from_millis(4_900) && t <= Duration::from_millis(6_500), "{name}: {t:?}");
    }
    assert_eq!(inst.listener.take_rejections().timeout, 1);
    assert!(wait_for(|| inst.listener.open_unauthenticated() == 0, Duration::from_secs(2)));
    assert_loopback_only();
}

#[test]
fn pairing_slot_is_single() {
    let limits = Limits { handshake_ms: 30_000, ..Limits::PRODUCTION };
    let results: Arc<Mutex<Vec<bool>>> = Arc::new(Mutex::new(Vec::new()));
    let store: Arc<Mutex<Vec<IncomingConn>>> = Arc::new(Mutex::new(Vec::new()));
    let (r2, st2) = (Arc::clone(&results), Arc::clone(&store));
    let handler: ConnHandler = Arc::new(move |mut c: IncomingConn| {
        r2.lock().unwrap().push(c.promote_to_pairing());
        st2.lock().unwrap().push(c);
    });
    let inst = Instance::spawn(BASE, limits, handler).unwrap();
    inst.gate.start_pairing_wait(false, tag());
    let mut kept = Vec::new();
    for i in 1..=2 {
        kept.push(connect(inst.tcp_addr(), harness::loopback_ip(), Header::Pairing));
        assert!(wait_for(|| results.lock().unwrap().len() == i, Duration::from_secs(3)));
    }
    assert_eq!(*results.lock().unwrap(), vec![true, false], "페어링 전용 슬롯 1개");
    assert_eq!(inst.listener.open_unauthenticated(), 1, "옮겨 간 연결은 미인증 한도에서 빠짐");
    {
        let held = store.lock().unwrap();
        assert_eq!(held[0].phase(), Phase::Pairing);
        let left = held[0].deadline().saturating_duration_since(Instant::now());
        assert!(left > Duration::from_secs(110) && left <= Duration::from_secs(120), "시한 = 대기 끝: {left:?}");
    }
    store.lock().unwrap().clear();
    kept.push(connect(inst.tcp_addr(), harness::loopback_ip(), Header::Pairing));
    assert!(wait_for(|| results.lock().unwrap().len() == 3, Duration::from_secs(3)));
    assert!(results.lock().unwrap()[2], "슬롯이 비면 다시 옮길 수 있음");
    // 연결 머리말은 페어링 슬롯으로 옮기지 못한다.
    let (rl, sl) = (Arc::new(Mutex::new(None)), Arc::new(Mutex::new(Vec::new())));
    let (rl2, sl2) = (Arc::clone(&rl), Arc::clone(&sl));
    let h2: ConnHandler = Arc::new(move |mut c: IncomingConn| {
        *rl2.lock().unwrap() = Some(c.promote_to_pairing());
        sl2.lock().unwrap().push(c);
    });
    let inst2 = Instance::spawn(BASE, limits, h2).unwrap();
    inst2.gate.start_pairing_wait(false, tag());
    let _k = connect(inst2.tcp_addr(), harness::loopback_ip(), Header::Link);
    assert!(wait_for(|| rl.lock().unwrap().is_some(), Duration::from_secs(3)));
    assert_eq!(*rl.lock().unwrap(), Some(false));
    drop(kept);
    assert_loopback_only();
}

#[test]
fn per_address_failures_ignored_then_expire() {
    let handler: ConnHandler = Arc::new(|c: IncomingConn| c.reject(RejectReason::Handshake));
    let (inst, fake) = mapped_instance(Limits::PRODUCTION, handler);
    let src = harness::loopback_ip();
    let attempt = |expect_handoff: bool| {
        let before = inst.listener.handed_off();
        let mut s = connect(inst.tcp_addr(), src, Header::Link);
        assert!(closed_silently(&mut s, Duration::from_secs(3)));
        if expect_handoff {
            assert!(wait_for(|| inst.listener.handed_off() == before + 1, Duration::from_secs(2)));
        } else {
            std::thread::sleep(Duration::from_millis(50));
            assert_eq!(inst.listener.handed_off(), before);
        }
    };
    *fake.lock().unwrap() = Some("192.168.7.7".parse().unwrap());
    for _ in 0..11 {
        attempt(true); // 핸드셰이크 실패 11번(10 초과)
    }
    attempt(false); // 1분 무시
    inst.clock.advance(59_999);
    attempt(false);
    inst.clock.advance(1);
    attempt(true); // 시간 만료로 풀림(래치 아님)
    let r = inst.listener.take_rejections();
    assert_eq!((r.handshake, r.ignored), (12, 2), "{r:?}");
    // 사전 판정 실패도 같은 규칙.
    *fake.lock().unwrap() = Some("8.8.4.4".parse().unwrap());
    for _ in 0..12 {
        let mut s = connect(inst.tcp_addr(), src, Header::Link);
        assert!(closed_silently(&mut s, Duration::from_secs(3)));
    }
    let r = inst.listener.take_rejections();
    assert_eq!((r.address, r.ignored), (11, 1), "{r:?}");
    inst.clock.advance(60_000);
    let mut s = connect(inst.tcp_addr(), src, Header::Link);
    assert!(closed_silently(&mut s, Duration::from_secs(3)));
    assert_eq!(inst.listener.take_rejections().address, 1);
    assert_loopback_only();
}

/// R5-T8b · T10 F-3 반증: 허용 범위 주소 두 곳이 아무것도 보내지 않는 연결로 미인증 슬롯(신뢰 예약 밖 3칸)을 계속 붙잡는 동안 진짜
/// 조이너가 들어오는가. 머리말 전 침묵이 주소별 실패로 세어져 두 주소가 1분 무시에 걸리면 슬롯이 풀린다. 대조: 붙잡기가 시작된
/// 직후(실패가 쌓이기 전)에는 조이너가 막힌다. 시한 0.4초로 줄인 것 말고는 운영 한도 그대로(같은 주소 2·전체 4·예약 1·실패 10).
#[test]
fn header_stage_silence_is_struck_so_slot_holders_cannot_starve_a_joiner() {
    use std::sync::atomic::AtomicBool;
    let limits = Limits { handshake_ms: 400, ..Limits::PRODUCTION };
    let joined: Arc<Mutex<Vec<IpAddr>>> = Arc::new(Mutex::new(Vec::new()));
    let j2 = Arc::clone(&joined);
    let handler: ConnHandler = Arc::new(move |c: IncomingConn| j2.lock().unwrap().push(c.peer().ip()));
    let inst = Instance::spawn(BASE, limits, handler).unwrap();
    let addr = inst.tcp_addr();
    let (a, b, joiner) = (harness::loopback_ip(), harness::loopback_ip(), harness::loopback_ip());
    let stop = Arc::new(AtomicBool::new(false));
    // 붙잡는 쪽: 주소마다 연결 칸 수만큼, 닫히면 곧바로 다시 연다(머리말 없이 침묵).
    let mut holders = Vec::new();
    for (ip, n) in [(a, 2usize), (b, 1usize)] {
        for _ in 0..n {
            let stop = Arc::clone(&stop);
            holders.push(std::thread::spawn(move || {
                while !stop.load(Ordering::SeqCst) {
                    if let Ok(mut s) = sock::connect_from(IpAddr::V4(ip), addr, Duration::from_secs(2)) {
                        let _ = closed_silently(&mut s, Duration::from_secs(3));
                    }
                    std::thread::sleep(Duration::from_millis(5));
                }
            }));
        }
    }
    assert!(wait_for(|| inst.listener.open_unauthenticated() == 3, Duration::from_secs(3)), "붙잡기: 미인증 3칸이 찼다");
    // 대조: 실패가 쌓이기 전 — 조이너는 바로 닫힌다(슬롯 부족).
    let mut s = connect(addr, joiner, Header::Link);
    assert!(closed_silently(&mut s, Duration::from_secs(1)), "대조: 붙잡힌 동안 조이너 거절");
    assert!(joined.lock().unwrap().is_empty());
    // 붙잡는 쪽은 0.4초마다 시한 초과로 닫히고 곧바로 다시 연다. 실패 11번(10 초과)이면 그 주소는 1분 무시 — 주소 a(2칸)는 약 2.2초,
    // b(1칸)는 약 4.4초. 여유를 두고 6초 뒤에 본다(그동안 조이너는 시도하지 않는다 — 슬롯 경합 우연을 판정에서 뺀다).
    std::thread::sleep(Duration::from_secs(6));
    let r = inst.listener.take_rejections();
    // 붙잡는 쪽이 계속 다시 여는 중에 진짜 조이너가 한 번에 들어간다(두 주소가 무시돼 붙잡힌 칸이 없다).
    assert!(wait_for(|| inst.listener.open_unauthenticated() == 0, Duration::from_secs(2)), "붙잡힌 슬롯이 풀렸다");
    let mut s = connect(addr, joiner, Header::Link);
    let entered = wait_for(|| joined.lock().unwrap().contains(&IpAddr::V4(joiner)), Duration::from_secs(2));
    let _ = closed_silently(&mut s, Duration::from_millis(600));
    stop.store(true, Ordering::SeqCst);
    for h in holders {
        h.join().unwrap();
    }
    // 붙잡기를 멈춘 뒤(칸 경합 없음): 무시 중인 주소의 연결은 받자마자 닫힌다 — 무시가 아니면 시한(0.4초)까지 기다린다.
    for ip in [a, b] {
        let t = Instant::now();
        let mut s = sock::connect_from(IpAddr::V4(ip), addr, Duration::from_secs(2)).unwrap();
        assert!(closed_silently(&mut s, Duration::from_secs(2)));
        assert!(t.elapsed() < Duration::from_millis(250), "{ip}: 무시 중이면 즉시 닫힘 {:?}", t.elapsed());
    }
    eprintln!("F-3 6초 동안 거부 집계 {r:?} · 조이너 진입 {entered}");
    assert!(r.timeout >= 22, "머리말 전 침묵(시한 초과)이 두 주소에서 10번 넘게 세어졌다: {r:?}");
    assert!(r.ignored > 0, "두 주소가 1분 무시에 걸렸다: {r:?}");
    assert!(entered, "붙잡던 주소가 무시되는 동안 진짜 조이너가 들어간다");
    assert_loopback_only();
}

// ---- 프레이밍 ----

#[test]
fn header_and_length_violations_close_silently() {
    let frames = Arc::new(AtomicU64::new(0));
    let f2 = Arc::clone(&frames);
    let handler: ConnHandler = Arc::new(move |mut c: IncomingConn| match c.read_message() {
        Err(FrameError::BadLength) => {
            f2.fetch_add(1, Ordering::SeqCst);
            c.reject(RejectReason::Frame);
        }
        Err(_) => {}
        Ok(m) => {
            let _ = c.write_message(&m);
        }
    });
    let inst = Instance::spawn(BASE, Limits::PRODUCTION, handler).unwrap();
    let raw = |bytes: &[u8]| {
        let mut s = sock::connect_from(IpAddr::V4(harness::loopback_ip()), inst.tcp_addr(), Duration::from_secs(2)).unwrap();
        s.write_all(bytes).unwrap();
        s
    };
    for bad in [&b"PCDX\x01L"[..], b"PCDK\x02L", b"PCDK\x01Q", b"GET / HTTP/1.1\r\n\r\n"] {
        let mut s = raw(bad);
        assert!(closed_silently(&mut s, Duration::from_secs(3)), "{bad:?}");
    }
    // 대기 밖 페어링 머리말(사설·루프백 대역) → frame.
    let mut s = raw(b"PCDK\x01P");
    assert!(closed_silently(&mut s, Duration::from_secs(3)));
    // 길이 0.
    let mut s = raw(b"PCDK\x01L\x00\x00");
    assert!(closed_silently(&mut s, Duration::from_secs(3)));
    assert!(wait_for(|| frames.load(Ordering::SeqCst) == 1, Duration::from_secs(2)));
    let r = inst.listener.take_rejections();
    assert_eq!(r.frame, 6, "{r:?}");
    assert_eq!(inst.listener.handed_off(), 1);
    // 정상 메시지는 메아리(최대 길이 65,535 포함).
    let mut s = connect(inst.tcp_addr(), harness::loopback_ip(), Header::Link);
    let dl = Instant::now() + Duration::from_secs(3);
    let big = vec![0x5Au8; frame::MAX_NOISE_MESSAGE];
    frame::write_message(&mut s, &big, dl).unwrap();
    assert_eq!(frame::read_message(&mut s, dl).unwrap(), big);
    assert!(matches!(frame::write_message(&mut s, &vec![0u8; frame::MAX_NOISE_MESSAGE + 1], dl), Err(FrameError::BadLength)));
    assert!(matches!(frame::write_message(&mut s, &[], dl), Err(FrameError::BadLength)));
    assert!(matches!(frame::check_app_plaintext(&vec![b'{'; 16 * 1024 + 1]), Err(FrameError::TooLarge)));
    assert_loopback_only();
}

// ---- 두 인스턴스 IK (프레이밍 위 — 핸드셰이크 시간 실측, MASTERPLAN-R5 D-4) ----

#[test]
fn two_instances_same_port_ik_over_frames() {
    let kb = X25519KeyPair::generate().unwrap();
    let b_pub = *kb.public_key();
    let blob = Arc::new(kb.export_private_blob().unwrap().expose().to_vec());
    let handler_b: ConnHandler = Arc::new(move |mut c: IncomingConn| {
        let s = X25519KeyPair::from_private_blob(&blob).unwrap();
        let mut hs = HandshakeState::new(Pattern::Ik, Role::Responder, PROLOGUE_LINK, &s, None).unwrap();
        let Ok(m1) = c.read_message() else { return };
        if hs.read_message(&m1).is_err() {
            c.reject(RejectReason::Handshake);
            return;
        }
        let m2 = hs.write_message(&[]).unwrap();
        c.write_message(&m2).unwrap();
        let mut t = hs.into_transport().unwrap();
        assert!(c.mark_authenticated(tcp::AUTH_LIFETIME));
        let Ok(req) = c.read_message() else { return };
        let pt = t.decrypt(&req).unwrap();
        frame::check_app_plaintext(&pt).unwrap();
        let resp = t.encrypt(&pt).unwrap();
        let _ = c.write_message(&resp);
    });
    let a = Instance::spawn(BASE, Limits::PRODUCTION, drop_handler()).unwrap();
    let b = Instance::spawn(BASE, Limits::PRODUCTION, handler_b).unwrap();
    assert_eq!(a.port, b.port, "두 인스턴스가 서로 다른 루프백 주소에서 같은 번호");
    let ka = X25519KeyPair::generate().unwrap();
    let mut times = Vec::new();
    for i in 0..20u32 {
        let t0 = Instant::now();
        let mut s = connect(b.tcp_addr(), a.ip, Header::Link);
        let dl = Instant::now() + Duration::from_secs(5);
        let mut hs = HandshakeState::new(Pattern::Ik, Role::Initiator, PROLOGUE_LINK, &ka, Some(b_pub)).unwrap();
        frame::write_message(&mut s, &hs.write_message(&[]).unwrap(), dl).unwrap();
        let m2 = frame::read_message(&mut s, dl).unwrap();
        hs.read_message(&m2).unwrap();
        let mut t = hs.into_transport().unwrap();
        times.push(t0.elapsed());
        let body = format!("{{\"type\":\"state_request\",\"n\":{i}}}");
        frame::write_message(&mut s, &t.encrypt(body.as_bytes()).unwrap(), dl).unwrap();
        let back = t.decrypt(&frame::read_message(&mut s, dl).unwrap()).unwrap();
        assert_eq!(back, body.as_bytes());
        assert!(closed_silently(&mut s, Duration::from_secs(3)), "요청 1개 + 응답 1개 후 닫힘");
    }
    times.sort();
    eprintln!(
        "IK(연결+핸드셰이크, 루프백, 디버그 빌드) 20회: p50 {:.2} ms · 최대 {:.2} ms",
        times[10].as_secs_f64() * 1e3,
        times[19].as_secs_f64() * 1e3
    );
    assert_eq!(b.listener.handed_off(), 20);
    assert_eq!(b.listener.open_unauthenticated(), 0);
    // 모르는 키(다른 응답자 키를 안다고 믿는 개시자) → 응답 0바이트, handshake 집계.
    let wrong = *X25519KeyPair::generate().unwrap().public_key();
    let mut s = connect(b.tcp_addr(), a.ip, Header::Link);
    let dl = Instant::now() + Duration::from_secs(5);
    let mut hs = HandshakeState::new(Pattern::Ik, Role::Initiator, PROLOGUE_LINK, &ka, Some(wrong)).unwrap();
    frame::write_message(&mut s, &hs.write_message(&[]).unwrap(), dl).unwrap();
    assert!(closed_silently(&mut s, Duration::from_secs(3)));
    assert!(wait_for(|| b.listener.take_rejections().handshake == 1, Duration::from_secs(2)));
    assert_loopback_only();
}

// ---- 발견 ----

fn joiner_to(inst: &Instance) -> Sender {
    Sender::open(harness::loopback_ip(), vec![inst.tcp_addr()]).unwrap()
}

fn raw_udp() -> UdpSocket {
    let s = UdpSocket::bind((harness::loopback_ip(), 0)).unwrap();
    s.set_read_timeout(Some(Duration::from_millis(400))).unwrap();
    s
}

fn answer(s: &UdpSocket) -> Option<Vec<u8>> {
    let mut b = [0u8; 128];
    s.recv_from(&mut b).ok().map(|(n, _)| b[..n].to_vec())
}

#[test]
fn pair_query_and_answer() {
    let inst = Instance::spawn(BASE, Limits::PRODUCTION, drop_handler()).unwrap();
    let quick = QueryTiming { rounds: 1, interval: Duration::from_millis(400) };
    assert!(discover::pair_query(&[joiner_to(&inst)], quick, POLICY).unwrap().is_empty(), "대기 중이 아니면 응답 0");
    let t = WaitTag::generate().unwrap();
    inst.gate.start_pairing_wait(false, t);
    let found = discover::pair_query(&[joiner_to(&inst)], QueryTiming { rounds: 3, interval: Duration::from_millis(300) }, POLICY).unwrap();
    assert_eq!(found, vec![discover::PairCandidate { addr: IpAddr::V4(inst.ip), port: inst.port, tag: t }]);
    // 짧은·긴·채움 위반·머리 위반 질의는 무시. 정상 질의만 28바이트 응답.
    let s = raw_udp();
    let mut q = Datagram::PairQuery { nonce: [9; 16] }.encode();
    let mut bad = vec![q[..31].to_vec(), [q.clone(), vec![0]].concat()];
    let mut pad = q.clone();
    pad[31] = 1;
    bad.push(pad);
    let mut ver = q.clone();
    ver[4] = 2;
    bad.push(ver);
    let mut magic = q.clone();
    magic[0] = b'X';
    bad.push(magic);
    for b in &bad {
        s.send_to(b, inst.tcp_addr()).unwrap();
        assert_eq!(answer(&s), None, "{} 바이트 질의는 무시", b.len());
    }
    inst.clock.advance(1_000);
    q[6] = 1;
    s.send_to(&q, inst.tcp_addr()).unwrap();
    let a = answer(&s).expect("정상 질의 응답");
    assert_eq!(a.len(), 28);
    assert!(a.len() <= q.len(), "증폭 없음");
    // 같은 발신자 초당 1회.
    s.send_to(&q, inst.tcp_addr()).unwrap();
    assert_eq!(answer(&s), None);
    inst.clock.advance(1_000);
    s.send_to(&q, inst.tcp_addr()).unwrap();
    assert!(answer(&s).is_some());
    // 대기가 끝나면 응답 0.
    inst.clock.advance(120_000);
    s.send_to(&q, inst.tcp_addr()).unwrap();
    assert_eq!(answer(&s), None);
    assert_loopback_only();
}

/// 응답기의 발신자 판정(순수 호출) — Tailscale·공인·NAT64·매핑 주소 발신자에게는 응답하지 않는다.
#[test]
fn responder_ignores_non_lan_senders() {
    let inst = Instance::spawn(BASE, Limits::PRODUCTION, drop_handler()).unwrap();
    inst.gate.start_pairing_wait(true, tag());
    let q = Datagram::PairQuery { nonce: [4; 16] }.encode();
    for from in ["100.64.0.1:5000", "[fd7a:115c:a1e0::1]:5000", "8.8.8.8:5000", "[64:ff9b::c0a8:101]:5000", "[::ffff:100.64.0.2]:5000"] {
        assert_eq!(inst.responder.respond(&q, from.parse().unwrap(), 0), None, "{from}");
    }
    assert!(inst.responder.respond(&q, "192.168.0.9:5000".parse().unwrap(), 0).is_some());
    assert!(inst.responder.respond(&q, "[::ffff:169.254.3.3]:5000".parse().unwrap(), 0).is_some(), "매핑된 링크 로컬은 풀어서 통과");
    assert_eq!(inst.responder.respond(&q, "192.168.0.10:0".parse().unwrap(), 0), None, "포트 0");
    assert_loopback_only();
}

#[test]
fn locate_tags_window_replay_and_tag2() {
    let ka = X25519KeyPair::generate().unwrap();
    let kb = X25519KeyPair::generate().unwrap();
    let kc = X25519KeyPair::generate().unwrap();
    let k_ab = kloc::k_loc(&ka, kb.public_key()).unwrap();
    let k_ba = kloc::k_loc(&kb, ka.public_key()).unwrap();
    assert_eq!(k_ab.expose(), k_ba.expose());
    let k_ac = kloc::k_loc(&ka, kc.public_key()).unwrap();
    let b = Instance::spawn(BASE, Limits::PRODUCTION, drop_handler()).unwrap();
    let w = 1_800_000_000u64;
    b.wall.set(w);
    let wait = Duration::from_millis(400);
    assert!(discover::locate(&[joiner_to(&b)], &k_ab, w, wait, POLICY).unwrap().is_empty(), "K_loc 없음(pending·revoked 만) = 응답 0");
    b.responder.set_trusted_k_locs(vec![k_ac.clone(), k_ba.clone()]);
    assert_eq!(discover::locate(&[joiner_to(&b)], &k_ab, w, wait, POLICY).unwrap(), vec![b.tcp_addr()]);
    assert_eq!(discover::locate(&[joiner_to(&b)], &k_ab, w + 60, wait, POLICY).unwrap(), vec![b.tcp_addr()], "b+1");
    assert_eq!(discover::locate(&[joiner_to(&b)], &k_ab, w - 60, wait, POLICY).unwrap(), vec![b.tcp_addr()], "b-1");
    assert!(discover::locate(&[joiner_to(&b)], &k_ab, w + 120, wait, POLICY).unwrap().is_empty(), "시계 2분 차이 = 조용히 실패");
    let k_other = kloc::k_loc(&kc, kb.public_key()).unwrap(); // B 가 모르는 쌍
    assert!(discover::locate(&[joiner_to(&b)], &k_other, w, wait, POLICY).unwrap().is_empty());
    // 같은 nonce 는 2분 동안 한 번만.
    let s = raw_udp();
    let nonce = [0x33u8; 16];
    let q = Datagram::LocateQuery { nonce, tag: discover::locate_query_tag(&k_ab, discover::minute_bucket(w), &nonce).unwrap() }.encode();
    s.send_to(&q, b.tcp_addr()).unwrap();
    let a = answer(&s).expect("첫 응답");
    assert_eq!(a.len(), 40);
    match Datagram::parse(&a) {
        Some(Datagram::LocateAnswer { nonce: n, port, tag2 }) => {
            assert_eq!((n, port), (nonce, b.port));
            assert_eq!(tag2, discover::locate_answer_tag(&k_ab, &nonce, b.port).unwrap());
        }
        other => panic!("{other:?}"),
    }
    s.send_to(&q, b.tcp_addr()).unwrap();
    assert_eq!(answer(&s), None, "재전송 무응답");
    b.clock.advance(120_000);
    s.send_to(&q, b.tcp_addr()).unwrap();
    assert!(answer(&s).is_some(), "2분 뒤 다시");
    // 채움 위반 LOCATE 는 무시.
    let mut padded = q.clone();
    padded[39] = 1;
    b.clock.advance(120_000);
    s.send_to(&padded, b.tcp_addr()).unwrap();
    assert_eq!(answer(&s), None);
    assert_loopback_only();
}

/// 질의자는 `tag2` 가 맞는 응답만 후보로 쓴다 — 가짜 응답자(틀린 `tag2`·틀린 nonce·범위 밖 포트)는 버린다.
#[test]
fn locate_rejects_forged_answers() {
    let ka = X25519KeyPair::generate().unwrap();
    let kb = X25519KeyPair::generate().unwrap();
    let k = kloc::k_loc(&ka, kb.public_key()).unwrap();
    let fake = UdpSocket::bind((harness::loopback_ip(), 0)).unwrap();
    let fake_addr = fake.local_addr().unwrap();
    let k2 = k.clone();
    let srv = std::thread::spawn(move || {
        fake.set_read_timeout(Some(Duration::from_secs(5))).unwrap();
        let mut out = Vec::new();
        for mode in 0..4 {
            let mut buf = [0u8; 64];
            let (n, from) = fake.recv_from(&mut buf).unwrap();
            let Some(Datagram::LocateQuery { nonce, .. }) = Datagram::parse(&buf[..n]) else { panic!() };
            let good = discover::locate_answer_tag(&k2, &nonce, 46410).unwrap();
            let replies = match mode {
                0 => vec![Datagram::LocateAnswer { nonce, port: 46410, tag2: [0; 16] }],
                1 => vec![Datagram::LocateAnswer { nonce: [1; 16], port: 46410, tag2: good }],
                2 => vec![Datagram::LocateAnswer { nonce, port: 50000, tag2: discover::locate_answer_tag(&k2, &nonce, 50000).unwrap() }],
                _ => vec![Datagram::LocateAnswer { nonce, port: 46410, tag2: good }],
            };
            for r in replies {
                fake.send_to(&r.encode(), from).unwrap();
            }
            out.push(mode);
        }
        out
    });
    let w = 1_800_000_000;
    let run = || {
        let s = Sender::open(harness::loopback_ip(), vec![fake_addr]).unwrap();
        discover::locate(&[s], &k, w, Duration::from_millis(500), POLICY).unwrap()
    };
    assert!(run().is_empty(), "틀린 tag2");
    assert!(run().is_empty(), "다른 nonce");
    assert!(run().is_empty(), "포트 49151 초과");
    assert_eq!(run(), vec![SocketAddr::new(fake_addr.ip(), 46410)], "맞는 tag2 만 후보");
    assert_eq!(srv.join().unwrap().len(), 4);
    assert_loopback_only();
}
