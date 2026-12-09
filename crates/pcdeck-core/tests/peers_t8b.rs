//! R5-T8b 시험 — T10 보안 구현 검토(SECURITY-REVIEW-2) 지적과 T8 발견의 수정을 확인한다(원장 R-007).
//!
//! - F-2: `pairing_attempts` 90일 정리가 서비스 시작·주기 처리(1시간)·유휴 배경 스레드에서 실제로 불린다(대조: 89일 행은 남는다,
//!   1시간 안 두 번째 주기는 돌지 않는다).
//! - F-3·F-4: 머리말 뒤 침묵(첫 메시지 없음)도 주소별 실패로 세어 1분 무시가 걸린다(단조 1분 뒤 자동 해제 — 래치 아님). 그런 연결은
//!   기기 키를 꺼내지 않는다(키 파일 복호 0).
//! - F-4: 기기 키는 서비스마다 한 번만 푼다 — IK 연결(받기·걸기)을 여러 번 해도 키 파일 복호(DPAPI) 0. 실행 중 키 파일이 손상돼도
//!   새 키를 만들지 않고(파일 그대로), 다음 시작에서 "읽을 수 없음".
//! - F-6: 조이너가 먼저 승인한 뒤 호스트가 결정하는 동안 승인 대기 루프는 잠들어 기다린다(45초 동안 돈 횟수 상한), 결정은 바로 깨운다.
//! - T8 발견 4(일부): 해제 뒤 본체 DB 파일에 해제한 기기의 MAC 바이트·글자 0(체크포인트로 WAL 을 본체로 옮긴 뒤 본다 — WAL 파일
//!   자체를 비우는 부분은 이 회차 미완, 보고서). 서비스 연결의 `secure_delete` 는 90일 정리로 지운 행의 주소를 본체 파일에서 지운다
//!   (음성 대조: 켜지 않은 연결의 DELETE 는 글자가 남는다).
//!
//! 루프백만(T5 하네스 주소), 시험 홈만(`%TEMP%\pcdeck-core-tests\` — 노드 가드가 성공·실패와 관계없이 정리). 모든 소켓 시험 끝에
//! [`assert_loopback_only`].

#[path = "peers_proto_support.rs"]
mod support;

use std::net::IpAddr;
use std::time::{Duration, Instant};

use pcdeck_core::db::Database;
use pcdeck_core::peers::addr::Header;
use pcdeck_core::peers::net::{Limits, harness, sock, tcp};
use pcdeck_core::peers::store;
use pcdeck_core::peers::types::{PairingRole, TrustState};
use pcdeck_core::peers::{PRUNE_EVERY_MS, keys, poll};
use support::*;

const T: Duration = Duration::from_secs(15);
const DAY: i64 = 24 * 60 * 60 * 1000;

fn has(hay: &[u8], needle: &[u8]) -> bool {
    !needle.is_empty() && hay.windows(needle.len()).any(|w| w == needle)
}

fn attempt_ids(db: &Database) -> Vec<i64> {
    let mut st = db.conn().prepare("SELECT id FROM pairing_attempts ORDER BY id").unwrap();
    st.query_map([], |r| r.get(0)).unwrap().map(Result::unwrap).collect()
}

fn prune_events(db: &Database) -> i64 {
    db.conn()
        .query_row(
            "SELECT COUNT(*) FROM event_log WHERE kind = 'retention_prune' AND detail_json LIKE '%pairing_attempts%'",
            [],
            |r| r.get(0),
        )
        .unwrap()
}

// ---------------------------------------------------------------- F-2

/// F-2: 시작 때 한 번 + 주기 처리 1시간마다. 90일 넘은 행만 지운다(89일 대조군은 남음), 정리는 `retention_prune` 1행을 남긴다.
#[test]
fn f2_pairing_attempts_prune_is_wired_to_start_and_tick() {
    let n = node("pr");
    let now = n.wall_now();
    let (old, young) = {
        let db = n.db();
        let old = store::start_attempt(db.conn(), PairingRole::Host, now - 91 * DAY, now - 91 * DAY + 120_000, Some("192.168.7.7:46410")).unwrap();
        let young = store::start_attempt(db.conn(), PairingRole::Joiner, now - 89 * DAY, now - 89 * DAY + 120_000, None).unwrap();
        (old, young)
    };
    let runs0 = n.core().prune_runs();
    assert!(runs0 >= 1, "서비스 시작 때 한 번 돌았다");
    // ① 시작 경로: 다시 시작하면 지워진다.
    let n = restart(n);
    {
        let db = n.db();
        assert_eq!(attempt_ids(&db), vec![young], "시작 때 정리 — 91일 행만 지움(89일 대조군 남음)");
        assert_eq!(prune_events(&db), 1, "retention_prune{{table:pairing_attempts}} 1행");
    }
    let _ = old;
    // ② 주기 처리 경로: 1시간 안에는 다시 돌지 않고(행 남음), 1시간이 지나면 지운다.
    let now = n.wall_now();
    let old2 = store::start_attempt(n.db().conn(), PairingRole::Host, now - 100 * DAY, now - 100 * DAY + 120_000, None).unwrap();
    let r0 = n.core().prune_runs();
    n.svc.tick();
    assert_eq!(n.core().prune_runs(), r0, "1시간 안 — 돌지 않음");
    assert!(attempt_ids(&n.db()).contains(&old2));
    n.clock.advance(PRUNE_EVERY_MS);
    n.svc.tick();
    assert_eq!(n.core().prune_runs(), r0 + 1, "1시간 뒤 주기 처리가 정리");
    assert_eq!(attempt_ids(&n.db()), vec![young]);
    assert_eq!(prune_events(&n.db()), 2);
}

/// F-2 + T8 발견 4: 90일 정리로 지운 행의 출발 주소가 본체 DB 파일에 남지 않는다 — 서비스 연결의 `secure_delete`(지운 칸을 0 으로).
/// (같은 DELETE 를 secure_delete 없이 하면 글자가 남는다 — `t8_4_…` 의 음성 대조.) WAL 은 체크포인트(FULL)로 본체에 옮긴 뒤 본체만 본다.
#[test]
fn f2_pruned_address_is_scrubbed_from_the_main_db_file() {
    let n = node("pz");
    let now = n.wall_now();
    let canary = "198.18.77.123:46410";
    {
        let db = n.db();
        store::start_attempt(db.conn(), PairingRole::Host, now - 120 * DAY, now - 120 * DAY + 120_000, Some(canary)).unwrap();
        db.conn().query_row("PRAGMA wal_checkpoint(FULL)", [], |_| Ok(())).unwrap();
    }
    assert!(has(&std::fs::read(n.home.db_path()).unwrap(), canary.as_bytes()), "양성 대조: 정리 전 본체에 주소");
    n.clock.advance(PRUNE_EVERY_MS);
    n.svc.tick();
    assert!(attempt_ids(&n.db()).is_empty());
    n.db().conn().query_row("PRAGMA wal_checkpoint(FULL)", [], |_| Ok(())).unwrap();
    assert!(!has(&std::fs::read(n.home.db_path()).unwrap(), canary.as_bytes()), "정리한 주소가 본체 DB 파일에 남지 않는다");
}

/// F-2: 유휴(연결 기기 0·대기 없음)로 잠든 배경 스레드도 깨어나면 정리한다(실제로는 최대 1시간마다 깬다 — 여기서는 깨움 신호로).
#[test]
fn f2_idle_background_thread_prunes_when_it_wakes() {
    let n = node_with("pi", NodeOpts { background: true, ..NodeOpts::default() });
    wait_for("배경 스레드가 잠듦", T, || n.core().idle_stats().idle_sleeps >= 1);
    let now = n.wall_now();
    store::start_attempt(n.db().conn(), PairingRole::Host, now - 95 * DAY, now - 95 * DAY + 120_000, None).unwrap();
    let r0 = n.core().prune_runs();
    n.clock.advance(PRUNE_EVERY_MS);
    n.core().wake_ticker();
    wait_for("유휴 스레드의 정리", T, || n.core().prune_runs() == r0 + 1);
    assert!(attempt_ids(&n.db()).is_empty());
    assert!(n.core().is_idle(), "정리 뒤에도 유휴(소켓·주기 일 없음)");
}

// ---------------------------------------------------------------- F-3 · F-4 (머리말 뒤 침묵)

/// 이 주소에서 `Link` 머리말만 보내고 침묵 → 닫힐 때까지 걸린 시간.
fn silent_after_header(to: std::net::SocketAddr, from: std::net::Ipv4Addr) -> Duration {
    let t0 = Instant::now();
    let mut s = tcp::dial(to, Some(IpAddr::V4(from)), Header::Link, Duration::from_secs(2), POLICY).expect("연결");
    assert!(closed_silently(&mut s, Duration::from_secs(3)), "바이트 0 으로 닫혀야 함");
    t0.elapsed()
}

/// 머리말 없이 침묵 → 닫힐 때까지.
fn silent_no_header(to: std::net::SocketAddr, from: std::net::Ipv4Addr) -> Duration {
    let t0 = Instant::now();
    let mut s = sock::connect_from(IpAddr::V4(from), to, Duration::from_secs(2)).expect("연결");
    assert!(closed_silently(&mut s, Duration::from_secs(3)));
    t0.elapsed()
}

/// F-3·F-4: 실제 서비스(`serve_link`) 경로. 짧은 시한(0.4초)·작은 계수(2)로 줄여 본다 — 규칙은 운영 값과 같다(계수 초과 → 1분 무시).
#[test]
fn f3_f4_silence_after_header_is_struck_ignored_then_released() {
    let limits = Limits { handshake_ms: 400, prefilter_strikes: 2, ..Limits::PRODUCTION };
    let h = node_with("sl", NodeOpts { limits: Some(limits), ..NodeOpts::default() });
    start_host(&h, false); // 수신 소켓을 연다(대기 120초 — 단조)
    let dec0 = h.core().key_decrypt_count();
    let src = harness::loopback_ip();
    // 머리말 뒤 침묵 3번: 매번 시한(0.4초)에 닫힘 → 실패 3 > 2.
    for i in 0..3 {
        let t = silent_after_header(h.addr(), src);
        assert!(t >= Duration::from_millis(350), "{i}번째: 시한까지 기다림 {t:?}");
    }
    // 같은 주소의 다음 연결은 받자마자 닫힌다(1분 무시).
    let t = silent_after_header(h.addr(), src);
    assert!(t < Duration::from_millis(250), "무시 중이면 즉시 닫힘 {t:?}");
    // 다른 주소는 그대로(주소별).
    let other = harness::loopback_ip();
    assert!(silent_after_header(h.addr(), other) >= Duration::from_millis(350));
    // 단조 1분 뒤 자동 해제(래치 아님 — 벽시계와 무관).
    h.clock.advance(60_000);
    assert!(silent_after_header(h.addr(), src) >= Duration::from_millis(350), "1분 뒤 풀림");
    // 머리말 단계(머리말 없이 침묵)도 같은 계수.
    let third = harness::loopback_ip();
    for _ in 0..3 {
        assert!(silent_no_header(h.addr(), third) >= Duration::from_millis(350));
    }
    assert!(silent_no_header(h.addr(), third) < Duration::from_millis(250), "머리말 전 침묵도 세어 무시");
    // F-4: 첫 메시지 없이 끝난 연결은 기기 키를 꺼내지 않았다(키 파일 복호 0).
    assert_eq!(h.core().key_decrypt_count(), dec0, "머리말만 보낸 연결 = 키 복호 0");
    assert_loopback_only();
}

// ---------------------------------------------------------------- F-4 (키를 한 번만 푼다)

#[test]
fn f4_device_key_is_decrypted_once_per_service_and_never_regenerated() {
    let h = node("kh");
    let j = node("kj");
    let (jid, hid) = pair(&h, &j, "view", "view");
    wait_trusted(&j, &hid);
    let (dh, dj) = (h.core().key_decrypt_count(), j.core().key_decrypt_count());
    assert!(dh <= 2 && dj <= 2, "시작 판정 + 첫 생성 판정뿐 ({dh}, {dj})");
    for _ in 0..5 {
        // 받는 쪽 기기당 초당 5건 제한(단조 — 시험 시계는 멈춰 있다)에 걸리지 않게 두 시계를 1초씩 민다.
        h.clock.advance(1_100);
        j.clock.advance(1_100);
        poll::poll_now(j.core(), &hid).expect("j→h 상태 요청");
        poll::poll_now(h.core(), &jid).expect("h→j 상태 요청");
    }
    assert_eq!((h.core().key_decrypt_count(), j.core().key_decrypt_count()), (dh, dj), "IK 연결 20번(받기·걸기 각 10) 동안 키 파일 복호 0");
    // 실행 중 키 파일 손상: 이미 푼 같은 키로 계속 응답하고, 새 키를 만들지 않는다(파일은 손상된 그대로).
    let p = keys::key_path(&h.home).unwrap();
    let mut bytes = std::fs::read(&p).unwrap();
    let mid = bytes.len() / 2;
    bytes[mid] ^= 0x5A;
    std::fs::write(&p, &bytes).unwrap();
    poll::poll_now(j.core(), &hid).expect("손상 뒤에도 메모리 사본의 같은 키로 응답");
    assert_eq!(std::fs::read(&p).unwrap(), bytes, "조용한 재생성 0");
    // 다음 시작의 판정은 "읽을 수 없음"(T4 규칙 그대로).
    let h2 = restart(h);
    assert_eq!(s(h2.ok("peers.list", "{}").get("self").unwrap(), "key_state"), "unreadable");
    assert_eq!(std::fs::read(&p).unwrap(), bytes, "재시작해도 재생성 0");
    assert_loopback_only();
}

// ---------------------------------------------------------------- F-6

/// F-6: 조이너가 먼저 [연결] 한 뒤 호스트가 결정하는 동안(승인 창 60초) 호스트 승인 대기 루프가 몇 번 도는가. 고치기 전에는 닫힌
/// 통로가 즉시 돌아와 쉬지 않고 돌았다(초당 수십만 번). 이제는 결정·멈춤이 깨울 때까지 최대 200 ms 씩 잔다 → 60초에 ≤ 300 + 여유.
/// 시험 시계는 멈춰 있으므로(단조 승인 시한은 지나지 않음) 실제 시간으로 45초 기다린다 — 연결 읽기 시한(실제 시간, 승인 60초 + 5초)
/// 안에 여유를 두려고 60초 전부는 쓰지 않는다.
#[test]
fn f6_host_sleeps_while_waiting_for_its_own_decision() {
    let h = node("ah");
    let j = node("aj");
    let code = start_host(&h, false);
    join_until_code(&j, h.addr());
    j.ok("pairing.enter_code", &format!(r#"{{"code":"{code}"}}"#));
    wait_for("양쪽 승인 창", T, || host_phase(&h) == "approval" && joiner_phase(&j) == "approval");
    j.ok("pairing.approve", r#"{"perm":"view"}"#);
    wait_for("조이너 상대 대기", T, || joiner_phase(&j) == "waiting_peer");
    std::thread::sleep(Duration::from_millis(500)); // 조이너의 approve 가 호스트 읽기 스레드에 닿을 때까지
    let t0 = h.core().approval_turns();
    let w0 = Instant::now();
    std::thread::sleep(Duration::from_secs(45));
    let turns = h.core().approval_turns() - t0;
    let secs = w0.elapsed().as_secs_f64();
    eprintln!("F-6 호스트 승인 대기 루프: {secs:.1}초 동안 {turns}번 ({:.1}/초)", turns as f64 / secs);
    assert!(turns as f64 <= secs * 5.0 + 60.0, "잠들어 기다려야 함: {turns}번 / {secs:.1}초");
    assert!(turns >= 10, "루프는 살아 있다(시한·멈춤을 본다): {turns}");
    assert_eq!(host_phase(&h), "approval", "여전히 승인 창");
    // 이 PC 사용자의 결정이 잠든 루프를 바로 깨운다.
    let t = Instant::now();
    h.ok("pairing.approve", r#"{"perm":"view"}"#);
    wait_for("호스트 끝", T, || host_phase(&h) == "idle");
    assert!(t.elapsed() < Duration::from_secs(2), "결정 뒤 곧바로 진행 {:?}", t.elapsed());
    wait_trusted(&j, &h.self_id());
    assert_loopback_only();
}

/// F-6: 잠든 승인 대기는 [취소] 로도 바로 끝난다(세션이 사라지면 루프가 끝남).
#[test]
fn f6_cancel_ends_the_sleeping_approval_wait() {
    let h = node("ch");
    let j = node("cj");
    let code = start_host(&h, false);
    join_until_code(&j, h.addr());
    j.ok("pairing.enter_code", &format!(r#"{{"code":"{code}"}}"#));
    wait_for("양쪽 승인 창", T, || host_phase(&h) == "approval" && joiner_phase(&j) == "approval");
    j.ok("pairing.approve", r#"{"perm":"view"}"#);
    wait_for("조이너 상대 대기", T, || joiner_phase(&j) == "waiting_peer");
    std::thread::sleep(Duration::from_millis(500));
    h.ok("pairing.cancel", r#"{"role":"host"}"#);
    wait_for("조이너 실패(호스트가 끊음)", T, || joiner_phase(&j) == "failed");
    let jrow = j.db();
    let trusted: i64 = jrow.conn().query_row("SELECT COUNT(*) FROM devices WHERE is_self = 0", [], |r| r.get(0)).unwrap();
    assert_eq!(trusted, 0, "한쪽만 승인 → 저장 0(AC-24)");
    assert_loopback_only();
}

// ---------------------------------------------------------------- T8 발견 4 (secure_delete)

fn mac_needles(m: [u8; 6]) -> Vec<Vec<u8>> {
    let up: Vec<String> = m.iter().map(|b| format!("{b:02X}")).collect();
    let lo: Vec<String> = m.iter().map(|b| format!("{b:02x}")).collect();
    let mut v: Vec<Vec<u8>> = vec![m.to_vec()];
    for t in [up.join(":"), up.join("-"), lo.join(":"), lo.join("-"), lo.concat()] {
        v.push(t.into_bytes());
    }
    v
}

fn mac_cell(n: &Node, device_id: &str) -> Option<String> {
    n.db()
        .conn()
        .query_row("SELECT mac_addresses_json FROM devices WHERE device_id = ?1", [device_id], |r| r.get(0))
        .unwrap()
}

fn main_db_bytes(n: &Node) -> Vec<u8> {
    std::fs::read(n.home.db_path()).unwrap()
}

/// 해제 뒤 본체 DB 파일에 해제한 기기의 MAC 0 — 체크포인트(FULL)로 WAL 을 본체에 옮긴 뒤 **본체만** 본다. 이 결과는 `secure_delete`
/// 없이도 같았다(실측 — MAC 칸 NULL 갱신이 같은 자리를 덮는다). T8 발견 4 의 흔적은 **WAL 파일의 옛 프레임**이며, WAL 을 0바이트로
/// 자르는 체크포인트는 이 회차에 넣지 못했다(보고서 — 파괴 명령 관문). 아래 음성 대조는 `secure_delete` 의 실제 효과(DELETE)를 본다.
#[test]
fn t8_4_revoked_peer_mac_leaves_no_trace_in_the_main_db_file() {
    let h = node("mh");
    let j = node("mj");
    let (jid, hid) = pair(&h, &j, "relay", "relay");
    wait_trusted(&j, &hid);
    poll::poll_now(h.core(), &jid).unwrap();
    poll::poll_now(j.core(), &hid).unwrap();
    let (mac_h, mac_j) = (h.env.macs[0], j.env.macs[0]);
    // 양성 대조: 해제 전에는 상대 MAC 이 저장돼 있다(체크포인트 뒤 본체에서 보인다).
    for (n, peer_mac, peer_id) in [(&h, mac_j, &jid), (&j, mac_h, &hid)] {
        assert!(mac_cell(n, peer_id).is_some(), "{}: 상태 교환으로 MAC 저장", n.name);
        let db = n.db();
        db.conn().query_row("PRAGMA wal_checkpoint(FULL)", [], |_| Ok(())).unwrap();
        let bytes = main_db_bytes(n);
        assert!(mac_needles(peer_mac).iter().any(|x| has(&bytes, x)), "{}: 양성 대조 — 해제 전 본체에 MAC", n.name);
    }
    j.ok("peers.revoke", &format!(r#"{{"device_id":"{hid}"}}"#));
    wait_for("호스트가 해제당함", T, || h.row(&jid).trust_state == TrustState::Revoked);
    for (n, peer_mac, peer_id) in [(&h, mac_j, &jid), (&j, mac_h, &hid)] {
        assert!(mac_cell(n, peer_id).is_none(), "{}: 해제 → MAC 칸 NULL(§16)", n.name);
        let db = n.db();
        db.conn().query_row("PRAGMA wal_checkpoint(FULL)", [], |_| Ok(())).unwrap();
        let bytes = main_db_bytes(n);
        let left: Vec<usize> = mac_needles(peer_mac).iter().enumerate().filter(|(_, x)| has(&bytes, x)).map(|(i, _)| i).collect();
        assert!(left.is_empty(), "{}: 해제 뒤 본체 DB 에 MAC 흔적 {left:?}", n.name);
    }
    // 음성 대조(검사 도구): secure_delete 를 켜지 않은 연결에서 지운 행의 글자는 파일(빈 칸 목록)에 남고 이 검사가 잡는다. 같은 일을
    // secure_delete 를 켠 연결에서 하면 남지 않는다(서비스 연결과 같은 설정).
    for (secure, expect_left) in [(false, true), (true, false)] {
        let db = h.db();
        let on: i64 = db.conn().query_row(&format!("PRAGMA secure_delete = {}", i32::from(secure)), [], |r| r.get(0)).unwrap();
        assert_eq!(on, i64::from(secure));
        let canary = format!("T8B-CANARY-{}-0123456789abcdef", i32::from(secure));
        let id = store::start_attempt(db.conn(), PairingRole::Host, 1, 2, Some(&canary)).unwrap();
        db.conn().query_row("PRAGMA wal_checkpoint(FULL)", [], |_| Ok(())).unwrap();
        assert!(has(&main_db_bytes(&h), canary.as_bytes()), "대조 준비: 행이 본체에 있다");
        db.conn().execute("DELETE FROM pairing_attempts WHERE id = ?1", [id]).unwrap();
        db.conn().query_row("PRAGMA wal_checkpoint(FULL)", [], |_| Ok(())).unwrap();
        assert_eq!(has(&main_db_bytes(&h), canary.as_bytes()), expect_left, "secure_delete={secure}: 지운 글자가 본체에 남는가");
    }
    assert_loopback_only();
}

/// T8 발견 4(나머지): 해제 뒤 **WAL 파일**에도 해제한 기기의 MAC 0 — 해제 경로(사용자 해제·해제당함)가 `wal_checkpoint(TRUNCATE)` 로
/// WAL 을 비운다. 양성 대조: 해제 전 WAL 파일에 상대 MAC 이 보인다(FULL 체크포인트는 WAL 파일을 자르지 않는다 — 그래서 남던 흔적).
#[test]
fn t8_4_revoke_truncates_the_wal_so_no_mac_frames_remain() {
    let h = node("wh");
    let j = node("wj");
    let (jid, hid) = pair(&h, &j, "relay", "relay");
    wait_trusted(&j, &hid);
    poll::poll_now(h.core(), &jid).unwrap();
    poll::poll_now(j.core(), &hid).unwrap();
    let wal = |n: &Node| std::fs::read(format!("{}-wal", n.home.db_path().display())).unwrap_or_default();
    let (mac_h, mac_j) = (h.env.macs[0], j.env.macs[0]);
    for (n, peer_mac) in [(&h, mac_j), (&j, mac_h)] {
        assert!(mac_needles(peer_mac).iter().any(|x| has(&wal(n), x)), "{}: 양성 대조 — 해제 전 WAL 에 MAC", n.name);
    }
    j.ok("peers.revoke", &format!(r#"{{"device_id":"{hid}"}}"#));
    wait_for("호스트가 해제당함", T, || h.row(&jid).trust_state == TrustState::Revoked);
    // 상태가 "해제" 로 보이는 것(행 갱신 커밋)과 WAL 비우기(그 뒤 문 갱신을 거쳐) 사이에 짧은 틈이 있다 — 실측 약 0.5초. 비워질 때까지
    // 기다리되 시한(T)을 둔다.
    for (n, peer_mac) in [(&h, mac_j), (&j, mac_h)] {
        let clean = || !mac_needles(peer_mac).iter().any(|x| has(&wal(n), x));
        wait_for(&format!("{}: 해제 뒤 WAL 에서 MAC 이 사라짐", n.name), T, clean);
        let bytes = wal(n);
        let left: Vec<usize> = mac_needles(peer_mac).iter().enumerate().filter(|(_, x)| has(&bytes, x)).map(|(i, _)| i).collect();
        assert!(left.is_empty(), "{}: 해제 뒤 WAL 파일({} 바이트)에 MAC 흔적 {left:?}", n.name, bytes.len());
    }
    assert_loopback_only();
}

trait WallNow {
    fn wall_now(&self) -> i64;
}

impl WallNow for Node {
    fn wall_now(&self) -> i64 {
        use pcdeck_core::peers::WallMs;
        self.wall.unix_ms()
    }
}
