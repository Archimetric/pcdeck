//! 데이터 폴더 위치와 시험 격리 (03 §4.1 저장소, §8.2 #1~2).
//!
//! - 운영: `%LOCALAPPDATA%\pcdeck` — 환경 변수가 아니라 OS 알려진 폴더로 구한다.
//! - 시험: `PCDECK_HOME` 이 **반드시** 있어야 하고 절대 경로여야 한다. 운영 폴더·`%APPDATA%\pcdeck`·
//!   `~/.claude` 와 겹치면(같음·안쪽·조상) 거부하고, 사용자 프로필 폴더는 같거나 그 상위면 거부한다
//!   (`%TEMP%` 가 프로필 안에 있으므로 안쪽은 허용). 거부 문구에는 해제 방법이 있다
//!   (차단 래치 플레이북 — 막는 상태에는 나가는 길을 같이 둔다).
//! - 운영 모드인데 `PCDECK_HOME` 이 있으면 거부한다: 어느 쪽인지 모호한 실행을 막는다.
//!
//! 이 모듈은 폴더를 **만들지 않는다**. 만드는 것은 검사를 통과한 뒤 `db::Database::open` 이다.

mod known_folder;
pub mod path_norm;

pub use known_folder::{KnownFolder, known_folder_path};

use std::collections::BTreeMap;
use std::ffi::OsString;
use std::fmt;
use std::path::{Path, PathBuf};

/// 시험 데이터 폴더 환경 변수.
pub const ENV_HOME: &str = "PCDECK_HOME";
/// `1` 이면 시험 모드 (명령줄 `--test-mode` 와 같음).
pub const ENV_TEST_MODE: &str = "PCDECK_TEST_MODE";
pub const ARG_TEST_MODE: &str = "--test-mode";
/// 운영 데이터 폴더 이름 (`%LOCALAPPDATA%` 아래).
pub const APP_DIR_NAME: &str = "pcdeck";
pub const DB_FILE_NAME: &str = "pcdeck.db";
pub const BACKUP_DIR_NAME: &str = "backups";
/// 도구 보관 폴더(R12-T2 — 지운 예약 작업 정의 원문 `tools-vault\tasks\<sha256>.xml`, SPEC-R12 불변식 4). 진단·요약 내보내기 밖(M-7 ③).
pub const TOOLS_VAULT_DIR_NAME: &str = "tools-vault";
pub const TASKS_VAULT_SUBDIR: &str = "tasks";

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum RunMode {
    Production,
    Test,
}

impl RunMode {
    /// 명령줄 `--test-mode` 또는 `PCDECK_TEST_MODE=1` 이면 시험 모드.
    pub fn detect<I, S>(args: I, env: &dyn EnvSource) -> RunMode
    where
        I: IntoIterator<Item = S>,
        S: AsRef<str>,
    {
        let by_arg = args.into_iter().any(|a| a.as_ref() == ARG_TEST_MODE);
        let by_env = env.get(ENV_TEST_MODE).is_some_and(|v| v == "1");
        if by_arg || by_env { RunMode::Test } else { RunMode::Production }
    }
}

/// 환경 변수 읽기 (시험에서 가짜로 바꿔 끼운다).
pub trait EnvSource {
    fn get(&self, name: &str) -> Option<OsString>;
}

/// 실제 프로세스 환경.
pub struct ProcessEnv;

impl EnvSource for ProcessEnv {
    fn get(&self, name: &str) -> Option<OsString> {
        std::env::var_os(name)
    }
}

/// 시험용 고정 환경.
#[derive(Default)]
pub struct MapEnv(pub BTreeMap<String, OsString>);

impl MapEnv {
    pub fn with(mut self, name: &str, value: impl Into<OsString>) -> Self {
        self.0.insert(name.to_owned(), value.into());
        self
    }
}

impl EnvSource for MapEnv {
    fn get(&self, name: &str) -> Option<OsString> {
        self.0.get(name).cloned()
    }
}

/// 시험 데이터 폴더가 겹치면 안 되는 곳들.
#[derive(Clone, Debug)]
pub struct ProtectedRoots {
    /// 운영 데이터 폴더 (`%LOCALAPPDATA%\pcdeck`)
    pub production: PathBuf,
    /// 같음·안쪽·조상 모두 거부할 나머지 보호 폴더 (`%APPDATA%\pcdeck`, `~/.claude`)
    pub others: Vec<PathBuf>,
    /// 같음·조상만 거부할 넓은 폴더 (사용자 프로필 — `%TEMP%` 가 그 안에 있으므로 안쪽은 허용)
    pub broad: Vec<PathBuf>,
}

impl ProtectedRoots {
    /// OS 알려진 폴더로 계산한다. 폴더를 만들지 않는다.
    pub fn from_os() -> Result<ProtectedRoots, HomeError> {
        let local = known_folder_path(KnownFolder::LocalAppData)
            .map_err(HomeError::KnownFolderUnavailable)?;
        let roaming = known_folder_path(KnownFolder::RoamingAppData)
            .map_err(HomeError::KnownFolderUnavailable)?;
        let profile =
            known_folder_path(KnownFolder::Profile).map_err(HomeError::KnownFolderUnavailable)?;
        Ok(ProtectedRoots {
            production: local.join(APP_DIR_NAME),
            others: vec![roaming.join(APP_DIR_NAME), profile.join(".claude")],
            broad: vec![profile],
        })
    }

    fn trees(&self) -> impl Iterator<Item = &PathBuf> {
        std::iter::once(&self.production).chain(self.others.iter())
    }

    /// `path` 가 보호 폴더와 겹치는가 (좁은 폴더: 같음·안쪽·조상 / 넓은 폴더: 같음·조상).
    pub fn conflicts(&self, path: &Path) -> bool {
        self.trees().any(|p| path_norm::overlaps(path, p))
            || self.broad.iter().any(|p| path_norm::within(p, path))
    }
}

/// 검사를 통과한 데이터 폴더.
#[derive(Clone, Debug)]
pub struct DataHome {
    root: PathBuf,
    mode: RunMode,
    roots: ProtectedRoots,
}

impl DataHome {
    /// 실제 환경·실제 알려진 폴더로 결정한다.
    pub fn resolve_os(mode: RunMode) -> Result<DataHome, HomeError> {
        DataHome::resolve(mode, &ProcessEnv, ProtectedRoots::from_os()?)
    }

    pub fn resolve(
        mode: RunMode,
        env: &dyn EnvSource,
        roots: ProtectedRoots,
    ) -> Result<DataHome, HomeError> {
        let home = env.get(ENV_HOME).filter(|v| !v.is_empty());
        match mode {
            RunMode::Production => {
                if home.is_some() {
                    return Err(HomeError::HomeSetInProduction);
                }
                Ok(DataHome { root: roots.production.clone(), mode, roots })
            }
            RunMode::Test => {
                let Some(raw) = home else {
                    return Err(HomeError::TestModeWithoutHome);
                };
                let root = PathBuf::from(raw);
                if !root.is_absolute() {
                    return Err(HomeError::HomeNotAbsolute);
                }
                if roots.conflicts(&root) {
                    return Err(HomeError::HomeIsProtected);
                }
                Ok(DataHome { root, mode, roots })
            }
        }
    }

    pub fn root(&self) -> &Path {
        &self.root
    }

    pub fn mode(&self) -> RunMode {
        self.mode
    }

    pub fn db_path(&self) -> PathBuf {
        self.root.join(DB_FILE_NAME)
    }

    pub fn backup_dir(&self) -> PathBuf {
        self.root.join(BACKUP_DIR_NAME)
    }

    /// 지운 예약 작업 정의의 보관 자리 `<데이터 폴더>\tools-vault\tasks`(만들지는 않는다 — 보관할 때 `tools::tasks::vault` 가 만든다).
    pub fn tasks_vault_dir(&self) -> PathBuf {
        self.root.join(TOOLS_VAULT_DIR_NAME).join(TASKS_VAULT_SUBDIR)
    }

    /// 시험 모드에서 `path` 가 운영·보호 폴더와 겹치면 오류. DB·파일을 열기 직전에 다시 부른다
    /// (데이터 폴더 검사와 별개의 두 번째 잠금 — 03 §8.2 #2 "운영 DB 경로를 열면 시험 실패").
    pub fn guard_path(&self, path: &Path) -> Result<(), HomeError> {
        if self.mode == RunMode::Test && self.roots.conflicts(path) {
            return Err(HomeError::ProductionPathInTestMode);
        }
        Ok(())
    }

    /// 단위 시험 전용: 운영 모드 객체를 임시 폴더에 만든다(시험 표식 DB 거부 시험용).
    #[cfg(test)]
    pub(crate) fn production_at_for_unit_test(root: PathBuf) -> DataHome {
        DataHome {
            roots: ProtectedRoots { production: root.clone(), others: Vec::new(), broad: Vec::new() },
            root,
            mode: RunMode::Production,
        }
    }
}

// 시작 거부 문구는 콘솔(stderr)로만 나가는 개발·시험 실행자용 안내다 — 영어(SPEC-R13 D-11 "로그는 영어").
const HOW_TO_SET: &str = "To fix: set PCDECK_HOME to a temporary test folder and run again:\n  \
PowerShell:  $env:PCDECK_HOME = \"$env:TEMP\\pcdeck-test-home\"\n  \
cmd:         set PCDECK_HOME=%TEMP%\\pcdeck-test-home\n  \
Git Bash:    export PCDECK_HOME=\"$TEMP/pcdeck-test-home\"";

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum HomeError {
    /// 시험 모드인데 PCDECK_HOME 이 없다 (03 §8.2 #1).
    TestModeWithoutHome,
    HomeNotAbsolute,
    /// PCDECK_HOME 이 운영 폴더·~/.claude·프로필 폴더와 겹친다.
    HomeIsProtected,
    /// 운영 모드인데 PCDECK_HOME 이 있다.
    HomeSetInProduction,
    /// 시험 모드에서 운영·보호 경로를 열려고 했다 (03 §8.2 #2).
    ProductionPathInTestMode,
    /// 알려진 폴더 조회 실패 (HRESULT).
    KnownFolderUnavailable(i32),
}

impl fmt::Display for HomeError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            HomeError::TestModeWithoutHome => write!(
                f,
                "[start refused] Test mode but the PCDECK_HOME environment variable is not set. pcdeck starts only when a \
                 test-only folder is given, so real pcdeck data is never touched (03 §8.2 #1).\n{HOW_TO_SET}"
            ),
            HomeError::HomeNotAbsolute => {
                write!(f, "[start refused] PCDECK_HOME must be an absolute path.\n{HOW_TO_SET}")
            }
            HomeError::HomeIsProtected => write!(
                f,
                "[start refused] PCDECK_HOME overlaps the real data folder, ~/.claude or the user profile folder \
                 (same, inside, or a parent).\n{HOW_TO_SET}"
            ),
            HomeError::HomeSetInProduction => write!(
                f,
                "[start refused] PCDECK_HOME is set but this is not test mode. It is unclear which data to use, so pcdeck \
                 does not start.\nTo fix, either: (1) for a test, add --test-mode or \
                 $env:PCDECK_TEST_MODE = \"1\" (2) for real use, in PowerShell run \
                 $env:PCDECK_HOME = $null (clears it for this window only)"
            ),
            HomeError::ProductionPathInTestMode => write!(
                f,
                "[test failed] Test mode tried to open a real data path (03 §8.2 #2). \
                 Fix the test code to use only paths under PCDECK_HOME."
            ),
            HomeError::KnownFolderUnavailable(hr) => write!(
                f,
                "[start refused] Could not read the Windows user folder location (HRESULT 0x{:08X}). \
                 Sign in again and retry.",
                *hr as u32
            ),
        }
    }
}

impl std::error::Error for HomeError {}
