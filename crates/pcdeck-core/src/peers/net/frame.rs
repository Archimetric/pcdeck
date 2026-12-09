//! 프레이밍 (PAIRING-SPEC §4.3).
//!
//! | 단계 | 형식 |
//! |---|---|
//! | 머리말(평문, 연결 첫 6바이트) | `PCDK` ‖ 버전 `0x01` ‖ 종류 `0x50`='P' 페어링 / `0x4C`='L' 연결. 그 밖 → 닫음 |
//! | 이후 | 2바이트 빅 엔디언 길이 ‖ Noise 메시지(1 ~ 65,535바이트). 길이 0 은 위반(Noise 메시지는 비지 않는다) |
//! | 앱 메시지 | Noise 전송 메시지 안의 UTF-8 JSON 1개 — **평문 최대 16 KiB**([`check_app_plaintext`]; 넘으면 T6 가 `INVALID_REQUEST`
//! 후 닫음) |
//!
//! 읽기·쓰기는 **총 시한**(`Instant`)으로 잰다 — 호출마다 남은 시간을 소켓 시간 제한으로 다시 걸어서, 1바이트씩 느리게 보내는
//! 상대도 시한을 늘리지 못한다(소켓은 `WSA_FLAG_OVERLAPPED` 로 만들어져 시간 제한이 듣는다 — `sock` 머리 주석). 문서: 수신 시간
//! 초과 뒤 연결은 "indeterminate state and should be closed" — 시간 초과면 호출자가 닫는다.

use std::fmt;
use std::io::{self, Read, Write};
use std::net::TcpStream;
use std::time::{Duration, Instant};

use crate::peers::addr::Header;

pub const MAGIC: [u8; 4] = *b"PCDK";
pub const VERSION: u8 = 0x01;
pub const KIND_PAIRING: u8 = 0x50;
pub const KIND_LINK: u8 = 0x4C;
pub const HEADER_LEN: usize = 6;
/// Noise 메시지 최대 길이(규격 §3 — `crypto::noise::MAX_MESSAGE_LEN` 과 같다).
pub const MAX_NOISE_MESSAGE: usize = 65_535;
/// 앱 평문 최대(§4.3 — 16 KiB).
pub const MAX_APP_PLAINTEXT: usize = 16 * 1024;

/// 프레이밍 오류.
#[derive(Debug)]
pub enum FrameError {
    /// 총 시한이 지났다.
    Timeout,
    /// 상대가 닫았다(읽을 것이 다 오기 전에 0바이트).
    Closed,
    /// 머리말이 `PCDK`·버전 1·`P`/`L` 이 아니다.
    BadHeader,
    /// 길이 0 또는 65,535 초과(쓰기).
    BadLength,
    /// 앱 평문 16 KiB 초과.
    TooLarge,
    Io(io::Error),
}

impl fmt::Display for FrameError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            FrameError::Timeout => write!(f, "deadline exceeded"),
            FrameError::Closed => write!(f, "closed by the peer"),
            FrameError::BadHeader => write!(f, "header violation"),
            FrameError::BadLength => write!(f, "length violation"),
            FrameError::TooLarge => write!(f, "app plaintext over 16 KiB"),
            FrameError::Io(e) => write!(f, "{e}"),
        }
    }
}

impl std::error::Error for FrameError {}

/// 머리말 바이트.
pub const fn header_bytes(h: Header) -> [u8; HEADER_LEN] {
    let kind = match h {
        Header::Pairing => KIND_PAIRING,
        Header::Link => KIND_LINK,
    };
    [MAGIC[0], MAGIC[1], MAGIC[2], MAGIC[3], VERSION, kind]
}

/// 머리말 해석(정확히 6바이트). 그 밖은 `None`.
pub fn parse_header(b: &[u8]) -> Option<Header> {
    if b.len() != HEADER_LEN || b[..4] != MAGIC || b[4] != VERSION {
        return None;
    }
    match b[5] {
        KIND_PAIRING => Some(Header::Pairing),
        KIND_LINK => Some(Header::Link),
        _ => None,
    }
}

/// 앱 평문 크기 검사.
pub fn check_app_plaintext(plaintext: &[u8]) -> Result<(), FrameError> {
    if plaintext.len() > MAX_APP_PLAINTEXT { Err(FrameError::TooLarge) } else { Ok(()) }
}

fn remaining(deadline: Instant) -> Result<Duration, FrameError> {
    let now = Instant::now();
    if now >= deadline {
        return Err(FrameError::Timeout);
    }
    // 0 은 "시간 제한 없음" 이라 1 ms 아래로 내리지 않는다.
    Ok((deadline - now).max(Duration::from_millis(1)))
}

fn is_timeout(e: &io::Error) -> bool {
    matches!(e.kind(), io::ErrorKind::WouldBlock | io::ErrorKind::TimedOut)
}

/// `buf` 를 다 채울 때까지 읽는다(총 시한).
pub fn read_exact_by(s: &mut TcpStream, buf: &mut [u8], deadline: Instant) -> Result<(), FrameError> {
    let mut filled = 0;
    while filled < buf.len() {
        s.set_read_timeout(Some(remaining(deadline)?)).map_err(FrameError::Io)?;
        match s.read(&mut buf[filled..]) {
            Ok(0) => return Err(FrameError::Closed),
            Ok(n) => filled += n,
            Err(e) if e.kind() == io::ErrorKind::Interrupted => {}
            Err(e) if is_timeout(&e) => return Err(FrameError::Timeout),
            Err(e) => return Err(FrameError::Io(e)),
        }
    }
    Ok(())
}

/// `buf` 를 다 쓸 때까지 쓴다(총 시한).
pub fn write_all_by(s: &mut TcpStream, buf: &[u8], deadline: Instant) -> Result<(), FrameError> {
    let mut sent = 0;
    while sent < buf.len() {
        s.set_write_timeout(Some(remaining(deadline)?)).map_err(FrameError::Io)?;
        match s.write(&buf[sent..]) {
            Ok(0) => return Err(FrameError::Closed),
            Ok(n) => sent += n,
            Err(e) if e.kind() == io::ErrorKind::Interrupted => {}
            Err(e) if is_timeout(&e) => return Err(FrameError::Timeout),
            Err(e) => return Err(FrameError::Io(e)),
        }
    }
    Ok(())
}

/// 머리말 6바이트를 읽고 해석한다.
pub fn read_header(s: &mut TcpStream, deadline: Instant) -> Result<Header, FrameError> {
    let mut b = [0u8; HEADER_LEN];
    read_exact_by(s, &mut b, deadline)?;
    parse_header(&b).ok_or(FrameError::BadHeader)
}

/// 머리말을 쓴다(거는 쪽).
pub fn write_header(s: &mut TcpStream, h: Header, deadline: Instant) -> Result<(), FrameError> {
    write_all_by(s, &header_bytes(h), deadline)
}

/// 길이 접두 Noise 메시지 하나를 읽는다. 길이 0 은 [`FrameError::BadLength`].
pub fn read_message(s: &mut TcpStream, deadline: Instant) -> Result<Vec<u8>, FrameError> {
    let mut len = [0u8; 2];
    read_exact_by(s, &mut len, deadline)?;
    let n = usize::from(u16::from_be_bytes(len));
    if n == 0 {
        return Err(FrameError::BadLength);
    }
    let mut msg = vec![0u8; n];
    read_exact_by(s, &mut msg, deadline)?;
    Ok(msg)
}

/// 길이 접두 Noise 메시지 하나를 쓴다. 0바이트·65,535 초과는 [`FrameError::BadLength`](보내지 않음).
pub fn write_message(s: &mut TcpStream, msg: &[u8], deadline: Instant) -> Result<(), FrameError> {
    if msg.is_empty() || msg.len() > MAX_NOISE_MESSAGE {
        return Err(FrameError::BadLength);
    }
    let mut out = Vec::with_capacity(2 + msg.len());
    out.extend_from_slice(&(msg.len() as u16).to_be_bytes());
    out.extend_from_slice(msg);
    write_all_by(s, &out, deadline)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn header_round_trip_and_rejects() {
        assert_eq!(header_bytes(Header::Pairing), *b"PCDK\x01P");
        assert_eq!(header_bytes(Header::Link), *b"PCDK\x01L");
        assert_eq!(parse_header(b"PCDK\x01P"), Some(Header::Pairing));
        assert_eq!(parse_header(b"PCDK\x01L"), Some(Header::Link));
        for bad in [&b"PCDK\x02L"[..], b"PCDX\x01L", b"PCDK\x01Q", b"PCDK\x01", b"PCDK\x01LL", b"pcdk\x01L"] {
            assert_eq!(parse_header(bad), None, "{bad:?}");
        }
        // 머리말은 Noise 프롤로그 앞 6바이트와 같다(§2.3).
        assert_eq!(&crate::peers::crypto::noise::PROLOGUE_PAIR[..6], &header_bytes(Header::Pairing));
        assert_eq!(&crate::peers::crypto::noise::PROLOGUE_LINK[..6], &header_bytes(Header::Link));
        assert_eq!(MAX_NOISE_MESSAGE, crate::peers::crypto::noise::MAX_MESSAGE_LEN);
    }

    #[test]
    fn app_plaintext_limit() {
        assert!(check_app_plaintext(&vec![b'a'; MAX_APP_PLAINTEXT]).is_ok());
        assert!(matches!(check_app_plaintext(&vec![b'a'; MAX_APP_PLAINTEXT + 1]), Err(FrameError::TooLarge)));
    }
}
