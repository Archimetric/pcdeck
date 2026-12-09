//! 해제·키 폐기·화면 쪽 기기 행 바꾸기 (R5-T6 — PAIRING-SPEC v0.2.3 §12·§3.1·§9, MASTERPLAN-R5 D-10, CTO 결정 O-6).
//!
//! - **갱신** [`refresh`]: `trusted` 목록이 바뀔 때마다(페어링 성공·해제·`pending` 전이·새 열쇠·주소 변경) 한 곳에서 — T5 문의 신뢰
//!   주소(`last_address`·직접 등록 주소 — TD-2 ①), 응답기의 `K_loc`(`trusted` 만 — `pending`·`revoked` 제외, §4.6·S-17 — 해제하면
//!   캐시에서 빠진다, §12.1 의 2), 소켓 조건 재평가(§12.1 의 4).
//! - **[연결 끊기]** [`revoke_by_user`](§12.1): ① 한 트랜잭션 열 바꾸기(T4 `revoke_device`) ② 그 기기의 열린 연결 닫기 + `K_loc` 캐시
//!   제거 ③ 상대가 "응답 없음" 으로 알려져 있지 않으면 `unpair_notice` 1회 시도(배경 — 실패해도 ① 은 끝났다. 행이 이미 해제돼
//!   주소가 NULL 이므로 해제 전에 읽어 둔 주소·카운터로 보낸다) ④ 소켓 조건 재평가.
//! - **해제당함** [`revoked_by_peer`](§12.2): `unpair_notice` 를 받거나 내가 건 연결에 `REVOKED` 가 오면 같은 열 바꾸기 +
//!   `peer_event{revoked_by_peer}` + 알림.
//! - **[새 열쇠 만들기]** [`replace_key`](§12.3 — "읽을 수 없음" 상태에서만): T4 `keys::replace_unreadable`(모든 연결 기기 `revoked`·
//!   새 키·자기 행 새 id·`peer_event{key_replaced}`). **옛 키 파일은 같은 이름에 덮어쓴다**(CTO 결정 O-6 — 시크릿 사본을 남기지
//!   않는다, 개발 규칙 §16 ④). 키를 읽을 수 없으므로 `unpair_notice` 는 보내지 않는다(상대들은 다음 연결에서 무응답 → "응답 없음").
//! - **권한 바꾸기** [`set_permission`]: T4 `store::write_permission`(권한·스위치 열의 유일한 쓰기) — 화면에서만. 낮추면 스위치도 0.
//! - **메인(HQ) 이름표** [`set_hq`](F-05.11): 이 PC 의 `is_hq` 를 바꾸고 `peer_event{hq_set}`, 연결된 기기들에 `hq_announce` —
//!   받는 쪽은 자동으로 따르지 않는다(P-12).

use std::net::IpAddr;

use crate::event_log::{self, Actor, EventKind, EventRecord, Level};
use crate::json::{Object, Value};
use crate::peers::crypto::kloc;
use crate::peers::handler::Notice;
use crate::peers::keys;
use crate::peers::poll::{self, Target};
use crate::peers::store::{self, KeyReplaced};
use crate::peers::types::{Allows, MsgType, PeerEventName, PermLevel, TrustState};
use crate::peers::wire::Request;
use crate::peers::{PeerCore, PeerError, lock, parse_addr};

/// 문·`K_loc`·소켓 조건 갱신(머리말).
pub(crate) fn refresh(core: &PeerCore) {
    let loaded = core.with_db(|db| store::load_all(db.conn()));
    // 주기 처리가 필요한 기기 수(R5-T6b 유휴 판정 — `trusted` 는 상태 교환, `pending` 은 1분 확인 창). 읽기에 실패하면 값을 바꾸지
    // 않는다(0 으로 내리면 기기가 있는데 주기 처리가 잠든다).
    if let Ok(rows) = &loaded {
        core.set_active_devices(
            rows.iter().filter(|r| !r.is_self && matches!(r.trust_state, TrustState::Trusted | TrustState::Pending)).count(),
        );
    }
    let rows = loaded.unwrap_or_default();
    let trusted: Vec<_> = rows.iter().filter(|r| !r.is_self && r.trust_state == TrustState::Trusted).collect();
    let mut ips: Vec<IpAddr> = Vec::new();
    for r in &trusted {
        for a in [r.last_address.as_deref(), r.manual_address.as_deref()].into_iter().flatten() {
            if let Some((ip, _)) = parse_addr(a) {
                ips.push(ip);
            }
        }
    }
    core.set_gate_trusted(ips);
    let k_locs = if trusted.is_empty() {
        Vec::new()
    } else {
        match core.load_key() {
            Ok(key) => trusted.iter().filter_map(|r| kloc::k_loc(key.pair(), &r.public_key).ok()).collect(),
            Err(_) => Vec::new(),
        }
    };
    core.set_responder_k_locs(k_locs);
    core.reconcile_sockets();
}

/// [연결 끊기](§12.1). 반환 = 바뀌었는가(이미 해제된 기기면 거짓).
pub fn revoke_by_user(core: &PeerCore, device_id: &str) -> Result<bool, PeerError> {
    let row = core.with_db(|db| store::load_device(db.conn(), device_id)).map_err(|_| PeerError::Internal("db"))?;
    let row = match row {
        Some(r) if !r.is_self => r,
        _ => return Err(PeerError::NotFound),
    };
    if !matches!(row.trust_state, TrustState::Trusted | TrustState::Pending) {
        return Ok(false);
    }
    // ③ 에 쓸 값(해제하면 주소가 지워진다).
    let target = poll::target_of(core, &row).ok();
    let known_offline = poll::status_of(core, device_id).online == Some(false);
    let counter = row.last_msg_counter_out.saturating_add(1);
    let now = core.wall_ms();
    let changed = core.with_db(|db| store::revoke_device(db.conn_mut(), device_id, false, now)).map_err(|_| PeerError::Internal("db"))?;
    if !changed {
        return Ok(false);
    }
    core.close_live(device_id);
    lock(&core.status).remove(device_id);
    refresh(core);
    core.scrub_wal();
    if let (Some(t), false) = (target, known_offline)
        && let Some(me) = core.arc()
    {
        let _ = std::thread::Builder::new().name("pcdeck-peer-unpair".into()).spawn(move || send_unpair(&me, &t, counter));
    }
    Ok(true)
}

/// `unpair_notice` 1회(§12.1 의 3) — 해제 전에 읽어 둔 주소·카운터로. 결과는 보지 않는다.
fn send_unpair(core: &PeerCore, t: &Target, counter: i64) {
    let Some((self_id, _)) = core.self_identity() else { return };
    let mut b = [0u8; 16];
    if crate::peers::crypto::cng::random(&mut b).is_err() {
        return;
    }
    let req = Request {
        msg_id: crate::peers::wire::hex_lower(&b),
        from: self_id,
        to: t.device_id.clone(),
        counter,
        ts_ms: core.wall_ms(),
        type_name: MsgType::UnpairNotice.as_str().to_owned(),
        payload: Object::new(),
    };
    let _ = poll::exchange(core, t, &req);
}

/// 해제당함(§12.2).
pub(crate) fn revoked_by_peer(core: &PeerCore, device_id: &str) {
    let now = core.wall_ms();
    let changed = core.with_db(|db| store::revoke_device(db.conn_mut(), device_id, true, now)).unwrap_or(false);
    if changed {
        lock(&core.status).remove(device_id);
        core.notify(Notice::RevokedByPeer, Some(device_id));
        refresh(core);
        core.scrub_wal();
    }
}

/// [새 열쇠 만들기](§12.3 — "읽을 수 없음" 상태에서만).
pub fn replace_key(core: &PeerCore) -> Result<KeyReplaced, PeerError> {
    let name = core.cfg.display_name.clone();
    let now = core.wall_ms();
    let r = core.with_db(|db| keys::replace_unreadable(&core.home, db.conn_mut(), &name, now));
    let replaced = match r {
        Ok((key, rep)) => {
            // 새 키를 메모리 사본·상태에 바로(방금 쓴 파일을 다시 풀지 않는다 — R5-T8b F-4).
            core.key_installed(&key);
            rep
        }
        Err(keys::KeyError::WrongState) => {
            return Err(PeerError::WrongState("peers.err.key_readable"));
        }
        Err(_) => return Err(PeerError::Internal("key_replace")),
    };
    lock(&core.status).clear();
    refresh(core);
    core.scrub_wal();
    Ok(replaced)
}

/// 권한 바꾸기(이 PC 화면에서만 — 상대가 이 PC 에 할 수 있는 것). 스위치는 그대로 두되 `control` 이 아니면 0(T4 규칙).
pub fn set_permission(core: &PeerCore, device_id: &str, perm: PermLevel) -> Result<(), PeerError> {
    if perm == PermLevel::None {
        return Err(PeerError::Invalid("peers.err.perm_values"));
    }
    let row = core.with_db(|db| store::load_device(db.conn(), device_id)).ok().flatten().ok_or(PeerError::NotFound)?;
    let allows = if perm == PermLevel::Control { row.allows } else { Allows::OFF };
    core.with_db(|db| store::write_permission(db.conn(), device_id, perm, allows)).map_err(|e| match e {
        store::StoreError::NoSuchDevice => PeerError::NotFound,
        store::StoreError::NotActive | store::StoreError::SelfRow => PeerError::WrongState("peers.err.not_connected"),
        _ => PeerError::Internal("db"),
    })?;
    Ok(())
}

/// 메인(HQ) 이름표(F-05.11·17). `device_id` = 이 PC 나 연결된 기기, `None` = 지움. 연결된 기기에 `hq_announce`(배경).
pub fn set_hq(core: &PeerCore, device_id: Option<&str>) -> Result<(), PeerError> {
    let now = core.wall_ms();
    let ok = core.with_db(|db| -> Result<bool, rusqlite::Error> {
        let tx = db.conn_mut().transaction()?;
        tx.execute("UPDATE devices SET is_hq = 0 WHERE is_hq = 1", [])?;
        let n = match device_id {
            Some(id) => tx.execute(
                "UPDATE devices SET is_hq = 1 WHERE device_id = ?1 AND trust_state IN ('self', 'trusted')",
                [id],
            )?,
            None => 1,
        };
        if n != 1 {
            return Ok(false);
        }
        let rec = EventRecord::new(EventKind::PeerEvent, Level::Info, Actor::User, now).detail("event", PeerEventName::HqSet.as_str());
        let rec = match device_id {
            Some(id) => rec.subject(format!("device:{id}")),
            None => rec,
        };
        if event_log::write(&tx, &rec).is_err() {
            return Ok(false);
        }
        tx.commit()?;
        Ok(true)
    });
    if !ok.unwrap_or(false) {
        return Err(PeerError::NotFound);
    }
    let Some(hq) = device_id.map(str::to_owned) else { return Ok(()) };
    let rows = core.with_db(|db| store::load_all(db.conn())).unwrap_or_default();
    let targets: Vec<String> = rows
        .iter()
        .filter(|r| !r.is_self && r.trust_state == TrustState::Trusted && r.perm_me_to_peer.rank() > PermLevel::None.rank())
        .map(|r| r.device_id.clone())
        .collect();
    if let Some(me) = core.arc() {
        let _ = std::thread::Builder::new().name("pcdeck-peer-hq".into()).spawn(move || {
            for t in targets {
                let mut o = Object::new();
                o.insert("hq_device_id".into(), Value::from(hq.as_str()));
                let _ = poll::request(&me, &t, MsgType::HqAnnounce, o);
            }
        });
    }
    Ok(())
}
