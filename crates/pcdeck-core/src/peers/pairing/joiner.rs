//! 페어링 조이너 흐름 (R5-T6 — PAIRING-SPEC v0.2.3 §5.1·§5.3·§6.1·§6.2 P1~P5·§6.8 C-1·C-2, CTO 결정 N-05·N-06·N-07).
//!
//! - **P1 발견** [`discover`]: `PAIR_QUERY` 를 물리 LAN 주소에 bind 한 소켓으로 방송(2초 × 3회, T5 `discover::pair_query`). 목적지
//!   포트 = 기본 포트와 +1 재시도 번호 전부(호스트가 다음 번호를 잡았어도 찾게 — 질의 32바이트 × 10 포트). **N-07**: 질의 창
//!   안에서 같은 대기 꼬리표가 둘 이상의 주소에서 오면 그 항목은 고를 수 없다([`Candidate::selectable`] = 거짓 + 흉내 경고 문구).
//!   [주소 직접 입력](§5.3)은 해석한 주소 **모두** 허용 범위여야 한다.
//! - **P2 채널** [`join`]: 첫 사용이면 키 생성 → `pairing_attempts(role=joiner)` → 걸기(머리말 `P`) → XX 개시자. 페이로드는
//!   XX 1 = 비어 있음, XX 3 = `{"proto":1}`(N-06 — 이름은 `hello` 에서만). **XX 2 를 기다리는 시한 5초**(N-05).
//! - **P3 코드** [`enter_code`]: 6자리 입력. **최근 120초 안에 소모된 코드 값이면 실행을 시작하지 않는다**(§6.8 C-1 — 프로세스
//!   하나의 `FailedCodes` 집합, 바이트 0 송신). 실행이 끝나면 T3 `JoinerRun::finish(committed)` 가 표식을 기록한다(코드 소모).
//!   실패 문구 = [`JOINER_FAIL_TEXT`](§6.2 P3 — 어느 쪽이 틀렸는지 구분하지 않음, 같은 코드 재입력 안내 없음).
//! - **P4 승인**: `hello` 교환 → 승인 창(세션 확인 값·두 지문) → 이 PC 의 [연결] = `approve{perm_granted}` → 호스트 `commit` 대기.
//!   60초.
//! - **P5 저장**: `commit` 을 받으면 T4 `record_pairing_success(Joiner)` = **`pending`**(§4.6 O-4)·카운터 0 → `ack` → `done`. 호스트가
//!   `abort{INTERNAL}` 이면 방금 행을 `revoked`(행 유지). 저장 뒤 바로 상태 요청을 한 번 건다 — 첫 IK 요청 성공 = `trusted`, 1분 안에
//!   못 하면 `revoked` + "연결이 확인되지 않았습니다"(poll).

use std::net::{IpAddr, SocketAddr, TcpStream};
use std::sync::mpsc::RecvTimeoutError;
use std::sync::{Arc, Condvar, Mutex, MutexGuard};
use std::time::{Duration, Instant};

use super::passkey::{JoinerRun, PkError, RunStatus};
use super::{ApprovalInfo, Decision, approval_info, decode_hello, my_hello, parse_code, recv, send, send_quiet, spawn_reader};
use crate::peers::addr::{self, Header, LoopbackPolicy, PreAuth, Range};
use crate::peers::crypto::noise::{HandshakeState, PROLOGUE_PAIR, Pattern, Role, Transport};
use crate::peers::discover::{self, PairCandidate, Sender};
use crate::peers::handler::Notice;
use crate::peers::net::{self, frame, tcp};
use crate::peers::poll::split_host_port;
use crate::peers::store::{self, PairedPeer, PendingDecision};

use crate::peers::types::{PairingResult, PairingRole, Transport as PeerTransport};
use crate::peers::wire::{self, PairCode, PairMsg};
use crate::peers::{APPROVAL_MS, JOINER_XX2_MS, Permission, PeerCore, PeerError, lock};

/// 조이너 실패 문구(§6.2 P3 — S-01·S-04, 03 정정 P-23).
/// 한국어(시험 호환) — 원본 = 문구 표 `resp_peers.rs`, 응답은 지금 언어.
pub const JOINER_FAIL_TEXT: &str = crate::i18n::table::resp_peers::JOINER_FAIL.ko;
/// 같은 꼬리표 두 주소(N-07, 한국어).
pub const DUPLICATE_TAG_TEXT: &str = crate::i18n::table::resp_peers::DUPLICATE_TAG.ko;
/// 목록이 비었을 때(03 IF-04 + 방화벽·AP 격리 한 줄, 한국어).
pub const EMPTY_LIST_TEXT: &str = crate::i18n::table::resp_peers::EMPTY_LIST.ko;
/// 코드 입력을 기다리는 시한(호스트 코드 수명과 같다).
pub const CODE_WAIT_MS: u64 = 120_000;

/// 찾은 대기 중인 호스트(화면 계약). `selectable` 이 거짓이면 고를 수 없다(N-07).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Candidate {
    pub addr: SocketAddr,
    pub tag: String,
    pub selectable: bool,
}

/// 조이너 단계(화면 계약 — `pairing.status.phase`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum JoinerPhase {
    Connecting,
    /// XX 를 마쳤다 — 코드 입력을 기다림.
    NeedCode,
    Checking,
    Approval,
    /// [연결]을 눌렀다 — 상대의 [연결]을 기다림.
    WaitingPeer,
    Done,
    Failed,
}

impl JoinerPhase {
    pub const fn as_str(self) -> &'static str {
        match self {
            JoinerPhase::Connecting => "connecting",
            JoinerPhase::NeedCode => "need_code",
            JoinerPhase::Checking => "checking",
            JoinerPhase::Approval => "approval",
            JoinerPhase::WaitingPeer => "waiting_peer",
            JoinerPhase::Done => "done",
            JoinerPhase::Failed => "failed",
        }
    }

    fn terminal(self) -> bool {
        matches!(self, JoinerPhase::Done | JoinerPhase::Failed)
    }
}

/// 실패 이유(화면 문구를 고르는 값 — 코드 단계 실패는 하나로 묶는다, §13).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum JoinFail {
    /// 걸기·XX 실패(대기 중이 아님·응답 없음·5초).
    Unreachable,
    /// 코드 확인 실패(어느 쪽이 틀렸는지 구분 없음) — [`JOINER_FAIL_TEXT`].
    Code,
    /// 승인 단계에서 거절·시간 초과·끊김.
    NotApproved,
    /// 호스트 저장 실패(`abort{INTERNAL}`).
    HostSaveFailed,
    Cancelled,
    Internal,
}

impl JoinFail {
    pub const fn as_str(self) -> &'static str {
        match self {
            JoinFail::Unreachable => "unreachable",
            JoinFail::Code => "code",
            JoinFail::NotApproved => "not_approved",
            JoinFail::HostSaveFailed => "host_save_failed",
            JoinFail::Cancelled => "cancelled",
            JoinFail::Internal => "internal",
        }
    }

    /// 실패 문구 — 지금 언어(응답 `fail_text`).
    pub fn text(self) -> &'static str {
        crate::i18n::tr_static(self.text_key())
    }

    /// 실패 문구 키(문구 표 `resp_peers.rs`).
    pub const fn text_key(self) -> &'static str {
        match self {
            JoinFail::Code => crate::i18n::table::resp_peers::JOINER_FAIL.key,
            JoinFail::Unreachable => "peers.join.unreachable",
            JoinFail::NotApproved => "peers.join.not_approved",
            JoinFail::HostSaveFailed => "peers.join.host_save_failed",
            JoinFail::Cancelled => "peers.join.cancelled",
            JoinFail::Internal => "peers.join.internal",
        }
    }
}

pub(crate) struct JSession {
    id: u64,
    attempt_id: i64,
    peer: SocketAddr,
    manual: Option<String>,
    range: Range,
    phase: JoinerPhase,
    code: Option<super::host::SecretCode>,
    decision: Option<Decision>,
    info: Option<ApprovalInfo>,
    stream: Option<TcpStream>,
    cancel: bool,
    fail: Option<JoinFail>,
    device_id: Option<String>,
}

/// 조이너 상태 칸(코어에 하나).
#[derive(Default)]
pub struct JoinerCell {
    state: Mutex<Option<JSession>>,
    cv: Condvar,
    seq: Mutex<u64>,
}

impl JoinerCell {
    fn lock(&self) -> MutexGuard<'_, Option<JSession>> {
        self.state.lock().unwrap_or_else(|e| e.into_inner())
    }
}

/// 화면용 상태(코드 없음).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct JoinerStatus {
    pub phase: &'static str,
    pub peer: Option<String>,
    pub approval: Option<ApprovalInfo>,
    pub fail: Option<JoinFail>,
    pub device_id: Option<String>,
    pub shared_address_warning: bool,
}

pub fn status(core: &PeerCore) -> JoinerStatus {
    let g = core.joiner.lock();
    match g.as_ref() {
        None => JoinerStatus {
            phase: "idle",
            peer: None,
            approval: None,
            fail: None,
            device_id: None,
            shared_address_warning: false,
        },
        Some(s) => JoinerStatus {
            phase: s.phase.as_str(),
            peer: Some(s.manual.clone().unwrap_or_else(|| s.peer.to_string())),
            approval: s.info.clone(),
            fail: s.fail,
            device_id: s.device_id.clone(),
            shared_address_warning: matches!(s.range, Range::Cgnat | Range::UniqueLocal),
        },
    }
}

/// P1 — 대기 중인 호스트 찾기(N-07 같은 꼬리표 중복 처리 포함).
pub fn discover(core: &PeerCore) -> Result<Vec<Candidate>, PeerError> {
    let mut by_src: Vec<(std::net::Ipv4Addr, Vec<SocketAddr>)> = Vec::new();
    for port in net::port_candidates(net::DEFAULT_PEER_PORT) {
        for (src, dst) in core.env.broadcast_targets(port) {
            match by_src.iter_mut().find(|(s, _)| *s == src) {
                Some((_, v)) => v.extend(dst),
                None => by_src.push((src, dst)),
            }
        }
    }
    let senders: Vec<Sender> = by_src.into_iter().filter_map(|(src, dst)| Sender::open(src, dst).ok()).collect();
    if senders.is_empty() {
        return Ok(Vec::new());
    }
    let found = discover::pair_query(&senders, core.cfg.query_timing, LoopbackPolicy::for_this_build())
        .map_err(|_| PeerError::Unreachable)?;
    Ok(mark_duplicates(&found))
}

/// N-07: 같은 꼬리표가 둘 이상의 **주소**에서 왔으면 그 항목들은 고를 수 없다(같은 주소의 다른 포트는 같은 PC).
pub fn mark_duplicates(found: &[PairCandidate]) -> Vec<Candidate> {
    found
        .iter()
        .map(|c| {
            let dup = found.iter().any(|o| o.tag == c.tag && o.addr != c.addr);
            Candidate { addr: SocketAddr::new(c.addr, c.port), tag: c.tag.as_str().to_owned(), selectable: !dup }
        })
        .collect()
}

/// 걸 대상.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum JoinTarget {
    /// 발견 목록에서 고른 항목.
    Candidate(SocketAddr),
    /// [주소 직접 입력] — `이름` 또는 `IP`, 선택적 `:포트`.
    Manual(String),
}

/// P2 시작 — 걸기·XX 는 배경 스레드. 진행 상황은 [`status`].
pub fn join(core: &PeerCore, target: JoinTarget) -> Result<JoinerStatus, PeerError> {
    core.ensure_key()?;
    {
        let g = core.joiner.lock();
        if g.as_ref().is_some_and(|s| !s.phase.terminal()) {
            return Err(PeerError::WrongState("peers.err.joiner_busy"));
        }
    }
    let policy = LoopbackPolicy::for_this_build();
    let (addrs, manual) = match &target {
        JoinTarget::Candidate(a) => (vec![*a], None),
        JoinTarget::Manual(text) => {
            let t = text.trim();
            if t.is_empty() || t.len() > 253 {
                return Err(PeerError::Invalid("peers.err.enter_address"));
            }
            let (host, port) = split_host_port(t);
            let port = port.unwrap_or(net::DEFAULT_PEER_PORT);
            let addrs = match host.parse::<IpAddr>() {
                Ok(ip) => vec![SocketAddr::new(ip, port)],
                Err(_) => core.env.resolve(host, port).map_err(|_| PeerError::Unreachable)?,
            };
            (addrs, Some(t.to_owned()))
        }
    };
    let ips: Vec<IpAddr> = addrs.iter().map(SocketAddr::ip).collect();
    if !addr::dial_allowed(&ips, policy) {
        return Err(PeerError::AddressNotAllowed);
    }
    let peer = addrs[0];
    let range = match addr::pre_auth(peer.ip(), policy) {
        PreAuth::Pass(r) => r,
        PreAuth::Reject(_) => return Err(PeerError::AddressNotAllowed),
    };
    let wall = core.wall_ms();
    let ip_s = addr::normalize(peer.ip()).to_string();
    let attempt_id = core
        .with_db(|db| store::start_attempt(db.conn(), PairingRole::Joiner, wall, wall + 120_000, Some(&ip_s)))
        .map_err(|_| PeerError::Internal("db"))?;
    if manual.is_some() {
        // TD-2 ②: [주소 직접 입력]으로 시작한 시도의 상대 주소(받는 쪽 문 — Tailscale 대역).
        core.gate.set_manual_pairing_peers(ips.clone());
    }
    let id = {
        let mut seq = core.joiner.seq.lock().unwrap_or_else(|e| e.into_inner());
        *seq += 1;
        *seq
    };
    {
        let mut g = core.joiner.lock();
        *g = Some(JSession {
            id,
            attempt_id,
            peer,
            manual,
            range,
            phase: JoinerPhase::Connecting,
            code: None,
            decision: None,
            info: None,
            stream: None,
            cancel: false,
            fail: None,
            device_id: None,
        });
    }
    let Some(me) = core.arc() else { return Err(PeerError::WrongState("peers.err.stopping")) };
    let spawned = std::thread::Builder::new().name("pcdeck-pair-join".into()).spawn(move || run(&me, id, addrs));
    if spawned.is_err() {
        finish(core, id, Err(JoinFail::Internal), None);
        return Err(PeerError::Internal("thread"));
    }
    Ok(status(core))
}

/// P3 — 코드 입력. 최근 120초 안에 소모된 값이면 **시작하지 않는다**(C-1). 실행은 배경 스레드가 한다.
pub fn enter_code(core: &PeerCore, code_text: &str) -> Result<(), PeerError> {
    let code = parse_code(code_text).ok_or(PeerError::Invalid("peers.enter_six_digits"))?;
    let blocked = lock(&core.failed_codes).is_blocked(code, core.instant()).map_err(|_| PeerError::Internal("hmac"))?;
    if blocked {
        return Err(PeerError::CodeRecentlyFailed);
    }
    let mut g = core.joiner.lock();
    let s = g.as_mut().ok_or(PeerError::NotFound)?;
    if s.phase != JoinerPhase::NeedCode || s.code.is_some() {
        return Err(PeerError::WrongState("peers.err.not_code_step"));
    }
    s.code = Some(super::host::SecretCode::from_value(code));
    core.joiner.cv.notify_all();
    Ok(())
}

/// 승인 창에서의 결정(이 PC 사용자).
pub fn decide(core: &PeerCore, d: Decision) -> Result<(), PeerError> {
    let mut g = core.joiner.lock();
    let s = g.as_mut().ok_or(PeerError::NotFound)?;
    if s.phase != JoinerPhase::Approval {
        return Err(PeerError::WrongState("peers.err.no_approval"));
    }
    s.decision = Some(d);
    core.joiner.cv.notify_all();
    Ok(())
}

/// [취소].
pub fn cancel(core: &PeerCore) -> Result<(), PeerError> {
    let mut g = core.joiner.lock();
    let s = g.as_mut().ok_or(PeerError::NotFound)?;
    if s.phase.terminal() {
        *g = None;
        return Ok(());
    }
    s.cancel = true;
    if let Some(st) = &s.stream {
        let _ = st.shutdown(std::net::Shutdown::Both);
    }
    core.joiner.cv.notify_all();
    Ok(())
}

pub(crate) fn shutdown(core: &PeerCore) {
    let mut g = core.joiner.lock();
    if let Some(s) = g.as_mut() {
        s.cancel = true;
        if let Some(st) = &s.stream {
            let _ = st.shutdown(std::net::Shutdown::Both);
        }
    }
    core.joiner.cv.notify_all();
}

fn update(core: &PeerCore, id: u64, f: impl FnOnce(&mut JSession)) -> bool {
    let mut g = core.joiner.lock();
    match g.as_mut().filter(|s| s.id == id) {
        Some(s) => {
            f(s);
            core.joiner.cv.notify_all();
            true
        }
        None => false,
    }
}

fn cancelled(core: &PeerCore, id: u64) -> bool {
    core.is_stopping() || core.joiner.lock().as_ref().is_none_or(|s| s.id != id || s.cancel)
}

/// 끝 — 단계·시도 결과 기록.
fn finish(core: &PeerCore, id: u64, r: Result<String, JoinFail>, attempt_result: Option<PairingResult>) {
    let mut attempt = None;
    update(core, id, |s| {
        s.stream = None;
        s.code = None;
        attempt = Some(s.attempt_id);
        match &r {
            Ok(dev) => {
                s.phase = JoinerPhase::Done;
                s.device_id = Some(dev.clone());
            }
            Err(f) => {
                s.phase = JoinerPhase::Failed;
                s.fail = Some(*f);
            }
        }
    });
    core.gate.set_manual_pairing_peers(Vec::new());
    if let (Some(a), Some(res)) = (attempt, attempt_result) {
        let wall = core.wall_ms();
        core.with_db(|db| {
            let _ = store::finish_attempt(db.conn(), a, res, wall);
        });
    }
}

fn run(core: &Arc<PeerCore>, id: u64, addrs: Vec<SocketAddr>) {
    let r = run_inner(core, id, &addrs);
    match r {
        Ok(device_id) => {
            finish(core, id, Ok(device_id.clone()), None);
            core.notify(Notice::Paired, Some(&device_id));
            core.refresh();
            // 첫 IK 요청 = 확인(§4.6 — pending → trusted).
            crate::peers::poll::kick(core, &device_id);
        }
        Err((fail, res)) => finish(core, id, Err(fail), res),
    }
}

type JoinErr = (JoinFail, Option<PairingResult>);

fn run_inner(core: &PeerCore, id: u64, addrs: &[SocketAddr]) -> Result<String, JoinErr> {
    let unreachable: JoinErr = (JoinFail::Unreachable, Some(PairingResult::Cancelled));
    let key = core.load_key().map_err(|_| (JoinFail::Internal, Some(PairingResult::Cancelled)))?;
    let policy = LoopbackPolicy::for_this_build();
    let timeout = if core.joiner.lock().as_ref().is_some_and(|s| s.manual.is_some()) {
        core.cfg.dial_manual
    } else {
        core.cfg.dial_lan
    };
    let mut stream = None;
    for a in addrs {
        if let Ok(s) = tcp::dial(*a, core.env.dial_source(a.ip()), Header::Pairing, timeout, policy) {
            stream = Some((s, *a));
            break;
        }
    }
    let (mut s, at) = stream.ok_or(unreachable)?;
    update(core, id, |js| {
        js.peer = at;
        js.stream = s.try_clone().ok();
    });
    if cancelled(core, id) {
        return Err((JoinFail::Cancelled, Some(PairingResult::Cancelled)));
    }
    // P2 — XX 개시자. XX 2 를 기다리는 시한 5초(N-05).
    let xx_deadline = Instant::now() + Duration::from_millis(JOINER_XX2_MS);
    let mut hs = HandshakeState::new(Pattern::Xx, Role::Initiator, PROLOGUE_PAIR, key.pair(), None).map_err(|_| unreachable)?;
    let m1 = hs.write_message(&[]).map_err(|_| unreachable)?;
    frame::write_message(&mut s, &m1, xx_deadline).map_err(|_| unreachable)?;
    let m2 = frame::read_message(&mut s, xx_deadline).map_err(|_| unreachable)?;
    let p2 = hs.read_message(&m2).map_err(|_| unreachable)?;
    if !wire::is_proto_payload(&p2) {
        return Err(unreachable);
    }
    let m3 = hs.write_message(wire::PROTO_PAYLOAD).map_err(|_| unreachable)?;
    frame::write_message(&mut s, &m3, xx_deadline).map_err(|_| unreachable)?;
    let mut tr = hs.into_transport().map_err(|_| unreachable)?;
    drop(key);
    let h_hash = *tr.handshake_hash();
    let peer_pk = *tr.remote_static();
    update(core, id, |js| js.phase = JoinerPhase::NeedCode);
    // P3 — 코드 입력을 기다린다.
    let code = wait_code(core, id).ok_or((JoinFail::Cancelled, Some(PairingResult::Cancelled)))?;
    let started = {
        let mut fc = lock(&core.failed_codes);
        JoinerRun::start(code, &h_hash, &mut fc, core.instant())
    };
    let (mut run, first) = match started {
        Ok(x) => x,
        // C-1: 같은 값 — 실행 시작 안 함(바이트 0).
        Err(PkError::CodeRecentlyFailed) => return Err((JoinFail::Code, None)),
        Err(_) => return Err((JoinFail::Internal, None)),
    };
    update(core, id, |js| js.phase = JoinerPhase::Checking);
    let end = drive(core, id, &mut s, &mut tr, &mut run, &first, &h_hash, &peer_pk, at);
    let committed = end.as_ref().is_ok() || matches!(end, Err((JoinFail::HostSaveFailed, _)));
    {
        let mut fc = lock(&core.failed_codes);
        let _ = run.finish(committed, &mut fc, core.instant());
    }
    end
}

fn wait_code(core: &PeerCore, id: u64) -> Option<u32> {
    let deadline = core.mono_ms() + CODE_WAIT_MS;
    let mut g = core.joiner.lock();
    loop {
        match g.as_mut().filter(|s| s.id == id) {
            None => return None,
            Some(s) if s.cancel => return None,
            Some(s) => {
                if let Some(c) = s.code.take() {
                    return Some(c.value());
                }
            }
        }
        if core.is_stopping() || core.mono_ms() >= deadline {
            return None;
        }
        g = core.joiner.cv.wait_timeout(g, Duration::from_millis(100)).map(|(g, _)| g).unwrap_or_else(|e| e.into_inner().0);
    }
}

#[allow(clippy::too_many_arguments)]
fn drive(
    core: &PeerCore,
    id: u64,
    s: &mut TcpStream,
    tr: &mut Transport,
    run: &mut JoinerRun,
    first: &[u8],
    h_hash: &[u8; 32],
    peer_pk: &[u8; 32],
    at: SocketAddr,
) -> Result<String, JoinErr> {
    let code_fail: JoinErr = (JoinFail::Code, Some(PairingResult::WrongCode));
    let deadline = Instant::now() + Duration::from_millis(CODE_WAIT_MS);
    send(s, tr, first, deadline).map_err(|_| code_fail)?;
    // P3 — 20라운드.
    loop {
        let pt = match recv(s, tr, deadline) {
            Ok(p) => p,
            Err(_) => {
                let _ = run.abort();
                return Err(code_fail);
            }
        };
        let out = {
            let mut fc = lock(&core.failed_codes);
            run.on_message(&pt, &mut fc, core.instant())
        };
        if let Some(m) = &out.send
            && send(s, tr, m, deadline).is_err()
        {
            return Err(code_fail);
        }
        match out.status {
            RunStatus::Continue => {}
            RunStatus::Verified => break,
            RunStatus::Failed(_) => return Err(code_fail),
        }
    }
    // P4 — hello(J→H 다음 H→J).
    let not_approved: JoinErr = (JoinFail::NotApproved, Some(PairingResult::Rejected));
    let deadline = Instant::now() + Duration::from_millis(APPROVAL_MS + 5_000);
    send(s, tr, &my_hello(core), deadline).map_err(|_| not_approved)?;
    let pt = recv(s, tr, deadline).map_err(|_| not_approved)?;
    let (name, ver) = decode_hello(&pt).ok_or(not_approved)?;
    let range = core.joiner.lock().as_ref().map_or(Range::Private, |js| js.range);
    let info = approval_info(core, h_hash, peer_pk, &name, &ver, range).map_err(|_| not_approved)?;
    let approval_deadline = info.deadline_ms;
    update(core, id, |js| {
        js.info = Some(info);
        js.phase = JoinerPhase::Approval;
    });
    let rx = spawn_reader(s, deadline).ok_or(not_approved)?;
    let mut sent_perm: Option<Permission> = None;
    let host_perm = loop {
        if cancelled(core, id) {
            send_quiet(s, tr, &PairMsg::Reject { code: PairCode::LocalRefused });
            return Err(not_approved);
        }
        match rx.recv_timeout(Duration::from_millis(50)) {
            Ok(Ok(ct)) => match tr.decrypt(&ct).ok().and_then(|p| PairMsg::decode(&p)) {
                Some(PairMsg::Commit { perm }) if sent_perm.is_some() => break perm,
                _ => return Err(not_approved),
            },
            Ok(Err(_)) | Err(RecvTimeoutError::Disconnected) => return Err(not_approved),
            Err(RecvTimeoutError::Timeout) => {}
        }
        if sent_perm.is_none() {
            let d = core.joiner.lock().as_ref().filter(|js| js.id == id).and_then(|js| js.decision);
            match d {
                Some(Decision::Reject) => {
                    send_quiet(s, tr, &PairMsg::Reject { code: PairCode::LocalRefused });
                    return Err(not_approved);
                }
                Some(Decision::Approve(p)) => {
                    send(s, tr, &PairMsg::Approve { perm: p }.encode(), deadline).map_err(|_| not_approved)?;
                    sent_perm = Some(p);
                    update(core, id, |js| js.phase = JoinerPhase::WaitingPeer);
                }
                None => {}
            }
        }
        if core.mono_ms() >= approval_deadline {
            send_quiet(s, tr, &PairMsg::Reject { code: PairCode::Timeout });
            return Err(not_approved);
        }
    };
    let Some(my_perm) = sent_perm else { return Err(not_approved) };
    // P5 — commit 받음 → 저장(pending, 카운터 0) → ack → done.
    let (manual, attempt_id) = {
        let g = core.joiner.lock();
        g.as_ref().map_or((None, 0), |js| (js.manual.clone(), js.attempt_id))
    };
    let shared = matches!(range, Range::Cgnat | Range::UniqueLocal);
    let last = at.to_string();
    let peer = PairedPeer {
        public_key: *peer_pk,
        display_name: &name,
        app_version: Some(&ver),
        transport: if manual.is_some() || shared { PeerTransport::ManualAddress } else { PeerTransport::Lan },
        manual_address: manual.as_deref().or(shared.then_some(last.as_str())),
        last_address: Some(last.as_str()),
        perm_peer_to_me: my_perm,
        perm_me_to_peer: host_perm,
    };
    let wall = core.wall_ms();
    let saved = core.with_db(|db| store::record_pairing_success(db.conn_mut(), PairingRole::Joiner, Some(attempt_id), &peer, wall));
    let device_id = match saved {
        Ok(sv) => sv.device_id,
        Err(_) => {
            send_quiet(s, tr, &PairMsg::Abort { code: PairCode::Internal });
            return Err((JoinFail::Internal, Some(PairingResult::Cancelled)));
        }
    };
    if send(s, tr, &PairMsg::Ack.encode(), deadline).is_err() {
        // ack 를 못 보냄 — 호스트는 저장하지 않는다. pending 확인이 1분 뒤 정리한다.
        return Ok(device_id);
    }
    match recv(s, tr, Instant::now() + Duration::from_secs(5)).ok().and_then(|p| PairMsg::decode(&p)) {
        Some(PairMsg::Abort { .. }) => {
            // 호스트 저장 실패 → 방금 행을 revoked(행 유지 — §6.2 P5).
            let wall = core.wall_ms();
            core.with_db(|db| {
                let _ = store::apply_pending_decision(db.conn(), &device_id, PendingDecision::BecomeRevoked, wall);
            });
            Err((JoinFail::HostSaveFailed, None))
        }
        // done·끊김 — "확인 중"(pending) 으로 두고 첫 상태 요청이 확정한다.
        _ => Ok(device_id),
    }
}
