//! 리디렉션 해석과 따라가기 (SPEC-R6 §4.1 `[M-2]`) — WinHTTP 자동 리디렉션은 끄고 여기서 직접 따라간다.
//!
//! - 받는 상태 = 301·302·303·307·308(따라감)·200(최종)뿐. 그 밖 = `NETWORK`. **5번째 3xx** 는 따라가지 않고 `NETWORK`.
//! - `Location` 은 절대 주소만: scheme 정확히 `https`(대소문자 그대로), 사용자 정보(`@`) 없음, 포트 없음 또는 `443`, 호스트를 ASCII
//!   소문자로 바꾼 값이 허용 목록(`github.com`·`release-assets.githubusercontent.com`)과 **완전히 같을 때만** — 끝 점·IDN(ASCII 밖)·`%`
//!   거부. 밖이면 `HOST_MISMATCH`. 조각(`#…`)은 버린다. 경로+쿼리는 4 KiB 이하·보이는 ASCII(0x21–0x7E)·`\` 없음(명세의 "제어 문자·공백·
//!   `\` 없음" 에 **ASCII 밖 글자 거부를 더했다** — S4-RESULT 보고).
//! - 다음 홉의 연결(`fetch.rs`)에는 헤더 글자가 아니라 [`Host`] 상수(→ 상수 문자열·포트 443)가 넘어간다.
//! - 본문 상한은 읽으면서 센다(Content-Length 를 믿지 않음) — 넘으면 그 홉을 멈추고 [`GetError::TooLarge`].

use super::source::Host;
use super::transport::{Hop, HopOutcome, NetFail, Purpose, REDIRECT_STATUSES, Transport};
use std::time::{Duration, Instant};

/// 따라가는 3xx 의 최대 수 — 다섯 번째 3xx 는 `NETWORK`.
pub const MAX_REDIRECTS: usize = 4;
/// 경로+쿼리 상한(§4.1 "4 KiB").
pub const MAX_PATH_QUERY: usize = 4 * 1024;

/// 다음에 연결할 곳.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Target {
    pub host: Host,
    /// `/` 로 시작하는 경로+쿼리
    pub path: String,
}

impl Target {
    /// 상수 호스트와 검사 통과 경로로(목록 주소·설치 파일 주소의 첫 홉).
    pub fn new(host: Host, path: &str) -> Option<Target> {
        path_ok(path).then(|| Target { host, path: path.to_owned() })
    }
}

fn path_ok(p: &str) -> bool {
    p.starts_with('/') && p.len() <= MAX_PATH_QUERY && p.bytes().all(|b| (0x21..=0x7E).contains(&b) && b != b'\\')
}

/// `Location` 머리말 → 다음 [`Target`]. `Err` = 사유 `HOST_MISMATCH`(허용 밖·모양 위반 모두).
pub fn parse_location(location: &str) -> Result<Target, ()> {
    let without_fragment = location.split('#').next().unwrap_or("");
    let rest = without_fragment.strip_prefix("https://").ok_or(())?;
    let split = rest.find(['/', '?']).unwrap_or(rest.len());
    let (authority, tail) = rest.split_at(split);
    if authority.is_empty() || authority.contains(['@', '%', '[', ']']) || !authority.is_ascii() {
        return Err(());
    }
    let host = match authority.rsplit_once(':') {
        Some((h, "443")) => h,
        Some(_) => return Err(()),
        None => authority,
    };
    let host = Host::from_lower(&host.to_ascii_lowercase()).ok_or(())?;
    let path = match tail.as_bytes().first() {
        None => "/".to_owned(),
        Some(b'?') => format!("/{tail}"),
        Some(_) => tail.to_owned(),
    };
    Target::new(host, &path).ok_or(())
}

/// 받기 실패.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum GetError {
    /// `Location` 이 허용 밖·모양 위반 → `HOST_MISMATCH`
    HostMismatch,
    /// 연결 실패·시간 초과·받지 않는 상태 번호·5번째 3xx·`Location` 없음 → `NETWORK`
    Network,
    /// 본문이 상한을 넘었다
    TooLarge,
    /// 받는 쪽(`sink`)이 멈췄다(쓰기 실패 등)
    SinkStopped,
}

/// 받기 상한.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Limits {
    pub max_body: u64,
    pub total: Duration,
}

/// `start` 에서 시작해 리디렉션을 직접 따라가며 200 본문을 `sink` 에 넘긴다. `sink` 가 `false` 면 멈춘다.
pub fn get(
    transport: &mut dyn Transport,
    start: Target,
    purpose: Purpose,
    limits: Limits,
    sink: &mut dyn FnMut(&[u8]) -> bool,
) -> Result<(), GetError> {
    let deadline = Instant::now() + limits.total;
    let mut target = start;
    let mut redirects = 0usize;
    loop {
        if Instant::now() >= deadline {
            return Err(GetError::Network);
        }
        let mut received: u64 = 0;
        let mut too_large = false;
        let mut sink_stopped = false;
        let hop = Hop { host: target.host, path: &target.path, deadline, purpose };
        let outcome = transport.hop(&hop, &mut |chunk: &[u8]| {
            received = received.saturating_add(chunk.len() as u64);
            if received > limits.max_body {
                too_large = true;
                return false;
            }
            if !sink(chunk) {
                sink_stopped = true;
                return false;
            }
            true
        });
        match outcome {
            Err(NetFail::Timeout | NetFail::Os(_)) => return Err(GetError::Network),
            Ok(HopOutcome::Complete) => return Ok(()),
            Ok(HopOutcome::Stopped) => {
                return Err(if too_large {
                    GetError::TooLarge
                } else if sink_stopped {
                    GetError::SinkStopped
                } else {
                    GetError::Network
                });
            }
            Ok(HopOutcome::Status(_)) => return Err(GetError::Network),
            Ok(HopOutcome::Redirect { status, location }) => {
                if !REDIRECT_STATUSES.contains(&status) || redirects >= MAX_REDIRECTS {
                    return Err(GetError::Network);
                }
                let location = location.ok_or(GetError::Network)?;
                target = parse_location(&location).map_err(|()| GetError::HostMismatch)?;
                redirects += 1;
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn accepted_locations() {
        let t = parse_location("https://release-assets.githubusercontent.com/a/b?sp=r&sig=x%2By#frag").unwrap();
        assert_eq!((t.host, t.path.as_str()), (Host::ReleaseAssets, "/a/b?sp=r&sig=x%2By"));
        let t = parse_location("https://github.com:443/o/r/releases/download/v1/x.json").unwrap();
        assert_eq!((t.host, t.path.as_str()), (Host::GitHub, "/o/r/releases/download/v1/x.json"));
        // 호스트는 ASCII 소문자로 바꿔 비교(§4.1) — 대문자 호스트는 같은 호스트
        assert_eq!(parse_location("https://GitHub.COM/x").unwrap().host, Host::GitHub);
        assert_eq!(parse_location("https://github.com").unwrap().path, "/");
        assert_eq!(parse_location("https://github.com?a=1").unwrap().path, "/?a=1");
    }

    #[test]
    fn rejected_locations() {
        let long = format!("https://github.com/{}", "a".repeat(MAX_PATH_QUERY));
        for bad in [
            "//evil.com/x",
            "https:\\\\evil.com\\x",
            "https://github.com@evil.com/",
            "https://user:pw@github.com/",
            "https://github.com./x",
            "HTTPS://github.com/x",
            "Https://github.com/x",
            "http://github.com/x",
            "https://github.com:8443/x",
            "https://github.com:0443/x",
            "https://github.com:/x",
            "/o/r/releases/download/x",
            "relative/path",
            "https://evil.com/x",
            "https://github.com.evil.com/x",
            "https://evilgithub.com/x",
            "https://objects.githubusercontent.com/x",
            "https://gith%75b.com/x",
            "https://xn--github-xyz.com/x",
            "https://gíthub.com/x",
            "https://[::1]/x",
            "https://github.com/a b",
            "https://github.com/a\\b",
            "https://github.com/a\tb",
            "https://github.com/가",
            "https:///x",
            "",
            long.as_str(),
        ] {
            assert!(parse_location(bad).is_err(), "{bad:?}");
        }
    }
}
