//! 허용 루트·규칙 루트 해석 (MASTERPLAN-R3 D-2, §0 "시험 안전").
//!
//! - **운영**: `%TEMP%` = `GetTempPathW`(+ `GetLongPathNameW` 로 짧은 이름 풀기), `%LOCALAPPDATA%`·`%USERPROFILE%` =
//!   `SHGetKnownFolderPath`(R1 `home::known_folder_path` 재사용 — 환경 변수를 믿지 않음), 시스템 경로 =
//!   `GetSystemWindowsDirectoryW`·`SHGetKnownFolderPath(ProgramFiles/ProgramFilesX86)`.
//! - **시험**(`RunMode::Test`): 규칙 루트를 시험 트리 아래 가짜 프로필로 **반드시** 주입받는다([`StorageRoots::injected`]).
//!   시험 모드에서 운영 해석기([`StorageRoots::resolve_os`])를 부르면 거부한다(§8.2 #1 과 같은 "실패 시 안전한 쪽").
//!   예외 하나 = C-1(2026-11-11 CTO 허용) `--storage-real-roots-readonly`: 운영 루트로 스캔·미리보기만 하고, 이 루트로는
//!   [`StorageRoots::allows_os_changes`] 가 `false` 라 실행·복원·비우기·온라인 전용이 OS 호출 전에 막힌다(차단 연결은 T3·T4,
//!   증서 생성 거부는 `rules::prove_regenerable` 이 이미 한다).
//! - 주입 트리는 실제 `%TEMP%` 안이어야 하고 `%TEMP%\claude` 밖이며 보호 폴더(운영 데이터·`~/.claude`·프로필 자체·그
//!   상위)와 겹치면 안 된다 — 시험이 실수로 진짜 프로필을 규칙 루트로 주입하는 길을 막는다.
//!
//! 항상 제외(D-2): pcdeck 데이터 폴더(시험이면 `PCDECK_HOME`, 운영·실제 읽기면 `%LOCALAPPDATA%\pcdeck` 도), 격리 보관함
//! 폴더([`StorageRoots::exclude`] 로 호출자가 더함 — 설정 `quarantine_root`), `%TEMP%\claude` 와 그 아래(K-49 ①).
//!
//! 공식 문서 대조(learn.microsoft.com, 2026-11-12):
//! - `GetTempPathW`: 환경 변수 `TMP` → `TEMP` → `USERPROFILE` → Windows 폴더 순으로 처음 찾은 경로, **끝에 `\`**, 경로
//!   존재·권한은 확인하지 않음. 반환 = 복사한 길이(NUL 제외), 버퍼가 작으면 필요한 길이, 실패 0. 최대 `MAX_PATH+1`.
//!   문서는 `GetTempPath2` 를 권하지만 그 함수는 Windows 11/Server 2022 부터라 가져오기 표에 넣으면 Windows 10 에서
//!   pcdeck 이 시작하지 못한다 — 차이는 SYSTEM 계정 프로세스뿐(pcdeck 은 사용자 프로세스)이라 D-2 대로 `GetTempPathW`.
//! - `GetLongPathNameW`: 짧은(8.3) 이름을 긴 이름으로. "물결(~)이 없다고 부르지 않아도 된다고 가정하지 말라" → 늘
//!   부른다. 실패(없는 경로 등)는 0 — 그때는 원래 값을 쓴다. 버퍼가 작으면 필요한 길이(NUL 포함)를 돌려준다.

use super::pathguard::{NormPath, PathRefusal, normalize};
use crate::home::{APP_DIR_NAME, KnownFolder, ProtectedRoots, RunMode, known_folder_path};
use std::fmt;
use std::path::{Path, PathBuf};

/// 루트를 어떻게 얻었나.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum RootsOrigin {
    /// 운영 모드 — 알려진 폴더.
    Production,
    /// 시험 모드 + C-1 `--storage-real-roots-readonly` — 운영 루트지만 **변경 금지**.
    RealReadOnly,
    /// 시험 모드 — 시험 트리 주입.
    Injected,
}

/// 시스템이 관리하는 곳(§3.4.1 C — 표시만).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SystemPaths {
    /// 시스템 드라이브 루트(`C:\`) — `pagefile.sys`·`hiberfil.sys`·`swapfile.sys`·`$Recycle.Bin`·`Windows.old` 를 여기서 찾는다.
    pub system_drive: Option<NormPath>,
    /// `%WINDIR%`
    pub windows_dir: Option<NormPath>,
    /// `%ProgramFiles%`·`%ProgramFiles(x86)%`(같으면 하나)
    pub program_files: Vec<NormPath>,
}

/// 저장공간 엔진의 루트 묶음.
#[derive(Clone, Debug)]
pub struct StorageRoots {
    origin: RootsOrigin,
    profile: NormPath,
    local_app_data: NormPath,
    temp: NormPath,
    system: SystemPaths,
    excluded: Vec<NormPath>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum RootsError {
    /// 시험 모드에서 운영 해석기를 불렀다(C-1 읽기 전용 표시 없이).
    ProductionRootsInTestMode,
    /// 운영 모드에서 C-1 읽기 전용 표시를 붙였다(시험 DB 에만 기록한다는 조건 ① 을 지킬 수 없다).
    ReadOnlyFlagOutsideTestMode,
    /// 운영 모드에서 주입을 시도했다.
    InjectionOutsideTestMode,
    /// 주입 트리가 실제 `%TEMP%` 밖·`%TEMP%\claude` 안·보호 폴더와 겹친다·주입 경로가 트리 밖이다.
    InjectedTreeUnsafe(&'static str),
    /// 알려진 폴더·임시 폴더 조회 실패(HRESULT·Win32 번호).
    Os { what: &'static str, code: i64 },
    /// 얻은 경로가 정규화를 통과하지 못했다.
    BadPath { what: &'static str, why: PathRefusal },
}

impl fmt::Display for RootsError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            // 저장공간 엔진 시작 거부 — 로그·콘솔로만 나가는 개발·시험 실행자용 안내(영어, SPEC-R13 D-11)
            RootsError::ProductionRootsInTestMode => f.write_str(
                "[storage start refused] Test mode does not use the real temp, cache or profile folders as cleanup targets. \
                 To fix: test code injects a test tree %TEMP%\\pcdeck-r3\\<run-id> with StorageRoots::injected. \
                 For a read-only measurement of real paths (C-1), run with --storage-real-roots-readonly.",
            ),
            RootsError::ReadOnlyFlagOutsideTestMode => f.write_str(
                "[storage start refused] --storage-real-roots-readonly is for test mode only (--test-mode + PCDECK_HOME). \
                 To fix: for real use, drop the flag; for a measurement, add --test-mode as well.",
            ),
            RootsError::InjectionOutsideTestMode => {
                f.write_str("[storage start refused] Rule roots cannot be injected in production mode (test only).")
            }
            RootsError::InjectedTreeUnsafe(why) => write!(
                f,
                "[storage test refused] The injected test tree broke a safety condition ({why}). To fix: \
                 use a new folder under %TEMP%\\pcdeck-r3\\<run-id> (not inside %TEMP%\\claude, the real profile or the real data folder)."
            ),
            RootsError::Os { what, code } => write!(f, "[storage] {what} lookup failed (code 0x{:08X})", *code as u32),
            RootsError::BadPath { what, why } => write!(f, "[storage] {what} path shape refused ({})", why.code()),
        }
    }
}

impl std::error::Error for RootsError {}

/// 주입 배치. [`InjectedLayout::standard`] 가 `<트리>\profile\…` 표준 모양을 만든다. 시험이 `%TEMP%` 를 프로필 밖으로
/// 두는 경우(규칙 `user_temp` 무효 시험)처럼 다른 배치가 필요하면 칸을 바꾼다 — 모든 칸은 트리 안이어야 한다.
#[derive(Clone, Debug)]
pub struct InjectedLayout {
    pub tree: PathBuf,
    pub profile: PathBuf,
    pub local_app_data: PathBuf,
    pub temp: PathBuf,
    /// 가짜 시스템 드라이브 루트(`pagefile.sys` 등이 놓이는 곳). `Windows`·`Program Files`·`Program Files (x86)` 는 그 아래.
    pub system_drive: PathBuf,
}

impl InjectedLayout {
    /// `<트리>\profile` · `<트리>\profile\AppData\Local` · `<트리>\profile\AppData\Local\Temp` · `<트리>\system`.
    pub fn standard(tree: &Path) -> InjectedLayout {
        let profile = tree.join("profile");
        let local = profile.join("AppData").join("Local");
        InjectedLayout {
            tree: tree.to_path_buf(),
            temp: local.join("Temp"),
            local_app_data: local,
            profile,
            system_drive: tree.join("system"),
        }
    }
}

fn norm(what: &'static str, p: &Path) -> Result<NormPath, RootsError> {
    normalize(p).map_err(|why| RootsError::BadPath { what, why })
}

impl StorageRoots {
    /// 운영 해석기. `real_readonly` = C-1 `--storage-real-roots-readonly`.
    /// - 운영 모드 + 표시 없음 → 운영 루트
    /// - 시험 모드 + 표시 → 운영 루트, 변경 금지(`RealReadOnly`)
    /// - 시험 모드 + 표시 없음 → 거부(주입해야 함) / 운영 모드 + 표시 → 거부
    ///
    /// `data_home` = 이 실행의 데이터 폴더(`DataHome::root`) — 항상 제외.
    pub fn resolve_os(mode: RunMode, real_readonly: bool, data_home: &Path) -> Result<StorageRoots, RootsError> {
        let origin = match (mode, real_readonly) {
            (RunMode::Production, false) => RootsOrigin::Production,
            (RunMode::Test, true) => RootsOrigin::RealReadOnly,
            (RunMode::Test, false) => return Err(RootsError::ProductionRootsInTestMode),
            (RunMode::Production, true) => return Err(RootsError::ReadOnlyFlagOutsideTestMode),
        };
        let known = |f: KnownFolder, what: &'static str| {
            known_folder_path(f).map_err(|hr| RootsError::Os { what, code: i64::from(hr) })
        };
        let profile = norm("profile", &known(KnownFolder::Profile, "FOLDERID_Profile")?)?;
        let local_app_data = norm("local_app_data", &known(KnownFolder::LocalAppData, "FOLDERID_LocalAppData")?)?;
        let temp = norm("temp", &os_temp_dir()?)?;
        let system = os_system_paths();
        let mut roots = StorageRoots { origin, profile, local_app_data, temp, system, excluded: Vec::new() };
        let prod_data = roots.local_app_data.join(APP_DIR_NAME).map_err(|why| RootsError::BadPath { what: "app_dir", why })?;
        roots.exclude_norm(prod_data);
        roots.exclude(data_home);
        roots.exclude_temp_claude();
        Ok(roots)
    }

    /// 시험 주입(시험 모드 전용). 트리는 실제 `%TEMP%` 안·`%TEMP%\claude` 밖·보호 폴더와 겹치지 않아야 하고, 배치의 모든
    /// 칸은 트리 안이어야 한다. 폴더를 만들지 않는다(시험이 만든다).
    pub fn injected(mode: RunMode, layout: &InjectedLayout, data_home: &Path) -> Result<StorageRoots, RootsError> {
        if mode != RunMode::Test {
            return Err(RootsError::InjectionOutsideTestMode);
        }
        let tree = norm("tree", &layout.tree)?;
        let real_temp = norm("temp", &os_temp_dir()?)?;
        if !tree.is_within(&real_temp) || tree == real_temp {
            return Err(RootsError::InjectedTreeUnsafe("tree_not_under_real_temp"));
        }
        let claude = real_temp.join("claude").map_err(|why| RootsError::BadPath { what: "temp_claude", why })?;
        if tree.is_within(&claude) {
            return Err(RootsError::InjectedTreeUnsafe("tree_under_temp_claude"));
        }
        let protected = ProtectedRoots::from_os().map_err(|_| RootsError::Os { what: "ProtectedRoots", code: 0 })?;
        if protected.conflicts(tree.as_path()) {
            return Err(RootsError::InjectedTreeUnsafe("tree_overlaps_protected"));
        }
        let inside = |what: &'static str, p: &Path| -> Result<NormPath, RootsError> {
            let n = norm(what, p)?;
            if n.is_within(&tree) { Ok(n) } else { Err(RootsError::InjectedTreeUnsafe("layout_path_outside_tree")) }
        };
        let system_drive = inside("system_drive", &layout.system_drive)?;
        let windows_dir = system_drive.join("Windows").map_err(|why| RootsError::BadPath { what: "windows", why })?;
        let pf = system_drive.join("Program Files").map_err(|why| RootsError::BadPath { what: "pf", why })?;
        let pf86 = system_drive.join("Program Files (x86)").map_err(|why| RootsError::BadPath { what: "pf86", why })?;
        let mut roots = StorageRoots {
            origin: RootsOrigin::Injected,
            profile: inside("profile", &layout.profile)?,
            local_app_data: inside("local_app_data", &layout.local_app_data)?,
            temp: inside("temp", &layout.temp)?,
            system: SystemPaths { system_drive: Some(system_drive), windows_dir: Some(windows_dir), program_files: vec![pf, pf86] },
            excluded: Vec::new(),
        };
        roots.exclude(data_home);
        roots.exclude_temp_claude();
        Ok(roots)
    }

    fn exclude_temp_claude(&mut self) {
        if let Ok(c) = self.temp.join("claude") {
            self.exclude_norm(c);
        }
    }

    /// 항상 제외 목록에 더한다(격리 보관함 폴더 등). 정규화되지 않는 경로는 무시한다(그런 곳은 어차피 스캔이 닿지 않음).
    pub fn exclude(&mut self, p: &Path) {
        if let Ok(n) = normalize(p) {
            self.exclude_norm(n);
        }
    }

    fn exclude_norm(&mut self, n: NormPath) {
        if !self.excluded.contains(&n) {
            self.excluded.push(n);
        }
    }

    pub fn origin(&self) -> RootsOrigin {
        self.origin
    }

    /// 이 루트로 파일·속성을 바꾸는 동작을 해도 되는가(C-1 실제 읽기 모드면 `false` — 실행 경로가 OS 호출 전에 거부).
    pub fn allows_os_changes(&self) -> bool {
        self.origin != RootsOrigin::RealReadOnly
    }

    pub fn profile(&self) -> &NormPath {
        &self.profile
    }

    pub fn local_app_data(&self) -> &NormPath {
        &self.local_app_data
    }

    pub fn temp(&self) -> &NormPath {
        &self.temp
    }

    pub fn system(&self) -> &SystemPaths {
        &self.system
    }

    pub fn excluded(&self) -> &[NormPath] {
        &self.excluded
    }

    /// `p` 가 항상 제외 목록 안(같음 포함)인가.
    pub fn is_excluded(&self, p: &NormPath) -> bool {
        self.excluded.iter().any(|ex| p.is_within(ex))
    }

    /// §3.4.1 `user_temp`: `%TEMP%` 가 사용자 프로필 밖이면 규칙 무효. `%TEMP%` 가 프로필 자체여도 무효(프로필 전체가
    /// "임시 폴더 최상위 항목" 이 되면 안 된다).
    pub fn user_temp_valid(&self) -> bool {
        self.temp.is_within(&self.profile) && self.temp != self.profile
    }

    /// 정리 대상의 기본 허용 루트(F-03.7) — 프로필·`%TEMP%`. 사용자가 고른 폴더·등록된 클라우드 루트는 호출자가 더한다.
    pub fn base_allowed(&self) -> Vec<NormPath> {
        let mut v = vec![self.profile.clone()];
        if !self.temp.is_within(&self.profile) {
            v.push(self.temp.clone());
        }
        v
    }
}

/// `GetTempPathW` → `GetLongPathNameW` → 끝 `\` 제거.
fn os_temp_dir() -> Result<PathBuf, RootsError> {
    use std::ffi::OsString;
    use std::os::windows::ffi::OsStringExt;
    use windows::Win32::Storage::FileSystem::{GetLongPathNameW, GetTempPathW};
    use windows::core::PCWSTR;

    let mut buf = vec![0u16; 300];
    // SAFETY: buf 는 쓰기 가능한 300 칸(문서상 최대 MAX_PATH+1 = 261).
    let n = unsafe { GetTempPathW(Some(&mut buf)) } as usize;
    if n == 0 || n >= buf.len() {
        return Err(RootsError::Os { what: "GetTempPathW", code: n as i64 });
    }
    let mut short: Vec<u16> = buf[..n].to_vec();
    short.push(0);
    let mut cap = 1024usize;
    let long = loop {
        let mut out = vec![0u16; cap];
        // SAFETY: short 는 NUL 로 끝나는 UTF-16, out 은 cap 칸 쓰기 가능한 버퍼.
        let m = unsafe { GetLongPathNameW(PCWSTR(short.as_ptr()), Some(&mut out)) } as usize;
        if m == 0 {
            break buf[..n].to_vec(); // 없는 경로 등 — 원래 값(문서: 실패 0)
        }
        if m < cap {
            break out[..m].to_vec();
        }
        if m > 32_768 {
            break buf[..n].to_vec();
        }
        cap = m + 1;
    };
    let mut p = long;
    while p.len() > 3 && p.last() == Some(&u16::from(b'\\')) {
        p.pop();
    }
    Ok(PathBuf::from(OsString::from_wide(&p)))
}

fn os_system_paths() -> SystemPaths {
    use std::ffi::OsString;
    use std::os::windows::ffi::OsStringExt;
    use windows::Win32::System::Com::CoTaskMemFree;
    use windows::Win32::System::SystemInformation::GetSystemWindowsDirectoryW;
    use windows::Win32::UI::Shell::{FOLDERID_ProgramFiles, FOLDERID_ProgramFilesX86, KF_FLAG_DEFAULT, SHGetKnownFolderPath};

    let mut buf = [0u16; 512];
    // SAFETY: buf 는 쓰기 가능한 512 칸.
    let n = unsafe { GetSystemWindowsDirectoryW(Some(&mut buf)) } as usize;
    let windows_dir = (n > 0 && n < buf.len())
        .then(|| PathBuf::from(OsString::from_wide(&buf[..n])))
        .and_then(|p| normalize(&p).ok());
    let system_drive = windows_dir.as_ref().map(NormPath::drive_root);
    let mut program_files: Vec<NormPath> = Vec::new();
    for id in [FOLDERID_ProgramFiles, FOLDERID_ProgramFilesX86] {
        // SAFETY: R1 home::known_folder 와 같은 사용 — 성공 시 받은 문자열을 복사한 뒤 바로 CoTaskMemFree.
        let got = unsafe {
            match SHGetKnownFolderPath(&id, KF_FLAG_DEFAULT, None) {
                Ok(pwstr) => {
                    let path = PathBuf::from(OsString::from_wide(pwstr.as_wide()));
                    CoTaskMemFree(Some(pwstr.0 as *const core::ffi::c_void));
                    Some(path)
                }
                Err(_) => None,
            }
        };
        if let Some(n) = got.and_then(|p| normalize(&p).ok())
            && !program_files.contains(&n)
        {
            program_files.push(n);
        }
    }
    SystemPaths { system_drive, windows_dir, program_files }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn production_resolver_refused_in_test_mode_and_flag_refused_in_production() {
        let home = std::env::temp_dir().join("pcdeck-r3-unit-home");
        assert_eq!(
            StorageRoots::resolve_os(RunMode::Test, false, &home).unwrap_err(),
            RootsError::ProductionRootsInTestMode
        );
        assert_eq!(
            StorageRoots::resolve_os(RunMode::Production, true, &home).unwrap_err(),
            RootsError::ReadOnlyFlagOutsideTestMode
        );
        let l = InjectedLayout::standard(&std::env::temp_dir().join("pcdeck-r3").join("unit"));
        assert_eq!(StorageRoots::injected(RunMode::Production, &l, &home).unwrap_err(), RootsError::InjectionOutsideTestMode);
        // 거부 문구에는 해제 방법이 있다(차단 래치 플레이북)
        assert!(RootsError::ProductionRootsInTestMode.to_string().contains("To fix"));
    }

    #[test]
    fn real_readonly_resolves_os_roots_but_forbids_changes() {
        let home = std::env::temp_dir().join("pcdeck-r3-unit-home");
        let r = StorageRoots::resolve_os(RunMode::Test, true, &home).unwrap();
        assert_eq!(r.origin(), RootsOrigin::RealReadOnly);
        assert!(!r.allows_os_changes());
        assert!(r.local_app_data().is_within(r.profile()), "보통 Windows 배치");
        let claude = r.temp().join("claude").unwrap();
        assert!(r.is_excluded(&claude));
        assert!(r.is_excluded(&claude.join("x").unwrap()));
        assert!(!r.temp().as_str().ends_with('\\'));
        assert!(r.system().windows_dir.is_some());
    }
}
