//! 실제 뒷단 — 레지스트리(읽기: HKCU·HKLM 의 Run 계열·`StartupApproved` / 쓰기: HKCU `StartupApproved\Run`·`StartupFolder` 두 곳뿐),
//! 시작 폴더(`SHGetKnownFolderPath`), 바로 가기·폴더 열기·버전 정보([`shell`]).
//!
//! **쓰기 한 곳**: [`StartupBackend::write_approved`] 는 [`UserSlot`] 만 받고, 그 자리는 이 파일의 HKCU 상수 두 개로만 바뀐다 — HKLM 핸들은
//! 읽기(`KEY_QUERY_VALUE`)로만 연다. 값을 지우는 호출은 이 파일에 없다. 일반 `cargo test` 는 이 뒷단으로 **읽기만** 한다(실제 쓰기 왕복은
//! 시험 기능 `test-real-hkcu` 전용 예제 `examples/startup_roundtrip` — 시험 계정에서만).
//!
//! ## 공식 문서 (learn.microsoft.com, 2026-11-30 대조)
//! - `RegOpenKeyExW(root, sub, 0, KEY_QUERY_VALUE | KEY_WOW64_64KEY/32KEY, &key)`: 키가 없으면 `ERROR_FILE_NOT_FOUND`(2) — R9 와 같이
//!   `ERROR_PATH_NOT_FOUND`(3)도 "없음"으로 본다. "Accessing an Alternate Registry View": 64비트 프로세스가 32비트 보기(= WOW6432Node)를
//!   보려면 `KEY_WOW64_32KEY`(0x0200), `Wow6432Node` 를 경로로 직접 쓰지 말 것 → HKLM `Run32` 는 같은 `Run` 경로를 32비트 보기로 연다.
//! - `RegEnumValueW(key, i, name, &cch, NULL, &type, data, &cb)`: 이름 버퍼는 NUL 포함 크기(값 이름 상한 16,383자), 반환 `cch` 는 NUL
//!   제외. 데이터 버퍼가 작으면 `ERROR_MORE_DATA` + 필요한 바이트 수, 끝이면 `ERROR_NO_MORE_ITEMS`. 값 순서는 정해져 있지 않다.
//! - `RegCreateKeyExW(..., KEY_SET_VALUE, ...)` + `RegSetValueExW(key, name, 0, REG_BINARY, bytes)`: R9-API-EVIDENCE 와 같은 문서.
//! - "Run and RunOnce Registry Keys": HKCU·HKLM `Run`/`RunOnce` 값 = 명령줄(260자 이하). `Policies\Explorer\Run`·`StartupApproved` 는
//!   이 문서에 없다(R12-DOC-EVIDENCE #13·#14a — `StartupApproved` 는 **문서 없음**, S-19 실측 대기, [`super::model`] 머리 주석).
//! - KNOWNFOLDERID: `FOLDERID_Startup` = `{B97D20BB-…}`(PERUSER), `FOLDERID_CommonStartup` = `{82A5EA35-…}`(COMMON). `SHGetKnownFolderPath`
//!   의 결과는 성공·실패와 관계없이 `CoTaskMemFree` 로 푼다, 끝 역슬래시 없음. `KF_FLAG_DONT_VERIFY` = 폴더 존재 확인·생성을 하지 않는다.
//! - `ExpandEnvironmentStringsW(src, dst, n)`: 반환 = NUL 포함 글자 수, 버퍼가 작으면 필요한 크기, 실패 0. 모르는 변수는 그대로 남는다.
//! - `GetDriveTypeW(root)`: 루트는 끝 역슬래시 필수. 0 UNKNOWN·1 NO_ROOT_DIR·2 REMOVABLE·3 FIXED·4 REMOTE·5 CDROM·6 RAMDISK.
//!   (`DRIVE_FIXED` 상수는 `Win32_System_WindowsProgramming` 기능에 있어 켜지 않고 [`DriveKind::from_win32`] 에 값으로 둔다.)

mod shell;

use super::backend::{BackendError, Shortcut, StartupBackend};
use super::model::{ApprovedSlot, DriveKind, Location, RawValue, UserSlot};
use windows::Win32::Foundation::{ERROR_FILE_NOT_FOUND, ERROR_MORE_DATA, ERROR_NO_MORE_ITEMS, ERROR_PATH_NOT_FOUND, ERROR_SUCCESS, WIN32_ERROR};
use windows::Win32::System::Registry::{
    HKEY, HKEY_CURRENT_USER, HKEY_LOCAL_MACHINE, KEY_QUERY_VALUE, KEY_SET_VALUE, KEY_WOW64_32KEY, KEY_WOW64_64KEY, REG_BINARY,
    REG_OPTION_NON_VOLATILE, REG_SAM_FLAGS, RegCloseKey, RegCreateKeyExW, RegEnumValueW, RegOpenKeyExW, RegSetValueExW,
};
use windows::core::{PCWSTR, PWSTR};

const RUN: &str = r"Software\Microsoft\Windows\CurrentVersion\Run";
const RUN_ONCE: &str = r"Software\Microsoft\Windows\CurrentVersion\RunOnce";
const POLICY_RUN: &str = r"Software\Microsoft\Windows\CurrentVersion\Policies\Explorer\Run";
const APPROVED_RUN: &str = r"Software\Microsoft\Windows\CurrentVersion\Explorer\StartupApproved\Run";
const APPROVED_RUN32: &str = r"Software\Microsoft\Windows\CurrentVersion\Explorer\StartupApproved\Run32";
const APPROVED_FOLDER: &str = r"Software\Microsoft\Windows\CurrentVersion\Explorer\StartupApproved\StartupFolder";

/// 값 하나의 데이터 상한(1 MiB — 넘으면 그 자리를 읽지 못함으로 본다).
const MAX_DATA: usize = 1 << 20;
/// 한 키에서 읽는 값 수 상한.
const MAX_VALUES: u32 = 10_000;
/// 값 이름 버퍼(16,383자 + NUL — 문서의 값 이름 상한).
const NAME_CHARS: usize = 16_384;

/// 실제 뒷단(상태 없음).
#[derive(Clone, Copy, Debug, Default)]
pub struct WinStartupBackend;

pub(crate) fn wide(s: &str) -> Vec<u16> {
    s.encode_utf16().chain(std::iter::once(0)).collect()
}

fn os(rc: WIN32_ERROR) -> BackendError {
    BackendError::Os(rc.0)
}

fn is_absent(rc: WIN32_ERROR) -> bool {
    rc == ERROR_FILE_NOT_FOUND || rc == ERROR_PATH_NOT_FOUND
}

/// 레지스트리 자리 → (루트, 경로, 보기).
fn run_place(loc: Location) -> Option<(HKEY, &'static str, REG_SAM_FLAGS)> {
    Some(match loc {
        Location::HkcuRun => (HKEY_CURRENT_USER, RUN, KEY_WOW64_64KEY),
        Location::HkcuRunOnce => (HKEY_CURRENT_USER, RUN_ONCE, KEY_WOW64_64KEY),
        Location::HkcuPolicyRun => (HKEY_CURRENT_USER, POLICY_RUN, KEY_WOW64_64KEY),
        Location::HklmRun => (HKEY_LOCAL_MACHINE, RUN, KEY_WOW64_64KEY),
        Location::HklmRun32 => (HKEY_LOCAL_MACHINE, RUN, KEY_WOW64_32KEY),
        Location::HklmRunOnce => (HKEY_LOCAL_MACHINE, RUN_ONCE, KEY_WOW64_64KEY),
        Location::HklmPolicyRun => (HKEY_LOCAL_MACHINE, POLICY_RUN, KEY_WOW64_64KEY),
        Location::UserFolder | Location::CommonFolder => return None,
    })
}

fn approved_place(slot: ApprovedSlot) -> (HKEY, &'static str) {
    match slot {
        ApprovedSlot::HkcuRun => (HKEY_CURRENT_USER, APPROVED_RUN),
        ApprovedSlot::HkcuFolder => (HKEY_CURRENT_USER, APPROVED_FOLDER),
        ApprovedSlot::HklmRun => (HKEY_LOCAL_MACHINE, APPROVED_RUN),
        ApprovedSlot::HklmRun32 => (HKEY_LOCAL_MACHINE, APPROVED_RUN32),
        ApprovedSlot::HklmFolder => (HKEY_LOCAL_MACHINE, APPROVED_FOLDER),
    }
}

/// 쓰기 자리 — HKCU 두 곳뿐(M-4 고정 대응표).
fn user_place(slot: UserSlot) -> &'static str {
    match slot {
        UserSlot::Run => APPROVED_RUN,
        UserSlot::Folder => APPROVED_FOLDER,
    }
}

/// 연 키 — drop 에서 닫는다.
struct Key(HKEY);

impl Drop for Key {
    fn drop(&mut self) {
        // SAFETY: RegOpenKeyExW·RegCreateKeyExW 가 준 유효한 키이고 한 번만 닫는다.
        unsafe {
            let _ = RegCloseKey(self.0);
        }
    }
}

/// 키를 읽기로 연다. 없으면 `Ok(None)`.
fn open_read(root: HKEY, path: &str, view: REG_SAM_FLAGS) -> Result<Option<Key>, BackendError> {
    let sub = wide(path);
    let mut key = HKEY::default();
    // SAFETY: NUL 로 끝나는 UTF-16 경로, 읽기 권한만, 결과 핸들은 Key 가 닫는다.
    let rc = unsafe { RegOpenKeyExW(root, PCWSTR(sub.as_ptr()), Some(0), KEY_QUERY_VALUE | view, &mut key) };
    if is_absent(rc) {
        return Ok(None);
    }
    if rc != ERROR_SUCCESS {
        return Err(os(rc));
    }
    Ok(Some(Key(key)))
}

/// 키의 모든 값.
fn enum_values(root: HKEY, path: &str, view: REG_SAM_FLAGS) -> Result<Vec<(String, RawValue)>, BackendError> {
    let Some(key) = open_read(root, path, view)? else { return Ok(Vec::new()) };
    let mut out = Vec::new();
    let mut name = vec![0u16; NAME_CHARS];
    let mut data = vec![0u8; 4096];
    let mut index = 0u32;
    let mut retries = 0u32;
    while index < MAX_VALUES {
        let mut cch = u32::try_from(name.len()).map_err(|_| BackendError::BadArgument)?;
        let mut cb = u32::try_from(data.len()).map_err(|_| BackendError::BadArgument)?;
        let mut ty = 0u32;
        // SAFETY: 이름 버퍼 cch 글자, 데이터 버퍼 cb 바이트 — 둘 다 지역 Vec 이고 크기를 그대로 넘긴다. 예약 인자는 NULL(문서).
        let rc = unsafe {
            RegEnumValueW(key.0, index, Some(PWSTR(name.as_mut_ptr())), &mut cch, None, Some(&mut ty), Some(data.as_mut_ptr()), Some(&mut cb))
        };
        if rc == ERROR_NO_MORE_ITEMS {
            break;
        }
        if rc == ERROR_MORE_DATA {
            retries += 1;
            let need = (cb as usize).max(data.len() * 2);
            if retries > 4 || need > MAX_DATA {
                return Err(os(rc));
            }
            data.resize(need, 0);
            continue;
        }
        if rc != ERROR_SUCCESS {
            return Err(os(rc));
        }
        retries = 0;
        let n = (cch as usize).min(name.len());
        let value_name = String::from_utf16_lossy(&name[..n]);
        let len = (cb as usize).min(data.len());
        out.push((value_name, RawValue { reg_type: ty, data: data[..len].to_vec() }));
        index += 1;
    }
    Ok(out)
}

impl StartupBackend for WinStartupBackend {
    fn run_values(&self, location: Location) -> Result<Vec<(String, RawValue)>, BackendError> {
        let (root, path, view) = run_place(location).ok_or(BackendError::BadArgument)?;
        enum_values(root, path, view)
    }

    fn approved_values(&self, slot: ApprovedSlot) -> Result<Vec<(String, RawValue)>, BackendError> {
        let (root, path) = approved_place(slot);
        enum_values(root, path, KEY_WOW64_64KEY)
    }

    fn write_approved(&self, slot: UserSlot, name: &str, data: &[u8]) -> Result<(), BackendError> {
        if name.is_empty() || name.contains('\0') || data.is_empty() || data.len() > super::model::MAX_LEN {
            return Err(BackendError::BadArgument);
        }
        let sub = wide(user_place(slot));
        let value_name = wide(name);
        let mut key = HKEY::default();
        // SAFETY: HKCU 아래 고정 경로를 쓰기 권한(값 설정)만으로 열거나 만든다. 결과 핸들은 Key 가 닫는다.
        let rc = unsafe {
            RegCreateKeyExW(
                HKEY_CURRENT_USER,
                PCWSTR(sub.as_ptr()),
                Some(0),
                PCWSTR::null(),
                REG_OPTION_NON_VOLATILE,
                KEY_SET_VALUE,
                None,
                &mut key,
                None,
            )
        };
        if rc != ERROR_SUCCESS {
            return Err(os(rc));
        }
        let key = Key(key);
        // SAFETY: 열린 키, NUL 로 끝나는 값 이름, 바이트 조각(REG_BINARY).
        let rc = unsafe { RegSetValueExW(key.0, PCWSTR(value_name.as_ptr()), Some(0), REG_BINARY, Some(data)) };
        if rc != ERROR_SUCCESS {
            return Err(os(rc));
        }
        Ok(())
    }

    fn folder_path(&self, location: Location) -> Option<String> {
        match location {
            Location::UserFolder => shell::known_folder(&windows::Win32::UI::Shell::FOLDERID_Startup),
            Location::CommonFolder => shell::known_folder(&windows::Win32::UI::Shell::FOLDERID_CommonStartup),
            _ => None,
        }
    }

    fn folder_files(&self, folder: &str) -> Result<Vec<String>, BackendError> {
        let rd = std::fs::read_dir(folder).map_err(|e| BackendError::Os(e.raw_os_error().map_or(0, |c| c as u32)))?;
        let mut out = Vec::new();
        for entry in rd.flatten() {
            if entry.file_type().is_ok_and(|t| t.is_file()) {
                out.push(entry.file_name().to_string_lossy().into_owned());
            }
            if out.len() >= MAX_VALUES as usize {
                break;
            }
        }
        Ok(out)
    }

    fn read_shortcut(&self, path: &str) -> Result<Shortcut, BackendError> {
        shell::read_shortcut(path)
    }

    fn expand(&self, text: &str) -> Option<String> {
        shell::expand(text)
    }

    fn drive_kind(&self, root: &str) -> DriveKind {
        let w = wide(root);
        // SAFETY: NUL 로 끝나는 루트 경로(끝 역슬래시 포함 — 부르는 쪽 `model::locality` 가 `X:\` 꼴로만 만든다).
        DriveKind::from_win32(unsafe { windows::Win32::Storage::FileSystem::GetDriveTypeW(PCWSTR(w.as_ptr())) })
    }

    fn is_file(&self, path: &str) -> bool {
        std::fs::metadata(path).is_ok_and(|m| m.is_file())
    }

    fn company_name(&self, path: &str) -> Option<String> {
        shell::company_name(path)
    }

    fn search_dirs(&self) -> Vec<String> {
        shell::search_dirs()
    }

    fn open_folder_select(&self, path: &str) -> Result<(), BackendError> {
        shell::open_folder_select(path)
    }

    fn user_terms(&self) -> Vec<String> {
        let mut terms = Vec::new();
        if let Ok(u) = std::env::var("USERNAME") {
            terms.push(u);
        }
        if let Some(profile) = shell::known_folder(&windows::Win32::UI::Shell::FOLDERID_Profile)
            && let Some(last) = profile.rsplit('\\').next()
        {
            terms.push(last.to_owned());
        }
        // R12-T8 (구현 검토 R12I-L2 · AC-108): 기기 이름도 가린다. 하드웨어 식별 조회 API(검사기 HARDWARE_ID — 허용 파일 밖) 대신 같은
        // 프로세스 환경 변수(로그온 때 Windows 가 채운 NetBIOS 이름)를 읽는다 — 네트워크 없음.
        if let Ok(c) = std::env::var("COMPUTERNAME") {
            terms.push(c);
        }
        terms.retain(|t| t.chars().count() >= 2);
        terms.dedup_by(|a, b| a.eq_ignore_ascii_case(b));
        terms
    }

    fn self_exe(&self) -> Option<String> {
        std::env::current_exe().ok().map(|p| p.to_string_lossy().into_owned())
    }

    fn long_path(&self, path: &str) -> Option<String> {
        crate::protect::static_judge::long_path_name(path)
    }

    fn running_image_paths(&self, file_name: &str) -> Vec<String> {
        crate::modes::win::procs::image_paths_named(file_name)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn write_arguments_are_checked_before_any_os_call() {
        let b = WinStartupBackend;
        assert_eq!(b.write_approved(UserSlot::Run, "", &[3, 0, 0, 0]), Err(BackendError::BadArgument));
        assert_eq!(b.write_approved(UserSlot::Run, "a\0b", &[3, 0, 0, 0]), Err(BackendError::BadArgument));
        assert_eq!(b.write_approved(UserSlot::Folder, "x.lnk", &[]), Err(BackendError::BadArgument));
        assert_eq!(b.write_approved(UserSlot::Folder, "x.lnk", &[3; 65]), Err(BackendError::BadArgument));
    }

    #[test]
    fn places_are_fixed() {
        assert!(run_place(Location::UserFolder).is_none() && run_place(Location::CommonFolder).is_none());
        assert_eq!(user_place(UserSlot::Run), APPROVED_RUN);
        assert_eq!(user_place(UserSlot::Folder), APPROVED_FOLDER);
        assert_eq!(run_place(Location::HklmRun32).map(|p| (p.1, p.2)), Some((RUN, KEY_WOW64_32KEY)));
    }
}
