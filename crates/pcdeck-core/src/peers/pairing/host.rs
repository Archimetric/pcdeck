//! 페어링 호스트 흐름 (R5-T6 — PAIRING-SPEC v0.2.3 §6.1·§6.2 P0·P0a·P2~P5·P3a·§6.8 C-2, CTO 결정 N-05·N-06).
//!
//! 단계(§6.2):
//! - **P0 대기** [`start_host`]: 첫 사용이면 기기 키를 만든다(§3.1 P-1). 코드 `C`(거절 표집)·대기 꼬리표 생성, 120초(단조 시계 —
//!   T5 `Gate` 의 대기), `pairing_attempts(role=host, pending)`, 소켓 조건 재평가. "Tailscale 주소로 받기"(기본 꺼짐, 그 대기 1회).
//! - **P2 채널** [`serve`]: XX 응답자(T5 가 건 5초 안에 3메시지 — 넘으면 감시가 끊음). XX 2 페이로드 `{"proto":1}` 고정·XX 3 도
//!   `{"proto":1}` 만(N-06 — 인증 전 이름 없음). 끝나면 **페어링 전용 슬롯**으로 옮긴다(`promote_to_pairing` — 진행 중 1건, 다른
//!   조이너는 닫힘). 호스트 알림은 "다른 PC(<출발 주소>)"(N-06).
//! - **P3 코드 확인**: T3 `HostRun` 20라운드. 실행이 끝나면 처리는 **T3 `finish(committed)` 의 `Settlement` 만**으로 정한다(C-2 표 —
//!   첫 `n` 공개 전 = 소모·계수 0 / 공개 뒤 ~ `commit` 전 = 소모 + 틀린 횟수 +1 + 경고 / `commit` 뒤 = 소모만).
//!   틀린 횟수 5 → 잠금 10분(단조 시계 — `locked_until_ms` 열은 기록용), 코드 표시 중단, 대기 멈춤.
//! - **P0a [새 코드 만들기]** [`new_code`]: 대기 중이면 언제나(잠금 중에도 — 탈출구). 진행 중 실행이 있으면 끊고(그 실행의 처리는
//!   실행 스레드가 `Settlement` 로 — 첫 공개 뒤였다면 +1), 코드를 새로 띄우고 120초를 새로 시작, 잠금을 푼다.
//! - **P4 승인**: `hello` 교환(J→H 다음 H→J) → 승인 창([`super::ApprovalInfo`]) → 양쪽 결정. 60초. 승인 창에 들어갈 때 연결 시한을
//!   60초로 늘린다(페어링 슬롯 시한은 대기 종료 시각이라 늦게 맞춘 코드의 승인이 중간에 끊기지 않게). 대기 120초가 승인 중에
//!   끝나도 승인 중인 실행은 정리하지 않는다.
//! - **P5 저장**: 이 PC 의 [연결]과 조이너의 `approve` 를 모두 받으면 `commit{perm_granted}` → 조이너 `ack` → 한 트랜잭션 저장
//!   (T4 `record_pairing_success(Host)` — `trusted`·카운터 in·out = 0) → `done`. 저장 실패 → `abort{INTERNAL}`. `ack` 전 끊김 →
//!   저장 0, 계수 0(C-2).
//!
//! 코드는 화면(IF-09 `pairing.start_host`·`pairing.new_code`·`pairing.current_code` 응답 — 호스트 코드 대화상자)과 메모리에만 있다.
//! `pairing.status`·알림·DB·기록에는 없다(I-P1). 메모리의 코드는 [`SecretCode`] 로 들고 버릴 때 지운다.

use std::net::{SocketAddr, TcpStream};
use std::sync::atomic::Ordering;
use std::sync::mpsc::RecvTimeoutError;
use std::time::{Duration, Instant};

use super::passkey::{self, HostRun, RunStatus, Settlement, SystemRng, Warning};
use super::{ApprovalInfo, Decision, approval_info, code_string, decode_hello, my_hello, recv, send, send_quiet, spawn_reader};
use crate::event_log::{self, Actor, EventKind, EventRecord, Level};
use crate::peers::addr::Range;
use crate::peers::crypto::noise::{HandshakeState, PROLOGUE_PAIR, Pattern, Role};
use crate::peers::crypto::wipe;
use crate::peers::discover::WaitTag;
use crate::peers::handler::Notice;
use crate::peers::net::tcp::IncomingConn;
use crate::peers::store::{self, PairedPeer};
use crate::peers::types::{PairingResult, PairingRole, PeerEventName, RejectReason, Transport};
use crate::peers::wire::{self, PairCode, PairMsg};
use crate::peers::{APPROVAL_MS, LOCK_AFTER, LOCK_MS, Permission, PeerCore, PeerError, lock};

/// 메모리의 코드 — 버릴 때 지운다. `Debug` 에 값이 없다.
pub struct SecretCode([u8; 4]);

impl SecretCode {
    pub(crate) fn from_value(c: u32) -> SecretCode {
        SecretCode(c.to_be_bytes())
    }

    pub(crate) fn value(&self) -> u32 {
        u32::from_be_bytes(self.0)
    }
}

impl Drop for SecretCode {
    fn drop(&mut self) {
        wipe(&mut self.0);
    }
}

impl std::fmt::Debug for SecretCode {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("SecretCode(…)")
    }
}

/// 호스트 세션 단계(화면 계약 — `pairing.status.phase`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum HostPhase {
    /// XX 를 마치고 첫 코드 확인 메시지를 기다림.
    Connected,
    /// 코드 확인 20라운드 중.
    Checking,
    /// 승인 창.
    Approval,
    /// `commit` 보냄 — `ack` 기다림·저장.
    Committing,
}

impl HostPhase {
    pub const fn as_str(self) -> &'static str {
        match self {
            HostPhase::Connected => "connected",
            HostPhase::Checking => "checking",
            HostPhase::Approval => "approval",
            HostPhase::Committing => "committing",
        }
    }
}

pub(crate) struct Session {
    id: u64,
    source: SocketAddr,
    phase: HostPhase,
    stream: Option<TcpStream>,
    info: Option<ApprovalInfo>,
    decision: Option<Decision>,
}

pub(crate) struct Wait {
    attempt_id: i64,
    code: SecretCode,
    generation: u64,
    tag: WaitTag,
    tailscale: bool,
    started_ms: u64,
    session: Option<Session>,
}

/// 마지막으로 끝난 대기의 결과(화면이 "연결됨"·"시간이 지남" 등을 보이도록).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct HostOutcome {
    pub result: PairingResult,
    pub device_id: Option<String>,
}

/// 호스트 상태(코어에 하나).
#[derive(Default)]
pub struct HostState {
    pub(crate) wait: Option<Wait>,
    /// 잠금 해제 단조 시각(대기와 별개 — 10분).
    locked_until_ms: Option<u64>,
    /// 잠긴 시도(잠금 중 [새 코드 만들기]로 이어 간다).
    locked: Option<(i64, WaitTag, bool)>,
    last: Option<HostOutcome>,
    next_session: u64,
}

/// 화면용 호스트 상태(코드 없음).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct HostStatus {
    /// `idle`·`waiting`·`locked`·`connected`·`checking`·`approval`·`committing`.
    pub phase: &'static str,
    pub tag: Option<String>,
    pub tailscale: bool,
    pub expires_in_ms: Option<u64>,
    pub wrong_count: i64,
    pub locked_remaining_ms: Option<u64>,
    pub source: Option<String>,
    pub approval: Option<ApprovalInfo>,
    pub last: Option<HostOutcome>,
}

/// 코드 대화상자 값(코드 포함 — `pairing.start_host`·`pairing.new_code`·`pairing.current_code` 응답만).
pub struct CodeView {
    pub code: String,
    pub tag: String,
    pub expires_in_ms: u64,
    pub tailscale: bool,
}

impl std::fmt::Debug for CodeView {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "CodeView {{ tag: {}, … }}", self.tag)
    }
}

impl Drop for CodeView {
    /// 코드 글자 사본을 버릴 때 지운다(R5-T8b, T8 발견 1).
    fn drop(&mut self) {
        crate::peers::crypto::wipe_string(&mut self.code);
    }
}

fn wait_ms(core: &PeerCore) -> u64 {
    core.cfg.limits.pairing_wait_ms
}

fn view(core: &PeerCore, w: &Wait) -> CodeView {
    CodeView {
        code: code_string(w.code.value()),
        tag: w.tag.as_str().to_owned(),
        expires_in_ms: wait_ms(core).saturating_sub(core.mono_ms().saturating_sub(w.started_ms)),
        tailscale: w.tailscale,
    }
}

fn new_code_value() -> Result<SecretCode, PeerError> {
    passkey::generate_code(&mut SystemRng).map(SecretCode::from_value).map_err(|_| PeerError::Internal("random"))
}

/// P0 [새 기기 추가].
pub fn start_host(core: &PeerCore, tailscale: bool) -> Result<CodeView, PeerError> {
    core.ensure_key()?;
    let now = core.mono_ms();
    let old_attempt = {
        let mut h = lock(&core.host);
        if let Some(t) = h.locked_until_ms
            && now < t
        {
            return Err(PeerError::Locked { remaining_ms: t - now });
        }
        if h.wait.as_ref().is_some_and(|w| w.session.is_some()) {
            return Err(PeerError::WrongState("peers.err.host_busy"));
        }
        h.wait.take().map(|w| w.attempt_id)
    };
    if let Some(id) = old_attempt {
        let wall = core.wall_ms();
        core.with_db(|db| {
            let _ = store::finish_attempt(db.conn(), id, PairingResult::Cancelled, wall);
        });
    }
    let code = new_code_value()?;
    let tag = WaitTag::generate().map_err(|_| PeerError::Internal("random"))?;
    let wall = core.wall_ms();
    let expires = wall + i64::try_from(wait_ms(core)).unwrap_or(120_000);
    let attempt_id = core
        .with_db(|db| store::start_attempt(db.conn(), PairingRole::Host, wall, expires, None))
        .map_err(|_| PeerError::Internal("db"))?;
    let v = {
        let mut h = lock(&core.host);
        h.locked = None;
        h.locked_until_ms = None;
        h.last = None;
        let w = Wait { attempt_id, code, generation: 1, tag, tailscale, started_ms: core.mono_ms(), session: None };
        let v = view(core, &w);
        h.wait = Some(w);
        v
    };
    core.gate.start_pairing_wait(tailscale, tag);
    core.reconcile_sockets();
    // 받을 소켓이 없으면(이 PC 에 Tailscale 주소가 없고 "같은 공유기에서도 연결 받기" 가 꺼짐 — 기본값, 또는 포트를 모두 못 잡음)
    // 아무도 닿을 수 없는 코드를 띄우지 않는다: 대기를 거두고 이유를 돌려준다.
    let li = core.listen_info();
    if !li.open {
        let _ = cancel(core);
        lock(&core.host).last = None;
        return Err(PeerError::WrongState(match li.error {
            Some("ports_taken") | Some("io") | Some("listen_start") => "peers.err.port_failed",
            _ => "peers.err.no_address",
        }));
    }
    Ok(v)
}

/// 지금 코드(호스트 코드 대화상자 — 실패한 실행 뒤 새 코드가 떴을 때 다시 읽는다). 대기 중이 아니면 오류.
pub fn current_code(core: &PeerCore) -> Result<CodeView, PeerError> {
    let h = lock(&core.host);
    match &h.wait {
        Some(w) => Ok(view(core, w)),
        None => Err(PeerError::WrongState("peers.err.not_waiting")),
    }
}

/// P0a [새 코드 만들기] — 대기 중이거나 잠금 중일 때. 진행 중 실행은 끊는다(처리는 실행 스레드).
/// 잠금 중이면 잠긴 시도 행(`result='locked'`)은 기록으로 남기고 **새 시도 행**으로 대기를 다시 연다 — 틀린 횟수가 0 부터
/// 다시 센다(§14 T-2 "잠금을 [새 코드 만들기]로 풀면 다시 최대 5회").
pub fn new_code(core: &PeerCore) -> Result<CodeView, PeerError> {
    let code = new_code_value()?;
    let was_locked = lock(&core.host).locked.is_some();
    let fresh_attempt = if was_locked {
        let wall = core.wall_ms();
        let expires = wall + i64::try_from(wait_ms(core)).unwrap_or(120_000);
        Some(
            core.with_db(|db| store::start_attempt(db.conn(), PairingRole::Host, wall, expires, None))
                .map_err(|_| PeerError::Internal("db"))?,
        )
    } else {
        None
    };
    let (v, tailscale, tag) = {
        let mut h = lock(&core.host);
        let now = core.mono_ms();
        match (h.locked.take(), fresh_attempt) {
            (Some((_, tag, tailscale)), Some(attempt_id)) => {
                h.locked_until_ms = None;
                h.wait = Some(Wait { attempt_id, code, generation: 1, tag, tailscale, started_ms: now, session: None });
            }
            (locked, _) => {
                h.locked = locked;
                let Some(w) = h.wait.as_mut() else { return Err(PeerError::WrongState("peers.err.not_waiting")) };
                if let Some(s) = &w.session
                    && let Some(st) = &s.stream
                {
                    let _ = st.shutdown(std::net::Shutdown::Both);
                }
                w.code = code;
                w.generation += 1;
                w.started_ms = now;
            }
        }
        let Some(w) = h.wait.as_ref() else { return Err(PeerError::Internal("state")) };
        (view(core, w), w.tailscale, w.tag)
    };
    core.gate.start_pairing_wait(tailscale, tag);
    core.reconcile_sockets();
    Ok(v)
}

/// [취소] — 대기를 끝낸다(진행 중 실행은 끊김 — 첫 공개 뒤였다면 실행 스레드가 +1).
pub fn cancel(core: &PeerCore) -> Result<(), PeerError> {
    let attempt = {
        let mut h = lock(&core.host);
        let Some(mut w) = h.wait.take() else { return Err(PeerError::WrongState("peers.err.not_waiting")) };
        if let Some(s) = w.session.take()
            && let Some(st) = s.stream
        {
            let _ = st.shutdown(std::net::Shutdown::Both);
        }
        h.last = Some(HostOutcome { result: PairingResult::Cancelled, device_id: None });
        w.attempt_id
    };
    core.host_cv.notify_all(); // 승인을 기다리며 잠든 세션이 바로 끝나게(F-6)
    let wall = core.wall_ms();
    core.with_db(|db| {
        let _ = store::finish_attempt(db.conn(), attempt, PairingResult::Cancelled, wall);
    });
    core.gate.stop_pairing_wait();
    core.reconcile_sockets();
    Ok(())
}

/// 승인 창에서의 결정(이 PC 사용자).
pub fn decide(core: &PeerCore, d: Decision) -> Result<(), PeerError> {
    let mut h = lock(&core.host);
    let s = h.wait.as_mut().and_then(|w| w.session.as_mut()).ok_or(PeerError::NotFound)?;
    if s.phase != HostPhase::Approval {
        return Err(PeerError::WrongState("peers.err.no_approval"));
    }
    s.decision = Some(d);
    drop(h);
    // 조이너 승인을 먼저 받고 잠든 승인 대기 루프를 깨운다(F-6).
    core.host_cv.notify_all();
    Ok(())
}

/// 주기 처리가 필요한가(R5-T6b 유휴 판정): 대기 중(120초 만료를 [`tick`] 이 푼다) 또는 잠금 중(10분 만료를 [`tick`] 이 푼다).
/// 거짓이면 호스트 쪽 주기 일은 없다 — 하나라도 빠지면 만료가 오지 않는 래치가 되므로 두 상태를 모두 본다.
pub(crate) fn needs_tick(core: &PeerCore) -> bool {
    let h = lock(&core.host);
    h.wait.is_some() || h.locked.is_some() || h.locked_until_ms.is_some()
}

/// 승인 창이나 저장 단계의 세션이 있는가(대기 120초가 끝나도 소켓을 닫지 않게 — 소켓 조건).
pub(crate) fn session_active(core: &PeerCore) -> bool {
    lock(&core.host)
        .wait
        .as_ref()
        .and_then(|w| w.session.as_ref())
        .is_some_and(|s| matches!(s.phase, HostPhase::Approval | HostPhase::Committing))
}

/// 화면용 상태(코드 없음).
pub fn status(core: &PeerCore) -> HostStatus {
    let now = core.mono_ms();
    let h = lock(&core.host);
    let locked_remaining = h.locked_until_ms.filter(|t| now < *t).map(|t| t - now);
    let wrong = |id: i64| {
        core.with_db(|db| {
            db.conn()
                .query_row("SELECT wrong_code_count FROM pairing_attempts WHERE id = ?1", [id], |r| r.get::<_, i64>(0))
                .unwrap_or(0)
        })
    };
    if let Some(w) = &h.wait {
        let s = w.session.as_ref();
        return HostStatus {
            phase: s.map_or("waiting", |s| s.phase.as_str()),
            tag: Some(w.tag.as_str().to_owned()),
            tailscale: w.tailscale,
            expires_in_ms: Some(wait_ms(core).saturating_sub(now.saturating_sub(w.started_ms))),
            wrong_count: wrong(w.attempt_id),
            locked_remaining_ms: None,
            source: s.map(|s| s.source.ip().to_string()),
            approval: s.and_then(|s| s.info.clone()),
            last: None,
        };
    }
    if let (Some(rem), Some((id, tag, ts))) = (locked_remaining, h.locked) {
        return HostStatus {
            phase: "locked",
            tag: Some(tag.as_str().to_owned()),
            tailscale: ts,
            expires_in_ms: None,
            wrong_count: wrong(id),
            locked_remaining_ms: Some(rem),
            source: None,
            approval: None,
            last: None,
        };
    }
    HostStatus {
        phase: "idle",
        tag: None,
        tailscale: false,
        expires_in_ms: None,
        wrong_count: 0,
        locked_remaining_ms: None,
        source: None,
        approval: None,
        last: h.last.clone(),
    }
}

/// 주기 처리: 잠금 만료(10분 — 대기는 다시 열지 않는다, [새 기기 추가]로), 대기 만료(120초 — 승인·저장 중인 세션이 있으면 미룸).
pub(crate) fn tick(core: &PeerCore) {
    let now = core.mono_ms();
    let mut expired_attempt = None;
    let mut lock_ended = false;
    {
        let mut h = lock(&core.host);
        if h.locked_until_ms.is_some_and(|t| now >= t) {
            h.locked_until_ms = None;
            if let Some((id, _, _)) = h.locked.take() {
                h.last = Some(HostOutcome { result: PairingResult::Locked, device_id: None });
                let _ = id;
            }
            lock_ended = true;
        }
        let expire = h.wait.as_ref().is_some_and(|w| {
            now.saturating_sub(w.started_ms) >= wait_ms(core)
                && !w.session.as_ref().is_some_and(|s| matches!(s.phase, HostPhase::Approval | HostPhase::Committing))
        });
        if expire && let Some(mut w) = h.wait.take() {
            if let Some(s) = w.session.take()
                && let Some(st) = s.stream
            {
                let _ = st.shutdown(std::net::Shutdown::Both);
            }
            h.last = Some(HostOutcome { result: PairingResult::Expired, device_id: None });
            expired_attempt = Some(w.attempt_id);
        }
    }
    if let Some(id) = expired_attempt {
        let wall = core.wall_ms();
        core.with_db(|db| {
            let _ = store::finish_attempt(db.conn(), id, PairingResult::Expired, wall);
        });
        core.gate.stop_pairing_wait();
        core.reconcile_sockets();
    } else if lock_ended {
        core.reconcile_sockets();
    }
}

/// 서비스 종료 — 진행 중 세션을 끊는다.
pub(crate) fn shutdown(core: &PeerCore) {
    let mut h = lock(&core.host);
    if let Some(w) = h.wait.as_mut()
        && let Some(s) = w.session.as_ref()
        && let Some(st) = &s.stream
    {
        let _ = st.shutdown(std::net::Shutdown::Both);
    }
}

// ---------------------------------------------------------------- 연결 하나 (머리말 `P`)

/// 실행이 어떻게 끝났나(처리용).
enum RunEnd {
    /// 저장까지 성공.
    Paired(String),
    /// 그 밖 — `committed` = `commit` 을 보냈는가(C-2). 시도는 대기가 이어지면 계속된다.
    Other { committed: bool },
}

/// 페어링 머리말 연결 하나(연결 스레드). 대기·빈 세션이 아니면 닫는다.
pub fn serve(core: &PeerCore, mut conn: IncomingConn) {
    let ready = {
        let h = lock(&core.host);
        h.wait.as_ref().is_some_and(|w| w.session.is_none())
    };
    if !ready {
        return;
    }
    let Ok(key) = core.load_key() else { return };
    // P2 — XX 응답자(T5 가 건 5초 안).
    let Ok(mut hs) = HandshakeState::new(Pattern::Xx, Role::Responder, PROLOGUE_PAIR, key.pair(), None) else { return };
    let step = |hs: &mut HandshakeState<'_>, conn: &mut IncomingConn| -> Result<(), ()> {
        let m1 = conn.read_message().map_err(|_| ())?;
        let p1 = hs.read_message(&m1).map_err(|_| ())?;
        if !p1.is_empty() {
            return Err(());
        }
        let m2 = hs.write_message(wire::PROTO_PAYLOAD).map_err(|_| ())?;
        conn.write_message(&m2).map_err(|_| ())?;
        let m3 = conn.read_message().map_err(|_| ())?;
        let p3 = hs.read_message(&m3).map_err(|_| ())?;
        if wire::is_proto_payload(&p3) { Ok(()) } else { Err(()) }
    };
    if step(&mut hs, &mut conn).is_err() {
        return conn.reject(RejectReason::Handshake);
    }
    let Ok(mut tr) = hs.into_transport() else { return conn.reject(RejectReason::Handshake) };
    drop(key);
    let h_hash = *tr.handshake_hash();
    let peer_pk = *tr.remote_static();
    // 페어링 전용 슬롯(진행 중 1건 — §4.4 S-19).
    if !conn.promote_to_pairing() {
        return;
    }
    let source = conn.peer();
    let range = conn.range();
    // 세션 등록 — 코드 사본은 이 스레드만.
    let (session_id, generation, attempt_id, code) = {
        let mut h = lock(&core.host);
        h.next_session += 1;
        let id = h.next_session;
        let Some(w) = h.wait.as_mut() else { return };
        if w.session.is_some() {
            return;
        }
        w.session = Some(Session {
            id,
            source,
            phase: HostPhase::Connected,
            stream: conn.stream().try_clone().ok(),
            info: None,
            decision: None,
        });
        (id, w.generation, w.attempt_id, SecretCode::from_value(w.code.value()))
    };
    core.notify(Notice::PairIncoming { source: source.ip().to_string() }, None);
    let mut run = match HostRun::new(code.value(), &h_hash) {
        Ok(r) => r,
        Err(_) => {
            end_session(core, session_id);
            return;
        }
    };
    drop(code);
    let end = drive(core, &mut conn, &mut tr, &mut run, session_id, attempt_id, &h_hash, &peer_pk, range, source);
    let committed = match &end {
        RunEnd::Paired(_) => true,
        RunEnd::Other { committed, .. } => *committed,
    };
    let settlement = run.finish(committed);
    settle(core, session_id, generation, attempt_id, settlement, &end, source);
}

fn set_phase(core: &PeerCore, session_id: u64, phase: HostPhase, info: Option<ApprovalInfo>) {
    let mut h = lock(&core.host);
    if let Some(s) = h.wait.as_mut().and_then(|w| w.session.as_mut()).filter(|s| s.id == session_id) {
        s.phase = phase;
        if info.is_some() {
            s.info = info;
        }
    }
}

fn decision_of(core: &PeerCore, session_id: u64) -> Option<Decision> {
    let h = lock(&core.host);
    h.wait.as_ref().and_then(|w| w.session.as_ref()).filter(|s| s.id == session_id).and_then(|s| s.decision)
}

/// 승인 대기 루프가 한 번 잠드는 최대 시간(F-6) — 결정은 [`decide`] 가 바로 깨우므로 이 값은 시한·멈춤을 보는 간격일 뿐이다.
const APPROVAL_SLICE: Duration = Duration::from_millis(200);

/// 이 세션의 결정을 본다 — 아직 없으면 `slice` 동안(또는 [`decide`]·멈춤이 깨울 때까지) 잠든 뒤 다시 본다.
/// 반환 `None` = 세션이 없어졌다(취소·만료), `Some(None)` = 아직 결정 없음.
fn wait_decision(core: &PeerCore, session_id: u64, slice: Duration) -> Option<Option<Decision>> {
    fn look(h: &HostState, id: u64) -> Option<Option<Decision>> {
        h.wait.as_ref().and_then(|w| w.session.as_ref()).filter(|s| s.id == id).map(|s| s.decision)
    }
    let h = lock(&core.host);
    match look(&h, session_id) {
        Some(None) if !core.is_stopping() => {
            let (h, _) = core.host_cv.wait_timeout(h, slice).unwrap_or_else(|e| e.into_inner());
            look(&h, session_id)
        }
        other => other,
    }
}

fn end_session(core: &PeerCore, session_id: u64) {
    let mut h = lock(&core.host);
    if let Some(w) = h.wait.as_mut()
        && w.session.as_ref().is_some_and(|s| s.id == session_id)
    {
        w.session = None;
    }
}

#[allow(clippy::too_many_arguments)]
fn drive(
    core: &PeerCore,
    conn: &mut IncomingConn,
    tr: &mut crate::peers::crypto::noise::Transport,
    run: &mut HostRun,
    session_id: u64,
    attempt_id: i64,
    h_hash: &[u8; 32],
    peer_pk: &[u8; 32],
    range: Range,
    source: SocketAddr,
) -> RunEnd {
    let fail = RunEnd::Other { committed: false };
    // P3 — 코드 확인. 시한 = 페어링 슬롯 시한(대기 종료 시각, 감시가 끊음).
    loop {
        let deadline = conn.deadline();
        let pt = match recv(conn.stream(), tr, deadline) {
            Ok(p) => p,
            Err(_) => {
                let _ = run.abort();
                return fail;
            }
        };
        set_phase(core, session_id, HostPhase::Checking, None);
        let out = run.on_message(&pt);
        if let Some(m) = &out.send
            && send(conn.stream(), tr, m, deadline).is_err()
        {
            let _ = run.abort();
            return fail;
        }
        match out.status {
            RunStatus::Continue => {}
            RunStatus::Verified => break,
            RunStatus::Failed(_) => return fail,
        }
    }
    // 코드 확인 성공 → P4. 승인 창 동안 연결 시한을 늘린다.
    conn.extend(Duration::from_millis(APPROVAL_MS + 10_000));
    let deadline = Instant::now() + Duration::from_millis(APPROVAL_MS + 5_000);
    let rejected = RunEnd::Other { committed: false };
    let Ok(pt) = recv(conn.stream(), tr, deadline) else { return rejected };
    let Some((name, ver)) = decode_hello(&pt) else {
        send_quiet(conn.stream(), tr, &PairMsg::Abort { code: PairCode::Internal });
        return rejected;
    };
    if send(conn.stream(), tr, &my_hello(core), deadline).is_err() {
        return rejected;
    }
    // N-06: peer_label 은 hello 이후(코드로 인증된 채널의 이름, 정규화 값).
    core.with_db(|db| {
        let _ = store::set_attempt_peer_label(db.conn(), attempt_id, &name);
    });
    let info = match approval_info(core, h_hash, peer_pk, &name, &ver, range) {
        Ok(i) => i,
        Err(_) => {
            send_quiet(conn.stream(), tr, &PairMsg::Abort { code: PairCode::Internal });
            return rejected;
        }
    };
    let approval_deadline = info.deadline_ms;
    set_phase(core, session_id, HostPhase::Approval, Some(info));
    let Some(rx) = spawn_reader(conn.stream(), deadline) else { return rejected };
    let mut joiner_perm: Option<Permission> = None;
    let mut local_perm: Option<Permission> = None;
    loop {
        core.approval_turns.fetch_add(1, Ordering::Relaxed);
        if core.is_stopping() {
            return rejected;
        }
        // 읽기 스레드는 프레임 **하나**만 읽고 끝난다(조이너의 `approve` — 그 뒤 `commit`·`ack` 는 이 스레드가 혼자 읽는다).
        // 조이너 승인을 받은 뒤에는 통로가 닫혀 있으므로 거기서 기다리지 않고, 이 PC 사용자의 결정을 잠들어 기다린다(R5-T8b,
        // T10 F-6 — 전에는 닫힌 통로가 즉시 돌아와 승인 창 60초 동안 한 코어를 돌렸다). [`decide`]·취소·멈춤이 깨우고, 시한·멈춤
        // 확인을 위해 최대 [`APPROVAL_SLICE`] 마다 깬다.
        let decision = if joiner_perm.is_none() {
            match rx.recv_timeout(Duration::from_millis(50)) {
                Ok(Ok(ct)) => match tr.decrypt(&ct).ok().and_then(|p| PairMsg::decode(&p)) {
                    Some(PairMsg::Approve { perm }) => joiner_perm = Some(perm),
                    // 조이너 거절·중단·그 밖(순서 위반) → 끝.
                    _ => return rejected,
                },
                Ok(Err(_)) | Err(RecvTimeoutError::Disconnected) => return rejected, // 끊김
                Err(RecvTimeoutError::Timeout) => {}
            }
            decision_of(core, session_id)
        } else {
            match wait_decision(core, session_id, APPROVAL_SLICE) {
                Some(d) => d,
                // 세션이 없어졌다(취소·만료) — 끝.
                None => return rejected,
            }
        };
        match decision {
            Some(Decision::Reject) => {
                send_quiet(conn.stream(), tr, &PairMsg::Reject { code: PairCode::LocalRefused });
                return rejected;
            }
            Some(Decision::Approve(p)) => local_perm = Some(p),
            None => {}
        }
        if let (Some(_), Some(_)) = (joiner_perm, local_perm) {
            break;
        }
        if core.mono_ms() >= approval_deadline {
            send_quiet(conn.stream(), tr, &PairMsg::Reject { code: PairCode::Timeout });
            return rejected;
        }
    }
    let (Some(jp), Some(lp)) = (joiner_perm, local_perm) else { return rejected };
    // P5 — commit → ack → 저장 → done.
    set_phase(core, session_id, HostPhase::Committing, None);
    if send(conn.stream(), tr, &PairMsg::Commit { perm: lp }.encode(), deadline).is_err() {
        return RunEnd::Other { committed: true };
    }
    let ack = recv(conn.stream(), tr, deadline).ok().and_then(|p| PairMsg::decode(&p));
    if ack != Some(PairMsg::Ack) {
        // ack 전 끊김·거절 — 저장 0, 계수 0(C-2).
        return RunEnd::Other { committed: true };
    }
    let shared = matches!(range, Range::Cgnat | Range::UniqueLocal);
    let source_ip = source.ip().to_string();
    let last = std::net::SocketAddr::new(source.ip(), crate::peers::net::DEFAULT_PEER_PORT).to_string();
    let peer = PairedPeer {
        public_key: *peer_pk,
        display_name: &name,
        app_version: Some(&ver),
        transport: if shared { Transport::ManualAddress } else { Transport::Lan },
        manual_address: shared.then_some(source_ip.as_str()),
        last_address: Some(last.as_str()),
        perm_peer_to_me: lp,
        perm_me_to_peer: jp,
    };
    let wall = core.wall_ms();
    let saved = core.with_db(|db| store::record_pairing_success(db.conn_mut(), PairingRole::Host, Some(attempt_id), &peer, wall));
    match saved {
        Ok(s) => {
            let _ = send(conn.stream(), tr, &PairMsg::Done.encode(), deadline);
            RunEnd::Paired(s.device_id)
        }
        Err(_) => {
            send_quiet(conn.stream(), tr, &PairMsg::Abort { code: PairCode::Internal });
            RunEnd::Other { committed: true }
        }
    }
}

/// 끝난 실행의 처리 — T3 `Settlement` 그대로(C-2). 성공이면 대기를 끝낸다.
fn settle(core: &PeerCore, session_id: u64, generation: u64, attempt_id: i64, s: Settlement, end: &RunEnd, source: SocketAddr) {
    let now = core.mono_ms();
    let mut wrong_count = None;
    if s.count_wrong {
        wrong_count = core.with_db(|db| store::record_wrong_code(db.conn(), attempt_id)).ok();
        let wall = core.wall_ms();
        let rec = EventRecord::new(EventKind::PeerEvent, Level::Warn, Actor::System, wall)
            .detail("event", PeerEventName::PairWrongCode.as_str());
        core.with_db(|db| {
            let _ = event_log::write(db.conn(), &rec);
        });
    }
    let locked = wrong_count.is_some_and(|n| n >= LOCK_AFTER);
    let mut stop_wait = false;
    let mut paired_id = None;
    {
        let mut h = lock(&core.host);
        let Some(w) = h.wait.as_mut() else {
            // 대기가 이미 끝났다(취소·만료) — 계수만 남기고 끝.
            drop(h);
            notify_warning(core, s, source, wrong_count, locked);
            return;
        };
        if w.session.as_ref().is_some_and(|x| x.id == session_id) {
            w.session = None;
        }
        match end {
            RunEnd::Paired(id) => {
                paired_id = Some(id.clone());
                h.wait = None;
                h.last = Some(HostOutcome { result: PairingResult::Approved, device_id: Some(id.clone()) });
                stop_wait = true;
            }
            RunEnd::Other { .. } if locked => {
                let tag = w.tag;
                let ts = w.tailscale;
                h.wait = None;
                h.locked = Some((attempt_id, tag, ts));
                h.locked_until_ms = Some(now + LOCK_MS);
                stop_wait = true;
            }
            RunEnd::Other { .. } => {
                // 코드 소모 — 같은 세대일 때만 새 코드([새 코드 만들기]가 이미 바꿨으면 그대로).
                if s.consume_code
                    && w.generation == generation
                    && let Ok(c) = new_code_value()
                {
                    w.code = c;
                    w.generation += 1;
                }
            }
        }
    }
    if locked {
        let wall = core.wall_ms();
        let until = wall + i64::try_from(LOCK_MS).unwrap_or(600_000);
        core.with_db(|db| {
            let _ = db.conn().execute(
                "UPDATE pairing_attempts SET result = 'locked', locked_until_ms = ?2, finished_at_ms = ?3 WHERE id = ?1",
                rusqlite::params![attempt_id, until, wall],
            );
        });
    }
    notify_warning(core, s, source, wrong_count, locked);
    if stop_wait {
        core.gate.stop_pairing_wait();
    }
    if let Some(id) = paired_id {
        core.notify(Notice::Paired, Some(&id));
        core.refresh();
    } else {
        core.reconcile_sockets();
    }
}

fn notify_warning(core: &PeerCore, s: Settlement, source: SocketAddr, wrong_count: Option<i64>, locked: bool) {
    let src = source.ip().to_string();
    let n = wrong_count.unwrap_or(0);
    match s.warning {
        Some(Warning::WrongCode) => core.notify(Notice::PairWrongCode { source: src, wrong_count: n, locked }, None),
        Some(Warning::CodeOkNotApproved) => {
            core.notify(Notice::PairCodeOkNotApproved { source: src, wrong_count: n, locked }, None)
        }
        None => {}
    }
}
