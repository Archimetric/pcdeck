//! 명령줄 인자.
//!
//! | 인자 | 뜻 |
//! |---|---|
//! | `--version` | 버전을 출력하고 끝낸다 |
//! | `--test-mode` | 시험 모드 (core `home` — `PCDECK_HOME` 필수) |
//! | `--test-harness` | 시험 하네스 규약: `PCDECK_HOME\clicks.log` 에 막대가 받은 마우스 버튼을 한 줄씩 (시험 모드에서만) |
//! | `--fake-data[=normal\|caution\|danger\|unknown\|cycle]` | 가짜 `Overview` 공급원 (수집기 대신 — 시험·데모용) |
//! | `--test-wide-window` | **음성 대조군**: 막대 창을 보이는 크기보다 크게(영역 없음) 만든다. 자기 검사가 잡아야 한다 (시험 모드에서만) |
//! | `--no-hotkeys` | 전역 단축키를 등록하지 않는다 (시험 중 다른 프로그램과 충돌 방지용) |
//! | `--test-crash` | **AC-04 시험 전용**: 시작을 마치고 1초 뒤 정상 종료 경로를 거치지 않고 곧바로 끝난다(실행 중 표식이 남음 = 비정상 종료). 시험 모드에서만. 다른 프로세스를 끊는 호출이 아니라 자기 자신이 `std::process::exit` 로 나간다 |
//! | `--storage-real-roots-readonly` | **C-1(R3)**: 시험 모드에서 개발자 PC 의 실제 규칙 경로를 **읽기 전용**으로 스캔·미리보기만 — 실행·복원·비우기·온라인 전용은 OS 호출 전에 `LOCAL_REFUSED`. 기록은 시험 DB 에만. 운영 모드에서는 저장공간이 시작을 거부한다 |
//! | `--storage-test-tree=<폴더>` | **R3 시험**: 저장공간 규칙 루트를 그 폴더 아래 가짜 프로필(`profile\…`·`system\…`)로 주입. 폴더는 실제 `%TEMP%` 안이어야 한다(`StorageRoots::injected` 가 검사). 시험 모드에서만 |
//! | `--storage-test-cloud-root=<폴더>` | **R3 시험**: 주입 모드의 동기화 루트 원천을 이 폴더 하나(OneDrive 개인 계정 모양)로 — 실제 레지스트리의 OneDrive 를 등록하지 않는다. 시험 트리 안이어야 한다 |
//! | `--storage-cloud-test-folder=<폴더>` | **R3 AC-18(T-2)**: `--storage-test-tree` 와 함께. 동기화 루트 원천을 실제 레지스트리로 바꾸되 `cloud.preview`·`cloud.apply` 는 이 폴더 안만(그 밖 = `NOT_UNDER_ROOT`), 스캔은 시험 트리 그대로. 폴더는 동기화 루트(사용자의 OneDrive) 안이어야 하고(루트 자신 안 됨) 아니면 저장공간 시작 거부. `--storage-test-cloud-root` 와 함께 쓰지 않는다. 시험 모드에서만 |
//! | `--test-real-providers` | **R7 운영 경로 연기 시험**(`tests/r7/smoke_real.py`): 시험 모드(가짜 홈)에서도 음악·캘린더를 **운영 생성자**(`start_system`)로 시작한다 — 평소 시험 모드는 음악 가짜 공급자·(기능 빌드) 캘린더 가짜 가져오기. 자원 수집기는 `--fake-data` 를 주지 않으면 원래 실제다. 시험 모드에서만(운영 모드면 시작 거부) |
//!
//! 모르는 인자는 무시하지 않고 오류로 돌려준다(오타로 음성 대조군이 꺼진 채 시험하는 일을 막는다).

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum FakeScenario {
    Normal,
    Caution,
    Danger,
    Unknown,
    /// 5초마다 정상 → 주의 → 위험을 돈다 (다시 그리기 신호 확인용)
    Cycle,
    /// 커밋은 정상, 디스크 여유가 20 GB 미만 → 디스크 칩 위험 (R13 T-B1 캡처용)
    DiskLow,
    /// 값을 하나도 읽지 못한 상태 — 커밋 한도·최소 여유 메모리·디스크 전부 없음 (실패 문구가 시스템 타일 둘째 줄에 겹치지 않는지 보는 캡처용)
    Blind,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Options {
    /// R4-T4a: `--claude-home <폴더>` / `--claude-home=<폴더>` — 시험 모드의 가짜 Claude 홈(MASTERPLAN-R4 §0). 검사·거부는
    /// core `claude::hookcfg::home::ClaudeHome::resolve`(운영 모드에서 주면 거부, 실제 ~/.claude 와 겹치면 거부)
    pub claude_home: Option<std::path::PathBuf>,
    pub version: bool,
    pub test_mode_flag: bool,
    pub test_harness: bool,
    pub fake: Option<FakeScenario>,
    pub wide_window: bool,
    pub no_hotkeys: bool,
    pub test_crash: bool,
    /// `--test-real-providers` (시험 모드 전용 — 음악·캘린더 운영 생성자)
    pub test_real_providers: bool,
    /// C-1 `--storage-real-roots-readonly`
    pub storage_real_roots_readonly: bool,
    /// `--storage-test-tree=<폴더>`
    pub storage_test_tree: Option<std::path::PathBuf>,
    /// `--storage-test-cloud-root=<폴더>`
    pub storage_test_cloud_root: Option<std::path::PathBuf>,
    /// `--storage-cloud-test-folder=<폴더>`
    pub storage_cloud_test_folder: Option<std::path::PathBuf>,
}

#[derive(Debug, PartialEq, Eq)]
pub enum ArgError {
    Unknown(String),
    BadFake(String),
    /// 값이 필요한 인자에 값이 없다
    MissingValue(&'static str),
}

impl std::fmt::Display for ArgError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            ArgError::Unknown(a) => write!(f, "unknown argument: {a}"),
            ArgError::BadFake(v) => write!(
                f,
                "unknown --fake-data value '{v}' (use one of normal, caution, danger, unknown, cycle, disk-low, blind)"
            ),
            ArgError::MissingValue(a) => write!(f, "{a} needs a value: {a}=<folder>"),
        }
    }
}

pub fn parse<I, S>(args: I) -> Result<Options, ArgError>
where
    I: IntoIterator<Item = S>,
    S: AsRef<str>,
{
    let mut o = Options {
        claude_home: None,
        version: false,
        test_mode_flag: false,
        test_harness: false,
        fake: None,
        wide_window: false,
        no_hotkeys: false,
        test_crash: false,
        test_real_providers: false,
        storage_real_roots_readonly: false,
        storage_test_tree: None,
        storage_test_cloud_root: None,
        storage_cloud_test_folder: None,
    };
    let path_value = |a: &str, name: &'static str| -> Result<Option<std::path::PathBuf>, ArgError> {
        match a.strip_prefix(name).and_then(|r| r.strip_prefix('=')) {
            Some("") => Err(ArgError::MissingValue(name)),
            Some(v) => Ok(Some(std::path::PathBuf::from(v.trim_matches('"')))),
            None if a == name => Err(ArgError::MissingValue(name)),
            None => Err(ArgError::Unknown(a.to_owned())),
        }
    };
    let mut it = args.into_iter();
    while let Some(a) = it.next() {
        let a = a.as_ref();
        match a {
            // core `ClaudeHome::arg_from` 과 같은 두 꼴 (두 번이면 거부)
            _ if a == "--claude-home" || a.starts_with("--claude-home=") => {
                let v = match a.strip_prefix("--claude-home=") {
                    Some(v) => v.trim_matches('"').to_owned(),
                    None => it.next().map(|v| v.as_ref().trim_matches('"').to_owned()).unwrap_or_default(),
                };
                if v.is_empty() {
                    return Err(ArgError::MissingValue("--claude-home"));
                }
                if o.claude_home.is_some() {
                    return Err(ArgError::Unknown("--claude-home (given twice)".to_owned()));
                }
                o.claude_home = Some(std::path::PathBuf::from(v));
            }
            "--version" => o.version = true,
            "--test-mode" => o.test_mode_flag = true,
            "--test-harness" => o.test_harness = true,
            "--test-wide-window" => o.wide_window = true,
            "--no-hotkeys" => o.no_hotkeys = true,
            "--test-crash" => o.test_crash = true,
            "--test-real-providers" => o.test_real_providers = true,
            "--fake-data" => o.fake = Some(FakeScenario::Normal),
            "--storage-real-roots-readonly" => o.storage_real_roots_readonly = true,
            _ if a.starts_with("--storage-test-tree") => o.storage_test_tree = path_value(a, "--storage-test-tree")?,
            _ if a.starts_with("--storage-test-cloud-root") => {
                o.storage_test_cloud_root = path_value(a, "--storage-test-cloud-root")?;
            }
            _ if a.starts_with("--storage-cloud-test-folder") => {
                o.storage_cloud_test_folder = path_value(a, "--storage-cloud-test-folder")?;
            }
            _ => {
                if let Some(v) = a.strip_prefix("--fake-data=") {
                    o.fake = Some(match v {
                        "normal" => FakeScenario::Normal,
                        "caution" => FakeScenario::Caution,
                        "danger" => FakeScenario::Danger,
                        "unknown" => FakeScenario::Unknown,
                        "cycle" => FakeScenario::Cycle,
                        "disk-low" => FakeScenario::DiskLow,
                        "blind" => FakeScenario::Blind,
                        other => return Err(ArgError::BadFake(other.to_owned())),
                    });
                } else {
                    return Err(ArgError::Unknown(a.to_owned()));
                }
            }
        }
    }
    Ok(o)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn defaults_and_flags() {
        let o = parse(Vec::<String>::new()).unwrap();
        assert_eq!(o.fake, None);
        assert!(!o.test_harness && !o.wide_window && !o.no_hotkeys);

        let o = parse(["--test-mode", "--test-harness", "--fake-data", "--no-hotkeys"]).unwrap();
        assert!(o.test_mode_flag && o.test_harness && o.no_hotkeys);
        assert_eq!(o.fake, Some(FakeScenario::Normal));

        let o = parse(["--fake-data=cycle", "--test-wide-window", "--test-crash"]).unwrap();
        assert!(o.test_crash);
        assert_eq!(o.fake, Some(FakeScenario::Cycle));
        assert!(o.wide_window);
        // R7: 운영 경로 연기 시험 인자(운영 모드 거부는 main.rs — 시험 모드 + PCDECK_HOME 뒤에서만)
        assert!(!parse(Vec::<String>::new()).unwrap().test_real_providers);
        assert!(parse(["--test-mode", "--test-real-providers"]).unwrap().test_real_providers);
    }

    #[test]
    fn storage_flags() {
        let o = parse(["--storage-real-roots-readonly", r"--storage-test-tree=C:\t\x", r#"--storage-test-cloud-root="C:\t\x\od""#]).unwrap();
        assert!(o.storage_real_roots_readonly);
        assert_eq!(o.storage_test_tree.as_deref(), Some(std::path::Path::new(r"C:\t\x")));
        assert_eq!(o.storage_test_cloud_root.as_deref(), Some(std::path::Path::new(r"C:\t\x\od")));
        assert_eq!(parse(["--storage-test-tree"]), Err(ArgError::MissingValue("--storage-test-tree")));
        assert_eq!(parse(["--storage-test-tree="]), Err(ArgError::MissingValue("--storage-test-tree")));
        assert_eq!(parse(["--storage-test-treex=1"]), Err(ArgError::Unknown("--storage-test-treex=1".into())));
    }

    /// R4-T4a: `--claude-home` 두 꼴, 값 없음·두 번 거부 (검사 규칙은 core `ClaudeHome::resolve`)
    #[test]
    fn claude_home_flag() {
        let o = parse(["--test-mode", "--claude-home", r"C:\t\ch"]).unwrap();
        assert_eq!(o.claude_home.as_deref(), Some(std::path::Path::new(r"C:\t\ch")));
        let o = parse([r#"--claude-home="C:\t\ch2""#]).unwrap();
        assert_eq!(o.claude_home.as_deref(), Some(std::path::Path::new(r"C:\t\ch2")));
        assert_eq!(parse(["--claude-home"]), Err(ArgError::MissingValue("--claude-home")));
        assert_eq!(parse(["--claude-home="]), Err(ArgError::MissingValue("--claude-home")));
        assert!(parse([r"--claude-home=C:\a", r"--claude-home=C:\b"]).is_err());
        assert_eq!(parse(Vec::<String>::new()).unwrap().claude_home, None);
    }

    #[test]
    fn unknown_arguments_are_errors() {
        assert_eq!(parse(["--test-wide"]), Err(ArgError::Unknown("--test-wide".into())));
        assert_eq!(parse(["--fake-data=red"]), Err(ArgError::BadFake("red".into())));
    }
}
