//! 기기 간 전송 (R5-T5 — PAIRING-SPEC v0.2.3 §4.1~§4.6, MASTERPLAN-R5 D-4·R5-T5 행). 소켓·프레이밍·한도만 — 핸드셰이크·
//! 메시지 처리·DB 는 T6(`handler.rs` 등)가 이 모듈 위에 얹는다. **이 모듈은 DB 를 열지 않는다**(`devices.last_address` 갱신은
//! IK 성공 뒤 T6 만 — 사양 §5.2 S-17 이 구조로 지켜진다).
//!
//! | 모듈 | 내용 |
//! |---|---|
//! | [`sock`] | Winsock 직접 호출: 수신 소켓 생성 순서(§4.1), UDP 오류 끄기, 어댑터 주소에서 거는 연결, 시험 빌드 루프백 관문 |
//! | [`adapters`] | 어댑터 주소 열거(`GetAdaptersAddresses`) · 물리 어댑터 판정(`IfType` 6/71 + `ConnectorPresent`) · bind 계획 |
//! | [`frame`] | 머리말 6바이트 · 2바이트 길이 + Noise 메시지 · 앱 평문 16 KiB · 총 시한 읽기 |
//! | [`tcp`] | 수신(사전 판정·한도·머리말 판정·감시) · 거는 연결 |
//! | [`udp`] | UDP 수신 루프(`WSAPoll` + 비차단 수신, 리셋 오류는 그 수신만 버림) · 보내기 |
//! | `harness` | (`test-loopback` 기능 빌드만) 한 PC 두 인스턴스 루프백 시험 기반 |
//!
//! **bind 는 어댑터 주소마다**(§4.5·§4.6 — §4.1 의 "듀얼 스택 소켓 1개" 보다 우선): 기본은 그 PC 의 Tailscale IPv4 주소에만,
//! "같은 공유기에서도 연결 받기" 를 켜면 물리 LAN 주소에도. `0.0.0.0`·`::` bind 는 하지 않는다([`adapters::plan`] 이 만들지 않고,
//! [`bind_plan`] 이 거부한다). TCP·UDP·여러 주소가 **같은 포트 번호**를 쓴다 — 한 소켓이라도 그 번호를 못 잡으면 묶음 전체를
//! 닫고 +1([`bind_plan`]).
//!
//! 공식 문서 대조(learn.microsoft.com, 2026-11-18 — `evidence` 는 회차 보고에):
//! - `WSASocketW`: `WSA_FLAG_OVERLAPPED`(0x01) · `WSA_FLAG_NO_HANDLE_INHERIT`(0x80) · `WSANOTINITIALISED`("A successful WSAStartup call
//!   must occur before using this function") — std 가 아직 Winsock 을 초기화하지 않았을 수 있어 [`sock`] 이 `WSAStartup` 을 한 번 부른다.
//! - `SOL_SOCKET` 옵션 표: `SO_RCVTIMEO`/`SO_SNDTIMEO` "If the socket is created using the WSASocket function, then the dwFlags parameter
//!   must have the WSA_FLAG_OVERLAPPED attribute set for the timeout to function properly. Otherwise the timeout never takes effect."
//! - "Using SO_REUSEADDR and SO_EXCLUSIVEADDRUSE": "All server applications must set SO_EXCLUSIVEADDRUSE"; 다른 특정 주소끼리는 같은
//!   번호 bind 가 충돌하지 않음(시험이 127.x 두 주소로 두 인스턴스를 같은 번호에 연다); 특정 주소 독점 뒤의 와일드카드 bind 는
//!   "bound to all interfaces except the specific address" 로 성공(가로채기 아님 — 시험은 와일드카드 bind 를 하지 않는다);
//!   "cannot necessarily be reused immediately after socket closure" → +1.
//! - Winsock IOCTLs: `SIO_UDP_CONNRESET` "Set to FALSE to disable reporting", `SIO_UDP_NETRESET` "Pass FALSE to disable reporting".
//! - `GetAdaptersAddresses`: 15 KB 버퍼 권장·`ERROR_BUFFER_OVERFLOW` 면 크기를 돌려줌, Windows 10 부터 순서 = 경로 메트릭.
//!   `IP_ADAPTER_ADDRESSES`: `IfType` 6 = 이더넷, 71 = IEEE 802.11, `OperStatus` 1 = Up. `IP_ADAPTER_UNICAST_ADDRESS`:
//!   `OnLinkPrefixLength`(IPv4 는 32 이하), `DadState`.
//! - `MIB_IF_ROW2.InterfaceAndOperStatusFlags`: 비트 순서 HardwareInterface·FilterInterface·**ConnectorPresent**(비트 2 —
//!   "This value is set if there is a physical network adapter"). `GetIfEntry2`: 입력은 `InterfaceLuid` 또는 `InterfaceIndex`.
//! - `GetTickCount64`: 부팅 뒤 경과 밀리초, 해상도 10~16 ms.

pub mod adapters;
pub mod frame;
#[cfg(feature = "test-loopback")]
pub mod harness;
pub mod sock;
pub mod tcp;
pub mod udp;

use std::fmt;
use std::io;
use std::net::{IpAddr, Ipv4Addr, SocketAddr, SocketAddrV4, TcpListener, UdpSocket};

use crate::peers::types::{PEER_PORT_MAX, PEER_PORT_MIN, parse_peer_port};

/// `peer_port` 기본값 — **46410**(설정 `peer_port` 의 기본값과 같다 — `settings::defs`, 03 §4.6).
///
/// 근거(R5-T5, 2026-11-18):
/// 1. IANA "Service Name and Transport Protocol Port Number Registry"(service-names-port-numbers.csv, 2026-11-18 내려받음)에서
///    46337~46997 이 TCP·UDP 모두 **Unassigned** 한 덩어리다 — 46410 과 +1 재시도 9번의 끝 46419 까지 전부 미할당.
/// 2. 49151 이하(등록 범위) — Windows 동적(임시) 포트는 49152 부터 16384개(S7A E-11, 세 PC 같음, 이 노트북도 같음). 예약 제외
///    범위는 PC 마다 다르지만 실측된 것은 모두 5357 또는 49152 위쪽(S7A E-12: 49698~·50000~50059·51063~ 등, 이 노트북 5357·
///    50000~50059)이다 — 기본 번호를 동적 범위 아래에 두면 제외 범위와 겹칠 일이 줄어든다(겹쳐도 bind 실패 → +1).
/// 3. 흔한 비공식 사용을 피했다: Tailscale 41641(UDP), NVIDIA GameStream·Sunshine 47984~48010. 이 노트북에서 4640x·4641x 를 쓰는
///    소켓 0(`netstat`, 2026-11-18).
pub const DEFAULT_PEER_PORT: u16 = 46410;

/// 처음 번호 + 재시도 9번(사양 §4.1 "+1 씩 9번까지").
pub const PORT_ATTEMPTS: u16 = 10;

/// 설정 값(`settings.peer_port` 의 저장 문자열)에서 이번에 시작할 번호. 빈 값(미정)·잘못된 값은 기본값.
pub fn base_port(setting_value: &str) -> u16 {
    match parse_peer_port(setting_value) {
        Ok(Some(p)) => p,
        Ok(None) | Err(()) => DEFAULT_PEER_PORT,
    }
}

/// 시도할 번호들: `base`, `base+1`, … 최대 [`PORT_ATTEMPTS`]개. **49151 을 넘는 번호는 시도하지 않는다**(동적 범위 침범 금지 —
/// 그래서 `base` 가 49148 이면 4개뿐이다). `base` 가 1024 미만이면 빈 목록.
pub fn port_candidates(base: u16) -> Vec<u16> {
    if base < PEER_PORT_MIN {
        return Vec::new();
    }
    (0..PORT_ATTEMPTS).filter_map(|i| base.checked_add(i)).filter(|p| *p <= PEER_PORT_MAX).collect()
}

/// 단조 시계(사양 §4.4 S-07 — 대기 120초·주소 무시 1분·잠금 등). 시험은 가짜 시계를 넣는다.
pub trait MonoClock: Send + Sync {
    /// 임의 기준점부터의 밀리초. 뒤로 가지 않는다.
    fn now_ms(&self) -> u64;
}

/// 운영 단조 시계 = `GetTickCount64`(절전 시간 포함 — DOC-ORACLE X-1).
#[derive(Clone, Copy, Debug, Default)]
pub struct TickClock;

impl MonoClock for TickClock {
    fn now_ms(&self) -> u64 {
        // SAFETY: 인자 없는 조회 함수.
        unsafe { windows::Win32::System::SystemInformation::GetTickCount64() }
    }
}

/// 벽시계(유닉스 초) — 다시 찾기 태그의 분 구간(§5.2 `b`)에만 쓴다. 시험은 가짜 값을 넣는다.
pub trait WallClock: Send + Sync {
    fn unix_secs(&self) -> u64;
}

/// 운영 벽시계 = 시스템 시각.
#[derive(Clone, Copy, Debug, Default)]
pub struct SystemWall;

impl WallClock for SystemWall {
    fn unix_secs(&self) -> u64 {
        std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_secs()).unwrap_or(0)
    }
}

/// 시간·개수 한도(사양 §4.4). 운영 값은 [`Limits::PRODUCTION`] 하나 — 시험만 짧은 값을 쓴다(운영 값 자체는 시험이 따로 고정).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Limits {
    /// 동시 미인증 연결 전체(§4.4 — 4).
    pub unauth_total: usize,
    /// 같은 출발 주소의 동시 미인증 연결(§4.4 — 2).
    pub unauth_per_source: usize,
    /// `unauth_total` 안에서 `trusted` 기기의 마지막 주소용으로 남겨 두는 수(CTO 결정 2026-11-18 ② — 1). 그 밖의 주소는
    /// `unauth_total - trusted_reserved` 까지만 쓴다.
    pub trusted_reserved: usize,
    /// 연결 수락부터 핸드셰이크(XX 3메시지·IK 2메시지)가 끝나야 하는 시한, 밀리초(§4.4 S-19 — 5000). 실제 시간(`Instant`)으로 잰다.
    pub handshake_ms: u64,
    /// 주소별 실패를 세는 창(§4.4 — 1분).
    pub strike_window_ms: u64,
    /// 창 안에서 이 횟수를 **넘으면** 그 주소를 무시(§4.4 — 사전 판정 실패 10).
    pub prefilter_strikes: u32,
    /// 창 안에서 이 횟수를 넘으면 그 주소를 무시(§4.4 S-19 — 핸드셰이크 실패(모르는 키 포함) 10).
    pub handshake_strikes: u32,
    /// 무시 시간(§4.4 — 1분, 시간 만료로 풀림 — 래치 아님).
    pub ignore_ms: u64,
    /// 페어링 대기 유효 시간(§4.6 CTO 결정 ① · §6 — 120초). 단조 시계.
    pub pairing_wait_ms: u64,
    /// 수신 루프의 `WSAPoll` 간격(정지 신호·감시 확인 주기).
    pub poll_ms: u32,
    /// `listen` 대기열.
    pub backlog: i32,
    /// 주소별 실패 표에 두는 최대 주소 수(넘으면 만료된 것부터 지우고, 그래도 차면 새 주소는 세지 않는다 — 한도는 슬롯이 지킨다).
    pub max_tracked_addresses: usize,
}

impl Limits {
    pub const PRODUCTION: Limits = Limits {
        unauth_total: 4,
        unauth_per_source: 2,
        trusted_reserved: 1,
        handshake_ms: 5_000,
        strike_window_ms: 60_000,
        prefilter_strikes: 10,
        handshake_strikes: 10,
        ignore_ms: 60_000,
        pairing_wait_ms: 120_000,
        poll_ms: 250,
        backlog: 16,
        max_tracked_addresses: 1024,
    };
}

/// 수신 소켓을 열어야 하는가(사양 §4.1 표 — ① 페어링 대기 중 또는 ② `trusted` 기기 1개 이상, 단 기기 열쇠를 읽을 수 없으면 열지
/// 않음 S-06). 거짓이면 열린 포트 0(AC-33). `pending` 기기는 세지 않는다(§4.6 O-4) — 호출자가 `trusted` 만 센다.
pub const fn sockets_wanted(pairing_wait: bool, trusted_devices: usize, keys_readable: bool) -> bool {
    keys_readable && (pairing_wait || trusted_devices > 0)
}

/// 이번에 열 소켓의 주소들(포트 없음). [`adapters::plan`] 이 만든다 — 시험은 루프백 주소로 직접 채운다.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct SocketPlan {
    /// TCP 수신 주소(Tailscale IPv4 + LAN 받기를 켰으면 LAN IPv4).
    pub tcp: Vec<IpAddr>,
    /// UDP 수신 주소(LAN 받기를 켰을 때의 LAN IPv4만 — 질의는 LAN 방송으로만 온다, §4.2·§5).
    pub udp: Vec<Ipv4Addr>,
}

/// 같은 번호로 열린 소켓 묶음.
#[derive(Debug)]
pub struct BoundSockets {
    /// 실제로 연 번호 — 상태·발견 응답에 싣는 값(§4.1).
    pub port: u16,
    pub tcp: Vec<TcpListener>,
    pub udp: Vec<UdpSocket>,
    /// 번호를 못 잡아 넘어간 시도(번호, OS 오류 코드).
    pub skipped: Vec<(u16, i32)>,
}

/// [`bind_plan`] 실패.
#[derive(Debug)]
pub enum BindError {
    /// 계획이 비었다(열 주소 없음).
    NothingToBind,
    /// 와일드카드(`0.0.0.0`·`::`) 주소가 계획에 있다 — §4.5 금지.
    Wildcard,
    /// 후보 번호를 모두 못 잡았다(화면: "연결 받기 포트를 열지 못했습니다" + 30초 뒤 자동 재시도 — 래치 아님, T6).
    AllPortsTaken { tried: Vec<(u16, i32)> },
    /// 번호 문제가 아닌 오류(주소가 사라짐 등) — 다음 번호로 넘어가지 않는다.
    Io(io::Error),
}

impl fmt::Display for BindError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            BindError::NothingToBind => write!(f, "no address to open"),
            BindError::Wildcard => write!(f, "binding a wildcard address is not allowed"),
            BindError::AllPortsTaken { tried } => write!(f, "could not take any of the {} candidate ports", tried.len()),
            BindError::Io(e) => write!(f, "{e}"),
        }
    }
}

impl std::error::Error for BindError {}

/// 번호를 남이 쓰고 있다는 뜻의 오류인가 — `WSAEADDRINUSE`(10048)·`WSAEACCES`(10013). 문서 표: 다른 사용자·독점 소켓과의
/// 충돌은 둘 중 하나로 온다. 이때만 +1 로 넘어간다.
pub fn is_port_taken(e: &io::Error) -> bool {
    matches!(e.raw_os_error(), Some(10048) | Some(10013))
}

/// 계획의 모든 주소를 같은 번호로 연다. `base` 부터 [`port_candidates`] 순서로, 한 소켓이라도 번호를 못 잡으면 그 번호의 소켓을
/// 모두 닫고 다음 번호. 연 뒤 `peer_port` ack 는 호출자(T6)가 `peers::store::ack_peer_port` 로 한다.
pub fn bind_plan(plan: &SocketPlan, base: u16, backlog: i32) -> Result<BoundSockets, BindError> {
    if plan.tcp.is_empty() && plan.udp.is_empty() {
        return Err(BindError::NothingToBind);
    }
    if plan.tcp.iter().any(|a| a.is_unspecified()) || plan.udp.iter().any(|a| a.is_unspecified()) {
        return Err(BindError::Wildcard);
    }
    let mut skipped = Vec::new();
    for port in port_candidates(base) {
        match bind_once(plan, port, backlog) {
            Ok((tcp, udp)) => return Ok(BoundSockets { port, tcp, udp, skipped }),
            Err(e) if is_port_taken(&e) => skipped.push((port, e.raw_os_error().unwrap_or(0))),
            Err(e) => return Err(BindError::Io(e)),
        }
    }
    Err(BindError::AllPortsTaken { tried: skipped })
}

fn bind_once(plan: &SocketPlan, port: u16, backlog: i32) -> io::Result<(Vec<TcpListener>, Vec<UdpSocket>)> {
    // 앞에서 연 소켓은 오류로 돌아갈 때 Vec 과 함께 닫힌다.
    let mut tcp = Vec::with_capacity(plan.tcp.len());
    for ip in &plan.tcp {
        tcp.push(sock::listen_tcp(SocketAddr::new(*ip, port), backlog)?);
    }
    let mut udp = Vec::with_capacity(plan.udp.len());
    for ip in &plan.udp {
        udp.push(sock::bind_udp(SocketAddrV4::new(*ip, port), false)?);
    }
    Ok((tcp, udp))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn candidates_stop_at_49151() {
        assert_eq!(port_candidates(DEFAULT_PEER_PORT), (46410..=46419).collect::<Vec<u16>>());
        assert_eq!(port_candidates(49148), vec![49148, 49149, 49150, 49151]);
        assert_eq!(port_candidates(49151), vec![49151]);
        assert!(port_candidates(1023).is_empty());
        assert_eq!(port_candidates(1024).len(), 10);
    }

    #[test]
    fn base_port_from_setting() {
        assert_eq!(base_port(""), DEFAULT_PEER_PORT);
        assert_eq!(base_port("40000"), 40000);
        assert_eq!(base_port("50000"), DEFAULT_PEER_PORT);
        assert_eq!(base_port("abc"), DEFAULT_PEER_PORT);
    }

    #[test]
    fn socket_conditions() {
        assert!(!sockets_wanted(false, 0, true), "새로 설치한 PC — 열린 포트 0");
        assert!(sockets_wanted(true, 0, true));
        assert!(sockets_wanted(false, 1, true));
        assert!(!sockets_wanted(true, 3, false), "열쇠를 읽을 수 없으면 열지 않음(S-06)");
    }
}
