//! DB 열기·스키마·마이그레이션·제약·표본 쓰기.

mod common;

use pcdeck_core::db::{Database, DbError, migrate, samples};
use pcdeck_core::model::{AppSelfSample, ProcessGroup, ProcessSnapshot, ResourceSample, UNREADABLE_EXE};
use rusqlite::Connection;
use std::collections::BTreeSet;

fn tables(conn: &Connection) -> BTreeSet<String> {
    let mut stmt = conn
        .prepare("SELECT name FROM sqlite_master WHERE type='table' AND name NOT LIKE 'sqlite_%'")
        .unwrap();
    stmt.query_map([], |r| r.get(0)).unwrap().map(Result::unwrap).collect()
}

#[test]
fn fresh_open_creates_r3_schema_in_wal() {
    let db = common::open_test_db("fresh");
    let r = db.report();
    assert_eq!((r.from_version, r.to_version, r.created, r.backup.is_none()), (0, 7, true, true));
    let want: BTreeSet<String> = [
        "schema_meta", "settings", "devices", "mode_presets", "mode_preset_items", "mode_runs", "mode_run_actions", "resource_samples",
        "process_snapshots", "alerts", "app_self_samples", "event_log", "widget_notes", "widget_timers", "cleanup_rules",
        "cleanup_scans", "cleanup_items", "quarantine_ledger", "cloud_roots", "cloud_actions", "claude_sessions", "claude_events", "pairing_attempts",
        "change_batches", "setting_changes",
    ]
    .iter()
    .map(|s| s.to_string())
    .collect();
    let mut got = tables(db.conn());
    got.remove("sqlite_sequence");
    assert_eq!(got, want);
    let mode: String = db.conn().query_row("PRAGMA journal_mode", [], |r| r.get(0)).unwrap();
    assert_eq!(mode, "wal");
    let fk: i64 = db.conn().query_row("PRAGMA foreign_keys", [], |r| r.get(0)).unwrap();
    assert_eq!(fk, 1);
    let (v, app): (i64, String) = db
        .conn()
        .query_row("SELECT schema_version, app_version FROM schema_meta WHERE id = 1", [], |r| {
            Ok((r.get(0)?, r.get(1)?))
        })
        .unwrap();
    assert_eq!((v, app.as_str()), (migrate::SCHEMA_VERSION, "0.1.0-test"));
}

#[test]
fn reopen_is_noop() {
    let home = common::test_home("reopen");
    drop(Database::open(&home, "0.1.0-test", 1).unwrap());
    let db = Database::open(&home, "0.1.0-test", 2).unwrap();
    let r = db.report();
    let v = migrate::SCHEMA_VERSION;
    assert_eq!((r.from_version, r.to_version, r.created, r.backup.is_none()), (v, v, false, true));
}

#[test]
fn newer_schema_is_refused() {
    let home = common::test_home("newer");
    {
        let db = Database::open(&home, "0.1.0-test", 1).unwrap();
        db.conn().execute("UPDATE schema_meta SET schema_version = 99", []).unwrap();
    }
    match Database::open(&home, "0.1.0-test", 2) {
        Err(DbError::NewerSchema { found: 99, supported }) if supported == migrate::SCHEMA_VERSION => {}
        Err(e) => panic!("NewerSchema 여야 함: {e}"),
        Ok(_) => panic!("열리면 안 됨"),
    }
}

#[test]
fn foreign_database_is_refused() {
    let home = common::test_home("foreign");
    std::fs::create_dir_all(home.root()).unwrap();
    {
        let c = Connection::open(home.db_path()).unwrap();
        c.execute_batch("CREATE TABLE something_else (x INTEGER);").unwrap();
    }
    assert!(matches!(Database::open(&home, "0.1.0-test", 1), Err(DbError::ForeignDatabase)));
}

#[test]
fn failed_migration_rolls_back_entirely() {
    let home = common::test_home("rollback");
    {
        let db = Database::open(&home, "0.1.0-test", 1).unwrap();
        // 버전만 0 으로 되돌리면 v1 의 CREATE TABLE 이 "이미 있음" 으로 실패한다
        db.conn().execute("UPDATE schema_meta SET schema_version = 0", []).unwrap();
    }
    assert!(matches!(Database::open(&home, "0.1.0-test", 2), Err(DbError::Sqlite(_))));
    let c = Connection::open(home.db_path()).unwrap();
    let v: i64 = c.query_row("SELECT schema_version FROM schema_meta", [], |r| r.get(0)).unwrap();
    assert_eq!(v, 0, "실패한 마이그레이션은 schema_meta 도 바꾸지 않는다");
}

#[test]
fn pre_migration_copy_is_consistent_and_never_overwrites() {
    let db = common::open_test_db("copy");
    db.conn()
        .execute(
            "INSERT INTO settings (setting_key, value, updated_at_ms, consumer) VALUES ('bar_show_disk','1',5,'bar_window')",
            [],
        )
        .unwrap();
    let dir = db.home().backup_dir();
    std::fs::create_dir_all(&dir).unwrap();
    let target = migrate::backup_path(&dir, 1, 2, 123);
    assert!(target.file_name().unwrap().to_string_lossy().starts_with("pcdeck-v1-before-v2-123"));
    migrate::copy_database(db.conn(), &target).unwrap();
    let copy = Connection::open(&target).unwrap();
    let v: String = copy
        .query_row("SELECT value FROM settings WHERE setting_key='bar_show_disk'", [], |r| r.get(0))
        .unwrap();
    assert_eq!(v, "1", "WAL 에만 있던 변경도 사본에 담긴다");
    assert!(migrate::copy_database(db.conn(), &target).is_err(), "이미 있는 사본은 덮어쓰지 않는다");
}

#[test]
fn ddl_checks_and_foreign_keys_are_enforced() {
    let db = common::open_test_db("checks");
    let c = db.conn();
    let bad_actor = c.execute(
        "INSERT INTO event_log (ts_ms, level, kind, actor) VALUES (1, 'info', 'first_run', 'robot')",
        [],
    );
    assert!(bad_actor.is_err(), "actor CHECK");
    let bad_level = c.execute(
        "INSERT INTO event_log (ts_ms, level, kind, actor) VALUES (1, 'debug', 'first_run', 'system')",
        [],
    );
    assert!(bad_level.is_err(), "level CHECK");
    let bad_fk = c.execute(
        "INSERT INTO event_log (ts_ms, level, kind, actor, run_id) VALUES (1, 'info', 'mode_event', 'user', 42)",
        [],
    );
    assert!(bad_fk.is_err(), "run_id 외래 키");
    let bad_alert = c.execute(
        "INSERT INTO alerts (rule_key, severity, message, created_at_ms) VALUES ('disk_low', 'fatal', 'x', 1)",
        [],
    );
    assert!(bad_alert.is_err(), "alerts.severity CHECK");
    let ok_alert = c.execute(
        "INSERT INTO alerts (rule_key, severity, message, created_at_ms) VALUES ('disk_low', 'warn', 'x', 1)",
        [],
    );
    assert!(ok_alert.is_ok());
    let two_meta = c.execute("INSERT INTO schema_meta (id, schema_version, app_version, migrated_at_ms) VALUES (2,1,'x',1)", []);
    assert!(two_meta.is_err(), "schema_meta 는 1행");
}

fn sample(ts: i64, avail: i64) -> ResourceSample {
    ResourceSample {
        ts_ms: ts,
        commit_used_bytes: 21_500_000_000,
        commit_limit_bytes: 34_700_000_000,
        avail_phys_bytes: avail,
        total_phys_bytes: 16_000_000_000,
        pagefile_used_bytes: Some(1_000),
        cpu_percent: Some(12.5),
        disk_free_bytes: Some(170_000_000_000),
        disk_total_bytes: Some(500_000_000_000),
        on_battery: Some(false),
        active_run_id: None,
        page_input_per_sec: None,
        disk_queue_length: None,
        gpu_util_percent: Some(0.0),
        net_recv_bytes_per_sec: None,
        net_sent_bytes_per_sec: None,
    }
}

#[test]
fn samples_roundtrip_and_null_is_not_zero() {
    let db = common::open_test_db("samples");
    let c = db.conn();
    let id = samples::insert_resource_sample(c, &sample(1_000, 900)).unwrap();
    samples::insert_resource_sample(c, &sample(2_000, 700)).unwrap();
    samples::insert_resource_sample(c, &sample(3_000, 800)).unwrap();
    let (pin, gpu): (Option<f64>, Option<f64>) = c
        .query_row("SELECT page_input_per_sec, gpu_util_percent FROM resource_samples WHERE id=?1", [id], |r| {
            Ok((r.get(0)?, r.get(1)?))
        })
        .unwrap();
    assert_eq!(pin, None, "못 읽은 값은 NULL");
    assert_eq!(gpu, Some(0.0), "측정했더니 0 은 0");
    assert_eq!(samples::min_avail_phys_since(c, 1_500).unwrap(), Some(700));
    assert_eq!(samples::min_avail_phys_since(c, 9_000).unwrap(), None);

    let snap = ProcessSnapshot {
        ts_ms: 1_000,
        groups: vec![
            ProcessGroup { exe_name: "chrome.exe".into(), process_count: 34, commit_bytes: Some(4_700_000_000), working_set_bytes: None, cpu_percent_avg: None },
            ProcessGroup { exe_name: "카카오톡.exe".into(), process_count: 2, commit_bytes: Some(300), working_set_bytes: Some(200), cpu_percent_avg: Some(0.5) },
        ],
        unreadable_count: 47,
    };
    assert_eq!(samples::insert_process_snapshot(c, &snap, Some(id)).unwrap(), 3);
    let unread: i64 = c
        .query_row("SELECT process_count FROM process_snapshots WHERE exe_name=?1", [UNREADABLE_EXE], |r| r.get(0))
        .unwrap();
    assert_eq!(unread, 47);
    let ko: i64 = c
        .query_row("SELECT count(*) FROM process_snapshots WHERE exe_name=?1", ["카카오톡.exe"], |r| r.get(0))
        .unwrap();
    assert_eq!(ko, 1, "한글 프로세스 이름 보존");

    assert!(samples::latest_app_self_sample(c).unwrap().is_none());
    for ts in [10, 30, 20] {
        let s = AppSelfSample {
            ts_ms: ts,
            core_private_bytes: 5_000_000,
            child_private_bytes: 0,
            total_private_bytes: 5_000_000,
            private_working_set_bytes: None,
            cpu_percent: Some(0.1),
            handle_count: Some(120),
            uptime_ms: ts * 1000,
            dashboard_open: ts == 30,
            app_version: "0.1.0".into(),
        };
        samples::insert_app_self_sample(c, &s).unwrap();
    }
    let latest = samples::latest_app_self_sample(c).unwrap().unwrap();
    assert_eq!((latest.ts_ms, latest.dashboard_open), (30, true));
}

/// 시각 범위 조회가 인덱스를 쓰는지 (EXPLAIN QUERY PLAN) — 출력은 `--nocapture` 로 본다.
#[test]
fn query_plans_use_ts_indexes() {
    let db = common::open_test_db("plans");
    let plan = |sql: &str| -> String {
        let mut stmt = db.conn().prepare(&format!("EXPLAIN QUERY PLAN {sql}")).unwrap();
        let rows: Vec<String> = stmt.query_map([], |r| r.get::<_, String>(3)).unwrap().map(Result::unwrap).collect();
        rows.join(" / ")
    };
    let p1 = plan("SELECT min(avail_phys_bytes) FROM resource_samples WHERE ts_ms >= 1");
    let p2 = plan(
        "SELECT ts_ms FROM app_self_samples ORDER BY ts_ms DESC, id DESC LIMIT 1",
    );
    let p3 = plan("SELECT 1 FROM event_log WHERE kind = 'first_run' LIMIT 1");
    println!("PLAN min_avail_phys_since: {p1}");
    println!("PLAN latest_app_self_sample: {p2}");
    println!("PLAN first_run lookup: {p3}");
    assert!(p1.contains("idx_resource_samples_ts"), "{p1}");
    assert!(p2.contains("idx_app_self_samples_ts"), "{p2}");
    assert!(p3.contains("idx_event_log_kind"), "{p3}");
}

/// R2: 스키마 v1(R1 배포본) DB 를 지금 버전(R3 = v4)으로 올릴 때 **마이그레이션 전 사본 경로가 실제로 처음 실행된다**
/// (05-roadmap §5.1). 사본은 v1 그대로, 본 DB 는 v2·v3·v4 단계를 차례로 지나 기존 행 보존.
#[test]
fn upgrading_v1_db_makes_copy_first_then_adds_mode_tables() {
    use pcdeck_core::db::{isolation, schema::R1_TABLES};
    let home = common::test_home("v1-to-v2");
    std::fs::create_dir_all(home.root()).unwrap();
    {
        // R1 앱이 만든 것과 같은 v1 DB 를 손으로 만든다(시험 표식 포함)
        let mut c = Connection::open(home.db_path()).unwrap();
        c.execute_batch("PRAGMA journal_mode = WAL; PRAGMA foreign_keys = ON;").unwrap();
        let tx = c.transaction().unwrap();
        for (_, stmts) in R1_TABLES {
            for s in stmts.iter() {
                tx.execute_batch(s).unwrap();
            }
        }
        tx.execute("INSERT INTO schema_meta (id, schema_version, app_version, migrated_at_ms) VALUES (1, 1, '0.1.0-r1', 5)", [])
            .unwrap();
        isolation::write_marker(&tx, 5).unwrap();
        tx.execute(
            "INSERT INTO mode_presets (name, kind, created_at_ms, updated_at_ms) VALUES ('수업', 'class', 7, 7)",
            [],
        )
        .unwrap();
        tx.commit().unwrap();
    }
    let db = Database::open(&home, "0.2.0-test", 1_234).unwrap();
    let r = db.report().clone();
    assert_eq!((r.from_version, r.to_version, r.created), (1, 7, false));
    let copy_path = r.backup.expect("v1 → v6 는 사본을 먼저 만든다");
    assert!(copy_path.starts_with(home.backup_dir()));
    assert!(copy_path.file_name().unwrap().to_string_lossy().starts_with("pcdeck-v1-before-v7-1234"));

    let copy = Connection::open(&copy_path).unwrap();
    let v: i64 = copy.query_row("SELECT schema_version FROM schema_meta", [], |r| r.get(0)).unwrap();
    assert_eq!(v, 1, "사본은 올리기 전 그대로");
    assert!(!tables(&copy).contains("mode_run_actions"), "사본에는 v2 테이블이 없다");

    let got = tables(db.conn());
    assert!(got.contains("mode_preset_items") && got.contains("mode_run_actions"));
    assert!(got.contains("widget_notes") && got.contains("widget_timers"), "v3 단계도 지난다");
    assert!(got.contains("cleanup_items") && got.contains("quarantine_ledger"), "v4 단계도 지난다");
    let name: String = db.conn().query_row("SELECT name FROM mode_presets", [], |r| r.get(0)).unwrap();
    assert_eq!(name, "수업", "기존 행 보존");
    let idx: i64 = db
        .conn()
        .query_row("SELECT count(*) FROM sqlite_master WHERE type='index' AND name='idx_mode_run_actions_run'", [], |r| {
            r.get(0)
        })
        .unwrap();
    assert_eq!(idx, 1);
    // 다시 열면 아무것도 하지 않는다(사본도 새로 만들지 않는다)
    drop(db);
    let again = Database::open(&home, "0.2.0-test", 9_999).unwrap();
    assert_eq!((again.report().from_version, again.report().backup.is_none()), (7, true));
}
