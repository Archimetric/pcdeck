//! 요청자·상태 교환 주기 (R5-T6 — PAIRING-SPEC v0.2.3 §5.2·§7.1·§7.3 ④⑥·§11·§4.6 O-4, MASTERPLAN-R5 D-8).
//!
//! **요청 하나 = 연결 하나**(D-4): 걸기 → 머리말 `L` → IK 개시자(`e, es, s, ss` / `e, ee, se`, 페이로드 `{"proto":1}`) → 봉투 1개
//! → 응답 1개 → 닫음. 카운터는 **보내기 전에** +1 해 커밋(T4 `next_counter_out` — 재시작해도 줄지 않음). 한 기기 쌍·한 방향에
//! **동시에 1개 연결만**(§7.3 ⑥ — 기기별 잠금, 카운터 순서가 뒤집혀 `REPLAY` 오탐이 나지 않게). 응답은 `re`·`from`·`to` 를 확인한다.
//!
//! 응답에 따른 처리:
//! - 성공: `pending` 이면 `trusted`(§4.6 — 첫 IK 요청 성공), `last_address` 갱신(**IK 가 성공한 주소만** — S-17), 상태 "연결됨".
//! - `REVOKED`: 해제당함(§12.2 — `revoke::revoked_by_peer`).
//! - `CLOCK_SKEW`: 응답 봉투의 `ts_ms` 로 시각 차이를 계산해 상태에 남긴다(화면 "두 PC 의 시계가 N분 다릅니다").
//! - 무응답·연결 실패: 연속 실패 3번째에 "응답 없음"(§11 — 래치 아님, 다음 성공 1번으로 즉시 복귀) + 다시 찾기 1회(§5.2, LAN 만),
//!   이후 5분 간격. `pending` 이면 확인 창 1분이 지나면 `revoked` + "연결이 확인되지 않았습니다"(§6.2 P5).
//!
//! 주기(§11): 대시보드·패널이 열려 있으면 30초, 아니면 5분. 대상 = `trusted` 이면서 상대가 준 권한이 있는 기기
//! (`perm_me_to_peer ≠ 'none'`) + 확인 중(`pending`) 기기(10초 간격, 1분 창). 주기 처리([`tick`])는 연결을 직접 하지 않고 기기마다
//! 스레드를 하나 띄운다(진행 중이면 건너뜀) — 주기 처리가 네트워크 대기로 멈추지 않게.
//!
//! 상태 저장 SQL(§11 "저장" 행)은 이 파일에만 있다. 권한·스위치 열은 쓰지 않는다(그 열은 T4 `store::write_permission` 한 곳 —
//! `perm_me_to_peer` 맞추기는 T4 `store::update_perm_me_to_peer`).

use std::collections::{HashMap, HashSet};
use std::net::{IpAddr, SocketAddr};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use rusqlite::params;

use crate::error::ErrorCode;
use crate::json::{self, Object, Value};
use crate::peers::addr::{self, Header, LoopbackPolicy};
use crate::peers::crypto::{cng, kloc, noise::HandshakeState, noise::PROLOGUE_LINK, noise::Pattern, noise::Role};
use crate::peers::discover::{self, Sender};
use crate::peers::handler::{Notice, parse_mac};
use crate::peers::net::{self, frame, tcp};
use crate::peers::store::{self, DeviceRow, PendingDecision, PendingEvent};
use crate::peers::text::normalize_str;
use crate::peers::types::{
    MsgType, PermLevel, STATE_RESPONSE_ALLOWS_KEYS, STATE_RESPONSE_KEYS, Transport, TrustState, parse_perm_granted,
};
use crate::peers::wire::{self, Request, Response};
use crate::peers::{
    LOCATE_EVERY_MS, OFFLINE_AFTER, PENDING_RETRY_MS, POLL_FAST_MS, POLL_SLOW_MS, PeerCore, PeerError, lock, parse_addr,
};

/// 응답을 기다리는 시한(§4.4 — 인증 뒤 연결 수명 30초).
pub const RESPONSE_WAIT: Duration = Duration::from_secs(30);
/// 다시 찾기 응답을 모으는 시간.
pub const LOCATE_WAIT: Duration = Duration::from_secs(2);

/// 기기 하나의 연결 상태(메모리 — 화면 카드 4상태의 근거, F-05.15).
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct DeviceStatus {
    /// `Some(true)` 연결됨 / `Some(false)` 응답 없음 / `None` 아직 모름.
    pub online: Option<bool>,
    /// 연속 실패 수.
    pub failures: u32,
    /// 마지막 성공(단조 ms).
    pub last_ok_ms: Option<u64>,
    /// 다음 주기 요청 시각(단조 ms).
    pub next_due_ms: u64,
    /// 마지막 오류 봉투 코드.
    pub last_error: Option<ErrorCode>,
    /// 마지막 `CLOCK_SKEW` 의 시각 차이(상대 − 나, ms).
    pub skew_ms: Option<i64>,
    /// `pending` 확인 창을 연 시각(단조 ms — 재시작하면 첫 시도부터 다시, T4 머리말).
    pub pending_since_ms: Option<u64>,
    /// 마지막 다시 찾기(단조 ms).
    pub last_locate_ms: Option<u64>,
    /// 지금 요청 중.
    pub in_flight: bool,
}

/// 요청자 — 기기별 직렬화 잠금(§7.3 ⑥)과 주기 빠르기.
#[derive(Default)]
pub struct Requester {
    locks: Mutex<HashMap<String, Arc<Mutex<()>>>>,
    fast: AtomicBool,
}

impl Requester {
    fn device_lock(&self, device_id: &str) -> Arc<Mutex<()>> {
        Arc::clone(lock(&self.locks).entry(device_id.to_owned()).or_default())
    }
}

pub(crate) fn set_fast(core: &PeerCore, on: bool) {
    core.requester.fast.store(on, Ordering::SeqCst);
}

/// 성공 응답.
#[derive(Clone, Debug, PartialEq)]
pub struct Reply {
    pub payload: Object,
    /// 상대 시각(응답 봉투 `ts_ms`).
    pub peer_ts_ms: i64,
    /// IK 가 성공한 주소.
    pub addr: SocketAddr,
}

/// 걸 대상(행에서 읽은 값 — 해제 직후의 `unpair_notice` 처럼 행이 이미 바뀐 경우를 위해 따로 둔다).
#[derive(Clone, Debug)]
pub(crate) struct Target {
    pub device_id: String,
    pub public_key: [u8; 32],
    pub addrs: Vec<SocketAddr>,
    pub manual: bool,
}

/// 행에서 걸 주소들: `manual_address`(이름이면 해석 — 모두 허용 범위여야 함) 또는 `last_address`. 포트 = `last_address` 의
/// 포트(상대의 `listen_port` 로 갱신된 값) → 직접 입력의 `:포트` → 기본 포트.
pub(crate) fn target_of(core: &PeerCore, row: &DeviceRow) -> Result<Target, PeerError> {
    let last = row.last_address.as_deref().and_then(parse_addr);
    let port_of_last = last.and_then(|(_, p)| p);
    let mut addrs = Vec::new();
    let manual = row.transport == Transport::ManualAddress && row.manual_address.is_some();
    if let Some(m) = row.manual_address.as_deref() {
        let (host, mport) = split_host_port(m);
        let port = port_of_last.or(mport).unwrap_or(net::DEFAULT_PEER_PORT);
        match host.parse::<IpAddr>() {
            Ok(ip) => addrs.push(SocketAddr::new(ip, port)),
            Err(_) => addrs = core.env.resolve(host, port).map_err(|_| PeerError::Unreachable)?,
        }
    } else if let Some((ip, p)) = last {
        addrs.push(SocketAddr::new(ip, p.unwrap_or(net::DEFAULT_PEER_PORT)));
    }
    if addrs.is_empty() {
        return Err(PeerError::Unreachable);
    }
    let ips: Vec<IpAddr> = addrs.iter().map(SocketAddr::ip).collect();
    if !addr::dial_allowed(&ips, LoopbackPolicy::for_this_build()) {
        return Err(PeerError::AddressNotAllowed);
    }
    Ok(Target { device_id: row.device_id.clone(), public_key: row.public_key, addrs, manual })
}

/// `host`·`host:port`·`[v6]:port` → (호스트, 포트).
pub fn split_host_port(s: &str) -> (&str, Option<u16>) {
    if let Ok(sa) = s.parse::<SocketAddr>() {
        let host_end = s.rfind(':').unwrap_or(s.len());
        let host = s[..host_end].trim_start_matches('[').trim_end_matches(']');
        return (host, Some(sa.port()));
    }
    if s.parse::<IpAddr>().is_ok() {
        return (s, None);
    }
    match s.rsplit_once(':') {
        Some((h, p)) if !h.is_empty() && !h.contains(':') => match p.parse::<u16>() {
            Ok(port) => (h, Some(port)),
            Err(_) => (s, None),
        },
        _ => (s, None),
    }
}

fn random_msg_id() -> Result<String, PeerError> {
    let mut b = [0u8; 16];
    cng::random(&mut b).map_err(|_| PeerError::Internal("random"))?;
    Ok(wire::hex_lower(&b))
}

/// 연결 하나로 요청 하나를 보내고 응답을 받는다(카운터는 호출자가 정한다). 주소가 여럿이면 하나가 될 때까지.
pub(crate) fn exchange(core: &PeerCore, target: &Target, req: &Request) -> Result<(Response, SocketAddr), PeerError> {
    let key = core.load_key()?;
    let timeout = if target.manual { core.cfg.dial_manual } else { core.cfg.dial_lan };
    let mut last_err = PeerError::Unreachable;
    for a in &target.addrs {
        match exchange_at(core, &key, target, req, *a, timeout) {
            Ok(r) => return Ok((r, *a)),
            Err(e) => last_err = e,
        }
    }
    Err(last_err)
}

fn exchange_at(
    core: &PeerCore,
    key: &crate::peers::keys::DeviceKey,
    target: &Target,
    req: &Request,
    to: SocketAddr,
    timeout: Duration,
) -> Result<Response, PeerError> {
    let policy = LoopbackPolicy::for_this_build();
    let mut s = tcp::dial(to, core.env.dial_source(to.ip()), Header::Link, timeout, policy).map_err(|e| match e {
        tcp::DialError::AddressNotAllowed => PeerError::AddressNotAllowed,
        _ => PeerError::Unreachable,
    })?;
    let live = core.register_live(&target.device_id, &s);
    let r = (|| {
        let hs_deadline = Instant::now() + Duration::from_millis(core.cfg.limits.handshake_ms);
        let mut hs = HandshakeState::new(Pattern::Ik, Role::Initiator, PROLOGUE_LINK, key.pair(), Some(target.public_key))
            .map_err(|_| PeerError::Unreachable)?;
        let m1 = hs.write_message(wire::PROTO_PAYLOAD).map_err(|_| PeerError::Unreachable)?;
        frame::write_message(&mut s, &m1, hs_deadline).map_err(|_| PeerError::Unreachable)?;
        let m2 = frame::read_message(&mut s, hs_deadline).map_err(|_| PeerError::Unreachable)?;
        let p2 = hs.read_message(&m2).map_err(|_| PeerError::Unreachable)?;
        if !wire::is_proto_payload(&p2) {
            return Err(PeerError::Unreachable);
        }
        let mut tr = hs.into_transport().map_err(|_| PeerError::Unreachable)?;
        let deadline = Instant::now() + RESPONSE_WAIT;
        let ct = tr.encrypt(&wire::encode_request(req)).map_err(|_| PeerError::Internal("encrypt"))?;
        frame::write_message(&mut s, &ct, deadline).map_err(|_| PeerError::Unreachable)?;
        let rct = frame::read_message(&mut s, deadline).map_err(|_| PeerError::Unreachable)?;
        let pt = tr.decrypt(&rct).map_err(|_| PeerError::Unreachable)?;
        let resp = wire::decode_response(&pt).ok_or(PeerError::Unreachable)?;
        if resp.re != req.msg_id || resp.from != req.to || resp.to != req.from {
            return Err(PeerError::Unreachable);
        }
        Ok(resp)
    })();
    core.unregister_live(live);
    r
}

/// 신뢰(·확인 중) 기기에 요청 하나. 기기별 직렬화 · 카운터 영속 · 응답 처리(머리말).
pub fn request(core: &PeerCore, device_id: &str, ty: MsgType, payload: Object) -> Result<Reply, PeerError> {
    request_via(core, device_id, ty, payload, None)
}

/// [`request`] — 주소를 지정(다시 찾기 후보).
pub(crate) fn request_via(
    core: &PeerCore,
    device_id: &str,
    ty: MsgType,
    payload: Object,
    via: Option<SocketAddr>,
) -> Result<Reply, PeerError> {
    let guard = core.requester.device_lock(device_id);
    let _serial = lock(&guard);
    let row = core.with_db(|db| store::load_device(db.conn(), device_id)).map_err(|_| PeerError::Internal("db"))?;
    let row = match row {
        Some(r) if matches!(r.trust_state, TrustState::Trusted | TrustState::Pending) => r,
        Some(_) => return Err(PeerError::WrongState("peers.err.revoked")),
        None => return Err(PeerError::NotFound),
    };
    let mut target = match via {
        Some(a) => Target { device_id: row.device_id.clone(), public_key: row.public_key, addrs: vec![a], manual: false },
        None => target_of(core, &row)?,
    };
    if via.is_some() && !addr::dial_allowed(&[target.addrs[0].ip()], LoopbackPolicy::for_this_build()) {
        return Err(PeerError::AddressNotAllowed);
    }
    target.manual = row.transport == Transport::ManualAddress;
    let (self_id, _) = core.self_identity().ok_or(PeerError::WrongState("peers.err.no_key_yet"))?;
    let counter = core.with_db(|db| store::next_counter_out(db.conn(), device_id)).map_err(|_| PeerError::Internal("counter"))?;
    let req = Request {
        msg_id: random_msg_id()?,
        from: self_id,
        to: row.device_id.clone(),
        counter,
        ts_ms: core.wall_ms(),
        type_name: ty.as_str().to_owned(),
        payload,
    };
    let (resp, at) = exchange(core, &target, &req)?;
    match resp.result {
        Ok(payload) => {
            on_success(core, &row, at);
            Ok(Reply { payload, peer_ts_ms: resp.ts_ms, addr: at })
        }
        Err(ErrorCode::Revoked) => {
            crate::peers::revoke::revoked_by_peer(core, device_id);
            Err(PeerError::Remote { code: ErrorCode::Revoked, skew_ms: None })
        }
        Err(code) => {
            let skew = (code == ErrorCode::ClockSkew).then(|| resp.ts_ms - req.ts_ms);
            {
                let mut st = lock(&core.status);
                let e = st.entry(device_id.to_owned()).or_default();
                e.last_error = Some(code);
                e.skew_ms = skew;
                // 오류 봉투도 인증된 응답이다 — 상대는 켜져 있고 이 PC 를 안다.
                e.online = Some(true);
                e.failures = 0;
            }
            if row.trust_state == TrustState::Pending {
                apply_pending(core, &row.device_id, PendingEvent::RequestSucceeded);
            }
            Err(PeerError::Remote { code, skew_ms: skew })
        }
    }
}

/// IK 가 성공한 뒤: `pending` → `trusted`, `last_address` = 그 주소(S-17), 상태 "연결됨".
fn on_success(core: &PeerCore, row: &DeviceRow, at: SocketAddr) {
    let now_wall = core.wall_ms();
    let at_s = at.to_string();
    core.with_db(|db| {
        let _ = db.conn().execute(
            "UPDATE devices SET last_address = ?2, last_seen_at_ms = ?3 WHERE device_id = ?1 AND trust_state IN ('trusted', 'pending')",
            params![row.device_id, at_s, now_wall],
        );
    });
    {
        let now = core.mono_ms();
        let mut st = lock(&core.status);
        let e = st.entry(row.device_id.clone()).or_default();
        e.online = Some(true);
        e.failures = 0;
        e.last_ok_ms = Some(now);
        e.last_error = None;
        e.skew_ms = None;
    }
    if row.trust_state == TrustState::Pending {
        apply_pending(core, &row.device_id, PendingEvent::RequestSucceeded);
    } else if row.last_address.as_deref() != Some(at_s.as_str()) {
        core.refresh(); // 문의 신뢰 주소가 바뀜
    }
}

/// `pending` 판정 저장 + 갱신·알림.
pub(crate) fn apply_pending(core: &PeerCore, device_id: &str, ev: PendingEvent) {
    let now = core.mono_ms();
    let since = {
        let mut st = lock(&core.status);
        *st.entry(device_id.to_owned()).or_default().pending_since_ms.get_or_insert(now)
    };
    let decision = store::pending_decision(ev, now.saturating_sub(since));
    if decision == PendingDecision::StayPending {
        return;
    }
    let wall = core.wall_ms();
    let changed = core.with_db(|db| store::apply_pending_decision(db.conn(), device_id, decision, wall)).unwrap_or(false);
    if changed {
        lock(&core.status).entry(device_id.to_owned()).or_default().pending_since_ms = None;
        if decision == PendingDecision::BecomeRevoked {
            core.notify(Notice::PendingFailed, Some(device_id));
        }
        core.refresh();
    }
}

// ---------------------------------------------------------------- state_request 응답 해석·저장

/// 해석한 상대 상태(§8.1 — 문자열은 §21 정규화 값). 측정 값은 상대가 모르면 `None`(null — R5-T6b, `types::StateResponse`).
#[derive(Clone, Debug, PartialEq)]
pub struct PeerState {
    pub display_name: String,
    pub commit_ratio_milli: Option<i64>,
    pub avail_phys_bytes: Option<i64>,
    pub disk_free_bytes: Option<i64>,
    pub disk_total_bytes: Option<i64>,
    pub cpu_percent: Option<i64>,
    pub open_window_count: Option<i64>,
    pub active_mode_name: Option<String>,
    pub app_version: String,
    pub os_build: Option<String>,
    pub macs: Vec<[u8; 6]>,
    pub listen_port: u16,
    pub perm_granted: crate::peers::Permission,
    pub uptime_ms: i64,
}

/// 엄격 해석 — 허용 키 밖·형식 틀림 → `None`(그 응답은 버린다).
pub fn decode_state(p: &Object) -> Option<PeerState> {
    if p.len() != STATE_RESPONSE_KEYS.len() || STATE_RESPONSE_KEYS.iter().any(|k| !p.contains_key(*k)) {
        return None;
    }
    let int = |k: &str| p.get(k).and_then(wire::safe_uint);
    let s = |k: &str| p.get(k).and_then(Value::as_str);
    let allows = p.get("allows")?.as_object()?;
    if allows.len() != STATE_RESPONSE_ALLOWS_KEYS.len()
        || STATE_RESPONSE_ALLOWS_KEYS.iter().any(|k| allows.get(*k).and_then(Value::as_bool).is_none())
    {
        return None;
    }
    p.get("protected_running")?.as_bool()?;
    // 측정 값: 정수 또는 null(R5-T6b — 상대가 모르는 값). 그 밖의 형식이면 응답 전체를 버린다. 키는 위에서 이미 확인했다.
    let opt_int = |k: &str| -> Option<Option<i64>> {
        match p.get(k)? {
            Value::Null => Some(None),
            v => wire::safe_uint(v).map(Some),
        }
    };
    let commit = opt_int("commit_ratio_milli")?;
    let avail = opt_int("avail_phys_bytes")?;
    let disk_free = opt_int("disk_free_bytes")?;
    let disk_total = opt_int("disk_total_bytes")?;
    let cpu = opt_int("cpu_percent")?;
    let windows = opt_int("open_window_count")?;
    let opt_text = |k: &str| -> Option<Option<String>> {
        match p.get(k)? {
            Value::Null => Some(None),
            Value::String(m) => Some(Some(normalize_str(m).into_string())),
            _ => None,
        }
    };
    let active = opt_text("active_mode_name")?;
    let os_build = opt_text("os_build")?;
    let macs_v = p.get("mac_addresses")?.as_array()?;
    if macs_v.len() > 16 {
        return None;
    }
    let mut macs = Vec::with_capacity(macs_v.len());
    for m in macs_v {
        macs.push(parse_mac(m.as_str()?)?);
    }
    let port = u16::try_from(int("listen_port")?).ok()?;
    Some(PeerState {
        display_name: normalize_str(s("display_name")?).into_string(),
        commit_ratio_milli: commit,
        avail_phys_bytes: avail,
        disk_free_bytes: disk_free,
        disk_total_bytes: disk_total,
        cpu_percent: cpu,
        open_window_count: windows,
        active_mode_name: active,
        app_version: normalize_str(s("app_version")?).into_string(),
        os_build,
        macs,
        listen_port: port,
        perm_granted: parse_perm_granted(s("perm_granted")?)?,
        uptime_ms: int("uptime_ms")?,
    })
}

/// 상태 저장(§11 "저장" 행) — 권한·스위치 열은 쓰지 않는다. `listen_port` 로 `last_address` 의 포트를 맞춘다.
fn store_state(core: &PeerCore, device_id: &str, at: SocketAddr, st: &PeerState) {
    let macs = Value::Array(st.macs.iter().map(|m| Value::from(crate::peers::handler::mac_string(m))).collect());
    let macs_json = json::to_string(&macs);
    let addr_s = if st.listen_port != 0 { SocketAddr::new(at.ip(), st.listen_port).to_string() } else { at.to_string() };
    // 상대가 모르는 값은 NULL 로 저장한다(지난 값을 지금 값처럼 보이지 않게 — R5-T6b).
    let ratio = st.commit_ratio_milli.map(|m| (m as f64) / 1000.0);
    let now = core.wall_ms();
    core.with_db(|db| {
        let _ = db.conn().execute(
            "UPDATE devices SET last_seen_at_ms = ?2, last_commit_ratio = ?3, last_disk_free_bytes = ?4, last_active_mode = ?5, \
             os_build = ?6, app_version = ?7, mac_addresses_json = ?8, last_address = ?9 \
             WHERE device_id = ?1 AND trust_state IN ('trusted', 'pending')",
            params![device_id, now, ratio, st.disk_free_bytes, st.active_mode_name, st.os_build, st.app_version, macs_json, addr_s],
        );
        let _ = store::update_perm_me_to_peer(db.conn(), device_id, st.perm_granted);
    });
}

/// 상태 요청 한 번(지금 바로 — [다시 시도]·시험). 결과를 상태·DB 에 반영한다.
pub fn poll_now(core: &PeerCore, device_id: &str) -> Result<PeerState, PeerError> {
    let r = request(core, device_id, MsgType::StateRequest, Object::new());
    match r {
        Ok(reply) => match decode_state(&reply.payload) {
            Some(st) => {
                store_state(core, device_id, reply.addr, &st);
                core.refresh();
                Ok(st)
            }
            None => Err(PeerError::Unreachable),
        },
        Err(e) => {
            if matches!(e, PeerError::Unreachable) {
                on_failure(core, device_id);
            }
            Err(e)
        }
    }
}

/// 실패 처리 — 3번째 연속 실패에 "응답 없음" + 다시 찾기 1회, 이후 5분 간격. `pending` 은 확인 창 판정.
fn on_failure(core: &PeerCore, device_id: &str) {
    let now = core.mono_ms();
    let (failures, locate_due) = {
        let mut st = lock(&core.status);
        let e = st.entry(device_id.to_owned()).or_default();
        e.failures = e.failures.saturating_add(1);
        if e.failures >= OFFLINE_AFTER {
            e.online = Some(false);
        }
        let due = e.failures == OFFLINE_AFTER
            || (e.failures > OFFLINE_AFTER && e.last_locate_ms.is_none_or(|t| now.saturating_sub(t) >= LOCATE_EVERY_MS));
        if due {
            e.last_locate_ms = Some(now);
        }
        (e.failures, due)
    };
    let row = core.with_db(|db| store::load_device(db.conn(), device_id)).ok().flatten();
    if let Some(r) = &row
        && r.trust_state == TrustState::Pending
    {
        apply_pending(core, device_id, PendingEvent::AttemptFailed);
        return;
    }
    if failures >= OFFLINE_AFTER
        && locate_due
        && let Some(r) = row
        && r.trust_state == TrustState::Trusted
        && r.transport != Transport::ManualAddress
    {
        let _ = locate_and_retry(core, &r);
    }
}

/// 다시 찾기(§5.2): `K_loc` 태그 질의 → `tag2` 가 맞는 후보마다 IK 로 확인. 성공한 주소만 `last_address`(S-17).
pub fn locate_and_retry(core: &PeerCore, row: &DeviceRow) -> Result<SocketAddr, PeerError> {
    let key = core.load_key()?;
    let k = kloc::k_loc(key.pair(), &row.public_key).map_err(|_| PeerError::Internal("k_loc"))?;
    drop(key);
    let port = row.last_address.as_deref().and_then(parse_addr).and_then(|(_, p)| p).unwrap_or(net::DEFAULT_PEER_PORT);
    let senders: Vec<Sender> = core
        .env
        .broadcast_targets(port)
        .into_iter()
        .filter_map(|(src, dst)| Sender::open(src, dst).ok())
        .collect();
    if senders.is_empty() {
        return Err(PeerError::Unreachable);
    }
    let now_unix = u64::try_from(core.wall_ms().max(0) / 1000).unwrap_or(0);
    let found = discover::locate(&senders, &k, now_unix, LOCATE_WAIT, LoopbackPolicy::for_this_build())
        .map_err(|_| PeerError::Unreachable)?;
    for a in found {
        if let Ok(reply) = request_via(core, &row.device_id, MsgType::StateRequest, Object::new(), Some(a)) {
            if let Some(st) = decode_state(&reply.payload) {
                store_state(core, &row.device_id, reply.addr, &st);
                core.refresh();
            }
            return Ok(a);
        }
    }
    Err(PeerError::Unreachable)
}

/// 지금 바로 한 번(페어링 직후 `pending` 확인 등) — 배경 스레드에서.
pub(crate) fn kick(core: &PeerCore, device_id: &str) {
    lock(&core.status).entry(device_id.to_owned()).or_default().next_due_ms = 0;
    spawn_poll(core, device_id);
}

fn spawn_poll(core: &PeerCore, device_id: &str) {
    {
        let mut st = lock(&core.status);
        let e = st.entry(device_id.to_owned()).or_default();
        if e.in_flight {
            return;
        }
        e.in_flight = true;
    }
    let Some(me) = core.arc() else { return };
    let id = device_id.to_owned();
    let spawned = std::thread::Builder::new().name("pcdeck-peer-poll".into()).spawn(move || {
        let _ = poll_now(&me, &id);
        lock(&me.status).entry(id).or_default().in_flight = false;
    });
    if spawned.is_err() {
        lock(&core.status).entry(device_id.to_owned()).or_default().in_flight = false;
    }
}

/// 주기 처리(배경) — 때가 된 기기마다 [`spawn_poll`].
pub(crate) fn tick(core: &PeerCore) {
    let now = core.mono_ms();
    let interval = if core.requester.fast.load(Ordering::SeqCst) { POLL_FAST_MS } else { POLL_SLOW_MS };
    let rows = core.with_db(|db| store::load_all(db.conn())).unwrap_or_default();
    let mut live: HashSet<String> = HashSet::new();
    for r in rows.iter().filter(|r| !r.is_self) {
        live.insert(r.device_id.clone());
        #[derive(PartialEq)]
        enum Act {
            Nothing,
            Poll,
            ExpirePending,
        }
        let act = {
            let mut st = lock(&core.status);
            let e = st.entry(r.device_id.clone()).or_default();
            match r.trust_state {
                TrustState::Pending => {
                    let since = *e.pending_since_ms.get_or_insert(now);
                    if e.in_flight {
                        Act::Nothing
                    } else if now.saturating_sub(since) >= crate::peers::store::PENDING_CONFIRM_WINDOW_MS {
                        // 창이 지났다 — 시도 없이도 판정(§6.2 P5, 래치 아님: 사용자가 다시 페어링).
                        Act::ExpirePending
                    } else if now >= e.next_due_ms {
                        e.next_due_ms = now + PENDING_RETRY_MS;
                        Act::Poll
                    } else {
                        Act::Nothing
                    }
                }
                TrustState::Trusted if r.perm_me_to_peer.rank() > PermLevel::None.rank() => {
                    if now >= e.next_due_ms && !e.in_flight {
                        e.next_due_ms = now + interval;
                        Act::Poll
                    } else {
                        Act::Nothing
                    }
                }
                _ => Act::Nothing,
            }
        };
        match act {
            Act::Poll => spawn_poll(core, &r.device_id),
            Act::ExpirePending => apply_pending(core, &r.device_id, PendingEvent::Tick),
            Act::Nothing => {}
        }
    }
    lock(&core.status).retain(|k, _| live.contains(k));
}

/// 화면용 상태 사본.
pub fn status_of(core: &PeerCore, device_id: &str) -> DeviceStatus {
    lock(&core.status).get(device_id).cloned().unwrap_or_default()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn host_port_split() {
        assert_eq!(split_host_port("100.64.1.2"), ("100.64.1.2", None));
        assert_eq!(split_host_port("100.64.1.2:46411"), ("100.64.1.2", Some(46411)));
        assert_eq!(split_host_port("pc-name.tailnet.ts.net"), ("pc-name.tailnet.ts.net", None));
        assert_eq!(split_host_port("pc-name:46412"), ("pc-name", Some(46412)));
        assert_eq!(split_host_port("[fd7a::1]:46410"), ("fd7a::1", Some(46410)));
        assert_eq!(split_host_port("fd7a::1"), ("fd7a::1", None));
    }
}
