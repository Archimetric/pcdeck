//! SyncRootManager 레지스트리 읽기 (MASTERPLAN-R3 D-11, S-10 8행). **읽기만** 한다 — 키를 만들거나 값을 쓰지 않는다.
//!
//! 공식 문서 대조(learn.microsoft.com, 2026-11-12):
//! - "Integrate a Cloud Storage Provider"(`/windows/win32/shell/integrate-cloud-storage`): 동기화 루트 등록 키는
//!   `HKLM\Software\Microsoft\Windows\CurrentVersion\Explorer\SyncRootManager\[storage provider ID]![Windows SID]![Account ID]`
//!   이고, 그 아래 `UserSyncRoots\[Windows SID]` 값이 "The location on disk where the sync root is located".
//!   S-10 실측: 값 이름 = 사용자 SID, 키 1개(OneDrive), 실행 파일 이름 값은 없다(→ [`super::roots`] 의 제공자별 대응).
//! - `RegOpenKeyExW`: 성공 = `ERROR_SUCCESS`, 실패 = Winerror.h 오류 번호. 키가 없으면 `ERROR_FILE_NOT_FOUND`(2).
//!   `KEY_READ` 로 연다. 64비트 보기를 명시(`KEY_WOW64_64KEY`).
//! - `RegEnumKeyExW`: `lpcchName` 은 문자 수(끝 NUL 포함)로 넘기고, 성공하면 NUL 을 뺀 문자 수가 돌아온다. 더 없으면
//!   `ERROR_NO_MORE_ITEMS`(259). 키 이름 최대 255자(레지스트리 한계) → 256 문자 버퍼.
//! - `RegGetValueW`: `RRF_RT_REG_SZ` 로 형식을 REG_SZ 로 제한(다른 형식이면 오류). `pvData` 없이 부르면 필요한 **바이트**
//!   수를 준다(끝 NUL 포함). 버퍼가 작으면 `ERROR_MORE_DATA`(234). 값이 없으면 `ERROR_FILE_NOT_FOUND`.
//! - `ConvertSidToStringSidW`: 표준 `S-R-I-S-S…` 문자열, 결과 버퍼는 `LocalFree` 로 푼다.
//! - `GetTokenInformation(TokenUser)`: 크기를 먼저 묻고(오류 122) 다시 부른다(R2c `modes/win/owner.rs` 와 같은 절차).

use crate::collector::os::{OwnedHandle, win32_code};
use std::ffi::OsString;
use std::os::windows::ffi::OsStringExt;
use std::path::PathBuf;
use windows::Win32::Foundation::{ERROR_FILE_NOT_FOUND, ERROR_MORE_DATA, ERROR_NO_MORE_ITEMS, ERROR_SUCCESS, HLOCAL, LocalFree};
use windows::Win32::Security::Authorization::ConvertSidToStringSidW;
use windows::Win32::Security::{GetTokenInformation, TOKEN_QUERY, TOKEN_USER, TokenUser};
use windows::Win32::System::Registry::{
    HKEY, HKEY_LOCAL_MACHINE, KEY_READ, KEY_WOW64_64KEY, RRF_RT_REG_SZ, RegCloseKey, RegEnumKeyExW, RegGetValueW,
    RegOpenKeyExW,
};
use windows::Win32::System::Threading::{GetCurrentProcess, OpenProcessToken};
use windows::core::{PCWSTR, PWSTR};

/// SyncRootManager 키(HKLM 아래).
pub const SYNC_ROOT_MANAGER_KEY: &str = r"SOFTWARE\Microsoft\Windows\CurrentVersion\Explorer\SyncRootManager";
/// 루트 경로 값이 들어 있는 하위 키 이름.
pub const USER_SYNC_ROOTS: &str = "UserSyncRoots";
/// 동기화 루트 ID 최대 길이(문서 `StorageProviderSyncRootInfo.Id`: 174자). 이보다 긴 키 이름은 무시한다.
pub const SYNC_ROOT_ID_MAX: usize = 174;

/// 원천에서 읽은 루트 하나 — 현재 사용자 SID 값이 있는 것만.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RawSyncRoot {
    /// SyncRootManager 아래 키 이름(= 동기화 루트 ID).
    pub sync_root_id: String,
    /// `UserSyncRoots\<현재 사용자 SID>` 값.
    pub root_path: PathBuf,
}

/// 원천 한 번 읽기의 결과.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct SyncRootRead {
    pub roots: Vec<RawSyncRoot>,
    /// 키는 있는데 이 사용자의 경로 값을 읽지 못한(없음이 아닌 오류) 동기화 루트 ID — 숨기지 않고 그대로 둔다.
    pub unreadable: Vec<String>,
}

/// 원천 읽기 실패(목록 자체를 못 읽음) — Win32 오류 번호.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct EnumError {
    pub api: &'static str,
    pub code: i64,
}

/// 동기화 루트 목록의 원천. 운영 = [`WinSyncRootSource`], 시험 = 주입(루트 0·1·사라짐).
pub trait SyncRootSource {
    fn read(&self) -> Result<SyncRootRead, EnumError>;
}

/// 실제 레지스트리(HKLM SyncRootManager) + 현재 사용자 SID.
#[derive(Clone, Copy, Debug, Default)]
pub struct WinSyncRootSource;

impl SyncRootSource for WinSyncRootSource {
    fn read(&self) -> Result<SyncRootRead, EnumError> {
        let sid = current_user_sid_string()?;
        read_sync_roots(&sid)
    }
}

/// 열린 레지스트리 키 — drop 에서 닫는다.
struct Key(HKEY);

impl Drop for Key {
    fn drop(&mut self) {
        // SAFETY: RegOpenKeyExW 가 준 유효한 키이고 한 번만 닫는다.
        unsafe {
            let _ = RegCloseKey(self.0);
        }
    }
}

fn wide_nul(s: &str) -> Vec<u16> {
    s.encode_utf16().chain(std::iter::once(0)).collect()
}

fn open_key(parent: HKEY, sub: &[u16]) -> Result<Key, i64> {
    let mut out = HKEY::default();
    // SAFETY: sub 는 NUL 로 끝나는 UTF-16, out 은 출력 자리. 읽기 권한만.
    let rc = unsafe { RegOpenKeyExW(parent, PCWSTR(sub.as_ptr()), Some(0), KEY_READ | KEY_WOW64_64KEY, &mut out) };
    if rc == ERROR_SUCCESS { Ok(Key(out)) } else { Err(i64::from(rc.0)) }
}

/// SyncRootManager 아래 키 이름들. 키가 없으면 빈 목록(동기화 루트 0개 — 실패가 아님).
fn enum_subkeys(key: &Key) -> Result<Vec<Vec<u16>>, i64> {
    let mut names = Vec::new();
    let mut index = 0u32;
    loop {
        let mut buf = [0u16; 256];
        let mut len = buf.len() as u32;
        // SAFETY: buf 는 len 문자 크기, 나머지 출력은 쓰지 않음(None).
        let rc = unsafe { RegEnumKeyExW(key.0, index, Some(PWSTR(buf.as_mut_ptr())), &mut len, None, None, None, None) };
        if rc == ERROR_NO_MORE_ITEMS {
            return Ok(names);
        }
        if rc == ERROR_MORE_DATA {
            // 255자를 넘는 키 이름은 레지스트리 한계 밖 — 동기화 루트 ID(174자 이하)일 수 없으므로 건너뛴다.
            index += 1;
            continue;
        }
        if rc != ERROR_SUCCESS {
            return Err(i64::from(rc.0));
        }
        let n = (len as usize).min(buf.len());
        names.push(buf[..n].to_vec());
        index += 1;
        if index > 10_000 {
            // 비정상적으로 많은 키 — 끝없이 돌지 않는다.
            return Ok(names);
        }
    }
}

/// REG_SZ 값 하나(끝 NUL 제외). 값이 없으면 `Ok(None)`.
fn get_sz(key: &Key, sub: &[u16], value: &[u16]) -> Result<Option<Vec<u16>>, i64> {
    let mut size = 0u32;
    // SAFETY: 데이터 없이 크기만 묻는다(문서: pvData NULL + pcbData → 필요 바이트 수, ERROR_SUCCESS).
    let rc = unsafe {
        RegGetValueW(key.0, PCWSTR(sub.as_ptr()), PCWSTR(value.as_ptr()), RRF_RT_REG_SZ, None, None, Some(&mut size))
    };
    if rc == ERROR_FILE_NOT_FOUND {
        return Ok(None);
    }
    if rc != ERROR_SUCCESS {
        return Err(i64::from(rc.0));
    }
    // 값이 그 사이 커질 수 있어 두 번까지 다시 묻는다.
    for _ in 0..3 {
        let mut buf = vec![0u16; (size as usize).div_ceil(2) + 1];
        let mut bytes = u32::try_from(buf.len() * 2).map_err(|_| i64::from(ERROR_MORE_DATA.0))?;
        // SAFETY: buf 는 bytes 바이트, 형식은 REG_SZ 로 제한.
        let rc = unsafe {
            RegGetValueW(
                key.0,
                PCWSTR(sub.as_ptr()),
                PCWSTR(value.as_ptr()),
                RRF_RT_REG_SZ,
                None,
                Some(buf.as_mut_ptr().cast()),
                Some(&mut bytes),
            )
        };
        if rc == ERROR_MORE_DATA {
            size = bytes;
            continue;
        }
        if rc == ERROR_FILE_NOT_FOUND {
            return Ok(None);
        }
        if rc != ERROR_SUCCESS {
            return Err(i64::from(rc.0));
        }
        let chars = (bytes as usize / 2).min(buf.len());
        buf.truncate(chars);
        while buf.last() == Some(&0) {
            buf.pop();
        }
        return Ok(Some(buf));
    }
    Err(i64::from(ERROR_MORE_DATA.0))
}

/// 주어진 사용자 SID 의 동기화 루트를 읽는다.
pub fn read_sync_roots(user_sid: &str) -> Result<SyncRootRead, EnumError> {
    let manager = match open_key(HKEY_LOCAL_MACHINE, &wide_nul(SYNC_ROOT_MANAGER_KEY)) {
        Ok(k) => k,
        Err(code) if code == i64::from(ERROR_FILE_NOT_FOUND.0) => return Ok(SyncRootRead::default()),
        Err(code) => return Err(EnumError { api: "RegOpenKeyExW", code }),
    };
    let names = enum_subkeys(&manager).map_err(|code| EnumError { api: "RegEnumKeyExW", code })?;
    let sid_w = wide_nul(user_sid);
    let mut out = SyncRootRead::default();
    for name in names {
        if name.is_empty() || name.len() > SYNC_ROOT_ID_MAX {
            continue;
        }
        let id = String::from_utf16_lossy(&name);
        let mut sub = name.clone();
        sub.push(u16::from(b'\\'));
        sub.extend(USER_SYNC_ROOTS.encode_utf16());
        sub.push(0);
        match get_sz(&manager, &sub, &sid_w) {
            Ok(Some(path)) if !path.is_empty() => {
                out.roots.push(RawSyncRoot { sync_root_id: id, root_path: PathBuf::from(OsString::from_wide(&path)) });
            }
            // 값 없음·빈 값 = 이 사용자의 루트가 아님(다른 사용자 SID 의 등록)
            Ok(_) => {}
            Err(_) => out.unreadable.push(id),
        }
    }
    Ok(out)
}

/// 현재 프로세스 사용자의 SID 문자열(`S-1-5-21-…`).
pub fn current_user_sid_string() -> Result<String, EnumError> {
    let mut token = windows::Win32::Foundation::HANDLE::default();
    // SAFETY: 의사 핸들(닫지 않음)의 토큰을 조회 권한으로 연다.
    unsafe { OpenProcessToken(GetCurrentProcess(), TOKEN_QUERY, &mut token) }
        .map_err(|e| EnumError { api: "OpenProcessToken", code: win32_code(e.code().0 as u32) })?;
    let token = OwnedHandle(token);
    let mut need = 0u32;
    // SAFETY: 크기만 묻는다 — 오류 122(버퍼 부족)가 정상.
    let _ = unsafe { GetTokenInformation(token.0, TokenUser, None, 0, &mut need) };
    if need == 0 || need > 4096 {
        return Err(EnumError { api: "GetTokenInformation", code: i64::from(need) });
    }
    let mut buf = vec![0u64; (need as usize).div_ceil(8)];
    // SAFETY: buf 는 need 바이트 이상, 8바이트 정렬.
    unsafe { GetTokenInformation(token.0, TokenUser, Some(buf.as_mut_ptr().cast()), need, &mut need) }
        .map_err(|e| EnumError { api: "GetTokenInformation", code: win32_code(e.code().0 as u32) })?;
    // SAFETY: buf 는 GetTokenInformation(TokenUser) 가 채운 TOKEN_USER 로 시작한다(정렬 8), buf 가 살아 있는 동안만 쓴다.
    let sid = unsafe { (*(buf.as_ptr().cast::<TOKEN_USER>())).User.Sid };
    let mut text = PWSTR::null();
    // SAFETY: sid 는 위 버퍼 안의 유효한 SID, text 는 출력 자리(LocalFree 로 푼다).
    unsafe { ConvertSidToStringSidW(sid, &mut text) }
        .map_err(|e| EnumError { api: "ConvertSidToStringSidW", code: win32_code(e.code().0 as u32) })?;
    // SAFETY: 성공했으므로 text 는 NUL 로 끝나는 UTF-16 문자열.
    let s = unsafe { text.to_string() };
    // SAFETY: ConvertSidToStringSidW 가 LocalAlloc 으로 준 버퍼를 한 번 푼다.
    unsafe {
        let _ = LocalFree(Some(HLOCAL(text.0.cast())));
    }
    s.map_err(|_| EnumError { api: "ConvertSidToStringSidW", code: 0 })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sid_string_has_standard_shape() {
        let sid = current_user_sid_string().unwrap();
        assert!(sid.starts_with("S-1-"), "표준 S-R-I-S… 모양");
        assert!(sid.split('-').skip(1).all(|p| !p.is_empty() && p.bytes().all(|b| b.is_ascii_digit())));
    }

    #[test]
    fn key_constant_matches_doc() {
        assert_eq!(
            SYNC_ROOT_MANAGER_KEY,
            r"SOFTWARE\Microsoft\Windows\CurrentVersion\Explorer\SyncRootManager",
            "문서: HKLM\\Software\\Microsoft\\Windows\\CurrentVersion\\Explorer\\SyncRootManager (키 이름은 대소문자 무시)"
        );
    }
}
