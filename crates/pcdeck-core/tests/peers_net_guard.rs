//! R5-T5 시험 빌드 관문 — `test-loopback` 빌드의 `peers::net` 은 루프백이 아닌 주소에 bind·연결·송신하지 않는다(소켓을 만들기
//! **전에** 거부). 이 묶음만 관문을 일부러 건드린다(관문 횟수 0 을 단언하는 `peers_net.rs` 와 프로세스를 나눔).
//!
//! 거부 대상 주소는 관문이 망가져도 패킷이 나가지 않는 것으로만 고른다: bind 는 이 PC 에 없는 문서용 주소(192.0.2.1 —
//! RFC 5737, bind 자체가 패킷을 만들지 않음), 연결·송신은 `0.0.0.0`(Windows 가 목적지로 거부). 실제 LAN·Tailscale 주소는
//! 쓰지 않는다(방화벽 이벤트 위험).

use std::net::{IpAddr, Ipv4Addr, SocketAddr, SocketAddrV4, UdpSocket};
use std::time::Duration;

use pcdeck_core::peers::addr::{Header, LoopbackPolicy};
use pcdeck_core::peers::discover::Sender;
use pcdeck_core::peers::net::harness::{self, blocked_non_loopback, is_guard_error};
use pcdeck_core::peers::net::{BindError, SocketPlan, bind_plan, sock, tcp, udp};

#[test]
fn guard_blocks_non_loopback_before_any_socket() {
    let doc = Ipv4Addr::new(192, 0, 2, 1);
    let nowhere: SocketAddr = "0.0.0.0:9".parse().unwrap();
    let start = blocked_non_loopback();

    let e = sock::listen_tcp(SocketAddr::new(IpAddr::V4(doc), 46410), 16).unwrap_err();
    assert!(is_guard_error(&e), "{e}");
    let e = sock::bind_udp(SocketAddrV4::new(doc, 46410), false).unwrap_err();
    assert!(is_guard_error(&e), "{e}");
    match bind_plan(&SocketPlan { tcp: vec![IpAddr::V4(doc)], udp: vec![] }, 46410, 16) {
        Err(BindError::Io(e)) => assert!(is_guard_error(&e), "+1 로 넘어가지 않고 바로 실패: {e}"),
        other => panic!("{other:?}"),
    }
    let e = Sender::open(doc, vec![]).err().expect("보내기 소켓도 관문");
    assert!(is_guard_error(&e));
    let e = sock::connect_from(IpAddr::V4(Ipv4Addr::LOCALHOST), nowhere, Duration::from_millis(200)).unwrap_err();
    assert!(is_guard_error(&e), "{e}");
    let lo = UdpSocket::bind((harness::loopback_ip(), 0)).unwrap();
    let e = udp::send_to(&lo, b"x", nowhere).unwrap_err();
    assert!(is_guard_error(&e), "{e}");

    assert_eq!(blocked_non_loopback() - start, 6, "여섯 번 모두 관문에서 멈춤");
    // 운영 경로의 주소 표도 그대로: 공인 대상은 관문 전에 ADDRESS_NOT_ALLOWED.
    assert!(matches!(
        tcp::dial("8.8.8.8:46410".parse().unwrap(), None, Header::Link, Duration::from_millis(200), LoopbackPolicy::TEST_LOOPBACK),
        Err(tcp::DialError::AddressNotAllowed)
    ));
    assert_eq!(blocked_non_loopback() - start, 6);
    // 이 프로세스에 루프백 밖 소켓 없음.
    assert!(harness::external_sockets().unwrap().is_empty());
}
