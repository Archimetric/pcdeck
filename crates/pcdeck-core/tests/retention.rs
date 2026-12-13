//! R-045 G4 — 03 §4.2 보존 정리(`db::retention`). 기간 경계(안쪽은 남고 바깥은 지워진다), 정리 예외 kind, 외래 키 순서,
//! 표에 없는 표·다른 표는 그대로, 묶음 상한, `retention_prune` 기록, 수집 스레드가 실제로 부르는가, 03 §4.5 보존 열 대조.
//! 시험 DB 는 `%TEMP%\pcdeck-core-tests\` 아래 새 폴더(RG5).

mod common;

#[path = "common/design_docs.rs"]
mod design_docs;

use pcdeck_core::collector::{CollectorOptions, spawn};
use pcdeck_core::db::Database;
use pcdeck_core::db::retention::{self, BATCH_ROWS, EventRetention, event_retention};
use pcdeck_core::event_log::EventKind;
use rusqlite::{Connection, params};
use std::time::{Duration, Instant};

const DAY: i64 = 24 * 60 * 60 * 1000;
const MIN: i64 = 60 * 1000;
/// 기준 "지금" — 1년보다 커서 기간 빼기가 음수가 되지 않는다.
const NOW: i64 = 1_000 * DAY;

fn count(conn: &Connection, sql: &str) -> i64 {
    conn.query_row(sql, [], |r| r.get(0)).unwrap()
}

fn exists(conn: &Connection, table: &str, id: i64) -> bool {
    count(conn, &format!("SELECT COUNT(*) FROM {table} WHERE id = {id}")) == 1
}

fn sample(conn: &Connection, ts: i64, run: Option<i64>) -> i64 {
    conn.execute(
        "INSERT INTO resource_samples (ts_ms, commit_used_bytes, commit_limit_bytes, avail_phys_bytes, total_phys_bytes, active_run_id) \
         VALUES (?1, 1, 2, 1, 2, ?2)",
        params![ts, run],
    )
    .unwrap();
    conn.last_insert_rowid()
}

fn snapshot(conn: &Connection, ts: i64, sample_id: Option<i64>) -> i64 {
    conn.execute(
        "INSERT INTO process_snapshots (ts_ms, sample_id, exe_name, process_count) VALUES (?1, ?2, 'a.exe', 1)",
        params![ts, sample_id],
    )
    .unwrap();
    conn.last_insert_rowid()
}

fn self_sample(conn: &Connection, ts: i64) -> i64 {
    conn.execute(
        "INSERT INTO app_self_samples (ts_ms, core_private_bytes, child_private_bytes, total_private_bytes, uptime_ms, dashboard_open, app_version) \
         VALUES (?1, 1, 1, 2, 1, 0, 't')",
        params![ts],
    )
    .unwrap();
    conn.last_insert_rowid()
}

fn alert(conn: &Connection, ts: i64, state: &str, run: Option<i64>) -> i64 {
    conn.execute(
        "INSERT INTO alerts (rule_key, severity, message, state, created_at_ms, acted_run_id) VALUES ('disk_low', 'warn', 'm', ?1, ?2, ?3)",
        params![state, ts, run],
    )
    .unwrap();
    conn.last_insert_rowid()
}

fn event(conn: &Connection, ts: i64, kind: EventKind, run: Option<i64>) -> i64 {
    conn.execute(
        "INSERT INTO event_log (ts_ms, level, kind, actor, run_id) VALUES (?1, 'info', ?2, 'system', ?3)",
        params![ts, kind.as_str(), run],
    )
    .unwrap();
    conn.last_insert_rowid()
}

fn run(conn: &Connection, state: &str, started: i64, ended: Option<i64>) -> i64 {
    conn.execute(
        "INSERT INTO mode_runs (preset_name, trigger_source, state, started_at_ms, reverted_at_ms) VALUES ('p', 'manual', ?1, ?2, ?3)",
        params![state, started, ended],
    )
    .unwrap();
    conn.last_insert_rowid()
}

fn action(conn: &Connection, run_id: i64) -> i64 {
    conn.execute(
        "INSERT INTO mode_run_actions (run_id, seq, action_type, target, before_state_json) VALUES (?1, 1, 'close_app', 'a.exe', '{}')",
        params![run_id],
    )
    .unwrap();
    conn.last_insert_rowid()
}

fn scan(conn: &Connection, started: i64, scope: &str, status: &str) -> i64 {
    conn.execute(
        "INSERT INTO cleanup_scans (started_at_ms, scope, status) VALUES (?1, ?2, ?3)",
        params![started, scope, status],
    )
    .unwrap();
    conn.last_insert_rowid()
}

fn item(conn: &Connection, scan_id: i64) -> i64 {
    conn.execute(
        "INSERT INTO cleanup_items (scan_id, path, category, size_bytes, proposed_action) VALUES (?1, 'x', 'regenerable', 1, 'quarantine')",
        params![scan_id],
    )
    .unwrap();
    conn.last_insert_rowid()
}

fn ledger(conn: &Connection, item_id: i64, moved: i64) -> i64 {
    conn.execute(
        "INSERT INTO quarantine_ledger (item_id, original_path, quarantine_path, is_directory, size_bytes, same_volume, state, moved_at_ms, restored_at_ms) \
         VALUES (?1, 'o', 'q', 0, 1, 1, 'restored', ?2, ?2)",
        params![item_id, moved],
    )
    .unwrap();
    conn.last_insert_rowid()
}

fn prune_log(conn: &Connection, table: &str) -> Option<i64> {
    let mut st = conn
        .prepare("SELECT detail_json FROM event_log WHERE kind = ?1 AND detail_json LIKE ?2")
        .unwrap();
    let rows: Vec<String> = st
        .query_map(params![EventKind::RetentionPrune.as_str(), format!("%\"table\":\"{table}\"%")], |r| r.get(0))
        .unwrap()
        .map(Result::unwrap)
        .collect();
    assert!(rows.len() <= 1, "{table}: {rows:?}");
    rows.first().map(|d| {
        let at = d.find("\"deleted_rows\":").unwrap() + "\"deleted_rows\":".len();
        d[at..].chars().take_while(char::is_ascii_digit).collect::<String>().parse().unwrap()
    })
}

/// 측정 표본 3종: 경계 바로 바깥은 지우고 바로 안쪽은 남긴다. 남은 프로세스 묶음이 가리키는 표본은 기간이 지나도 남는다.
#[test]
fn samples_cut_at_their_own_periods() {
    let mut db = common::open_test_db("retention-samples");
    let c = db.conn();
    let rs_out = sample(c, NOW - 30 * DAY - MIN, None);
    let rs_in = sample(c, NOW - 30 * DAY + MIN, None);
    let rs_held = sample(c, NOW - 31 * DAY, None);
    let ps_out = snapshot(c, NOW - 14 * DAY - MIN, Some(rs_out));
    let ps_in = snapshot(c, NOW - 14 * DAY + MIN, Some(rs_held)); // 표본보다 늦은 시각 — 외래 키가 표본을 붙든다
    let ss_out = self_sample(c, NOW - 14 * DAY - MIN);
    let ss_in = self_sample(c, NOW - 14 * DAY + MIN);

    let report = retention::prune(db.conn_mut(), NOW, retention::DEFAULT_BUDGET).unwrap();
    assert!(!report.more);
    let c = db.conn();
    assert!(!exists(c, "resource_samples", rs_out));
    assert!(exists(c, "resource_samples", rs_in), "30일 안쪽");
    assert!(exists(c, "resource_samples", rs_held), "남은 프로세스 묶음이 가리키는 표본");
    assert!(!exists(c, "process_snapshots", ps_out));
    assert!(exists(c, "process_snapshots", ps_in));
    assert!(!exists(c, "app_self_samples", ss_out));
    assert!(exists(c, "app_self_samples", ss_in));
    assert_eq!(prune_log(c, "resource_samples"), Some(1));
    assert_eq!(prune_log(c, "process_snapshots"), Some(1));
    assert_eq!(prune_log(c, "app_self_samples"), Some(1));
}

/// event_log: 기본 180일, 90일 kind, 정리 제외 kind(영구·묶음·원장). 경계 안쪽은 남는다.
#[test]
fn event_log_follows_kind_retention_and_keeps_exceptions() {
    let mut db = common::open_test_db("retention-events");
    let c = db.conn();
    let old = NOW - 400 * DAY;
    let first = event(c, old, EventKind::FirstRun, None);
    let restore = event(c, old, EventKind::RestoreFailed, None);
    let safe = event(c, old, EventKind::SafeModeEntered, None);
    let batch = event(c, old, EventKind::SettingChange, None);
    let quarantine = event(c, old, EventKind::QuarantineEvent, None);
    let long_out = event(c, NOW - 180 * DAY - MIN, EventKind::StartupTiming, None);
    let long_in = event(c, NOW - 180 * DAY + MIN, EventKind::StartupTiming, None);
    let short_out = event(c, NOW - 90 * DAY - MIN, EventKind::HookRejected, None);
    let short_in = event(c, NOW - 90 * DAY + MIN, EventKind::HookRejected, None);
    let glitch_in = event(c, NOW - 100 * DAY, EventKind::GlitchMarker, None);
    c.execute("INSERT INTO event_log (ts_ms, level, kind, actor) VALUES (?1, 'info', 'not_in_table', 'system')", params![old])
        .unwrap();
    let unknown = c.last_insert_rowid();

    retention::prune(db.conn_mut(), NOW, retention::DEFAULT_BUDGET).unwrap();
    let c = db.conn();
    for (id, what) in [(first, "first_run"), (restore, "restore_failed"), (safe, "safe_mode_entered"), (batch, "setting_change"), (quarantine, "quarantine_event")] {
        assert!(exists(c, "event_log", id), "{what} 는 정리 제외");
    }
    assert!(!exists(c, "event_log", long_out));
    assert!(exists(c, "event_log", long_in));
    assert!(!exists(c, "event_log", short_out), "90일 kind");
    assert!(exists(c, "event_log", short_in));
    assert!(exists(c, "event_log", glitch_in), "180일 안쪽");
    assert!(!exists(c, "event_log", unknown), "표에 없는 kind 는 기본 180일");
    assert_eq!(prune_log(c, "event_log"), Some(3));
}

/// 모드 실행: 끝난 지 90일 지난 실행과 그 동작을 함께 지운다. 진행 중·되돌리기 실패·아직 가리켜지는 실행은 남는다.
/// 실행을 가리키는 event_log 행은 180일이 지나야 지워지고, 그때 실행도 같은 정리에서 지워진다(외래 키 오류 없음).
#[test]
fn mode_runs_go_with_their_actions_only_when_nothing_points_at_them() {
    let mut db = common::open_test_db("retention-runs");
    let c = db.conn();
    let done_out = run(c, "reverted", NOW - 95 * DAY, Some(NOW - 90 * DAY - MIN));
    let done_out_action = action(c, done_out);
    let done_in = run(c, "reverted", NOW - 95 * DAY, Some(NOW - 90 * DAY + MIN));
    let done_in_action = action(c, done_in);
    let completed = run(c, "completed", NOW - 120 * DAY, None);
    let active = run(c, "active", NOW - 200 * DAY, None);
    let failed = run(c, "revert_failed", NOW - 200 * DAY, Some(NOW - 200 * DAY));
    let held_by_alert = run(c, "reverted", NOW - 200 * DAY, Some(NOW - 200 * DAY));
    let alert_open = alert(c, NOW - 200 * DAY, "open", Some(held_by_alert));
    let held_by_event = run(c, "reverted", NOW - 150 * DAY, Some(NOW - 150 * DAY));
    let ev_young = event(c, NOW - 150 * DAY, EventKind::ModeEvent, Some(held_by_event));
    let aged = run(c, "reverted", NOW - 200 * DAY, Some(NOW - 200 * DAY));
    let ev_aged = event(c, NOW - 200 * DAY, EventKind::ModeEvent, Some(aged));
    let ev_on_active = event(c, NOW - 200 * DAY, EventKind::ModeEvent, Some(active));

    let report = retention::prune(db.conn_mut(), NOW, retention::DEFAULT_BUDGET).unwrap();
    assert!(!report.more);
    let c = db.conn();
    assert!(!exists(c, "mode_runs", done_out) && !exists(c, "mode_run_actions", done_out_action));
    assert!(exists(c, "mode_runs", done_in) && exists(c, "mode_run_actions", done_in_action), "90일 안쪽");
    assert!(!exists(c, "mode_runs", completed), "completed 도 끝난 실행");
    assert!(exists(c, "mode_runs", active), "진행 중 실행");
    assert!(exists(c, "mode_runs", failed), "되돌리기 실패는 사용자가 처리할 때까지");
    assert!(exists(c, "mode_runs", held_by_alert) && exists(c, "alerts", alert_open), "열린 알림이 가리킴");
    assert!(exists(c, "mode_runs", held_by_event) && exists(c, "event_log", ev_young), "180일 안쪽 기록이 가리킴");
    assert!(!exists(c, "event_log", ev_aged) && !exists(c, "mode_runs", aged), "기록이 정리되면 실행도 함께");
    assert!(exists(c, "event_log", ev_on_active), "남아 있는 실행의 기록은 유지");
    assert_eq!(prune_log(c, "mode_runs"), Some(3));
    assert_eq!(prune_log(c, "mode_run_actions"), Some(1));
}

/// 알림 90일(열림·미룸은 남김), 정리 검사+항목 90일(범위마다 최근 검사·격리 원장과 이어진 항목은 남김).
/// 표에 없는 표(원장·설정·기기)는 그대로.
#[test]
fn alerts_and_cleanup_records_with_untouched_tables() {
    let mut db = common::open_test_db("retention-records");
    let c = db.conn();
    let a_out = alert(c, NOW - 90 * DAY - MIN, "dismissed", None);
    let a_in = alert(c, NOW - 90 * DAY + MIN, "dismissed", None);
    let a_snoozed = alert(c, NOW - 200 * DAY, "snoozed", None);
    let old_scan = scan(c, NOW - 100 * DAY, "rules", "done");
    let old_item = item(c, old_scan);
    let held_scan = scan(c, NOW - 100 * DAY, "rules", "done");
    let held_item = item(c, held_scan);
    let led = ledger(c, held_item, NOW - 100 * DAY);
    let latest_folder = scan(c, NOW - 100 * DAY, "folder", "done");
    let latest_folder_item = item(c, latest_folder);
    let new_scan = scan(c, NOW - 89 * DAY, "rules", "done");
    let new_item = item(c, new_scan);
    let running = scan(c, NOW - 100 * DAY, "profile_large", "running");
    let _later_profile = scan(c, NOW - DAY, "profile_large", "done");
    let settings_before = count(c, "SELECT COUNT(*) FROM settings");

    retention::prune(db.conn_mut(), NOW, retention::DEFAULT_BUDGET).unwrap();
    let c = db.conn();
    assert!(!exists(c, "alerts", a_out));
    assert!(exists(c, "alerts", a_in));
    assert!(exists(c, "alerts", a_snoozed), "미룬 알림은 남김");
    assert!(!exists(c, "cleanup_scans", old_scan) && !exists(c, "cleanup_items", old_item));
    assert!(exists(c, "cleanup_scans", held_scan) && exists(c, "cleanup_items", held_item), "격리 원장이 가리키는 항목");
    assert!(exists(c, "quarantine_ledger", led), "원장은 이 정리가 다루지 않는다");
    assert!(exists(c, "cleanup_scans", latest_folder) && exists(c, "cleanup_items", latest_folder_item), "범위의 가장 최근 검사");
    assert!(exists(c, "cleanup_scans", new_scan) && exists(c, "cleanup_items", new_item), "90일 안쪽");
    assert!(exists(c, "cleanup_scans", running), "진행 중 검사");
    assert_eq!(count(c, "SELECT COUNT(*) FROM settings"), settings_before);
    assert_eq!(prune_log(c, "alerts"), Some(1));
    assert_eq!(prune_log(c, "cleanup_items"), Some(1));
    assert_eq!(prune_log(c, "cleanup_scans"), Some(1));
}

/// 지울 것이 없으면 기록도 없다. 두 번째 정리는 아무것도 지우지 않는다.
#[test]
fn nothing_to_prune_writes_nothing() {
    let mut db = common::open_test_db("retention-empty");
    sample(db.conn(), NOW - DAY, None);
    let before = count(db.conn(), "SELECT COUNT(*) FROM event_log");
    let report = retention::prune(db.conn_mut(), NOW, retention::DEFAULT_BUDGET).unwrap();
    assert_eq!(report, retention::PruneReport::default());
    assert_eq!(count(db.conn(), "SELECT COUNT(*) FROM event_log"), before);
}

/// 묶음 상한: 한 번에 [`BATCH_ROWS`] 행씩, 상한에 걸리면 `more` — 다음 정리가 이어서 끝낸다.
#[test]
fn budget_limits_one_pass_and_the_next_pass_finishes() {
    let mut db = common::open_test_db("retention-budget");
    let total = BATCH_ROWS + 500;
    {
        let tx = db.conn_mut().transaction().unwrap();
        for _ in 0..total {
            snapshot(&tx, NOW - 20 * DAY, None);
        }
        tx.commit().unwrap();
    }
    let first = retention::prune(db.conn_mut(), NOW, 1).unwrap();
    assert!(first.more);
    assert_eq!(first.total() as i64, BATCH_ROWS);
    assert_eq!(count(db.conn(), "SELECT COUNT(*) FROM process_snapshots"), 500);
    let second = retention::prune(db.conn_mut(), NOW, retention::DEFAULT_BUDGET).unwrap();
    assert!(!second.more);
    assert_eq!(second.total(), 500);
    assert_eq!(count(db.conn(), "SELECT COUNT(*) FROM process_snapshots"), 0);
    let zero = retention::prune(db.conn_mut(), NOW, 0).unwrap();
    assert!(zero.more && zero.total() == 0, "상한 0 이면 아무것도 하지 않는다");
}

/// 수집 스레드가 시작 뒤 보존 정리를 부른다(오래된 표본이 사라지고 retention_prune 이 남는다).
#[test]
fn collector_thread_runs_retention() {
    let home = common::test_home("retention-collector");
    let db_run = Database::open(&home, "t", 1_000).unwrap();
    let db_read = Database::open(&home, "t", 1_000).unwrap();
    let now = pcdeck_core::now_ms();
    let old = snapshot(db_read.conn(), now - 30 * DAY, None);
    let young = snapshot(db_read.conn(), now - DAY, None);
    let opts = CollectorOptions {
        bar_interval: Duration::from_millis(100),
        self_interval: Duration::from_secs(3600),
        sample_interval_override: Some(Duration::from_secs(3600)),
        retention_first_delay: Duration::from_millis(200),
        ..CollectorOptions::default()
    };
    let handle = spawn(db_run, opts, None).expect("spawn");
    let end = Instant::now() + Duration::from_secs(20);
    while Instant::now() < end && handle.stats().retention_runs == 0 {
        std::thread::sleep(Duration::from_millis(50));
    }
    let stats = handle.stats();
    handle.stop();
    assert!(stats.retention_runs >= 1 && stats.retention_failures == 0, "{stats:?}");
    assert!(!exists(db_read.conn(), "process_snapshots", old));
    assert!(exists(db_read.conn(), "process_snapshots", young));
    assert_eq!(prune_log(db_read.conn(), "process_snapshots"), Some(1));
}

/// 03 §4.5 보존 열과 [`event_retention`] 대조 — kind 마다. 공개 소스 트리(설계 문서 없음)에서는 건너뛴다.
#[test]
fn event_retention_matches_03_kind_table() {
    let Some(doc) = design_docs::read("docs/plan/03-features.md") else { return };
    let start = doc.find("### 4.5 ").expect("§4.5");
    let end = doc[start..].find("### 4.6 ").map(|i| start + i).expect("§4.6");
    let mut seen = 0;
    for line in doc[start..end].lines().filter(|l| l.starts_with("| ")) {
        let cells: Vec<&str> = line.trim_matches('|').split('|').map(str::trim).collect();
        let Some(first) = cells.first() else { continue };
        let Some(name) = first.split('`').nth(1) else { continue };
        let Some(kind) = EventKind::parse(name) else { continue };
        let keep = cells.last().unwrap();
        let expected = if keep.contains("원장이 남아 있는 동안") || keep.contains("묶음 보존") || keep.contains("영구") || keep.contains("정리 제외") {
            EventRetention::Keep
        } else if keep.contains("90일") {
            EventRetention::Days(90)
        } else if keep.contains("180일") || keep.contains("기존 규칙") {
            EventRetention::Days(180)
        } else {
            panic!("{name}: 보존 열을 읽지 못함 — {keep}");
        };
        assert_eq!(event_retention(kind), expected, "{name}: 03 보존 열 = {keep}");
        seen += 1;
    }
    assert_eq!(seen, EventKind::ALL.len(), "03 §4.5 표의 kind 수");
}
