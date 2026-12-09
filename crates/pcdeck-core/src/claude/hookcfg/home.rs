//! Claude 홈 결정(DOC-ORACLE A-1)과 시험 가드(MASTERPLAN-R4 §0 하드 규칙).
//!
//! - **운영**: `CLAUDE_CONFIG_DIR` 이 있으면 그 폴더, 없으면 `%USERPROFILE%\.claude`(알려진 폴더 Profile). 설정 파일 =
//!   그 안의 `settings.json`. `--claude-home` 인자가 있으면 거부(어느 설정을 고칠지 모호 — R1 `HomeSetInProduction` 와 같은 규칙).
//! - **시험**(`PCDECK_HOME` 시험 모드): Claude 홈은 **명시 인자 `--claude-home <폴더>` 로만** 받는다. 그 경로가 실제
//!   `~/.claude` 또는 `CLAUDE_CONFIG_DIR` 이 가리키는 곳과 같음·안쪽·조상이면 거부한다(S-9 가드 이식).
//! - 실제 경로 쪽은 **문자열 비교만** 한다(실제 `~/.claude` 는 열지도, 목록을 보지도, 실제 위치를 풀지도 않는다). 시험 경로
//!   쪽은 글자 비교 + 실제 위치(정션·링크 해석) 두 가지로 본다 — 시험 폴더가 링크로 실제 폴더를 가리키는 경우를 막는다.
//! - 파일을 열기 직전에 [`ClaudeHome::guard`] 를 다시 부른다(두 번째 잠금 — R1 `DataHome::guard_path` 와 같은 꼴).
//!
//! 이 모듈은 폴더를 만들지 않는다(Claude 폴더가 없으면 기능 자체가 없다 — F-04.1).

use crate::home::path_norm;
use crate::home::{EnvSource, KnownFolder, RunMode, known_folder_path};
use std::fmt;
use std::path::{Path, PathBuf};

pub const ENV_CLAUDE_CONFIG_DIR: &str = "CLAUDE_CONFIG_DIR";
pub const ARG_CLAUDE_HOME: &str = "--claude-home";
pub const SETTINGS_FILE: &str = "settings.json";
/// 원자적 교체용 임시 파일 이름 접미사(같은 폴더). 고정 이름 — 남아도 다음 쓰기가 덮어써 하나를 넘지 않는다.
pub const TEMP_SUFFIX: &str = ".pcdeck-tmp";

/// 실제 Claude 홈 후보(문자열로만 다룬다).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RealClaudeRoots {
    /// `%USERPROFILE%\.claude`
    pub profile_claude: PathBuf,
    /// `CLAUDE_CONFIG_DIR`(있으면)
    pub config_dir: Option<PathBuf>,
}

impl RealClaudeRoots {
    /// 알려진 폴더 Profile + 환경 변수. 디스크에 접근하지 않는다(알려진 폴더 조회는 경로 문자열만 돌려준다).
    pub fn from_os(env: &dyn EnvSource) -> Result<RealClaudeRoots, ClaudeHomeError> {
        let profile = known_folder_path(KnownFolder::Profile).map_err(ClaudeHomeError::KnownFolderUnavailable)?;
        Ok(RealClaudeRoots { profile_claude: profile.join(".claude"), config_dir: config_dir_from(env) })
    }

    fn all(&self) -> impl Iterator<Item = &PathBuf> {
        std::iter::once(&self.profile_claude).chain(self.config_dir.iter())
    }
}

fn config_dir_from(env: &dyn EnvSource) -> Option<PathBuf> {
    env.get(ENV_CLAUDE_CONFIG_DIR).filter(|v| !v.is_empty()).map(PathBuf::from)
}

/// `candidate` 가 실제 Claude 홈과 같음·안쪽·조상인가. 실제 쪽은 글자 키만, 시험 쪽은 글자 키 + 실제 위치.
pub fn overlaps_real(candidate: &Path, real: &RealClaudeRoots) -> bool {
    let within = |a: &str, b: &str| a == b || a.strip_prefix(b).is_some_and(|r| r.starts_with('\\'));
    let cand_keys = [path_norm::lexical_key(candidate), path_norm::lexical_key(&path_norm::resolved(candidate))];
    real.all().any(|r| {
        let Some(rk) = path_norm::lexical_key(r) else { return true }; // 상대 경로 CLAUDE_CONFIG_DIR — 판정 불가면 겹친다고 본다
        cand_keys.iter().any(|ck| match ck {
            Some(ck) => within(ck, &rk) || within(&rk, ck),
            None => true,
        })
    })
}

/// 검사를 통과한 Claude 홈.
#[derive(Clone, Debug)]
pub struct ClaudeHome {
    dir: PathBuf,
    mode: RunMode,
    real: RealClaudeRoots,
}

impl ClaudeHome {
    /// 명령줄에서 `--claude-home <폴더>`(또는 `--claude-home=<폴더>`)를 찾는다. 두 번 있으면 `Err`.
    pub fn arg_from<I, S>(args: I) -> Result<Option<PathBuf>, ClaudeHomeError>
    where
        I: IntoIterator<Item = S>,
        S: AsRef<str>,
    {
        let mut found = None;
        let mut it = args.into_iter();
        while let Some(a) = it.next() {
            let a = a.as_ref();
            let v = if a == ARG_CLAUDE_HOME {
                Some(it.next().ok_or(ClaudeHomeError::ArgWithoutValue)?.as_ref().to_owned())
            } else {
                a.strip_prefix(ARG_CLAUDE_HOME).and_then(|r| r.strip_prefix('=')).map(str::to_owned)
            };
            if let Some(v) = v {
                if found.is_some() {
                    return Err(ClaudeHomeError::ArgTwice);
                }
                found = Some(PathBuf::from(v));
            }
        }
        Ok(found)
    }

    pub fn resolve(
        mode: RunMode,
        explicit: Option<&Path>,
        env: &dyn EnvSource,
        real: RealClaudeRoots,
    ) -> Result<ClaudeHome, ClaudeHomeError> {
        match mode {
            RunMode::Production => {
                if explicit.is_some() {
                    return Err(ClaudeHomeError::ExplicitInProduction);
                }
                let dir = match config_dir_from(env) {
                    Some(d) if d.is_absolute() => d,
                    Some(_) => return Err(ClaudeHomeError::ConfigDirNotAbsolute),
                    None => real.profile_claude.clone(),
                };
                Ok(ClaudeHome { dir, mode, real })
            }
            RunMode::Test => {
                let Some(dir) = explicit else { return Err(ClaudeHomeError::TestWithoutExplicit) };
                if !dir.is_absolute() {
                    return Err(ClaudeHomeError::NotAbsolute);
                }
                if overlaps_real(dir, &real) {
                    return Err(ClaudeHomeError::OverlapsReal);
                }
                Ok(ClaudeHome { dir: dir.to_path_buf(), mode, real })
            }
        }
    }

    pub fn dir(&self) -> &Path {
        &self.dir
    }

    pub fn mode(&self) -> RunMode {
        self.mode
    }

    pub fn settings_path(&self) -> PathBuf {
        self.dir.join(SETTINGS_FILE)
    }

    pub fn temp_path(&self) -> PathBuf {
        self.dir.join(format!("{SETTINGS_FILE}{TEMP_SUFFIX}"))
    }

    /// 열기 직전 두 번째 잠금: 경로가 이 홈 안이어야 하고, 시험 모드면 실제 Claude 홈과 겹치면 안 된다.
    pub fn guard(&self, path: &Path) -> Result<(), ClaudeHomeError> {
        let inside = match (path_norm::lexical_key(path), path_norm::lexical_key(&self.dir)) {
            (Some(p), Some(d)) => p == d || p.strip_prefix(&d).is_some_and(|r| r.starts_with('\\')),
            _ => false,
        };
        if !inside {
            return Err(ClaudeHomeError::OutsideHome);
        }
        if self.mode == RunMode::Test && overlaps_real(path, &self.real) {
            return Err(ClaudeHomeError::OverlapsReal);
        }
        Ok(())
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ClaudeHomeError {
    TestWithoutExplicit,
    NotAbsolute,
    OverlapsReal,
    ExplicitInProduction,
    ConfigDirNotAbsolute,
    ArgWithoutValue,
    ArgTwice,
    /// 열려는 경로가 Claude 홈 밖
    OutsideHome,
    KnownFolderUnavailable(i32),
}

impl fmt::Display for ClaudeHomeError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        // 시작 거부·진단 문구(개발·시험 실행자용 — 화면 문구가 아니다, SPEC-R13 D-11 "로그는 영어")
        let how = "To fix: create a temporary test folder and pass it as --claude-home \"%TEMP%\\pcdeck-r4-<run-id>\\claude-home\".";
        match self {
            ClaudeHomeError::TestWithoutExplicit => {
                write!(f, "[start refused] Test mode takes the Claude home only from --claude-home (protects the real ~/.claude).\n{how}")
            }
            ClaudeHomeError::NotAbsolute => write!(f, "[start refused] --claude-home must be an absolute path.\n{how}"),
            ClaudeHomeError::OverlapsReal => write!(
                f,
                "[start refused] --claude-home is the same as, inside, or a parent of the real ~/.claude (or CLAUDE_CONFIG_DIR).\n{how}"
            ),
            ClaudeHomeError::ExplicitInProduction => write!(
                f,
                "[start refused] --claude-home is for test mode only. For a test, pass --test-mode together with PCDECK_HOME; for real use, \
                 run without --claude-home."
            ),
            ClaudeHomeError::ConfigDirNotAbsolute => write!(
                f,
                "CLAUDE_CONFIG_DIR is not an absolute path, so the Claude Code settings location could not be determined. Make it absolute or clear it."
            ),
            ClaudeHomeError::ArgWithoutValue => write!(f, "[start refused] No folder after --claude-home.\n{how}"),
            ClaudeHomeError::ArgTwice => write!(f, "[start refused] --claude-home was given twice. Give it once."),
            ClaudeHomeError::OutsideHome => write!(f, "[refused] Tried to open a file outside the Claude home (defect)."),
            ClaudeHomeError::KnownFolderUnavailable(hr) => {
                write!(f, "Could not read the Windows user folder location (HRESULT 0x{:08X}).", *hr as u32)
            }
        }
    }
}

impl std::error::Error for ClaudeHomeError {}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use super::*;
    use crate::home::MapEnv;

    fn real() -> RealClaudeRoots {
        RealClaudeRoots {
            profile_claude: PathBuf::from(r"C:\Users\Someone\.claude"),
            config_dir: Some(PathBuf::from(r"D:\cfg\claude")),
        }
    }

    #[test]
    fn test_mode_needs_explicit_and_refuses_overlap() {
        let env = MapEnv::default();
        let r = |p: Option<&str>| ClaudeHome::resolve(RunMode::Test, p.map(Path::new), &env, real()).map(|h| h.dir().to_path_buf());
        assert_eq!(r(None).unwrap_err(), ClaudeHomeError::TestWithoutExplicit);
        assert_eq!(r(Some(r"rel\x")).unwrap_err(), ClaudeHomeError::NotAbsolute);
        for bad in [
            r"C:\Users\Someone\.claude",
            r"c:/users/someone/.CLAUDE/",
            r"C:\Users\Someone\.claude\sub",
            r"C:\Users\Someone",
            r"C:\",
            r"D:\cfg\claude\x",
            r"D:\cfg",
            r"C:\Users\Someone\x\..\.claude",
        ] {
            assert_eq!(r(Some(bad)).unwrap_err(), ClaudeHomeError::OverlapsReal, "{bad}");
        }
        assert!(r(Some(r"C:\Temp\pcdeck-r4-1\claude-home")).is_ok());
        assert!(r(Some(r"C:\Users\Someone\.claude2")).is_ok(), "이름만 비슷한 형제는 허용");
    }

    #[test]
    fn production_rules() {
        let env = MapEnv::default();
        let h = ClaudeHome::resolve(RunMode::Production, None, &env, real()).unwrap();
        assert_eq!(h.settings_path(), PathBuf::from(r"C:\Users\Someone\.claude\settings.json"));
        let env2 = MapEnv::default().with(ENV_CLAUDE_CONFIG_DIR, r"E:\c");
        let h2 = ClaudeHome::resolve(RunMode::Production, None, &env2, real()).unwrap();
        assert_eq!(h2.dir(), Path::new(r"E:\c"));
        let env3 = MapEnv::default().with(ENV_CLAUDE_CONFIG_DIR, r"rel");
        assert_eq!(ClaudeHome::resolve(RunMode::Production, None, &env3, real()).unwrap_err(), ClaudeHomeError::ConfigDirNotAbsolute);
        assert_eq!(
            ClaudeHome::resolve(RunMode::Production, Some(Path::new(r"C:\t")), &env, real()).unwrap_err(),
            ClaudeHomeError::ExplicitInProduction
        );
    }

    #[test]
    fn guard_and_args() {
        let h = ClaudeHome::resolve(RunMode::Test, Some(Path::new(r"C:\Temp\ch")), &MapEnv::default(), real()).unwrap();
        assert!(h.guard(&h.settings_path()).is_ok());
        assert_eq!(h.guard(Path::new(r"C:\Temp\other\settings.json")), Err(ClaudeHomeError::OutsideHome));
        assert_eq!(h.guard(Path::new(r"C:\Users\Someone\.claude\settings.json")), Err(ClaudeHomeError::OutsideHome));
        assert_eq!(ClaudeHome::arg_from(["x", "--claude-home", r"C:\a"]).unwrap(), Some(PathBuf::from(r"C:\a")));
        assert_eq!(ClaudeHome::arg_from(["--claude-home=C:\\b"]).unwrap(), Some(PathBuf::from(r"C:\b")));
        assert_eq!(ClaudeHome::arg_from(["--claude-home"]).unwrap_err(), ClaudeHomeError::ArgWithoutValue);
        assert_eq!(ClaudeHome::arg_from(["--claude-home=a", "--claude-home", "b"]).unwrap_err(), ClaudeHomeError::ArgTwice);
        assert_eq!(ClaudeHome::arg_from(["--test-mode"]).unwrap(), None);
    }
}
