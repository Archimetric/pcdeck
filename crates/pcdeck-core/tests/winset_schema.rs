//! R9-T1 스키마 v7 · 03 계약 대조 — 변경 기록 테이블 원문(03 §4.3 v1.2), v6 → v7 이전(사본 먼저·기존 행 보존), 열거형 = CHECK 값,
//! v1.2 kind 6종 = 03 §4.5 표, 카탈로그 정적 검사의 반증. DB 는 `%TEMP%\pcdeck-core-tests\` 아래 새 폴더(끝나면 정리).

mod common;
mod winset_support;

use pcdeck_core::db::{Database, isolation, migrate, schema};
use pcdeck_core::event_log::EventKind;
use pcdeck_core::winset::catalog::check::check_catalog;
use pcdeck_core::winset::catalog::{Direction, Item};
use pcdeck_core::winset::types::{ChangeResult, ChangeState, ElevationResult, Grade, Origin, RestorePointResult, RiskReasons, Scope};
use rusqlite::Connection;
use winset_support::*;

#[path = "common/design_docs.rs"]
mod design_docs;

/// 공개 소스 트리(내부 설계 문서 폴더 없음)에서는 `None` — 문서 대조만 건너뛴다(`common/design_docs.rs`).
fn doc() -> Option<String> {
    design_docs::read("docs/plan/03-features.md")
}

fn ddl(d: &str) -> &str {
    &d[d.find("### 4.3 DDL").unwrap()..d.find("### 4.4").unwrap()]
}

fn r9(table: &str) -> &'static [&'static str] {
    schema::R9_TABLES.iter().find(|(t, _)| *t == table).unwrap().1
}

/// R9_TABLES 의 CREATE·색인 = 03 §4.3 원문(글자 단위), 색인 수도 같다.
#[test]
fn r9_tables_match_03_verbatim() {
    // 문서 없이도 되는 검사 — 공개 소스 트리에서도 먼저 돈다
    assert_eq!(migrate::SCHEMA_VERSION, 7);
    assert_eq!(migrate::MIGRATIONS.last().unwrap().version, 7);
    let Some(d) = doc() else { return };
    let sql = ddl(&d);
    for (table, stmts) in schema::R9_TABLES {
        let a = sql.find(&format!("CREATE TABLE {table} (")).unwrap();
        let b = a + sql[a..].find("\n);").unwrap() + 3;
        assert_eq!(stmts[0], &sql[a..b], "{table}");
        let n = sql.lines().filter(|l| l.contains("INDEX") && l.contains(&format!(" ON {table}("))).count();
        assert_eq!(n, stmts.len() - 1, "{table} 색인 수");
        for idx in &stmts[1..] {
            assert!(sql.contains(idx));
        }
    }
}

/// v6 DB(R5 배포본) → v7: 사본이 먼저(v6 그대로), 기존 행 보존, 새 테이블 저장 정의 = 03 원문, integrity·FK 깨끗.
#[test]
fn upgrading_v6_db_copies_first_and_adds_r9_tables() {
    let home = common::test_home("winset-v6-to-v7");
    std::fs::create_dir_all(home.root()).unwrap();
    {
        let mut c = Connection::open(home.db_path()).unwrap();
        c.execute_batch("PRAGMA journal_mode = WAL; PRAGMA foreign_keys = ON;").unwrap();
        let tx = c.transaction().unwrap();
        for m in migrate::MIGRATIONS.iter().filter(|m| m.version <= 6) {
            (m.apply)(&tx).unwrap();
        }
        tx.execute("INSERT INTO schema_meta (id, schema_version, app_version, migrated_at_ms) VALUES (1, 6, '0.1.0-r5', 6)", []).unwrap();
        isolation::write_marker(&tx, 6).unwrap();
        tx.execute("INSERT INTO event_log (ts_ms, level, kind, actor) VALUES (6, 'info', 'first_run', 'system')", []).unwrap();
        tx.commit().unwrap();
    }
    let db = Database::open(&home, "0.1.0-test", 7777).unwrap();
    let rep = db.report().clone();
    assert_eq!((rep.from_version, rep.to_version), (6, 7));
    let copy = rep.backup.expect("올리기 전 사본");
    assert!(copy.file_name().unwrap().to_string_lossy().starts_with("pcdeck-v6-before-v7-7777"));
    let old = Connection::open(&copy).unwrap();
    let v: i64 = old.query_row("SELECT schema_version FROM schema_meta", [], |r| r.get(0)).unwrap();
    assert_eq!(v, 6, "사본은 v6 그대로");
    let has: i64 = old.query_row("SELECT count(*) FROM sqlite_master WHERE name = 'change_batches'", [], |r| r.get(0)).unwrap();
    assert_eq!(has, 0);
    drop(old);

    let c = db.conn();
    assert_eq!(count(c, "SELECT schema_version FROM schema_meta"), 7);
    assert_eq!(count(c, "SELECT count(*) FROM event_log WHERE kind = 'first_run'"), 1, "기존 행 보존");
    for (table, stmts) in schema::R9_TABLES {
        let stored: String = c.query_row("SELECT sql FROM sqlite_master WHERE type='table' AND name = ?1", [table], |r| r.get(0)).unwrap();
        assert_eq!(format!("{stored};"), stmts[0], "{table} 저장 정의 = 03 원문");
    }
    let ic: String = c.query_row("PRAGMA integrity_check", [], |r| r.get(0)).unwrap();
    assert_eq!(ic, "ok");
    assert_eq!(count(c, "SELECT count(*) FROM pragma_foreign_key_check"), 0);
    assert!(r9("setting_changes").len() == 3);
}

/// 색인 사용: 묶음별 행 조회와 상태별 조회가 색인을 탄다(EXPLAIN QUERY PLAN).
#[test]
fn queries_use_the_r9_indexes() {
    let db = common::open_test_db("winset-eqp");
    let plan = |sql: &str| -> String {
        let mut st = db.conn().prepare(&format!("EXPLAIN QUERY PLAN {sql}")).unwrap();
        st.query_map([], |r| r.get::<_, String>(3)).unwrap().map(Result::unwrap).collect::<Vec<_>>().join(" | ")
    };
    let p = plan("SELECT count(*) FROM setting_changes WHERE batch_id = 1");
    assert!(p.contains("idx_setting_changes_batch"), "{p}");
    let p = plan("SELECT id FROM setting_changes WHERE state = 'applied' AND catalog_key = 'x'");
    assert!(p.contains("idx_setting_changes_state"), "{p}");
    println!("EQP batch/state OK");
}

fn check_values(d: &str, table: &str, col: &str) -> Vec<String> {
    let sql = ddl(d);
    let start = sql.find(&format!("CREATE TABLE {table} (")).unwrap();
    let body = &sql[start..start + sql[start..].find("\n);").unwrap()];
    let line = body.lines().find(|l| l.trim_start().starts_with(&format!("{col} "))).unwrap();
    let inside = &line[line.find(" IN (").unwrap() + 5..];
    let inside = &inside[..inside.find(')').unwrap()];
    inside.split(',').map(|v| v.trim().trim_matches('\'').to_owned()).collect()
}

/// `winset::types` 열거형 = 03 §4.3 CHECK 값(순서까지). 위험 사유 조합 = CHECK 집합.
#[test]
fn winset_enums_match_03_check_values() {
    let Some(d) = doc() else { return };
    let names = |v: Vec<&str>| v.into_iter().map(str::to_owned).collect::<Vec<_>>();
    assert_eq!(check_values(&d, "change_batches", "origin"), names(Origin::ALL.iter().map(|x| x.as_str()).collect()));
    assert_eq!(check_values(&d, "change_batches", "elevation_result"), names(ElevationResult::ALL.iter().map(|x| x.as_str()).collect()));
    assert_eq!(check_values(&d, "change_batches", "restore_point_result"), names(RestorePointResult::ALL.iter().map(|x| x.as_str()).collect()));
    assert_eq!(check_values(&d, "setting_changes", "scope"), names(Scope::ALL.iter().map(|x| x.as_str()).collect()));
    assert_eq!(check_values(&d, "setting_changes", "grade"), names(Grade::ALL.iter().map(|x| x.as_str()).collect()));
    assert_eq!(check_values(&d, "setting_changes", "result"), names(ChangeResult::ALL.iter().map(|x| x.as_str()).collect()));
    assert_eq!(check_values(&d, "setting_changes", "state"), names(ChangeState::ALL.iter().map(|x| x.as_str()).collect()));
    let mut combos: Vec<String> = Vec::new();
    for bits in 1..8u8 {
        combos.push(RiskReasons::new(bits & 1 != 0, bits & 2 != 0, bits & 4 != 0).as_db().unwrap().to_owned());
    }
    combos.sort();
    let mut doc_combos: Vec<String> = check_values(&d, "setting_changes", "risk_reasons").into_iter().filter(|v| v != "risk_reasons IS NULL OR risk_reasons").collect();
    doc_combos.retain(|v| !v.contains(' '));
    doc_combos.sort();
    assert_eq!(combos, doc_combos);
    // 03 §4.4 v1.2 상태 머신 글에 상태 이름이 모두 있다
    let sm = &d[d.find("**setting_changes.state**").unwrap()..d.find("### 4.5").unwrap()];
    for s in ChangeState::ALL {
        assert!(sm.contains(&format!("`{}`", s.as_str())) || sm.contains(s.as_str()), "§4.4 에 {} 없음", s.as_str());
    }
}

/// v1.2 kind 6종이 코드에 있고(03 §4.5 대조는 doc_contract·event_log_vocab 가 전체로 한다), 총 35개(R13-T-A2a `ui_theme_changed` 포함).
#[test]
fn v12_kinds_are_registered() {
    for k in ["setting_change", "elevation_event", "catalog_mismatch", "restore_point_event", "setting_drift", "ui_language_changed"] {
        assert!(EventKind::parse(k).is_some(), "{k}");
    }
    assert_eq!(EventKind::ALL.len(), 35, "R13-T-A2a 가 `ui_theme_changed` 를 더했다");
}

const fn risk_dir(warn: Option<&'static str>) -> Direction {
    Direction { name: "on", grade: Grade::Risk, risk_reasons: RiskReasons::new(true, false, false), irreversible: false, warn_key: warn, revert: Some("off") }
}

/// 카탈로그 정적 검사 반증: 위험인데 warn_key 없음·evidence 비어 있음·키 형식·중복 키·compare_id 형식·warn_key 재사용·
/// 되돌릴 수 없음 ↔ I 불일치·사용자 몫 HKLM. 가짜 카탈로그는 통과.
#[test]
fn catalog_static_check_catches_each_defect() {
    assert!(check_catalog(FAKE).is_empty(), "{:?}", check_catalog(FAKE));
    static NO_WARN: &[Direction] = &[risk_dir(None), Direction { name: "off", grade: Grade::Safe, risk_reasons: RiskReasons::NONE, irreversible: false, warn_key: None, revert: Some("on") }];
    let cases: Vec<(Vec<Item>, &str)> = vec![
        (vec![Item { directions: NO_WARN, ..SAFE }], "high-risk direction without warn_key"),
        (vec![Item { evidence_ref: pcdeck_core::winset::catalog::Evidence { title: "", url: "", checked: "" }, ..SAFE }], "evidence_ref is empty"),
        (vec![Item { evidence_ref: pcdeck_core::winset::catalog::Evidence { url: "https://example.com/x", ..EVIDENCE }, ..SAFE }], "evidence_ref format violation (https Microsoft docs, YYYY-MM-DD)"),
        (vec![Item { key: "Fake.Safe", ..SAFE }], "key format violation ([a-z0-9_.], 1 to 64)"),
        (vec![Item { key: "a_very_long_key_that_goes_well_past_the_sixty_four_character_limit_xyz", ..SAFE }], "key format violation ([a-z0-9_.], 1 to 64)"),
        (vec![SAFE, SAFE], "duplicate key"),
        (vec![Item { compare_id: "s04", ..SAFE }], "compare_id format violation"),
        (vec![RISK, Item { key: "fake.risk2", ..RISK }], "warn_key must be warn.<key> or warn.<key>.<direction>"),
        (vec![Item { actions: MIXED.actions, ..SAFE }], "item scope and action scope differ"),
    ];
    for (items, want) in cases {
        let leaked: &'static [Item] = Box::leak(items.into_boxed_slice());
        let issues = check_catalog(leaked);
        assert!(issues.iter().any(|i| i.what == want), "기대 {want}, 실제 {issues:?}");
        assert!(pcdeck_core::winset::Engine::with_catalog(pcdeck_core::winset::backend_fake::FakeBackend::new(), leaked, 1).is_err(), "엔진은 결함 카탈로그로 만들어지지 않는다");
    }
    static BAD_I: &[Direction] = &[Direction { name: "on", grade: Grade::Risk, risk_reasons: RiskReasons::new(false, true, false), irreversible: false, warn_key: Some("warn.fake.safe"), revert: Some("off") }, Direction { name: "off", grade: Grade::Safe, risk_reasons: RiskReasons::NONE, irreversible: false, warn_key: None, revert: Some("on") }];
    let leaked: &'static [Item] = Box::leak(vec![Item { directions: BAD_I, ..SAFE }].into_boxed_slice());
    assert!(check_catalog(leaked).iter().any(|i| i.what == "irreversible flag and risk reason I disagree"));
    use pcdeck_core::winset::backend::{RegLocation, RegRoot};
    use pcdeck_core::winset::catalog::{Action, Op, RegData, Target};
    static HKLM_USER: &[Action] = &[Action {
        scope: Scope::User,
        target: Target::Registry(RegLocation { root: RegRoot::LocalMachine, path: "Software\\x", name: "y" }),
        ops: &[("on", Op::Set(RegData::Dword(1))), ("off", Op::Delete)],
    }];
    let leaked: &'static [Item] = Box::leak(vec![Item { actions: HKLM_USER, ..SAFE }].into_boxed_slice());
    assert!(check_catalog(leaked).iter().any(|i| i.what == "user-scope action outside HKCU"));
    // R9-T5: 실제 항목 13개(SPEC-R9 §5) — 정적 검사 통과(자세한 검사는 tests/winset_items.rs)
    assert_eq!(pcdeck_core::winset::items::ITEMS.len(), 13);
    assert_eq!(check_catalog(pcdeck_core::winset::items::ITEMS), Vec::new());
}
