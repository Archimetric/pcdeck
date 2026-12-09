//! 내 기기 알림(R5-T7b)의 내용·대기열 — Win32 호출 없는 순수 계산.
//!
//! 알림 원천은 코어 `peers.events`(`ipc/peers.rs` 머리말 — 꺼내면 비워지므로 앱이 **한 곳**에서만 꺼낸다, [`super::peers`]).
//! 이 파일은 그 JSON 을 알림 모델로 바꾸고(`parse_events` → `map_event`), 문구를 만들고(`content`), 아직 안 본 알림을 순서대로
//! 쥐는 대기열(`PeerQueue`)을 정의한다.
//!
//! - 이름은 코어가 정규화해 준 값(`device_name`·`devices[].name` — PAIRING-SPEC §21)만 쓰고 GDI 글자로만 그린다.
//!   인증 전 상대(틀린 코드·연결 대기)는 이름이 아니라 **출발 주소** "다른 PC(<주소>)" 로만 가리킨다(N-06) — 주소는 화면에만
//!   쓰고 로그·기록에 넣지 않는다(§16).
//! - 발표 모드(`masked`, F-01.15)면 이름·주소·HQ 이름이 [`crate::text::MASK`] 로 바뀐다.
//! - 상대발 알림의 1분 합치기(S-23)는 코어가 이미 한다 — `more`>0 이면 제목 끝에 "외 N건" 만 붙인다(두 번째 합치기 창 없음).
//! - 화면 알림이 아닌 종류(`paired`·`pending_failed`·`listen_failed`·`wake_result`)는 대시보드 "내 기기" 탭이 이미 보여 준다 —
//!   말풍선을 만들지 않는다(`map_event` 가 `Err(kind)`).

use super::model::BubbleContent;
use crate::text;
use crate::ui_text;
use pcdeck_core::json::Value;
use pcdeck_core::model::GaugeLevel;
use std::collections::{HashMap, VecDeque};

/// [이 PC 도 맞추기] — HQ 변경 알림의 링크(P-12: 눌러야만 적용한다). 지금 언어.
pub fn hq_label() -> &'static str {
    ui_text::text("native.notify.peer.hq_label")
}

/// 이름을 모를 때(기기 행이 없음) 대신 쓰는 글자.
pub fn fallback_name() -> &'static str {
    ui_text::text("native.notify.peer.fallback_name")
}

fn fallback_target() -> &'static str {
    ui_text::text("native.notify.peer.fallback_target")
}
/// 대기열 상한 — 넘으면 오래된 것부터 버린다(로그만 남김).
pub const QUEUE_MAX: usize = 30;
/// 이만큼 지난 알림은 늦게 띄우지 않는다(발표 모드·패널 열림으로 오래 밀린 경우) — 30분.
pub const MAX_AGE_MS: u64 = 30 * 60 * 1000;

/// 말풍선이 되는 알림 종류.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PeerKind {
    /// 연결 대기 중 다른 PC 가 연결해 왔다(`pair_incoming`)
    Incoming,
    /// 틀린 코드(`pair_wrong_code`, F-05.14)
    WrongCode,
    /// 코드는 맞았지만 승인되지 않음(`pair_code_ok_not_approved`, C-2)
    CodeOkNotApproved,
    /// 상대발 제어성 요청(`remote_request`, F-05.12)
    RemoteRequest,
    /// 상대가 연결을 끊음(`revoked_by_peer`)
    RevokedByPeer,
    /// 상대가 메인(HQ)을 바꿈(`hq_announced`, P-12)
    HqAnnounced,
}

impl PeerKind {
    /// 로그·시험 제어 `dump` 용 이름(값·이름은 담지 않는다).
    pub fn as_str(&self) -> &'static str {
        match self {
            PeerKind::Incoming => "peer_incoming",
            PeerKind::WrongCode => "peer_wrong_code",
            PeerKind::CodeOkNotApproved => "peer_code_ok_not_approved",
            PeerKind::RemoteRequest => "peer_remote_request",
            PeerKind::RevokedByPeer => "peer_revoked_by_peer",
            PeerKind::HqAnnounced => "peer_hq_announced",
        }
    }
}

/// 제어성 요청의 종류(R5 에서는 둘뿐 — R5b 종류는 같은 규칙으로 뒤에 더해진다).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum RequestKind {
    WakeRelay,
    CleanupSummary,
    Other,
}

/// 화면에 띄울 알림 한 건(이름은 이미 풀어 둔 값).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PeerNotice {
    pub kind: PeerKind,
    /// 요청자·상대 기기 이름(코어 정규화 값). 없으면 [`fallback_name()`]
    pub name: Option<String>,
    /// 출발 주소 — 인증 전 알림에만
    pub source: Option<String>,
    /// 깨운 대상 이름(`remote_request` + 깨우기 대행)
    pub target_name: Option<String>,
    /// 바뀐 메인 기기 이름(`hq_announced`)
    pub hq_name: Option<String>,
    /// 바뀐 메인 기기 id — [이 PC 도 맞추기] 만 쓴다(화면에 내지 않는다)
    pub hq_device_id: Option<String>,
    pub request: RequestKind,
    pub wrong_count: i64,
    pub locked: bool,
    /// 같은 기기에서 1분 안에 합쳐진 추가 건수(코어 값)
    pub more: u32,
}

impl PeerNotice {
    fn new(kind: PeerKind) -> Self {
        PeerNotice {
            kind,
            name: None,
            source: None,
            target_name: None,
            hq_name: None,
            hq_device_id: None,
            request: RequestKind::Other,
            wrong_count: 0,
            locked: false,
            more: 0,
        }
    }
}

// ---------------------------------------------------------------- JSON → 알림

/// `peers.events` 의 한 칸(코어가 준 모양 그대로 — 해석은 [`map_event`]).
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct RawEvent {
    pub kind: String,
    pub device_id: Option<String>,
    pub device_name: Option<String>,
    pub more: u32,
    pub source: Option<String>,
    pub wrong_count: i64,
    pub locked: bool,
    pub request_type: Option<String>,
    pub target_device_id: Option<String>,
    pub hq_device_id: Option<String>,
}

fn s(v: &Value, key: &str) -> Option<String> {
    v.get(key).and_then(Value::as_str).map(str::to_owned)
}

/// `{events:[…]}` → 칸 목록. 모양이 다른 칸(종류 없음)은 건너뛴다.
pub fn parse_events(v: &Value) -> Vec<RawEvent> {
    let Some(list) = v.get("events").and_then(Value::as_array) else { return Vec::new() };
    list.iter()
        .filter_map(|e| {
            let kind = s(e, "kind")?;
            Some(RawEvent {
                kind,
                device_id: s(e, "device_id"),
                device_name: s(e, "device_name"),
                more: e.get("more").and_then(Value::as_u64).map_or(0, |m| u32::try_from(m).unwrap_or(u32::MAX)),
                source: s(e, "source"),
                wrong_count: e.get("wrong_count").and_then(Value::as_i64).unwrap_or(0),
                locked: e.get("locked").and_then(Value::as_bool).unwrap_or(false),
                request_type: s(e, "type"),
                target_device_id: s(e, "target_device_id"),
                hq_device_id: s(e, "hq_device_id"),
            })
        })
        .collect()
}

/// 이 칸의 이름을 풀려면 기기 목록(`peers.list`)이 필요한가(깨운 대상·바뀐 메인) — 아니면 목록을 읽지 않는다.
pub fn needs_names(e: &RawEvent) -> bool {
    (e.kind == "remote_request" && e.target_device_id.is_some()) || (e.kind == "hq_announced" && e.hq_device_id.is_some())
}

/// `peers.list` → `device_id → name`(이 PC 포함).
pub fn names_from_list(v: &Value) -> HashMap<String, String> {
    let mut out = HashMap::new();
    let mut add = |d: &Value| {
        if let (Some(id), Some(name)) = (s(d, "device_id"), s(d, "name")) {
            out.insert(id, name);
        }
    };
    if let Some(me) = v.get("self") {
        add(me);
    }
    if let Some(list) = v.get("devices").and_then(Value::as_array) {
        list.iter().for_each(&mut add);
    }
    out
}

/// 칸 → 알림. `Err(kind)` = 화면 알림 대상이 아닌 종류(대시보드가 이미 보여 줌) 또는 모르는 종류.
pub fn map_event(e: &RawEvent, names: &HashMap<String, String>) -> Result<PeerNotice, String> {
    let kind = match e.kind.as_str() {
        "pair_incoming" => PeerKind::Incoming,
        "pair_wrong_code" => PeerKind::WrongCode,
        "pair_code_ok_not_approved" => PeerKind::CodeOkNotApproved,
        "remote_request" => PeerKind::RemoteRequest,
        "revoked_by_peer" => PeerKind::RevokedByPeer,
        "hq_announced" => PeerKind::HqAnnounced,
        other => return Err(other.to_owned()),
    };
    let mut n = PeerNotice::new(kind);
    n.name = e.device_name.clone();
    n.source = e.source.clone();
    n.more = e.more;
    n.wrong_count = e.wrong_count;
    n.locked = e.locked;
    let lookup = |id: &Option<String>| id.as_ref().and_then(|i| names.get(i)).cloned();
    match kind {
        PeerKind::RemoteRequest => {
            n.request = match e.request_type.as_deref() {
                Some("wake_relay_request") => RequestKind::WakeRelay,
                Some("cleanup_summary_request") => RequestKind::CleanupSummary,
                _ => RequestKind::Other,
            };
            n.target_name = lookup(&e.target_device_id);
        }
        PeerKind::HqAnnounced => {
            n.hq_name = lookup(&e.hq_device_id);
            n.hq_device_id = e.hq_device_id.clone();
        }
        _ => {}
    }
    Ok(n)
}

// ---------------------------------------------------------------- 문구

fn source_label(source: Option<&str>, masked: bool) -> String {
    match source.map(str::trim).filter(|v| !v.is_empty()) {
        Some(_) if masked => ui_text::format("native.notify.peer.other_pc", &[("a", text::MASK)]),
        Some(a) => ui_text::format("native.notify.peer.other_pc", &[("a", a)]),
        None => ui_text::text("native.notify.peer.other_pc_none").to_owned(),
    }
}

/// 말풍선 내용. 고정 문장은 제목에, 이름·주소는 본문 앞쪽에 둔다(본문은 한 줄 말줄임). 문구는 전부 지금 언어(`native.notify.peer.*`).
pub fn content(n: &PeerNotice, masked: bool) -> BubbleContent {
    let who = text::peer_text(n.name.as_deref(), fallback_name(), masked);
    let src = source_label(n.source.as_deref(), masked);
    let more = if n.more > 0 { ui_text::format("native.notify.peer.more", &[("n", &n.more.to_string())]) } else { String::new() };
    let lock = if n.locked { ui_text::text("native.notify.peer.locked") } else { "" };
    let tx = ui_text::text;
    let fmt = ui_text::format;
    let (title, body, level, link) = match n.kind {
        PeerKind::Incoming => (
            tx("native.notify.peer.incoming.title").to_owned(),
            fmt("native.notify.peer.incoming.body", &[("src", &src)]),
            GaugeLevel::Caution,
            None,
        ),
        PeerKind::WrongCode => (
            tx("native.notify.peer.wrong_code.title").to_owned(),
            fmt("native.notify.peer.wrong_code.body", &[("src", &src), ("n", &n.wrong_count.to_string()), ("lock", lock)]),
            GaugeLevel::Danger,
            None,
        ),
        PeerKind::CodeOkNotApproved => (
            tx("native.notify.peer.code_ok.title").to_owned(),
            fmt("native.notify.peer.code_ok.body", &[("src", &src), ("lock", lock)]),
            GaugeLevel::Caution,
            None,
        ),
        PeerKind::RemoteRequest => match n.request {
            RequestKind::WakeRelay => {
                let target = text::peer_text(n.target_name.as_deref(), fallback_target(), masked);
                (
                    tx("native.notify.peer.wake.title").to_owned(),
                    fmt("native.notify.peer.wake.body", &[("who", &who), ("target", &target)]),
                    GaugeLevel::Normal,
                    None,
                )
            }
            RequestKind::CleanupSummary => (
                tx("native.notify.peer.cleanup.title").to_owned(),
                fmt("native.notify.peer.cleanup.body", &[("who", &who)]),
                GaugeLevel::Normal,
                None,
            ),
            RequestKind::Other => (
                tx("native.notify.peer.other.title").to_owned(),
                fmt("native.notify.peer.other.body", &[("who", &who)]),
                GaugeLevel::Normal,
                None,
            ),
        },
        PeerKind::RevokedByPeer => (
            tx("native.notify.peer.revoked.title").to_owned(),
            fmt("native.notify.peer.revoked.body", &[("who", &who)]),
            GaugeLevel::Caution,
            None,
        ),
        PeerKind::HqAnnounced => {
            let body = match n.hq_name.as_deref() {
                Some(_) => {
                    let hq = text::peer_text(n.hq_name.as_deref(), fallback_target(), masked);
                    fmt("native.notify.peer.hq.body_named", &[("who", &who), ("hq", &hq)])
                }
                None => fmt("native.notify.peer.hq.body", &[("who", &who)]),
            };
            (tx("native.notify.peer.hq.title").to_owned(), body, GaugeLevel::Normal, Some(hq_label()))
        }
    };
    BubbleContent { title: format!("{title}{more}"), body, level: Some(level), link, later: false, ignore: false }
}

// ---------------------------------------------------------------- 대기열

struct Entry {
    id: i64,
    notice: PeerNotice,
    at_ms: u64,
}

/// 아직 닫지 않은 알림의 순서 있는 대기열(원본). 말풍선은 한 번에 하나라 앞에서부터 하나씩 띄우고, 사용자가 닫거나 링크를
/// 누르거나 30초가 지나야 빠진다 — 그 밖의 사라짐(다른 말풍선이 덮음·발표 모드·DPI 변경)은 대기열에 남아 다시 뜬다.
pub struct PeerQueue {
    items: VecDeque<Entry>,
    next_id: i64,
}

impl PeerQueue {
    pub const fn new() -> Self {
        PeerQueue { items: VecDeque::new(), next_id: 1 }
    }

    /// 알림을 넣는다. 반환 = (새 id, 상한 때문에 버린 개수). `now_ms` = 단조 시각.
    pub fn push(&mut self, notice: PeerNotice, now_ms: u64) -> (i64, usize) {
        let id = self.next_id;
        self.next_id += 1;
        self.items.push_back(Entry { id, notice, at_ms: now_ms });
        let mut dropped = 0;
        while self.items.len() > QUEUE_MAX {
            self.items.pop_front();
            dropped += 1;
        }
        (id, dropped)
    }

    /// 지금 띄울 앞의 알림. 너무 오래된 것(`MAX_AGE_MS`)은 버리고 그 개수를 함께 돌려준다.
    pub fn front(&mut self, now_ms: u64) -> (Option<(i64, PeerKind)>, usize) {
        let mut stale = 0;
        while self.items.front().is_some_and(|e| now_ms.saturating_sub(e.at_ms) > MAX_AGE_MS) {
            self.items.pop_front();
            stale += 1;
        }
        (self.items.front().map(|e| (e.id, e.notice.kind)), stale)
    }

    pub fn get(&self, id: i64) -> Option<&PeerNotice> {
        self.items.iter().find(|e| e.id == id).map(|e| &e.notice)
    }

    pub fn remove(&mut self, id: i64) -> Option<PeerNotice> {
        let pos = self.items.iter().position(|e| e.id == id)?;
        self.items.remove(pos).map(|e| e.notice)
    }

    pub fn len(&self) -> usize {
        self.items.len()
    }

    pub fn is_empty(&self) -> bool {
        self.items.is_empty()
    }
}

impl Default for PeerQueue {
    fn default() -> Self {
        Self::new()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use pcdeck_core::json::Value;

    const REQ_A: &str = "0123456789abcdef0123456789abcdef";
    const HQ: &str = "fedcba9876543210fedcba9876543210";

    fn ev(pairs: Vec<(&str, Value)>) -> Value {
        Value::object([("events", Value::Array(vec![Value::object(pairs)]))])
    }

    fn one(pairs: Vec<(&str, Value)>) -> RawEvent {
        let mut base: Vec<(&str, Value)> = vec![("device_id", Value::Null), ("device_name", Value::Null), ("more", Value::from(0u32)), ("at_ms", Value::from(1i64))];
        base.extend(pairs);
        parse_events(&ev(base)).remove(0)
    }

    fn names() -> HashMap<String, String> {
        HashMap::from([(REQ_A.to_owned(), "거실 PC".to_owned()), (HQ.to_owned(), "서재 PC".to_owned())])
    }

    fn notice(pairs: Vec<(&str, Value)>) -> PeerNotice {
        map_event(&one(pairs), &names()).unwrap()
    }

    /// F-05.14 + N-06: 틀린 코드는 이름이 아니라 출발 주소("다른 PC(<주소>)") — 문서용 대역 주소로 확인한다.
    #[test]
    fn wrong_code_names_the_source_address_not_a_name() {
        let n = notice(vec![
            ("kind", Value::from("pair_wrong_code")),
            ("source", Value::from("192.0.2.7")),
            ("wrong_count", Value::from(2i64)),
            ("locked", Value::from(false)),
        ]);
        let c = content(&n, false);
        assert_eq!(c.title, "누군가 잘못된 코드를 입력했습니다");
        assert_eq!(c.body, "다른 PC(192.0.2.7) · 틀린 횟수 2회");
        assert_eq!((c.level, c.link, c.later), (Some(GaugeLevel::Danger), None, false));
        assert!(!c.body.contains("확인 안 된"), "N-06 이후 인증 전 이름 꼬리표 문구 없음");
        let locked = content(&notice(vec![("kind", Value::from("pair_wrong_code")), ("source", Value::from("192.0.2.7")), ("wrong_count", Value::from(5i64)), ("locked", Value::from(true))]), false);
        assert!(locked.body.contains("잠겼습니다") && locked.body.contains("새 코드 만들기"), "{}", locked.body);
    }

    /// C-2: 코드는 맞았지만 승인이 안 됨 — 틀린 코드 문구와 따로.
    #[test]
    fn code_ok_not_approved_has_its_own_wording() {
        let n = notice(vec![("kind", Value::from("pair_code_ok_not_approved")), ("source", Value::from("192.0.2.9")), ("wrong_count", Value::from(1i64)), ("locked", Value::from(false))]);
        let c = content(&n, false);
        assert_eq!(c.title, "코드는 맞았지만 승인되지 않았습니다");
        assert_eq!(c.body, "다른 PC(192.0.2.9) · 연결이 승인되지 않았습니다 — 상대 화면을 확인하세요");
        assert!(!c.title.contains("잘못된 코드"));
    }

    #[test]
    fn incoming_uses_the_address() {
        let c = content(&notice(vec![("kind", Value::from("pair_incoming")), ("source", Value::from("192.0.2.3"))]), false);
        assert_eq!((c.title.as_str(), c.body.as_str()), ("연결 요청이 왔습니다", "다른 PC(192.0.2.3) 이(가) 연결하려 합니다"));
    }

    /// F-05.12: 요청자 이름이 든다 — 깨우기 대행은 대상 이름까지, 정리 요약은 요약 요청 문구, 모르는 종류는 일반 문구.
    #[test]
    fn remote_requests_name_the_requester() {
        let wake = notice(vec![
            ("kind", Value::from("remote_request")),
            ("device_id", Value::from(REQ_A)),
            ("device_name", Value::from("거실 PC")),
            ("type", Value::from("wake_relay_request")),
            ("target_device_id", Value::from(HQ)),
        ]);
        let c = content(&wake, false);
        assert_eq!((c.title.as_str(), c.body.as_str()), ("깨우기 대행 요청", "거실 PC 의 요청으로 서재 PC 을(를) 깨웠습니다"));
        assert!(!c.body.contains(HQ) && !c.body.contains(REQ_A), "id 는 화면에 내지 않는다");
        let unknown_target = notice(vec![
            ("kind", Value::from("remote_request")),
            ("device_name", Value::from("거실 PC")),
            ("type", Value::from("wake_relay_request")),
            ("target_device_id", Value::from("00000000000000000000000000000000")),
        ]);
        assert_eq!(content(&unknown_target, false).body, "거실 PC 의 요청으로 다른 기기 을(를) 깨웠습니다");
        let summary = notice(vec![("kind", Value::from("remote_request")), ("device_name", Value::from("거실 PC")), ("type", Value::from("cleanup_summary_request")), ("target_device_id", Value::Null)]);
        let c = content(&summary, false);
        assert_eq!((c.title.as_str(), c.body.as_str()), ("저장공간 요약 요청", "거실 PC 이(가) 저장공간 요약을 요청했습니다"));
        let other = notice(vec![("kind", Value::from("remote_request")), ("device_name", Value::from("거실 PC")), ("type", Value::from("power_request"))]);
        assert_eq!(content(&other, false).body, "거실 PC 이(가) 요청을 보냈습니다");
        let nameless = notice(vec![("kind", Value::from("remote_request")), ("type", Value::from("cleanup_summary_request"))]);
        assert_eq!(content(&nameless, false).body, "연결된 기기 이(가) 저장공간 요약을 요청했습니다");
    }

    /// S-23: 합치기는 코어 몫 — `more`>0 이면 제목에 "외 N건" 만 붙는다(두 번째 합치기 없음).
    #[test]
    fn merged_requests_show_more_count_in_the_title() {
        let mut raw = one(vec![("kind", Value::from("remote_request")), ("device_name", Value::from("거실 PC")), ("type", Value::from("wake_relay_request")), ("target_device_id", Value::from(HQ))]);
        raw.more = 3;
        let c = content(&map_event(&raw, &names()).unwrap(), false);
        assert_eq!(c.title, "깨우기 대행 요청 외 3건");
        raw.more = 0;
        assert_eq!(content(&map_event(&raw, &names()).unwrap(), false).title, "깨우기 대행 요청");
        assert!(accessible(&c).contains("외 3건"));
    }

    fn accessible(c: &BubbleContent) -> String {
        super::super::model::accessible_text(c)
    }

    #[test]
    fn revoked_and_hq_notices() {
        let r = content(&notice(vec![("kind", Value::from("revoked_by_peer")), ("device_id", Value::from(REQ_A)), ("device_name", Value::from("거실 PC"))]), false);
        assert_eq!(r.title, "연결이 끊겼습니다");
        assert_eq!(r.body, "거실 PC 이(가) 연결을 끊었습니다 — 다시 연결하려면 새로 페어링하세요");
        assert_eq!(r.link, None);
        let h = notice(vec![("kind", Value::from("hq_announced")), ("device_id", Value::from(REQ_A)), ("device_name", Value::from("거실 PC")), ("hq_device_id", Value::from(HQ))]);
        assert_eq!(h.hq_device_id.as_deref(), Some(HQ));
        let c = content(&h, false);
        assert_eq!((c.title.as_str(), c.body.as_str()), ("메인 변경", "거실 PC 이(가) 메인을 서재 PC (으)로 바꿨습니다"));
        assert_eq!(c.link, Some(hq_label()), "P-12: [이 PC 도 맞추기] 링크 — 자동 적용 없음");
        assert!(!c.body.contains(HQ), "메인 id 는 화면에 내지 않는다");
        assert!(accessible(&c).ends_with("| 이 PC 도 맞추기 · 닫기"), "{}", accessible(&c));
        // 메인 이름을 못 풀면 일반 문구(링크는 그대로 — 눌러야만 적용)
        let mut raw = one(vec![("kind", Value::from("hq_announced")), ("device_name", Value::from("거실 PC")), ("hq_device_id", Value::from("ff"))]);
        raw.device_id = None;
        let c = content(&map_event(&raw, &names()).unwrap(), false);
        assert_eq!(c.body, "거실 PC 이(가) 메인을 바꿨습니다");
        assert_eq!(c.link, Some(hq_label()));
    }

    /// F-01.15 + AC-54: 발표 모드면 이름·주소·메인 이름·깨운 대상 이름이 어느 글자에도 남지 않는다(접근성 이름 포함).
    #[test]
    fn presentation_mode_masks_every_name_and_address() {
        let cases = [
            notice(vec![("kind", Value::from("pair_wrong_code")), ("source", Value::from("192.0.2.7")), ("wrong_count", Value::from(1i64)), ("locked", Value::from(false))]),
            notice(vec![("kind", Value::from("pair_code_ok_not_approved")), ("source", Value::from("192.0.2.7")), ("wrong_count", Value::from(1i64)), ("locked", Value::from(false))]),
            notice(vec![("kind", Value::from("pair_incoming")), ("source", Value::from("192.0.2.7"))]),
            notice(vec![("kind", Value::from("remote_request")), ("device_name", Value::from("거실 PC")), ("type", Value::from("wake_relay_request")), ("target_device_id", Value::from(HQ))]),
            notice(vec![("kind", Value::from("remote_request")), ("device_name", Value::from("거실 PC")), ("type", Value::from("cleanup_summary_request"))]),
            notice(vec![("kind", Value::from("revoked_by_peer")), ("device_name", Value::from("거실 PC"))]),
            notice(vec![("kind", Value::from("hq_announced")), ("device_name", Value::from("거실 PC")), ("hq_device_id", Value::from(HQ))]),
        ];
        for n in cases {
            let shown = content(&n, false);
            let hidden = content(&n, true);
            let all = format!("{} | {} | {}", hidden.title, hidden.body, accessible(&hidden));
            for secret in ["거실", "서재", "192.0.2", REQ_A, HQ] {
                assert!(!all.contains(secret), "{:?}: `{secret}` 가 발표 모드에 남음 — {all}", n.kind);
            }
            assert_ne!(shown.body, hidden.body, "{:?}: 가릴 값이 없는 알림이 아니다", n.kind);
            assert!(hidden.body.contains(text::MASK), "{:?}: {}", n.kind, hidden.body);
            assert_eq!((hidden.link, hidden.level), (shown.link, shown.level), "링크·색은 그대로");
        }
    }

    #[test]
    fn dashboard_only_kinds_make_no_bubble() {
        for kind in ["paired", "pending_failed", "listen_failed", "wake_result", "something_new"] {
            assert_eq!(map_event(&one(vec![("kind", Value::from(kind))]), &names()), Err(kind.to_owned()), "{kind}");
        }
    }

    #[test]
    fn names_are_read_only_when_needed() {
        assert!(needs_names(&one(vec![("kind", Value::from("remote_request")), ("target_device_id", Value::from(HQ))])));
        assert!(needs_names(&one(vec![("kind", Value::from("hq_announced")), ("hq_device_id", Value::from(HQ))])));
        for k in ["pair_wrong_code", "pair_incoming", "revoked_by_peer", "paired"] {
            assert!(!needs_names(&one(vec![("kind", Value::from(k))])), "{k}");
        }
        assert!(!needs_names(&one(vec![("kind", Value::from("remote_request")), ("target_device_id", Value::Null)])));
        let list = Value::object([
            ("self", Value::object([("device_id", Value::from(HQ)), ("name", Value::from("서재 PC"))])),
            ("devices", Value::Array(vec![Value::object([("device_id", Value::from(REQ_A)), ("name", Value::from("거실 PC"))])])),
        ]);
        assert_eq!(names_from_list(&list), names());
        assert!(parse_events(&Value::Null).is_empty());
        assert!(parse_events(&Value::object([("events", Value::Array(vec![Value::from(3i64)]))])).is_empty());
    }

    #[test]
    fn queue_is_fifo_and_keeps_what_the_user_has_not_closed() {
        let mut q = PeerQueue::new();
        let a = notice(vec![("kind", Value::from("revoked_by_peer"))]);
        let b = notice(vec![("kind", Value::from("pair_wrong_code")), ("source", Value::from("192.0.2.1"))]);
        let (ia, _) = q.push(a, 0);
        let (ib, _) = q.push(b, 10);
        assert_ne!(ia, ib);
        assert_eq!(q.front(20).0, Some((ia, PeerKind::RevokedByPeer)));
        assert_eq!(q.front(30).0, Some((ia, PeerKind::RevokedByPeer)), "닫기 전에는 같은 것이 앞에 남는다(덮여도 다시 뜸)");
        assert_eq!(q.get(ia).map(|n| n.kind), Some(PeerKind::RevokedByPeer));
        assert!(q.remove(ia).is_some() && q.remove(ia).is_none());
        assert_eq!(q.front(40).0, Some((ib, PeerKind::WrongCode)));
        assert_eq!(q.len(), 1);
        q.remove(ib);
        assert!(q.is_empty() && q.front(50).0.is_none());
    }

    #[test]
    fn queue_caps_and_ages_out() {
        let mut q = PeerQueue::new();
        let mut last = 0;
        for i in 0..(QUEUE_MAX + 5) {
            // 1분 간격 — 살아남은 것은 i = 5..34(5분 ~ 34분)
            let (id, dropped) = q.push(notice(vec![("kind", Value::from("revoked_by_peer"))]), i as u64 * 60_000);
            last = id;
            assert_eq!(dropped, usize::from(i >= QUEUE_MAX));
        }
        assert_eq!(q.len(), QUEUE_MAX);
        assert!(q.get(1).is_none() && q.get(last).is_some(), "오래된 것부터 버린다");
        // 40분 시점: 30분을 넘긴 것(5분~9분에 들어온 5건)은 늦게 띄우지 않고 버린다
        let (front, stale) = q.front(40 * 60_000);
        assert_eq!((stale, front.map(|(id, _)| id)), (5, Some(11)));
        assert_eq!(q.front(40 * 60_000).1, 0, "같은 시점에 다시 불러도 더 버리지 않는다");
        let (front, stale) = q.front(MAX_AGE_MS + 10_000_000);
        assert_eq!((front, stale), (None, QUEUE_MAX - 5));
        assert!(q.is_empty());
    }
}
