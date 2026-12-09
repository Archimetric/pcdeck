//! TCP 수신·연결 (PAIRING-SPEC §4.2·§4.3·§4.4·§4.6, D-4 "요청 1개 = 연결 1개").
//!
//! 들어오는 연결 하나가 지나는 순서(모두 **바이트를 보내기 전**, 앞의 셋은 바이트를 **읽기도 전**):
//! 1. 주소 무시 표(§4.4 — 같은 주소의 사전 판정 실패 또는 핸드셰이크 실패가 1분에 10회를 넘으면 1분 무시, 시간 만료로 풀림).
//! 2. 사전 판정 [`addr::pre_auth`](§4.2 — `::ffff:` 정규화 뒤 범위. 운영 빌드는 루프백 거부).
//! 3. 미인증 슬롯(§4.4): 전체 4, 같은 주소 2. **그중 1개는 `trusted` 기기의 마지막 주소용**(CTO 결정 2026-11-18 ② "한도
//!    안에서" — 신뢰 주소가 아닌 연결은 **전체** 미인증이 3 미만일 때만 받는다. 그래서 신뢰 주소가 이미 칸을 쓰고 있으면 그 밖의
//!    주소 몫은 그만큼 줄고, 마지막 1칸은 늘 다음 신뢰 기기 몫으로 남는다). 넘으면 즉시 닫음. 슬롯을 잡은 순간부터 **5초
//!    시한**(XX 3메시지·IK 2메시지 모두)이 걸린다. `last_address` 가 DHCP 로 낡아 남의 기기가 그 주소를 받으면 그 기기가 예약
//!    칸을 쓸 수 있다 — 1칸·5초·IK 가 그대로 막는다(잔여).
//! 4. 머리말 6바이트(§4.3, 총 시한 안) → [`header_allowed`]: 페어링 머리말은 대기 중(120초)일 때만. CGNAT·고유 로컬 출발은
//!    TD-2([`addr::after_header`] — `trusted` 마지막 주소 또는 [주소 직접 입력] 페어링 상대) + S-16, 그리고 **CTO 결정 ①**:
//!    호스트가 "Tailscale 주소로 받기" 를 켠 대기 120초 동안은 **미등록 100.64/10 의 페어링 머리말도 받는다**(fc00::/7 에는
//!    적용하지 않음 — 결정문이 100.64/10 만 말한다). 판정 규칙 전체는 [`addr::header_gate`] 한 곳에 있다(R5-T6b 합침 —
//!    [`header_allowed`] 는 문의 입력을 그 함수의 인자로 바꾸기만 한다).
//! 5. 처리기(T6)에 [`IncomingConn`] 으로 넘긴다. 처리기는 핸드셰이크를 하고 결과에 따라 [`IncomingConn::promote_to_pairing`]
//!    (XX 가 끝난 페어링 연결 → **페어링 전용 슬롯 1개**로 옮겨 미인증 한도에서 뺌, 대기가 끝나는 시각까지)·
//!    [`IncomingConn::mark_authenticated`](IK 성공 → 미인증 한도에서 뺌, 수명 30초/90초)·[`IncomingConn::reject`](핸드셰이크
//!    실패·모르는 키 → 주소별 실패 계수)를 부른다.
//!
//! **감시**: 수신 루프가 `poll_ms` 마다 살아 있는 연결의 시한을 보고, 지난 연결은 복제 핸들로 `shutdown` 한다 — 처리기가 시한을
//! 쓰지 않아도 5초·수명이 지켜진다(오차 ≤ `poll_ms`).
//!
//! 거부는 아무 바이트도 보내지 않고 닫는다(§13). `peer_rejected` 1분 집계용 숫자는 [`PeerListener::take_rejections`] 로 가져간다
//! (기록은 T6 가 `peers::store::record_rejections` 로).

use std::collections::HashMap;
use std::io;
use std::net::{IpAddr, Shutdown, SocketAddr, TcpListener, TcpStream};
use std::os::windows::io::{AsRawSocket, RawSocket};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Mutex, MutexGuard, Weak};
use std::thread::JoinHandle;
use std::time::{Duration, Instant};

use super::frame::{self, FrameError};
use super::{Limits, MonoClock, sock};
use crate::peers::addr::{self, Header, LoopbackPolicy, PreAuth, Range, TailscaleGate};
use crate::peers::discover::WaitTag;
use crate::peers::types::RejectReason;

/// 인증 뒤 연결 수명(§4.4 — 요청 1개 + 응답 1개, 상한 30초).
pub const AUTH_LIFETIME: Duration = Duration::from_secs(30);
/// 받는 쪽 사용자 확인을 기다리는 R5b 요청의 수명(§4.4 — 90초).
pub const AUTH_LIFETIME_CONFIRM: Duration = Duration::from_secs(90);

fn lock<T>(m: &Mutex<T>) -> MutexGuard<'_, T> {
    m.lock().unwrap_or_else(|e| e.into_inner())
}

// ---- 판정 입력(T6 가 채운다) ----

/// 진행 중인 페어링 대기(호스트).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct PairingWait {
    /// 대기를 시작한 단조 시각(ms).
    pub started_ms: u64,
    /// 이번 대기에서 "Tailscale 주소로 받기" 를 켰는가(S-16, 기본 꺼짐, 그 대기 1회에만).
    pub tailscale: bool,
    /// 대기 꼬리표(§5.1 S-14 — `PAIR_ANSWER` 에 싣는다).
    pub tag: WaitTag,
}

/// 머리말 판정 입력.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct GateInputs {
    /// `trusted` 기기의 `last_address` 들(정규화). `pending`·`revoked` 는 넣지 않는다(§4.6).
    pub trusted_last_addresses: Vec<IpAddr>,
    /// [주소 직접 입력]으로 시작한 진행 중 페어링 시도의 상대 주소들(TD-2 ②).
    pub manual_pairing_peers: Vec<IpAddr>,
    pub pairing_wait: Option<PairingWait>,
}

impl GateInputs {
    /// `now_ms` 에 아직 유효한 대기(시작 후 `wait_ms` 미만).
    pub fn active_wait(&self, now_ms: u64, wait_ms: u64) -> Option<PairingWait> {
        self.pairing_wait.filter(|w| now_ms.saturating_sub(w.started_ms) < wait_ms)
    }
}

/// 머리말 판정(순수 — §4.3·§4.2·§4.6, CTO 결정 ①). **판정 규칙은 [`addr::header_gate`] 한 곳**(R5-T6b 합치기 — T5 부록 정정
/// 후보 "T6 이후 `addr.rs` 로 합친다"). 이 함수는 문의 입력(`GateInputs`)에서 그 함수의 인자를 만들기만 한다: 지금 유효한 대기
/// 여부 = `pairing_wait`, 그 대기의 "Tailscale 주소로 받기" = `tailscale_pairing_enabled`(대기가 없으면 거짓).
pub fn header_allowed(range: Range, peer: IpAddr, header: Header, inputs: &GateInputs, now_ms: u64, wait_ms: u64) -> bool {
    let wait = inputs.active_wait(now_ms, wait_ms);
    let gate = TailscaleGate {
        trusted_last_addresses: &inputs.trusted_last_addresses,
        manual_pairing_peers: &inputs.manual_pairing_peers,
        tailscale_pairing_enabled: wait.is_some_and(|w| w.tailscale),
    };
    addr::header_gate(range, peer, header, &gate, wait.is_some())
}

/// 판정 입력을 쥔 문(수신기·발견 응답기가 함께 본다). T6 가 DB·대기 상태가 바뀔 때 갱신한다.
pub struct Gate {
    inputs: Mutex<GateInputs>,
    clock: Arc<dyn MonoClock>,
    wait_ms: u64,
}

impl Gate {
    pub fn new(clock: Arc<dyn MonoClock>, limits: &Limits) -> Arc<Gate> {
        Arc::new(Gate { inputs: Mutex::new(GateInputs::default()), clock, wait_ms: limits.pairing_wait_ms })
    }

    pub fn now_ms(&self) -> u64 {
        self.clock.now_ms()
    }

    pub fn wait_ms(&self) -> u64 {
        self.wait_ms
    }

    pub fn set_trusted_last_addresses(&self, v: Vec<IpAddr>) {
        lock(&self.inputs).trusted_last_addresses = v.into_iter().map(addr::normalize).collect();
    }

    pub fn set_manual_pairing_peers(&self, v: Vec<IpAddr>) {
        lock(&self.inputs).manual_pairing_peers = v.into_iter().map(addr::normalize).collect();
    }

    /// 페어링 대기 시작(지금 시각부터 `pairing_wait_ms`). 다시 부르면 새 대기(새 코드·새 꼬리표).
    pub fn start_pairing_wait(&self, tailscale: bool, tag: WaitTag) {
        let now = self.clock.now_ms();
        lock(&self.inputs).pairing_wait = Some(PairingWait { started_ms: now, tailscale, tag });
    }

    pub fn stop_pairing_wait(&self) {
        lock(&self.inputs).pairing_wait = None;
    }

    /// 지금 유효한 대기.
    pub fn active_wait(&self) -> Option<PairingWait> {
        let now = self.clock.now_ms();
        lock(&self.inputs).active_wait(now, self.wait_ms)
    }

    pub fn is_trusted_source(&self, ip: IpAddr) -> bool {
        let ip = addr::normalize(ip);
        lock(&self.inputs).trusted_last_addresses.contains(&ip)
    }

    pub fn snapshot(&self) -> GateInputs {
        lock(&self.inputs).clone()
    }
}

// ---- 집계 ----

/// 거부·닫음 집계(꺼낼 때 0 으로). 앞의 넷이 03 `peer_rejected.reason` 이고 뒤의 셋은 진단용(기록하지 않음).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct RejectCounts {
    /// 사전 판정 거부 + Tailscale 대역(CGNAT·고유 로컬)의 머리말 판정 닫음 + 처리기의 인증 뒤 주소 판정.
    pub address: u64,
    /// 처리기가 알린 핸드셰이크 실패.
    pub handshake: u64,
    /// 처리기가 알린 모르는 키.
    pub unknown_device: u64,
    /// 머리말 위반 + 대기 밖 페어링 머리말(사설 대역) + 처리기가 알린 프레임 오류.
    pub frame: u64,
    /// 슬롯이 차서 닫음.
    pub limit: u64,
    /// 무시 중인 주소라 닫음.
    pub ignored: u64,
    /// 머리말 전에 시한 초과·끊김.
    pub timeout: u64,
}

impl RejectCounts {
    /// `peer_rejected` 로 기록할 (이유, 횟수) — 0 인 것도 포함.
    pub fn peer_rejected(&self) -> [(RejectReason, u64); 4] {
        [
            (RejectReason::Address, self.address),
            (RejectReason::Handshake, self.handshake),
            (RejectReason::UnknownDevice, self.unknown_device),
            (RejectReason::Frame, self.frame),
        ]
    }
}

#[derive(Default)]
struct Stats {
    address: AtomicU64,
    handshake: AtomicU64,
    unknown_device: AtomicU64,
    frame: AtomicU64,
    limit: AtomicU64,
    ignored: AtomicU64,
    timeout: AtomicU64,
    handed_off: AtomicU64,
}

fn bump(a: &AtomicU64) {
    a.fetch_add(1, Ordering::SeqCst);
}

impl Stats {
    fn take(&self) -> RejectCounts {
        let t = |a: &AtomicU64| a.swap(0, Ordering::SeqCst);
        RejectCounts {
            address: t(&self.address),
            handshake: t(&self.handshake),
            unknown_device: t(&self.unknown_device),
            frame: t(&self.frame),
            limit: t(&self.limit),
            ignored: t(&self.ignored),
            timeout: t(&self.timeout),
        }
    }
}

// ---- 주소별 실패 표 ----

#[derive(Clone, Copy)]
enum StrikeKind {
    Prefilter,
    Handshake,
}

#[derive(Default)]
struct Strike {
    pre_start: u64,
    pre_count: u32,
    hs_start: u64,
    hs_count: u32,
    ignored_until: u64,
}

#[derive(Default)]
struct StrikeTable {
    map: HashMap<IpAddr, Strike>,
}

impl StrikeTable {
    fn ignored(&self, ip: IpAddr, now: u64) -> bool {
        self.map.get(&ip).is_some_and(|s| now < s.ignored_until)
    }

    fn live(s: &Strike, now: u64, lim: &Limits) -> bool {
        now < s.ignored_until
            || (s.pre_count > 0 && now.saturating_sub(s.pre_start) < lim.strike_window_ms)
            || (s.hs_count > 0 && now.saturating_sub(s.hs_start) < lim.strike_window_ms)
    }

    fn strike(&mut self, ip: IpAddr, now: u64, kind: StrikeKind, lim: &Limits) {
        if !self.map.contains_key(&ip) && self.map.len() >= lim.max_tracked_addresses {
            self.map.retain(|_, s| Self::live(s, now, lim));
            if self.map.len() >= lim.max_tracked_addresses {
                return; // 표가 찼다 — 세지 않는다(한도는 슬롯이 지킨다)
            }
        }
        let s = self.map.entry(ip).or_default();
        let (start, count, max) = match kind {
            StrikeKind::Prefilter => (&mut s.pre_start, &mut s.pre_count, lim.prefilter_strikes),
            StrikeKind::Handshake => (&mut s.hs_start, &mut s.hs_count, lim.handshake_strikes),
        };
        if *count == 0 || now.saturating_sub(*start) >= lim.strike_window_ms {
            *start = now;
            *count = 0;
        }
        *count += 1;
        if *count > max {
            s.ignored_until = now.saturating_add(lim.ignore_ms);
            *count = 0;
        }
    }
}

// ---- 슬롯 ----

#[derive(Default)]
struct Slots {
    unauth: usize,
    per_source: HashMap<IpAddr, usize>,
    pairing: bool,
}

impl Slots {
    fn try_take_unauth(&mut self, ip: IpAddr, trusted: bool, lim: &Limits) -> bool {
        let per = self.per_source.get(&ip).copied().unwrap_or(0);
        if per >= lim.unauth_per_source {
            return false;
        }
        let cap = if trusted { lim.unauth_total } else { lim.unauth_total.saturating_sub(lim.trusted_reserved) };
        if self.unauth >= cap {
            return false;
        }
        self.unauth += 1;
        *self.per_source.entry(ip).or_insert(0) += 1;
        true
    }

    fn release_unauth(&mut self, ip: IpAddr) {
        self.unauth = self.unauth.saturating_sub(1);
        if let Some(n) = self.per_source.get_mut(&ip) {
            *n = n.saturating_sub(1);
            if *n == 0 {
                self.per_source.remove(&ip);
            }
        }
    }
}

/// 연결 단계.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Phase {
    /// 미인증 — 5초 시한, 미인증 한도 안.
    Unauthenticated,
    /// XX 를 마친 페어링 연결 — 페어링 전용 슬롯.
    Pairing,
    /// IK 성공 — 한도 밖, 수명 시한.
    Authenticated,
    Closed,
}

struct ConnState {
    phase: Phase,
    deadline: Instant,
    expired: bool,
}

struct ConnShared {
    /// 감시용 복제 핸들(시한이 지나면 `shutdown`).
    watch: TcpStream,
    state: Mutex<ConnState>,
}

struct Shared {
    gate: Arc<Gate>,
    limits: Limits,
    policy: LoopbackPolicy,
    slots: Mutex<Slots>,
    strikes: Mutex<StrikeTable>,
    conns: Mutex<Vec<Weak<ConnShared>>>,
    stats: Stats,
    #[cfg(feature = "test-loopback")]
    peer_map: Option<PeerMap>,
}

/// (`test-loopback` 빌드만) 시험이 수락한 연결의 출발 주소를 바꿔 보이게 하는 훅 — 루프백에서 온 연결을 공인·CGNAT·NAT64 등
/// 주소에서 온 것처럼 판정시켜 "응답 0바이트" 를 실제 연결로 확인한다(패킷은 루프백 밖으로 나가지 않는다).
#[cfg(feature = "test-loopback")]
pub type PeerMap = Arc<dyn Fn(IpAddr) -> IpAddr + Send + Sync>;

impl Shared {
    fn transition(&self, conn: &ConnShared, ip: IpAddr, to: Phase, deadline: Option<Instant>) -> bool {
        let mut st = lock(&conn.state);
        let from = st.phase;
        if from == Phase::Closed || from == to {
            return from == to;
        }
        {
            let mut slots = lock(&self.slots);
            if to == Phase::Pairing {
                if from != Phase::Unauthenticated || slots.pairing {
                    return false;
                }
                slots.pairing = true;
            }
            match from {
                Phase::Unauthenticated => slots.release_unauth(ip),
                Phase::Pairing => slots.pairing = false,
                Phase::Authenticated | Phase::Closed => {}
            }
        }
        st.phase = to;
        if let Some(d) = deadline {
            st.deadline = d;
        }
        true
    }

    fn reap(&self) {
        let now = Instant::now();
        lock(&self.conns).retain(|w| match w.upgrade() {
            None => false,
            Some(c) => {
                let mut st = lock(&c.state);
                if st.phase != Phase::Closed && !st.expired && now >= st.deadline {
                    st.expired = true;
                    let _ = c.watch.shutdown(Shutdown::Both);
                }
                true
            }
        });
    }

    fn shutdown_all(&self) {
        for c in lock(&self.conns).iter().filter_map(Weak::upgrade) {
            let _ = c.watch.shutdown(Shutdown::Both);
        }
    }

    fn open_unauth(&self) -> usize {
        lock(&self.slots).unauth
    }

    fn admit(self: &Arc<Self>, stream: TcpStream, peer: SocketAddr, local: SocketAddr, handler: &ConnHandler) {
        let now = self.gate.now_ms();
        #[allow(unused_mut)]
        let mut ip = addr::normalize(peer.ip());
        #[cfg(feature = "test-loopback")]
        if let Some(map) = &self.peer_map {
            ip = addr::normalize(map(ip));
        }
        if lock(&self.strikes).ignored(ip, now) {
            bump(&self.stats.ignored);
            return; // stream drop = 닫음
        }
        let range = match addr::pre_auth(ip, self.policy) {
            PreAuth::Pass(r) => r,
            PreAuth::Reject(_) => {
                bump(&self.stats.address);
                lock(&self.strikes).strike(ip, now, StrikeKind::Prefilter, &self.limits);
                return;
            }
        };
        let trusted = self.gate.is_trusted_source(ip);
        if !lock(&self.slots).try_take_unauth(ip, trusted, &self.limits) {
            bump(&self.stats.limit);
            return;
        }
        let deadline = Instant::now() + Duration::from_millis(self.limits.handshake_ms);
        let watch = match stream.try_clone() {
            Ok(w) => w,
            Err(_) => {
                lock(&self.slots).release_unauth(ip);
                return;
            }
        };
        let conn = Arc::new(ConnShared {
            watch,
            state: Mutex::new(ConnState { phase: Phase::Unauthenticated, deadline, expired: false }),
        });
        lock(&self.conns).push(Arc::downgrade(&conn));
        let hold = Hold { shared: Arc::clone(self), ip, conn };
        let peer = SocketAddr::new(ip, peer.port());
        let handler = Arc::clone(handler);
        // 실패하면 클로저와 함께 hold 가 버려져 슬롯이 풀린다.
        let _ = std::thread::Builder::new()
            .name("pcdeck-peer-conn".into())
            .spawn(move || run_conn(stream, peer, local, range, hold, &handler));
    }
}

/// 슬롯을 쥔 값 — 버려지면 단계를 `Closed` 로 바꿔 슬롯을 돌려준다.
struct Hold {
    shared: Arc<Shared>,
    ip: IpAddr,
    conn: Arc<ConnShared>,
}

impl Hold {
    /// 이 연결의 출발 주소에 실패 1회(§4.4 S-19 — 10회 넘으면 1분 무시, 단조 시계로 자동 해제).
    fn strike(&self, kind: StrikeKind) {
        let now = self.shared.gate.now_ms();
        lock(&self.shared.strikes).strike(self.ip, now, kind, &self.shared.limits);
    }
}

impl Drop for Hold {
    fn drop(&mut self) {
        self.shared.transition(&self.conn, self.ip, Phase::Closed, None);
    }
}

fn run_conn(mut stream: TcpStream, peer: SocketAddr, local: SocketAddr, range: Range, hold: Hold, handler: &ConnHandler) {
    let _ = stream.set_nodelay(true);
    let deadline = lock(&hold.conn.state).deadline;
    let stats = &hold.shared.stats;
    // 머리말 단계 실패(잘못된 머리말·머리말 전 시한 초과·EOF·머리말 판정 닫힘)도 주소별 실패로 센다(R5-T8b, T10 F-3) — 세지 않으면
    // 아무것도 보내지 않는 연결로 미인증 슬롯을 공짜로 붙잡을 수 있다(1분 무시가 끝내 걸리지 않는다).
    let header = match frame::read_header(&mut stream, deadline) {
        Ok(h) => h,
        Err(FrameError::BadHeader) => {
            bump(&stats.frame);
            hold.strike(StrikeKind::Prefilter);
            return;
        }
        Err(_) => {
            bump(&stats.timeout);
            hold.strike(StrikeKind::Prefilter);
            return;
        }
    };
    let gate = &hold.shared.gate;
    if !header_allowed(range, peer.ip(), header, &gate.snapshot(), gate.now_ms(), gate.wait_ms()) {
        if matches!(range, Range::Cgnat | Range::UniqueLocal) {
            bump(&stats.address);
        } else {
            bump(&stats.frame);
        }
        hold.strike(StrikeKind::Prefilter);
        return;
    }
    bump(&stats.handed_off);
    handler(IncomingConn { stream, peer, local, range, header, hold });
}

/// 처리기(T6)가 받는 연결. 버려지면 양방향 `shutdown` 후 닫고 슬롯을 돌려준다.
pub struct IncomingConn {
    stream: TcpStream,
    peer: SocketAddr,
    local: SocketAddr,
    range: Range,
    header: Header,
    hold: Hold,
}

impl IncomingConn {
    /// 상대 주소(정규화된 IP + 상대 포트).
    pub fn peer(&self) -> SocketAddr {
        self.peer
    }

    /// 이 연결을 받은 이 PC 의 주소(어느 어댑터 소켓인지).
    pub fn local(&self) -> SocketAddr {
        self.local
    }

    pub fn range(&self) -> Range {
        self.range
    }

    pub fn header(&self) -> Header {
        self.header
    }

    pub fn phase(&self) -> Phase {
        lock(&self.hold.conn.state).phase
    }

    /// 지금 단계의 시한(미인증 = 수락 + 5초).
    pub fn deadline(&self) -> Instant {
        lock(&self.hold.conn.state).deadline
    }

    pub fn stream(&mut self) -> &mut TcpStream {
        &mut self.stream
    }

    /// 지금 시한으로 Noise 메시지 하나를 읽는다.
    pub fn read_message(&mut self) -> Result<Vec<u8>, FrameError> {
        let d = self.deadline();
        frame::read_message(&mut self.stream, d)
    }

    /// 지금 시한으로 Noise 메시지 하나를 쓴다.
    pub fn write_message(&mut self, msg: &[u8]) -> Result<(), FrameError> {
        let d = self.deadline();
        frame::write_message(&mut self.stream, msg, d)
    }

    /// XX 를 마친 페어링 연결을 페어링 전용 슬롯으로 옮긴다(§4.4 S-19). 페어링 머리말·미인증 단계·유효한 대기·빈 슬롯일 때만.
    /// 시한 = 그 대기가 끝나는 시각(코드 유효 시간 안 — 최대 120초). 거짓이면 그대로(5초 시한 안에서 닫아야 함).
    pub fn promote_to_pairing(&mut self) -> bool {
        if self.header != Header::Pairing {
            return false;
        }
        let gate = &self.hold.shared.gate;
        let Some(wait) = gate.active_wait() else { return false };
        let left = gate.wait_ms().saturating_sub(gate.now_ms().saturating_sub(wait.started_ms));
        let deadline = Instant::now() + Duration::from_millis(left);
        self.hold.shared.transition(&self.hold.conn, self.hold.ip, Phase::Pairing, Some(deadline))
    }

    /// IK 성공 — 미인증 한도에서 빼고 수명 시한을 건다([`AUTH_LIFETIME`]·[`AUTH_LIFETIME_CONFIRM`]).
    pub fn mark_authenticated(&mut self, lifetime: Duration) -> bool {
        let deadline = Instant::now() + lifetime;
        self.hold.shared.transition(&self.hold.conn, self.hold.ip, Phase::Authenticated, Some(deadline))
    }

    /// 페어링·인증 단계의 시한을 지금부터 `lifetime` 으로 다시 잡는다(미인증 5초는 늘릴 수 없다).
    pub fn extend(&mut self, lifetime: Duration) -> bool {
        let mut st = lock(&self.hold.conn.state);
        if matches!(st.phase, Phase::Pairing | Phase::Authenticated) && !st.expired {
            st.deadline = Instant::now() + lifetime;
            true
        } else {
            false
        }
    }

    /// 거부하고 닫는다(아무 바이트도 보내지 않음). 핸드셰이크 실패·모르는 키는 주소별 실패로 센다(§4.4 S-19).
    pub fn reject(self, reason: RejectReason) {
        let sh = &self.hold.shared;
        match reason {
            RejectReason::Address => bump(&sh.stats.address),
            RejectReason::Frame => bump(&sh.stats.frame),
            RejectReason::Handshake | RejectReason::UnknownDevice => {
                bump(if reason == RejectReason::Handshake { &sh.stats.handshake } else { &sh.stats.unknown_device });
                self.hold.strike(StrikeKind::Handshake);
            }
        }
    }

    /// 머리말 뒤 첫 메시지 없이 끝난 연결(시한 초과·EOF·입출력 오류)을 닫는다 — 아무 바이트도 보내지 않고, 머리말 단계 실패와 같은
    /// 주소별 실패로 센다(R5-T8b, T10 F-3·F-4: 머리말 6바이트만 보내고 침묵해 슬롯을 5초씩 붙잡는 것도 공짜가 아니게).
    pub fn close_idle(self) {
        bump(&self.hold.shared.stats.timeout);
        self.hold.strike(StrikeKind::Prefilter);
    }
}

impl Drop for IncomingConn {
    fn drop(&mut self) {
        let _ = self.stream.shutdown(Shutdown::Both);
    }
}

/// 연결 처리기 — 연결마다 그 연결의 스레드에서 불린다.
pub type ConnHandler = Arc<dyn Fn(IncomingConn) + Send + Sync>;

/// 수신기 설정.
#[derive(Clone)]
pub struct ListenerConfig {
    pub limits: Limits,
    pub policy: LoopbackPolicy,
    #[cfg(feature = "test-loopback")]
    peer_map: Option<PeerMap>,
}

impl ListenerConfig {
    /// 이 빌드의 루프백 정책([`LoopbackPolicy::for_this_build`])으로.
    pub fn new(limits: Limits) -> ListenerConfig {
        ListenerConfig {
            limits,
            policy: LoopbackPolicy::for_this_build(),
            #[cfg(feature = "test-loopback")]
            peer_map: None,
        }
    }

    /// 정책을 바꾼다(시험이 기능 빌드에서도 운영 정책의 루프백 거부를 확인할 때 — 운영 빌드에는 허용 정책 값이 없다).
    pub fn with_policy(mut self, policy: LoopbackPolicy) -> ListenerConfig {
        self.policy = policy;
        self
    }

    /// (`test-loopback` 빌드만) 출발 주소 바꿔 보이기 훅([`PeerMap`]).
    #[cfg(feature = "test-loopback")]
    pub fn with_peer_map(mut self, map: PeerMap) -> ListenerConfig {
        self.peer_map = Some(map);
        self
    }
}

/// 돌고 있는 수신기(듣는 소켓들 + 수락 스레드 1개). 버려지면 멈추고 살아 있는 연결을 `shutdown` 한다.
pub struct PeerListener {
    port: u16,
    locals: Vec<SocketAddr>,
    shared: Arc<Shared>,
    stop: Arc<AtomicBool>,
    thread: Option<JoinHandle<()>>,
}

impl PeerListener {
    /// 듣는 소켓들(같은 번호 — `net::bind_plan` 결과)로 수신을 시작한다.
    pub fn start(
        listeners: Vec<TcpListener>,
        gate: Arc<Gate>,
        handler: ConnHandler,
        cfg: ListenerConfig,
    ) -> io::Result<PeerListener> {
        let mut locals = Vec::with_capacity(listeners.len());
        for l in &listeners {
            l.set_nonblocking(true)?;
            locals.push(l.local_addr()?);
        }
        let port = locals.first().map_or(0, SocketAddr::port);
        let shared = Arc::new(Shared {
            gate,
            limits: cfg.limits,
            policy: cfg.policy,
            slots: Mutex::new(Slots::default()),
            strikes: Mutex::new(StrikeTable::default()),
            conns: Mutex::new(Vec::new()),
            stats: Stats::default(),
            #[cfg(feature = "test-loopback")]
            peer_map: cfg.peer_map,
        });
        let stop = Arc::new(AtomicBool::new(false));
        let thread = {
            let shared = Arc::clone(&shared);
            let stop = Arc::clone(&stop);
            std::thread::Builder::new()
                .name("pcdeck-peer-accept".into())
                .spawn(move || accept_loop(listeners, &shared, &handler, &stop))?
        };
        Ok(PeerListener { port, locals, shared, stop, thread: Some(thread) })
    }

    /// 실제로 연 번호.
    pub fn port(&self) -> u16 {
        self.port
    }

    pub fn local_addrs(&self) -> &[SocketAddr] {
        &self.locals
    }

    /// 거부 집계를 꺼낸다(0 으로 되돌림).
    pub fn take_rejections(&self) -> RejectCounts {
        self.shared.stats.take()
    }

    /// 처리기에 넘긴 연결 수(누적).
    pub fn handed_off(&self) -> u64 {
        self.shared.stats.handed_off.load(Ordering::SeqCst)
    }

    /// 지금 미인증 슬롯을 쥔 연결 수.
    pub fn open_unauthenticated(&self) -> usize {
        self.shared.open_unauth()
    }

    /// 멈춘다(수락 스레드가 끝날 때까지 기다림).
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

impl Drop for PeerListener {
    fn drop(&mut self) {
        self.halt();
    }
}

fn accept_loop(listeners: Vec<TcpListener>, shared: &Arc<Shared>, handler: &ConnHandler, stop: &AtomicBool) {
    let raws: Vec<RawSocket> = listeners.iter().map(AsRawSocket::as_raw_socket).collect();
    let poll_ms = shared.limits.poll_ms;
    while !stop.load(Ordering::SeqCst) {
        shared.reap();
        let ready = match sock::poll_readable(&raws, poll_ms) {
            Ok(r) => r,
            Err(_) => {
                std::thread::sleep(Duration::from_millis(u64::from(poll_ms)));
                continue;
            }
        };
        for i in ready {
            loop {
                match listeners[i].accept() {
                    Ok((s, peer)) => {
                        let local = s.local_addr().unwrap_or(raw_local(&listeners[i]));
                        if s.set_nonblocking(false).is_err() {
                            continue;
                        }
                        shared.admit(s, peer, local, handler);
                    }
                    Err(e) if e.kind() == io::ErrorKind::WouldBlock => break,
                    Err(_) => {
                        // 수락 전에 끊긴 연결 등 — 바쁜 돌기를 막고 다음 차례에.
                        std::thread::sleep(Duration::from_millis(10));
                        break;
                    }
                }
            }
        }
    }
    shared.shutdown_all();
    // listeners 는 여기서 닫힌다.
}

fn raw_local(l: &TcpListener) -> SocketAddr {
    l.local_addr().unwrap_or_else(|_| SocketAddr::from(([0, 0, 0, 0], 0)))
}

// ---- 거는 쪽 ----

/// 거는 연결 실패.
#[derive(Debug)]
pub enum DialError {
    /// 대상이 허용 범위 밖(§4.2 "걸 때도 같은 표" — 03 `ADDRESS_NOT_ALLOWED`).
    AddressNotAllowed,
    Io(io::Error),
    Frame(FrameError),
}

impl std::fmt::Display for DialError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            DialError::AddressNotAllowed => write!(f, "connecting to this address is not allowed"),
            DialError::Io(e) => write!(f, "{e}"),
            DialError::Frame(e) => write!(f, "{e}"),
        }
    }
}

impl std::error::Error for DialError {}

/// 연결을 걸고 머리말을 보낸다. `local` 이 있으면 그 어댑터 주소에서 낸다(없으면 std 소켓 그대로 — §4.1 "거는 쪽은 Rust 표준
/// 라이브러리 소켓"). 이름 해석은 호출자(T6) — 해석한 주소가 여럿이면 [`addr::dial_allowed`] 로 모두 확인한 뒤 하나씩 부른다.
pub fn dial(
    remote: SocketAddr,
    local: Option<IpAddr>,
    header: Header,
    timeout: Duration,
    policy: LoopbackPolicy,
) -> Result<TcpStream, DialError> {
    if !addr::dial_allowed(&[remote.ip()], policy) {
        return Err(DialError::AddressNotAllowed);
    }
    let started = Instant::now();
    let mut s = match local {
        Some(l) => sock::connect_from(l, remote, timeout).map_err(DialError::Io)?,
        None => {
            sock::check_target(remote.ip()).map_err(DialError::Io)?;
            TcpStream::connect_timeout(&remote, timeout).map_err(DialError::Io)?
        }
    };
    let _ = s.set_nodelay(true);
    frame::write_header(&mut s, header, started + timeout).map_err(DialError::Frame)?;
    Ok(s)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn lim() -> Limits {
        Limits::PRODUCTION
    }

    #[test]
    fn slot_reservation_for_trusted() {
        let mut s = Slots::default();
        let a: IpAddr = [192, 168, 0, 10].into();
        let b: IpAddr = [192, 168, 0, 11].into();
        let t: IpAddr = [192, 168, 0, 50].into();
        assert!(s.try_take_unauth(a, false, &lim()));
        assert!(s.try_take_unauth(a, false, &lim()));
        assert!(!s.try_take_unauth(a, false, &lim()), "같은 주소 2개까지");
        assert!(s.try_take_unauth(b, false, &lim()));
        assert!(!s.try_take_unauth(b, false, &lim()), "그 밖의 주소는 3개까지(1개 예약)");
        assert!(s.try_take_unauth(t, true, &lim()), "신뢰 기기 마지막 주소는 예약 슬롯으로");
        assert!(!s.try_take_unauth(t, true, &lim()), "전체 4");
        s.release_unauth(a);
        assert!(!s.try_take_unauth(b, false, &lim()), "전체 3 이면 신뢰 주소가 아닌 연결은 받지 않음(1칸은 늘 비워 둠)");
        s.release_unauth(t);
        assert!(s.try_take_unauth(b, false, &lim()));
    }

    #[test]
    fn strikes_expire() {
        let mut t = StrikeTable::default();
        let ip: IpAddr = [10, 0, 0, 1].into();
        for i in 0..10 {
            t.strike(ip, 1000 + i, StrikeKind::Handshake, &lim());
        }
        assert!(!t.ignored(ip, 1010), "10회까지는 무시하지 않음");
        t.strike(ip, 1010, StrikeKind::Handshake, &lim());
        assert!(t.ignored(ip, 1011), "11회째(10 초과) — 무시");
        assert!(t.ignored(ip, 1010 + 59_999));
        assert!(!t.ignored(ip, 1010 + 60_000), "1분 뒤 시간 만료로 풀림(래치 아님)");
        // 창이 지난 뒤의 실패는 새 창에서 센다.
        let ip2: IpAddr = [10, 0, 0, 2].into();
        for i in 0..10 {
            t.strike(ip2, i * 7_000, StrikeKind::Prefilter, &lim());
        }
        t.strike(ip2, 70_000, StrikeKind::Prefilter, &lim());
        assert!(!t.ignored(ip2, 70_001), "1분 창 밖으로 흩어진 실패는 넘지 않음");
    }
}
