//! R3-T0 — 스키마 v4(MASTERPLAN-R3 D-14): v3 → v4 이전(사본 먼저), 저장된 CREATE 문 = 03 원문, 순환 외래 키,
//! 직접 삭제 권한 CHECK(AC-35 셋째 줄), 색인 사용(EXPLAIN QUERY PLAN). 모든 DB 는 `%TEMP%\pcdeck-core-tests\` 아래 새 폴더.

mod common;

use pcdeck_core::db::{Database, isolation, migrate, schema};
use rusqlite::{Connection, params};

#[path = "common/design_docs.rs"]
mod design_docs;

/// 공개 소스 트리(내부 설계 문서 폴더 없음)에서는 `None` — 문서 대조만 건너뛴다(`common/design_docs.rs`).
fn doc() -> Option<String> {
    design_docs::read("docs/plan/03-features.md")
}

fn doc_create(d: &str, table: &str) -> String {
    let s = d.find("### 4.3 DDL").unwrap();
    let e = s + d[s..].find("### 4.4").unwrap();
    let sql = &d[s..e];
    let a = sql.find(&format!("CREATE TABLE {table} (")).unwrap_or_else(|| panic!("03 에 {table} 없음"));
    let b = a + sql[a..].find("\n);").unwrap() + 3;
    sql[a..b].to_owned()
}

const R3: [&str; 6] = ["cleanup_rules", "cleanup_scans", "cleanup_items", "quarantine_ledger", "cloud_roots", "cloud_actions"];

/// v3(R2b 배포본) DB → v4: 사본이 먼저(v3 그대로), 기존 행 보존, 새 6개 테이블의 저장된 CREATE 문 = 03 원문, 색인 1개.
#[test]
fn upgrading_v3_db_copies_first_and_adds_r3_tables_verbatim() {
    let home = common::test_home("v3-to-v4");
    std::fs::create_dir_all(home.root()).unwrap();
    {
        let mut c = Connection::open(home.db_path()).unwrap();
        c.execute_batch("PRAGMA journal_mode = WAL; PRAGMA foreign_keys = ON;").unwrap();
        let tx = c.transaction().unwrap();
        for (_, stmts) in schema::R1_TABLES.iter().chain(schema::R2_TABLES.iter()).chain(schema::R2B_TABLES.iter()) {
            for s in stmts.iter() {
                tx.execute_batch(s).unwrap();
            }
        }
        tx.execute("INSERT INTO schema_meta (id, schema_version, app_version, migrated_at_ms) VALUES (1, 3, '0.1.0-r2b', 5)", [])
            .unwrap();
        isolation::write_marker(&tx, 5).unwrap();
        tx.execute("INSERT INTO widget_notes (body, created_at_ms, updated_at_ms) VALUES ('메모', 7, 7)", []).unwrap();
        tx.commit().unwrap();
    }
    assert_eq!(migrate::SCHEMA_VERSION, 7);
    let db = Database::open(&home, "0.1.0-r3-test", 5_678).unwrap();
    let r = db.report().clone();
    assert_eq!((r.from_version, r.to_version, r.created), (3, 7, false));
    let copy_path = r.backup.expect("v3 → v6 는 사본을 먼저 만든다");
    assert!(copy_path.starts_with(home.backup_dir()));
    assert!(copy_path.file_name().unwrap().to_string_lossy().starts_with("pcdeck-v3-before-v7-5678"));
    let copy = Connection::open(&copy_path).unwrap();
    let v: i64 = copy.query_row("SELECT schema_version FROM schema_meta", [], |r| r.get(0)).unwrap();
    assert_eq!(v, 3, "사본은 올리기 전 그대로");
    let in_copy: i64 = copy
        .query_row(
            "SELECT count(*) FROM sqlite_master WHERE name IN ('cleanup_rules','cleanup_scans','cleanup_items','quarantine_ledger','cloud_roots','cloud_actions')",
            [],
            |r| r.get(0),
        )
        .unwrap();
    assert_eq!(in_copy, 0, "사본에는 v4 테이블이 없다");
    let note_in_copy: String = copy.query_row("SELECT body FROM widget_notes", [], |r| r.get(0)).unwrap();
    assert_eq!(note_in_copy, "메모", "사본만으로 v3 상태를 되살릴 수 있다(롤백 경로)");

    if let Some(d) = doc() {
        for table in R3 {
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
            .prepare(
                "SELECT name FROM sqlite_master WHERE type='index' AND sql IS NOT NULL AND tbl_name IN \
                 ('cleanup_rules','cleanup_scans','cleanup_items','quarantine_ledger','cloud_roots','cloud_actions') ORDER BY name",
            )
            .unwrap();
        st.query_map([], |r| r.get(0)).unwrap().map(Result::unwrap).collect()
    };
    assert_eq!(indexes, vec!["idx_cleanup_items_scan".to_owned()], "03 에 있는 색인만");
    let body: String = db.conn().query_row("SELECT body FROM widget_notes", [], |r| r.get(0)).unwrap();
    assert_eq!(body, "메모", "기존 행 보존");
    let v: i64 = db.conn().query_row("SELECT schema_version FROM schema_meta", [], |r| r.get(0)).unwrap();
    assert_eq!(v, 7);
    drop(db);
    let again = Database::open(&home, "0.1.0-r3-test", 9_999).unwrap();
    assert_eq!((again.report().from_version, again.report().backup.is_none()), (7, true), "다시 열면 아무것도 안 함");
}

/// `cleanup_items.ledger_id` ↔ `quarantine_ledger.item_id` 순환 외래 키: 만드는 순서와 무관하게 동작하고,
/// 없는 행을 가리키면 DML 때 거부된다(foreign_keys=ON).
#[test]
fn circular_foreign_keys_work_and_are_enforced_at_dml() {
    let db = common::open_test_db("r3-fk-cycle");
    let c = db.conn();
    c.execute("INSERT INTO cleanup_scans (started_at_ms, scope) VALUES (1, 'rules')", []).unwrap();
    let scan = c.last_insert_rowid();
    c.execute(
        "INSERT INTO cleanup_items (scan_id, path, category, size_bytes, proposed_action) VALUES (?1, 'p', 'work_folder', 10, 'quarantine')",
        params![scan],
    )
    .unwrap();
    let item = c.last_insert_rowid();
    c.execute(
        "INSERT INTO quarantine_ledger (item_id, original_path, quarantine_path, is_directory, size_bytes, same_volume, state, moved_at_ms) \
         VALUES (?1, 'p', 'q', 0, 10, 1, 'moving', 2)",
        params![item],
    )
    .unwrap();
    let ledger = c.last_insert_rowid();
    c.execute("UPDATE cleanup_items SET ledger_id = ?1 WHERE id = ?2", params![ledger, item]).unwrap();
    let back: i64 = c.query_row("SELECT ledger_id FROM cleanup_items WHERE id = ?1", params![item], |r| r.get(0)).unwrap();
    assert_eq!(back, ledger);

    let bad_item = c.execute("UPDATE cleanup_items SET ledger_id = 999999 WHERE id = ?1", params![item]);
    assert!(bad_item.is_err(), "없는 원장 행을 가리키면 거부");
    let bad_ledger = c.execute(
        "INSERT INTO quarantine_ledger (item_id, original_path, quarantine_path, is_directory, size_bytes, same_volume, state, moved_at_ms) \
         VALUES (999999, 'p', 'q', 0, 10, 1, 'moving', 2)",
        [],
    );
    assert!(bad_ledger.is_err(), "없는 항목을 가리키면 거부");
    let bad_scan = c.execute(
        "INSERT INTO cleanup_items (scan_id, path, category, size_bytes, proposed_action) VALUES (999999, 'p', 'unknown', 0, 'info_only')",
        [],
    );
    assert!(bad_scan.is_err(), "없는 스캔을 가리키면 거부");
    let bad_root = c.execute("INSERT INTO cloud_actions (cloud_root_id, action_type, requested_at_ms) VALUES (999999, 'set_online_only', 1)", []);
    assert!(bad_root.is_err(), "없는 클라우드 루트를 가리키면 거부");
}

/// 03 DDL CHECK 그대로: 직접 삭제 규칙은 내장만(AC-35 셋째 줄), 어휘 밖 값 거부.
#[test]
fn r3_check_constraints_hold() {
    let db = common::open_test_db("r3-checks");
    let c = db.conn();
    let ins_rule = |key: &str, kind: &str, builtin: i64, category: &str| {
        c.execute(
            "INSERT INTO cleanup_rules (rule_key, category, label_ko, explanation_ko, path_pattern, kind, builtin) VALUES (?1, ?2, 'l', 'e', 'p', ?3, ?4)",
            params![key, category, kind, builtin],
        )
    };
    assert!(ins_rule("user_regen", "regenerable_delete", 0, "regenerable").is_err(), "비내장 직접 삭제 규칙 삽입 실패");
    assert!(ins_rule("builtin_regen", "regenerable_delete", 1, "regenerable").is_ok());
    assert!(ins_rule("user_move", "quarantine_move", 0, "work_folder").is_ok());
    assert!(ins_rule("bad_kind", "delete", 1, "regenerable").is_err());
    assert!(ins_rule("bad_cat", "info_only", 1, "trash").is_err());
    assert!(ins_rule("builtin_regen", "info_only", 1, "unknown").is_err(), "rule_key UNIQUE");

    c.execute("INSERT INTO cleanup_scans (started_at_ms, scope) VALUES (1, 'folder')", []).unwrap();
    let scan = c.last_insert_rowid();
    assert!(c.execute("INSERT INTO cleanup_scans (started_at_ms, scope) VALUES (1, 'all')", []).is_err());
    let item = |action: &str, result: Option<&str>| {
        c.execute(
            "INSERT INTO cleanup_items (scan_id, path, category, size_bytes, proposed_action, result) VALUES (?1, 'p', 'unknown', 0, ?2, ?3)",
            params![scan, action, result],
        )
    };
    assert!(item("delete", None).is_err());
    assert!(item("info_only", Some("done")).is_err());
    assert!(item("info_only", Some("changed_since_preview")).is_ok());
    let ledger = |state: &str, hash_kind: Option<&str>| {
        c.execute(
            "INSERT INTO quarantine_ledger (original_path, quarantine_path, is_directory, size_bytes, same_volume, state, moved_at_ms, hash_kind) \
             VALUES ('p', 'q', 0, 1, 0, ?1, 1, ?2)",
            params![state, hash_kind],
        )
    };
    assert!(ledger("deleted", None).is_err());
    assert!(ledger("verified", Some("md5")).is_err());
    assert!(ledger("source_removed", Some("dir_manifest_sha256")).is_ok());
    let root = c.execute(
        "INSERT INTO cloud_roots (provider_key, display_name, root_path, sync_root_id, trust_level, detected_at_ms, last_seen_at_ms) VALUES ('onedrive','o','r','s','trusted',1,1)",
        [],
    );
    assert!(root.is_err(), "trust_level 어휘 밖");
    c.execute(
        "INSERT INTO cloud_roots (provider_key, display_name, root_path, sync_root_id, detected_at_ms, last_seen_at_ms) VALUES ('onedrive','o','r','s',1,1)",
        [],
    )
    .unwrap();
    let trust: String = c.query_row("SELECT trust_level FROM cloud_roots", [], |r| r.get(0)).unwrap();
    assert_eq!(trust, "experimental", "기본 = experimental(보수 쪽)");
}

/// 항목 목록 조회(`storage.items` 의 주 쿼리 모양)가 03 의 색인을 쓴다 — EXPLAIN QUERY PLAN 출력을 남긴다.
#[test]
fn items_by_scan_uses_index() {
    let db = common::open_test_db("r3-plan");
    let plan = |sql: &str| -> String {
        let mut stmt = db.conn().prepare(&format!("EXPLAIN QUERY PLAN {sql}")).unwrap();
        let rows: Vec<String> = stmt.query_map([], |r| r.get::<_, String>(3)).unwrap().map(Result::unwrap).collect();
        rows.join(" / ")
    };
    let p = plan("SELECT id, category, size_bytes FROM cleanup_items WHERE scan_id = 1 ORDER BY id LIMIT 500 OFFSET 0");
    let q = plan("SELECT category, sum(size_bytes) FROM cleanup_items WHERE scan_id = 1 GROUP BY category");
    println!("PLAN items_by_scan: {p}");
    println!("PLAN totals_by_category: {q}");
    assert!(p.contains("idx_cleanup_items_scan"), "{p}");
    assert!(q.contains("idx_cleanup_items_scan"), "{q}");
}
