//! Winsock 직접 호출 (PAIRING-SPEC §4.1 "수신 소켓 만드는 법"·"UDP 오류", §4.5 "보내기도 어댑터 주소에 bind").
//!
//! - 수신 소켓: `WSASocketW(…, WSA_FLAG_OVERLAPPED | WSA_FLAG_NO_HANDLE_INHERIT)` → (IPv6 면) `IPV6_V6ONLY = 0` →
//!   `SO_EXCLUSIVEADDRUSE = 1` → `bind` → (TCP) `listen` → `FromRawSocket`. `WSA_FLAG_OVERLAPPED` 가 없으면 `SO_RCVTIMEO`·
//!   `SO_SNDTIMEO` 가 조용히 무시된다(문서 원문 — `net/mod.rs` 머리 주석). 수락한 소켓은 듣는 소켓의 속성을 물려받는다.
//! - **어댑터 주소마다 bind**(§4.5)라 소켓 하나는 주소 하나다. IPv4 주소는 `AF_INET` 소켓, IPv6 주소는 `AF_INET6` 소켓 +
//!   `IPV6_V6ONLY = 0`(사양 2단계 그대로 — 특정 IPv6 주소에 bind 하면 IPv4 는 어차피 오지 않으므로 효과는 없다).
//! - UDP 소켓(수신·보내기 모두): `SIO_UDP_CONNRESET = FALSE`·`SIO_UDP_NETRESET = FALSE`(§4.1 O-#19 — S7A: 기본값은 켜짐, 10054).
//! - 거는 연결을 특정 어댑터 주소에서 내고 싶을 때 [`connect_from`](시험의 출발 주소 바꾸기도 이 경로).
//!
//! **시험 빌드 관문**(`test-loopback` 기능): 이 모듈의 bind·connect, `udp::send_to` 는 모두 [`check_target`] 을 먼저 지난다. 기능
//! 빌드에서는 루프백이 아닌 주소를 소켓을 만들기 **전에** 거부하고 센다([`blocked_non_loopback`]) — 시험이 실제 LAN·Tailscale 로
//! 패킷을 내보낼 길이 구조적으로 없다(실기 시험은 T9, 기능 없는 빌드). 운영 빌드에서는 아무것도 하지 않는다.

use std::ffi::c_void;
use std::io;
use std::mem::size_of;
use std::net::{IpAddr, Ipv4Addr, Ipv6Addr, SocketAddr, SocketAddrV4, SocketAddrV6, TcpListener, TcpStream, UdpSocket};
use std::os::windows::io::{FromRawSocket, RawSocket};
use std::sync::Once;
use std::time::Duration;

use windows::Win32::Networking::WinSock::{
    AF_INET, AF_INET6, FIONBIO, IN_ADDR, IN_ADDR_0, IN6_ADDR, IN6_ADDR_0, INVALID_SOCKET, IPPROTO, IPPROTO_IPV6, IPPROTO_TCP,
    IPPROTO_UDP, IPV6_V6ONLY, POLLRDNORM, POLLWRNORM, SIO_UDP_CONNRESET, SIO_UDP_NETRESET, SO_BROADCAST, SO_ERROR,
    SO_EXCLUSIVEADDRUSE, SOCK_DGRAM, SOCK_STREAM, SOCKADDR, SOCKADDR_IN, SOCKADDR_IN6, SOCKADDR_IN6_0, SOCKET, SOCKET_ERROR,
    SOL_SOCKET, WINSOCK_SOCKET_TYPE, WSA_FLAG_NO_HANDLE_INHERIT, WSA_FLAG_OVERLAPPED, WSADATA, WSAEWOULDBLOCK, WSAGetLastError,
    WSAIoctl, WSAPOLLFD, WSAPoll, WSASocketW, WSAStartup, bind, closesocket, connect, getsockopt, ioctlsocket, listen,
};
use windows::core::PSTR;

static WSA: Once = Once::new();

/// Winsock 초기화(한 번). std 소켓을 아직 쓰지 않은 프로세스에서 `WSASocketW` 가 `WSANOTINITIALISED`(10093)로 실패하지 않게.
/// `WSACleanup` 은 부르지 않는다(프로세스 수명 동안 유지 — std 도 같다).
fn ensure_wsa() {
    WSA.call_once(|| {
        // SAFETY: WSADATA 는 출력 전용 구조체(모두 0 이 유효한 값).
        let mut data: WSADATA = unsafe { std::mem::zeroed() };
        // SAFETY: 유효한 출력 포인터. 실패하면 뒤의 소켓 생성이 오류 코드를 돌려준다.
        let _ = unsafe { WSAStartup(0x0202, &mut data) };
    });
}

fn last_error() -> io::Error {
    // SAFETY: 인자 없는 조회.
    io::Error::from_raw_os_error(unsafe { WSAGetLastError() }.0)
}

fn win_to_io(e: windows::core::Error) -> io::Error {
    let h = e.code().0 as u32;
    if h & 0xFFFF_0000 == 0x8007_0000 { io::Error::from_raw_os_error((h & 0xFFFF) as i32) } else { io::Error::other(e) }
}

/// `FromRawSocket` 으로 넘기기 전까지 소켓을 쥐고, 오류로 돌아가면 닫는다.
struct RawGuard(SOCKET);

impl RawGuard {
    fn raw(&self) -> SOCKET {
        self.0
    }

    fn into_raw(self) -> RawSocket {
        let s = self.0;
        std::mem::forget(self);
        s.0 as RawSocket
    }
}

impl Drop for RawGuard {
    fn drop(&mut self) {
        // SAFETY: 이 가드만 가진 유효한 소켓.
        unsafe {
            closesocket(self.0);
        }
    }
}

/// 소켓 주소의 C 표현.
pub(crate) enum RawAddr {
    V4(SOCKADDR_IN),
    V6(SOCKADDR_IN6),
}

impl RawAddr {
    pub(crate) fn from_std(addr: SocketAddr) -> RawAddr {
        match addr {
            SocketAddr::V4(a) => RawAddr::V4(SOCKADDR_IN {
                sin_family: AF_INET,
                sin_port: a.port().to_be(),
                sin_addr: IN_ADDR { S_un: IN_ADDR_0 { S_addr: u32::from_ne_bytes(a.ip().octets()) } },
                sin_zero: [0; 8],
            }),
            SocketAddr::V6(a) => RawAddr::V6(SOCKADDR_IN6 {
                sin6_family: AF_INET6,
                sin6_port: a.port().to_be(),
                sin6_flowinfo: a.flowinfo(),
                sin6_addr: IN6_ADDR { u: IN6_ADDR_0 { Byte: a.ip().octets() } },
                Anonymous: SOCKADDR_IN6_0 { sin6_scope_id: a.scope_id() },
            }),
        }
    }

    fn as_ptr(&self) -> *const SOCKADDR {
        match self {
            RawAddr::V4(a) => (a as *const SOCKADDR_IN).cast(),
            RawAddr::V6(a) => (a as *const SOCKADDR_IN6).cast(),
        }
    }

    fn len(&self) -> i32 {
        match self {
            RawAddr::V4(_) => size_of::<SOCKADDR_IN>() as i32,
            RawAddr::V6(_) => size_of::<SOCKADDR_IN6>() as i32,
        }
    }
}

/// `SOCKADDR` 포인터 → std 주소. 모르는 계열·짧은 길이는 `None`.
///
/// # Safety
/// `p` 는 `len` 바이트를 읽을 수 있는 메모리를 가리켜야 한다(널이면 `None`).
pub(crate) unsafe fn from_sockaddr(p: *const SOCKADDR, len: i32) -> Option<SocketAddr> {
    if p.is_null() || len < 2 {
        return None;
    }
    // SAFETY: 호출자가 len(≥2) 바이트 읽기를 보장 — 첫 2바이트가 계열.
    let family = unsafe { std::ptr::read_unaligned(p.cast::<u16>()) };
    if family == AF_INET.0 && len as usize >= size_of::<SOCKADDR_IN>() {
        // SAFETY: 길이 확인함. 정렬은 보장되지 않으므로 read_unaligned.
        let a = unsafe { std::ptr::read_unaligned(p.cast::<SOCKADDR_IN>()) };
        // SAFETY: 합집합의 어느 칸이든 같은 4바이트.
        let ip = Ipv4Addr::from(unsafe { a.sin_addr.S_un.S_addr }.to_ne_bytes());
        Some(SocketAddr::V4(SocketAddrV4::new(ip, u16::from_be(a.sin_port))))
    } else if family == AF_INET6.0 && len as usize >= size_of::<SOCKADDR_IN6>() {
        // SAFETY: 위와 같음.
        let a = unsafe { std::ptr::read_unaligned(p.cast::<SOCKADDR_IN6>()) };
        // SAFETY: 합집합의 어느 칸이든 같은 16바이트·4바이트.
        let (ip, scope) = unsafe { (Ipv6Addr::from(a.sin6_addr.u.Byte), a.Anonymous.sin6_scope_id) };
        Some(SocketAddr::V6(SocketAddrV6::new(ip, u16::from_be(a.sin6_port), a.sin6_flowinfo, scope)))
    } else {
        None
    }
}

// ---- 시험 빌드 관문 ----

/// 관문이 거부했다는 표지(오류 안에 들어간다 — [`is_guard_error`]).
#[cfg(feature = "test-loopback")]
#[derive(Debug)]
pub struct LoopbackOnly;

#[cfg(feature = "test-loopback")]
impl std::fmt::Display for LoopbackOnly {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "the test build (test-loopback) binds, connects and sends on loopback addresses only")
    }
}

#[cfg(feature = "test-loopback")]
impl std::error::Error for LoopbackOnly {}

#[cfg(feature = "test-loopback")]
static BLOCKED: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);

/// 이 모듈이 bind·connect·sendto 하기 전에 부르는 관문. 운영 빌드에서는 늘 통과(아무 일도 하지 않음).
pub(crate) fn check_target(ip: IpAddr) -> io::Result<()> {
    #[cfg(feature = "test-loopback")]
    {
        if !crate::peers::addr::normalize(ip).is_loopback() {
            BLOCKED.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
            return Err(io::Error::new(io::ErrorKind::PermissionDenied, LoopbackOnly));
        }
    }
    let _ = ip;
    Ok(())
}

/// 시험 빌드 관문이 이 프로세스에서 거부한 횟수(시험 하네스가 0 을 단언한다).
#[cfg(feature = "test-loopback")]
pub fn blocked_non_loopback() -> u64 {
    BLOCKED.load(std::sync::atomic::Ordering::SeqCst)
}

/// 이 오류가 시험 빌드 관문의 거부인가.
#[cfg(feature = "test-loopback")]
pub fn is_guard_error(e: &io::Error) -> bool {
    e.get_ref().is_some_and(|x| x.downcast_ref::<LoopbackOnly>().is_some())
}

// ---- 생성·옵션 ----

fn create(v6: bool, ty: WINSOCK_SOCKET_TYPE, proto: IPPROTO) -> io::Result<RawGuard> {
    ensure_wsa();
    let af = if v6 { AF_INET6 } else { AF_INET };
    // SAFETY: 프로토콜 정보 없음(첫 공급자), 그룹 0.
    let s = unsafe { WSASocketW(i32::from(af.0), ty.0, proto.0, None, 0, WSA_FLAG_OVERLAPPED | WSA_FLAG_NO_HANDLE_INHERIT) }
        .map_err(win_to_io)?;
    if s == INVALID_SOCKET {
        return Err(last_error());
    }
    Ok(RawGuard(s))
}

fn set_u32(s: SOCKET, level: i32, name: i32, value: u32) -> io::Result<()> {
    // SAFETY: 4바이트 DWORD/BOOL 값 버퍼.
    let rc = unsafe { setsockopt_bytes(s, level, name, &value.to_ne_bytes()) };
    if rc == SOCKET_ERROR { Err(last_error()) } else { Ok(()) }
}

/// # Safety
/// `s` 는 유효한 소켓.
unsafe fn setsockopt_bytes(s: SOCKET, level: i32, name: i32, value: &[u8]) -> i32 {
    // SAFETY: 호출자 보장.
    unsafe { windows::Win32::Networking::WinSock::setsockopt(s, level, name, Some(value)) }
}

fn ioctl_bool(s: SOCKET, code: u32, on: bool) -> io::Result<()> {
    let input: u32 = u32::from(on);
    let mut returned = 0u32;
    // SAFETY: 입력 4바이트 BOOL, 출력 없음, 동기 호출(OVERLAPPED 없음).
    let rc = unsafe {
        WSAIoctl(s, code, Some((&input as *const u32).cast::<c_void>()), 4, None, 0, &mut returned, None, None)
    };
    if rc == SOCKET_ERROR { Err(last_error()) } else { Ok(()) }
}

fn do_bind(s: SOCKET, addr: SocketAddr) -> io::Result<()> {
    let raw = RawAddr::from_std(addr);
    // SAFETY: raw 는 이 호출 동안 살아 있는 올바른 길이의 주소 구조체.
    if unsafe { bind(s, raw.as_ptr(), raw.len()) } == SOCKET_ERROR { Err(last_error()) } else { Ok(()) }
}

fn set_nonblocking(s: SOCKET, on: bool) -> io::Result<()> {
    let mut v: u32 = u32::from(on);
    // SAFETY: FIONBIO 는 u_long 하나를 읽는다.
    if unsafe { ioctlsocket(s, FIONBIO, &mut v) } == SOCKET_ERROR { Err(last_error()) } else { Ok(()) }
}

/// UDP 소켓의 리셋 보고 두 가지를 끈다(§4.1 O-#19). 수신 루프는 끈 뒤에도 그 오류를 "그 수신만 버리고 계속" 으로 다룬다.
pub(crate) fn disable_udp_resets(s: SOCKET) -> io::Result<()> {
    ioctl_bool(s, SIO_UDP_CONNRESET, false)?;
    ioctl_bool(s, SIO_UDP_NETRESET, false)
}

/// TCP 수신 소켓을 연다(§4.1 순서). `addr` 는 어댑터의 특정 주소여야 한다(와일드카드는 거부).
pub fn listen_tcp(addr: SocketAddr, backlog: i32) -> io::Result<TcpListener> {
    if addr.ip().is_unspecified() {
        return Err(io::Error::new(io::ErrorKind::InvalidInput, "wildcard bind is not allowed (§4.5)"));
    }
    check_target(addr.ip())?;
    let v6 = addr.is_ipv6();
    let g = create(v6, SOCK_STREAM, IPPROTO_TCP)?;
    if v6 {
        set_u32(g.raw(), IPPROTO_IPV6.0, IPV6_V6ONLY, 0)?;
    }
    set_u32(g.raw(), SOL_SOCKET, SO_EXCLUSIVEADDRUSE, 1)?;
    do_bind(g.raw(), addr)?;
    // SAFETY: 묶인 스트림 소켓.
    if unsafe { listen(g.raw(), backlog) } == SOCKET_ERROR {
        return Err(last_error());
    }
    // SAFETY: 이 가드만 가진 유효한 듣는 소켓 — 소유권을 std 로 넘긴다.
    Ok(unsafe { TcpListener::from_raw_socket(g.into_raw()) })
}

/// UDP 소켓(IPv4)을 연다: 독점 bind + 리셋 보고 끔(+ `broadcast` 면 `SO_BROADCAST`). 수신 소켓(어댑터 주소:같은 번호)과
/// 보내기 소켓(어댑터 주소:0) 모두 이 경로.
pub fn bind_udp(addr: SocketAddrV4, broadcast: bool) -> io::Result<UdpSocket> {
    if addr.ip().is_unspecified() {
        return Err(io::Error::new(io::ErrorKind::InvalidInput, "wildcard bind is not allowed (§4.5)"));
    }
    check_target(IpAddr::V4(*addr.ip()))?;
    let g = create(false, SOCK_DGRAM, IPPROTO_UDP)?;
    set_u32(g.raw(), SOL_SOCKET, SO_EXCLUSIVEADDRUSE, 1)?;
    if broadcast {
        set_u32(g.raw(), SOL_SOCKET, SO_BROADCAST, 1)?;
    }
    do_bind(g.raw(), SocketAddr::V4(addr))?;
    disable_udp_resets(g.raw())?;
    // SAFETY: 이 가드만 가진 유효한 데이터그램 소켓.
    Ok(unsafe { UdpSocket::from_raw_socket(g.into_raw()) })
}

/// `local` 주소(임시 포트)에서 `remote` 로 연결한다. 시한 안에 끝나지 않으면 `TimedOut`.
pub fn connect_from(local: IpAddr, remote: SocketAddr, timeout: Duration) -> io::Result<TcpStream> {
    check_target(local)?;
    check_target(remote.ip())?;
    if local.is_ipv4() != remote.is_ipv4() {
        return Err(io::Error::new(io::ErrorKind::InvalidInput, "source and destination address families differ"));
    }
    let g = create(remote.is_ipv6(), SOCK_STREAM, IPPROTO_TCP)?;
    do_bind(g.raw(), SocketAddr::new(local, 0))?;
    set_nonblocking(g.raw(), true)?;
    let raw = RawAddr::from_std(remote);
    // SAFETY: raw 는 이 호출 동안 살아 있다.
    if unsafe { connect(g.raw(), raw.as_ptr(), raw.len()) } == SOCKET_ERROR {
        // SAFETY: 인자 없는 조회.
        let err = unsafe { WSAGetLastError() };
        if err != WSAEWOULDBLOCK {
            return Err(io::Error::from_raw_os_error(err.0));
        }
        let ms = i32::try_from(timeout.as_millis()).unwrap_or(i32::MAX).max(1);
        let mut fd = WSAPOLLFD { fd: g.raw(), events: POLLWRNORM, revents: Default::default() };
        // SAFETY: 원소 1개 배열. 문서: "As of Windows 10 version 2004, when a TCP socket fails to connect, (POLLHUP | POLLERR |
        // POLLWRNORM) is indicated" — 그 이전 판에서는 실패가 시간 초과로 끝난다. 깨어나면 SO_ERROR 로 성공·실패를 가린다.
        let rc = unsafe { WSAPoll(&mut fd, 1, ms) };
        if rc == SOCKET_ERROR {
            return Err(last_error());
        }
        if rc == 0 {
            return Err(io::Error::new(io::ErrorKind::TimedOut, "connect timed out"));
        }
        let mut so_error = [0u8; 4];
        let mut len = 4i32;
        // SAFETY: 4바이트 출력 버퍼.
        if unsafe { getsockopt(g.raw(), SOL_SOCKET, SO_ERROR, PSTR(so_error.as_mut_ptr()), &mut len) } == SOCKET_ERROR {
            return Err(last_error());
        }
        let code = i32::from_ne_bytes(so_error);
        if code != 0 {
            return Err(io::Error::from_raw_os_error(code));
        }
    }
    set_nonblocking(g.raw(), false)?;
    // SAFETY: 이 가드만 가진 연결된 스트림 소켓.
    Ok(unsafe { TcpStream::from_raw_socket(g.into_raw()) })
}

/// 소켓들 중 읽을 것이 있는 것의 위치(듣는 소켓이면 수락할 연결). `timeout_ms` 동안 기다린다. 빈 목록이면 그만큼 잔다.
pub(crate) fn poll_readable(sockets: &[RawSocket], timeout_ms: u32) -> io::Result<Vec<usize>> {
    if sockets.is_empty() {
        std::thread::sleep(Duration::from_millis(u64::from(timeout_ms)));
        return Ok(Vec::new());
    }
    let mut fds: Vec<WSAPOLLFD> = sockets
        .iter()
        .map(|s| WSAPOLLFD { fd: SOCKET(*s as usize), events: POLLRDNORM, revents: Default::default() })
        .collect();
    // SAFETY: fds 는 len 개의 유효한 원소.
    let rc = unsafe { WSAPoll(fds.as_mut_ptr(), fds.len() as u32, i32::try_from(timeout_ms).unwrap_or(i32::MAX)) };
    if rc == SOCKET_ERROR {
        return Err(last_error());
    }
    Ok(fds.iter().enumerate().filter(|(_, f)| f.revents.0 != 0).map(|(i, _)| i).collect())
}
