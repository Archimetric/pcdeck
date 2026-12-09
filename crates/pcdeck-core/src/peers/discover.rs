//! 발견 (PAIRING-SPEC v0.2.3 §5.1·§5.2, §4.2 UDP 사전 판정, §4.5 어댑터 주소 bind).
//!
//! | 메시지 | 바이트 |
//! |---|---|
//! | `PAIR_QUERY` | **32 고정**: `PCDK` ‖ `0x01` ‖ `0x01` ‖ `q_nonce`(16) ‖ `0x00`×10 — 길이가 다르거나 채움이 0 이 아니면 무시(S-18) |
//! | `PAIR_ANSWER` | **28 고정**: `PCDK` ‖ `0x01` ‖ `0x02` ‖ `q_nonce`(16) ‖ TCP 포트(2, BE) ‖ 대기 꼬리표(4, ASCII — S-14) |
//! | `LOCATE_QUERY` | **40 고정**: `PCDK` ‖ `0x01` ‖ `0x03` ‖ `nonce`(16) ‖ `tag`(16) ‖ `0x00`×2 |
//! | `LOCATE_ANSWER` | **40 고정**: `PCDK` ‖ `0x01` ‖ `0x04` ‖ `nonce`(16) ‖ TCP 포트(2, BE) ‖ `tag2`(16) |
//!
//! - `tag = HMAC-SHA-256(K_loc, "q" ‖ b ‖ nonce)[0..16]`, `b` = 유닉스 초 / 60 (8바이트 BE). 받는 쪽은 `trusted` 기기마다
//!   `b-1, b, b+1` 을 계산해 **상수 시간 비교**로 일치할 때만 응답. `tag2 = HMAC-SHA-256(K_loc, "a" ‖ nonce ‖ 포트(2, BE))[0..16]`.
//!   `K_loc` 은 T3(`crypto::kloc`) — `trusted` 만, `pending`·`revoked` 는 호출자(T6)가 넣지 않는다(§4.6 O-4).
//! - 응답(28·40) ≤ 질의(32·40) — 출발 주소 위조 반사로 키울 수 없다(S-18).
//! - **응답 조건**(호스트·연결된 기기 쪽 [`Responder`]): 보낸 주소가 사설·링크 로컬(시험 빌드는 루프백도)일 때만 — 방송은
//!   Tailscale 을 건너가지 않는다(§4.2, `addr::pair_query_allowed`). `LOCATE` 도 같은 판정을 쓴다(§5.2 "같은 LAN 안에서만").
//!   `PAIR_QUERY` 는 **대기 중일 때만**, 같은 발신자에 **초당 1회**. `LOCATE_QUERY` 는 같은 `nonce` 에 **2분 동안 한 번만**(§5.2),
//!   계산 비용을 묶으려고 발신자당 초당 8개·전체 초당 64개까지만 본다(이 두 숫자는 T5 가 정함 — 기기 여러 대를 한꺼번에 찾는
//!   정상 질의보다 넉넉하다).
//! - **질의자 쪽**: 어댑터 주소에 bind 한 소켓([`Sender`])으로 보내고 **그 소켓으로 응답을 받는다**. 다시 찾기 응답은 `tag2` 를
//!   확인한 뒤에만 후보로 돌려준다 — `devices.last_address` 는 이 모듈이 바꾸지 않는다(IK 성공 뒤 T6 만, S-17).

use std::collections::HashMap;
use std::io;
use std::net::{IpAddr, Ipv4Addr, SocketAddr, SocketAddrV4, UdpSocket};
use std::os::windows::io::{AsRawSocket, RawSocket};
use std::sync::{Arc, Mutex, MutexGuard};
use std::time::{Duration, Instant};

use super::addr::{self, LoopbackPolicy};
use super::crypto::cng;
use super::crypto::{CryptoError, Secret32, constant_time_eq};
use super::net::tcp::Gate;
use super::net::udp::{self, DatagramHandler, Recv};
use super::net::{WallClock, sock};
use super::types::{PEER_PORT_MAX, PEER_PORT_MIN};

pub const MAGIC: [u8; 4] = *b"PCDK";
pub const VERSION: u8 = 0x01;
pub const T_PAIR_QUERY: u8 = 0x01;
pub const T_PAIR_ANSWER: u8 = 0x02;
pub const T_LOCATE_QUERY: u8 = 0x03;
pub const T_LOCATE_ANSWER: u8 = 0x04;
pub const PAIR_QUERY_LEN: usize = 32;
pub const PAIR_ANSWER_LEN: usize = 28;
pub const LOCATE_QUERY_LEN: usize = 40;
pub const LOCATE_ANSWER_LEN: usize = 40;
pub const NONCE_LEN: usize = 16;
pub const TAG_LEN: usize = 16;

/// 대기 꼬리표 글자(헷갈리는 0·O·1·I 를 뺀 32글자, §5.1 S-14).
pub const WAIT_TAG_ALPHABET: &[u8; 32] = b"ABCDEFGHJKLMNPQRSTUVWXYZ23456789";

/// 대기 꼬리표 4글자.
#[derive(Clone, Copy, PartialEq, Eq, Hash)]
pub struct WaitTag([u8; 4]);

impl std::fmt::Debug for WaitTag {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "WaitTag({})", self.as_str())
    }
}

impl WaitTag {
    /// 새로 뽑는다 — `BCryptGenRandom` 바이트를 거절 표집(256 을 넘지 않는 32 의 배수 안의 값만)으로 글자에 대응. 32 는 256 의
    /// 약수라 실제로 거절되는 값은 없지만, 글자 수가 바뀌어도 치우침이 생기지 않게 규칙 그대로 둔다.
    pub fn generate() -> Result<WaitTag, CryptoError> {
        let n = WAIT_TAG_ALPHABET.len();
        let limit = 256 - (256 % n);
        let mut out = [0u8; 4];
        let mut filled = 0;
        while filled < 4 {
            let mut b = [0u8; 8];
            cng::random(&mut b)?;
            for x in b {
                if filled < 4 && usize::from(x) < limit {
                    out[filled] = WAIT_TAG_ALPHABET[usize::from(x) % n];
                    filled += 1;
                }
            }
        }
        Ok(WaitTag(out))
    }

    /// 4바이트가 모두 꼬리표 글자면.
    pub fn from_bytes(b: [u8; 4]) -> Option<WaitTag> {
        b.iter().all(|c| WAIT_TAG_ALPHABET.contains(c)).then_some(WaitTag(b))
    }

    pub fn bytes(&self) -> [u8; 4] {
        self.0
    }

    pub fn as_str(&self) -> &str {
        // 글자표가 ASCII 라 늘 성공한다.
        std::str::from_utf8(&self.0).unwrap_or("????")
    }
}

/// 해석된 발견 메시지.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Datagram {
    PairQuery { nonce: [u8; NONCE_LEN] },
    PairAnswer { nonce: [u8; NONCE_LEN], port: u16, tag: WaitTag },
    LocateQuery { nonce: [u8; NONCE_LEN], tag: [u8; TAG_LEN] },
    LocateAnswer { nonce: [u8; NONCE_LEN], port: u16, tag2: [u8; TAG_LEN] },
}

fn head(t: u8) -> [u8; 6] {
    [MAGIC[0], MAGIC[1], MAGIC[2], MAGIC[3], VERSION, t]
}

fn arr<const N: usize>(b: &[u8]) -> [u8; N] {
    let mut a = [0u8; N];
    a.copy_from_slice(&b[..N]);
    a
}

impl Datagram {
    pub fn encode(&self) -> Vec<u8> {
        let mut v = Vec::with_capacity(LOCATE_QUERY_LEN);
        match self {
            Datagram::PairQuery { nonce } => {
                v.extend_from_slice(&head(T_PAIR_QUERY));
                v.extend_from_slice(nonce);
                v.extend_from_slice(&[0u8; 10]);
            }
            Datagram::PairAnswer { nonce, port, tag } => {
                v.extend_from_slice(&head(T_PAIR_ANSWER));
                v.extend_from_slice(nonce);
                v.extend_from_slice(&port.to_be_bytes());
                v.extend_from_slice(&tag.bytes());
            }
            Datagram::LocateQuery { nonce, tag } => {
                v.extend_from_slice(&head(T_LOCATE_QUERY));
                v.extend_from_slice(nonce);
                v.extend_from_slice(tag);
                v.extend_from_slice(&[0u8; 2]);
            }
            Datagram::LocateAnswer { nonce, port, tag2 } => {
                v.extend_from_slice(&head(T_LOCATE_ANSWER));
                v.extend_from_slice(nonce);
                v.extend_from_slice(&port.to_be_bytes());
                v.extend_from_slice(tag2);
            }
        }
        v
    }

    /// 정확한 길이·머리·채움·꼬리표 글자가 아니면 `None`(무시).
    pub fn parse(b: &[u8]) -> Option<Datagram> {
        if b.len() < 6 || b[..4] != MAGIC || b[4] != VERSION {
            return None;
        }
        let body = &b[6..];
        match (b[5], b.len()) {
            (T_PAIR_QUERY, PAIR_QUERY_LEN) => {
                body[16..].iter().all(|x| *x == 0).then(|| Datagram::PairQuery { nonce: arr(&body[..16]) })
            }
            (T_PAIR_ANSWER, PAIR_ANSWER_LEN) => {
                let tag = WaitTag::from_bytes(arr(&body[18..22]))?;
                Some(Datagram::PairAnswer { nonce: arr(&body[..16]), port: u16::from_be_bytes(arr(&body[16..18])), tag })
            }
            (T_LOCATE_QUERY, LOCATE_QUERY_LEN) => (body[32..].iter().all(|x| *x == 0))
                .then(|| Datagram::LocateQuery { nonce: arr(&body[..16]), tag: arr(&body[16..32]) }),
            (T_LOCATE_ANSWER, LOCATE_ANSWER_LEN) => Some(Datagram::LocateAnswer {
                nonce: arr(&body[..16]),
                port: u16::from_be_bytes(arr(&body[16..18])),
                tag2: arr(&body[18..34]),
            }),
            _ => None,
        }
    }
}

/// 분 구간 `b` = 유닉스 초 / 60.
pub const fn minute_bucket(unix_secs: u64) -> u64 {
    unix_secs / 60
}

/// 질의 태그 `HMAC(K_loc, "q" ‖ b(8, BE) ‖ nonce)[0..16]`.
pub fn locate_query_tag(k_loc: &Secret32, bucket: u64, nonce: &[u8; NONCE_LEN]) -> Result<[u8; TAG_LEN], CryptoError> {
    let mac = cng::hmac_sha256(k_loc.expose(), &[b"q", &bucket.to_be_bytes(), nonce])?;
    Ok(arr(mac.expose()))
}

/// 응답 태그 `HMAC(K_loc, "a" ‖ nonce ‖ 포트(2, BE))[0..16]`.
pub fn locate_answer_tag(k_loc: &Secret32, nonce: &[u8; NONCE_LEN], port: u16) -> Result<[u8; TAG_LEN], CryptoError> {
    let mac = cng::hmac_sha256(k_loc.expose(), &[b"a", nonce, &port.to_be_bytes()])?;
    Ok(arr(mac.expose()))
}

fn lan_sender(ip: IpAddr, policy: LoopbackPolicy) -> bool {
    addr::pair_query_allowed(ip, policy)
}

fn port_ok(p: u16) -> bool {
    (PEER_PORT_MIN..=PEER_PORT_MAX).contains(&p)
}

// ---- 응답기(호스트·연결된 기기 쪽) ----

/// 응답기 한도.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ResponderLimits {
    /// 같은 발신자에 `PAIR_ANSWER` 간격(§5.1 — 초당 1회).
    pub pair_answer_interval_ms: u64,
    /// 같은 `nonce` 에 한 번만 응답하는 기간(§5.2 — 2분).
    pub locate_nonce_ttl_ms: u64,
    /// 발신자당 초당 `LOCATE_QUERY` 계산 수.
    pub locate_per_sender_per_sec: u32,
    /// 전체 초당 `LOCATE_QUERY` 계산 수.
    pub locate_global_per_sec: u32,
    /// 표마다 최대 항목(차면 만료된 것부터 지우고, 그래도 차면 새 항목에는 응답하지 않는다 — 시간이 지나면 풀린다).
    pub max_tracked: usize,
}

impl ResponderLimits {
    pub const PRODUCTION: ResponderLimits = ResponderLimits {
        pair_answer_interval_ms: 1_000,
        locate_nonce_ttl_ms: 120_000,
        locate_per_sender_per_sec: 8,
        locate_global_per_sec: 64,
        max_tracked: 1024,
    };
}

struct RespState {
    port: u16,
    k_locs: Vec<Secret32>,
    pair_last: HashMap<IpAddr, u64>,
    locate_seen: HashMap<[u8; NONCE_LEN], u64>,
    locate_rate: HashMap<IpAddr, (u64, u32)>,
    locate_global: (u64, u32),
}

/// UDP 질의 응답기. 대기 상태·꼬리표는 [`Gate`](수신기와 같은 문)에서 읽는다 — 한 곳에서 켜고 끈다.
pub struct Responder {
    gate: Arc<Gate>,
    policy: LoopbackPolicy,
    limits: ResponderLimits,
    state: Mutex<RespState>,
}

fn lock(m: &Mutex<RespState>) -> MutexGuard<'_, RespState> {
    m.lock().unwrap_or_else(|e| e.into_inner())
}

impl Responder {
    /// `port` = 실제로 연 TCP 포트(§4.1 — 응답에 싣는 값). 정책은 이 빌드의 것.
    pub fn new(gate: Arc<Gate>, port: u16, limits: ResponderLimits) -> Arc<Responder> {
        Self::with_policy(gate, port, limits, LoopbackPolicy::for_this_build())
    }

    pub fn with_policy(gate: Arc<Gate>, port: u16, limits: ResponderLimits, policy: LoopbackPolicy) -> Arc<Responder> {
        Arc::new(Responder {
            gate,
            policy,
            limits,
            state: Mutex::new(RespState {
                port,
                k_locs: Vec::new(),
                pair_last: HashMap::new(),
                locate_seen: HashMap::new(),
                locate_rate: HashMap::new(),
                locate_global: (0, 0),
            }),
        })
    }

    pub fn set_port(&self, port: u16) {
        lock(&self.state).port = port;
    }

    /// `trusted` 기기들의 `K_loc`(T6 가 기기 목록이 바뀔 때 다시 넣는다 — 해제 시 캐시 제거 §12.1).
    pub fn set_trusted_k_locs(&self, k_locs: Vec<Secret32>) {
        lock(&self.state).k_locs = k_locs;
    }

    /// 받은 데이터그램에 대한 응답(없으면 `None` — 무응답). `now_unix` 는 벽시계(분 구간용), 단조 시각은 문의 시계.
    pub fn respond(&self, datagram: &[u8], from: SocketAddr, now_unix: u64) -> Option<Vec<u8>> {
        if from.port() == 0 {
            return None;
        }
        let ip = addr::normalize(from.ip());
        if !lan_sender(ip, self.policy) {
            return None;
        }
        let now = self.gate.now_ms();
        match Datagram::parse(datagram)? {
            Datagram::PairQuery { nonce } => {
                let wait = self.gate.active_wait()?;
                let mut st = lock(&self.state);
                let interval = self.limits.pair_answer_interval_ms;
                if let Some(last) = st.pair_last.get(&ip) {
                    if now.saturating_sub(*last) < interval {
                        return None;
                    }
                }
                if !st.pair_last.contains_key(&ip) && st.pair_last.len() >= self.limits.max_tracked {
                    st.pair_last.retain(|_, t| now.saturating_sub(*t) < interval);
                    if st.pair_last.len() >= self.limits.max_tracked {
                        return None;
                    }
                }
                st.pair_last.insert(ip, now);
                Some(Datagram::PairAnswer { nonce, port: st.port, tag: wait.tag }.encode())
            }
            Datagram::LocateQuery { nonce, tag } => {
                let mut st = lock(&self.state);
                if st.k_locs.is_empty() || !self.locate_budget(&mut st, ip, now) {
                    return None;
                }
                let ttl = self.limits.locate_nonce_ttl_ms;
                if st.locate_seen.get(&nonce).is_some_and(|t| now.saturating_sub(*t) < ttl) {
                    return None;
                }
                let b = minute_bucket(now_unix);
                let mut hit: Option<usize> = None;
                // 일치를 찾아도 끝까지 계산한다(어느 기기가 맞았는지가 시간으로 드러나지 않게).
                for (i, k) in st.k_locs.iter().enumerate() {
                    for bb in [b.wrapping_sub(1), b, b.wrapping_add(1)] {
                        let want = locate_query_tag(k, bb, &nonce).ok()?;
                        if constant_time_eq(&want, &tag) && hit.is_none() {
                            hit = Some(i);
                        }
                    }
                }
                let i = hit?;
                if !st.locate_seen.contains_key(&nonce) && st.locate_seen.len() >= self.limits.max_tracked {
                    st.locate_seen.retain(|_, t| now.saturating_sub(*t) < ttl);
                    if st.locate_seen.len() >= self.limits.max_tracked {
                        return None;
                    }
                }
                st.locate_seen.insert(nonce, now);
                let port = st.port;
                let tag2 = locate_answer_tag(&st.k_locs[i], &nonce, port).ok()?;
                Some(Datagram::LocateAnswer { nonce, port, tag2 }.encode())
            }
            Datagram::PairAnswer { .. } | Datagram::LocateAnswer { .. } => None,
        }
    }

    fn locate_budget(&self, st: &mut RespState, ip: IpAddr, now: u64) -> bool {
        let sec = now / 1000;
        if st.locate_global.0 != sec {
            st.locate_global = (sec, 0);
        }
        if st.locate_global.1 >= self.limits.locate_global_per_sec {
            return false;
        }
        if !st.locate_rate.contains_key(&ip) && st.locate_rate.len() >= self.limits.max_tracked {
            st.locate_rate.retain(|_, (s, _)| *s == sec);
            if st.locate_rate.len() >= self.limits.max_tracked {
                return false;
            }
        }
        let e = st.locate_rate.entry(ip).or_insert((sec, 0));
        if e.0 != sec {
            *e = (sec, 0);
        }
        if e.1 >= self.limits.locate_per_sender_per_sec {
            return false;
        }
        e.1 += 1;
        st.locate_global.1 += 1;
        true
    }

    /// UDP 수신기에 넘길 처리기(벽시계는 분 구간용).
    pub fn handler(self: &Arc<Self>, wall: Arc<dyn WallClock>) -> DatagramHandler {
        let me = Arc::clone(self);
        Arc::new(move |d: &[u8], from: SocketAddr| me.respond(d, from, wall.unix_secs()))
    }
}

// ---- 질의자 쪽 ----

/// 어댑터 주소에 bind 한 보내기 소켓과 그 소켓의 목적지들(§4.5 — 서브넷 브로드캐스트 + 255.255.255.255, 시험은 루프백 주소).
pub struct Sender {
    sock: UdpSocket,
    targets: Vec<SocketAddr>,
}

impl Sender {
    /// `src`(어댑터 주소):임시 포트에 bind(`SO_BROADCAST`, 리셋 보고 끔).
    pub fn open(src: Ipv4Addr, targets: Vec<SocketAddr>) -> io::Result<Sender> {
        let sock = sock::bind_udp(SocketAddrV4::new(src, 0), true)?;
        sock.set_nonblocking(true)?;
        Ok(Sender { sock, targets })
    }

    pub fn local_addr(&self) -> io::Result<SocketAddr> {
        self.sock.local_addr()
    }

    fn send_all(&self, buf: &[u8]) -> usize {
        self.targets.iter().filter(|t| udp::send_to(&self.sock, buf, **t).is_ok()).count()
    }
}

/// `PAIR_QUERY` 보내기 시간(§5.1 — 2초 간격 3회).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct QueryTiming {
    pub rounds: u32,
    pub interval: Duration,
}

impl QueryTiming {
    pub const PRODUCTION: QueryTiming = QueryTiming { rounds: 3, interval: Duration::from_secs(2) };
}

/// 찾은 대기 중인 호스트.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct PairCandidate {
    pub addr: IpAddr,
    pub port: u16,
    pub tag: WaitTag,
}

fn poll_until(senders: &[Sender], until: Instant, mut on: impl FnMut(&[u8], SocketAddr)) -> io::Result<()> {
    let raws: Vec<RawSocket> = senders.iter().map(|s| s.sock.as_raw_socket()).collect();
    let mut buf = [0u8; udp::RECV_BUF];
    loop {
        let now = Instant::now();
        if now >= until {
            return Ok(());
        }
        let ms = u32::try_from((until - now).as_millis()).unwrap_or(u32::MAX).max(1);
        for i in sock::poll_readable(&raws, ms)? {
            for _ in 0..64 {
                match udp::try_recv(&senders[i].sock, &mut buf)? {
                    Recv::Datagram(n, from) => on(&buf[..n], from),
                    Recv::Skipped => {}
                    Recv::Empty => break,
                }
            }
        }
    }
}

/// 대기 중인 호스트 찾기(조이너). 같은 `q_nonce` 로 `rounds` 번, `interval` 간격으로 보내고 마지막 간격이 끝날 때까지 받은
/// `PAIR_ANSWER` 를 모은다. 응답자 주소가 사설·링크 로컬이 아니거나 포트가 1024~49151 밖이면 버린다.
pub fn pair_query(senders: &[Sender], timing: QueryTiming, policy: LoopbackPolicy) -> io::Result<Vec<PairCandidate>> {
    let mut nonce = [0u8; NONCE_LEN];
    cng::random(&mut nonce).map_err(io::Error::other)?;
    let q = Datagram::PairQuery { nonce }.encode();
    let mut found: Vec<PairCandidate> = Vec::new();
    for _ in 0..timing.rounds.max(1) {
        for s in senders {
            s.send_all(&q);
        }
        poll_until(senders, Instant::now() + timing.interval, |d, from| {
            let ip = addr::normalize(from.ip());
            if let Some(Datagram::PairAnswer { nonce: n, port, tag }) = Datagram::parse(d) {
                let c = PairCandidate { addr: ip, port, tag };
                if n == nonce && port_ok(port) && lan_sender(ip, policy) && !found.contains(&c) {
                    found.push(c);
                }
            }
        })?;
    }
    Ok(found)
}

/// 연결된 기기 다시 찾기(§5.2). `LOCATE_QUERY` 하나(새 `nonce`)를 모든 목적지로 보내고 `wait` 동안 응답을 모은다. `tag2` 가
/// 맞는 응답만 (주소, 포트) 후보로 — 둘 이상이면 모두(신원은 이어지는 IK 가 고른다, S-17).
pub fn locate(
    senders: &[Sender],
    k_loc: &Secret32,
    now_unix: u64,
    wait: Duration,
    policy: LoopbackPolicy,
) -> io::Result<Vec<SocketAddr>> {
    let mut nonce = [0u8; NONCE_LEN];
    cng::random(&mut nonce).map_err(io::Error::other)?;
    let tag = locate_query_tag(k_loc, minute_bucket(now_unix), &nonce).map_err(io::Error::other)?;
    let q = Datagram::LocateQuery { nonce, tag }.encode();
    for s in senders {
        s.send_all(&q);
    }
    let mut found: Vec<SocketAddr> = Vec::new();
    poll_until(senders, Instant::now() + wait, |d, from| {
        let ip = addr::normalize(from.ip());
        if let Some(Datagram::LocateAnswer { nonce: n, port, tag2 }) = Datagram::parse(d) {
            if n != nonce || !port_ok(port) || !lan_sender(ip, policy) {
                return;
            }
            let ok = locate_answer_tag(k_loc, &nonce, port).is_ok_and(|want| constant_time_eq(&want, &tag2));
            let c = SocketAddr::new(ip, port);
            if ok && !found.contains(&c) {
                found.push(c);
            }
        }
    })?;
    Ok(found)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sizes_and_round_trip() {
        let n = [7u8; 16];
        let tag = WaitTag::from_bytes(*b"K7QD").unwrap();
        let cases = [
            (Datagram::PairQuery { nonce: n }, PAIR_QUERY_LEN),
            (Datagram::PairAnswer { nonce: n, port: 46410, tag }, PAIR_ANSWER_LEN),
            (Datagram::LocateQuery { nonce: n, tag: [9; 16] }, LOCATE_QUERY_LEN),
            (Datagram::LocateAnswer { nonce: n, port: 46410, tag2: [3; 16] }, LOCATE_ANSWER_LEN),
        ];
        for (d, len) in cases {
            let b = d.encode();
            assert_eq!(b.len(), len);
            assert_eq!(Datagram::parse(&b), Some(d));
        }
        assert!(PAIR_ANSWER_LEN <= PAIR_QUERY_LEN, "증폭 없음(S-18)");
        assert!(LOCATE_ANSWER_LEN <= LOCATE_QUERY_LEN);
    }

    #[test]
    fn wait_tag_alphabet() {
        assert!(WaitTag::from_bytes(*b"K7QD").is_some());
        for bad in [*b"K7Q0", *b"K7QO", *b"k7qd", *b"K7Q1", *b"K7QI"] {
            assert!(WaitTag::from_bytes(bad).is_none());
        }
        for _ in 0..64 {
            let t = WaitTag::generate().unwrap();
            assert!(WaitTag::from_bytes(t.bytes()).is_some());
        }
    }
}
