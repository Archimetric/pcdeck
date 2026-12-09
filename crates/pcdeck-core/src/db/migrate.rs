//! 마이그레이션 버전 표와 실행 (03 §4.1 "schema_meta.schema_version 으로 관리",
//! 05-roadmap §5.1 "앞으로만 가되, 마이그레이션 전 DB 파일 사본을 남긴다").
//!
//! 규칙
//! - 버전은 앞으로만 간다. DB 가 이 앱보다 새 버전이면 열지 않는다(`NewerSchema`).
//! - 이미 스키마가 있는 DB(버전 ≥ 1)를 올리기 전에 반드시 사본을 만든다. 사본을 못 만들면
//!   마이그레이션하지 않는다. 사본은 `VACUUM INTO` 로 만든다 — WAL 에 남은 변경까지 담긴
//!   일관된 한 파일이 생긴다(공식 문서: 대상 파일이 없거나 비어 있어야 한다 → 이름에 시각을 넣는다).
//! - 모든 단계는 한 트랜잭션 안에서 실행하고 `schema_meta` 를 같은 트랜잭션에서 갱신한다.
//! - 사본은 지우지 않는다(되돌릴 수 있는 정리 원칙). 되돌리는 법은 README "DB 롤백".

use super::schema::{R1_TABLES, R2_TABLES, R2B_TABLES, R3_TABLES, R4_TABLES, R5_TABLES, R9_REDEFINED_TABLES, R9_TABLES};
use rusqlite::{Connection, OptionalExtension, Transaction, params};
use std::path::{Path, PathBuf};

/// 이 앱이 아는 최신 스키마 버전.
pub const SCHEMA_VERSION: i64 = 7;

pub struct Migration {
    pub version: i64,
    pub description: &'static str,
    pub apply: fn(&Transaction<'_>) -> rusqlite::Result<()>,
}

/// 버전 표. 새 버전은 끝에 더하고, 이미 배포한 단계는 고치지 않는다.
pub const MIGRATIONS: &[Migration] = &[
    Migration {
        version: 1,
        description: "R1: schema_meta·settings·resource_samples·process_snapshots·alerts·app_self_samples·event_log + foreign key parents (devices·mode_presets·mode_runs)",
        apply: v1_r1_tables,
    },
    Migration {
        version: 2,
        description: "R2: work mode engine — mode_preset_items·mode_run_actions (+ idx_mode_run_actions_run)",
        apply: v2_r2_tables,
    },
    Migration {
        version: 3,
        description: "R2b: widgets — widget_notes·widget_timers (03 §4.3 verbatim, no index)",
        apply: v3_r2b_tables,
    },
    Migration {
        version: 4,
        description: "R3: storage·quarantine·cloud — cleanup_rules·cleanup_scans·cleanup_items(+idx_cleanup_items_scan)·quarantine_ledger·cloud_roots·cloud_actions (03 §4.3 verbatim)",
        apply: v4_r3_tables,
    },
    Migration {
        version: 5,
        description: "R4: Claude status chip — claude_sessions·claude_events(+idx_claude_events_session) (03 §4.3 verbatim)",
        apply: v5_r4_tables,
    },
    Migration {
        version: 6,
        description: "R5: my devices — devices rebuilt (P-9 column·P-16 comment·P-21 'relay'·P-27 'pending', rows and indexes kept) + pairing_attempts (03 §4.3 verbatim)",
        apply: v6_r5_tables,
    },
    Migration {
        version: 7,
        description: "R9: cleanup_rules·cleanup_items definitions updated (3 v1.2 columns·CHECK, rows and indexes kept) + Windows setting change log — change_batches(+idx_change_batches_started)·setting_changes(+idx_setting_changes_batch·idx_setting_changes_state) (03 §4.3 v1.2 verbatim)",
        apply: v7_r9_tables,
    },
];

fn create_all(tx: &Transaction<'_>, tables: &[(&str, &[&str])]) -> rusqlite::Result<()> {
    for (_, statements) in tables {
        for sql in statements.iter() {
            tx.execute_batch(sql)?;
        }
    }
    Ok(())
}

fn v1_r1_tables(tx: &Transaction<'_>) -> rusqlite::Result<()> {
    create_all(tx, R1_TABLES)
}

fn v2_r2_tables(tx: &Transaction<'_>) -> rusqlite::Result<()> {
    create_all(tx, R2_TABLES)
}

fn v3_r2b_tables(tx: &Transaction<'_>) -> rusqlite::Result<()> {
    create_all(tx, R2B_TABLES)
}

/// v4 = 03 §4.3 의 R3 테이블 6개를 원문 그대로. 컬럼 추가·CHECK 변경 없음(MASTERPLAN-R3 D-14). 순환 외래 키
/// (`cleanup_items.ledger_id` ↔ `quarantine_ledger.item_id`)는 SQLite 가 DML 때 검사하므로 만드는 순서와 무관하다.
fn v4_r3_tables(tx: &Transaction<'_>) -> rusqlite::Result<()> {
    create_all(tx, R3_TABLES)
}

/// v5 = 03 §4.3 의 Claude 테이블 2개 + 색인 1개를 원문 그대로(MASTERPLAN-R4 D-9 — R3 가 v4 를 먼저 써서 v5, §10 C-5).
/// `claude_events.session_pk` → `claude_sessions(id)` 이므로 세션 테이블을 먼저 만든다.
fn v5_r4_tables(tx: &Transaction<'_>) -> rusqlite::Result<()> {
    create_all(tx, R4_TABLES)
}

/// v6 = `devices` 정의를 03 의 새 원문으로 바꾸고 `pairing_attempts` 를 더한다(MASTERPLAN-R5 D-1.2).
///
/// 바뀌는 것: 열 1개 추가(`last_msg_counter_out`, P-9), `trust_state`·`perm_*` 의 CHECK **넓힘**(`'pending'`·`'relay'` 추가 —
/// 옛 값 집합은 새 집합의 부분집합, P-21·P-27), 주석(P-16). 행은 옮기지 않는다 — 디스크의 행 모양은 열 추가 말고는 그대로다.
///
/// 방법(SQLite 공식 문서 `lang_altertable.html` 대조 2026-11-18):
/// 1. `ALTER TABLE devices ADD COLUMN last_msg_counter_out INTEGER NOT NULL DEFAULT 0` — §4 "The new column is always appended
///    to the end … No changes are made to table content for … column addition without constraints".
/// 2. CHECK 넓힘·주석은 §8 끝의 "simpler procedure"(원문: "appropriate for removing CHECK or FOREIGN KEY or NOT NULL constraints,
///    or adding, removing, or changing default values on a column" — "changes that do not affect the on-disk content in any
///    way")를 문서 순서 그대로 쓴다: `PRAGMA schema_version` 읽기 → `writable_schema=ON` → `sqlite_master` 의 `devices` 행
///    `sql` 을 03 원문으로 UPDATE → `schema_version` +1 → `writable_schema=OFF` → `integrity_check`. 넓힘은 "제거" 와 같은
///    부류다(기존 행이 모두 새 제약을 만족하고 디스크 내용이 바뀌지 않음). 열 목록·순서·형식·기본값은 1 이 만든 것과 같다.
///
/// 테이블을 새로 만들어 행을 옮기는 일반 절차(§8 앞부분)는 쓰지 않았다: 옛 테이블을 없애는 SQL 이 개발 규칙의 파괴 명령 게이트
/// (개발 규칙 §12, 제품 소유자 결재 전속)에 걸리고, 이 함수는 FK 가 켜진 트랜잭션 안에서 불려 그 절차의 1단계(FK 끄기)도 할 수 없다.
/// 위험: 문서 경고대로 UPDATE 문에 오류가 있으면 DB 가 깨진다 — 그래서 넣는 글자는 시험이 원문 CREATE 로 만든 DB 와
/// `sqlite_master.sql`·`table_xinfo` 가 같음을 확인한 상수 하나뿐이고, 직전에 v5 사본(`VACUUM INTO`)이 있으며, 끝에
/// `integrity_check` 가 `ok` 가 아니면 오류로 돌려 트랜잭션 전체가 롤백된다.
fn v6_r5_tables(tx: &Transaction<'_>) -> rusqlite::Result<()> {
    let devices_sql = r5_statement("devices", 0)?;
    tx.execute_batch("ALTER TABLE devices ADD COLUMN last_msg_counter_out INTEGER NOT NULL DEFAULT 0;")?;
    let schema_version: i64 = tx.query_row("PRAGMA schema_version", [], |r| r.get(0))?;
    tx.execute_batch("PRAGMA writable_schema = ON;")?;
    // writable_schema 는 연결 플래그라 롤백으로 꺼지지 않는다 — 결과와 관계없이 끈다.
    let edited = (|| -> rusqlite::Result<()> {
        let stored = devices_sql.strip_suffix(';').unwrap_or(devices_sql);
        let n = tx.execute(
            "UPDATE sqlite_master SET sql = ?1 WHERE type = 'table' AND name = 'devices'",
            params![stored],
        )?;
        if n != 1 {
            return Err(rusqlite::Error::StatementChangedRows(n));
        }
        tx.execute_batch(&format!("PRAGMA schema_version = {};", schema_version + 1))?;
        Ok(())
    })();
    let off = tx.execute_batch("PRAGMA writable_schema = OFF;");
    edited?;
    off?;
    for (_, statements) in R5_TABLES.iter().filter(|(t, _)| *t != "devices") {
        for sql in statements.iter() {
            tx.execute_batch(sql)?;
        }
    }
    let check: String = tx.query_row("PRAGMA integrity_check", [], |r| r.get(0))?;
    if check != "ok" {
        return Err(rusqlite::Error::SqliteFailure(
            rusqlite::ffi::Error::new(rusqlite::ffi::SQLITE_CORRUPT),
            Some("integrity_check failed after the v6 migration".to_owned()),
        ));
    }
    Ok(())
}

/// v7 = (가) `cleanup_rules`·`cleanup_items` 정의를 03 §4.3 v1.2 원문으로 바꾸고(R9-T1b) (나) v1.2 변경 기록 테이블 2개 + 색인 3개를
/// 원문 그대로 만든다(SPEC-R9 §1).
///
/// (가) 바뀌는 것 — 열 3개 추가(`cleanup_rules.scope`·`grade`, `cleanup_items.risk_confirmed`, 모두 NOT NULL + 기본값, 기존 열 뒤),
/// CHECK 넓힘(`kind` 에 `irreversible_delete`, `proposed_action` 에 `delete_irreversible`), 새 표 CHECK 4개(새 값에만 걸리는 조건 —
/// 기존 행은 새 값을 가질 수 없어 늘 만족), 주석. 방법은 v6 `devices` 와 같다([`v6_r5_tables`] 머리말, SQLite `lang_altertable.html`):
/// 1. `ALTER TABLE … ADD COLUMN`(디스크의 행은 그대로, 새 칸은 기본값으로 읽힘)
/// 2. 새 CHECK 를 어기는 기존 행 수를 세어 0 이 아니면 오류(트랜잭션 전체 롤백) — "simpler procedure" 의 조건(기존 행이 새 제약을
///    만족하고 디스크 내용이 바뀌지 않음)을 실행 때 확인한다
/// 3. `writable_schema` 로 두 테이블의 저장 정의를 03 원문으로 교체 → `schema_version` +1
/// 4. 끝에 `integrity_check`(CHECK·NOT NULL 도 검사)와 `foreign_key_check` 가 깨끗하지 않으면 오류
///
/// 표를 새로 만들어 행을 옮기는 일반 절차는 쓰지 않았다(v6 와 같은 이유): 옛 표를 없애는 SQL 이 파괴 명령 게이트(개발 규칙 §12)에 걸리고,
/// FK 가 켜진 트랜잭션 안이라 그 절차의 1단계(FK 끄기)를 할 수 없다. 색인(`idx_cleanup_items_scan`)과 외래 키 관계·행 id 는 그대로다.
fn v7_r9_tables(tx: &Transaction<'_>) -> rusqlite::Result<()> {
    tx.execute_batch(
        "ALTER TABLE cleanup_rules ADD COLUMN scope TEXT NOT NULL DEFAULT 'user';\n\
         ALTER TABLE cleanup_rules ADD COLUMN grade TEXT NOT NULL DEFAULT 'safe';\n\
         ALTER TABLE cleanup_items ADD COLUMN risk_confirmed INTEGER NOT NULL DEFAULT 0;",
    )?;
    // 2. 새 정의의 CHECK 를 어기는 기존 행(있으면 정의를 바꾸지 않는다)
    let violations: i64 = tx.query_row(
        "SELECT (SELECT count(*) FROM cleanup_rules WHERE \
           kind NOT IN ('regenerable_delete', 'quarantine_move', 'info_only', 'irreversible_delete') \
           OR scope NOT IN ('user', 'machine') OR grade NOT IN ('safe', 'caution', 'risk') \
           OR NOT (builtin = 1 OR kind <> 'irreversible_delete') OR NOT (kind <> 'irreversible_delete' OR grade = 'risk')) \
         + (SELECT count(*) FROM cleanup_items WHERE \
           proposed_action NOT IN ('delete_regenerable', 'quarantine', 'online_only', 'info_only', 'delete_irreversible') \
           OR risk_confirmed NOT IN (0, 1) \
           OR NOT (proposed_action <> 'delete_irreversible' OR executed_action IS NULL OR risk_confirmed = 1) \
           OR NOT (proposed_action <> 'delete_irreversible' OR recommended = 0))",
        [],
        |r| r.get(0),
    )?;
    if violations != 0 {
        return Err(rusqlite::Error::SqliteFailure(
            rusqlite::ffi::Error::new(rusqlite::ffi::SQLITE_CONSTRAINT),
            Some("v7: existing cleanup rows violate the new CHECK".to_owned()),
        ));
    }
    // 3. 저장 정의 교체
    let mut defs = Vec::new();
    for table in ["cleanup_rules", "cleanup_items"] {
        let sql = R9_REDEFINED_TABLES
            .iter()
            .find(|(t, _)| *t == table)
            .and_then(|(_, s)| s.first().copied())
            .ok_or(rusqlite::Error::InvalidQuery)?;
        defs.push((table, sql.strip_suffix(';').unwrap_or(sql)));
    }
    let schema_version: i64 = tx.query_row("PRAGMA schema_version", [], |r| r.get(0))?;
    tx.execute_batch("PRAGMA writable_schema = ON;")?;
    // writable_schema 는 연결 플래그라 롤백으로 꺼지지 않는다 — 결과와 관계없이 끈다.
    let edited = (|| -> rusqlite::Result<()> {
        for (table, sql) in &defs {
            let n = tx.execute("UPDATE sqlite_master SET sql = ?1 WHERE type = 'table' AND name = ?2", params![sql, table])?;
            if n != 1 {
                return Err(rusqlite::Error::StatementChangedRows(n));
            }
        }
        tx.execute_batch(&format!("PRAGMA schema_version = {};", schema_version + 1))?;
        Ok(())
    })();
    let off = tx.execute_batch("PRAGMA writable_schema = OFF;");
    edited?;
    off?;
    // (나) 새 테이블
    create_all(tx, R9_TABLES)?;
    // 4. 검사
    let check: String = tx.query_row("PRAGMA integrity_check", [], |r| r.get(0))?;
    let fk: i64 = tx.query_row("SELECT count(*) FROM pragma_foreign_key_check", [], |r| r.get(0))?;
    if check != "ok" || fk != 0 {
        return Err(rusqlite::Error::SqliteFailure(
            rusqlite::ffi::Error::new(rusqlite::ffi::SQLITE_CORRUPT),
            Some("integrity_check·foreign_key_check failed after the v7 migration".to_owned()),
        ));
    }
    Ok(())
}

/// `R5_TABLES` 에서 (테이블, 몇 번째 문) 원문.
fn r5_statement(table: &str, index: usize) -> rusqlite::Result<&'static str> {
    R5_TABLES
        .iter()
        .find(|(t, _)| *t == table)
        .and_then(|(_, s)| s.get(index).copied())
        .ok_or(rusqlite::Error::InvalidQuery)
}

/// DB 의 현재 상태.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SchemaState {
    /// 테이블이 하나도 없다(새 파일).
    Empty,
    Version(i64),
    /// `schema_meta` 없이 다른 테이블이 있다 — pcdeck DB 가 아니다.
    Foreign,
    /// `schema_meta` 는 있는데 행이 없다.
    MetaMissingRow,
}

pub fn schema_state(conn: &Connection) -> rusqlite::Result<SchemaState> {
    let table_count: i64 = conn.query_row(
        "SELECT count(*) FROM sqlite_master WHERE type = 'table' AND name NOT LIKE 'sqlite_%'",
        [],
        |r| r.get(0),
    )?;
    if table_count == 0 {
        return Ok(SchemaState::Empty);
    }
    let has_meta: i64 = conn.query_row(
        "SELECT count(*) FROM sqlite_master WHERE type = 'table' AND name = 'schema_meta'",
        [],
        |r| r.get(0),
    )?;
    if has_meta == 0 {
        return Ok(SchemaState::Foreign);
    }
    let version: Option<i64> = conn
        .query_row("SELECT schema_version FROM schema_meta WHERE id = 1", [], |r| r.get(0))
        .optional()?;
    Ok(version.map_or(SchemaState::MetaMissingRow, SchemaState::Version))
}

/// 마이그레이션 전 사본 파일 이름.
pub fn backup_path(dir: &Path, from: i64, to: i64, now_ms: i64) -> PathBuf {
    dir.join(format!("pcdeck-v{from}-before-v{to}-{now_ms}.db"))
}

/// `VACUUM INTO` 로 일관된 사본을 만든다. 대상 파일이 이미 있으면 SQLite 가 실패한다.
pub fn copy_database(conn: &Connection, target: &Path) -> rusqlite::Result<()> {
    let target_text = target.to_string_lossy().into_owned();
    conn.execute("VACUUM INTO ?1", params![target_text])?;
    Ok(())
}

/// `from` 보다 큰 단계를 순서대로 적용하고 `schema_meta` 를 갱신한다(호출자가 커밋).
pub fn apply_pending(
    tx: &Transaction<'_>,
    from: i64,
    app_version: &str,
    now_ms: i64,
) -> rusqlite::Result<i64> {
    let mut reached = from;
    for m in MIGRATIONS.iter().filter(|m| m.version > from) {
        (m.apply)(tx)?;
        reached = m.version;
    }
    tx.execute(
        "INSERT INTO schema_meta (id, schema_version, app_version, migrated_at_ms) VALUES (1, ?1, ?2, ?3) \
         ON CONFLICT(id) DO UPDATE SET schema_version = excluded.schema_version, \
         app_version = excluded.app_version, migrated_at_ms = excluded.migrated_at_ms",
        params![reached, app_version, now_ms],
    )?;
    Ok(reached)
}
