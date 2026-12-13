//! 받는 쪽 처리 (R5-T6 — PAIRING-SPEC v0.2.3 §7.1·§7.2·§7.3·§8.1~§8.4·§9·§13, MASTERPLAN-R5 D-11·D-13·D-14).
//!
//! 연결 하나([`serve_link`], 머리말 `L`)가 지나는 순서 — 사양 §8.4 의 번호 그대로:
//!
//! | # | 검사 | 실패 시 | 자리 |
//! |---|---|---|---|
//! | ① | 사전 주소 판정 | 무응답 | T5 `net::tcp`(바이트 읽기 전) |
//! | ② | IK 핸드셰이크(DH 검사 포함) | 무응답, `peer_rejected{handshake}` | [`serve_link`] |
//! | ③ | 상대 키 조회: 없음 / `revoked` | 무응답(`unknown_device`) / IK 2 뒤 `REVOKED` | [`serve_link`] |
//! | ④ | 인증 뒤 주소 판정(CGNAT·고유 로컬 = `manual_address` 기기만) | 무응답(`address`) | [`serve_link`] — IK 2 를 보내기 전 |
//! | ⑤ | 봉투: `v` · 형식·중복 키·정수 범위 · `from`/`to` · 시각(**제어성만 ±10분**) · 카운터 · 기기당 초당 5건 | 오류 봉투 | [`process`] |
//! | ⑥ | 종류가 닫힌 열거형에 있는가 | `UNSUPPORTED_TYPE` | [`process`] |
//! | ⑦ | 권한(`perm_peer_to_me`, 순위 비교만 — N-12) | `PERMISSION_DENIED` | [`process`] |
//! | ⑧ | 받는 쪽 스위치 · **R5b 종류는 여기까지**(통과하면 `UNSUPPORTED_TYPE` — D-11) | `NOT_ALLOWED_BY_PEER` | [`process`] |
//! | ⑨ | 종류별 속도(깨우기 대행 대상당 30초 1회 · 이웃 확인 대상당 5초 1회) | `RATE_LIMITED` | [`process`] |
//! | ⑩ | payload(필수 필드·범위·**금지 필드** — 예: MAC 주입) | `INVALID_REQUEST` | [`process`] |
//! | ⑪ | **실행 직전 ③⑦⑧ 재검사**(S-10 — 행을 DB 에서 다시 읽음) · 실행 | `REVOKED`·`PERMISSION_DENIED`·`NOT_ALLOWED_BY_PEER`·`BUSY`·`INTERNAL` | [`process`] |
//!
//! 카운터(§7.3 ④): ⑤ 의 카운터 단계에서 통과하면 **처리 전에** `last_msg_counter_in` 을 갱신한다(T4 `accept_counter_in` 한 번 —
//! 판정과 갱신이 한 문장). 그보다 앞에서 끝난 `CLOCK_SKEW`·`INVALID_REQUEST`·`AUTH_FAILED`·`UNSUPPORTED_VERSION` 은 갱신하지 않는다.
//! 카운터 뒤의 오류(`RATE_LIMITED`·⑥~⑪)는 카운터가 이미 올라 있다 — 요청자는 보낼 때마다 새 카운터를 쓰므로 영향 없음.
//!
//! **IK 1 만으로는 어떤 상태도 바꾸지 않는다**(S-22): 인증 완료 = IK 2 를 보낸 뒤 첫 전송 메시지 복호 성공. 그 전에는 DB 쓰기 0
//! (`pending` → `trusted` 전이·카운터·기록 모두 그 뒤).
//!
//! **`REVOKED` 시점**(사양 갈림 정리 — 회차 보고): §7.2 응답에는 `re` 가 필요하므로 IK 2 를 보낸 뒤 **첫 전송 메시지를 복호하고**
//! 그 `msg_id` 로 `REVOKED` 봉투를 보낸다(§14 T-12 의 "IK 2 + REVOKED" 와 같은 관찰 — 녹음한 IK 1 재생으로는 전송 메시지를 만들
//! 수 없으므로 재생자는 IK 2 까지만 본다).
//!
//! 기록(D-14·§13): 제어성 종류의 성공·모든 종류의 오류는 `remote_request{type, result}`(행위자 = 요청 기기). `ping`·
//! `state_request`·`preset_list_request`·`neighbor_probe_request` 의 성공은 기록하지 않는다(P-11 의 하루 집계는 `event_log` kind 가
//! 아직 없어 이 회차에서 만들지 않음 — 회차 보고). 상대발 알림은 기기당 1분 1개로 합친다([`Notifier`] — S-23).

use std::collections::{HashMap, VecDeque};
use std::net::IpAddr;

use crate::error::ErrorCode;
use crate::event_log::{self, Actor, EventKind, EventRecord, Level};
use crate::json::{Object, Value};
use crate::peers::crypto::noise::{HandshakeState, PROLOGUE_LINK, Pattern, Role};
use crate::peers::net::frame::{self, FrameError};
use crate::peers::net::tcp::{AUTH_LIFETIME, IncomingConn};
use crate::peers::store::{self, CounterCheck, DeviceRow, PendingDecision, StoreError};
use crate::peers::types::{MsgType, PeerEventName, Phase, RejectReason, TrustState};
use crate::peers::wire::{self, Request, Response};
use crate::peers::{PeerCore, addr, wake};

/// 기기당 초당 요청(§4.4·03 IF-03 — 5).
pub const DEVICE_RATE_PER_SEC: usize = 5;
/// 깨우기 대행 — 대상당 30초 1회(§8.1).
pub const WAKE_RELAY_INTERVAL_MS: u64 = 30_000;
/// 이웃 확인 — 대상당 5초 1회(§8.1).
pub const PROBE_INTERVAL_MS: u64 = 5_000;
/// 종류별 대상당 속도 맵(⑨)의 항목 상한 — 간격이 지난 항목을 걷어내도 차 있으면 새 대상은 `RATE_LIMITED`.
/// 기기당 초당 5건 × 가장 긴 간격 30초 = 기기당 150항목이므로 정상 사용으로는 닿지 않는다.
pub const TARGET_MAP_CAP: usize = 4096;
/// 맵이 이 크기 이상일 때만 걷어낸다(평소 경로는 O(1)).
const TARGET_MAP_PRUNE_AT: usize = 64;
/// 상대발 알림 합치기 창(S-23 — 1분).
pub const NOTICE_MERGE_MS: u64 = 60_000;
/// 화면이 아직 가져가지 않은 알림 상한(넘으면 오래된 것부터 버린다).
pub const NOTICE_QUEUE_MAX: usize = 200;

// ---------------------------------------------------------------- 알림 (T7b 계약)

/// 화면 알림 종류. 값에 코드·키·MAC 이 없다. 출발 주소(`source`)는 화면에만 가고 기록(`event_log`)에는 넣지 않는다(§16).
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Notice {
    /// 호스트: 대기 중에 다른 PC 가 연결해 왔다 — "다른 PC(<출발 주소>) 이(가) 연결하려 합니다"(N-06: 인증 전 이름 없음).
    PairIncoming { source: String },
    /// 호스트: "누군가 잘못된 코드를 입력했습니다 — 다른 PC(<출발 주소>)"(F-05.14·N-06). `locked` = 이번에 잠겼는가.
    PairWrongCode { source: String, wrong_count: i64, locked: bool },
    /// 호스트(C-2): "코드는 맞았지만 연결이 승인되지 않았습니다 — 상대 화면을 확인하세요".
    PairCodeOkNotApproved { source: String, wrong_count: i64, locked: bool },
    /// 페어링 성공(양쪽).
    Paired,
    /// 상대발 제어성 요청을 처리했다(F-05.12) — "<요청자> 의 요청으로 <대상> 을(를) 깨웠습니다" 등. `target` = 대상 기기 id.
    RemoteRequest { type_name: &'static str, target: Option<String> },
    /// 상대가 연결을 끊었다(§12.2).
    RevokedByPeer,
    /// 상대가 메인(HQ)을 바꿨다 — [이 PC 도 맞추기](P-12, 자동 적용 안 함).
    HqAnnounced { hq_device_id: String },
    /// 조이너: 연결이 확인되지 않았다(§6.2 P5 — `pending` 1분 실패).
    PendingFailed,
    /// 연결 받기 포트를 열지 못했다(30초 뒤 자동 재시도 — §4.1).
    ListenFailed,
    /// 깨우기 결과(§10.4).
    WakeResult { outcome: &'static str, route: &'static str },
}

impl Notice {
    pub fn kind(&self) -> &'static str {
        match self {
            Notice::PairIncoming { .. } => "pair_incoming",
            Notice::PairWrongCode { .. } => "pair_wrong_code",
            Notice::PairCodeOkNotApproved { .. } => "pair_code_ok_not_approved",
            Notice::Paired => "paired",
            Notice::RemoteRequest { .. } => "remote_request",
            Notice::RevokedByPeer => "revoked_by_peer",
            Notice::HqAnnounced { .. } => "hq_announced",
            Notice::PendingFailed => "pending_failed",
            Notice::ListenFailed => "listen_failed",
            Notice::WakeResult { .. } => "wake_result",
        }
    }

    /// 1분 합치기 대상인가(S-23 — 상대발 알림). **해제당함(`RevokedByPeer`)은 상대발이지만 합치지 않는다**(R5-T8b, T8 발견 3 —
    /// 보안 관련 알림이라 늦지 않게 즉시 낸다. 같은 기기의 열린 창을 늘리거나 그 창의 "외 N건" 에 묻히지도 않는다).
    pub fn merges_per_device(&self) -> bool {
        matches!(self, Notice::RemoteRequest { .. } | Notice::HqAnnounced { .. })
    }

    /// 종류별 칸(화면 계약).
    pub fn fields(&self) -> Vec<(&'static str, Value)> {
        match self {
            Notice::PairIncoming { source } => vec![("source", Value::from(source.as_str()))],
            Notice::PairWrongCode { source, wrong_count, locked } | Notice::PairCodeOkNotApproved { source, wrong_count, locked } => {
                vec![
                    ("source", Value::from(source.as_str())),
                    ("wrong_count", Value::from(*wrong_count)),
                    ("locked", Value::from(*locked)),
                ]
            }
            Notice::RemoteRequest { type_name, target } => {
                vec![("type", Value::from(*type_name)), ("target_device_id", Value::from(target.clone()))]
            }
            Notice::HqAnnounced { hq_device_id } => vec![("hq_device_id", Value::from(hq_device_id.as_str()))],
            Notice::WakeResult { outcome, route } => vec![("outcome", Value::from(*outcome)), ("route", Value::from(*route))],
            Notice::Paired | Notice::RevokedByPeer | Notice::PendingFailed | Notice::ListenFailed => Vec::new(),
        }
    }
}

/// 화면이 가져가는 알림 한 건. `more` = 같은 기기에서 1분 창 안에 합쳐진 추가 건수("외 N건").
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct NoticeOut {
    pub notice: Notice,
    pub device_id: Option<String>,
    pub more: u32,
    /// 단조 시각(ms) — 화면 정렬용.
    pub at_ms: u64,
}

struct Window {
    start: u64,
    suppressed: u32,
    last: Option<Notice>,
}

/// 알림 대기열 + 상대발 알림 1분 합치기(S-23): 기기의 첫 알림은 바로 내고, 1분 창 안의 다음 알림들은 세기만 하다가 창이 끝나면
/// 마지막 알림 하나에 "외 N건" 을 붙여 낸다. 해제당함은 합치지 않고 늘 즉시([`Notice::merges_per_device`] — R5-T8b).
#[derive(Default)]
pub struct Notifier {
    queue: VecDeque<NoticeOut>,
    windows: HashMap<String, Window>,
}

impl Notifier {
    pub fn push(&mut self, notice: Notice, device_id: Option<&str>, now: u64) {
        if let (true, Some(d)) = (notice.merges_per_device(), device_id) {
            match self.windows.get_mut(d) {
                Some(w) if now.saturating_sub(w.start) < NOTICE_MERGE_MS => {
                    w.suppressed += 1;
                    w.last = Some(notice);
                    return;
                }
                _ => {
                    self.windows.insert(d.to_owned(), Window { start: now, suppressed: 0, last: None });
                }
            }
        }
        self.enqueue(NoticeOut { notice, device_id: device_id.map(str::to_owned), more: 0, at_ms: now });
    }

    fn enqueue(&mut self, n: NoticeOut) {
        if self.queue.len() >= NOTICE_QUEUE_MAX {
            self.queue.pop_front();
        }
        self.queue.push_back(n);
    }

    /// 끝난 창의 합친 알림을 낸다.
    pub fn tick(&mut self, now: u64) {
        let done: Vec<String> =
            self.windows.iter().filter(|(_, w)| now.saturating_sub(w.start) >= NOTICE_MERGE_MS).map(|(k, _)| k.clone()).collect();
        for d in done {
            if let Some(w) = self.windows.remove(&d)
                && w.suppressed > 0
                && let Some(last) = w.last
            {
                self.enqueue(NoticeOut { notice: last, device_id: Some(d), more: w.suppressed, at_ms: now });
            }
        }
    }

    pub fn drain(&mut self) -> Vec<NoticeOut> {
        self.queue.drain(..).collect()
    }

    /// 아직 닫히지 않은 1분 합치기 창이 있는가 — 있으면 [`Self::tick`] 이 돌아야 "외 N건" 이 나온다(R5-T6b 유휴 판정).
    pub fn has_open_windows(&self) -> bool {
        !self.windows.is_empty()
    }
}

// ---------------------------------------------------------------- 속도 제한

/// 기기당 초당 5건(⑤) · 종류별 대상당 간격(⑨). 단조 시계.
#[derive(Default)]
pub struct Limiter {
    per_device: HashMap<String, VecDeque<u64>>,
    /// (종류, 대상) → (마지막 허용 시각, 그 종류의 간격). 간격을 함께 두어 걷어낼 때 종류마다 자기 간격으로 판정한다.
    per_target: HashMap<(&'static str, String), (u64, u64)>,
}

impl Limiter {
    /// 기기당 1초 미끄럼 창.
    pub fn allow_device(&mut self, device_id: &str, now: u64) -> bool {
        let q = self.per_device.entry(device_id.to_owned()).or_default();
        while q.front().is_some_and(|t| now.saturating_sub(*t) >= 1_000) {
            q.pop_front();
        }
        if q.len() >= DEVICE_RATE_PER_SEC {
            return false;
        }
        q.push_back(now);
        true
    }

    /// `kind` 대상당 `interval_ms` 에 한 번. 대상 id 는 상대가 보낸 임의 값이라 간격이 지난 항목을 걷어내고 상한을 둔다
    /// (매번 다른 id 를 보내도 맵이 쌓이지 않는다 — [`TARGET_MAP_CAP`]).
    pub fn allow_target(&mut self, kind: &'static str, target: &str, interval_ms: u64, now: u64) -> bool {
        let k = (kind, target.to_owned());
        if self.per_target.get(&k).is_some_and(|(t, _)| now.saturating_sub(*t) < interval_ms) {
            return false;
        }
        if self.per_target.len() >= TARGET_MAP_PRUNE_AT {
            self.per_target.retain(|_, (t, iv)| now.saturating_sub(*t) < *iv);
        }
        if self.per_target.len() >= TARGET_MAP_CAP && !self.per_target.contains_key(&k) {
            return false;
        }
        self.per_target.insert(k, (now, interval_ms));
        true
    }
}

// ---------------------------------------------------------------- 연결 하나

/// 머리말 `L` 연결 하나를 처리한다(연결 스레드). 어떤 실패든 이 함수가 돌아가면 연결이 닫힌다.
pub fn serve_link(core: &PeerCore, mut conn: IncomingConn) {
    // 첫 메시지를 읽은 **뒤에** 키를 꺼낸다(R5-T8b, T10 F-4 — 머리말만 보내고 끊는 연결은 키를 꺼내지 않는다). 꺼내기도 메모리의
    // 사본에서 CNG 가져오기뿐이다(파일·DPAPI·DB 잠금 없음 — `PeerCore::load_key`).
    let msg1 = match conn.read_message() {
        Ok(m) => m,
        Err(FrameError::BadLength | FrameError::BadHeader | FrameError::TooLarge) => return conn.reject(RejectReason::Frame),
        // 머리말 뒤 침묵·EOF — 머리말 단계 실패와 같은 주소별 실패(F-3).
        Err(_) => return conn.close_idle(),
    };
    let Ok(key) = core.load_key() else { return };
    // ② IK 응답자 — 1번째 메시지(e, es, s, ss). DH 검사(전부 0·자기 키·정규 표현)는 Noise 계층.
    let Ok(mut hs) = HandshakeState::new(Pattern::Ik, Role::Responder, PROLOGUE_LINK, key.pair(), None) else { return };
    let payload = match hs.read_message(&msg1) {
        Ok(p) => p,
        Err(_) => return conn.reject(RejectReason::Handshake),
    };
    if !wire::is_proto_payload(&payload) {
        return conn.reject(RejectReason::Handshake);
    }
    let Some(rs) = hs.remote_static().copied() else { return conn.reject(RejectReason::Handshake) };
    // ③ 상대 키 조회 — 읽기만(IK 1 만으로 상태 변화 0, S-22).
    let row = match core.with_db(|db| store::load_by_public_key(db.conn(), &rs)) {
        Ok(Some(r)) if !r.is_self => r,
        Ok(_) => return conn.reject(RejectReason::UnknownDevice),
        Err(_) => return,
    };
    let revoked = row.trust_state == TrustState::Revoked;
    // ④ 인증 뒤 주소 판정 — 신뢰·확인 중 기기만(해제된 키에는 판정 없이 REVOKED 를 알린다 — ③ 이 ④ 보다 앞).
    if !revoked && !addr::post_auth(conn.range(), row.transport) {
        return conn.reject(RejectReason::Address);
    }
    let Ok(m2) = hs.write_message(wire::PROTO_PAYLOAD) else { return conn.reject(RejectReason::Handshake) };
    if conn.write_message(&m2).is_err() {
        return;
    }
    let Ok(mut tr) = hs.into_transport() else { return };
    let ct = match conn.read_message() {
        Ok(m) => m,
        Err(FrameError::BadLength | FrameError::TooLarge) => return conn.reject(RejectReason::Frame),
        Err(_) => return,
    };
    let plain = match tr.decrypt(&ct) {
        Ok(p) => p,
        // 세션 중 변조·녹음 재생 — 조용히 닫음(§7.3 ①②·§7.4).
        Err(_) => return conn.reject(RejectReason::Frame),
    };
    // 인증 완료(S-22). 여기서부터 상태를 바꿀 수 있다.
    conn.mark_authenticated(AUTH_LIFETIME);
    let live = core.register_live(&row.device_id, conn.stream());
    let Some((self_id, _)) = core.self_identity() else {
        core.unregister_live(live);
        return;
    };
    let resp = if revoked {
        let req = wire::decode_request(&plain);
        let re = req.as_ref().map(|r| r.msg_id.clone()).unwrap_or_else(|e| e.msg_id.clone().unwrap_or_else(|| wire::UNKNOWN_RE.into()));
        let ty = req.ok().and_then(|r| MsgType::parse(&r.type_name)).map_or("unknown", MsgType::as_str);
        record_request(core, &row.device_id, ty, ErrorCode::Revoked.as_str());
        Response { re, from: self_id, to: row.device_id.clone(), ts_ms: core.wall_ms(), result: Err(ErrorCode::Revoked) }
    } else {
        if row.trust_state == TrustState::Pending {
            // 상대가 인증된 요청을 보냈다 = 상대가 이 PC 를 저장했다(§4.6 O-4 — 첫 IK 요청 성공).
            let now = core.wall_ms();
            let changed =
                core.with_db(|db| store::apply_pending_decision(db.conn(), &row.device_id, PendingDecision::BecomeTrusted, now));
            if changed.unwrap_or(false) {
                core.refresh();
            }
        }
        process(core, &row, &self_id, conn.peer().ip(), &plain, &|| {})
    };
    let bytes = wire::encode_response(&resp);
    if let Ok(out) = tr.encrypt(&bytes) {
        let _ = conn.write_message(&out);
    }
    core.unregister_live(live);
}

// ---------------------------------------------------------------- 요청 처리 (⑤~⑪, 소켓 없음)

fn respond(core: &PeerCore, re: &str, self_id: &str, peer_id: &str, result: Result<Object, ErrorCode>) -> Response {
    Response { re: re.to_owned(), from: self_id.to_owned(), to: peer_id.to_owned(), ts_ms: core.wall_ms(), result }
}

/// `remote_request{type, result}` 한 행(행위자 = 요청 기기). 실패해도 처리를 막지 않는다.
fn record_request(core: &PeerCore, device_id: &str, type_name: &str, result: &str) {
    let now = core.wall_ms();
    let level = if result == "ok" { Level::Info } else { Level::Warn };
    let rec = EventRecord::new(EventKind::RemoteRequest, level, Actor::Remote, now)
        .device(device_id)
        .detail("type", type_name)
        .detail("result", result);
    core.with_db(|db| {
        let _ = event_log::write(db.conn(), &rec);
    });
}

fn peer_event(core: &PeerCore, device_id: &str, event: PeerEventName) {
    let now = core.wall_ms();
    let rec = EventRecord::new(EventKind::PeerEvent, Level::Info, Actor::Remote, now)
        .device(device_id)
        .subject(format!("device:{device_id}"))
        .detail("event", event.as_str());
    core.with_db(|db| {
        let _ = event_log::write(db.conn(), &rec);
    });
}

/// 요청 하나를 처리해 응답을 만든다(⑤~⑪). `peer` = 인증된 상대의 행(③ 통과 — `trusted`·`pending`), `self_id` = 이 PC,
/// `peer_ip` = 출발 주소(정규화). `before_execute` = ⑪ 재검사 바로 전에 부르는 이음매(운영은 아무것도 하지 않음 — 시험이 확인을
/// 기다리는 사이의 해제·권한 낮추기를 흉내 낸다, S-10).
pub fn process(
    core: &PeerCore,
    peer: &DeviceRow,
    self_id: &str,
    peer_ip: IpAddr,
    plaintext: &[u8],
    before_execute: &dyn Fn(),
) -> Response {
    // 16 KiB 초과는 형식 위반(§4.3).
    if frame::check_app_plaintext(plaintext).is_err() {
        record_request(core, &peer.device_id, "unknown", ErrorCode::InvalidRequest.as_str());
        return respond(core, wire::UNKNOWN_RE, self_id, &peer.device_id, Err(ErrorCode::InvalidRequest));
    }
    // ⑤ 봉투 — 버전·형식.
    let req = match wire::decode_request(plaintext) {
        Ok(r) => r,
        Err(e) => {
            record_request(core, &peer.device_id, "unknown", e.code.as_str());
            let re = e.msg_id.unwrap_or_else(|| wire::UNKNOWN_RE.into());
            return respond(core, &re, self_id, &peer.device_id, Err(e.code));
        }
    };
    let ty = MsgType::parse(&req.type_name);
    let ty_name = ty.map_or("unknown", MsgType::as_str);
    let fail = |code: ErrorCode| {
        record_request(core, &peer.device_id, ty_name, code.as_str());
        respond(core, &req.msg_id, self_id, &peer.device_id, Err(code))
    };
    // ⑤ from = 인증된 상대, to = 나.
    if req.from != peer.device_id || req.to != self_id {
        return fail(ErrorCode::AuthFailed);
    }
    // ⑤ 시각 — 제어성 종류만 ±10분(모르는 종류는 검사 없이 ⑥ 으로). 카운터를 갱신하지 않는다.
    if ty.is_some_and(MsgType::is_control_class) && (req.ts_ms - core.wall_ms()).abs() > crate::peers::CLOCK_SKEW_MS {
        return fail(ErrorCode::ClockSkew);
    }
    // ⑤ 카운터 — 판정과 갱신이 한 문장(처리 전에 영속).
    // 활성 행이 없을 때만 `REVOKED` — 요청 기기는 `REVOKED` 를 받으면 이 PC 를 영구 해제하므로, 이 PC 의 DB 일시 오류(잠금·I/O)는
    // 일시 오류 코드로 답한다.
    match core.with_db(|db| store::accept_counter_in(db.conn(), &peer.device_id, req.counter)) {
        Ok(CounterCheck::Accepted) => {}
        Ok(CounterCheck::Replay) => return fail(ErrorCode::Replay),
        Err(StoreError::NoSuchDevice) => return fail(ErrorCode::Revoked),
        Err(e) => return fail(local_db_error(&e)),
    }
    // ⑤ 기기당 초당 5건.
    let now = core.mono_ms();
    if !crate::peers::lock(&core.limiter).allow_device(&peer.device_id, now) {
        return fail(ErrorCode::RateLimited);
    }
    // ⑥ 닫힌 열거형.
    let Some(ty) = ty else { return fail(ErrorCode::UnsupportedType) };
    let spec = ty.spec();
    // ⑦ 권한(순위 비교만).
    if !ty.permitted(peer.perm_peer_to_me) {
        return fail(ErrorCode::PermissionDenied);
    }
    // ⑧ 스위치 — 그리고 R5b 는 여기까지(D-11).
    if let Some(sw) = spec.switch
        && !peer.allows.get(sw)
    {
        return fail(ErrorCode::NotAllowedByPeer);
    }
    if spec.phase == Phase::R5b {
        return fail(ErrorCode::UnsupportedType);
    }
    // ⑨ 종류별 속도(대상당) — 대상 id 가 형식에 맞을 때만 센다(아니면 ⑩ 이 거부).
    let target = req.payload.get("target_device_id").and_then(Value::as_str).filter(|s| wire::is_id32(s)).map(str::to_owned);
    let interval = match ty {
        MsgType::WakeRelayRequest => Some(WAKE_RELAY_INTERVAL_MS),
        MsgType::NeighborProbeRequest => Some(PROBE_INTERVAL_MS),
        _ => None,
    };
    if let (Some(iv), Some(t)) = (interval, &target)
        && !crate::peers::lock(&core.limiter).allow_target(ty.as_str(), t, iv, now)
    {
        return fail(ErrorCode::RateLimited);
    }
    // ⑩ payload.
    if !payload_ok(ty, &req.payload) {
        return fail(ErrorCode::InvalidRequest);
    }
    // ⑪ 실행 직전 ③⑦⑧ 재검사(S-10).
    before_execute();
    match core.with_db(|db| store::load_device(db.conn(), &peer.device_id)) {
        Ok(Some(r)) if matches!(r.trust_state, TrustState::Trusted | TrustState::Pending) => {
            if !ty.permitted(r.perm_peer_to_me) {
                return fail(ErrorCode::PermissionDenied);
            }
            if let Some(sw) = spec.switch
                && !r.allows.get(sw)
            {
                return fail(ErrorCode::NotAllowedByPeer);
            }
        }
        // 행이 없거나 활성이 아님 = 해제.
        Ok(_) => return fail(ErrorCode::Revoked),
        // 다시 읽지 못함 = 이 PC 의 일시 오류(해제가 아니다 — ⑤ 카운터와 같은 까닭).
        Err(e) => return fail(local_db_error(&e)),
    }
    let result = execute(core, peer, ty, &req, peer_ip);
    match &result {
        Ok(_) => {
            if ty.is_control_class() && ty != MsgType::NeighborProbeRequest {
                record_request(core, &peer.device_id, ty.as_str(), "ok");
            }
        }
        Err(code) => record_request(core, &peer.device_id, ty.as_str(), code.as_str()),
    }
    respond(core, &req.msg_id, self_id, &peer.device_id, result)
}

/// 이 PC 의 DB 오류 → 응답 코드. 잠금(다른 연결이 busy_timeout 보다 오래 쥠) = `BUSY`, 그 밖 = `INTERNAL`. 어느 쪽도 요청 기기가
/// 해제하지 않는 코드다(`REVOKED` 는 활성 행이 없을 때만).
fn local_db_error(e: &StoreError) -> ErrorCode {
    let busy = matches!(
        e,
        StoreError::Sqlite(s) if matches!(
            s.sqlite_error_code(),
            Some(rusqlite::ErrorCode::DatabaseBusy | rusqlite::ErrorCode::DatabaseLocked)
        )
    );
    if busy { ErrorCode::Busy } else { ErrorCode::Internal }
}

/// ⑩ — 종류별 payload 모양(허용 키 밖 = 거부 — 경로·규칙·MAC 필드 주입 포함).
fn payload_ok(ty: MsgType, p: &Object) -> bool {
    let only = |keys: &[&str]| p.len() == keys.len() && keys.iter().all(|k| p.contains_key(*k));
    let id = |k: &str| p.get(k).and_then(Value::as_str).is_some_and(wire::is_id32);
    match ty {
        MsgType::Ping | MsgType::StateRequest | MsgType::PresetListRequest | MsgType::UnpairNotice => p.is_empty(),
        MsgType::HqAnnounce => only(&["hq_device_id"]) && id("hq_device_id"),
        MsgType::WakeRelayRequest | MsgType::NeighborProbeRequest => only(&["target_device_id"]) && id("target_device_id"),
        MsgType::CleanupSummaryRequest => only(&["scope"]) && p.get("scope").and_then(Value::as_str) == Some("rules"),
        // R5b 종류는 ⑧ 에서 끝난다.
        MsgType::ModeApplyRequest | MsgType::ModeRevertRequest | MsgType::CleanupExecuteRequest | MsgType::PowerRequest => false,
    }
}

fn u64v(v: u64) -> Value {
    Value::from(i64::try_from(v).unwrap_or(i64::MAX))
}

/// MAC 6바이트 → `aa:bb:cc:dd:ee:ff`.
pub fn mac_string(m: &[u8; 6]) -> String {
    m.iter().map(|b| format!("{b:02x}")).collect::<Vec<_>>().join(":")
}

/// `aa:bb:cc:dd:ee:ff` → 6바이트(정확한 모양만).
pub fn parse_mac(s: &str) -> Option<[u8; 6]> {
    let parts: Vec<&str> = s.split(':').collect();
    if parts.len() != 6 {
        return None;
    }
    let mut out = [0u8; 6];
    for (o, p) in out.iter_mut().zip(parts) {
        if p.len() != 2 || !p.bytes().all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b)) {
            return None;
        }
        *o = u8::from_str_radix(p, 16).ok()?;
    }
    Some(out)
}

/// ⑪ 실행 — R5 종류만(R5b 는 ⑧ 에서 끝남).
fn execute(core: &PeerCore, peer: &DeviceRow, ty: MsgType, req: &Request, peer_ip: IpAddr) -> Result<Object, ErrorCode> {
    let obj = |pairs: Vec<(&str, Value)>| match Value::object(pairs) {
        Value::Object(o) => o,
        _ => Object::new(),
    };
    match ty {
        MsgType::Ping => Ok(obj(vec![("ts_ms", Value::from(core.wall_ms()))])),
        MsgType::StateRequest => Ok(state_payload(core, peer)),
        MsgType::PresetListRequest => {
            let presets = core.with_db(|db| -> Result<Vec<Value>, rusqlite::Error> {
                let mut st = db
                    .conn()
                    .prepare("SELECT id, name, kind, enabled FROM mode_presets WHERE kind <> 'optimize' ORDER BY id")?;
                let rows = st.query_map([], |r| {
                    Ok(Value::object([
                        ("id", Value::from(r.get::<_, i64>(0)?)),
                        ("name", Value::from(r.get::<_, String>(1)?)),
                        ("kind", Value::from(r.get::<_, String>(2)?)),
                        ("enabled", Value::from(r.get::<_, i64>(3)? == 1)),
                    ]))
                })?;
                rows.collect()
            });
            presets.map(|p| obj(vec![("presets", Value::Array(p))])).map_err(|_| ErrorCode::Internal)
        }
        MsgType::HqAnnounce => {
            // 모르는 id 는 무시(§8.1). 자동 적용하지 않는다(P-12) — 기록 + 알림만.
            let hq = req.payload.get("hq_device_id").and_then(Value::as_str).unwrap_or_default().to_owned();
            let known = core.with_db(|db| store::load_device(db.conn(), &hq)).ok().flatten().is_some();
            if known {
                peer_event(core, &peer.device_id, PeerEventName::HqAnnounced);
                core.notify(Notice::HqAnnounced { hq_device_id: hq }, Some(&peer.device_id));
            }
            Ok(Object::new())
        }
        MsgType::UnpairNotice => {
            crate::peers::revoke::revoked_by_peer(core, &peer.device_id);
            Ok(Object::new())
        }
        MsgType::WakeRelayRequest => {
            let target = req.payload.get("target_device_id").and_then(Value::as_str).unwrap_or_default().to_owned();
            let out = wake::relay(core, &target);
            let mut o = Object::new();
            match out {
                Ok(n) => {
                    o.insert("sent".into(), Value::from(true));
                    o.insert("iface_count".into(), Value::from(u32::try_from(n).unwrap_or(u32::MAX)));
                    core.notify(Notice::RemoteRequest { type_name: ty.as_str(), target: Some(target) }, Some(&peer.device_id));
                }
                Err(reason) => {
                    o.insert("sent".into(), Value::from(false));
                    o.insert("reason".into(), Value::from(reason.as_str()));
                }
            }
            let _ = peer_ip;
            Ok(o)
        }
        MsgType::NeighborProbeRequest => {
            let target = req.payload.get("target_device_id").and_then(Value::as_str).unwrap_or_default().to_owned();
            Ok(obj(vec![("powered", Value::from(wake::probe_for_peer(core, &target).as_str()))]))
        }
        MsgType::CleanupSummaryRequest => {
            let sums = core.info.cleanup_summary()?;
            let list = sums
                .iter()
                .map(|c| {
                    Value::object([
                        ("category", Value::from(c.category.as_str())),
                        ("bytes", u64v(c.bytes)),
                        ("count", u64v(c.count)),
                        ("remote_executable_bytes", u64v(c.remote_executable_bytes)),
                    ])
                })
                .collect();
            core.notify(Notice::RemoteRequest { type_name: ty.as_str(), target: None }, Some(&peer.device_id));
            // R5 에는 원격 정리 스위치를 켜는 화면이 없다 — 토큰 없이 합계만(§8.1).
            Ok(obj(vec![("by_category", Value::Array(list))]))
        }
        MsgType::ModeApplyRequest | MsgType::ModeRevertRequest | MsgType::CleanupExecuteRequest | MsgType::PowerRequest => {
            Err(ErrorCode::UnsupportedType)
        }
    }
}

/// `state_request` 응답(§8.1 + `perm_granted` — N-09). 경로·파일 이름·프로그램 이름 없음.
pub fn state_payload(core: &PeerCore, peer: &DeviceRow) -> Object {
    let snap = core.info.snapshot();
    let name = core.self_identity().map(|(_, n)| n).unwrap_or_default();
    let macs: Vec<Value> = core.env.physical_macs().iter().map(|m| Value::from(mac_string(m))).collect();
    let perm = peer.perm_peer_to_me.as_permission().map_or("view", crate::peers::wire::perm_str);
    let v = Value::object([
        ("display_name", Value::from(name)),
        // R5-T6b: 모르는 값은 null(0 으로 꾸미지 않음 — `LocalSnapshot`).
        ("commit_ratio_milli", Value::from(snap.commit_ratio_milli)),
        ("avail_phys_bytes", Value::from(snap.avail_phys_bytes.map(u64v))),
        ("disk_free_bytes", Value::from(snap.disk_free_bytes.map(u64v))),
        ("disk_total_bytes", Value::from(snap.disk_total_bytes.map(u64v))),
        ("cpu_percent", Value::from(snap.cpu_percent)),
        ("active_mode_name", Value::from(snap.active_mode_name)),
        ("uptime_ms", u64v(core.mono_ms())),
        ("app_version", Value::from(crate::APP_VERSION)),
        ("os_build", Value::from(snap.os_build)),
        ("mac_addresses", Value::Array(macs)),
        ("open_window_count", Value::from(snap.open_window_count)),
        ("protected_running", Value::from(snap.protected_running)),
        (
            "allows",
            Value::object([("cleanup", Value::from(peer.allows.cleanup)), ("power", Value::from(peer.allows.power))]),
        ),
        ("listen_port", Value::from(u32::from(core.listen_port()))),
        ("perm_granted", Value::from(perm)),
    ]);
    match v {
        Value::Object(o) => o,
        _ => Object::new(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn notifier_merges_peer_notices_per_device_for_one_minute() {
        let mut n = Notifier::default();
        n.push(Notice::RemoteRequest { type_name: "wake_relay", target: None }, Some("a"), 0);
        n.push(Notice::HqAnnounced { hq_device_id: "x".into() }, Some("a"), 10_000);
        n.push(Notice::HqAnnounced { hq_device_id: "y".into() }, Some("a"), 20_000);
        n.push(Notice::ListenFailed, None, 20_000);
        let first = n.drain();
        assert_eq!(first.len(), 2, "기기 a 의 첫 알림 + 기기와 무관한 알림");
        n.tick(59_999);
        assert!(n.drain().is_empty());
        n.tick(60_000);
        let merged = n.drain();
        assert_eq!(merged.len(), 1);
        assert_eq!(merged[0].more, 2, "외 2건");
        assert_eq!(merged[0].notice, Notice::HqAnnounced { hq_device_id: "y".into() });
    }

    /// T8 발견 3: 해제당함은 같은 기기의 1분 창이 열려 있어도 즉시 나가고(`more` 0), 창을 열거나 그 창의 건수에 들어가지 않는다.
    /// 대조군: 같은 자리의 HQ 변경은 창에 묻힌다.
    #[test]
    fn revoked_by_peer_is_never_merged() {
        let mut n = Notifier::default();
        n.push(Notice::HqAnnounced { hq_device_id: "x".into() }, Some("a"), 0);
        assert_eq!(n.drain().len(), 1, "창의 첫 알림");
        n.push(Notice::HqAnnounced { hq_device_id: "y".into() }, Some("a"), 5_000);
        assert!(n.drain().is_empty(), "대조군: 창 안의 HQ 변경은 바로 나가지 않는다");
        n.push(Notice::RevokedByPeer, Some("a"), 10_000);
        let now = n.drain();
        assert_eq!(now.len(), 1, "해제당함은 창 안이어도 즉시");
        assert_eq!((now[0].notice.clone(), now[0].more, now[0].at_ms), (Notice::RevokedByPeer, 0, 10_000));
        n.tick(60_000);
        let merged = n.drain();
        assert_eq!(merged.len(), 1);
        assert_eq!((merged[0].notice.clone(), merged[0].more), (Notice::HqAnnounced { hq_device_id: "y".into() }, 1), "해제당함은 건수에 없다");
        // 창이 없을 때도 창을 열지 않는다 — 바로 뒤 HQ 변경은 첫 알림으로 즉시 나간다.
        n.push(Notice::RevokedByPeer, Some("b"), 70_000);
        n.push(Notice::HqAnnounced { hq_device_id: "z".into() }, Some("b"), 70_001);
        assert_eq!(n.drain().len(), 2);
        assert!(!n.has_open_windows() || n.windows.contains_key("b"), "창은 HQ 변경이 연 것뿐");
    }

    #[test]
    fn limiter_windows() {
        let mut l = Limiter::default();
        for i in 0..5 {
            assert!(l.allow_device("d", 100 + i));
        }
        assert!(!l.allow_device("d", 200), "초당 6번째");
        assert!(l.allow_device("d", 1_100), "1초 뒤 풀림");
        assert!(l.allow_target("w", "t", 30_000, 0));
        assert!(!l.allow_target("w", "t", 30_000, 29_999));
        assert!(l.allow_target("w", "t", 30_000, 30_000));
        assert!(l.allow_target("w", "u", 30_000, 1), "대상마다 따로");
    }

    /// 대상당 맵은 간격이 지난 항목을 걷어내 크기가 제한된다 — 매번 다른 대상 id 를 보내도 상주 메모리가 쌓이지 않는다.
    #[test]
    fn limiter_target_map_is_bounded() {
        let mut l = Limiter::default();
        // 초당 5건(기기당 상한) 속도로 서로 다른 대상 1000개를 200초에 걸쳐.
        for i in 0..1000u64 {
            let t = format!("{i:032}");
            assert!(l.allow_target("w", &t, 30_000, i * 200));
        }
        assert!(l.per_target.len() <= 200, "30초 창 안의 항목만 남는다: {}", l.per_target.len());
        // 간격이 다른 종류의 항목은 자기 간격으로 걷힌다 — 긴 간격 항목을 짧은 간격 기준으로 지우지 않는다.
        let mut l = Limiter::default();
        assert!(l.allow_target("long", "x", 30_000, 0));
        for i in 0..200u64 {
            assert!(l.allow_target("short", &format!("{i:032}"), 5_000, 10_000 + i));
        }
        assert!(!l.allow_target("long", "x", 30_000, 10_500), "긴 간격 항목은 아직 살아 있다");
        // 한 시점에 상한을 넘는 서로 다른 대상 → 넘는 것은 거부(맵은 상한에서 멈춘다).
        let mut l = Limiter::default();
        let mut ok = 0usize;
        for i in 0..(TARGET_MAP_CAP as u64 + 100) {
            if l.allow_target("w", &format!("{i:032}"), 30_000, 5) {
                ok += 1;
            }
        }
        assert_eq!(ok, TARGET_MAP_CAP);
        assert_eq!(l.per_target.len(), TARGET_MAP_CAP);
        // 창이 지나면 다시 받는다.
        assert!(l.allow_target("w", "fresh", 30_000, 40_000));
        assert!(l.per_target.len() <= 1);
    }

    #[test]
    fn mac_round_trip() {
        let m = [0x02, 0, 0x5e, 0x10, 0xab, 0xff];
        assert_eq!(mac_string(&m), "02:00:5e:10:ab:ff");
        assert_eq!(parse_mac("02:00:5e:10:ab:ff"), Some(m));
        assert_eq!(parse_mac("02:00:5E:10:ab:ff"), None);
        assert_eq!(parse_mac("02:00:5e:10:ab"), None);
    }
}
