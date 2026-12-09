//! 설치 위치·레지스트리 위치·앱 실행 인자를 한곳에서 정한다(SPEC-R6 §1). 다른 모듈은 이 값만 쓴다(경로를 조립하지 않음).
//!
//! - **운영**: 설치 폴더 = 알려진 폴더 `FOLDERID_UserProgramFiles`(= `%LOCALAPPDATA%\Programs`) `\pcdeck` — 환경 변수가 아니라
//!   알려진 폴더 API. 시작 메뉴 = `FOLDERID_Programs`. 데이터 폴더(안내 표시용) = `FOLDERID_LocalAppData\pcdeck`.
//!   레지스트리 = `HKCU\Software\Microsoft\Windows\CurrentVersion\{Uninstall\pcdeck, Run}`. 단일 인스턴스 열쇠 = `prod`.
//! - **시험 기능 `test-root`** (`/test-root <폴더> /test-reg <하위 키>`): 설치 폴더 = `<폴더>\Programs\pcdeck`, 시작 메뉴 =
//!   `<폴더>\StartMenu\Programs`, 데이터 = `<폴더>\data`(자식 `pcdeck.exe` 의 `PCDECK_HOME`), Claude 홈 = `<폴더>\claude`,
//!   임시 사본·기록 = `<폴더>\tmp`·`<폴더>\logs`, 레지스트리 = `HKCU\<하위 키>\{Uninstall\pcdeck, Run}`.
//!   폴더는 `%TEMP%` 바로 아래 `pcdeck-r6-…` 안이어야 하고 재분석 지점이면 거부, 하위 키는 `Software\pcdeck-test-…` 꼴만 —
//!   실제 사용자 위치를 시험이 건드릴 길을 막는다(RG5).

use std::ffi::OsString;
use std::os::windows::ffi::OsStringExt;
use std::path::PathBuf;
use windows::Win32::System::Com::CoTaskMemFree;
use windows::Win32::UI::Shell::{
    FOLDERID_LocalAppData, FOLDERID_Programs, FOLDERID_UserProgramFiles, KF_FLAG_DONT_VERIFY, SHGetKnownFolderPath,
};
use windows::core::GUID;

pub const APP_EXE: &str = "pcdeck.exe";
pub const HOOK_EXE: &str = "pcdeck-hook.exe";
pub const SETUP_EXE: &str = "pcdeck-setup.exe";
pub const SHORTCUT: &str = "pcdeck.lnk";
/// 앱 쪽 제거 정리 인자(SPEC-R6 §2.4 ③ — 앱 `crates/pcdeck/src/app/uninstall_cleanup.rs` 와 같은 값)
pub const ARG_UNINSTALL_CLEANUP: &str = "--uninstall-cleanup";

#[derive(Clone, Debug)]
pub struct Target {
    pub install_dir: PathBuf,
    pub start_menu_dir: PathBuf,
    /// 제거 마지막 화면에 위치만 보인다 — 설치기는 이 폴더를 읽지도 쓰지도 않는다
    pub data_dir: PathBuf,
    /// 제거 임시 사본 폴더(`pcdeck-uninstall-<임의>`)를 만들 곳
    pub temp_base: PathBuf,
    /// 실패 기록 파일을 둘 곳
    pub log_dir: PathBuf,
    pub uninstall_key: String,
    pub run_key: String,
    /// 앱 단일 인스턴스 열쇠(`prod` 또는 `test-<해시>` — 앱 `instance::key_for` 와 같은 규칙)
    pub instance_key: String,
    #[cfg(feature = "test-root")]
    pub test: Option<TestPlace>,
}

#[cfg(feature = "test-root")]
#[derive(Clone, Debug)]
pub struct TestPlace {
    pub root: PathBuf,
    pub reg: String,
    pub claude_home: PathBuf,
}

fn known(id: &GUID) -> Result<PathBuf, i32> {
    // SAFETY: 성공 시 받은 PWSTR 은 NUL 로 끝나는 OS 할당 문자열 — 복사한 뒤 CoTaskMemFree 로 해제하고 다시 쓰지 않는다.
    unsafe {
        match SHGetKnownFolderPath(id, KF_FLAG_DONT_VERIFY, None) {
            Ok(p) => {
                let path = PathBuf::from(OsString::from_wide(p.as_wide()));
                CoTaskMemFree(Some(p.0 as *const core::ffi::c_void));
                Ok(path)
            }
            Err(e) => Err(e.code().0),
        }
    }
}

/// FNV-1a 64 — 앱 `crates/pcdeck/src/instance.rs` 의 `fnv1a` 와 같은 함수(이름 충돌 방지용, 보안 용도 아님).
#[cfg(any(test, feature = "test-root"))]
fn fnv1a(s: &str) -> u64 {
    let mut h: u64 = 0xcbf2_9ce4_8422_2325;
    for b in s.bytes() {
        h ^= u64::from(b);
        h = h.wrapping_mul(0x0100_0000_01b3);
    }
    h
}

/// 시험 모드 앱의 단일 인스턴스 열쇠 — 앱 `instance::key_for(RunMode::Test, PCDECK_HOME)` 과 같은 규칙.
#[cfg(any(test, feature = "test-root"))]
pub fn test_instance_key(data_dir: &std::path::Path) -> String {
    let norm = data_dir.to_string_lossy().trim_end_matches(['\\', '/']).to_lowercase();
    format!("test-{:016x}", fnv1a(&norm))
}

impl Target {
    pub fn production() -> Result<Target, String> {
        let programs = known(&FOLDERID_UserProgramFiles).map_err(|e| format!("known_folder_user_program_files 0x{e:08x}"))?;
        let start_menu = known(&FOLDERID_Programs).map_err(|e| format!("known_folder_programs 0x{e:08x}"))?;
        let local = known(&FOLDERID_LocalAppData).map_err(|e| format!("known_folder_local_app_data 0x{e:08x}"))?;
        let temp = std::env::temp_dir();
        Ok(Target {
            install_dir: programs.join("pcdeck"),
            start_menu_dir: start_menu,
            data_dir: local.join("pcdeck"),
            temp_base: temp.clone(),
            log_dir: temp,
            uninstall_key: crate::reg::UNINSTALL_PROD.to_owned(),
            run_key: crate::reg::RUN_PROD.to_owned(),
            instance_key: "prod".to_owned(),
            #[cfg(feature = "test-root")]
            test: None,
        })
    }

    #[cfg(feature = "test-root")]
    pub fn test_place(root: &std::path::Path, reg: &str) -> Result<Target, String> {
        validate_test_root(root, &std::env::temp_dir())?;
        validate_test_reg(reg)?;
        let data_dir = root.join("data");
        Ok(Target {
            install_dir: root.join("Programs").join("pcdeck"),
            start_menu_dir: root.join("StartMenu").join("Programs"),
            instance_key: test_instance_key(&data_dir),
            data_dir,
            temp_base: root.join("tmp"),
            log_dir: root.join("logs"),
            uninstall_key: format!(r"{reg}\Uninstall\pcdeck"),
            run_key: format!(r"{reg}\Run"),
            test: Some(TestPlace { root: root.to_path_buf(), reg: reg.to_owned(), claude_home: root.join("claude") }),
        })
    }

    pub fn app_exe(&self) -> PathBuf {
        self.install_dir.join(APP_EXE)
    }

    pub fn manifest_path(&self) -> PathBuf {
        self.install_dir.join(crate::manifest::MANIFEST_NAME)
    }

    pub fn shortcut_path(&self) -> PathBuf {
        self.start_menu_dir.join(SHORTCUT)
    }

    /// 앱 단일 인스턴스 뮤텍스 이름(`Local\pcdeck-<열쇠>` — 앱 `instance::acquire` 와 같은 규칙)
    pub fn mutex_name(&self) -> String {
        format!(r"Local\pcdeck-{}", self.instance_key)
    }

    /// 앱 주 창 제목(`pcdeck-main-<열쇠>` — 앱 `instance::main_title`)
    pub fn main_title(&self) -> String {
        format!("pcdeck-main-{}", self.instance_key)
    }

    /// 자동 시작 값의 데이터 = `"<폴더>\pcdeck.exe"`(SPEC-R6 §1 — 따옴표 포함)
    pub fn run_value(&self) -> String {
        format!("\"{}\"", self.app_exe().display())
    }

    /// 새 `pcdeck.exe` 를 띄울 때의 인자(운영 = 없음).
    pub fn app_start_args(&self) -> Vec<String> {
        #[cfg(feature = "test-root")]
        if self.test.is_some() {
            return vec!["--test-mode".to_owned(), "--no-hotkeys".to_owned()];
        }
        Vec::new()
    }

    /// `pcdeck.exe --uninstall-cleanup` 의 인자(운영 = 그 하나뿐 — 앱이 다른 인자와 함께 오면 거부한다).
    pub fn cleanup_args(&self) -> Vec<String> {
        #[cfg(feature = "test-root")]
        if let Some(t) = &self.test {
            return vec![
                ARG_UNINSTALL_CLEANUP.to_owned(),
                "--test-mode".to_owned(),
                format!("--claude-home={}", t.claude_home.display()),
                format!("--test-hkcu={}", t.reg),
            ];
        }
        vec![ARG_UNINSTALL_CLEANUP.to_owned()]
    }

    /// 자식 `pcdeck.exe` 환경 바꾸기: (이름, Some(값) = 넣기 / None = 빼기).
    /// 운영은 개발자 환경의 시험 변수를 뺀다(앱이 "운영인데 PCDECK_HOME 있음" 으로 거부하지 않게).
    pub fn app_env(&self) -> Vec<(String, Option<String>)> {
        #[cfg(feature = "test-root")]
        if self.test.is_some() {
            return vec![
                ("PCDECK_HOME".to_owned(), Some(self.data_dir.display().to_string())),
                ("PCDECK_TEST_MODE".to_owned(), None),
            ];
        }
        vec![("PCDECK_HOME".to_owned(), None), ("PCDECK_TEST_MODE".to_owned(), None)]
    }

    /// 설치기가 자기 사본(제거 ⑤)을 띄울 때 덧붙일 시험 인자(운영 = 없음).
    pub fn setup_test_args(&self) -> Vec<String> {
        #[cfg(feature = "test-root")]
        if let Some(t) = &self.test {
            return vec!["/test-root".to_owned(), t.root.display().to_string(), "/test-reg".to_owned(), t.reg.clone()];
        }
        Vec::new()
    }
}

#[cfg(feature = "test-root")]
pub fn validate_test_root(root: &std::path::Path, temp: &std::path::Path) -> Result<(), String> {
    use std::path::Component;
    if !root.is_absolute() || root.components().any(|c| matches!(c, Component::ParentDir | Component::CurDir)) {
        return Err("test_root_not_absolute".into());
    }
    let lower = |p: &std::path::Path| p.to_string_lossy().trim_end_matches(['\\', '/']).to_lowercase();
    let (r, t) = (lower(root), lower(temp));
    let Some(rest) = r.strip_prefix(&t).and_then(|x| x.strip_prefix('\\')) else {
        return Err("test_root_outside_temp".into());
    };
    if !rest.split('\\').next().is_some_and(|first| first.starts_with("pcdeck-r6-")) {
        return Err("test_root_name".into());
    }
    match crate::fsops::kind(root) {
        Ok(crate::fsops::Kind::Dir) => Ok(()),
        Ok(_) => Err("test_root_not_plain_dir".into()),
        Err(e) => Err(format!("test_root_win32_{e}")),
    }
}

#[cfg(feature = "test-root")]
pub fn validate_test_reg(reg: &str) -> Result<(), String> {
    let ok_prefix = reg.len() > 21 && reg[..21].eq_ignore_ascii_case(r"Software\pcdeck-test-");
    let ok_chars = reg.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'_' || b == b'\\');
    if !ok_prefix || !ok_chars || reg.len() > 120 || reg.ends_with('\\') || reg.contains(r"\\") || reg[21..].contains('\\') {
        return Err("test_reg_shape".into());
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn instance_key_matches_app_rule() {
        // 앱 instance.rs 시험과 같은 성질: 대소문자·끝 구분자 무시, 폴더마다 다름
        let a = test_instance_key(std::path::Path::new(r"C:\Temp\a"));
        assert_eq!(a, test_instance_key(std::path::Path::new(r"c:\temp\A\")));
        assert_ne!(a, test_instance_key(std::path::Path::new(r"C:\Temp\b")));
        assert!(a.starts_with("test-") && a.len() == 21);
    }

    #[test]
    fn production_paths_are_known_folders() {
        let t = Target::production().unwrap();
        assert!(t.install_dir.ends_with(r"Programs\pcdeck"));
        assert!(t.install_dir.is_absolute() && t.start_menu_dir.is_absolute());
        assert_eq!(t.uninstall_key, r"Software\Microsoft\Windows\CurrentVersion\Uninstall\pcdeck");
        assert_eq!(t.run_key, r"Software\Microsoft\Windows\CurrentVersion\Run");
        assert_eq!(t.mutex_name(), r"Local\pcdeck-prod");
        assert_eq!(t.main_title(), "pcdeck-main-prod");
        assert_eq!(t.cleanup_args(), vec!["--uninstall-cleanup".to_owned()]);
        assert!(t.app_start_args().is_empty());
        assert!(t.run_value().starts_with('"') && t.run_value().ends_with(r#"pcdeck.exe""#));
        // 이 시험은 경로를 계산만 한다 — 실제 위치를 열거나 쓰지 않는다
    }

    #[cfg(feature = "test-root")]
    #[test]
    fn test_place_guards() {
        let temp = std::env::temp_dir();
        assert_eq!(validate_test_root(std::path::Path::new(r"C:\Windows"), &temp), Err("test_root_outside_temp".into()));
        assert_eq!(validate_test_root(&temp.join("other"), &temp), Err("test_root_name".into()));
        assert_eq!(validate_test_root(&temp.join("pcdeck-r6-x").join(".."), &temp), Err("test_root_not_absolute".into()));
        assert!(validate_test_reg(r"Software\pcdeck-test-abc_1").is_ok());
        for bad in [
            r"Software\Microsoft\Windows\CurrentVersion",
            r"Software\pcdeck-test-",
            r"Software\pcdeck-test-a\b",
            r"Software\pcdeck-test-a\",
            r"Software\pcdeck-test-a b",
            r"Software\pcdeck-test-a..",
            r"SOFTWARE\pcdeck-test-a\..\..\Microsoft",
        ] {
            assert!(validate_test_reg(bad).is_err(), "{bad}");
        }
    }
}
