//! WinDirStat 감지·실행 (F-03.16, MASTERPLAN-R3 D-10 `storage.open_windirstat`) — **번들 없음**. 이미 설치된 WinDirStat 만
//! 찾아 사용자가 고른 폴더를 넘겨 연다. 설치를 못 찾으면 화면은 버튼을 만들지 않는다(`storage.status.windirstat_available`).
//!
//! 공식 문서 대조(learn.microsoft.com, 2026-11-12):
//! - "Application Registration — Using the App Paths Subkey": 사용자 설치 =
//!   `HKEY_CURRENT_USER\Software\Microsoft\Windows\CurrentVersion\App Paths\<file.exe>`, 모든 사용자 설치 = 같은 경로의
//!   `HKEY_LOCAL_MACHINE`. `(Default)` 값 = 실행 파일의 **완전한 경로**(REG_SZ). → HKCU 먼저, 그다음 HKLM(64비트 보기 →
//!   32비트 보기 — 32비트 설치 프로그램은 WOW6432Node 에 쓴다).
//! - `RegGetValueW`: 하위 키 이름 + 값 이름(NULL = 기본값)을 한 번에. `RRF_RT_REG_SZ | RRF_RT_REG_EXPAND_SZ` 로 형식을
//!   제한(EXPAND 는 `RRF_NOEXPAND` 없이 펼쳐진다). `RRF_SUBKEY_WOW6464KEY`/`RRF_SUBKEY_WOW6432KEY` = 하위 키를 64/32비트
//!   보기로(둘을 함께 주면 `ERROR_INVALID_PARAMETER`). 값 없음 = `ERROR_FILE_NOT_FOUND`. `pvData` 없이 부르면 필요 바이트
//!   수(끝 NUL 포함), 버퍼가 작으면 `ERROR_MORE_DATA`.
//! - `ShellExecuteExW`: 성공 TRUE, 실패 FALSE + `GetLastError`. "Shell 확장을 COM 으로 부를 수 있으므로 호출 전에 COM 을
//!   초기화하라 — `CoInitializeEx(NULL, COINIT_APARTMENTTHREADED | COINIT_DISABLE_OLE1DDE)`".
//! - `SHELLEXECUTEINFOW`: `cbSize` 필수. `SEE_MASK_NOASYNC`(0x100) = "메시지 루프가 없거나 곧 끝나는 스레드는 반드시" —
//!   이 함수는 대시보드 작업 스레드(곧 끝남)에서 불린다. `SEE_MASK_FLAG_NO_UI`(0x400) = 오류 대화 상자를 띄우지 않음
//!   (모달 창 금지 원칙). `lpVerb` "open" = 실행 파일 실행, `lpParameters` = 인자(공백 구분), `nShow` 필수.
//!
//! 넘기는 것은 폴더 경로 하나뿐이고(따옴표로 감쌈), 실행 파일은 레지스트리가 알려 준 경로만 쓴다(검색 경로·셸 명령 없음).
//! 이 모듈은 파일을 바꾸지 않는다.

use std::ffi::OsString;
use std::os::windows::ffi::{OsStrExt, OsStringExt};
use std::path::{Path, PathBuf};
use windows::Win32::Foundation::{ERROR_FILE_NOT_FOUND, ERROR_MORE_DATA, ERROR_SUCCESS};
use windows::Win32::System::Com::{COINIT_APARTMENTTHREADED, COINIT_DISABLE_OLE1DDE, CoInitializeEx, CoUninitialize};
use windows::Win32::System::Registry::{
    HKEY, HKEY_CURRENT_USER, HKEY_LOCAL_MACHINE, REG_ROUTINE_FLAGS, RRF_RT_REG_EXPAND_SZ, RRF_RT_REG_SZ, RRF_SUBKEY_WOW6432KEY,
    RRF_SUBKEY_WOW6464KEY, RegGetValueW,
};
use windows::Win32::UI::Shell::{SEE_MASK_FLAG_NO_UI, SEE_MASK_NOASYNC, SHELLEXECUTEINFOW, ShellExecuteExW};
use windows::Win32::UI::WindowsAndMessaging::SW_SHOWNORMAL;
use windows::core::{PCWSTR, w};

const APP_PATHS_KEY: &str = r"Software\Microsoft\Windows\CurrentVersion\App Paths\windirstat.exe";

fn wide_nul(s: &std::ffi::OsStr) -> Vec<u16> {
    s.encode_wide().chain(std::iter::once(0)).collect()
}

/// 레지스트리 문자열 값 하나(기본값). 없으면 `None`.
fn reg_default_sz(root: HKEY, view: REG_ROUTINE_FLAGS) -> Option<String> {
    let sub = wide_nul(std::ffi::OsStr::new(APP_PATHS_KEY));
    let flags = RRF_RT_REG_SZ | RRF_RT_REG_EXPAND_SZ | view;
    let mut size = 0u32;
    // SAFETY: sub 는 NUL 로 끝나는 UTF-16, 값 이름 NULL = 기본값, 데이터 없이 크기만 묻는다(문서).
    let rc = unsafe { RegGetValueW(root, PCWSTR(sub.as_ptr()), PCWSTR::null(), flags, None, None, Some(&mut size)) };
    if rc == ERROR_FILE_NOT_FOUND || rc != ERROR_SUCCESS {
        return None;
    }
    for _ in 0..3 {
        let units = (size as usize).div_ceil(2) + 1;
        let mut buf = vec![0u16; units];
        let mut bytes = (units * 2) as u32;
        // SAFETY: buf 는 bytes 바이트 쓰기 가능, 같은 하위 키·값.
        let rc = unsafe {
            RegGetValueW(root, PCWSTR(sub.as_ptr()), PCWSTR::null(), flags, None, Some(buf.as_mut_ptr().cast()), Some(&mut bytes))
        };
        if rc == ERROR_MORE_DATA {
            size = bytes;
            continue;
        }
        if rc != ERROR_SUCCESS {
            return None;
        }
        let end = buf.iter().position(|&c| c == 0).unwrap_or(buf.len());
        return OsString::from_wide(&buf[..end]).into_string().ok();
    }
    None
}

/// `(Default)` 값 → 실행 파일 경로(따옴표 벗김). 절대 경로이고 `.exe` 로 끝나고 실제 파일이어야 한다.
pub fn exe_from_value(value: &str) -> Option<PathBuf> {
    let v = value.trim().trim_matches('"').trim();
    let p = PathBuf::from(v);
    let ok_shape = p.is_absolute() && v.to_ascii_lowercase().ends_with(".exe") && !v.starts_with(r"\\");
    ok_shape.then_some(p)
}

/// 설치된 WinDirStat 실행 파일(HKCU → HKLM 64비트 보기 → HKLM 32비트 보기). 없으면 `None`.
pub fn detect() -> Option<PathBuf> {
    let tries = [
        (HKEY_CURRENT_USER, REG_ROUTINE_FLAGS(0)),
        (HKEY_LOCAL_MACHINE, RRF_SUBKEY_WOW6464KEY),
        (HKEY_LOCAL_MACHINE, RRF_SUBKEY_WOW6432KEY),
    ];
    tries
        .into_iter()
        .filter_map(|(root, view)| reg_default_sz(root, view))
        .filter_map(|v| exe_from_value(&v))
        .find(|p| p.is_file())
}

/// 명령줄 인자 하나로 감싼다: `"경로"`. 끝의 `\`(드라이브 루트 등)는 닫는 따옴표를 가리지 않게 두 배로(명령줄 해석 규칙 —
/// 따옴표 앞 백슬래시 2n 개 = n 개 + 따옴표 구분자). 따옴표가 든 경로는 거부(Windows 경로에 올 수 없다).
pub fn quote_arg(path: &Path) -> Option<String> {
    let s = path.to_str()?;
    if s.contains('"') || s.is_empty() {
        return None;
    }
    let trailing = s.len() - s.trim_end_matches('\\').len();
    Some(format!("\"{s}{}\"", "\\".repeat(trailing)))
}

/// 실행 실패(Win32 번호).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct LaunchError(pub i64);

/// WinDirStat 을 그 폴더로 연다(이 스레드에서 COM STA 를 켰다 끈다 — 문서 권고). 기다리지 않는다(프로세스 핸들 없음).
pub fn launch(exe: &Path, folder: &Path) -> Result<(), LaunchError> {
    let arg = quote_arg(folder).ok_or(LaunchError(87))?;
    let file = wide_nul(exe.as_os_str());
    let params: Vec<u16> = arg.encode_utf16().chain(std::iter::once(0)).collect();
    // SAFETY: 이 스레드의 COM 초기화(성공·S_FALSE 면 같은 수만큼 CoUninitialize). 실패(다른 모드로 이미 초기화)면 끄지 않는다.
    let hr = unsafe { CoInitializeEx(None, COINIT_APARTMENTTHREADED | COINIT_DISABLE_OLE1DDE) };
    let mut info = SHELLEXECUTEINFOW {
        cbSize: std::mem::size_of::<SHELLEXECUTEINFOW>() as u32,
        fMask: SEE_MASK_NOASYNC | SEE_MASK_FLAG_NO_UI,
        lpVerb: w!("open"),
        lpFile: PCWSTR(file.as_ptr()),
        lpParameters: PCWSTR(params.as_ptr()),
        nShow: SW_SHOWNORMAL.0,
        ..Default::default()
    };
    // SAFETY: info 는 cbSize 가 맞는 구조체, 문자열은 이 함수가 끝날 때까지 살아 있다.
    let r = unsafe { ShellExecuteExW(&mut info) };
    if hr.is_ok() {
        // SAFETY: 위의 성공한 CoInitializeEx 와 짝.
        unsafe { CoUninitialize() };
    }
    r.map_err(|e| LaunchError(crate::collector::os::win32_code(e.code().0 as u32)))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn value_shapes() {
        assert_eq!(exe_from_value(r#""C:\Program Files\WinDirStat\windirstat.exe""#), Some(PathBuf::from(r"C:\Program Files\WinDirStat\windirstat.exe")));
        assert_eq!(exe_from_value(r"C:\x\WinDirStat.EXE"), Some(PathBuf::from(r"C:\x\WinDirStat.EXE")));
        assert_eq!(exe_from_value("windirstat.exe"), None, "상대 경로(검색 경로) 거부");
        assert_eq!(exe_from_value(r"\\server\share\windirstat.exe"), None, "네트워크 경로 거부");
        assert_eq!(exe_from_value(r"C:\x\windirstat.bat"), None);
    }

    #[test]
    fn quoting() {
        assert_eq!(quote_arg(Path::new(r"C:\Users\a\내 문서")).as_deref(), Some(r#""C:\Users\a\내 문서""#));
        assert_eq!(quote_arg(Path::new(r"D:\")).as_deref(), Some(r#""D:\\""#), "끝 백슬래시는 두 배");
        assert_eq!(quote_arg(Path::new("a\"b")), None);
        assert_eq!(quote_arg(Path::new("")), None);
    }

    #[test]
    fn detect_does_not_panic() {
        // 이 PC 에 설치돼 있든 아니든(U-34 노트북에는 없음) 읽기만 하고 끝난다.
        let _ = detect();
    }
}
