//! UDP 수신·보내기 (PAIRING-SPEC §4.1 "UDP 오류"·§4.5·§5).
//!
//! - 모든 UDP 소켓은 `sock::bind_udp` 로 만든다 — 어댑터 주소에 독점 bind, `SIO_UDP_CONNRESET`·`SIO_UDP_NETRESET` = FALSE.
//! - 수신 대기는 `WSAPoll` + 비차단 수신(§4.1 — 시간 초과 뒤 UDP 소켓 재사용 문구를 피함). 수신 루프는 `WSAECONNRESET`(10054)·
//!   `WSAENETRESET`(10052)·`WSAEMSGSIZE`(10040 — 버퍼보다 긴 데이터그램) 를 **그 수신만 버리고 계속**한다(옵션이 듣지 않아도
//!   스레드가 죽지 않게). 다른 오류도 루프를 끝내지 않는다(잠깐 쉬고 계속).
//! - 응답은 질의가 온 그 소켓으로, 질의를 보낸 주소·포트로(§4.1 UDP 송신 행 — 조이너 쪽 방화벽 규칙이 필요 없는 근거).
//! - 보내기는 [`send_to`] 하나로만 — 시험 빌드 관문(`sock::check_target`)을 지난다.

use std::io;
use std::net::{SocketAddr, UdpSocket};
use std::os::windows::io::{AsRawSocket, RawSocket};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::thread::JoinHandle;
use std::time::Duration;

use super::sock;

/// 받는 버퍼 크기. 발견 메시지는 최대 40바이트 — 더 긴 데이터그램은 `WSAEMSGSIZE` 로 버려진다.
pub const RECV_BUF: usize = 64;

/// 데이터그램 하나를 보낸다(시험 빌드 관문을 지난다).
pub fn send_to(sock: &UdpSocket, buf: &[u8], to: SocketAddr) -> io::Result<usize> {
    sock::check_target(to.ip())?;
    sock.send_to(buf, to)
}

/// 비차단 수신 한 번의 결과.
#[derive(Debug, PartialEq, Eq)]
pub enum Recv {
    Datagram(usize, SocketAddr),
    /// 지금 읽을 것이 없음.
    Empty,
    /// 리셋·과대 데이터그램 — 그 수신만 버림.
    Skipped,
}

/// 비차단 소켓에서 한 번 받는다. 리셋·과대는 [`Recv::Skipped`].
pub fn try_recv(sock: &UdpSocket, buf: &mut [u8]) -> io::Result<Recv> {
    match sock.recv_from(buf) {
        Ok((n, from)) => Ok(Recv::Datagram(n, from)),
        Err(e) if e.kind() == io::ErrorKind::WouldBlock => Ok(Recv::Empty),
        Err(e) if matches!(e.raw_os_error(), Some(10054) | Some(10052) | Some(10040)) => Ok(Recv::Skipped),
        Err(e) if e.kind() == io::ErrorKind::Interrupted => Ok(Recv::Skipped),
        Err(e) => Err(e),
    }
}

/// 받은 데이터그램(내용, 보낸 주소) → 응답(있으면 같은 소켓으로 보낸 주소에).
pub type DatagramHandler = Arc<dyn Fn(&[u8], SocketAddr) -> Option<Vec<u8>> + Send + Sync>;

/// 수신 집계(누적).
#[derive(Debug, Default)]
pub struct UdpStats {
    pub received: AtomicU64,
    pub answered: AtomicU64,
    pub skipped: AtomicU64,
    pub errors: AtomicU64,
}

/// 돌고 있는 UDP 수신기(소켓들 + 스레드 1개). 버려지면 멈춘다.
pub struct UdpReceiver {
    locals: Vec<SocketAddr>,
    stats: Arc<UdpStats>,
    stop: Arc<AtomicBool>,
    thread: Option<JoinHandle<()>>,
}

impl UdpReceiver {
    pub fn start(sockets: Vec<UdpSocket>, handler: DatagramHandler, poll_ms: u32) -> io::Result<UdpReceiver> {
        let mut locals = Vec::with_capacity(sockets.len());
        for s in &sockets {
            s.set_nonblocking(true)?;
            locals.push(s.local_addr()?);
        }
        let stats = Arc::new(UdpStats::default());
        let stop = Arc::new(AtomicBool::new(false));
        let thread = {
            let stats = Arc::clone(&stats);
            let stop = Arc::clone(&stop);
            std::thread::Builder::new()
                .name("pcdeck-peer-udp".into())
                .spawn(move || recv_loop(&sockets, &handler, poll_ms, &stats, &stop))?
        };
        Ok(UdpReceiver { locals, stats, stop, thread: Some(thread) })
    }

    pub fn local_addrs(&self) -> &[SocketAddr] {
        &self.locals
    }

    pub fn stats(&self) -> &UdpStats {
        &self.stats
    }

    pub fn stop(mut self) {
        self.halt();
    }

    fn halt(&mut self) {
        self.stop.store(true, Ordering::SeqCst);
        if let Some(t) = self.thread.take() {
            let _ = t.join();
        }
    }
}

impl Drop for UdpReceiver {
    fn drop(&mut self) {
        self.halt();
    }
}

fn recv_loop(sockets: &[UdpSocket], handler: &DatagramHandler, poll_ms: u32, stats: &UdpStats, stop: &AtomicBool) {
    let raws: Vec<RawSocket> = sockets.iter().map(AsRawSocket::as_raw_socket).collect();
    let mut buf = [0u8; RECV_BUF];
    while !stop.load(Ordering::SeqCst) {
        let ready = match sock::poll_readable(&raws, poll_ms) {
            Ok(r) => r,
            Err(_) => {
                stats.errors.fetch_add(1, Ordering::Relaxed);
                std::thread::sleep(Duration::from_millis(u64::from(poll_ms)));
                continue;
            }
        };
        for i in ready {
            // 한 번에 너무 오래 붙잡지 않게 소켓당 64개까지.
            for _ in 0..64 {
                match try_recv(&sockets[i], &mut buf) {
                    Ok(Recv::Datagram(n, from)) => {
                        stats.received.fetch_add(1, Ordering::Relaxed);
                        if let Some(reply) = handler(&buf[..n], from) {
                            if send_to(&sockets[i], &reply, from).is_ok() {
                                stats.answered.fetch_add(1, Ordering::Relaxed);
                            }
                        }
                    }
                    Ok(Recv::Skipped) => {
                        stats.skipped.fetch_add(1, Ordering::Relaxed);
                    }
                    Ok(Recv::Empty) => break,
                    Err(_) => {
                        // 소켓이 계속 오류 상태면 WSAPoll 이 곧바로 돌아온다 — 바쁜 돌기를 막고 다음 차례에.
                        stats.errors.fetch_add(1, Ordering::Relaxed);
                        std::thread::sleep(Duration::from_millis(10));
                        break;
                    }
                }
            }
        }
    }
}
