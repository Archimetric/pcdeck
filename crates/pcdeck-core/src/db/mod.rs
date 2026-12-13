//! 로컬 SQLite (03 §4.1 — 1파일, WAL, **코어 프로세스만 쓴다**).
//!
//! WAL 판단(03 §4.1 이 WAL 로 정함 — 그대로 따른다, 근거):
//! - 수집기(쓰기)와 IF-09 응답(읽기)이 같은 코어 안의 다른 스레드에서 돌 때 읽기가 쓰기를
//!   기다리지 않는다. 화면 프로세스는 DB 를 열지 않으므로 다중 프로세스 공유 메모리 문제는 없다.
//! - `synchronous=NORMAL` 과 함께 쓰면 커밋마다 fsync 하지 않아 60초 표본 기록의 디스크 쓰기가
//!   줄어든다. 대가: 전원이 갑자기 꺼지면 마지막 몇 커밋(표본 몇 줄)을 잃을 수 있다 — DB 가
//!   깨지지는 않는다. 사용자 데이터가 아니라 측정 기록이므로 받아들인다.
//! - WAL 은 네트워크 드라이브에서 동작하지 않는다 — 데이터 폴더는 `%LOCALAPPDATA%` 라 해당 없음.
//! - `-wal`·`-shm` 파일이 옆에 생긴다. 사본은 `VACUUM INTO` 로 만들어 이 두 파일과 무관하다.
//!
//! 열기 순서: 경로 잠금(시험이면 운영 경로 거부) → 폴더 생성 → 연결·PRAGMA → 시험 표식 검사 →
//! (필요하면 사본) → 마이그레이션(+새 시험 DB 면 같은 트랜잭션에서 표식).

pub mod isolation;
pub mod migrate;
pub mod retention;
pub mod samples;
pub mod schema;

use crate::home::{DataHome, HomeError, RunMode};
use migrate::{SCHEMA_VERSION, SchemaState};
use rusqlite::{Connection, OpenFlags};
use std::fmt;
use std::path::PathBuf;
use std::time::Duration;

/// 마이그레이션 결과 (열 때 무엇이 일어났는지).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct OpenReport {
    pub from_version: i64,
    pub to_version: i64,
    /// 마이그레이션 전에 만든 사본 (기존 DB 를 올렸을 때만).
    pub backup: Option<PathBuf>,
    pub created: bool,
}

pub struct Database {
    conn: Connection,
    home: DataHome,
    report: OpenReport,
}

impl Database {
    /// 데이터 폴더의 `pcdeck.db` 를 연다(없으면 만든다).
    pub fn open(home: &DataHome, app_version: &str, now_ms: i64) -> Result<Database, DbError> {
        let path = home.db_path();
        home.guard_path(home.root())?;
        home.guard_path(&path)?;
        std::fs::create_dir_all(home.root()).map_err(|e| DbError::Io(e.kind()))?;

        let flags = OpenFlags::SQLITE_OPEN_READ_WRITE
            | OpenFlags::SQLITE_OPEN_CREATE
            | OpenFlags::SQLITE_OPEN_NO_MUTEX;
        let mut conn = Connection::open_with_flags(&path, flags)?;
        configure(&conn)?;

        let state = migrate::schema_state(&conn)?;
        let from = match state {
            SchemaState::Empty => 0,
            SchemaState::Version(v) => v,
            SchemaState::Foreign => return Err(DbError::ForeignDatabase),
            SchemaState::MetaMissingRow => return Err(DbError::CorruptMeta),
        };
        if from > SCHEMA_VERSION {
            return Err(DbError::NewerSchema { found: from, supported: SCHEMA_VERSION });
        }

        let marked = isolation::has_marker(&conn)?;
        match home.mode() {
            RunMode::Production if marked => return Err(DbError::TestDbInProduction),
            RunMode::Test if from > 0 && !marked => return Err(DbError::UnmarkedDbInTestMode),
            _ => {}
        }

        let mut backup = None;
        if from >= 1 && from < SCHEMA_VERSION {
            let dir = home.backup_dir();
            let target = migrate::backup_path(&dir, from, SCHEMA_VERSION, now_ms);
            home.guard_path(&target)?;
            std::fs::create_dir_all(&dir).map_err(|e| DbError::Io(e.kind()))?;
            migrate::copy_database(&conn, &target).map_err(DbError::BackupFailed)?;
            backup = Some(target);
        }

        let mut to = from;
        if from < SCHEMA_VERSION {
            let tx = conn.transaction()?;
            to = migrate::apply_pending(&tx, from, app_version, now_ms)?;
            if from == 0 && home.mode() == RunMode::Test {
                isolation::write_marker(&tx, now_ms)?;
            }
            tx.commit()?;
        }

        Ok(Database {
            conn,
            home: home.clone(),
            report: OpenReport { from_version: from, to_version: to, backup, created: from == 0 },
        })
    }

    pub fn conn(&self) -> &Connection {
        &self.conn
    }

    pub fn conn_mut(&mut self) -> &mut Connection {
        &mut self.conn
    }

    pub fn home(&self) -> &DataHome {
        &self.home
    }

    pub fn report(&self) -> &OpenReport {
        &self.report
    }
}

fn configure(conn: &Connection) -> Result<(), DbError> {
    let mode: String = conn.query_row("PRAGMA journal_mode = WAL", [], |r| r.get(0))?;
    if !mode.eq_ignore_ascii_case("wal") {
        return Err(DbError::WalUnavailable);
    }
    conn.execute_batch("PRAGMA synchronous = NORMAL; PRAGMA foreign_keys = ON;")?;
    conn.busy_timeout(Duration::from_secs(2))?;
    Ok(())
}

#[derive(Debug)]
pub enum DbError {
    Home(HomeError),
    Io(std::io::ErrorKind),
    Sqlite(rusqlite::Error),
    BackupFailed(rusqlite::Error),
    NewerSchema { found: i64, supported: i64 },
    ForeignDatabase,
    CorruptMeta,
    TestDbInProduction,
    UnmarkedDbInTestMode,
    WalUnavailable,
}

impl fmt::Display for DbError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            DbError::Home(e) => write!(f, "{e}"),
            // 시작 실패·진단 문구(콘솔·로그로만 나간다 — 영어, SPEC-R13 D-11)
            DbError::Io(kind) => write!(f, "could not create the data folder ({kind:?})"),
            DbError::Sqlite(e) => write!(f, "DB error: {e}"),
            DbError::BackupFailed(e) => write!(
                f,
                "could not make a copy before the migration, so the upgrade stopped (the DB is unchanged): {e}"
            ),
            DbError::NewerSchema { found, supported } => write!(
                f,
                "this DB was made by a newer pcdeck (schema {found}, this app supports up to {supported}). \
                 Install the latest pcdeck."
            ),
            DbError::ForeignDatabase => f.write_str(
                "this file is not a pcdeck DB (no schema_meta). Move the file away and start again.",
            ),
            DbError::CorruptMeta => f.write_str("schema_meta has no version row (corrupt)."),
            DbError::TestDbInProduction => f.write_str(
                "[start refused] tried to open a DB with a test marker in production mode (03 §8.2 #2). \
                 To fix: for a test, run with --test-mode and PCDECK_HOME.",
            ),
            DbError::UnmarkedDbInTestMode => f.write_str(
                "[test failed] test mode tried to open an existing DB without a test marker (it may be a copy of the real DB). \
                 To fix: point PCDECK_HOME at a new empty temporary folder.",
            ),
            DbError::WalUnavailable => f.write_str("could not turn on WAL mode."),
        }
    }
}

impl std::error::Error for DbError {}

impl From<rusqlite::Error> for DbError {
    fn from(e: rusqlite::Error) -> Self {
        DbError::Sqlite(e)
    }
}

impl From<HomeError> for DbError {
    fn from(e: HomeError) -> Self {
        DbError::Home(e)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn temp_root(name: &str) -> PathBuf {
        // 이 시험 묶음이 끝날 때 정리된다(R-018, `tests/common/test_dir.rs`) — 만들기 전에 등록한다
        let dir = crate::test_dir::fresh_path("pcdeck-core-unit", name);
        crate::test_dir::own(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    #[test]
    fn production_mode_refuses_test_marked_db() {
        let root = temp_root("prod-refuse");
        let test_home = DataHome::resolve(
            RunMode::Test,
            &crate::home::MapEnv::default().with("PCDECK_HOME", root.as_os_str()),
            crate::home::ProtectedRoots {
                production: std::env::temp_dir().join("pcdeck-core-unit-fake-prod"),
                others: Vec::new(),
                broad: Vec::new(),
            },
        )
        .unwrap();
        drop(Database::open(&test_home, "0.0.0-test", 1).unwrap());

        let prod = DataHome::production_at_for_unit_test(root);
        match Database::open(&prod, "0.0.0-test", 2) {
            Err(DbError::TestDbInProduction) => {}
            other => panic!("expected TestDbInProduction, got {:?}", other.map(|d| d.report().clone())),
        }
    }
}
