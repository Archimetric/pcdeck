//! OS 호출 공통 도우미 — 오류 값, 핸들 자동 닫기, 와이드 문자열.

use std::fmt;
use windows::Win32::Foundation::{CloseHandle, HANDLE};

/// 실패한 OS 호출. `code` 는 Win32 오류 번호(HRESULT 가 `0x8007xxxx` 이면 아래 16비트) 또는
/// 그 밖의 HRESULT/PDH 상태 값. 메시지에는 API 이름과 번호만 넣는다(경로·이름 없음).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct OsError {
    pub api: &'static str,
    pub code: i64,
}

impl OsError {
    pub fn new(api: &'static str, code: i64) -> OsError {
        OsError { api, code }
    }

    pub fn from_win(api: &'static str, e: &windows::core::Error) -> OsError {
        OsError { api, code: win32_code(e.code().0 as u32) }
    }
}

impl fmt::Display for OsError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{} failed (code {})", self.api, self.code)
    }
}

impl std::error::Error for OsError {}

/// `HRESULT_FROM_WIN32` 로 감싸인 값이면 원래 Win32 번호로, 아니면 부호 없는 32비트 값 그대로.
pub fn win32_code(hresult: u32) -> i64 {
    if hresult >> 16 == 0x8007 { i64::from(hresult & 0xFFFF) } else { i64::from(hresult) }
}

/// 소유한 핸들 — drop 에서 닫는다.
pub struct OwnedHandle(pub HANDLE);

impl Drop for OwnedHandle {
    fn drop(&mut self) {
        if !self.0.is_invalid() {
            // SAFETY: 이 구조체가 유일한 소유자이고 한 번만 닫는다. 닫기 실패는 할 수 있는 것이 없다.
            unsafe {
                let _ = CloseHandle(self.0);
            }
        }
    }
}

/// 끝에 NUL 을 붙인 UTF-16.
pub fn wide(s: &str) -> Vec<u16> {
    s.encode_utf16().chain(std::iter::once(0)).collect()
}

/// NUL 까지(없으면 전체) UTF-16 을 `String` 으로. 깨진 쌍은 대체 문자.
pub fn from_wide(buf: &[u16]) -> String {
    let end = buf.iter().position(|&c| c == 0).unwrap_or(buf.len());
    String::from_utf16_lossy(&buf[..end])
}

/// `FILETIME` 두 조각 → 100ns 단위 64비트.
pub fn filetime_u64(ft: windows::Win32::Foundation::FILETIME) -> u64 {
    (u64::from(ft.dwHighDateTime) << 32) | u64::from(ft.dwLowDateTime)
}

/// Unix 밀리초 → FILETIME(1601 기준 100ns). 음수·오버플로는 0.
pub fn unix_ms_to_filetime(ms: i64) -> u64 {
    const EPOCH_DIFF_100NS: u64 = 116_444_736_000_000_000;
    u64::try_from(ms).ok().and_then(|m| m.checked_mul(10_000)).and_then(|t| t.checked_add(EPOCH_DIFF_100NS)).unwrap_or(0)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn win32_code_unwraps_hresult_facility_7() {
        assert_eq!(win32_code(0x8007_0005), 5);
        assert_eq!(win32_code(0x8007_0057), 87);
        // 다른 시설의 HRESULT 는 부호 없는 값 그대로
        assert_eq!(win32_code(0x8000_4005), 0x8000_4005);
        assert_eq!(win32_code(0xC000_0BB8), 0xC000_0BB8);
        assert_eq!(win32_code(0), 0);
    }

    #[test]
    fn wide_roundtrip_hangul() {
        let w = wide("메모장.exe");
        assert_eq!(*w.last().unwrap(), 0);
        assert_eq!(from_wide(&w), "메모장.exe");
        assert_eq!(from_wide(&[0x41, 0, 0x42]), "A");
        assert_eq!(from_wide(&[]), "");
    }

    #[test]
    fn unix_ms_to_filetime_known_values() {
        assert_eq!(unix_ms_to_filetime(0), 116_444_736_000_000_000);
        assert_eq!(unix_ms_to_filetime(1_000), 116_444_736_000_000_000 + 10_000_000);
        assert_eq!(unix_ms_to_filetime(-1), 0);
        assert_eq!(unix_ms_to_filetime(i64::MAX), 0);
    }
}
