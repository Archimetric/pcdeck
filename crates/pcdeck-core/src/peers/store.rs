//! 내 기기 DB 읽기·쓰기 (R5-T4 — 03 §4.3 `devices`·`pairing_attempts`, PAIRING-SPEC v0.2.3 §6.2 P5·§4.6·§7.3 ④·§9·§12.3).
//!
//! 지키는 규칙
//! - **권한·스위치 열(`perm_peer_to_me`·`allow_remote_cleanup`·`allow_remote_power`)을 쓰는 SQL 은 이 파일의 `write_guarded`
//!   한 곳뿐이다**(사양 §9 "스위치 열을 쓰는 SQL 이 한 곳", §15 G-7 — 정적 시험 `peers_store.rs`). 그 함수에 닿는 길은 검사가 붙은
//!   [`write_permission`](받는 쪽 화면·페어링 성공)과 해제(§12.1 — `'none'`·0 으로 내리기만)뿐이다. 새 행 INSERT 는 이 열들을
//!   적지 않고(DDL 기본값 `'none'`·0) 같은 트랜잭션에서 [`write_permission`] 을 부른다.
//!   스위치는 `control` 일 때만 켤 수 있고, 권한을 `relay`·`view` 로 낮추면 같은 쓰기에서 0 이 된다(사양 §9 조건 행).
//! - 해제(사양 §12.1 의 1 — [`revoke_device`]·`pending` 확인 실패·[새 열쇠 만들기])는 같은 열 바꾸기 하나로: `revoked`, 권한 둘 다
//!   `'none'`, 스위치 0, `is_hq=0`, 주소·MAC NULL, 공개 키·`device_id`·이름은 남김.
//! - 권한 비교는 [`PermLevel::rank`] 순위로만(N-12). SQL 에서 권한 문자열을 크기 비교하지 않는다.
//! - **페어링 성공 트랜잭션에서 그 쌍의 `last_msg_counter_in`·`last_msg_counter_out` = 0**(새 행·되살린 행 모두 — S-02, I-P6).
//! - 상대 공개 키는 정규 표현만 저장한다(C-3 — `noise::is_canonical_public`). 자기 키와 같은 상대 키는 거부.
//! - 상대가 준 이름은 [`PeerText`](정규화 끝난 값)로만 받는다(§21 — DB 에 정규화 값만).
//! - 상태 전이 UPDATE 는 `WHERE trust_state = '<기대 상태>'` 조건부 — 늦게 도착한 타이머·응답이 다른 상태를 덮지 않는다.
//!
//! `pending`(사양 §4.6 O-4 ⓐ, CTO 결정): 조이너는 `ack` 를 보낸 뒤 행을 `pending` 으로 저장하고([`record_pairing_success`] 의
//! `PairingRole::Joiner`), 첫 IK 요청이 성공하면 `trusted`, 확인 창(1분) 안에 성공하지 못하면 `revoked`(행 유지).
//! 판정은 순수 함수 [`pending_decision`](경과 시간 주입)이고 저장은 [`apply_pending_decision`].
//! **1분의 기준 시각**: 단조 시계(`GetTickCount64` — 사양 §4.4 S-07)로 잰 "이 코어 프로세스가 그 기기의 확인 창을 연 시각".
//! 단조 시계는 재시작에서 이어지지 않으므로 **재시작 뒤 `pending` 행은 그 프로세스의 첫 확인 시도부터 다시 1분**을 받는다
//! (`pending` 은 소켓 조건·다시 찾기 태그·`K_loc` 에서 빠져 있어 창이 다시 열려도 노출이 늘지 않는다 — 재시작해도 남는 것이
//! 메모리 보류안 ⓑ 를 고르지 않은 이유). 벽시계 `paired_at_ms` 는 기록용이다.

use rusqlite::{Connection, OptionalExtension, params};
use std::fmt;

use super::Permission;
use super::crypto::cng;
use super::crypto::noise::is_canonical_public;
use super::text::PeerText;
use super::types::{
    Allows, PairingResult, PairingRole, PeerEventName, PermLevel, RejectReason, Transport, TrustState,
};
use crate::event_log::{self, Actor, EventKind, EventLogError, EventRecord, Level};
use crate::settings::{self, store as settings_store};

/// 자기 행 `key_ref` — 값이 아니라 위치 이름(사양 §3.1 DB 행).
pub const SELF_KEY_REF: &str = "file:keys/device.key";
/// `pending` 확인 창(사양 §4.6 — "1분 안에").
pub const PENDING_CONFIRM_WINDOW_MS: u64 = 60_000;
/// `pairing_attempts` 보존(03 §4.2 — 90일).
pub const PAIRING_ATTEMPTS_RETENTION_MS: i64 = 90 * 24 * 60 * 60 * 1000;

#[derive(Debug)]
pub enum StoreError {
    Sqlite(rusqlite::Error),
    EventLog(EventLogError),
    /// 해시 계산 실패(CNG).
    Crypto(super::crypto::CryptoError),
    /// 상대 공개 키가 정규 표현이 아니다(C-3).
    NonCanonicalKey,
    /// 상대 공개 키가 이 PC 자신의 키다(자기 자신과의 페어링·반사).
    SelfKey,
    /// 그 기기 행이 없다.
    NoSuchDevice,
    /// 자기 행에는 권한·스위치를 쓰지 않는다.
    SelfRow,
    /// 해제된 기기의 권한·스위치는 바꾸지 않는다(다시 연결하면 새로 정한다).
    NotActive,
    /// 스위치는 `control` 권한일 때만 켤 수 있다(사양 §9).
    SwitchNeedsControl,
    /// 자기 행이 이미 있다(첫 키 생성은 한 번뿐).
    SelfRowExists,
    /// 자기 행이 없다.
    NoSelfRow,
    /// DB 값이 어휘 밖이다(CHECK 가 막으므로 손상).
    BadStoredValue(&'static str),
}

impl fmt::Display for StoreError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            // 기록·진단용(화면 문구는 `PeerError` 로 바꿔 낸다)
            StoreError::Sqlite(e) => write!(f, "DB error: {e}"),
            StoreError::EventLog(e) => write!(f, "event log error: {e}"),
            StoreError::Crypto(e) => write!(f, "hash error: {e}"),
            StoreError::NonCanonicalKey => f.write_str("peer public key is not in canonical form"),
            StoreError::SelfKey => f.write_str("peer public key equals this PC's key"),
            StoreError::NoSuchDevice => f.write_str("no such device"),
            StoreError::SelfRow => f.write_str("this PC's own row"),
            StoreError::NotActive => f.write_str("device is disconnected"),
            StoreError::SwitchNeedsControl => f.write_str("the switch needs the control permission first"),
            StoreError::SelfRowExists => f.write_str("this PC's device row already exists"),
            StoreError::NoSelfRow => f.write_str("this PC's device row is missing"),
            StoreError::BadStoredValue(col) => write!(f, "DB value of {col} is out of vocabulary"),
        }
    }
}

impl std::error::Error for StoreError {}

impl From<rusqlite::Error> for StoreError {
    fn from(e: rusqlite::Error) -> Self {
        StoreError::Sqlite(e)
    }
}

impl From<EventLogError> for StoreError {
    fn from(e: EventLogError) -> Self {
        StoreError::EventLog(e)
    }
}

impl From<super::crypto::CryptoError> for StoreError {
    fn from(e: super::crypto::CryptoError) -> Self {
        StoreError::Crypto(e)
    }
}

/// `device_id = hex(SHA-256(공개 키)[0..16])` — 32글자 소문자 16진(사양 §3.1, 03 §4.3 주석).
pub fn device_id_of(public_key: &[u8; 32]) -> Result<String, StoreError> {
    let digest = cng::sha256(&[public_key])?;
    let mut out = String::with_capacity(32);
    for b in &digest[..16] {
        out.push_str(&format!("{b:02x}"));
    }
    Ok(out)
}

/// `devices` 한 행(화면·처리 순서가 쓰는 열).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct DeviceRow {
    pub device_id: String,
    pub display_name: String,
    pub is_self: bool,
    pub is_hq: bool,
    pub public_key: [u8; 32],
    pub trust_state: TrustState,
    pub perm_peer_to_me: PermLevel,
    pub perm_me_to_peer: PermLevel,
    pub allows: Allows,
    pub transport: Transport,
    pub last_address: Option<String>,
    pub manual_address: Option<String>,
    pub paired_at_ms: Option<i64>,
    pub revoked_at_ms: Option<i64>,
    pub last_msg_counter_in: i64,
    pub last_msg_counter_out: i64,
}

const DEVICE_COLS: &str = "device_id, display_name, is_self, is_hq, public_key, trust_state, perm_peer_to_me, perm_me_to_peer, \
     allow_remote_cleanup, allow_remote_power, transport, last_address, manual_address, paired_at_ms, revoked_at_ms, \
     last_msg_counter_in, last_msg_counter_out";

fn device_from_row(r: &rusqlite::Row<'_>) -> rusqlite::Result<Result<DeviceRow, StoreError>> {
    let pk: Vec<u8> = r.get(4)?;
    let state: String = r.get(5)?;
    let p2m: String = r.get(6)?;
    let m2p: String = r.get(7)?;
    let transport: String = r.get(10)?;
    let parsed = (|| {
        let public_key: [u8; 32] = pk.as_slice().try_into().map_err(|_| StoreError::BadStoredValue("public_key"))?;
        Ok(DeviceRow {
            device_id: r.get(0)?,
            display_name: r.get(1)?,
            is_self: r.get::<_, i64>(2)? == 1,
            is_hq: r.get::<_, i64>(3)? == 1,
            public_key,
            trust_state: TrustState::parse(&state).ok_or(StoreError::BadStoredValue("trust_state"))?,
            perm_peer_to_me: PermLevel::parse(&p2m).ok_or(StoreError::BadStoredValue("perm_peer_to_me"))?,
            perm_me_to_peer: PermLevel::parse(&m2p).ok_or(StoreError::BadStoredValue("perm_me_to_peer"))?,
            allows: Allows { cleanup: r.get::<_, i64>(8)? == 1, power: r.get::<_, i64>(9)? == 1 },
            transport: Transport::parse(&transport).ok_or(StoreError::BadStoredValue("transport"))?,
            last_address: r.get(11)?,
            manual_address: r.get(12)?,
            paired_at_ms: r.get(13)?,
            revoked_at_ms: r.get(14)?,
            last_msg_counter_in: r.get(15)?,
            last_msg_counter_out: r.get(16)?,
        })
    })();
    Ok(parsed)
}

fn query_device(conn: &Connection, where_sql: &str, arg: &dyn rusqlite::ToSql) -> Result<Option<DeviceRow>, StoreError> {
    let sql = format!("SELECT {DEVICE_COLS} FROM devices WHERE {where_sql}");
    match conn.query_row(&sql, [arg], device_from_row).optional()? {
        Some(row) => row.map(Some),
        None => Ok(None),
    }
}

pub fn load_device(conn: &Connection, device_id: &str) -> Result<Option<DeviceRow>, StoreError> {
    query_device(conn, "device_id = ?1", &device_id)
}

pub fn load_by_public_key(conn: &Connection, public_key: &[u8; 32]) -> Result<Option<DeviceRow>, StoreError> {
    query_device(conn, "public_key = ?1", &public_key.to_vec())
}

/// 이 PC 자신의 행(`is_self=1`, `trust_state='self'`).
pub fn load_self(conn: &Connection) -> Result<Option<DeviceRow>, StoreError> {
    query_device(conn, "is_self = ?1", &1i64)
}

/// 모든 기기 행(자기 행 포함, rowid 순).
pub fn load_all(conn: &Connection) -> Result<Vec<DeviceRow>, StoreError> {
    let mut st = conn.prepare(&format!("SELECT {DEVICE_COLS} FROM devices ORDER BY rowid"))?;
    let rows: Vec<Result<DeviceRow, StoreError>> = st.query_map([], device_from_row)?.collect::<rusqlite::Result<_>>()?;
    rows.into_iter().collect()
}

/// 자기 행을 만든다(첫 키 생성 — `keys::create_first` 가 키 파일을 쓴 뒤 부른다). 이미 있으면 [`StoreError::SelfRowExists`].
/// `display_name` 은 이 PC 의 이름(상대가 준 글자가 아님).
pub fn insert_self_row(conn: &Connection, public_key: &[u8; 32], display_name: &str) -> Result<String, StoreError> {
    if load_self(conn)?.is_some() {
        return Err(StoreError::SelfRowExists);
    }
    let id = device_id_of(public_key)?;
    conn.execute(
        "INSERT INTO devices (device_id, display_name, is_self, public_key, key_ref, trust_state) VALUES (?1, ?2, 1, ?3, ?4, 'self')",
        params![id, display_name, public_key.to_vec(), SELF_KEY_REF],
    )?;
    Ok(id)
}

/// **권한·스위치 열을 쓰는 유일한 SQL**(사양 §9·§15 G-7). 받는 쪽 화면(IF-09 `peers.set_allow`·승인 창)과 페어링 성공
/// 트랜잭션만 부른다 — 기기 간 메시지 경로에는 이 함수를 부르는 곳이 없다(T6 정적 검사 대상).
///
/// 규칙: 자기 행·해제된 행 거부, 스위치를 켜려면 `perm == control`(아니면 [`StoreError::SwitchNeedsControl`] — 아무것도 쓰지
/// 않음), `perm` 이 `control` 이 아니면 두 스위치를 0 으로 쓴다(권한을 낮추면 스위치도 내린다).
pub fn write_permission(conn: &Connection, device_id: &str, perm: PermLevel, allows: Allows) -> Result<Allows, StoreError> {
    let row = load_device(conn, device_id)?.ok_or(StoreError::NoSuchDevice)?;
    if row.is_self || row.trust_state == TrustState::SelfDevice {
        return Err(StoreError::SelfRow);
    }
    if !matches!(row.trust_state, TrustState::Trusted | TrustState::Pending) {
        return Err(StoreError::NotActive);
    }
    let is_control = perm.rank() == PermLevel::Control.rank();
    if !is_control && (allows.cleanup || allows.power) {
        return Err(StoreError::SwitchNeedsControl);
    }
    let stored = if is_control { allows } else { Allows::OFF };
    write_guarded(conn, device_id, perm, stored)?;
    Ok(stored)
}

/// 감시 열 쓰기 SQL 의 유일한 자리. 공개 경로는 [`write_permission`](검사 포함)과 해제([`revoke_row`] — 권한 `'none'`·스위치 0)뿐.
fn write_guarded(conn: &Connection, device_id: &str, perm: PermLevel, allows: Allows) -> Result<(), StoreError> {
    conn.execute(
        "UPDATE devices SET perm_peer_to_me = ?2, allow_remote_cleanup = ?3, allow_remote_power = ?4 WHERE device_id = ?1",
        params![device_id, perm.as_str(), i64::from(allows.cleanup), i64::from(allows.power)],
    )?;
    Ok(())
}

/// 사양 §12.1 의 1 단계 열 바꾸기(한 행): `revoked`·`revoked_at_ms`, 권한 둘 다 `'none'`, 스위치 0, `is_hq=0`, 주소·MAC
/// (`last_address`·`manual_address`·`mac_addresses_json`) NULL. `public_key`·`device_id`·`display_name` 은 남긴다(이후 그 키에
/// `REVOKED` 를 답하고 기록을 읽을 수 있게). `expect_state` 가 있으면 그 상태일 때만 바꾼다. 반환 = 바꿨는가.
fn revoke_row(conn: &Connection, device_id: &str, expect_state: Option<TrustState>, now_ms: i64) -> Result<bool, StoreError> {
    let sql = "UPDATE devices SET trust_state = 'revoked', revoked_at_ms = ?2, perm_me_to_peer = 'none', is_hq = 0, \
               last_address = NULL, manual_address = NULL, mac_addresses_json = NULL \
               WHERE device_id = ?1 AND is_self = 0 AND trust_state IN ('trusted', 'pending') AND (?3 IS NULL OR trust_state = ?3)";
    let n = conn.execute(sql, params![device_id, now_ms, expect_state.map(TrustState::as_str)])?;
    if n == 1 {
        write_guarded(conn, device_id, PermLevel::None, Allows::OFF)?;
    }
    Ok(n == 1)
}

/// [연결 끊기](사양 §12.1 의 1) 또는 상대에게 해제당함(§12.2 — `by_peer`) — 한 트랜잭션: 열 바꾸기 + `peer_event`
/// (`revoked` / `revoked_by_peer`). 연결 닫기·`K_loc` 캐시·`unpair_notice`·소켓 조건 재평가(§12.1 의 2~4)는 T6. 반환 = 바꿨는가
/// (이미 해제된 행이면 거짓, 기록 없음).
pub fn revoke_device(conn: &mut Connection, device_id: &str, by_peer: bool, now_ms: i64) -> Result<bool, StoreError> {
    let tx = conn.transaction()?;
    if !revoke_row(&tx, device_id, None, now_ms)? {
        return Ok(false);
    }
    let (actor, event) = if by_peer {
        (Actor::Remote, PeerEventName::RevokedByPeer)
    } else {
        (Actor::User, PeerEventName::Revoked)
    };
    let mut rec = EventRecord::new(EventKind::PeerEvent, Level::Info, actor, now_ms)
        .subject(format!("device:{device_id}"))
        .detail("event", event.as_str());
    if by_peer {
        rec = rec.device(device_id);
    }
    event_log::write(&tx, &rec)?;
    tx.commit()?;
    Ok(true)
}

/// 페어링 성공으로 저장할 상대(사양 §6.2 P5).
#[derive(Clone, Debug)]
pub struct PairedPeer<'a> {
    pub public_key: [u8; 32],
    /// 코드 확인 뒤 `hello` 로 받은 이름(§21 정규화 값).
    pub display_name: &'a PeerText,
    pub app_version: Option<&'a PeerText>,
    pub transport: Transport,
    pub manual_address: Option<&'a str>,
    pub last_address: Option<&'a str>,
    /// 이 PC 사용자가 승인 창에서 고른 단계(상대가 이 PC 에 할 수 있는 것).
    pub perm_peer_to_me: Permission,
    /// 상대가 준 단계(`approve`/`commit` 의 `perm_granted`).
    pub perm_me_to_peer: Permission,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PairingSaved {
    pub device_id: String,
    pub trust_state: TrustState,
    /// 같은 공개 키의 옛 행을 되살렸는가(새 행이면 `None`, 아니면 그 행의 이전 상태).
    pub previous_state: Option<TrustState>,
}

/// 페어링 성공 저장 — 한 트랜잭션(사양 §6.2 P5):
/// `devices` 새 행 또는 같은 공개 키 행 되살림(`revoked`·`trusted`·`pending` 무엇이든) + **카운터 in·out = 0** +
/// 권한([`write_permission`], 스위치 0) + `pairing_attempts.result='approved'`·`device_id` + `peer_event{event:'paired'}`.
/// 호스트(`ack` 받은 뒤) = `trusted`, 조이너(`commit` 받고 `ack` 보낸 뒤) = `pending`(사양 §4.6).
pub fn record_pairing_success(
    conn: &mut Connection,
    role: PairingRole,
    attempt_id: Option<i64>,
    peer: &PairedPeer<'_>,
    now_ms: i64,
) -> Result<PairingSaved, StoreError> {
    if !is_canonical_public(&peer.public_key) {
        return Err(StoreError::NonCanonicalKey);
    }
    let state = match role {
        PairingRole::Host => TrustState::Trusted,
        PairingRole::Joiner => TrustState::Pending,
    };
    let tx = conn.transaction()?;
    if let Some(me) = load_self(&tx)?
        && me.public_key == peer.public_key
    {
        return Err(StoreError::SelfKey);
    }
    let existing = load_by_public_key(&tx, &peer.public_key)?;
    let device_id = match &existing {
        Some(row) if row.is_self => return Err(StoreError::SelfKey),
        Some(row) => {
            tx.execute(
                "UPDATE devices SET display_name = ?2, trust_state = ?3, perm_me_to_peer = ?4, transport = ?5, manual_address = ?6, \
                 last_address = COALESCE(?7, last_address), app_version = COALESCE(?8, app_version), paired_at_ms = ?9, \
                 revoked_at_ms = NULL, last_msg_counter_in = 0, last_msg_counter_out = 0 WHERE device_id = ?1",
                params![
                    row.device_id,
                    peer.display_name.as_str(),
                    state.as_str(),
                    PermLevel::from_permission(peer.perm_me_to_peer).as_str(),
                    peer.transport.as_str(),
                    peer.manual_address,
                    peer.last_address,
                    peer.app_version.map(PeerText::as_str),
                    now_ms,
                ],
            )?;
            row.device_id.clone()
        }
        None => {
            let id = device_id_of(&peer.public_key)?;
            tx.execute(
                "INSERT INTO devices (device_id, display_name, public_key, trust_state, perm_me_to_peer, transport, manual_address, \
                 last_address, app_version, paired_at_ms, last_msg_counter_in, last_msg_counter_out) \
                 VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, 0, 0)",
                params![
                    id,
                    peer.display_name.as_str(),
                    peer.public_key.to_vec(),
                    state.as_str(),
                    PermLevel::from_permission(peer.perm_me_to_peer).as_str(),
                    peer.transport.as_str(),
                    peer.manual_address,
                    peer.last_address,
                    peer.app_version.map(PeerText::as_str),
                    now_ms,
                ],
            )?;
            id
        }
    };
    write_permission(&tx, &device_id, PermLevel::from_permission(peer.perm_peer_to_me), Allows::OFF)?;
    if let Some(id) = attempt_id {
        tx.execute(
            "UPDATE pairing_attempts SET result = 'approved', device_id = ?2, finished_at_ms = ?3 WHERE id = ?1",
            params![id, device_id, now_ms],
        )?;
    }
    let rec = EventRecord::new(EventKind::PeerEvent, Level::Info, Actor::User, now_ms)
        .subject(format!("device:{device_id}"))
        .detail("event", PeerEventName::Paired.as_str());
    event_log::write(&tx, &rec)?;
    tx.commit()?;
    Ok(PairingSaved { device_id, trust_state: state, previous_state: existing.map(|r| r.trust_state) })
}

/// 같은 공개 키로 전에 연결을 끊은 기기면 그 시각(승인 창 "이 기기는 <날짜>에 연결을 끊었던 기기입니다" — 사양 §6.2 P4).
pub fn revoked_at_for_key(conn: &Connection, public_key: &[u8; 32]) -> Result<Option<i64>, StoreError> {
    Ok(load_by_public_key(conn, public_key)?.filter(|r| r.trust_state == TrustState::Revoked).and_then(|r| r.revoked_at_ms))
}

// ---- pending 전이(사양 §4.6 O-4) ----

/// `pending` 행에 일어난 일.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PendingEvent {
    /// 첫 IK 요청이 성공했다(상대가 인증된 응답을 줌 — 상대가 이 PC 를 저장했다는 증거).
    RequestSucceeded,
    /// 상대가 인증된 경로로 `REVOKED` 를 알렸다.
    PeerSaidRevoked,
    /// 시도가 실패했다(무응답·연결 실패·모르는 키로 닫힘).
    AttemptFailed,
    /// 시간만 흘렀다(타이머).
    Tick,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PendingDecision {
    BecomeTrusted,
    BecomeRevoked,
    StayPending,
}

/// 순수 판정. `elapsed_ms` = 확인 창을 연 뒤 단조 시계 경과(머리말 "1분의 기준 시각").
/// 성공은 언제 오든 `trusted`(인증된 증거), 상대의 `REVOKED` 는 바로 `revoked`, 실패·타이머는 창(60초)이 다 지나야 `revoked`
/// — 창 안의 일시 실패로 정상 페어링을 잃지 않는다. 경계: 59,999 ms = 대기, 60,000 ms = 해제.
pub const fn pending_decision(event: PendingEvent, elapsed_ms: u64) -> PendingDecision {
    match event {
        PendingEvent::RequestSucceeded => PendingDecision::BecomeTrusted,
        PendingEvent::PeerSaidRevoked => PendingDecision::BecomeRevoked,
        PendingEvent::AttemptFailed | PendingEvent::Tick => {
            if elapsed_ms >= PENDING_CONFIRM_WINDOW_MS {
                PendingDecision::BecomeRevoked
            } else {
                PendingDecision::StayPending
            }
        }
    }
}

/// 판정을 저장한다. 행이 아직 `pending` 일 때만 바뀐다(조건부 UPDATE) — 반환 = 실제로 바꿨는가.
pub fn apply_pending_decision(
    conn: &Connection,
    device_id: &str,
    decision: PendingDecision,
    now_ms: i64,
) -> Result<bool, StoreError> {
    let n = match decision {
        PendingDecision::StayPending => 0,
        PendingDecision::BecomeTrusted => conn.execute(
            "UPDATE devices SET trust_state = 'trusted', last_seen_at_ms = ?2 WHERE device_id = ?1 AND trust_state = 'pending'",
            params![device_id, now_ms],
        )?,
        // §12.1 의 열 바꾸기와 같은 꼴(권한 'none'·스위치 0·주소 NULL). 기록은 남기지 않는다 — 확인 실패는 화면 문구
        // "연결이 확인되지 않았습니다 — 다시 연결하세요" 로 알린다(§6.2 P5).
        PendingDecision::BecomeRevoked => usize::from(revoke_row(conn, device_id, Some(TrustState::Pending), now_ms)?),
    };
    Ok(n == 1)
}

// ---- 봉투 카운터(사양 §7.3 ④) ----

/// 보내기 **전에** +1 해 커밋한 새 카운터(디스크 영속 — 재시작해도 줄지 않음). 활성(`trusted`·`pending`) 기기만.
pub fn next_counter_out(conn: &Connection, device_id: &str) -> Result<i64, StoreError> {
    conn.query_row(
        "UPDATE devices SET last_msg_counter_out = last_msg_counter_out + 1 \
         WHERE device_id = ?1 AND trust_state IN ('trusted', 'pending') RETURNING last_msg_counter_out",
        params![device_id],
        |r| r.get(0),
    )
    .optional()?
    .ok_or(StoreError::NoSuchDevice)
}

/// 받는 쪽 카운터 판정 결과.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CounterCheck {
    /// `counter > last_msg_counter_in` — 처리 **전에** 갱신했다.
    Accepted,
    /// `counter ≤ last_msg_counter_in` → `REPLAY`(갱신 안 함).
    Replay,
}

/// 받는 쪽: 통과하면 처리 전에 `last_msg_counter_in = counter` 로 갱신(처리 중 죽어도 다시 받지 않음). 범위(0~2^53−1) 검사는
/// 봉투 검증(T6)이 먼저 한다. 활성 기기가 아니면 [`StoreError::NoSuchDevice`].
pub fn accept_counter_in(conn: &Connection, device_id: &str, counter: i64) -> Result<CounterCheck, StoreError> {
    let n = conn.execute(
        "UPDATE devices SET last_msg_counter_in = ?2 \
         WHERE device_id = ?1 AND trust_state IN ('trusted', 'pending') AND ?2 > last_msg_counter_in",
        params![device_id, counter],
    )?;
    if n == 1 {
        return Ok(CounterCheck::Accepted);
    }
    let active: Option<i64> = conn
        .query_row(
            "SELECT 1 FROM devices WHERE device_id = ?1 AND trust_state IN ('trusted', 'pending')",
            params![device_id],
            |r| r.get(0),
        )
        .optional()?;
    if active.is_some() { Ok(CounterCheck::Replay) } else { Err(StoreError::NoSuchDevice) }
}

// ---- 상대가 준 권한(N-09) ----

/// 요청자 쪽: `state_request` 성공 응답의 `perm_granted` 로 `perm_me_to_peer` 를 맞춘다(SECURITY-REVIEW-1b N-09 — CTO 결정).
/// **표시·경로 선택용(§10.1 대행 후보), 판정에 쓰지 않는다** — 판정은 받는 쪽 ⑦. `trusted` 행만. 반환 = 값이 바뀌었는가.
pub fn update_perm_me_to_peer(conn: &Connection, device_id: &str, granted: Permission) -> Result<bool, StoreError> {
    let n = conn.execute(
        "UPDATE devices SET perm_me_to_peer = ?2 WHERE device_id = ?1 AND trust_state = 'trusted' AND perm_me_to_peer <> ?2",
        params![device_id, PermLevel::from_permission(granted).as_str()],
    )?;
    Ok(n == 1)
}

// ---- [새 열쇠 만들기] (사양 §3.1·§12.3, 03 P-26) ----

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct KeyReplaced {
    /// 옛 자기 행 id(자기 행이 없던 경우 — 첫 생성 중 끊겨 키 파일만 손상돼 남은 경우 — `None`).
    pub old_device_id: Option<String>,
    pub new_device_id: String,
    /// `revoked` 로 바꾼 연결 기기 수(`trusted`·`pending`).
    pub revoked: usize,
}

/// DB 쪽 키 교체 — 한 트랜잭션: 모든 연결 기기(`trusted`·`pending`) → `revoked` + 자기 행의 `device_id`·`public_key` 를 새 키로 +
/// `peer_event{event:'key_replaced'}`. `keys::replace_unreadable` 가 새 키 파일을 쓴 **뒤에** 부른다(이 순서라 중간에 끊겨도
/// 다음 시작은 "파일 ≠ 자기 행" = 읽을 수 없음 상태로 돌아가 버튼을 다시 누를 수 있다 — 출구 없는 래치 없음).
///
/// 자기 `device_id` 는 기본 키이고 자식 테이블(외래 키)이 가리킬 수 있다. 자기 id 를 가리키는 자식 행은 설계상 없지만(원격 행위자·
/// 요청 기기 열은 상대 기기를 가리킨다) 있더라도 교체가 막히지 않게, 지연 FK 검사 아래에서 그 자식 값도 새 id 로 옮긴다(같은 PC).
/// 자기 행이 없으면(첫 생성 중 끊겨 손상된 키 파일만 남은 경우) `display_name_if_missing` 으로 새로 만든다.
pub fn replace_self_key(
    conn: &mut Connection,
    new_public_key: &[u8; 32],
    display_name_if_missing: &str,
    now_ms: i64,
) -> Result<KeyReplaced, StoreError> {
    let new_id = device_id_of(new_public_key)?;
    let tx = conn.transaction()?;
    if let Some(other) = load_by_public_key(&tx, new_public_key)?
        && !other.is_self
    {
        return Err(StoreError::SelfKey);
    }
    let me = load_self(&tx)?;
    // §12.3: 연결 기기(`trusted`, 그리고 확인 전 `pending`)를 §12.1 처럼 해제. 상대에게 `unpair_notice` 는 보내지 않는다
    // (키를 읽을 수 없어 IK 를 할 수 없다 — 상대들은 다음 연결에서 모르는 키로 무응답을 받는다).
    let active: Vec<String> = {
        let mut st = tx.prepare("SELECT device_id FROM devices WHERE is_self = 0 AND trust_state IN ('trusted', 'pending') ORDER BY rowid")?;
        st.query_map([], |r| r.get(0))?.collect::<rusqlite::Result<_>>()?
    };
    let mut revoked = 0;
    for id in &active {
        revoked += usize::from(revoke_row(&tx, id, None, now_ms)?);
    }
    match &me {
        None => {
            insert_self_row(&tx, new_public_key, display_name_if_missing)?;
        }
        Some(me) if me.device_id != new_id => {
            tx.execute_batch("PRAGMA defer_foreign_keys = ON;")?;
            tx.execute(
                "UPDATE devices SET device_id = ?2, public_key = ?3 WHERE device_id = ?1 AND is_self = 1",
                params![me.device_id, new_id, new_public_key.to_vec()],
            )?;
            for (table, column) in device_fk_children(&tx)? {
                tx.execute(
                    &format!("UPDATE \"{table}\" SET \"{column}\" = ?2 WHERE \"{column}\" = ?1"),
                    params![me.device_id, new_id],
                )?;
            }
        }
        Some(_) => {}
    }
    let rec = EventRecord::new(EventKind::PeerEvent, Level::Warn, Actor::User, now_ms)
        .subject(format!("device:{new_id}"))
        .detail("event", PeerEventName::KeyReplaced.as_str());
    event_log::write(&tx, &rec)?;
    tx.commit()?;
    Ok(KeyReplaced { old_device_id: me.map(|m| m.device_id), new_device_id: new_id, revoked })
}

/// `devices(device_id)` 를 가리키는 (테이블, 열) 전부 — 스키마에서 읽는다(목록을 손으로 들고 다니지 않게).
fn device_fk_children(conn: &Connection) -> Result<Vec<(String, String)>, StoreError> {
    let mut tables = conn.prepare("SELECT name FROM sqlite_master WHERE type = 'table' AND name NOT LIKE 'sqlite_%'")?;
    let names: Vec<String> = tables.query_map([], |r| r.get(0))?.collect::<rusqlite::Result<_>>()?;
    let mut out = Vec::new();
    for t in names {
        let mut fk = conn.prepare("SELECT \"table\", \"from\" FROM pragma_foreign_key_list(?1)")?;
        let rows: Vec<(String, String)> =
            fk.query_map([&t], |r| Ok((r.get(0)?, r.get(1)?)))?.collect::<rusqlite::Result<_>>()?;
        for (parent, from) in rows {
            if parent == "devices" {
                out.push((t.clone(), from));
            }
        }
    }
    Ok(out)
}

// ---- pairing_attempts ----

/// 페어링 시도 행(대기 시작·조이너 시작 — 사양 §6.2 P0·P1). 반환 = 행 id.
pub fn start_attempt(
    conn: &Connection,
    role: PairingRole,
    started_at_ms: i64,
    expires_at_ms: i64,
    peer_address: Option<&str>,
) -> Result<i64, StoreError> {
    conn.execute(
        "INSERT INTO pairing_attempts (role, started_at_ms, expires_at_ms, peer_address) VALUES (?1, ?2, ?3, ?4)",
        params![role.as_str(), started_at_ms, expires_at_ms, peer_address],
    )?;
    Ok(conn.last_insert_rowid())
}

/// 상대가 스스로 밝힌 이름(확인 안 된 값 — 정규화 값만, §21).
pub fn set_attempt_peer_label(conn: &Connection, attempt_id: i64, label: &PeerText) -> Result<(), StoreError> {
    conn.execute("UPDATE pairing_attempts SET peer_label = ?2 WHERE id = ?1", params![attempt_id, label.as_str()])?;
    Ok(())
}

/// 틀린 횟수 +1(사양 §6.2 P3 통일 규칙 — 첫 `n` 공개 뒤 끝난 실행). 반환 = 새 횟수.
pub fn record_wrong_code(conn: &Connection, attempt_id: i64) -> Result<i64, StoreError> {
    conn.query_row(
        "UPDATE pairing_attempts SET wrong_code_count = wrong_code_count + 1 WHERE id = ?1 RETURNING wrong_code_count",
        params![attempt_id],
        |r| r.get(0),
    )
    .optional()?
    .ok_or(StoreError::NoSuchDevice)
}

/// 성공 밖의 끝(`rejected`·`expired`·`locked`·`cancelled`·`wrong_code`). `approved` 는 [`record_pairing_success`] 만.
pub fn finish_attempt(conn: &Connection, attempt_id: i64, result: PairingResult, now_ms: i64) -> Result<(), StoreError> {
    if matches!(result, PairingResult::Approved | PairingResult::Pending) {
        return Err(StoreError::BadStoredValue("pairing_attempts.result"));
    }
    conn.execute(
        "UPDATE pairing_attempts SET result = ?2, finished_at_ms = ?3 WHERE id = ?1",
        params![attempt_id, result.as_str(), now_ms],
    )?;
    Ok(())
}

/// `pairing_attempts` 90일 정리(03 §4.2 — `peer_address`·`peer_label` 도 함께 사라진다, 검토서 T10-20). 기준 = `started_at_ms`.
/// 지운 것이 있으면 `retention_prune{table:'pairing_attempts'}` 를 남긴다(R4 `claude::ingest::prune` 과 같은 꼴).
pub fn prune_pairing_attempts(conn: &mut Connection, now_ms: i64) -> Result<usize, StoreError> {
    let cutoff = now_ms.saturating_sub(PAIRING_ATTEMPTS_RETENTION_MS);
    let tx = conn.transaction()?;
    let n = tx.execute("DELETE FROM pairing_attempts WHERE started_at_ms < ?1", params![cutoff])?;
    if n > 0 {
        let rec = EventRecord::new(EventKind::RetentionPrune, Level::Info, Actor::System, now_ms)
            .detail("table", "pairing_attempts")
            .detail("deleted_rows", i64::try_from(n).unwrap_or(i64::MAX));
        event_log::write(&tx, &rec)?;
    }
    tx.commit()?;
    Ok(n)
}

// ---- 기록 ----

/// `peer_rejected` 1분 집계 1행(사양 §13 — 주소·키·본문 없음). 집계 창은 호출자(T5)가 관리한다.
pub fn record_rejections(conn: &Connection, reason: RejectReason, count: i64, window_sec: i64, now_ms: i64) -> Result<(), StoreError> {
    let rec = EventRecord::new(EventKind::PeerRejected, Level::Warn, Actor::System, now_ms)
        .detail("reason", reason.as_str())
        .detail("count", count)
        .detail("window_sec", window_sec);
    event_log::write(conn, &rec)?;
    Ok(())
}

// ---- 설정 `peer_port` (IF-08 소비 모듈 = peers 수신기) ----

/// 수신기(T5)가 포트를 실제로 연 **뒤에** 부른다: `peer_port` 가 적용 대기이고 `effective`(그 수신기가 쓰는 설정 값 —
/// 미정이면 빈 문자열)와 같으면 ack(IF-08 #3). 반환 = ack 했는가. 실제로 연 포트 번호(+1 재시도 결과)는 설정 값이 아니라
/// 상태·발견 응답의 `listen_port` 로 알린다(사양 §4.1).
pub fn ack_peer_port(conn: &mut Connection, effective: &str, now_ms: i64) -> Result<bool, settings::SettingError> {
    use super::types::PEER_PORT_KEY;
    let entry = settings_store::entry(conn, PEER_PORT_KEY)?;
    if entry.state != Some(settings_store::ApplyState::Pending) {
        return Ok(false);
    }
    Ok(settings_store::ack(conn, PEER_PORT_KEY, effective, settings::defs::CONSUMER_PEERS, now_ms)?
        == settings_store::AckOutcome::Applied)
}

// ---- 설정 `peer_lan_listen` (IF-08 소비 모듈 = peers 수신기, R5-T6b) ----

/// 저장 값(`"1"` = 켬, 행이 없으면 기본 = 끔). 읽지 못하면 `None` — 호출자가 정한다(시작 = 기본 끔, 설정 변경 알림 = 지금 값 유지:
/// 일시 오류 한 번에 LAN 소켓이 닫히지 않게). **읽기만 한다**(새 데이터 폴더의 DB 쓰기 0, AC-70).
pub fn read_lan_listen(conn: &Connection) -> Option<bool> {
    settings_store::entry(conn, super::types::PEER_LAN_LISTEN_KEY).ok().map(|e| e.value == "1")
}

/// 저장(`peers.set_lan_listen`·대시보드 스위치). 같은 값이면 아무것도 바꾸지 않는다(`settings::store::set`).
pub fn write_lan_listen(conn: &Connection, on: bool, now_ms: i64) -> Result<(), settings::SettingError> {
    settings_store::set(conn, super::types::PEER_LAN_LISTEN_KEY, if on { "1" } else { "0" }, now_ms).map(|_| ())
}

/// 수신기가 `effective`(지금 실행 상태의 LAN 받기)를 반영한 **뒤에** 부른다: 적용 대기이고 저장 값과 같을 때만 ack(IF-08 #3).
/// 적용 대기가 아니면(행 없음 = 기본값 포함) 아무것도 쓰지 않는다 — `settings::store::ack` 는 행이 없으면 기본값 행과 기록을
/// 만들기 때문(새 데이터 폴더 DB 쓰기 0). 반환 = ack 했는가.
pub fn ack_lan_listen(conn: &mut Connection, effective: bool, now_ms: i64) -> Result<bool, settings::SettingError> {
    use super::types::PEER_LAN_LISTEN_KEY;
    let entry = settings_store::entry(conn, PEER_LAN_LISTEN_KEY)?;
    if entry.state != Some(settings_store::ApplyState::Pending) {
        return Ok(false);
    }
    let v = if effective { "1" } else { "0" };
    Ok(settings_store::ack(conn, PEER_LAN_LISTEN_KEY, v, settings::defs::CONSUMER_PEERS, now_ms)? == settings_store::AckOutcome::Applied)
}
