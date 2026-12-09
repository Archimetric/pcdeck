//! 실제 뒷단 — 현재 사용자 레지스트리(HKCU) 읽기·쓰기·지우기 (SPEC-R9 §1).
//!
//! **HKCU 만**: 모든 호출은 OS 를 부르기 전에 [`check_location`] 을 거친다 — 루트가 `CurrentUser` 가 아니면
//! [`BackendError::RootNotAllowed`](OS 호출 0). 미리 정의된 핸들 `HKEY_CURRENT_USER` 하나만 쓰고 다른 루트 핸들은 이 파일에
//! 이름조차 없다. 시험은 이 뒷단으로 실제 레지스트리를 쓰지 않는다(RG5 — 거부 단위 시험만, 실제 왕복은 원격 시험 PC 의 시험 계정 R9-G).
//!
//! 공식 문서(learn.microsoft.com, winreg.h) — `docs/r9/R9-API-EVIDENCE.md` 로 대조됨(evidence=22, 2026-11-29). 문서가 적지 않은
//! 두 자리(U-1·R-7: 하위 키가 없을 때의 반환 코드)는 방어적으로 `ERROR_PATH_NOT_FOUND`(3)도 `ERROR_FILE_NOT_FOUND`(2)와 같이 다룬다:
//! - `RegGetValueW(hkey, sub, value, RRF_RT_ANY | RRF_NOEXPAND, &type, buf, &cb)`: 값이 없으면 `ERROR_FILE_NOT_FOUND`(2), 하위 키가
//!   없으면 `ERROR_PATH_NOT_FOUND`(3)일 수 있다 — 둘 다 "값 없음"(`Ok(None)`). 버퍼가 작으면 `ERROR_MORE_DATA`(234) + 필요한 바이트 수.
//!   `RRF_NOEXPAND` = REG_EXPAND_SZ 를 펼치지 않고 원문 그대로.
//! - `RegCreateKeyExW(..., REG_OPTION_NON_VOLATILE, KEY_SET_VALUE, ...)`: 키가 있으면 열고 없으면 만든다.
//! - `RegSetValueExW(key, name, 0, type, bytes)`: REG_SZ 는 끝 NUL 을 포함한 바이트 수를 준다.
//! - `RegDeleteKeyValueW(hkey, sub, name)`: 값만 지운다(키는 남는다). 2·3 = "이미 없음" — 성공으로 본다.
//!
//! `user_api`(R9-T5)·`WM_SETTINGCHANGE` 방송은 하위 모듈 `user_api`(문서 대조 내용은 그 파일 머리 주석).

use super::backend::{Backend, BackendError, RegLocation, RegValue, SystemInfo, check_location};
use super::catalog::UserOp;
use windows::Win32::Foundation::{ERROR_FILE_NOT_FOUND, ERROR_MORE_DATA, ERROR_PATH_NOT_FOUND, ERROR_SUCCESS, WIN32_ERROR};
use windows::Win32::System::Registry::{
    HKEY, HKEY_CURRENT_USER, KEY_SET_VALUE, REG_DWORD, REG_OPTION_NON_VOLATILE, REG_QWORD, REG_SZ, REG_VALUE_TYPE,
    RRF_NOEXPAND, RRF_RT_ANY, RegCloseKey, RegCreateKeyExW, RegDeleteKeyValueW, RegGetValueW, RegSetValueExW,
};
use windows::core::PCWSTR;

/// 실제 뒷단(상태 없음).
#[derive(Clone, Copy, Debug, Default)]
pub struct WinBackend;

fn wide(s: &str) -> Vec<u16> {
    s.encode_utf16().chain(std::iter::once(0)).collect()
}

fn os_err(rc: WIN32_ERROR) -> BackendError {
    BackendError::Os(rc.0)
}

/// 값 또는 하위 키가 없다는 반환 코드인가(2·3 — 머리 주석).
fn is_absent(rc: WIN32_ERROR) -> bool {
    rc == ERROR_FILE_NOT_FOUND || rc == ERROR_PATH_NOT_FOUND
}

/// 레지스트리 바이트 → 값. DWORD·QWORD·SZ 가 아니거나 길이가 맞지 않으면 `Other`(원래 바이트 그대로).
fn parse_value(reg_type: u32, data: Vec<u8>) -> RegValue {
    match reg_type {
        t if t == REG_DWORD.0 && data.len() == 4 => RegValue::Dword(u32::from_le_bytes([data[0], data[1], data[2], data[3]])),
        t if t == REG_QWORD.0 && data.len() == 8 => {
            let mut b = [0u8; 8];
            b.copy_from_slice(&data);
            RegValue::Qword(u64::from_le_bytes(b))
        }
        t if t == REG_SZ.0 && data.len() % 2 == 0 => {
            let mut units: Vec<u16> = data.chunks_exact(2).map(|c| u16::from_le_bytes([c[0], c[1]])).collect();
            while units.last() == Some(&0) {
                units.pop();
            }
            match String::from_utf16(&units) {
                Ok(s) => RegValue::Sz(s),
                Err(_) => RegValue::Other { reg_type, data },
            }
        }
        _ => RegValue::Other { reg_type, data },
    }
}

/// 값 → (형식, 바이트). SZ 는 끝 NUL 포함.
fn value_bytes(value: &RegValue) -> (REG_VALUE_TYPE, Vec<u8>) {
    match value {
        RegValue::Dword(v) => (REG_DWORD, v.to_le_bytes().to_vec()),
        RegValue::Qword(v) => (REG_QWORD, v.to_le_bytes().to_vec()),
        RegValue::Sz(s) => (REG_SZ, wide(s).iter().flat_map(|u| u.to_le_bytes()).collect()),
        RegValue::Other { reg_type, data } => (REG_VALUE_TYPE(*reg_type), data.clone()),
    }
}

/// `RegCreateKeyExW` 가 준 키 — drop 에서 닫는다.
struct Key(HKEY);

impl Drop for Key {
    fn drop(&mut self) {
        // SAFETY: RegCreateKeyExW 가 준 유효한 키이고 한 번만 닫는다.
        unsafe {
            let _ = RegCloseKey(self.0);
        }
    }
}

impl Backend for WinBackend {
    fn reg_read(&self, loc: &RegLocation) -> Result<Option<RegValue>, BackendError> {
        check_location(loc)?;
        let (sub, name) = (wide(loc.path), wide(loc.name));
        let flags = RRF_RT_ANY | RRF_NOEXPAND;
        let mut size = 0u32;
        let mut reg_type = REG_VALUE_TYPE(0);
        // SAFETY: 크기만 묻는다(pvData NULL). sub·name 은 NUL 로 끝나는 UTF-16, 출력 자리는 지역 변수.
        let rc = unsafe {
            RegGetValueW(HKEY_CURRENT_USER, PCWSTR(sub.as_ptr()), PCWSTR(name.as_ptr()), flags, Some(&mut reg_type), None, Some(&mut size))
        };
        if is_absent(rc) {
            return Ok(None);
        }
        if rc != ERROR_SUCCESS {
            return Err(os_err(rc));
        }
        // 그 사이 값이 커질 수 있어 세 번까지 다시 묻는다.
        for _ in 0..3 {
            let mut buf = vec![0u8; size as usize + 2];
            let mut got = u32::try_from(buf.len()).map_err(|_| os_err(ERROR_MORE_DATA))?;
            // SAFETY: buf 는 got 바이트 쓰기 가능, 나머지는 위와 같다.
            let rc = unsafe {
                RegGetValueW(
                    HKEY_CURRENT_USER,
                    PCWSTR(sub.as_ptr()),
                    PCWSTR(name.as_ptr()),
                    flags,
                    Some(&mut reg_type),
                    Some(buf.as_mut_ptr().cast()),
                    Some(&mut got),
                )
            };
            if rc == ERROR_MORE_DATA {
                size = got;
                continue;
            }
            if is_absent(rc) {
                return Ok(None);
            }
            if rc != ERROR_SUCCESS {
                return Err(os_err(rc));
            }
            buf.truncate((got as usize).min(buf.len()));
            return Ok(Some(parse_value(reg_type.0, buf)));
        }
        Err(os_err(ERROR_MORE_DATA))
    }

    fn reg_set(&self, loc: &RegLocation, value: &RegValue) -> Result<(), BackendError> {
        check_location(loc)?;
        let (sub, name) = (wide(loc.path), wide(loc.name));
        let mut key = HKEY::default();
        // SAFETY: 키 열기·만들기(쓰기 권한만). 결과 핸들은 Key 가 닫는다.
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
            return Err(os_err(rc));
        }
        let key = Key(key);
        let (reg_type, bytes) = value_bytes(value);
        // SAFETY: 열린 키, NUL 로 끝나는 이름, 바이트 조각.
        let rc = unsafe { RegSetValueExW(key.0, PCWSTR(name.as_ptr()), Some(0), reg_type, Some(&bytes)) };
        if rc != ERROR_SUCCESS {
            return Err(os_err(rc));
        }
        Ok(())
    }

    fn reg_delete(&self, loc: &RegLocation) -> Result<(), BackendError> {
        check_location(loc)?;
        let (sub, name) = (wide(loc.path), wide(loc.name));
        // SAFETY: NUL 로 끝나는 UTF-16 두 개, 미리 정의된 HKCU 핸들.
        let rc = unsafe { RegDeleteKeyValueW(HKEY_CURRENT_USER, PCWSTR(sub.as_ptr()), PCWSTR(name.as_ptr())) };
        if rc == ERROR_SUCCESS || is_absent(rc) {
            Ok(())
        } else {
            Err(os_err(rc))
        }
    }

    fn system_info(&self) -> SystemInfo {
        SystemInfo {
            os_build: crate::update::osbuild::current(),
            edition: sysinfo::edition(),
            laptop: sysinfo::has_battery(),
            memory_bytes: crate::collector::memory::read_memory().ok().and_then(|m| u64::try_from(m.total_phys_bytes).ok()),
            gpu_vendor: None,
            arch: sysinfo::arch(),
        }
    }

    fn user_get(&self, op: UserOp) -> Result<u32, BackendError> {
        user_api::user_get(op)
    }

    fn user_set(&self, op: UserOp, value: u32) -> Result<(), BackendError> {
        user_api::user_set(op, value)
    }

    fn broadcast_setting_change(&self) -> Result<(), BackendError> {
        user_api::broadcast_setting_change()
    }
}

mod sysinfo;
mod user_api;

#[cfg(test)]
mod tests {
    use super::*;
    use crate::winset::backend::RegRoot;

    const HKLM_LOC: RegLocation = RegLocation { root: RegRoot::LocalMachine, path: "Software\\pcdeck-test-never", name: "x" };

    /// HKCU 밖 루트는 OS 를 부르기 전에 거부된다(읽기·쓰기·지우기 모두). 실제 레지스트리에 닿지 않는다.
    #[test]
    fn non_hkcu_roots_are_refused_before_any_os_call() {
        let b = WinBackend;
        assert_eq!(b.reg_read(&HKLM_LOC), Err(BackendError::RootNotAllowed));
        assert_eq!(b.reg_set(&HKLM_LOC, &RegValue::Dword(1)), Err(BackendError::RootNotAllowed));
        assert_eq!(b.reg_delete(&HKLM_LOC), Err(BackendError::RootNotAllowed));
    }

    /// 형식 위반 위치도 OS 호출 전에 거부된다(빈 경로·앞 역슬래시·NUL).
    #[test]
    fn malformed_locations_are_refused_before_any_os_call() {
        let b = WinBackend;
        for (path, name) in [("", "x"), ("\\Software", "x"), ("Software\\", "x"), ("Software", ""), ("Soft\0ware", "x")] {
            let loc = RegLocation { root: RegRoot::CurrentUser, path, name };
            assert_eq!(b.reg_set(&loc, &RegValue::Dword(1)), Err(BackendError::BadLocation), "{path:?}/{name:?}");
            assert_eq!(b.reg_delete(&loc), Err(BackendError::BadLocation));
            assert_eq!(b.reg_read(&loc), Err(BackendError::BadLocation));
        }
    }

    #[test]
    fn value_bytes_round_trip_through_the_parser() {
        for v in [RegValue::Dword(0xDEAD_BEEF), RegValue::Qword(u64::MAX), RegValue::Sz("Dark".to_owned()), RegValue::Sz(String::new())] {
            let (t, b) = value_bytes(&v);
            assert_eq!(parse_value(t.0, b), v);
        }
        assert_eq!(parse_value(REG_DWORD.0, vec![1, 2]), RegValue::Other { reg_type: REG_DWORD.0, data: vec![1, 2] });
    }

    /// U-1·R-7(R9-API-EVIDENCE): 하위 키 없음(3)도 값 없음(2)과 같이 "없음" 이다. 다른 오류는 아니다.
    #[test]
    fn path_not_found_counts_as_absent() {
        assert!(is_absent(ERROR_FILE_NOT_FOUND) && is_absent(ERROR_PATH_NOT_FOUND));
        assert_eq!((ERROR_FILE_NOT_FOUND.0, ERROR_PATH_NOT_FOUND.0), (2, 3));
        assert!(!is_absent(ERROR_SUCCESS) && !is_absent(WIN32_ERROR(5)) && !is_absent(ERROR_MORE_DATA));
    }
}
