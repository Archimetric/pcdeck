//! 시작 메뉴 바로 가기 `pcdeck.lnk` — `IShellLinkW` 로 만들고 `IPersistFile::Save` 로 저장, 읽기는 `IPersistFile::Load` +
//! `IShellLinkW::GetPath(SLGP_RAWPATH)`(SPEC-R6 §1 표). 지우기는 `fsops::remove_file_checked` — 대상이 우리 `pcdeck.exe` 일 때만
//! (제거 ④ `[R-4]`, 판정은 부르는 쪽).
//!
//! COM 은 부르는 스레드에서 단일 스레드 아파트로 시작·끝낸다(작업 스레드 하나에서만 부른다).

use crate::fsops::wide;
use std::path::Path;
use windows::Win32::System::Com::{
    CLSCTX_INPROC_SERVER, COINIT_APARTMENTTHREADED, CoCreateInstance, CoInitializeEx, CoUninitialize, IPersistFile, STGM_READ,
};
use windows::Win32::UI::Shell::{IShellLinkW, SLGP_RAWPATH, ShellLink};
use windows::core::{Interface, PCWSTR};

/// 이 값이 살아 있는 동안 이 스레드의 COM 이 켜져 있다.
pub struct Com(bool);

impl Com {
    pub fn init() -> Com {
        let hr = unsafe { CoInitializeEx(None, COINIT_APARTMENTTHREADED) };
        Com(hr.is_ok())
    }
}

impl Drop for Com {
    fn drop(&mut self) {
        if self.0 {
            unsafe { CoUninitialize() };
        }
    }
}

fn hr(e: &windows::core::Error) -> u32 {
    e.code().0 as u32
}

/// `lnk` 에 `target`(작업 폴더 = 대상의 폴더)을 가리키는 바로 가기를 저장한다(있으면 덮어씀 — 부르는 쪽이 "우리 것" 판정 뒤에만 부른다).
pub fn create(lnk: &Path, target: &Path) -> Result<(), u32> {
    let link: IShellLinkW = unsafe { CoCreateInstance(&ShellLink, None, CLSCTX_INPROC_SERVER) }.map_err(|e| hr(&e))?;
    let t = wide(target);
    unsafe { link.SetPath(PCWSTR(t.as_ptr())) }.map_err(|e| hr(&e))?;
    if let Some(dir) = target.parent() {
        let d = wide(dir);
        unsafe { link.SetWorkingDirectory(PCWSTR(d.as_ptr())) }.map_err(|e| hr(&e))?;
    }
    let file: IPersistFile = link.cast().map_err(|e| hr(&e))?;
    let l = wide(lnk);
    unsafe { file.Save(PCWSTR(l.as_ptr()), true) }.map_err(|e| hr(&e))
}

/// 바로 가기가 가리키는 경로(환경 변수 확장 없이 저장된 그대로). 읽지 못하면 `None`.
pub fn target_of(lnk: &Path) -> Option<String> {
    let link: IShellLinkW = unsafe { CoCreateInstance(&ShellLink, None, CLSCTX_INPROC_SERVER) }.ok()?;
    let file: IPersistFile = link.cast().ok()?;
    let l = wide(lnk);
    unsafe { file.Load(PCWSTR(l.as_ptr()), STGM_READ) }.ok()?;
    let mut buf = [0u16; 1024];
    unsafe { link.GetPath(&mut buf, std::ptr::null_mut(), SLGP_RAWPATH.0 as u32) }.ok()?;
    let end = buf.iter().position(|&u| u == 0).unwrap_or(buf.len());
    Some(String::from_utf16_lossy(&buf[..end]))
}

/// 바로 가기가 우리 `pcdeck.exe` 를 가리키는가(대소문자 무시 — Windows 경로).
pub fn points_to(lnk: &Path, exe: &Path) -> bool {
    target_of(lnk).is_some_and(|t| t.eq_ignore_ascii_case(&exe.display().to_string()))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::test_dir::TestDir;

    #[test]
    fn create_and_read_back() {
        let _com = Com::init();
        let d = TestDir::new("pcdeck-setup-tests", "lnk dir");
        let exe = d.path().join("app dir").join("pcdeck.exe");
        std::fs::create_dir_all(exe.parent().unwrap()).unwrap();
        std::fs::write(&exe, b"MZ").unwrap();
        let lnk = d.path().join("pcdeck.lnk");
        create(&lnk, &exe).unwrap();
        assert!(points_to(&lnk, &exe));
        assert!(!points_to(&lnk, &d.path().join("other.exe")));
        assert_eq!(target_of(&d.path().join("missing.lnk")), None);
    }
}
