//! 알림 엔진 + 실제 `alerts` 테이블 (시험 홈 DB, RG5). 시계는 주입 — 실제로 기다리지 않는다.
//!
//! AC-03 (03 §3.8): 커밋 비율 주입 열 69→86(60초 유지)→84→70→86(다시 60초) — 첫 86% 구간 60초 시점에 알림 1건,
//! 75% 미만 구간에서 `expired`, 두 번째 86% 구간은 30분 쿨다운 안이면 새 알림이 없다.
//! §8.4 경계값: 84.99/85.00/85.01, 59/60/61초, 85↔74 떨림.

mod common;

use pcdeck_core::alerts::engine::CloseReason;
use pcdeck_core::alerts::{AlertEngine, AlertEvent, Input, RuleKey, store};
use pcdeck_core::model::BYTES_PER_GB;
use rusqlite::Connection;

const LIMIT: i64 = 10_000_000_000;
/// 넉넉한 디스크 (disk_low 꺼짐)
const DISK_OK: (Option<i64>, Option<i64>) = (Some(400 * BYTES_PER_GB), Some(500 * BYTES_PER_GB));

/// 만분율로 커밋 사용량을 만든다 (8_499 = 84.99%).
fn at_bp(bp: i64) -> Input {
    Input { commit_used_bytes: LIMIT / 10_000 * bp, commit_limit_bytes: LIMIT, disk_free_bytes: DISK_OK.0, disk_total_bytes: DISK_OK.1 }
}

fn rows(conn: &Connection, rule: &str) -> Vec<(i64, String, i64)> {
    let mut st = conn.prepare("SELECT id, state, suppressed_count FROM alerts WHERE rule_key = ?1 ORDER BY id").unwrap();
    st.query_map([rule], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?))).unwrap().map(Result::unwrap).collect()
}

/// `from..=to` 초를 5초 표본으로 지나며 사건을 모은다.
fn segment(e: &mut AlertEngine, conn: &Connection, bp: i64, from_s: i64, to_s: i64) -> Vec<(i64, AlertEvent)> {
    let mut out = Vec::new();
    let mut t = from_s;
    while t <= to_s {
        for ev in e.observe(conn, &at_bp(bp), t * 1_000) {
            out.push((t, ev));
        }
        t += 5;
    }
    out
}

fn shows(evs: &[(i64, AlertEvent)]) -> Vec<i64> {
    evs.iter().filter_map(|(t, e)| matches!(e, AlertEvent::Show { reminder: false, .. }).then_some(*t)).collect()
}

#[test]
fn ac03_sequence_69_86_84_70_86() {
    let db = common::open_test_db("ac03");
    let conn = db.conn();
    let mut e = AlertEngine::load(conn).unwrap();
    let base = 1_000_000; // 초

    assert!(segment(&mut e, conn, 6_900, base, base + 30).is_empty());
    // 86% 구간 시작 = base+35. 60초 시점 = base+95 에 1건.
    let evs = segment(&mut e, conn, 8_600, base + 35, base + 120);
    assert_eq!(shows(&evs), vec![base + 95], "첫 86% 구간 60초 시점에 1건");
    let first = rows(conn, "pressure_commit");
    assert_eq!(first.len(), 1);
    assert_eq!(first[0].1, "open");
    assert_eq!(e.open_count(), 1);

    assert!(segment(&mut e, conn, 8_400, base + 125, base + 150).is_empty(), "84% 는 유지");
    assert_eq!(rows(conn, "pressure_commit")[0].1, "open");

    let evs = segment(&mut e, conn, 7_000, base + 155, base + 170);
    assert!(matches!(evs.first(), Some((t, AlertEvent::Closed { reason: CloseReason::Expired, .. })) if *t == base + 155));
    assert_eq!(rows(conn, "pressure_commit")[0].1, "expired", "75% 미만에서 expired");
    let (_, _, expires_at, _) = store::row_state(conn, first[0].0).unwrap().unwrap();
    assert_eq!(expires_at, Some((base + 155) * 1_000));
    assert_eq!(e.open_count(), 0);

    // 두 번째 86% 구간: 첫 알림 뒤 30분 안 -> 새 행 없음, 생략 1회
    let evs = segment(&mut e, conn, 8_600, base + 175, base + 300);
    assert!(shows(&evs).is_empty(), "쿨다운 안이면 새 알림 없음");
    let after = rows(conn, "pressure_commit");
    assert_eq!(after.len(), 1);
    assert_eq!(after[0].2, 1, "suppressed_count");
    assert!(e.has_blocks((base + 300) * 1_000), "쿨다운 생략이 있으면 트레이 해제 항목");
}

#[test]
fn second_episode_after_cooldown_creates_new_alert() {
    let db = common::open_test_db("ac03-after");
    let conn = db.conn();
    let mut e = AlertEngine::load(conn).unwrap();
    let evs = segment(&mut e, conn, 8_600, 0, 60);
    assert_eq!(shows(&evs), vec![60]);
    segment(&mut e, conn, 7_000, 65, 65);
    let start = 60 + 30 * 60 - 30; // 첫 생성 + 30분 - 30초 에 86% 시작 -> 60초 시점은 쿨다운 밖
    let evs = segment(&mut e, conn, 8_600, start, start + 60);
    assert_eq!(shows(&evs), vec![start + 60]);
    assert_eq!(rows(conn, "pressure_commit").len(), 2);
}

/// 84.99 / 85.00 / 85.01 — 85.00 이상만 켜짐. 59/60/61초.
#[test]
fn boundaries_ratio_and_seconds() {
    for (bp, expect) in [(8_499, 0usize), (8_500, 1), (8_501, 1)] {
        let db = common::open_test_db("bp");
        let mut e = AlertEngine::new();
        let evs = segment(&mut e, db.conn(), bp, 0, 120);
        assert_eq!(shows(&evs).len(), expect, "{bp}");
    }
    for (secs, expect) in [(59, 0usize), (60, 1), (61, 1)] {
        let db = common::open_test_db("secs");
        let conn = db.conn();
        let mut e = AlertEngine::new();
        assert!(e.observe(conn, &at_bp(8_600), 0).is_empty());
        let n = e.observe(conn, &at_bp(8_600), secs * 1_000).iter().filter(|x| matches!(x, AlertEvent::Show { .. })).count();
        assert_eq!(n, expect, "{secs}초");
    }
    // 74.99 는 만료, 75.00 은 유지
    let db = common::open_test_db("clear-bp");
    let conn = db.conn();
    let mut e = AlertEngine::new();
    segment(&mut e, conn, 9_000, 0, 60);
    assert!(e.observe(conn, &at_bp(7_500), 65_000).is_empty());
    assert_eq!(rows(conn, "pressure_commit")[0].1, "open");
    assert!(matches!(e.observe(conn, &at_bp(7_499), 70_000).as_slice(), [AlertEvent::Closed { reason: CloseReason::Expired, .. }]));
}

/// 85↔74 떨림 2시간(5초 표본마다 번갈아): 행 0개. 60초 켜짐/5초 꺼짐 반복 2시간: 30분 쿨다운이라 행 ≤ 4.
#[test]
fn flapping_85_74_no_storm() {
    let db = common::open_test_db("flap");
    let conn = db.conn();
    let mut e = AlertEngine::new();
    for i in 0..1_440 {
        e.observe(conn, &at_bp(if i % 2 == 0 { 8_500 } else { 7_400 }), i * 5_000);
    }
    assert!(rows(conn, "pressure_commit").is_empty());
    let mut t = 0;
    while t < 2 * 3_600_000 {
        for k in 0..=12 {
            e.observe(conn, &at_bp(8_500), t + k * 5_000);
        }
        e.observe(conn, &at_bp(7_400), t + 65_000);
        t += 70_000;
    }
    let r = rows(conn, "pressure_commit");
    assert!(!r.is_empty() && r.len() <= 4, "{}", r.len());
    assert!(r.iter().map(|x| x.2).sum::<i64>() > 0, "쿨다운 안의 반복은 생략으로 센다");
}

#[test]
fn dismiss_snooze_reminder_and_release() {
    let db = common::open_test_db("ack-alert");
    let conn = db.conn();
    let mut e = AlertEngine::new();
    segment(&mut e, conn, 9_000, 0, 60);
    let id = rows(conn, "pressure_commit")[0].0;

    // [나중에] -> snoozed, 1시간 안에는 다시 안 뜸, 1시간 뒤 조건이 남아 있으면 같은 행을 다시 띄움
    assert!(matches!(e.snooze(conn, id, 61_000), Some(AlertEvent::Closed { reason: CloseReason::Snoozed, .. })));
    let (state, _, _, until) = store::row_state(conn, id).unwrap().unwrap();
    assert_eq!((state.as_str(), until), ("snoozed", Some(61_000 + 3_600_000)));
    assert_eq!(e.open_count(), 0);
    assert!(e.has_blocks(62_000));
    assert!(e.observe(conn, &at_bp(9_000), 3_600_000).is_empty());
    let ev = e.observe(conn, &at_bp(9_000), 61_000 + 3_600_000);
    assert_eq!(ev, vec![AlertEvent::Show { id, rule: RuleKey::PressureCommit, reminder: true }]);
    assert!(e.observe(conn, &at_bp(9_000), 61_000 + 3_605_000).is_empty(), "다시 띄우기는 한 번");

    // 해제(트레이 "알림 다시 받기"): 미룬 행을 지금 다시 띄운다
    e.snooze(conn, id, 4_000_000);
    let ev = e.release_blocks(conn, 4_001_000);
    assert_eq!(ev, vec![AlertEvent::Show { id, rule: RuleKey::PressureCommit, reminder: true }]);
    assert!(!e.has_blocks(4_001_000));

    // [닫기] -> dismissed, 꺼짐 전에는 새 행 없음
    assert!(matches!(e.dismiss(conn, id), Some(AlertEvent::Closed { reason: CloseReason::Dismissed, .. })));
    assert_eq!(store::row_state(conn, id).unwrap().unwrap().0, "dismissed");
    assert!(shows(&segment(&mut e, conn, 9_000, 4_100, 4_300)).is_empty());
    assert!(e.dismiss(conn, id).is_none(), "두 번 닫기는 아무것도 안 함");

    // 꺼짐 -> 다시 켜짐(첫 행 쿨다운 밖) -> 새 행 2
    segment(&mut e, conn, 7_000, 4_305, 4_305);
    assert_eq!(shows(&segment(&mut e, conn, 9_000, 4_310, 4_370)), vec![4_370]);
    // 쿨다운 해제: 꺼짐 -> 다시 켜짐(행 2 의 쿨다운 안, 생략) -> 해제 -> 60초 뒤 새 행 3
    segment(&mut e, conn, 7_000, 4_375, 4_375);
    assert!(shows(&segment(&mut e, conn, 9_000, 4_380, 4_440)).is_empty());
    assert_eq!(rows(conn, "pressure_commit").len(), 2);
    assert_eq!(rows(conn, "pressure_commit")[1].2, 1, "생략 1회");
    assert!(e.has_blocks(4_440_000));
    assert!(e.release_blocks(conn, 4_441_000).is_empty());
    assert!(!e.has_blocks(4_441_000));
    let evs = segment(&mut e, conn, 9_000, 4_445, 4_510);
    assert_eq!(shows(&evs), vec![4_505], "해제 뒤 60초를 새로 채우면 낸다");
    assert_eq!(rows(conn, "pressure_commit").len(), 3);
}

/// F-01.13: 여유 < 15% 또는 < 20 GB(2^30) 동안 1건, 24시간 쿨다운, 그동안 디스크 칩 강제.
#[test]
fn disk_low_rule() {
    let db = common::open_test_db("disk-low");
    let conn = db.conn();
    let mut e = AlertEngine::new();
    let disk = |free: i64, total: i64| Input { commit_used_bytes: 1, commit_limit_bytes: 10, disk_free_bytes: Some(free), disk_total_bytes: Some(total) };
    assert!(e.observe(conn, &disk(20 * BYTES_PER_GB, 100 * BYTES_PER_GB), 0).is_empty(), "정확히 20 GB 는 부족 아님");
    assert!(!e.disk_chip_forced());
    let ev = e.observe(conn, &disk(20 * BYTES_PER_GB - 1, 100 * BYTES_PER_GB), 5_000);
    assert!(matches!(ev.as_slice(), [AlertEvent::Show { rule: RuleKey::DiskLow, reminder: false, .. }]));
    assert!(e.disk_chip_forced());
    let r = rows(conn, "disk_low");
    assert_eq!(r.len(), 1);
    assert_eq!(e.observe(conn, &disk(19 * BYTES_PER_GB, 100 * BYTES_PER_GB), 10_000), vec![], "부족한 동안 1건");
    // 되찾음 -> expired, 칩 강제 끝
    e.observe(conn, &disk(30 * BYTES_PER_GB, 100 * BYTES_PER_GB), 15_000);
    assert_eq!(rows(conn, "disk_low")[0].1, "expired");
    assert!(!e.disk_chip_forced());
    // 24시간 안 다시 부족 -> 생략, 24시간 뒤 -> 새 행
    e.observe(conn, &disk(1, 100 * BYTES_PER_GB), 20_000);
    assert_eq!(rows(conn, "disk_low").len(), 1);
    e.observe(conn, &disk(30 * BYTES_PER_GB, 100 * BYTES_PER_GB), 25_000);
    e.observe(conn, &disk(1, 100 * BYTES_PER_GB), 5_000 + 24 * 3_600_000);
    assert_eq!(rows(conn, "disk_low").len(), 2);
    // 모르는 값은 판정하지 않는다
    let unknown = Input { commit_used_bytes: 1, commit_limit_bytes: 10, disk_free_bytes: None, disk_total_bytes: None };
    assert!(e.observe(conn, &unknown, 5_000 + 25 * 3_600_000).is_empty());
}

/// 다시 시작: 열린 행·쿨다운을 DB 에서 이어받는다.
#[test]
fn engine_resumes_from_db() {
    let home = common::test_home("resume");
    let db = pcdeck_core::db::Database::open(&home, "t", 1_000).unwrap();
    {
        let mut e = AlertEngine::load(db.conn()).unwrap();
        segment(&mut e, db.conn(), 9_000, 0, 60);
    }
    let mut e = AlertEngine::load(db.conn()).unwrap();
    assert_eq!(e.open_count(), 1);
    assert!(shows(&segment(&mut e, db.conn(), 9_000, 65, 200)).is_empty(), "이미 열린 행이 있으면 새 행 없음");
    let ev = e.observe(db.conn(), &at_bp(5_000), 205_000);
    assert!(matches!(ev.as_slice(), [AlertEvent::Closed { reason: CloseReason::Expired, .. }]));
    let mut e = AlertEngine::load(db.conn()).unwrap();
    assert_eq!(e.open_count(), 0);
    segment(&mut e, db.conn(), 9_000, 210, 400);
    assert_eq!(rows(db.conn(), "pressure_commit").len(), 1, "쿨다운도 DB 기준으로 이어짐");
}

/// R-045 #8: 미룬 행이 꺼짐 구간으로 끝나면 DB 에도 "추적 끝" 이 남아, 다시 시작해도 끝난 알림이 되살아나지 않는다.
/// 상태 글자는 `snoozed` 그대로(03 §4.4 그림), `expires_at_ms` = 끝난 시각, `snoozed_until_ms` = 비움.
#[test]
fn snoozed_alert_cleared_then_restart_does_not_resurrect() {
    let home = common::test_home("snooze-clear-restart");
    let db = pcdeck_core::db::Database::open(&home, "t", 1_000).unwrap();
    let conn = db.conn();
    let id = {
        let mut e = AlertEngine::load(conn).unwrap();
        assert_eq!(shows(&segment(&mut e, conn, 9_000, 0, 60)), vec![60]);
        let id = rows(conn, "pressure_commit")[0].0;
        assert!(e.snooze(conn, id, 61_000).is_some());
        // 미룬 동안 50% (꺼짐) -> 추적 끝
        let ev = e.observe(conn, &at_bp(5_000), 65_000);
        assert!(matches!(ev.as_slice(), [AlertEvent::Closed { reason: CloseReason::Expired, .. }]), "{ev:?}");
        assert_eq!(e.write_failures, 0);
        id
    };
    let (state, _, expires_at, until) = store::row_state(conn, id).unwrap().unwrap();
    assert_eq!((state.as_str(), expires_at, until), ("snoozed", Some(65_000), None), "상태는 snoozed, 추적 끝 표시");

    // 다시 시작 -> 80%(유지 띠), 미룬 시각이 지난 뒤: 끝난 알림을 다시 띄우지 않는다
    let mut e = AlertEngine::load(conn).unwrap();
    let s = e.state(RuleKey::PressureCommit);
    assert!(s.open.is_none(), "끝난 미룬 행은 이어받지 않는다");
    assert!(s.armed, "무장 상태로 시작");
    assert!(!e.has_blocks(3_700_000));
    assert!(e.observe(conn, &at_bp(8_000), 3_700_000).is_empty(), "되살아난 말풍선 없음");
    // 새 켜짐 구간(첫 행 쿨다운 밖)은 새 행을 만든다
    assert_eq!(shows(&segment(&mut e, conn, 9_000, 3_705, 3_765)), vec![3_765]);
    let r = rows(conn, "pressure_commit");
    assert_eq!(r.len(), 2);
    assert_eq!(r[1].1, "open");

    // disk_low: 끝난 미룬 행이 다시 시작 뒤 디스크 칩을 강제하지 않는다
    let disk = |free: i64| Input { commit_used_bytes: 1, commit_limit_bytes: 10, disk_free_bytes: Some(free), disk_total_bytes: Some(100 * BYTES_PER_GB) };
    let mut e = AlertEngine::load(conn).unwrap();
    // (같은 표본에서 커밋 1/10 = 꺼짐 → 열린 압박 행은 만료 — 디스크 말풍선만 본다)
    let ev = e.observe(conn, &disk(1), 4_000_000);
    assert!(ev.iter().any(|x| matches!(x, AlertEvent::Show { rule: RuleKey::DiskLow, reminder: false, .. })), "{ev:?}");
    let did = rows(conn, "disk_low")[0].0;
    assert!(e.snooze(conn, did, 4_001_000).is_some());
    e.observe(conn, &disk(50 * BYTES_PER_GB), 4_005_000);
    let e = AlertEngine::load(conn).unwrap();
    assert!(!e.disk_chip_forced(), "끝난 디스크 알림이 칩을 강제하지 않는다");
    assert!(e.state(RuleKey::DiskLow).open.is_none());
}

/// R-045 #8 후속: 이 수정 전 판은 끝난 미룬 행을 `snoozed`·`expires_at_ms` 비움으로 남겼다 — 그런 옛 행이 여러 개 쌓인 DB 에서
/// 규칙의 가장 최근 행이 끝났으면, 그보다 오래된 미룬 행으로 거슬러 올라가 되살리지 않는다(가장 최근 행만 본다).
#[test]
fn ended_newest_row_does_not_fall_back_to_older_snoozed_rows() {
    use pcdeck_core::alerts::{DISK_LOW, PRESSURE_COMMIT};

    let db = common::open_test_db("snooze-old-rows");
    let conn = db.conn();
    // 옛 판이 남긴 미룬 행 둘(추적 끝 표시 없음) + 가장 최근 행(끝남)
    let a0 = store::insert_open(conn, &PRESSURE_COMMIT, 1_000).unwrap();
    assert!(store::snooze(conn, a0, 2_000).unwrap());
    conn.execute("UPDATE alerts SET snoozed_until_ms = NULL WHERE id = ?1", [a0]).unwrap();
    let a1 = store::insert_open(conn, &PRESSURE_COMMIT, 10_000).unwrap();
    assert!(store::snooze(conn, a1, 11_000).unwrap());
    conn.execute("UPDATE alerts SET snoozed_until_ms = NULL WHERE id = ?1", [a1]).unwrap();
    let a2 = store::insert_open(conn, &PRESSURE_COMMIT, 20_000).unwrap();
    assert!(store::snooze(conn, a2, 21_000).unwrap());
    assert!(store::end_snoozed(conn, a2, 22_000).unwrap());
    // disk_low: 가장 최근 행은 expired, 그 앞의 열린 행(옛 쓰기 실패로 남은 것)을 되살리지 않는다
    let d0 = store::insert_open(conn, &DISK_LOW, 1_000).unwrap();
    let d1 = store::insert_open(conn, &DISK_LOW, 5_000).unwrap();
    assert!(store::expire(conn, d1, 6_000).unwrap());

    let e = AlertEngine::load(conn).unwrap();
    assert!(e.state(RuleKey::PressureCommit).open.is_none(), "가장 최근 행이 끝났으면 옛 미룬 행을 이어받지 않는다");
    assert!(e.state(RuleKey::PressureCommit).armed);
    assert!(e.state(RuleKey::DiskLow).open.is_none(), "가장 최근 행이 만료면 더 오래된 열린 행 {d0} 을 이어받지 않는다");
    assert!(!e.disk_chip_forced());
    assert_eq!(e.open_count(), 0);

    // 가장 최근 행이 아직 미룬 중(추적 끝 표시 없음)이면 그대로 이어받는다
    let a3 = store::insert_open(conn, &PRESSURE_COMMIT, 30_000).unwrap();
    assert!(store::snooze(conn, a3, 31_000).unwrap());
    let e = AlertEngine::load(conn).unwrap();
    let open = e.state(RuleKey::PressureCommit).open.as_ref().expect("미룬 중인 최근 행");
    assert_eq!((open.id, open.snoozed, open.snoozed_until_ms), (a3, true, Some(31_000)));
}

// ---- SPEC-R13 D-3: 새 행은 문구 키 + 인자(JSON) 로 저장하고, 보일 때 그 언어로 푼다. 옛 행(한국어 글자)은 그대로 ----

#[test]
fn new_rows_store_a_key_and_resolve_in_either_language() {
    use pcdeck_core::alerts::{DISK_LOW, EventRuleKey, PRESSURE_COMMIT};
    use pcdeck_core::i18n::Lang;

    let db = common::open_test_db("alert_key_storage");
    let conn = db.conn();
    for spec in [PRESSURE_COMMIT, DISK_LOW, EventRuleKey::LedgerMismatch.spec(), EventRuleKey::QuarantineVolumeDetached.spec()] {
        let id = store::insert_open(conn, &spec, 1_000).unwrap();
        let stored: String = conn.query_row("SELECT message FROM alerts WHERE id = ?1", [id], |r| r.get(0)).unwrap();
        assert!(stored.starts_with('{') && stored.contains(spec.message_key), "{}: 글자가 아니라 키가 저장된다: {stored}", spec.key);
        assert!(!stored.chars().any(|c| ('가'..='힣').contains(&c)), "{}: 저장값에 한국어 글자가 없다: {stored}", spec.key);
        let ko = store::message_of(conn, id, Lang::Ko).unwrap().unwrap();
        let en = store::message_of(conn, id, Lang::En).unwrap().unwrap();
        assert_eq!(ko, pcdeck_core::i18n::text(spec.message_key, Lang::Ko).unwrap(), "{}", spec.key);
        assert_eq!(en, pcdeck_core::i18n::text(spec.message_key, Lang::En).unwrap(), "{}", spec.key);
        assert!(en.is_ascii() || en.contains('—'), "{}: 영어 문구여야 한다: {en}", spec.key);
        assert_ne!(ko, en, "{}", spec.key);
    }
    assert_eq!(store::message_of(conn, 9_999, Lang::En).unwrap(), None, "없는 행");
}

#[test]
fn old_rows_keep_their_stored_korean_in_both_languages() {
    use pcdeck_core::i18n::Lang;

    let db = common::open_test_db("alert_old_rows");
    let conn = db.conn();
    // T-B4b 이전 판이 쓰던 행: 한국어 글자가 그대로 들어 있다
    let old = "시스템 드라이브 여유 공간이 15% 또는 20 GB 미만입니다.";
    conn.execute(
        "INSERT INTO alerts (rule_key, severity, message, created_at_ms) VALUES ('disk_low', 'warn', ?1, 1)",
        [old],
    )
    .unwrap();
    let id = conn.last_insert_rowid();
    assert_eq!(store::message_of(conn, id, Lang::Ko).unwrap().as_deref(), Some(old));
    assert_eq!(store::message_of(conn, id, Lang::En).unwrap().as_deref(), Some(old), "옛 행은 이력이라 고치지 않는다(D-3)");
    // 모양이 다른 값(깨진 JSON·키 없음)도 글자 그대로 — 어떤 값에도 패닉하지 않는다
    for odd in ["{", "{\"x\":1}", "{\"key\":1,\"args\":{}}", "{\"key\":\"a.b\"}", ""] {
        assert_eq!(store::resolve_message(odd, Lang::En), odd, "{odd:?}");
    }
}

#[test]
fn keyed_message_fills_placeholders_and_shows_a_missing_key_as_is() {
    use pcdeck_core::i18n::Lang;

    let stored = store::encode_message("native.agenda.in_minutes", &[("n", "5")]);
    assert_eq!(store::resolve_message(&stored, Lang::Ko), "5분 뒤");
    assert_eq!(store::resolve_message(&stored, Lang::En), "in 5 min");
    let missing = store::encode_message("no.such.key", &[]);
    assert_eq!(store::resolve_message(&missing, Lang::En), "no.such.key", "표에 없으면 키 글자 — 누락이 보인다");
}

#[test]
fn an_old_database_with_korean_rows_still_opens_and_new_rows_land_beside_them() {
    use pcdeck_core::alerts::DISK_LOW;
    use pcdeck_core::i18n::Lang;

    let db = common::open_test_db("alert_mixed_rows");
    let conn = db.conn();
    conn.execute("INSERT INTO alerts (rule_key, severity, message, created_at_ms) VALUES ('disk_low', 'warn', '옛 한국어 문구', 1)", []).unwrap();
    let old = conn.last_insert_rowid();
    // 같은 연결로 엔진을 다시 올려도(옛 행을 이어받는다) 새 행이 옆에 쌓인다
    let _ = AlertEngine::load(conn).unwrap();
    let new = store::insert_open(conn, &DISK_LOW, 2_000).unwrap();
    assert_eq!(store::message_of(conn, old, Lang::En).unwrap().as_deref(), Some("옛 한국어 문구"));
    assert!(store::message_of(conn, new, Lang::En).unwrap().unwrap().starts_with("Free space on the system drive"));
}
