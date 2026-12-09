//! 보안 도우미 — 현재 사용자 SID, SDDL → 보안 기술자, 프로세스 소유자 비교, 핸들 소유, 버퍼 지우기.
//! 파이프 서버·중계기 쪽 클라이언트·토큰 파일이 같이 쓴다.
//!
//! 공식 문서 대조(learn.microsoft.com, 2026-11-12 — 근거 목록은 [`super`] 머리말):
//! - `ConvertStringSecurityDescriptorToSecurityDescriptorW`: 두 번째 인자는 `SDDL_REVISION_1` 이어야 하고, 돌려준 보안
//!   기술자는 `LocalFree` 로 푼다.
//! - SDDL: `D:P` = 보호된 DACL(상속 끊음, `SDDL_PROTECTED`), ACE `(A;;GA;;;<SID>)` = 그 SID 에 `GENERIC_ALL` 허용
//!   (`SDDL_GENERIC_ALL`), `FA` = 파일 전체 권한, `SY` = LocalSystem.
//! - `OpenProcessToken` 은 `PROCESS_QUERY_LIMITED_INFORMATION` 핸들로 되고, `GetTokenInformation(TokenUser)` 는 크기를 먼저
//!   묻는다(오류 122) — R2c `modes/win/owner.rs` 와 같은 절차.

use std::ffi::c_void;
use windows::Win32::Foundation::{CloseHandle, HANDLE, HLOCAL, LocalFree};
use windows::Win32::Security::Authorization::{
    ConvertSidToStringSidW, ConvertStringSecurityDescriptorToSecurityDescriptorW, SDDL_REVISION_1,
};
use windows::Win32::Security::{
    EqualSid, GetTokenInformation, PSECURITY_DESCRIPTOR, PSID, SECURITY_ATTRIBUTES, TOKEN_QUERY, TOKEN_USER, TokenUser,
};
use windows::Win32::System::Threading::{
    GetCurrentProcess, OpenProcess, OpenProcessToken, PROCESS_QUERY_LIMITED_INFORMATION,
};
use windows::core::{HSTRING, PWSTR};

/// `windows::core::Error` → Win32 오류 번호(HRESULT 0x8007xxxx 의 아래 16비트, 아니면 HRESULT 그대로).
pub fn win32_of(e: &windows::core::Error) -> u32 {
    let h = e.code().0 as u32;
    if h >> 16 == 0x8007 { h & 0xFFFF } else { h }
}

/// 소유한 핸들 — drop 에서 한 번 닫는다.
pub struct Owned(pub HANDLE);

impl Drop for Owned {
    fn drop(&mut self) {
        if !self.0.is_invalid() {
            // SAFETY: 이 구조체가 유일한 소유자이고 한 번만 닫는다. 닫기 실패는 할 수 있는 것이 없다.
            unsafe {
                let _ = CloseHandle(self.0);
            }
        }
    }
}

/// 버퍼를 0 으로 덮는다. 최적화로 지워지지 않게 휘발성 쓰기 + 순서 울타리(`SecureZeroMemory` 와 같은 목적 —
/// CryptUnprotectData 문서가 민감 데이터를 다 쓴 뒤 지우라고 권한다).
pub fn wipe(buf: &mut [u8]) {
    for b in buf.iter_mut() {
        // SAFETY: b 는 유효한 &mut u8.
        unsafe { std::ptr::write_volatile(b, 0) };
    }
    std::sync::atomic::compiler_fence(std::sync::atomic::Ordering::SeqCst);
}

/// 길이가 같으면 내용과 무관하게 같은 시간이 드는 비교(토큰 비교). 길이는 비밀이 아니다(늘 64자).
pub fn constant_time_eq(a: &[u8], b: &[u8]) -> bool {
    if a.len() != b.len() {
        return false;
    }
    let mut diff = 0u8;
    for (x, y) in a.iter().zip(b.iter()) {
        diff |= x ^ y;
    }
    // black_box: 컴파일러가 누적 비교를 조기 종료 분기로 바꾸지 못하게 한다.
    std::hint::black_box(diff) == 0
}

/// `TOKEN_USER` 를 담은 버퍼(SID 가 구조체 뒤에 붙는다 — 8바이트 정렬).
pub struct TokenUserBuf(Vec<u64>);

impl TokenUserBuf {
    pub fn sid(&self) -> PSID {
        // SAFETY: 버퍼는 GetTokenInformation(TokenUser) 가 채운 TOKEN_USER 로 시작한다(정렬 8). 반환 값은 버퍼가 살아
        // 있는 동안만 쓴다(호출자가 &self 를 붙잡고 있다).
        unsafe { (*(self.0.as_ptr().cast::<TOKEN_USER>())).User.Sid }
    }

    /// 두 사용자 SID 가 같은가.
    pub fn same_as(&self, other: &TokenUserBuf) -> bool {
        // SAFETY: 두 SID 는 각 버퍼 안에 있고 버퍼가 살아 있다.
        unsafe { EqualSid(self.sid(), other.sid()) }.is_ok()
    }

    /// `S-1-5-21-…` 문자열.
    pub fn sid_string(&self) -> Result<String, u32> {
        let mut text = PWSTR::null();
        // SAFETY: sid 는 버퍼 안의 유효한 SID, text 는 출력 자리(LocalFree 로 푼다).
        unsafe { ConvertSidToStringSidW(self.sid(), &mut text) }.map_err(|e| win32_of(&e))?;
        // SAFETY: 성공했으므로 text 는 NUL 로 끝나는 UTF-16 문자열.
        let s = unsafe { text.to_string() };
        // SAFETY: ConvertSidToStringSidW 가 LocalAlloc 으로 준 버퍼를 한 번 푼다.
        unsafe {
            let _ = LocalFree(Some(HLOCAL(text.0.cast())));
        }
        s.map_err(|_| 0)
    }
}

/// 프로세스 핸들(또는 의사 핸들)의 토큰 사용자.
fn token_user_of(process: HANDLE) -> Result<TokenUserBuf, u32> {
    let mut token = HANDLE::default();
    // SAFETY: process 는 QUERY_LIMITED 권한 핸들(또는 의사 핸들), token 은 출력 자리.
    unsafe { OpenProcessToken(process, TOKEN_QUERY, &mut token) }.map_err(|e| win32_of(&e))?;
    let token = Owned(token);
    let mut need = 0u32;
    // SAFETY: 크기만 묻는다(버퍼 없음) — 오류 122(버퍼 부족)가 정상.
    let _ = unsafe { GetTokenInformation(token.0, TokenUser, None, 0, &mut need) };
    if need == 0 || need > 4096 {
        return Err(need);
    }
    let mut buf = vec![0u64; (need as usize).div_ceil(8)];
    // SAFETY: buf 는 need 바이트 이상, 8바이트 정렬.
    unsafe { GetTokenInformation(token.0, TokenUser, Some(buf.as_mut_ptr().cast()), need, &mut need) }
        .map_err(|e| win32_of(&e))?;
    Ok(TokenUserBuf(buf))
}

/// 이 프로세스의 사용자.
pub fn current_user() -> Result<TokenUserBuf, u32> {
    // SAFETY: 의사 핸들 — 닫지 않는다.
    token_user_of(unsafe { GetCurrentProcess() })
}

/// 프로세스 번호 `pid` 의 사용자. 열 수 없으면 오류(호출자는 "다른 사용자"로 본다 — fail-closed).
pub fn user_of_pid(pid: u32) -> Result<TokenUserBuf, u32> {
    // SAFETY: 조회 전용 권한으로 연다. 실패는 오류로 돌려준다.
    let h = unsafe { OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, false, pid) }.map_err(|e| win32_of(&e))?;
    let h = Owned(h);
    token_user_of(h.0)
}

/// SDDL 로 만든 자기 상대 보안 기술자 — drop 에서 `LocalFree`.
pub struct SecurityDescriptor(PSECURITY_DESCRIPTOR);

impl SecurityDescriptor {
    pub fn from_sddl(sddl: &str) -> Result<SecurityDescriptor, u32> {
        let mut sd = PSECURITY_DESCRIPTOR::default();
        let text = HSTRING::from(sddl);
        // SAFETY: text 는 NUL 로 끝나는 UTF-16, sd 는 출력 자리.
        unsafe { ConvertStringSecurityDescriptorToSecurityDescriptorW(&text, SDDL_REVISION_1, &mut sd, None) }
            .map_err(|e| win32_of(&e))?;
        Ok(SecurityDescriptor(sd))
    }

    pub fn raw(&self) -> PSECURITY_DESCRIPTOR {
        self.0
    }

    /// 상속되지 않는 핸들용 `SECURITY_ATTRIBUTES`. 이 값보다 오래 쓰지 않는다.
    pub fn attributes(&self) -> SECURITY_ATTRIBUTES {
        SECURITY_ATTRIBUTES {
            nLength: std::mem::size_of::<SECURITY_ATTRIBUTES>() as u32,
            lpSecurityDescriptor: self.0.0.cast::<c_void>(),
            bInheritHandle: false.into(),
        }
    }
}

impl Drop for SecurityDescriptor {
    fn drop(&mut self) {
        if !self.0.0.is_null() {
            // SAFETY: Convert…ToSecurityDescriptorW 가 LocalAlloc 으로 준 버퍼를 한 번 푼다.
            unsafe {
                let _ = LocalFree(Some(HLOCAL(self.0.0)));
            }
        }
    }
}

/// 파이프 보안 기술자 SDDL: 소유자 = 현재 사용자, 보호된 DACL 에 현재 사용자만 전체 권한(D-2). 무결성 표지는 두지
/// 않는다 — 표지 없는 개체는 보통(medium)으로 취급돼 낮은 무결성 프로세스(브라우저 샌드박스 등)는 쓰지 못한다
/// (Mandatory Integrity Control 문서).
pub fn pipe_sddl(user_sid: &str) -> String {
    format!("O:{user_sid}D:P(A;;GA;;;{user_sid})")
}

/// 토큰 파일 SDDL: 보호된 DACL(상속 끊음)에 현재 사용자·SYSTEM 만 전체 권한(D-3).
pub fn private_file_sddl(user_sid: &str) -> String {
    format!("D:P(A;;FA;;;{user_sid})(A;;FA;;;SY)")
}
