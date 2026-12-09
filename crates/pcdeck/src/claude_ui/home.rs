//! Claude 홈 결정 (F-04.1 "감지될 때만", DOC-ORACLE A-1) — **규칙은 코어 하나**: `pcdeck_core::claude::hookcfg::home::ClaudeHome`
//! (R4-T3, MASTERPLAN-R4 §0). 이 파일은 그 결과에 "폴더가 실제로 있는가"(F-04.1)만 더한다 — 별도 경로 규칙을 두지 않는다.
//!
//! - 운영: `CLAUDE_CONFIG_DIR` 이 있으면 그 폴더, 없으면 `%USERPROFILE%\.claude`. `--claude-home` 을 주면 코어가 거부 → 부재.
//! - 시험(`PCDECK_HOME`): **`--claude-home <폴더>` 로만**. 없거나, 실제 `~/.claude`·`CLAUDE_CONFIG_DIR` 과 같음·안쪽·조상이면 코어가
//!   거부 → 부재(실제 쪽은 글자 비교만 — 코어 머리말).
//! - 폴더 확인 전에 코어의 두 번째 잠금 `ClaudeHome::guard` 를 부른다.
//! - 결정은 앱 시작 때 한 번([`decide_at_startup`] — `app::startup`)이고, 막대 쪽과 대시보드 연결 카드가 그 값을 같이 쓴다(R4-T5a).

use pcdeck_core::claude::hookcfg::home::{ClaudeHome as CoreHome, ClaudeHomeError, RealClaudeRoots};
use pcdeck_core::home::{ProcessEnv, RunMode};
use std::path::{Path, PathBuf};
use std::sync::OnceLock;

/// 결정 결과(기록용 이유 포함).
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ClaudeHome {
    /// 있음 — 이 폴더를 본다
    Present(PathBuf),
    /// 없음·거부 — 기능 요소를 만들지 않는다. 이유는 기록용(경로 글자는 넣지 않는다)
    Absent(&'static str),
}

impl ClaudeHome {
    pub fn path(&self) -> Option<&Path> {
        match self {
            ClaudeHome::Present(p) => Some(p),
            ClaudeHome::Absent(_) => None,
        }
    }

    pub fn reason(&self) -> &'static str {
        match self {
            ClaudeHome::Present(_) => "present",
            ClaudeHome::Absent(r) => r,
        }
    }
}

/// 코어 거부 → 기록용 이유.
pub fn reason_of(e: &ClaudeHomeError) -> &'static str {
    match e {
        ClaudeHomeError::TestWithoutExplicit => "test_mode_without_claude_home_arg",
        ClaudeHomeError::NotAbsolute => "not_absolute",
        ClaudeHomeError::OverlapsReal => "test_home_overlaps_real_claude",
        ClaudeHomeError::ExplicitInProduction => "claude_home_arg_in_production",
        ClaudeHomeError::ConfigDirNotAbsolute => "config_dir_not_absolute",
        ClaudeHomeError::ArgWithoutValue | ClaudeHomeError::ArgTwice => "bad_claude_home_arg",
        ClaudeHomeError::OutsideHome => "outside_home",
        ClaudeHomeError::KnownFolderUnavailable(_) => "profile_unavailable",
    }
}

/// 코어 결정 결과 + 폴더 있음 검사 (순수 — 시험 대상).
pub fn decide(core: Result<CoreHome, ClaudeHomeError>, is_dir: &dyn Fn(&Path) -> bool) -> ClaudeHome {
    let home = match core {
        Ok(h) => h,
        Err(e) => return ClaudeHome::Absent(reason_of(&e)),
    };
    if let Err(e) = home.guard(home.dir()) {
        return ClaudeHome::Absent(reason_of(&e));
    }
    if !is_dir(home.dir()) {
        return ClaudeHome::Absent("folder_missing");
    }
    ClaudeHome::Present(home.dir().to_path_buf())
}

/// 앱 시작 때 **한 번** 정한 Claude 홈 결정 (R4-T5a — T4b 후속). 막대 쪽([`super::init`] — 칩·카드·수신기·폴링)과 대시보드
/// "Claude Code 연결" 카드(`dashboard::claude_job`)가 이 값 하나를 같이 쓴다 — 대시보드가 명령줄을 따로 읽지 않는다.
///
/// 안전 모드·`claude_chip_enabled` 는 여기 넣지 않는다: 그 둘은 막대 쪽 켜짐 조건이고(`init`), 연결 카드는 Claude 홈만 있으면
/// 동작한다(D-8·F-04.1 — 연결 화면의 존재 조건은 "Claude 홈 폴더가 있음" 하나. 칩을 꺼도 [연결 해제] 길은 남아야 한다).
#[derive(Clone, Debug)]
pub struct ClaudeStart {
    pub mode: RunMode,
    /// 폴더 있음까지 확인한 결과(기록용 이유 포함)
    pub home: ClaudeHome,
    /// `home` 이 있을 때만 — 코어 결정 그대로(설정 병합 서비스가 받는 값)
    core: Option<CoreHome>,
}

impl ClaudeStart {
    /// 코어 결정 + 폴더 있음 검사 (순수 — 시험 대상).
    pub fn from_decision(mode: RunMode, core: Result<CoreHome, ClaudeHomeError>, is_dir: &dyn Fn(&Path) -> bool) -> ClaudeStart {
        let kept = core.as_ref().ok().cloned();
        let home = decide(core, is_dir);
        let core = if home.path().is_some() { kept } else { None };
        ClaudeStart { mode, home, core }
    }

    /// 코어 Claude 홈(있을 때만).
    pub fn core_home(&self) -> Option<&CoreHome> {
        self.core.as_ref()
    }
}

static START: OnceLock<ClaudeStart> = OnceLock::new();

/// 앱 시작(`app::startup`)에서 한 번 부른다. 두 번째 부름은 첫 결정을 그대로 돌려준다. `explicit` = `--claude-home` 값(`args.rs`).
pub fn decide_at_startup(mode: RunMode, explicit: Option<&Path>) -> &'static ClaudeStart {
    START.get_or_init(|| {
        let core = RealClaudeRoots::from_os(&ProcessEnv).and_then(|real| CoreHome::resolve(mode, explicit, &ProcessEnv, real));
        ClaudeStart::from_decision(mode, core, &|p| p.is_dir())
    })
}

/// 시작 때 정한 결정(아직 정하지 않았으면 `None` — 그때는 Claude 기능 없음으로 본다).
pub fn started() -> Option<&'static ClaudeStart> {
    START.get()
}

#[cfg(test)]
mod tests {
    use super::*;
    use pcdeck_core::home::MapEnv;

    fn real() -> RealClaudeRoots {
        RealClaudeRoots { profile_claude: PathBuf::from(r"C:\Users\u\.claude"), config_dir: None }
    }

    fn run(mode: RunMode, explicit: Option<&str>, env: &MapEnv, dirs: &[&str]) -> ClaudeHome {
        let dirs: Vec<PathBuf> = dirs.iter().map(PathBuf::from).collect();
        let core = CoreHome::resolve(mode, explicit.map(Path::new), env, real());
        decide(core, &|p| dirs.iter().any(|d| d == p))
    }

    #[test]
    fn production_follows_core_and_requires_folder() {
        let env = MapEnv::default();
        assert_eq!(run(RunMode::Production, None, &env, &[r"C:\Users\u\.claude"]), ClaudeHome::Present(PathBuf::from(r"C:\Users\u\.claude")));
        assert_eq!(run(RunMode::Production, None, &env, &[]), ClaudeHome::Absent("folder_missing"), "폴더가 없으면 부재");
        let env = MapEnv::default().with("CLAUDE_CONFIG_DIR", r"D:\cc");
        assert_eq!(run(RunMode::Production, None, &env, &[r"D:\cc"]), ClaudeHome::Present(PathBuf::from(r"D:\cc")));
        assert_eq!(run(RunMode::Production, Some(r"D:\x"), &env, &[r"D:\x"]), ClaudeHome::Absent("claude_home_arg_in_production"));
    }

    #[test]
    fn test_mode_only_takes_arg_and_refuses_real_home() {
        // 시험 모드: 환경 변수만 있으면 부재(인자로만 받는다)
        let env = MapEnv::default().with("CLAUDE_CONFIG_DIR", r"C:\Users\u\AppData\Local\Temp\x\claude-home");
        assert_eq!(run(RunMode::Test, None, &env, &[r"C:\Users\u\.claude"]), ClaudeHome::Absent("test_mode_without_claude_home_arg"));
        let fake = r"C:\Users\u\AppData\Local\Temp\x\claude-home";
        let env = MapEnv::default();
        assert_eq!(run(RunMode::Test, Some(fake), &env, &[fake]), ClaudeHome::Present(PathBuf::from(fake)));
        assert_eq!(run(RunMode::Test, Some(fake), &env, &[]), ClaudeHome::Absent("folder_missing"));
        for bad in [r"C:\Users\u\.claude", r"C:\Users\u\.claude\sessions", r"C:\Users\u"] {
            assert_eq!(run(RunMode::Test, Some(bad), &env, &[bad]), ClaudeHome::Absent("test_home_overlaps_real_claude"), "{bad}");
        }
        assert_eq!(run(RunMode::Test, Some("rel"), &env, &["rel"]), ClaudeHome::Absent("not_absolute"));
    }

    /// 시작 결정: 폴더가 있을 때만 코어 홈을 들고, 막대·대시보드가 같은 폴더를 본다. 거부·폴더 없음이면 둘 다 없음.
    #[test]
    fn start_decision_keeps_core_home_only_when_present() {
        let fake = r"C:\Users\u\AppData\Local\Temp\x\claude-home";
        let env = MapEnv::default();
        let dirs = [PathBuf::from(fake)];
        let s = ClaudeStart::from_decision(RunMode::Test, CoreHome::resolve(RunMode::Test, Some(Path::new(fake)), &env, real()), &|p| {
            dirs.iter().any(|d| d == p)
        });
        assert_eq!(s.home, ClaudeHome::Present(PathBuf::from(fake)));
        assert_eq!(s.core_home().map(|c| c.dir()), Some(Path::new(fake)), "대시보드가 받는 코어 홈 = 막대가 보는 폴더");
        assert_eq!(s.mode, RunMode::Test);
        let none = ClaudeStart::from_decision(RunMode::Test, CoreHome::resolve(RunMode::Test, Some(Path::new(fake)), &env, real()), &|_| false);
        assert_eq!((none.home.clone(), none.core_home().is_none()), (ClaudeHome::Absent("folder_missing"), true));
        let refused = ClaudeStart::from_decision(RunMode::Test, CoreHome::resolve(RunMode::Test, None, &env, real()), &|_| true);
        assert_eq!((refused.home.clone(), refused.core_home().is_none()), (ClaudeHome::Absent("test_mode_without_claude_home_arg"), true));
    }
}
