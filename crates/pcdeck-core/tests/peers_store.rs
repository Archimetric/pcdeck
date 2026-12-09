//! R5-T4 내 기기 DB (PAIRING-SPEC v0.2.3 §6.2 P5·§4.6·§7.3·§8.5·§9·§12.3, SECURITY-REVIEW-1b N-09·N-12, MASTERPLAN-R5 AC-71·R-14·R-20).
//! 시험 DB 는 `%TEMP%\pcdeck-core-tests\` 아래 새 폴더에서만(RG5).

mod common;

use pcdeck_core::db::Database;
use pcdeck_core::event_log::EventKind;
use pcdeck_core::peers::Permission;
use pcdeck_core::peers::store::{
    self, CounterCheck, PENDING_CONFIRM_WINDOW_MS, PairedPeer, PendingDecision, PendingEvent, StoreError,
};
use pcdeck_core::peers::text::{PeerText, normalize_str};
use pcdeck_core::peers::types::{Allows, MsgType, PairingResult, PairingRole, PermLevel, RejectReason, Transport, TrustState};
use rusqlite::Connection;

const SELF_PK: [u8; 32] = [0x11; 32];

fn pk(tag: u8) -> [u8; 32] {
    [tag; 32]
}

fn open(name: &str) -> Database {
    let mut db = common::open_test_db(name);
    store::insert_self_row(db.conn_mut(), &SELF_PK, "이 PC").unwrap();
    db
}

fn peer<'a>(key: [u8; 32], name: &'a PeerText, p2m: Permission, m2p: Permission) -> PairedPeer<'a> {
    PairedPeer {
        public_key: key,
        display_name: name,
        app_version: None,
        transport: Transport::Lan,
        manual_address: None,
        last_address: Some("192.168.0.20"),
        perm_peer_to_me: p2m,
        perm_me_to_peer: m2p,
    }
}

fn events(c: &Connection, kind: &str) -> Vec<(String, Option<String>, Option<String>)> {
    let mut st = c.prepare("SELECT level, subject, detail_json FROM event_log WHERE kind = ?1 ORDER BY id").unwrap();
    st.query_map([kind], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?))).unwrap().map(Result::unwrap).collect()
}

#[test]
fn device_id_is_first_16_bytes_of_sha256_hex() {
    // 파이썬 hashlib.sha256 으로 계산한 값(시험 작성 때)
    assert_eq!(store::device_id_of(&[0u8; 32]).unwrap(), "66687aadf862bd776c8fc18b8e9f8e20");
    let mut nine = [0u8; 32];
    nine[0] = 9;
    assert_eq!(store::device_id_of(&nine).unwrap(), "34ec81dbdaf9148567dc4254f93852d3");
}

/// R-14 권한 행렬 — 순위 비교(N-12). 문자열 사전순이면 `view` ≥ `control` 이 참이 되는 것을 음성 대조로 보인다.
#[test]
fn r14_permission_matrix_uses_rank_only() {
    assert!("view" > "control" && "relay" > "control", "음성 대조: 사전순은 순위와 반대");
    let expect = |level: PermLevel, t: MsgType| -> bool {
        use MsgType::*;
        match t {
            UnpairNotice => true,
            Ping | StateRequest | PresetListRequest | HqAnnounce => level.rank() >= 1,
            WakeRelayRequest | NeighborProbeRequest => level.rank() >= 2,
            CleanupSummaryRequest | ModeApplyRequest | ModeRevertRequest | CleanupExecuteRequest | PowerRequest => level.rank() >= 3,
        }
    };
    for level in PermLevel::ALL {
        for t in MsgType::ALL {
            assert_eq!(t.permitted(*level), expect(*level, *t), "{} × {}", level.as_str(), t.as_str());
        }
    }
    // 핵심 칸
    assert!(!MsgType::WakeRelayRequest.permitted(PermLevel::View));
    assert!(MsgType::WakeRelayRequest.permitted(PermLevel::Relay));
    assert!(!MsgType::ModeApplyRequest.permitted(PermLevel::Relay), "relay 는 모드 적용을 포함하지 않는다(S-05 결재 ①)");
    assert!(!MsgType::Ping.permitted(PermLevel::None), "'none' 은 어떤 요구 권한도 만족하지 못한다");
    assert_eq!([PermLevel::None, PermLevel::View, PermLevel::Relay, PermLevel::Control].map(PermLevel::rank), [0, 1, 2, 3]);
}

/// §7.3 ⑤ 시각 검사 대상 = 제어성 종류(요구 권한 > view). 면제 목록은 사양 문장 그대로.
#[test]
fn control_class_table() {
    let exempt = ["ping", "state_request", "preset_list_request", "hq_announce", "unpair_notice"];
    for t in MsgType::ALL {
        assert_eq!(t.is_control_class(), !exempt.contains(&t.as_str()), "{}", t.as_str());
    }
    assert_eq!(MsgType::parse("screen_capture"), None, "없는 종류 = UNSUPPORTED_TYPE(§8.3)");
    use pcdeck_core::peers::types::{Phase, Switch};
    assert_eq!(MsgType::CleanupExecuteRequest.spec().switch, Some(Switch::Cleanup));
    assert_eq!(MsgType::PowerRequest.spec().switch, Some(Switch::Power));
    assert_eq!(MsgType::ModeApplyRequest.spec().switch, None, "모드 적용 스위치 없음(S-05 ①)");
    let r5b: Vec<&str> = MsgType::ALL.iter().filter(|t| t.spec().phase == Phase::R5b).map(|t| t.as_str()).collect();
    assert_eq!(r5b, ["mode_apply_request", "mode_revert_request", "cleanup_execute_request", "power_request"]);
}

#[test]
fn pairing_success_host_new_row_in_one_transaction() {
    let mut db = open("store-pair-new");
    let attempt = store::start_attempt(db.conn(), PairingRole::Host, 1_000, 121_000, None).unwrap();
    let name = normalize_str("test-pc\u{202E}");
    let saved = store::record_pairing_success(
        db.conn_mut(),
        PairingRole::Host,
        Some(attempt),
        &peer(pk(0x22), &name, Permission::View, Permission::Relay),
        5_000,
    )
    .unwrap();
    assert_eq!(saved.trust_state, TrustState::Trusted);
    assert_eq!(saved.previous_state, None);
    let row = store::load_device(db.conn(), &saved.device_id).unwrap().unwrap();
    assert_eq!(row.display_name, "test-pc", "정규화 값만 저장");
    assert_eq!((row.perm_peer_to_me, row.perm_me_to_peer), (PermLevel::View, PermLevel::Relay));
    assert_eq!(row.allows, Allows::OFF);
    assert_eq!((row.last_msg_counter_in, row.last_msg_counter_out), (0, 0));
    assert_eq!(row.paired_at_ms, Some(5_000));
    let (result, dev): (String, String) = db
        .conn()
        .query_row("SELECT result, device_id FROM pairing_attempts WHERE id = ?1", [attempt], |r| Ok((r.get(0)?, r.get(1)?)))
        .unwrap();
    assert_eq!((result.as_str(), dev.as_str()), ("approved", saved.device_id.as_str()));
    let ev = events(db.conn(), "peer_event");
    assert_eq!(ev.len(), 1);
    assert_eq!(ev[0].2.as_deref(), Some(r#"{"event":"paired"}"#));
    assert_eq!(ev[0].1.as_deref(), Some(format!("device:{}", saved.device_id).as_str()));
}

/// AC-71·R-20 (S-02): 옛 카운터(in=500)가 남은 `revoked` 행 + 같은 키로 다시 페어링 → in·out = 0, 첫 요청(counter 1) 통과.
/// 음성 대조군: 초기화가 없었다면(in=500 그대로) 같은 요청은 REPLAY.
#[test]
fn ac71_repairing_resets_counters_both_ways() {
    let mut db = open("store-ac71");
    let name = normalize_str("old");
    let first =
        store::record_pairing_success(db.conn_mut(), PairingRole::Joiner, None, &peer(pk(0x33), &name, Permission::Control, Permission::View), 10)
            .unwrap();
    assert_eq!(first.trust_state, TrustState::Pending, "조이너는 ack 뒤 pending(§4.6)");
    store::write_permission(db.conn(), &first.device_id, PermLevel::Control, Allows { cleanup: true, power: true }).unwrap();
    db.conn()
        .execute(
            "UPDATE devices SET trust_state = 'revoked', revoked_at_ms = 20, last_msg_counter_in = 500, last_msg_counter_out = 77 WHERE device_id = ?1",
            [&first.device_id],
        )
        .unwrap();
    assert_eq!(store::revoked_at_for_key(db.conn(), &pk(0x33)).unwrap(), Some(20), "승인 창 '연결을 끊었던 기기' 표시용");

    // 음성 대조군 — 초기화 없이 옛 카운터가 남은 쌍: 활성으로 되돌린 복사 행에서 counter 1 = REPLAY
    db.conn().execute("UPDATE devices SET trust_state = 'trusted' WHERE device_id = ?1", [&first.device_id]).unwrap();
    assert_eq!(store::accept_counter_in(db.conn(), &first.device_id, 1).unwrap(), CounterCheck::Replay);
    db.conn().execute("UPDATE devices SET trust_state = 'revoked' WHERE device_id = ?1", [&first.device_id]).unwrap();

    let name2 = normalize_str("새 이름");
    let again =
        store::record_pairing_success(db.conn_mut(), PairingRole::Host, None, &peer(pk(0x33), &name2, Permission::Relay, Permission::View), 30)
            .unwrap();
    assert_eq!(again.device_id, first.device_id, "같은 공개 키 = 같은 행(유일 색인)");
    assert_eq!(again.previous_state, Some(TrustState::Revoked));
    let row = store::load_device(db.conn(), &again.device_id).unwrap().unwrap();
    assert_eq!((row.last_msg_counter_in, row.last_msg_counter_out), (0, 0));
    assert_eq!(row.trust_state, TrustState::Trusted);
    assert_eq!(row.revoked_at_ms, None);
    assert_eq!(row.perm_peer_to_me, PermLevel::Relay);
    assert_eq!(row.allows, Allows::OFF, "다시 연결하면 스위치는 꺼진 채로 시작");
    assert_eq!(row.display_name, "새 이름");
    assert_eq!(store::accept_counter_in(db.conn(), &again.device_id, 1).unwrap(), CounterCheck::Accepted, "첫 요청 통과");
    assert_eq!(store::accept_counter_in(db.conn(), &again.device_id, 1).unwrap(), CounterCheck::Replay);
    assert_eq!(store::next_counter_out(db.conn(), &again.device_id).unwrap(), 1);
    assert_eq!(store::next_counter_out(db.conn(), &again.device_id).unwrap(), 2);
    let rows: i64 = db.conn().query_row("SELECT count(*) FROM devices WHERE is_self = 0", [], |r| r.get(0)).unwrap();
    assert_eq!(rows, 1);
}

#[test]
fn pairing_rejects_self_and_non_canonical_keys() {
    let mut db = open("store-bad-keys");
    let name = normalize_str("x");
    let r = store::record_pairing_success(db.conn_mut(), PairingRole::Host, None, &peer(SELF_PK, &name, Permission::View, Permission::View), 1);
    assert!(matches!(r, Err(StoreError::SelfKey)));
    // u = p = 2^255 − 19 (리틀 엔디언: ed ff … ff 7f) — 비정규
    let mut p = [0xffu8; 32];
    p[0] = 0xed;
    p[31] = 0x7f;
    let r = store::record_pairing_success(db.conn_mut(), PairingRole::Host, None, &peer(p, &name, Permission::View, Permission::View), 1);
    assert!(matches!(r, Err(StoreError::NonCanonicalKey)));
    let mut top = pk(0x44);
    top[31] |= 0x80;
    let r = store::record_pairing_success(db.conn_mut(), PairingRole::Host, None, &peer(top, &name, Permission::View, Permission::View), 1);
    assert!(matches!(r, Err(StoreError::NonCanonicalKey)), "최상위 비트 1");
    let rows: i64 = db.conn().query_row("SELECT count(*) FROM devices WHERE is_self = 0", [], |r| r.get(0)).unwrap();
    assert_eq!(rows, 0, "실패한 저장은 흔적 없음");
}

/// 사양 §9: 스위치는 control 일 때만, 권한을 낮추면 스위치 0, 자기 행·해제 행 거부.
#[test]
fn write_permission_rules() {
    let mut db = open("store-perm");
    let name = normalize_str("p");
    let id = store::record_pairing_success(db.conn_mut(), PairingRole::Host, None, &peer(pk(0x55), &name, Permission::View, Permission::View), 1)
        .unwrap()
        .device_id;
    let c = db.conn();
    let on = Allows { cleanup: true, power: true };
    for lvl in [PermLevel::None, PermLevel::View, PermLevel::Relay] {
        assert!(matches!(store::write_permission(c, &id, lvl, on), Err(StoreError::SwitchNeedsControl)), "{}", lvl.as_str());
    }
    assert_eq!(store::load_device(c, &id).unwrap().unwrap().perm_peer_to_me, PermLevel::View, "거부된 쓰기는 아무것도 바꾸지 않음");
    assert_eq!(store::write_permission(c, &id, PermLevel::Control, on).unwrap(), on);
    assert_eq!(store::load_device(c, &id).unwrap().unwrap().allows, on);
    // 권한을 낮추면 같은 쓰기에서 스위치 0
    assert_eq!(store::write_permission(c, &id, PermLevel::Relay, Allows::OFF).unwrap(), Allows::OFF);
    let row = store::load_device(c, &id).unwrap().unwrap();
    assert_eq!((row.perm_peer_to_me, row.allows), (PermLevel::Relay, Allows::OFF));
    let self_id = store::load_self(c).unwrap().unwrap().device_id;
    assert!(matches!(store::write_permission(c, &self_id, PermLevel::View, Allows::OFF), Err(StoreError::SelfRow)));
    c.execute("UPDATE devices SET trust_state = 'revoked' WHERE device_id = ?1", [&id]).unwrap();
    assert!(matches!(store::write_permission(c, &id, PermLevel::View, Allows::OFF), Err(StoreError::NotActive)));
    assert!(matches!(store::write_permission(c, "nope", PermLevel::View, Allows::OFF), Err(StoreError::NoSuchDevice)));
}

/// 사양 §9·§15 G-7: 권한·스위치 열을 쓰는 SQL 은 `peers/store.rs` 의 `write_permission` 한 곳뿐(제품 소스 전체).
#[test]
fn guarded_columns_are_written_in_one_place() {
    let src = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("src");
    let guarded = ["perm_peer_to_me", "allow_remote_cleanup", "allow_remote_power"];
    let mut hits = Vec::new();
    let mut stack = vec![src.clone()];
    while let Some(dir) = stack.pop() {
        for e in std::fs::read_dir(&dir).unwrap() {
            let p = e.unwrap().path();
            if p.is_dir() {
                stack.push(p);
                continue;
            }
            if p.extension().is_none_or(|x| x != "rs") || p.ends_with("db/schema.rs") {
                continue;
            }
            let text = std::fs::read_to_string(&p).unwrap();
            hits.extend(write_sites(&text, &guarded).into_iter().map(|l| format!("{}: {l}", p.strip_prefix(&src).unwrap().display())));
        }
    }
    assert_eq!(hits.len(), 1, "쓰기 위치: {hits:#?}");
    assert!(hits[0].contains("store.rs") && hits[0].contains("UPDATE devices SET perm_peer_to_me = ?2"), "{hits:?}");
    // 대조군: 검사 함수가 다른 모양의 쓰기도 잡는다
    assert_eq!(write_sites("x(\"INSERT INTO devices (device_id, allow_remote_power) VALUES (?1, 1)\")", &guarded).len(), 1);
    assert_eq!(write_sites("x(\"UPDATE devices SET display_name = ?2,\n allow_remote_cleanup = 1\")", &guarded).len(), 1);
    assert_eq!(write_sites("x(\"SELECT perm_peer_to_me FROM devices\")", &guarded).len(), 0);
}

/// `devices` 를 쓰는 SQL(`UPDATE devices`·`INSERT INTO devices`) 중 감시 열을 담는 곳. 문장 범위 = 그 글자부터 다음 `params!`·
/// `[]`·`;` 까지(여러 줄 리터럴 포함, 최대 800바이트).
fn write_sites(text: &str, guarded: &[&str]) -> Vec<String> {
    let mut out = Vec::new();
    for needle in ["UPDATE devices", "INSERT INTO devices"] {
        let mut from = 0;
        while let Some(i) = text[from..].find(needle) {
            let start = from + i;
            let rest = &text[start..];
            let mut end = rest.len().min(800);
            for stop in ["params!", "[]", ";"] {
                if let Some(j) = rest.find(stop) {
                    end = end.min(j);
                }
            }
            while !rest.is_char_boundary(end) {
                end -= 1;
            }
            let stmt = &rest[..end];
            if guarded.iter().any(|g| stmt.contains(g)) {
                out.push(stmt.lines().next().unwrap_or("").to_owned());
            }
            from = start + needle.len();
        }
    }
    out
}

/// §4.6 O-4 pending — 순수 판정(경과 시간 주입) 경계 + 조건부 저장.
#[test]
fn pending_transitions() {
    use PendingDecision::*;
    use PendingEvent::*;
    let w = PENDING_CONFIRM_WINDOW_MS;
    assert_eq!(w, 60_000);
    for (ev, elapsed, want) in [
        (RequestSucceeded, 0, BecomeTrusted),
        (RequestSucceeded, w + 5_000, BecomeTrusted),
        (PeerSaidRevoked, 0, BecomeRevoked),
        (AttemptFailed, 0, StayPending),
        (AttemptFailed, w - 1, StayPending),
        (AttemptFailed, w, BecomeRevoked),
        (Tick, w - 1, StayPending),
        (Tick, w, BecomeRevoked),
        (Tick, u64::MAX, BecomeRevoked),
    ] {
        assert_eq!(store::pending_decision(ev, elapsed), want, "{ev:?} @ {elapsed}");
    }

    let mut db = open("store-pending");
    let name = normalize_str("j");
    let id = store::record_pairing_success(db.conn_mut(), PairingRole::Joiner, None, &peer(pk(0x66), &name, Permission::View, Permission::View), 1)
        .unwrap()
        .device_id;
    let c = db.conn();
    assert!(!store::apply_pending_decision(c, &id, StayPending, 2).unwrap());
    assert!(store::apply_pending_decision(c, &id, BecomeTrusted, 3).unwrap());
    assert_eq!(store::load_device(c, &id).unwrap().unwrap().trust_state, TrustState::Trusted);
    assert!(!store::apply_pending_decision(c, &id, BecomeRevoked, 4).unwrap(), "늦게 온 해제 판정은 trusted 를 덮지 않는다");
    assert_eq!(store::load_device(c, &id).unwrap().unwrap().trust_state, TrustState::Trusted);

    let id2 = store::record_pairing_success(db.conn_mut(), PairingRole::Joiner, None, &peer(pk(0x67), &name, Permission::View, Permission::View), 1)
        .unwrap()
        .device_id;
    let c = db.conn();
    assert!(store::apply_pending_decision(c, &id2, store::pending_decision(Tick, w), 70_000).unwrap());
    let row = store::load_device(c, &id2).unwrap().unwrap();
    assert_eq!((row.trust_state, row.revoked_at_ms), (TrustState::Revoked, Some(70_000)), "행은 유지(기록)");
}

/// 해제 열(사양 §12.1 의 1 · §16 "MAC 해제 시 NULL"): `revoked`·시각·권한 둘 다 'none'·스위치 0·is_hq 0·주소·MAC NULL,
/// 공개 키·`device_id`·이름은 남김. 해제 경로 셋([연결 끊기] / 상대에게 해제당함 / pending 확인 실패) 모두 같은 열.
#[test]
fn revocation_clears_the_12_1_columns_on_every_path() {
    type Cols = (String, Option<i64>, String, String, i64, i64, i64, Option<String>, Option<String>, Option<String>, Vec<u8>, String);
    fn cols(c: &Connection, id: &str) -> Cols {
        c.query_row(
            "SELECT trust_state, revoked_at_ms, perm_peer_to_me, perm_me_to_peer, allow_remote_cleanup, allow_remote_power, is_hq, \
             last_address, manual_address, mac_addresses_json, public_key, display_name FROM devices WHERE device_id = ?1",
            [id],
            |r| {
                Ok((
                    r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?, r.get(4)?, r.get(5)?, r.get(6)?, r.get(7)?, r.get(8)?, r.get(9)?,
                    r.get(10)?, r.get(11)?,
                ))
            },
        )
        .unwrap()
    }
    let mut db = open("store-revoke");
    let name = normalize_str("full");
    let mut ids = Vec::new();
    for (k, role) in [(0x61u8, PairingRole::Host), (0x62, PairingRole::Host), (0x63, PairingRole::Joiner)] {
        let mut p = peer(pk(k), &name, Permission::Control, Permission::Control);
        p.manual_address = Some("test-pc.tailnet");
        p.transport = Transport::ManualAddress;
        let id = store::record_pairing_success(db.conn_mut(), role, None, &p, 1).unwrap().device_id;
        store::write_permission(db.conn(), &id, PermLevel::Control, Allows { cleanup: true, power: true }).unwrap();
        db.conn().execute("UPDATE devices SET mac_addresses_json = '[\"x\"]' WHERE device_id = ?1", [&id]).unwrap();
        ids.push(id);
    }
    db.conn().execute("UPDATE devices SET is_hq = 1 WHERE device_id = ?1", [&ids[0]]).unwrap();
    let expect = |c: &Connection, id: &str, k: u8, at: i64| {
        let got = cols(c, id);
        assert_eq!(
            got,
            ("revoked".into(), Some(at), "none".into(), "none".into(), 0, 0, 0, None, None, None, pk(k).to_vec(), "full".into()),
            "{id}"
        );
    };
    // ① [연결 끊기]
    assert!(store::revoke_device(db.conn_mut(), &ids[0], false, 100).unwrap());
    expect(db.conn(), &ids[0], 0x61, 100);
    assert!(!store::revoke_device(db.conn_mut(), &ids[0], false, 101).unwrap(), "이미 해제 — 바꾸지 않고 기록 없음");
    // ② 상대에게 해제당함
    assert!(store::revoke_device(db.conn_mut(), &ids[1], true, 200).unwrap());
    expect(db.conn(), &ids[1], 0x62, 200);
    let ev = events(db.conn(), "peer_event");
    let tail: Vec<Option<String>> = ev.iter().rev().take(2).map(|e| e.2.clone()).collect();
    assert_eq!(tail, [Some(r#"{"event":"revoked_by_peer"}"#.to_owned()), Some(r#"{"event":"revoked"}"#.to_owned())]);
    assert_eq!(ev.len(), 5, "paired 3 + revoked 1 + revoked_by_peer 1");
    let (actor, dev): (String, String) = db
        .conn()
        .query_row("SELECT actor, actor_device_id FROM event_log WHERE detail_json LIKE '%revoked_by_peer%'", [], |r| {
            Ok((r.get(0)?, r.get(1)?))
        })
        .unwrap();
    assert_eq!((actor.as_str(), dev.as_str()), ("remote", ids[1].as_str()));
    // ③ pending 확인 실패
    let d = store::pending_decision(PendingEvent::Tick, PENDING_CONFIRM_WINDOW_MS);
    assert!(store::apply_pending_decision(db.conn(), &ids[2], d, 300).unwrap());
    expect(db.conn(), &ids[2], 0x63, 300);
}

/// [새 열쇠 만들기] 의 일괄 해제도 §12.1 열을 비운다.
#[test]
fn key_replacement_revocation_clears_columns() {
    let mut db = open("store-replace-cols");
    let name = normalize_str("a");
    let mut p = peer(pk(0x71), &name, Permission::Control, Permission::View);
    p.manual_address = Some("10.0.0.9");
    let id = store::record_pairing_success(db.conn_mut(), PairingRole::Host, None, &p, 1).unwrap().device_id;
    store::write_permission(db.conn(), &id, PermLevel::Control, Allows { cleanup: true, power: false }).unwrap();
    store::replace_self_key(db.conn_mut(), &pk(0x72), "이 PC", 9).unwrap();
    let row = store::load_device(db.conn(), &id).unwrap().unwrap();
    assert_eq!(
        (row.trust_state, row.perm_peer_to_me, row.perm_me_to_peer, row.allows, row.last_address, row.manual_address),
        (TrustState::Revoked, PermLevel::None, PermLevel::None, Allows::OFF, None, None)
    );
}

/// 이 회차 조회·쓰기의 실행 계획(부서장 evidence — 증거 출력). 기기 조회는 기본 키·공개 키 유일 색인, 자기 행 조회와 90일 정리는
/// 전체 훑기(행 수 = 연결한 기기 몇 개·하루 몇 건 — 03 에 색인 없음, 추가는 03 변경).
#[test]
fn query_plans() {
    let db = open("store-plan");
    let plan = |sql: &str| -> String {
        let mut st = db.conn().prepare(&format!("EXPLAIN QUERY PLAN {sql}")).unwrap();
        let rows: Vec<String> = st.query_map([], |r| r.get::<_, String>(3)).unwrap().map(Result::unwrap).collect();
        rows.join(" | ")
    };
    let cases = [
        ("by_public_key", "SELECT device_id FROM devices WHERE public_key = x'00'", Some("idx_devices_public_key")),
        ("by_device_id", "SELECT display_name FROM devices WHERE device_id = 'a'", Some("sqlite_autoindex_devices_1")),
        ("update_by_device_id", "UPDATE devices SET last_msg_counter_in = 1 WHERE device_id = 'a' AND 1 > last_msg_counter_in", Some("sqlite_autoindex_devices_1")),
        ("self_row", "SELECT device_id FROM devices WHERE is_self = 1", None),
        ("active_rows", "SELECT device_id FROM devices WHERE is_self = 0 AND trust_state IN ('trusted', 'pending') ORDER BY rowid", None),
        ("prune_90d", "DELETE FROM pairing_attempts WHERE started_at_ms < 5", None),
        ("attempt_by_id", "UPDATE pairing_attempts SET wrong_code_count = wrong_code_count + 1 WHERE id = 1", Some("INTEGER PRIMARY KEY")),
    ];
    for (name, sql, want) in cases {
        let p = plan(sql);
        println!("PLAN {name}: {p}");
        if let Some(w) = want {
            assert!(p.contains(w), "{name}: {p}");
        }
    }
}

/// N-09: 요청자는 `perm_granted` 로 `perm_me_to_peer` 를 맞춘다 — trusted 행만, 판정 불사용.
#[test]
fn n09_perm_me_to_peer_follows_granted() {
    let mut db = open("store-n09");
    let name = normalize_str("h");
    let id = store::record_pairing_success(db.conn_mut(), PairingRole::Host, None, &peer(pk(0x77), &name, Permission::View, Permission::View), 1)
        .unwrap()
        .device_id;
    let c = db.conn();
    assert!(store::update_perm_me_to_peer(c, &id, Permission::Relay).unwrap());
    assert!(!store::update_perm_me_to_peer(c, &id, Permission::Relay).unwrap(), "같은 값이면 바뀐 것 없음");
    let row = store::load_device(c, &id).unwrap().unwrap();
    assert_eq!((row.perm_me_to_peer, row.perm_peer_to_me), (PermLevel::Relay, PermLevel::View), "받는 쪽 권한(perm_peer_to_me)은 그대로");
    assert_eq!(pcdeck_core::peers::types::parse_perm_granted("control"), Some(Permission::Control));
    assert_eq!(pcdeck_core::peers::types::parse_perm_granted("none"), None);
    assert_eq!(pcdeck_core::peers::types::parse_perm_granted("Control"), None);
    c.execute("UPDATE devices SET trust_state = 'revoked' WHERE device_id = ?1", [&id]).unwrap();
    assert!(!store::update_perm_me_to_peer(c, &id, Permission::Control).unwrap(), "해제된 행은 바꾸지 않음");
    assert!(pcdeck_core::peers::types::STATE_RESPONSE_KEYS.contains(&"perm_granted"));
}

#[test]
fn pairing_attempts_lifecycle_and_90_day_prune() {
    let mut db = open("store-attempts");
    let day = 24 * 60 * 60 * 1000i64;
    let now = 400 * day;
    let c = db.conn();
    let old = store::start_attempt(c, PairingRole::Host, now - 91 * day, now - 91 * day + 120_000, Some("192.168.0.9")).unwrap();
    let edge = store::start_attempt(c, PairingRole::Joiner, now - 90 * day, now - 90 * day + 120_000, None).unwrap();
    let fresh = store::start_attempt(c, PairingRole::Host, now - day, now - day + 120_000, None).unwrap();
    store::set_attempt_peer_label(c, old, &normalize_str("누군가\u{202E}")).unwrap();
    assert_eq!(store::record_wrong_code(c, fresh).unwrap(), 1);
    assert_eq!(store::record_wrong_code(c, fresh).unwrap(), 2);
    store::finish_attempt(c, fresh, PairingResult::Locked, now).unwrap();
    assert!(store::finish_attempt(c, fresh, PairingResult::Approved, now).is_err(), "approved 는 성공 저장만");
    let label: String = c.query_row("SELECT peer_label FROM pairing_attempts WHERE id = ?1", [old], |r| r.get(0)).unwrap();
    assert_eq!(label, "누군가");

    let n = store::prune_pairing_attempts(db.conn_mut(), now).unwrap();
    assert_eq!(n, 1, "90일보다 오래된 것만(정확히 90일 = 남김)");
    let left: Vec<i64> = {
        let mut st = db.conn().prepare("SELECT id FROM pairing_attempts ORDER BY id").unwrap();
        st.query_map([], |r| r.get(0)).unwrap().map(Result::unwrap).collect()
    };
    assert_eq!(left, vec![edge, fresh]);
    let ev = events(db.conn(), EventKind::RetentionPrune.as_str());
    assert_eq!(ev.last().unwrap().2.as_deref(), Some(r#"{"deleted_rows":1,"table":"pairing_attempts"}"#));
    assert_eq!(store::prune_pairing_attempts(db.conn_mut(), now).unwrap(), 0);
    assert_eq!(events(db.conn(), EventKind::RetentionPrune.as_str()).len(), 1, "지운 것이 없으면 기록 없음");
}

#[test]
fn peer_rejected_record_shape() {
    let db = open("store-rejected");
    for r in RejectReason::ALL {
        store::record_rejections(db.conn(), *r, 3, 60, 9).unwrap();
    }
    let ev = events(db.conn(), "peer_rejected");
    assert_eq!(ev.len(), RejectReason::ALL.len());
    assert_eq!(ev[0].0, "warn");
    assert_eq!(ev[0].2.as_deref(), Some(r#"{"count":3,"reason":"address","window_sec":60}"#));
}

/// [새 열쇠 만들기] DB 쪽 — 연결 기기 전부 revoked, 자기 행 새 키, 자기 id 를 가리키는 자식 행도 옮김, key_replaced.
#[test]
fn replace_self_key_revokes_all_and_moves_self_id() {
    let mut db = open("store-replace");
    let name = normalize_str("a");
    let t = store::record_pairing_success(db.conn_mut(), PairingRole::Host, None, &peer(pk(0x21), &name, Permission::View, Permission::View), 1)
        .unwrap()
        .device_id;
    let p = store::record_pairing_success(db.conn_mut(), PairingRole::Joiner, None, &peer(pk(0x23), &name, Permission::View, Permission::View), 1)
        .unwrap()
        .device_id;
    let old_self = store::load_self(db.conn()).unwrap().unwrap().device_id;
    // 설계상 없지만 있더라도 교체가 막히지 않는지 — 자기 id 를 가리키는 자식 행 하나
    db.conn()
        .execute("INSERT INTO pairing_attempts (role, started_at_ms, expires_at_ms, device_id) VALUES ('host', 1, 2, ?1)", [&old_self])
        .unwrap();
    let new_pk = pk(0x31);
    let r = store::replace_self_key(db.conn_mut(), &new_pk, "이 PC", 50).unwrap();
    assert_eq!((r.old_device_id.as_deref(), r.revoked), (Some(old_self.as_str()), 2));
    let me = store::load_self(db.conn()).unwrap().unwrap();
    assert_eq!((me.public_key, me.device_id.clone()), (new_pk, store::device_id_of(&new_pk).unwrap()));
    for id in [&t, &p] {
        assert_eq!(store::load_device(db.conn(), id).unwrap().unwrap().trust_state, TrustState::Revoked);
    }
    let moved: String = db.conn().query_row("SELECT device_id FROM pairing_attempts", [], |r| r.get(0)).unwrap();
    assert_eq!(moved, me.device_id);
    let fk: i64 = db.conn().query_row("SELECT count(*) FROM pragma_foreign_key_check", [], |r| r.get(0)).unwrap();
    assert_eq!(fk, 0);
    let ev = events(db.conn(), "peer_event");
    assert_eq!(ev.last().unwrap().2.as_deref(), Some(r#"{"event":"key_replaced"}"#));
    assert_eq!(ev.last().unwrap().0, "warn");
}

/// 설정 `peer_port` — 검사·ack(IF-08). 값은 빈 값(미정) 또는 1024~49151.
#[test]
fn peer_port_setting_and_ack() {
    use pcdeck_core::peers::types::parse_peer_port;
    use pcdeck_core::settings::store as ss;
    assert_eq!(parse_peer_port(""), Ok(None));
    assert_eq!(parse_peer_port("1024"), Ok(Some(1024)));
    assert_eq!(parse_peer_port("49151"), Ok(Some(49151)));
    for bad in ["1023", "49152", "0", "65535", "01024", "+2000", " 2000", "2000a", "99999999999"] {
        assert_eq!(parse_peer_port(bad), Err(()), "{bad}");
    }
    let mut db = open("store-port");
    assert!(!store::ack_peer_port(db.conn_mut(), "", 1).unwrap(), "저장 값이 없으면(기본) 적용 대기가 아님");
    ss::set(db.conn(), "peer_port", "40000", 2).unwrap();
    assert!(ss::set(db.conn(), "peer_port", "50000", 2).is_err());
    assert!(!store::ack_peer_port(db.conn_mut(), "41000", 3).unwrap(), "다른 값으로는 ack 하지 않음");
    assert!(store::ack_peer_port(db.conn_mut(), "40000", 4).unwrap());
    let consumer: String =
        db.conn().query_row("SELECT applied_by FROM settings WHERE setting_key = 'peer_port'", [], |r| r.get(0)).unwrap();
    assert_eq!(consumer, "peers_listener");
}
