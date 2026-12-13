//! R5-T4 스키마 v6 — `devices` 정의 갱신(03 정정 P-9·P-16·P-21·P-27) + `pairing_attempts` (03 §4.3 원문, MASTERPLAN-R5 D-1.2).
//! 시험 DB 는 `%TEMP%\pcdeck-core-tests\` 아래 새 폴더에서만(RG5) — 끝나면 `common::test_dir` 가 정리한다.
//!
//! v6 마이그레이션은 행을 옮기지 않고 열 추가 + 저장된 정의 교체(SQLite "simpler procedure")로 한다(`db::migrate` 머리말).
//! 그래서 이 시험은 그 방법의 채택 조건을 전부 단정한다: 같은 연결·다시 연 연결에서 새 CHECK 가 듣는다 / 원문 CREATE 로 만든
//! DB 와 저장 정의·열 정보가 같다 / integrity·FK 검사 깨끗 / 기기 행과 그 행을 가리키는 자식 행이 그대로 / writable_schema 꺼짐.

mod common;

use pcdeck_core::db::isolation;
use pcdeck_core::db::{Database, migrate, schema};
use rusqlite::Connection;

const PK_SELF: [u8; 32] = [0x11; 32];
const PK_TRUSTED: [u8; 32] = [0x22; 32];
const PK_REVOKED: [u8; 32] = [0x33; 32];
const ID_SELF: &str = "11111111111111111111111111111111";
const ID_TRUSTED: &str = "22222222222222222222222222222222";
const ID_REVOKED: &str = "33333333333333333333333333333333";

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

fn r5(table: &str) -> &'static [&'static str] {
    schema::R5_TABLES.iter().find(|(t, _)| *t == table).unwrap().1
}

/// 원문 CREATE 로 바로 만든 비교용 메모리 DB(시험 폴더 밖 파일 없음).
fn native() -> Connection {
    let c = Connection::open_in_memory().unwrap();
    for (_, stmts) in schema::R5_TABLES {
        for s in stmts.iter() {
            c.execute_batch(s).unwrap();
        }
    }
    c
}

fn stored_sql(c: &Connection, name: &str) -> String {
    c.query_row("SELECT sql FROM sqlite_master WHERE name = ?1", [name], |r| r.get(0)).unwrap()
}

/// `PRAGMA table_xinfo` 전체(열 번호·이름·형식·NOT NULL·기본값·PK·숨김).
fn xinfo(c: &Connection, table: &str) -> Vec<(i64, String, String, i64, Option<String>, i64, i64)> {
    let mut st = c.prepare(&format!("PRAGMA table_xinfo({table})")).unwrap();
    st.query_map([], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?, r.get(4)?, r.get(5)?, r.get(6)?)))
        .unwrap()
        .map(Result::unwrap)
        .collect()
}

fn indexes_of(c: &Connection, table: &str) -> Vec<(String, String)> {
    let mut st = c
        .prepare("SELECT name, sql FROM sqlite_master WHERE type='index' AND tbl_name = ?1 AND sql IS NOT NULL ORDER BY name")
        .unwrap();
    st.query_map([table], |r| Ok((r.get(0)?, r.get(1)?))).unwrap().map(Result::unwrap).collect()
}

/// 새 CHECK 가 이 연결에서 듣는가 — `'pending'`·`'relay'` 는 들어가고 CHECK 밖 값은 거부된다.
fn assert_v6_checks_live(c: &Connection, tag: u8) {
    let pk = [tag; 32];
    let id = format!("{:02x}", tag).repeat(16);
    c.execute(
        "INSERT INTO devices (device_id, display_name, public_key, trust_state, perm_peer_to_me, perm_me_to_peer) \
         VALUES (?1, 'p', ?2, 'pending', 'relay', 'relay')",
        rusqlite::params![id, pk.to_vec()],
    )
    .expect("v6: 'pending'·'relay' 는 CHECK 안");
    let bad_state = c.execute(
        "INSERT INTO devices (device_id, display_name, public_key, trust_state) VALUES ('x1', 'x', x'01', 'bogus')",
        [],
    );
    assert!(bad_state.is_err(), "trust_state CHECK 밖 값은 거부");
    let bad_perm = c.execute(
        "INSERT INTO devices (device_id, display_name, public_key, trust_state, perm_peer_to_me) VALUES ('x2', 'x', x'02', 'trusted', 'admin')",
        [],
    );
    assert!(bad_perm.is_err(), "perm CHECK 밖 값은 거부");
    let out: i64 = c.query_row("SELECT last_msg_counter_out FROM devices WHERE device_id = ?1", [&id], |r| r.get(0)).unwrap();
    assert_eq!(out, 0, "새 열 기본값 0");
}

fn assert_clean(c: &Connection) {
    let ic: String = c.query_row("PRAGMA integrity_check", [], |r| r.get(0)).unwrap();
    assert_eq!(ic, "ok");
    let fk: i64 = c.query_row("SELECT count(*) FROM pragma_foreign_key_check", [], |r| r.get(0)).unwrap();
    assert_eq!(fk, 0, "FK 위반 없음");
    let ws: i64 = c.query_row("PRAGMA writable_schema", [], |r| r.get(0)).unwrap();
    assert_eq!(ws, 0, "writable_schema 는 꺼진 상태로 돌아온다");
}

/// v5(R4 배포본) DB — 기기 3행(자기·신뢰·해제, 옛 카운터 in=500)과 그 행을 가리키는 자식 행(event_log·mode_runs·cleanup_scans).
fn make_v5(name: &str) -> pcdeck_core::home::DataHome {
    let home = common::test_home(name);
    std::fs::create_dir_all(home.root()).unwrap();
    let mut c = Connection::open(home.db_path()).unwrap();
    c.execute_batch("PRAGMA journal_mode = WAL; PRAGMA foreign_keys = ON;").unwrap();
    let tx = c.transaction().unwrap();
    for (_, stmts) in schema::R1_TABLES
        .iter()
        .chain(schema::R2_TABLES.iter())
        .chain(schema::R2B_TABLES.iter())
        .chain(schema::R3_TABLES.iter())
        .chain(schema::R4_TABLES.iter())
    {
        for s in stmts.iter() {
            tx.execute_batch(s).unwrap();
        }
    }
    tx.execute("INSERT INTO schema_meta (id, schema_version, app_version, migrated_at_ms) VALUES (1, 5, '0.1.0-r4', 5)", []).unwrap();
    isolation::write_marker(&tx, 5).unwrap();
    tx.execute(
        "INSERT INTO devices (device_id, display_name, is_self, public_key, key_ref, trust_state) VALUES (?1, '이 PC', 1, ?2, 'file:keys/device.key', 'self')",
        rusqlite::params![ID_SELF, PK_SELF.to_vec()],
    )
    .unwrap();
    tx.execute(
        "INSERT INTO devices (device_id, display_name, public_key, trust_state, perm_peer_to_me, perm_me_to_peer, allow_remote_cleanup, last_msg_counter_in, paired_at_ms) \
         VALUES (?1, 'test-pc', ?2, 'trusted', 'control', 'view', 1, 42, 100)",
        rusqlite::params![ID_TRUSTED, PK_TRUSTED.to_vec()],
    )
    .unwrap();
    tx.execute(
        "INSERT INTO devices (device_id, display_name, public_key, trust_state, perm_peer_to_me, last_msg_counter_in, revoked_at_ms) \
         VALUES (?1, 'old', ?2, 'revoked', 'none', 500, 200)",
        rusqlite::params![ID_REVOKED, PK_REVOKED.to_vec()],
    )
    .unwrap();
    tx.execute(
        "INSERT INTO event_log (ts_ms, level, kind, actor, actor_device_id) VALUES (300, 'info', 'remote_request', 'remote', ?1)",
        [ID_TRUSTED],
    )
    .unwrap();
    tx.execute(
        "INSERT INTO mode_runs (preset_name, trigger_source, requested_by_device_id, state, started_at_ms) VALUES ('x', 'remote', ?1, 'reverted', 1)",
        [ID_TRUSTED],
    )
    .unwrap();
    tx.execute("INSERT INTO cleanup_scans (started_at_ms, scope, requested_by_device_id) VALUES (11, 'rules', ?1)", [ID_REVOKED])
        .unwrap();
    tx.commit().unwrap();
    home
}

type DeviceRow = ((i64, String, String, i64, Vec<u8>, Option<String>, String), (String, String, i64, i64, i64, Option<i64>, Option<i64>));

fn device_rows(c: &Connection) -> Vec<DeviceRow> {
    let mut st = c
        .prepare(
            "SELECT rowid, device_id, display_name, is_self, public_key, key_ref, trust_state, perm_peer_to_me, perm_me_to_peer, \
             allow_remote_cleanup, allow_remote_power, last_msg_counter_in, paired_at_ms, revoked_at_ms FROM devices ORDER BY rowid",
        )
        .unwrap();
    st.query_map([], |r| {
        Ok((
            (r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?, r.get(4)?, r.get(5)?, r.get(6)?),
            (r.get(7)?, r.get(8)?, r.get(9)?, r.get(10)?, r.get(11)?, r.get(12)?, r.get(13)?),
        ))
    })
    .unwrap()
    .map(Result::unwrap)
    .collect()
}

#[test]
fn upgrading_v5_copies_first_keeps_rows_and_children_and_matches_native_definition() {
    assert_eq!(migrate::SCHEMA_VERSION, 7);
    let home = make_v5("v5-to-v6");
    let before = {
        let c = Connection::open(home.db_path()).unwrap();
        device_rows(&c)
    };
    assert_eq!(before.len(), 3);

    let db = Database::open(&home, "0.1.0-r5-test", 6_666).unwrap();
    let r = db.report().clone();
    assert_eq!((r.from_version, r.to_version, r.created), (5, 7, false));
    let copy_path = r.backup.expect("v5 → v6 는 사본을 먼저 만든다");
    assert!(copy_path.starts_with(home.backup_dir()));
    let copy_name = copy_path.file_name().unwrap().to_string_lossy().into_owned();
    assert!(copy_name.starts_with("pcdeck-v5-before-v7-6666"), "{copy_name}");
    println!("롤백 경로(v5 사본): {copy_name}");

    // 사본 = v5 그대로(롤백 경로): 옛 정의·새 열 없음·pairing_attempts 없음·행 3개
    {
        let copy = Connection::open(&copy_path).unwrap();
        let v: i64 = copy.query_row("SELECT schema_version FROM schema_meta", [], |r| r.get(0)).unwrap();
        assert_eq!(v, 5);
        assert_eq!(format!("{};", stored_sql(&copy, "devices")), schema::R1_TABLES.iter().find(|(t, _)| *t == "devices").unwrap().1[0]);
        let pa: i64 = copy.query_row("SELECT count(*) FROM sqlite_master WHERE name = 'pairing_attempts'", [], |r| r.get(0)).unwrap();
        assert_eq!(pa, 0);
        assert_eq!(device_rows(&copy), before, "사본만으로 v5 상태를 되살릴 수 있다");
    }

    let c = db.conn();
    // 같은 연결(마이그레이션한 그 핸들)에서 새 CHECK 가 듣는다 — 메모리 스키마가 낡지 않았다
    assert_v6_checks_live(c, 0x44);
    assert_clean(c);

    // 저장된 정의 = 03 원문 = 원문 CREATE 로 만든 DB
    let d = doc(); // 공개 소스 트리에서는 None — 03 원문 대조만 건너뛰고 나머지 단언은 그대로 돈다
    let nat = native();
    for table in ["devices", "pairing_attempts"] {
        let stored = stored_sql(c, table);
        if let Some(d) = &d {
            assert_eq!(format!("{stored};"), doc_create(d, table), "{table}: 저장 정의가 03 원문과 다름");
        }
        assert_eq!(stored, stored_sql(&nat, table), "{table}: 원문 CREATE 로 만든 DB 와 저장 정의가 다름");
        assert_eq!(xinfo(c, table), xinfo(&nat, table), "{table}: 열 정보가 원문 CREATE 와 다름");
        assert_eq!(indexes_of(c, table), indexes_of(&nat, table), "{table}: 색인");
    }
    assert_eq!(indexes_of(c, "devices").len(), 2, "devices 색인 2개 그대로");

    // 행·rowid·값 그대로, 새 열 = 0, 자식 행이 가리키는 기기 그대로
    let after: Vec<DeviceRow> = device_rows(c).into_iter().filter(|r| r.0.1 != "44".repeat(16)).collect();
    assert_eq!(after, before, "기기 행 rowid·값 보존");
    let outs: Vec<i64> = {
        let mut st = c.prepare("SELECT last_msg_counter_out FROM devices ORDER BY rowid").unwrap();
        st.query_map([], |r| r.get(0)).unwrap().map(Result::unwrap).collect()
    };
    assert!(outs.iter().all(|v| *v == 0));
    let ev: String = c.query_row("SELECT actor_device_id FROM event_log WHERE kind = 'remote_request'", [], |r| r.get(0)).unwrap();
    assert_eq!(ev, ID_TRUSTED);
    let fk_child_delete = c.execute("DELETE FROM devices WHERE device_id = ?1", [ID_TRUSTED]);
    assert!(fk_child_delete.is_err(), "자식 행이 가리키는 기기는 여전히 FK 로 보호된다(관계 유지)");

    let v: i64 = c.query_row("SELECT schema_version FROM schema_meta", [], |r| r.get(0)).unwrap();
    assert_eq!(v, 7);
    drop(db);

    // 다시 열기: 아무것도 안 하고, 새 연결에서도 CHECK 가 듣는다
    let again = Database::open(&home, "0.1.0-r5-test", 9_999).unwrap();
    assert_eq!((again.report().from_version, again.report().backup.is_none()), (7, true), "다시 열면 아무것도 안 함");
    assert_v6_checks_live(again.conn(), 0x55);
    assert_clean(again.conn());
}

/// 새 설치(0 → 6): v1 이 옛 정의로 만들고 v6 가 바꾼다 — 결과는 원문 CREATE 와 같다.
#[test]
fn fresh_install_reaches_v6_with_native_definition() {
    let db = common::open_test_db("v6-fresh");
    let r = db.report();
    assert_eq!((r.from_version, r.to_version, r.created), (0, 7, true));
    let c = db.conn();
    let nat = native();
    for table in ["devices", "pairing_attempts"] {
        assert_eq!(stored_sql(c, table), stored_sql(&nat, table), "{table}");
        assert_eq!(xinfo(c, table), xinfo(&nat, table), "{table}");
    }
    let rows: i64 = c.query_row("SELECT count(*) FROM devices", [], |r| r.get(0)).unwrap();
    assert_eq!(rows, 0, "새 설치는 기기 행 0(자기 행은 '내 기기' 를 처음 쓸 때 — PAIRING-SPEC §3.1 P-1)");
    assert_v6_checks_live(c, 0x66);
    assert_clean(c);
    assert_eq!(r5("devices").len(), 3);
}

/// `pairing_attempts` CHECK·FK 가 동작한다.
#[test]
fn pairing_attempts_checks() {
    let db = common::open_test_db("v6-pairing-attempts");
    let c = db.conn();
    c.execute("INSERT INTO pairing_attempts (role, started_at_ms, expires_at_ms) VALUES ('host', 1, 120001)", []).unwrap();
    assert!(c.execute("INSERT INTO pairing_attempts (role, started_at_ms, expires_at_ms) VALUES ('guest', 1, 2)", []).is_err());
    assert!(
        c.execute("INSERT INTO pairing_attempts (role, started_at_ms, expires_at_ms, result) VALUES ('host', 1, 2, 'maybe')", [])
            .is_err()
    );
    assert!(
        c.execute("INSERT INTO pairing_attempts (role, started_at_ms, expires_at_ms, device_id) VALUES ('host', 1, 2, 'nope')", [])
            .is_err(),
        "없는 기기를 가리키면 FK 거부"
    );
    let result: String = c.query_row("SELECT result FROM pairing_attempts", [], |r| r.get(0)).unwrap();
    assert_eq!(result, "pending");
}
