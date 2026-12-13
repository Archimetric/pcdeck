//! R4-T1 스키마 v5 — `claude_sessions`·`claude_events` (03 §4.3 원문, MASTERPLAN-R4 D-9).
//! 시험 DB 는 `%TEMP%\pcdeck-core-tests\` 아래 새 폴더에서만(RG5).

mod common;

use pcdeck_core::claude::state::{SessionStatus, SignalSource};
use pcdeck_core::db::isolation;
use pcdeck_core::db::{Database, migrate, schema};
use rusqlite::Connection;

#[path = "common/design_docs.rs"]
mod design_docs;

/// 공개 소스 트리(내부 설계 문서 폴더 없음)에서는 `None` — 문서 대조만 건너뛴다(`common/design_docs.rs`).
fn doc() -> Option<String> {
    design_docs::read("docs/plan/03-features.md")
}

fn doc_create(d: &str, table: &str) -> String {
    let sql = &d[d.find("### 4.3 DDL").unwrap()..d.find("### 4.4").unwrap()];
    let a = sql.find(&format!("CREATE TABLE {table} (")).unwrap();
    let b = a + sql[a..].find("\n);").unwrap() + 3;
    sql[a..b].to_owned()
}

const R4: [&str; 2] = ["claude_sessions", "claude_events"];

/// v4(R3 배포본) DB → v5: 사본이 먼저(v4 그대로 — 롤백 경로), 기존 행 보존, 새 2개 테이블의 저장된 CREATE 문 = 03 원문,
/// 색인 1개, 다시 열면 아무것도 안 함.
#[test]
fn upgrading_v4_db_copies_first_and_adds_claude_tables_verbatim() {
    let home = common::test_home("v4-to-v5");
    std::fs::create_dir_all(home.root()).unwrap();
    {
        let mut c = Connection::open(home.db_path()).unwrap();
        c.execute_batch("PRAGMA journal_mode = WAL; PRAGMA foreign_keys = ON;").unwrap();
        let tx = c.transaction().unwrap();
        for (_, stmts) in schema::R1_TABLES.iter().chain(schema::R2_TABLES.iter()).chain(schema::R2B_TABLES.iter()).chain(schema::R3_TABLES.iter()) {
            for s in stmts.iter() {
                tx.execute_batch(s).unwrap();
            }
        }
        tx.execute("INSERT INTO schema_meta (id, schema_version, app_version, migrated_at_ms) VALUES (1, 4, '0.1.0-r3', 5)", []).unwrap();
        isolation::write_marker(&tx, 5).unwrap();
        tx.execute("INSERT INTO cleanup_scans (started_at_ms, scope) VALUES (11, 'rules')", []).unwrap();
        tx.commit().unwrap();
    }
    assert_eq!(migrate::SCHEMA_VERSION, 7);
    let db = Database::open(&home, "0.1.0-r4-test", 7_777).unwrap();
    let r = db.report().clone();
    assert_eq!((r.from_version, r.to_version, r.created), (4, 7, false));
    let copy_path = r.backup.expect("v4 → v6 는 사본을 먼저 만든다");
    assert!(copy_path.starts_with(home.backup_dir()));
    assert!(copy_path.file_name().unwrap().to_string_lossy().starts_with("pcdeck-v4-before-v7-7777"));
    let copy = Connection::open(&copy_path).unwrap();
    let v: i64 = copy.query_row("SELECT schema_version FROM schema_meta", [], |r| r.get(0)).unwrap();
    assert_eq!(v, 4, "사본은 올리기 전 그대로");
    let in_copy: i64 = copy
        .query_row("SELECT count(*) FROM sqlite_master WHERE name IN ('claude_sessions','claude_events','idx_claude_events_session')", [], |r| r.get(0))
        .unwrap();
    assert_eq!(in_copy, 0, "사본에는 v5 테이블이 없다");
    let scans_in_copy: i64 = copy.query_row("SELECT count(*) FROM cleanup_scans", [], |r| r.get(0)).unwrap();
    assert_eq!(scans_in_copy, 1, "사본만으로 v4 상태를 되살릴 수 있다(롤백 경로)");

    if let Some(d) = doc() {
        for table in R4 {
            let stored: String = db
                .conn()
                .query_row("SELECT sql FROM sqlite_master WHERE type='table' AND name=?1", [table], |r| r.get(0))
                .unwrap();
            assert_eq!(format!("{stored};"), doc_create(&d, table), "{table}: DB 에 저장된 CREATE 문이 03 원문과 다름");
        }
    }
    let indexes: Vec<String> = {
        let mut st = db
            .conn()
            .prepare("SELECT name FROM sqlite_master WHERE type='index' AND sql IS NOT NULL AND tbl_name IN ('claude_sessions','claude_events') ORDER BY name")
            .unwrap();
        st.query_map([], |r| r.get(0)).unwrap().map(Result::unwrap).collect()
    };
    assert_eq!(indexes, vec!["idx_claude_events_session".to_owned()], "03 에 있는 색인만");
    let scans: i64 = db.conn().query_row("SELECT count(*) FROM cleanup_scans", [], |r| r.get(0)).unwrap();
    assert_eq!(scans, 1, "기존 행 보존");
    let v: i64 = db.conn().query_row("SELECT schema_version FROM schema_meta", [], |r| r.get(0)).unwrap();
    assert_eq!(v, 7);
    drop(db);
    let again = Database::open(&home, "0.1.0-r4-test", 9_999).unwrap();
    assert_eq!((again.report().from_version, again.report().backup.is_none()), (7, true), "다시 열면 아무것도 안 함");
}

/// 상태·출처 열거형 = 03 §4.3 CHECK 값(순서까지). CHECK 밖 값은 DB 가 거부한다.
#[test]
fn claude_enums_match_03_check_values_and_check_is_enforced() {
    if let Some(d) = doc() {
        let check_of = |table: &str, col: &str| -> Vec<String> {
            let body = doc_create(&d, table);
            let line = body.lines().find(|l| l.trim_start().starts_with(&format!("{col} "))).unwrap().to_owned();
            let inside = &line[line.find(" IN (").unwrap() + 5..];
            let inside = &inside[..inside.find(')').unwrap()];
            inside.split(',').map(|v| v.trim().trim_matches('\'').to_owned()).collect()
        };
        let statuses: Vec<String> = SessionStatus::ALL.iter().map(|s| s.as_str().to_owned()).collect();
        assert_eq!(check_of("claude_sessions", "status"), statuses);
        let sources: Vec<String> = SignalSource::ALL.iter().map(|s| s.as_str().to_owned()).collect();
        assert_eq!(check_of("claude_sessions", "status_source"), sources);
        assert_eq!(check_of("claude_events", "source"), sources);
    }
    for s in SessionStatus::ALL {
        assert_eq!(SessionStatus::parse(s.as_str()), Some(s));
    }

    let db = common::open_test_db("claude-check");
    let c = db.conn();
    let bad_status = c.execute(
        "INSERT INTO claude_sessions (session_id, status, first_seen_at_ms, last_seen_at_ms) VALUES ('s1', 'busy', 1, 1)",
        [],
    );
    assert!(bad_status.is_err(), "CHECK 밖 상태(busy)는 거부");
    c.execute("INSERT INTO claude_sessions (session_id, status, first_seen_at_ms, last_seen_at_ms) VALUES ('s1', 'idle', 1, 1)", [])
        .unwrap();
    let dup = c.execute("INSERT INTO claude_sessions (session_id, status, first_seen_at_ms, last_seen_at_ms) VALUES ('s1', 'idle', 1, 1)", []);
    assert!(dup.is_err(), "session_id UNIQUE");
    let bad_fk = c.execute(
        "INSERT INTO claude_events (session_pk, source, event_name, received_at_ms) VALUES (999, 'hook', 'Stop', 1)",
        [],
    );
    assert!(bad_fk.is_err(), "없는 세션을 가리키는 신호는 거부(foreign_keys=ON)");
    let bad_src = c.execute("INSERT INTO claude_events (session_pk, source, event_name, received_at_ms) VALUES (1, 'tick', 'x', 1)", []);
    assert!(bad_src.is_err(), "CHECK 밖 출처는 거부");
}

/// ingest 가 쓰는 조회의 실행 계획(증거 출력). 세션 조회는 UNIQUE 자동 색인, 세션별 신호는 03 색인을 탄다.
/// 7일 정리는 `received_at_ms` 단독 색인이 03 에 없어 전체 훑기다 — 하루 1회·7일치(수만 행)라 받아들인다(색인 추가는 03 변경).
#[test]
fn query_plans_use_expected_indexes() {
    let db = common::open_test_db("claude-plan");
    let plan = |sql: &str| -> String {
        let mut st = db.conn().prepare(&format!("EXPLAIN QUERY PLAN {sql}")).unwrap();
        let rows: Vec<String> = st.query_map([], |r| r.get::<_, String>(3)).unwrap().map(Result::unwrap).collect();
        rows.join(" | ")
    };
    let by_sid = plan("SELECT id FROM claude_sessions WHERE session_id = 'x'");
    println!("PLAN by_session_id: {by_sid}");
    assert!(by_sid.contains("sqlite_autoindex_claude_sessions_1"), "{by_sid}");
    let events = plan("SELECT id FROM claude_events WHERE session_pk = 1 ORDER BY received_at_ms, id");
    println!("PLAN events_of_session: {events}");
    assert!(events.contains("idx_claude_events_session"), "{events}");
    let prune = plan("DELETE FROM claude_events WHERE received_at_ms < 5");
    println!("PLAN prune: {prune}");
    let by_pid = plan("SELECT id FROM claude_sessions WHERE pid = 1 ORDER BY last_seen_at_ms DESC, id DESC LIMIT 1");
    println!("PLAN latest_by_pid: {by_pid}");
}
