//! Windows 알려진 폴더(Known Folder) 조회.
//!
//! 공식 문서 대조(evidence, 2026-11-06 MS Learn `SHGetKnownFolderPath`): 반환 경로는 끝에
//! 역슬래시가 없고, 호출자가 `CoTaskMemFree` 로 해제해야 한다("whether succeeds or not").
//! `windows` 크레이트 래퍼는 실패 시 포인터를 돌려주지 않으므로 실패 경로의 해제는 래퍼에
//! 맡긴다(실패 시 OS 는 보통 NULL 을 준다 — 남는 위험은 실패 1회당 작은 문자열 하나).

use std::ffi::OsString;
use std::os::windows::ffi::OsStringExt;
use std::path::PathBuf;
use windows::Win32::System::Com::CoTaskMemFree;
use windows::Win32::UI::Shell::{
    FOLDERID_LocalAppData, FOLDERID_Profile, FOLDERID_RoamingAppData, KF_FLAG_DEFAULT,
    SHGetKnownFolderPath,
};
use windows::core::GUID;

/// 조회할 수 있는 폴더 (필요한 것만).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum KnownFolder {
    /// `%LOCALAPPDATA%` — 운영 데이터 폴더의 부모 (03 §4.1)
    LocalAppData,
    /// `%APPDATA%` — 시험 격리에서 보호만 한다
    RoamingAppData,
    /// 사용자 프로필 폴더 — `~/.claude` 의 부모
    Profile,
}

impl KnownFolder {
    fn id(self) -> GUID {
        match self {
            KnownFolder::LocalAppData => FOLDERID_LocalAppData,
            KnownFolder::RoamingAppData => FOLDERID_RoamingAppData,
            KnownFolder::Profile => FOLDERID_Profile,
        }
    }
}

/// 실패하면 HRESULT 값을 돌려준다.
pub fn known_folder_path(folder: KnownFolder) -> Result<PathBuf, i32> {
    let id = folder.id();
    // SAFETY: id 는 유효한 GUID 상수이고, 성공 시 받은 PWSTR 은 NUL 로 끝나는 OS 할당 문자열이다.
    // 읽어서 복사한 뒤 바로 CoTaskMemFree 로 해제하며, 그 뒤에는 포인터를 쓰지 않는다.
    unsafe {
        match SHGetKnownFolderPath(&id, KF_FLAG_DEFAULT, None) {
            Ok(pwstr) => {
                let wide = pwstr.as_wide();
                let path = PathBuf::from(OsString::from_wide(wide));
                CoTaskMemFree(Some(pwstr.0 as *const core::ffi::c_void));
                Ok(path)
            }
            Err(e) => Err(e.code().0),
        }
    }
}
