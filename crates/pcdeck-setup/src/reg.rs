//! HKCU 레지스트리 — 제거 항목·자동 시작 값(SPEC-R6 §1 표). HKLM 은 쓰지 않는다(제품 원칙 "관리자 권한 동작 없음").
//!
//! 위치(하위 키 문자열)는 [`crate::target::Target`] 이 정한다 — 운영 = 아래 상수, 시험 기능 = `HKCU\<시험 하위 키>\…`.
//! 이 모듈은 받은 하위 키만 연다(경로를 조립하지 않는다).

use crate::fsops::wide_os;
use std::ffi::OsStr;
use windows::Win32::Foundation::{ERROR_FILE_NOT_FOUND, ERROR_SUCCESS, WIN32_ERROR};
use windows::Win32::System::Registry::{
    HKEY, HKEY_CURRENT_USER, KEY_SET_VALUE, REG_DWORD, REG_OPTION_NON_VOLATILE, REG_ROUTINE_FLAGS, REG_SZ, REG_VALUE_TYPE,
    RRF_NOEXPAND, RRF_RT_REG_DWORD, RRF_RT_REG_SZ, RegCloseKey, RegCreateKeyExW, RegDeleteKeyW, RegDeleteValueW, RegGetValueW,
    RegOpenKeyExW, RegSetValueExW,
};
use windows::core::PCWSTR;

/// 운영 제거 항목 하위 키(SPEC-R6 §1).
pub const UNINSTALL_PROD: &str = r"Software\Microsoft\Windows\CurrentVersion\Uninstall\pcdeck";
/// 운영 자동 시작 하위 키.
pub const RUN_PROD: &str = r"Software\Microsoft\Windows\CurrentVersion\Run";
/// 자동 시작 값 이름.
pub const RUN_VALUE: &str = "pcdeck";

/// 제거 항목에 쓰는 값 이름(스냅숏·되돌리기 대상).
pub const UNINSTALL_NAMES: [&str; 9] = [
    "DisplayName",
    "DisplayVersion",
    "DisplayIcon",
    "InstallLocation",
    "UninstallString",
    "EstimatedSize",
    "NoModify",
    "NoRepair",
    "InstallDate",
];

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Val {
    Sz(String),
    Dword(u32),
}

fn w(s: &str) -> Vec<u16> {
    wide_os(OsStr::new(s))
}

fn ok(e: WIN32_ERROR) -> Result<(), u32> {
    if e == ERROR_SUCCESS { Ok(()) } else { Err(e.0) }
}

struct Key(HKEY);

impl Drop for Key {
    fn drop(&mut self) {
        unsafe {
            let _ = RegCloseKey(self.0);
        }
    }
}

fn create(sub: &str) -> Result<Key, u32> {
    let s = w(sub);
    let mut h = HKEY::default();
    ok(unsafe {
        RegCreateKeyExW(
            HKEY_CURRENT_USER,
            PCWSTR(s.as_ptr()),
            None,
            PCWSTR::null(),
            REG_OPTION_NON_VOLATILE,
            KEY_SET_VALUE,
            None,
            &mut h,
            None,
        )
    })?;
    Ok(Key(h))
}

fn open_for_set(sub: &str) -> Result<Option<Key>, u32> {
    let s = w(sub);
    let mut h = HKEY::default();
    match unsafe { RegOpenKeyExW(HKEY_CURRENT_USER, PCWSTR(s.as_ptr()), None, KEY_SET_VALUE, &mut h) } {
        e if e == ERROR_SUCCESS => Ok(Some(Key(h))),
        e if e == ERROR_FILE_NOT_FOUND => Ok(None),
        e => Err(e.0),
    }
}

fn get_raw(sub: &str, name: &str, flags: REG_ROUTINE_FLAGS, buf: &mut [u8]) -> Result<Option<(REG_VALUE_TYPE, usize)>, u32> {
    let (s, n) = (w(sub), w(name));
    let mut ty = REG_VALUE_TYPE::default();
    let mut len = buf.len() as u32;
    let e = unsafe {
        RegGetValueW(
            HKEY_CURRENT_USER,
            PCWSTR(s.as_ptr()),
            PCWSTR(n.as_ptr()),
            flags,
            Some(&mut ty),
            Some(buf.as_mut_ptr().cast()),
            Some(&mut len),
        )
    };
    if e == ERROR_FILE_NOT_FOUND || e.0 == 3 {
        return Ok(None);
    }
    ok(e)?;
    Ok(Some((ty, len as usize)))
}

/// 문자열 값(REG_SZ — 확장하지 않음). 키나 값이 없으면 `None`.
pub fn get_sz(sub: &str, name: &str) -> Result<Option<String>, u32> {
    let mut buf = vec![0u8; 8 * 1024];
    let Some((_, len)) = get_raw(sub, name, RRF_RT_REG_SZ | RRF_NOEXPAND, &mut buf)? else { return Ok(None) };
    let units: Vec<u16> = buf[..len].chunks_exact(2).map(|c| u16::from_le_bytes([c[0], c[1]])).collect();
    let end = units.iter().position(|&u| u == 0).unwrap_or(units.len());
    Ok(Some(String::from_utf16_lossy(&units[..end])))
}

pub fn get_dword(sub: &str, name: &str) -> Result<Option<u32>, u32> {
    let mut buf = [0u8; 4];
    Ok(get_raw(sub, name, RRF_RT_REG_DWORD, &mut buf)?.map(|_| u32::from_le_bytes(buf)))
}

fn set_one(k: &Key, name: &str, v: &Val) -> Result<(), u32> {
    let n = w(name);
    match v {
        Val::Sz(s) => {
            let data: Vec<u8> = w(s).iter().flat_map(|u| u.to_le_bytes()).collect();
            ok(unsafe { RegSetValueExW(k.0, PCWSTR(n.as_ptr()), None, REG_SZ, Some(&data)) })
        }
        Val::Dword(d) => ok(unsafe { RegSetValueExW(k.0, PCWSTR(n.as_ptr()), None, REG_DWORD, Some(&d.to_le_bytes())) }),
    }
}

/// 키를 (없으면 만들어) 값들을 쓴다.
pub fn set_values(sub: &str, vals: &[(&str, Val)]) -> Result<(), u32> {
    let k = create(sub)?;
    for (name, v) in vals {
        set_one(&k, name, v)?;
    }
    Ok(())
}

/// 값 하나 지우기. 없으면 `Ok(false)`.
#[cfg(test)]
pub fn delete_value(sub: &str, name: &str) -> Result<bool, u32> {
    let Some(k) = open_for_set(sub)? else { return Ok(false) };
    let n = w(name);
    match unsafe { RegDeleteValueW(k.0, PCWSTR(n.as_ptr())) } {
        e if e == ERROR_SUCCESS => Ok(true),
        e if e == ERROR_FILE_NOT_FOUND => Ok(false),
        e => Err(e.0),
    }
}

/// 하위 키가 없는 키 지우기(제거 항목은 값만 있다). 없으면 `Ok(())`.
pub fn delete_key(sub: &str) -> Result<(), u32> {
    let s = w(sub);
    match unsafe { RegDeleteKeyW(HKEY_CURRENT_USER, PCWSTR(s.as_ptr())) } {
        e if e == ERROR_SUCCESS || e == ERROR_FILE_NOT_FOUND => Ok(()),
        e => Err(e.0),
    }
}

/// 제거 항목 되돌리기용 사본 — 키가 있었는지와 우리가 쓰는 값들.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Snapshot {
    pub existed: bool,
    pub values: Vec<(&'static str, Option<Val>)>,
}

pub fn snapshot(sub: &str) -> Result<Snapshot, u32> {
    let existed = open_for_set(sub)?.is_some();
    let mut values = Vec::new();
    for name in UNINSTALL_NAMES {
        let v = match get_sz(sub, name) {
            Ok(Some(s)) => Some(Val::Sz(s)),
            Ok(None) | Err(_) => get_dword(sub, name).ok().flatten().map(Val::Dword),
        };
        values.push((name, v));
    }
    Ok(Snapshot { existed, values })
}

/// 사본대로 되돌린다(없던 키면 지운다).
pub fn restore(sub: &str, snap: &Snapshot) -> Result<(), u32> {
    if !snap.existed {
        return delete_key(sub);
    }
    let k = create(sub)?;
    for (name, v) in &snap.values {
        match v {
            Some(v) => set_one(&k, name, v)?,
            None => {
                let n = w(name);
                let _ = unsafe { RegDeleteValueW(k.0, PCWSTR(n.as_ptr())) };
            }
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    /// 시험 하위 키(`Software\pcdeck-test-unit-<pid>-<n>`)에서만 — 실제 Uninstall·Run 키는 열지 않는다.
    struct TestKey(String);

    impl TestKey {
        fn new(tag: &str) -> TestKey {
            TestKey(format!(r"Software\pcdeck-test-unit-{}-{tag}", std::process::id()))
        }
    }

    impl Drop for TestKey {
        fn drop(&mut self) {
            let _ = delete_key(&format!(r"{}\Uninstall\pcdeck", self.0));
            let _ = delete_key(&format!(r"{}\Uninstall", self.0));
            let _ = delete_key(&format!(r"{}\Run", self.0));
            let _ = delete_key(&self.0);
        }
    }

    #[test]
    fn values_snapshot_restore() {
        let t = TestKey::new("reg");
        let sub = format!(r"{}\Uninstall\pcdeck", t.0);
        assert_eq!(get_sz(&sub, "DisplayName"), Ok(None));
        let snap0 = snapshot(&sub).unwrap();
        assert!(!snap0.existed);
        set_values(&sub, &[("DisplayName", Val::Sz("pcdeck".into())), ("EstimatedSize", Val::Dword(42))]).unwrap();
        assert_eq!(get_sz(&sub, "DisplayName"), Ok(Some("pcdeck".into())));
        assert_eq!(get_dword(&sub, "EstimatedSize"), Ok(Some(42)));
        let snap1 = snapshot(&sub).unwrap();
        set_values(&sub, &[("DisplayName", Val::Sz("other".into())), ("NoModify", Val::Dword(1))]).unwrap();
        restore(&sub, &snap1).unwrap();
        assert_eq!(get_sz(&sub, "DisplayName"), Ok(Some("pcdeck".into())));
        assert_eq!(get_dword(&sub, "NoModify"), Ok(None));
        restore(&sub, &snap0).unwrap();
        assert_eq!(get_sz(&sub, "DisplayName"), Ok(None));
        let run = format!(r"{}\Run", t.0);
        assert_eq!(delete_value(&run, RUN_VALUE), Ok(false));
        set_values(&run, &[(RUN_VALUE, Val::Sz("\"C:\\x y\\pcdeck.exe\"".into()))]).unwrap();
        assert_eq!(get_sz(&run, RUN_VALUE), Ok(Some("\"C:\\x y\\pcdeck.exe\"".into())));
        assert_eq!(delete_value(&run, RUN_VALUE), Ok(true));
    }
}
