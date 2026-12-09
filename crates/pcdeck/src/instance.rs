//! 단일 인스턴스 — 이름 있는 뮤텍스로 판정하고, 두 번째 실행은 기존 인스턴스의 주 창에 신호를 보낸 뒤 끝난다.
//!
//! - 뮤텍스 이름은 실행 모드와 데이터 폴더로 정한다: 운영 = `Local\pcdeck-prod`,
//!   시험 = `Local\pcdeck-test-<데이터 폴더 해시>`. 시험 실행이 운영 인스턴스(또는 다른 시험 폴더)와
//!   서로 막지 않게 하기 위해서다.
//! - 신호 = 주 창(클래스 `pcdeck-main`, 제목 `pcdeck-main-<키>`)에 등록 메시지 `pcdeck-second-instance` 게시.
//!   기존 인스턴스는 사용자가 숨긴 막대를 다시 보인다(실행 = "보여 줘" 라는 뜻으로 본다).

use crate::win;
use pcdeck_core::home::RunMode;
use std::path::Path;
use windows::Win32::Foundation::{CloseHandle, ERROR_ALREADY_EXISTS, HANDLE, LPARAM, WPARAM};
use windows::Win32::System::Threading::CreateMutexW;
use windows::Win32::UI::WindowsAndMessaging::{FindWindowW, PostMessageW, RegisterWindowMessageW};
use windows::core::{PCWSTR, w};

pub const MAIN_CLASS: PCWSTR = w!("pcdeck-main");

/// FNV-1a 64 (경로 대소문자 무시). 해시는 이름 충돌 방지용일 뿐 보안 용도가 아니다.
fn fnv1a(s: &str) -> u64 {
    let mut h: u64 = 0xcbf2_9ce4_8422_2325;
    for b in s.bytes() {
        h ^= u64::from(b);
        h = h.wrapping_mul(0x0100_0000_01b3);
    }
    h
}

pub fn key_for(mode: RunMode, root: &Path) -> String {
    match mode {
        RunMode::Production => "prod".to_owned(),
        RunMode::Test => {
            let norm = root.to_string_lossy().trim_end_matches(['\\', '/']).to_lowercase();
            format!("test-{:016x}", fnv1a(&norm))
        }
    }
}

pub fn main_title(key: &str) -> String {
    format!("pcdeck-main-{key}")
}

pub fn second_instance_message() -> u32 {
    unsafe { RegisterWindowMessageW(w!("pcdeck-second-instance")) }
}

/// 살아 있는 동안 뮤텍스를 쥔다.
pub struct Guard(HANDLE);

impl Drop for Guard {
    fn drop(&mut self) {
        unsafe {
            let _ = CloseHandle(self.0);
        }
    }
}

pub enum Acquire {
    First(Guard),
    AlreadyRunning,
}

/// 실패하면 Win32 오류 번호.
pub fn acquire(key: &str) -> Result<Acquire, u32> {
    let name = win::wide(&format!("Local\\pcdeck-{key}"));
    let handle = unsafe { CreateMutexW(None, false, PCWSTR(name.as_ptr())) };
    // 성공해도 이미 있던 뮤텍스면 마지막 오류가 ERROR_ALREADY_EXISTS 다 (CreateMutexW 문서).
    let already = win::last_error() == ERROR_ALREADY_EXISTS.0;
    match handle {
        Ok(h) if already => {
            unsafe {
                let _ = CloseHandle(h);
            }
            Ok(Acquire::AlreadyRunning)
        }
        Ok(h) => Ok(Acquire::First(Guard(h))),
        Err(e) => Err(e.code().0 as u32),
    }
}

/// 기존 인스턴스 주 창에 신호. 창을 못 찾으면 false (기존 인스턴스가 아직 시작 중일 수 있다).
pub fn signal_existing(key: &str) -> bool {
    let title = win::wide(&main_title(key));
    match unsafe { FindWindowW(MAIN_CLASS, PCWSTR(title.as_ptr())) } {
        Ok(h) if !h.is_invalid() => {
            unsafe { PostMessageW(Some(h), second_instance_message(), WPARAM(0), LPARAM(0)) }.is_ok()
        }
        _ => false,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn keys_separate_modes_and_folders() {
        let a = key_for(RunMode::Test, Path::new(r"C:\Temp\a"));
        let a2 = key_for(RunMode::Test, Path::new(r"c:\temp\A\"));
        let b = key_for(RunMode::Test, Path::new(r"C:\Temp\b"));
        assert_eq!(a, a2);
        assert_ne!(a, b);
        assert_eq!(key_for(RunMode::Production, Path::new(r"C:\x")), "prod");
        assert!(a.starts_with("test-"));
    }

    #[test]
    fn second_acquire_reports_already_running() {
        let key = format!("unit-{}-{}", std::process::id(), pcdeck_core::now_ms());
        let first = acquire(&key).unwrap();
        assert!(matches!(first, Acquire::First(_)));
        assert!(matches!(acquire(&key).unwrap(), Acquire::AlreadyRunning));
        drop(first);
        assert!(matches!(acquire(&key).unwrap(), Acquire::First(_)));
    }
}
