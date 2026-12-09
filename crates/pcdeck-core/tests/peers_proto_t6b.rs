//! R5-T6b 시험 — "같은 공유기에서도 연결 받기" 저장·ack(설정 `peer_lan_listen`, 사양 §4.6), 기기 0대 유휴 비용(§4.1 D-7 —
//! 배경 주기 스레드·1초 DB 읽기 0), `state_request` 의 모르는 값 = null(0 으로 꾸미지 않음), 로컬 상태 읽기(`peers::local`).
//!
//! 루프백만(T5 하네스 주소), 시험 홈만(`%TEMP%\pcdeck-core-tests\` — 노드가 가드로 쥐고 끝나면 정리). 모든 소켓 시험 끝에
//! [`assert_loopback_only`].

#[path = "peers_proto_support.rs"]
mod support;

use std::sync::Arc;
use std::time::{Duration, Instant};

use pcdeck_core::error::ErrorCode;
use pcdeck_core::json::Value;
use pcdeck_core::peers::types::{PEER_LAN_LISTEN_DEFAULT, PEER_LAN_LISTEN_KEY, TrustState};
use pcdeck_core::peers::{CategorySum, LocalInfo, LocalSnapshot, handler, local, poll};
use pcdeck_core::settings::defs::CONSUMER_PEERS;
use pcdeck_core::settings::{ApplyState, store as settings_store};
use support::*;

const T: Duration = Duration::from_secs(15);

fn lan_entry(n: &Node) -> settings_store::SettingEntry {
    settings_store::entry(n.db().conn(), PEER_LAN_LISTEN_KEY).unwrap()
}

fn applied_by_peers(e: &settings_store::SettingEntry) -> bool {
    matches!(&e.state, Some(ApplyState::Applied { by, .. }) if by == CONSUMER_PEERS)
}

fn last_plan(n: &Node) -> Option<bool> {
    n.env.plan_calls.lock().unwrap().last().copied()
}

// ---------------------------------------------------------------- 3. "같은 공유기에서도 연결 받기" 저장

/// `peers.set_lan_listen` 이 저장(`peer_lan_listen`)하고 그 자리에서 수신 계획에 반영한 뒤 ack(IF-08) → 다시 시작해도 유지.
/// 새 데이터 폴더는 읽기만(행 0 — AC-70 DB 쓰기 0). 소켓이 없을 때(기기 0·대기 없음) 끄기도 저장·ack.
#[test]
fn lan_listen_is_saved_applied_acked_and_survives_restart() {
    let n = node("ll");
    let rows = |n: &Node| -> i64 {
        n.db().conn().query_row("SELECT COUNT(*) FROM settings WHERE setting_key = ?1", [PEER_LAN_LISTEN_KEY], |r| r.get(0)).unwrap()
    };
    assert_eq!(rows(&n), 0, "새 홈: 설정 행 0(시작은 읽기만)");
    assert!(!n.core().listen_info().lan_enabled, "기본 끔(제품 결정)");
    assert!(n.env.plan_calls.lock().unwrap().is_empty(), "소켓 조건 거짓 — 계획조차 하지 않음");
    start_host(&n, false);
    assert_eq!(last_plan(&n), Some(false), "기본: Tailscale 주소만으로 계획");
    // 켬 → 저장 + 그 자리에서 다시 계획 + ack.
    n.ok("peers.set_lan_listen", r#"{"enabled":true}"#);
    assert!(n.core().listen_info().lan_enabled);
    assert!(n.core().listen_info().open, "다시 계획해도 열려 있음");
    assert_eq!(last_plan(&n), Some(true), "켬이 수신 계획에 닿음");
    let e = lan_entry(&n);
    assert_eq!(e.value, "1");
    assert!(applied_by_peers(&e), "IF-08 ack(수신기): {:?}", e.state);
    let acks: i64 = n
        .db()
        .conn()
        .query_row(
            "SELECT COUNT(*) FROM event_log WHERE kind = 'setting_effective' AND detail_json LIKE '%peer_lan_listen%'",
            [],
            |r| r.get(0),
        )
        .unwrap();
    assert_eq!(acks, 1, "setting_effective 1행");
    n.ok("pairing.cancel", r#"{"role":"host"}"#);
    // 다시 시작해도 켬.
    let n = restart(n);
    assert!(n.core().listen_info().lan_enabled, "다시 시작해도 유지");
    start_host(&n, false);
    assert_eq!(last_plan(&n), Some(true), "다시 시작한 뒤 첫 계획부터 LAN 포함");
    n.ok("pairing.cancel", r#"{"role":"host"}"#);
    assert!(!n.core().listen_info().open, "대기 끝 → 소켓 0");
    // 끔 — 소켓이 없는 상태에서도 저장·ack(다음에 열 때 이 값으로).
    n.ok("peers.set_lan_listen", r#"{"enabled":false}"#);
    let e = lan_entry(&n);
    assert_eq!(e.value, "0");
    assert!(applied_by_peers(&e), "{:?}", e.state);
    let n = restart(n);
    assert!(!n.core().listen_info().lan_enabled, "끈 값도 유지");
    assert_loopback_only();
}

/// 일반 설정 경로(`config.set` → 앱 `apply_settings` → `settings_changed`): 적용 대기 값을 수신기가 다시 읽고 ack.
#[test]
fn lan_listen_via_config_set_is_picked_up_and_acked() {
    let n = node("lc");
    settings_store::set(n.db().conn(), PEER_LAN_LISTEN_KEY, "1", WALL0).unwrap();
    assert_eq!(lan_entry(&n).state, Some(ApplyState::Pending), "저장됨·적용 대기");
    assert!(!n.core().listen_info().lan_enabled, "알리기 전에는 실행 상태 그대로");
    n.core().settings_changed();
    assert!(n.core().listen_info().lan_enabled);
    assert!(applied_by_peers(&lan_entry(&n)), "소켓 0(기기 0) 상태에서도 반영 = ack");
    // 같은 값으로 다시 알려도 기록이 늘지 않는다(적용 대기가 아니면 쓰지 않음).
    n.core().settings_changed();
    let acks: i64 = n
        .db()
        .conn()
        .query_row(
            "SELECT COUNT(*) FROM event_log WHERE kind = 'setting_effective' AND detail_json LIKE '%peer_lan_listen%'",
            [],
            |r| r.get(0),
        )
        .unwrap();
    assert_eq!(acks, 1);
    // 검사: 0·1 밖은 저장 거부.
    assert!(settings_store::set(n.db().conn(), PEER_LAN_LISTEN_KEY, "2", WALL0).is_err());
    assert_eq!(PEER_LAN_LISTEN_DEFAULT, "0");
}

// ---------------------------------------------------------------- 5. 기기 0대 유휴 비용

/// 새 홈(키 없음·기기 0·대기 없음): 배경 주기 스레드가 한 번도 돌지 않고(주기 처리 0·상태 교환 DB 읽기 0) 잠든다. 페어링 대기를
/// 시작하면 깨어 돌고, 취소하면 다시 잠든다. 잠든 서비스도 바로 멈춘다(종료가 잠든 스레드를 깨움).
#[test]
fn fresh_home_background_thread_sleeps_until_needed() {
    let n = node_with("id", NodeOpts { background: true, ..NodeOpts::default() });
    wait_for("배경 스레드가 잠듦", T, || n.core().idle_stats().idle_sleeps >= 1);
    std::thread::sleep(Duration::from_millis(1_200));
    let s = n.core().idle_stats();
    // 시작 직후 첫 판정부터 유휴라 주기 처리는 한 번도 돌 길이 없다(0 은 시간과 무관한 단언).
    assert_eq!((s.tick_runs, s.poll_db_reads), (0, 0), "주기 처리 0·1초 DB 읽기 0: {s:?}");
    assert!(n.core().is_idle());
    assert!(!n.core().listen_info().open, "소켓 0(D-7)");
    // 깨움 ① — 페어링 대기 시작.
    start_host(&n, false);
    assert!(!n.core().is_idle(), "대기 120초 만료는 주기 처리가 푼다 — 유휴 아님");
    wait_for("대기 중 주기 처리", T, || n.core().idle_stats().tick_runs >= 2);
    // 취소 → 다시 잠듦. 잠든 횟수가 늘어난 뒤에는(유휴 판정 = 참을 본 뒤) 상태가 바뀌지 않는 한 주기 처리 경로가 없다 —
    // 시간 기다림이 아니라 그 신호를 기다린 뒤 비교한다.
    let sleeps = n.core().idle_stats().idle_sleeps;
    n.ok("pairing.cancel", r#"{"role":"host"}"#);
    wait_for("다시 잠듦", T, || n.core().is_idle() && n.core().idle_stats().idle_sleeps > sleeps);
    let a = n.core().idle_stats();
    std::thread::sleep(Duration::from_millis(1_000));
    let b = n.core().idle_stats();
    assert_eq!((a.tick_runs, a.poll_db_reads), (b.tick_runs, b.poll_db_reads), "취소 뒤 1초 동안 주기 처리 0: {a:?} → {b:?}");
    // 잠든 채로 멈춤 — join 이 걸리지 않는다.
    let t0 = Instant::now();
    drop(n);
    assert!(t0.elapsed() < Duration::from_secs(3), "멈춤 {:?}", t0.elapsed());
    assert_loopback_only();
}

/// 깨움 ② — 기기 추가: 페어링이 끝나 `trusted` 가 생기면 양쪽 주기 처리가 돈다. 해제로 기기 0 이 되면 다시 잠든다(해제당한 쪽은
/// 알림 합치기 창 1분이 닫힌 뒤 — 창이 열린 동안 잠들면 "외 N건" 이 나오지 않는다).
#[test]
fn devices_keep_ticker_awake_and_revoke_returns_to_idle() {
    let bg = || NodeOpts { background: true, ..NodeOpts::default() };
    let h = node_with("ih", bg());
    let j = node_with("ij", bg());
    let (jid, hid) = pair(&h, &j, "view", "view");
    wait_trusted(&j, &hid);
    assert!(!h.core().is_idle() && !j.core().is_idle(), "trusted 1개 이상 = 주기 처리 필요");
    let a = h.core().idle_stats().tick_runs;
    wait_for("호스트 주기 처리 계속", T, || h.core().idle_stats().tick_runs > a + 2);
    assert!(h.core().idle_stats().poll_db_reads >= 1, "상태 교환 판정이 돈다");
    let sleeps = (h.core().idle_stats().idle_sleeps, j.core().idle_stats().idle_sleeps);
    h.ok("peers.revoke", &format!(r#"{{"device_id":"{jid}"}}"#));
    wait_for("j 해제당함", T, || j.row(&hid).trust_state == TrustState::Revoked);
    // 상대발 알림 합치기 창(1분, 단조)이 열려 있으면 유휴 아님 — 시계를 밀면 주기 처리가 창을 닫고 잠든다(래치 아님).
    j.clock.advance(60_000);
    h.clock.advance(60_000);
    // 잠든 횟수가 늘어난 뒤 = 유휴 판정을 본 뒤(시간 기다림 아님).
    wait_for("호스트 잠듦", T, || h.core().is_idle() && h.core().idle_stats().idle_sleeps > sleeps.0);
    wait_for("조이너 잠듦", T, || j.core().is_idle() && j.core().idle_stats().idle_sleeps > sleeps.1);
    let before = (h.core().idle_stats(), j.core().idle_stats());
    std::thread::sleep(Duration::from_millis(1_000));
    let after = (h.core().idle_stats(), j.core().idle_stats());
    assert_eq!(before.0.tick_runs, after.0.tick_runs, "호스트 다시 잠듦");
    assert_eq!(before.1.tick_runs, after.1.tick_runs, "조이너 다시 잠듦");
    assert_loopback_only();
}

// ---------------------------------------------------------------- 4. 모르는 값 = null

/// 아무것도 모르는 공급원.
struct Unknown;

impl LocalInfo for Unknown {
    fn snapshot(&self) -> LocalSnapshot {
        LocalSnapshot::default()
    }

    fn cleanup_summary(&self) -> Result<Vec<CategorySum>, ErrorCode> {
        Ok(Vec::new())
    }
}

/// 받는 쪽이 모르는 측정 값은 JSON null 로 나가고(0 아님), 요청자 엄격 해석이 받아 `None` 으로 저장한다(NULL — 지난 값을 지금
/// 값처럼 두지 않음). 보호 대상은 판정 못 함 = 참.
#[test]
fn unknown_local_values_travel_as_null() {
    let h = node_with("nh", NodeOpts { info: Some(Arc::new(Unknown)), ..NodeOpts::default() });
    let j = node("nj");
    let (jid, hid) = pair(&h, &j, "view", "view");
    wait_trusted(&j, &hid);
    let payload = handler::state_payload(h.core(), &h.row(&jid));
    for k in ["commit_ratio_milli", "avail_phys_bytes", "disk_free_bytes", "disk_total_bytes", "cpu_percent", "os_build", "open_window_count", "active_mode_name"] {
        assert_eq!(payload.get(k), Some(&Value::Null), "{k} = null(키는 있다)");
    }
    assert_eq!(payload.get("protected_running").and_then(Value::as_bool), Some(true), "판정 못 함 = 참(F-19.2)");
    // 요청자 쪽 엄격 해석 + 저장.
    let st = poll::poll_now(j.core(), &hid).expect("null 이 있어도 응답을 버리지 않는다");
    assert_eq!(
        (st.commit_ratio_milli, st.avail_phys_bytes, st.disk_free_bytes, st.disk_total_bytes, st.cpu_percent, st.open_window_count),
        (None, None, None, None, None, None)
    );
    assert_eq!((st.os_build.as_deref(), st.active_mode_name.as_deref()), (None, None));
    let (ratio, free, os): (Option<f64>, Option<i64>, Option<String>) = j
        .db()
        .conn()
        .query_row("SELECT last_commit_ratio, last_disk_free_bytes, os_build FROM devices WHERE device_id = ?1", [&hid], |r| {
            Ok((r.get(0)?, r.get(1)?, r.get(2)?))
        })
        .unwrap();
    assert_eq!((ratio, free, os), (None, None, None), "NULL 로 저장");
    // 아는 값(시험 공급원)은 그대로 — 대조.
    let st = poll::poll_now(h.core(), &jid).unwrap();
    assert_eq!((st.cpu_percent, st.open_window_count, st.os_build.as_deref()), (Some(7), Some(3), Some("10.0.0")));
    // 형식이 틀린 값(문자열 숫자)은 여전히 응답 전체를 버린다.
    let mut bad = handler::state_payload(h.core(), &h.row(&jid));
    bad.insert("cpu_percent".into(), Value::from("7"));
    assert!(poll::decode_state(&bad).is_none());
    assert_loopback_only();
}

// ---------------------------------------------------------------- 시험 홈 정리(R-018 "성공·실패와 관계없이")

/// 시험이 패닉으로 풀려도 노드의 가드가 그 시험 홈(DB·키 파일 포함)을 정리한다 — 프로세스 끝 청소에 기대지 않는다.
#[test]
fn panicking_test_still_cleans_its_home() {
    if support::common::test_dir::keep() {
        return; // PCDECK_KEEP_TEST_DIRS=1 — 남기는 것이 요청된 동작
    }
    let root: std::sync::Mutex<Option<std::path::PathBuf>> = std::sync::Mutex::new(None);
    let r = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
        let n = node("gd");
        start_host(&n, false); // 키 파일·DB 행·수신 소켓이 생긴 상태
        *root.lock().unwrap() = Some(n.home.root().to_path_buf());
        assert!(n.home.root().join("pcdeck.db").exists());
        panic!("의도한 실패(가드 시험)");
    }));
    assert!(r.is_err());
    let p = root.lock().unwrap().clone().unwrap();
    assert!(!p.exists(), "패닉으로 풀린 시험의 홈이 남음: {}", p.display());
    assert_loopback_only();
}

// ---------------------------------------------------------------- 4. 로컬 상태 읽기(앱 공급원의 원천)

#[test]
fn local_readers_use_existing_tables_only() {
    let n = node("lr");
    let db = n.db();
    let c = db.conn();
    // 비어 있으면 모름.
    assert_eq!(local::latest_system_cpu(&db, WALL0), None);
    assert_eq!(local::active_mode_name(&db), None);
    assert_eq!(local::last_rules_summary(&db).unwrap(), Vec::<CategorySum>::new());
    // CPU — 수집기 표본(시스템 전체). 표본 간격 60초 × 2 + 30초 안만.
    let ins = |ts: i64, cpu: Option<f64>| {
        c.execute(
            "INSERT INTO resource_samples (ts_ms, commit_used_bytes, commit_limit_bytes, avail_phys_bytes, total_phys_bytes, cpu_percent) \
             VALUES (?1, 1, 2, 3, 4, ?2)",
            rusqlite::params![ts, cpu],
        )
        .unwrap();
    };
    ins(WALL0, Some(37.6));
    assert_eq!(local::latest_system_cpu(&db, WALL0 + 1_000), Some(38));
    assert_eq!(local::latest_system_cpu(&db, WALL0 + 150_000), Some(38), "경계 안(150초)");
    assert_eq!(local::latest_system_cpu(&db, WALL0 + 150_001), None, "낡음 = 모름");
    ins(WALL0 + 5_000, None);
    assert_eq!(local::latest_system_cpu(&db, WALL0 + 6_000), None, "마지막 표본의 CPU 가 NULL(첫 표본) = 모름");
    // 모드 — 켜져 있는 실행의 이름.
    c.execute(
        "INSERT INTO mode_runs (preset_name, trigger_source, state, started_at_ms) VALUES ('수업', 'manual', 'active', ?1)",
        [WALL0],
    )
    .unwrap();
    assert_eq!(local::active_mode_name(&db).as_deref(), Some("수업"));
    c.execute("UPDATE mode_runs SET state = 'reverted'", []).unwrap();
    assert_eq!(local::active_mode_name(&db), None, "되돌린 뒤 = 켜진 모드 없음");
    // 저장공간 요약 — 마지막 완료 rules 스캔만, 이미 실행된 항목 제외, 경로 없음.
    let scan = |status: &str, scope: &str| -> i64 {
        c.execute("INSERT INTO cleanup_scans (started_at_ms, scope, status) VALUES (?1, ?2, ?3)", rusqlite::params![WALL0, scope, status])
            .unwrap();
        c.last_insert_rowid()
    };
    let item = |scan: i64, cat: &str, size: i64, executed: Option<&str>| {
        c.execute(
            "INSERT INTO cleanup_items (scan_id, path, category, size_bytes, proposed_action, executed_action) \
             VALUES (?1, 'C:\\x\\secret-name.tmp', ?2, ?3, 'delete_regenerable', ?4)",
            rusqlite::params![scan, cat, size, executed],
        )
        .unwrap();
    };
    let done = scan("done", "rules");
    item(done, "regenerable", 100, None);
    item(done, "regenerable", 200, None);
    item(done, "large_file", 50, Some("deleted"));
    let folder = scan("done", "folder");
    item(folder, "large_file", 999, None);
    let running = scan("running", "rules");
    item(running, "unknown", 7, None);
    let sums = local::last_rules_summary(&db).unwrap();
    assert_eq!(sums, vec![CategorySum { category: "regenerable".into(), bytes: 300, count: 2, remote_executable_bytes: 0 }]);
    let _ = (folder, running);
}
