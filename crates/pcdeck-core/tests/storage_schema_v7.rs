//! R9-T1b — 스키마 v7 의 `cleanup_rules`·`cleanup_items` 정의 갱신(03 §4.3 v1.2: `irreversible_delete`·`scope`·`grade`·
//! `delete_irreversible`·`risk_confirmed` + 새 CHECK). v6 DB(정리 규칙·스캔·항목·원장 행 포함)를 올렸을 때 행 수·값·id·외래 키·색인이 그대로이고
//! 새 칸이 기본값인지, 새 CHECK 가 듣는지, 저장 정의·열 정보가 원문 CREATE 와 같은지. DB 는 `%TEMP%\pcdeck-core-tests\` 아래(끝나면 정리).

mod common;

use pcdeck_core::db::{Database, isolation, migrate, schema};
use pcdeck_core::storage::types::{ProposedAction, RuleKind};
use rusqlite::types::Value;
use rusqlite::{Connection, params};

type Rows = Vec<Vec<Value>>;

fn rows(c: &Connection, table: &str, cols: usize) -> Rows {
    let mut st = c.prepare(&format!("SELECT * FROM {table} ORDER BY id")).unwrap();
    st.query_map([], |r| (0..cols).map(|i| r.get::<_, Value>(i)).collect::<rusqlite::Result<Vec<_>>>())
        .unwrap()
        .map(Result::unwrap)
        .collect()
}

fn col_count(c: &Connection, table: &str) -> usize {
    c.query_row(&format!("SELECT count(*) FROM pragma_table_xinfo('{table}')"), [], |r| r.get::<_, i64>(0)).unwrap() as usize
}

fn xinfo(c: &Connection, table: &str) -> Vec<(i64, String, String, i64, Option<String>, i64, i64)> {
    let mut st = c.prepare(&format!("PRAGMA table_xinfo({table})")).unwrap();
    st.query_map([], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?, r.get(4)?, r.get(5)?, r.get(6)?)))
        .unwrap()
        .map(Result::unwrap)
        .collect()
}

fn redefined(table: &str) -> &'static [&'static str] {
    schema::R9_REDEFINED_TABLES.iter().find(|(t, _)| *t == table).unwrap().1
}

/// v6(R5 배포본) DB: 규칙 2(내장 직접 삭제·사용자 격리), 스캔 1, 항목 3(실행된 격리 항목은 원장 행과 순환 외래 키), 원장 1.
fn make_v6(name: &str) -> pcdeck_core::home::DataHome {
    let home = common::test_home(name);
    std::fs::create_dir_all(home.root()).unwrap();
    let mut c = Connection::open(home.db_path()).unwrap();
    c.execute_batch("PRAGMA journal_mode = WAL; PRAGMA foreign_keys = ON;").unwrap();
    let tx = c.transaction().unwrap();
    for m in migrate::MIGRATIONS.iter().filter(|m| m.version <= 6) {
        (m.apply)(&tx).unwrap();
    }
    tx.execute("INSERT INTO schema_meta (id, schema_version, app_version, migrated_at_ms) VALUES (1, 6, '0.1.0-r5', 6)", []).unwrap();
    isolation::write_marker(&tx, 6).unwrap();
    tx.execute_batch(
        "INSERT INTO cleanup_rules (rule_key, category, label_ko, explanation_ko, path_pattern, kind, min_age_days, builtin, enabled) \
           VALUES ('node_modules', 'regenerable', '노드 모듈', '다시 받을 수 있음', '**/node_modules', 'regenerable_delete', 0, 1, 1);\n\
         INSERT INTO cleanup_rules (rule_key, category, label_ko, explanation_ko, path_pattern, kind, min_age_days, builtin, enabled) \
           VALUES ('my_old', 'large_file', '내 규칙', '설명', 'D:/old/*', 'quarantine_move', 30, 0, 0);\n\
         INSERT INTO cleanup_scans (started_at_ms, scope) VALUES (100, 'rules');\n\
         INSERT INTO cleanup_items (scan_id, rule_id, path, category, size_bytes, last_modified_at_ms, proposed_action, recommended, selected, explanation_ko) \
           VALUES (1, 1, 'C:/w/node_modules', 'regenerable', 1000, 5, 'delete_regenerable', 1, 1, '설명');\n\
         INSERT INTO cleanup_items (scan_id, rule_id, path, category, size_bytes, proposed_action, executed_action, executed_at_ms, result) \
           VALUES (1, 2, 'D:/old/a.iso', 'large_file', 4096, 'quarantine', 'quarantined', 200, 'ok');\n\
         INSERT INTO cleanup_items (scan_id, path, category, size_bytes, proposed_action, result, error_detail) \
           VALUES (1, 'C:/x', 'unknown', 0, 'info_only', 'skipped', 'locked');\n\
         INSERT INTO quarantine_ledger (item_id, original_path, quarantine_path, is_directory, size_bytes, same_volume, state, moved_at_ms) \
           VALUES (2, 'D:/old/a.iso', 'E:/vault/a.iso', 0, 4096, 0, 'source_removed', 200);\n\
         UPDATE cleanup_items SET ledger_id = 1 WHERE id = 2;",
    )
    .unwrap();
    tx.commit().unwrap();
    home
}

/// v6 → v7: 사본 먼저, 행 수·값·id 그대로(옛 칸), 새 칸 = DDL 기본값, 저장 정의 = 03 원문, 열 정보 = 원문 CREATE, 색인·외래 키 그대로.
#[test]
fn upgrading_v6_keeps_cleanup_rows_and_fills_new_columns_with_defaults() {
    let home = make_v6("cleanup-v6-to-v7");
    let (old_rules, old_items, old_ledger, old_rules_cols, old_items_cols) = {
        let c = Connection::open(home.db_path()).unwrap();
        let (rc, ic) = (col_count(&c, "cleanup_rules"), col_count(&c, "cleanup_items"));
        (rows(&c, "cleanup_rules", rc), rows(&c, "cleanup_items", ic), rows(&c, "quarantine_ledger", col_count(&c, "quarantine_ledger")), rc, ic)
    };
    assert_eq!((old_rules.len(), old_items.len(), old_ledger.len()), (2, 3, 1));

    let db = Database::open(&home, "0.1.0-test", 8888).unwrap();
    let rep = db.report().clone();
    assert_eq!((rep.from_version, rep.to_version), (6, 7));
    assert!(rep.backup.unwrap().file_name().unwrap().to_string_lossy().starts_with("pcdeck-v6-before-v7-8888"));
    let c = db.conn();

    assert_eq!(col_count(c, "cleanup_rules"), old_rules_cols + 2, "scope·grade");
    assert_eq!(col_count(c, "cleanup_items"), old_items_cols + 1, "risk_confirmed");
    let new_rules = rows(c, "cleanup_rules", old_rules_cols + 2);
    let new_items = rows(c, "cleanup_items", old_items_cols + 1);
    assert_eq!(new_rules.len(), old_rules.len());
    assert_eq!(new_items.len(), old_items.len());
    for (o, n) in old_rules.iter().zip(&new_rules) {
        assert_eq!(&n[..old_rules_cols], &o[..], "옛 칸 값 그대로");
        assert_eq!(&n[old_rules_cols..], &[Value::Text("user".into()), Value::Text("safe".into())], "새 칸 기본값");
    }
    for (o, n) in old_items.iter().zip(&new_items) {
        assert_eq!(&n[..old_items_cols], &o[..], "옛 칸 값 그대로");
        assert_eq!(n[old_items_cols], Value::Integer(0), "risk_confirmed 기본값 0");
    }
    assert_eq!(rows(c, "quarantine_ledger", col_count(c, "quarantine_ledger")), old_ledger, "원장 그대로");

    let native = Connection::open_in_memory().unwrap();
    for table in ["cleanup_rules", "cleanup_items"] {
        native.execute_batch(redefined(table)[0]).unwrap();
        let stored: String = c.query_row("SELECT sql FROM sqlite_master WHERE type='table' AND name=?1", [table], |r| r.get(0)).unwrap();
        assert_eq!(format!("{stored};"), redefined(table)[0], "{table} 저장 정의 = 03 원문");
        assert_eq!(xinfo(c, table), xinfo(&native, table), "{table} 열 정보 = 원문 CREATE 로 만든 것");
    }
    let idx: Vec<String> = {
        let mut st = c
            .prepare("SELECT name FROM sqlite_master WHERE type='index' AND sql IS NOT NULL AND tbl_name IN ('cleanup_rules','cleanup_items') ORDER BY name")
            .unwrap();
        st.query_map([], |r| r.get(0)).unwrap().map(Result::unwrap).collect()
    };
    assert_eq!(idx, vec!["idx_cleanup_items_scan".to_owned()], "색인 그대로");
    let ic: String = c.query_row("PRAGMA integrity_check", [], |r| r.get(0)).unwrap();
    assert_eq!(ic, "ok");
    assert_eq!(c.query_row("SELECT count(*) FROM pragma_foreign_key_check", [], |r| r.get::<_, i64>(0)).unwrap(), 0);
    assert_eq!(c.query_row("PRAGMA writable_schema", [], |r| r.get::<_, i64>(0)).unwrap(), 0);
    let fk_live = c.execute("UPDATE cleanup_items SET rule_id = 999 WHERE id = 1", []);
    assert!(fk_live.is_err(), "외래 키가 여전히 듣는다");
    drop(db);
    let again = Database::open(&home, "0.1.0-test", 9999).unwrap();
    assert_eq!((again.report().from_version, again.report().backup.is_none()), (7, true), "다시 열면 아무것도 안 함");
}

/// 새 CHECK: `irreversible_delete` 는 위험 등급·내장 규칙만, `delete_irreversible` 은 실행됐으면 `risk_confirmed=1` 필수·추천 금지.
/// (새 DB 와 v6 에서 올린 DB 둘 다 — 저장 정의 교체 뒤 같은 연결에서 듣는다.)
#[test]
fn new_checks_refuse_unconfirmed_irreversible_rows() {
    let fresh = common::open_test_db("cleanup-v7-checks");
    let upgraded = Database::open(&make_v6("cleanup-v7-checks-up"), "0.1.0-test", 1).unwrap();
    for db in [&fresh, &upgraded] {
        let c = db.conn();
        let rule = |key: &str, kind: &str, builtin: i64, grade: &str| {
            c.execute(
                "INSERT INTO cleanup_rules (rule_key, category, label_ko, explanation_ko, path_pattern, kind, builtin, grade) \
                 VALUES (?1, 'system_info', 'l', 'e', 'p', ?2, ?3, ?4)",
                params![key, kind, builtin, grade],
            )
        };
        assert!(rule("k1", "irreversible_delete", 1, "safe").is_err(), "irreversible_delete + grade<>risk 거부");
        assert!(rule("k2", "irreversible_delete", 1, "caution").is_err());
        assert!(rule("k3", "irreversible_delete", 0, "risk").is_err(), "사용자 규칙의 irreversible_delete 거부");
        assert!(rule("k4", "irreversible_delete", 1, "risk").is_ok());
        assert!(rule("k5", "info_only", 0, "bogus").is_err(), "grade CHECK");
        assert!(c.execute("INSERT INTO cleanup_rules (rule_key, category, label_ko, explanation_ko, path_pattern, kind, builtin, scope) VALUES ('k6','unknown','l','e','p','info_only',0,'everyone')", []).is_err(), "scope CHECK");
        c.execute("INSERT INTO cleanup_scans (started_at_ms, scope) VALUES (1, 'rules')", []).unwrap();
        let scan = c.last_insert_rowid();
        let item = |executed: Option<&str>, confirmed: i64, recommended: i64| {
            c.execute(
                "INSERT INTO cleanup_items (scan_id, path, category, size_bytes, proposed_action, executed_action, risk_confirmed, recommended) \
                 VALUES (?1, 'p', 'system_info', 1, 'delete_irreversible', ?2, ?3, ?4)",
                params![scan, executed, confirmed, recommended],
            )
        };
        assert!(item(Some("deleted"), 0, 0).is_err(), "경고 확인 없이 실행된 delete_irreversible 거부");
        assert!(item(Some("deleted"), 1, 0).is_ok());
        assert!(item(None, 0, 0).is_ok(), "아직 실행 전이면 확인 전이어도 된다");
        assert!(item(None, 0, 1).is_err(), "delete_irreversible 은 미리 선택 금지");
        let id = c.last_insert_rowid();
        assert!(c.execute("UPDATE cleanup_items SET executed_action = 'deleted' WHERE id = ?1 AND risk_confirmed = 0", [id]).is_err(), "UPDATE 로도 우회 불가");
    }
}

/// 저장공간 열거형은 새 값을 읽을 때 받아들인다(쓰는 코드는 R12 F-35). 기존 값은 그대로.
#[test]
fn storage_enums_accept_the_new_values_on_read() {
    assert_eq!(RuleKind::parse("irreversible_delete"), Some(RuleKind::IrreversibleDelete));
    assert_eq!(ProposedAction::parse("delete_irreversible"), Some(ProposedAction::DeleteIrreversible));
    assert_eq!(RuleKind::ALL.len(), 4);
    assert_eq!(ProposedAction::ALL.len(), 5);
    assert_eq!(RuleKind::parse("regenerable_delete"), Some(RuleKind::RegenerableDelete));
}
