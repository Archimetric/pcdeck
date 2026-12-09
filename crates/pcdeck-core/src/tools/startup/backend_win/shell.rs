//! 셸·파일 쪽 실제 호출 — 알려진 폴더, 환경 변수 펼치기, 바로 가기 읽기, 폴더 열어 선택, 버전 정보 `CompanyName`, 시스템 폴더.
//!
//! ## 공식 문서 (learn.microsoft.com, 2026-11-30 대조)
//! - `IShellLinkW::GetPath(pszFile, cch, pfd, SLGP_RAWPATH)`: "raw path … might not exist and may include environment variables that need to be
//!   expanded". 경로 없이 성공하면 S_FALSE + 빈 문자열. `GetArguments(pszArgs, cch)`: 버퍼가 작으면 **조용히 자를 수 있다** → 버퍼를 다 채우면
//!   잘린 것으로 보고 판정 실패(보호)로 다룬다. `Resolve` 는 부르지 않는다(M-9 ④ — 대상 찾기가 네트워크·검색을 할 수 있다).
//! - `IPersistFile::Load(pszFileName, STGM_READ)`: 절대 경로 파일을 연다(초기화만 — 사용자에게 보이지 않음).
//! - `SHParseDisplayName(name, NULL, &pidl, 0, NULL)` + `SHOpenFolderAndSelectItems(pidl, 0, NULL, 0)`: cidl 이 0 이면 pidl 은 선택할 항목
//!   하나를 가리키고 "This function opens the parent folder and selects that item" — 파일을 실행하지 않는다(L-4). 부르기 전에 COM 초기화가
//!   필요하다(Remarks). pidl 은 `ILFree` 로 푼다. `SHParseDisplayName` 은 화면 스레드가 아닌 곳에서 부르라고 한다(대시보드 작업 스레드).
//! - `GetFileVersionInfoSizeW`/`GetFileVersionInfoW`/`VerQueryValueW`: `\VarFileInfo\Translation` 의 (언어, 코드 페이지) 쌍으로
//!   `\StringFileInfo\%04x%04x\CompanyName` 을 읽는다. 결과 포인터는 버전 정보 버퍼 안을 가리키고 길이는 글자 수. 서명 확인
//!   (`WinVerifyTrust`)은 하지 않는다(M-9 ② — 폐기 확인이 인터넷으로 나간다).
//! - `ExpandEnvironmentStringsW`·`SHGetKnownFolderPath`·`GetSystemDirectoryW`·`GetWindowsDirectoryW`: 상위 파일 머리 주석.
//! - `CoInitializeEx`: S_OK·S_FALSE 면 같은 스레드에서 `CoUninitialize` 로 짝을 맞춘다. 다른 모드로 이미 초기화됐으면(RPC_E_CHANGED_MODE)
//!   그대로 쓴다(짝 맞출 것 없음).

use super::super::backend::{BackendError, Shortcut};
use super::wide;
use windows::Win32::System::Com::{
    CLSCTX_INPROC_SERVER, COINIT_APARTMENTTHREADED, COINIT_DISABLE_OLE1DDE, CoCreateInstance, CoInitializeEx, CoTaskMemFree, CoUninitialize,
    IPersistFile, STGM_READ,
};
use windows::Win32::UI::Shell::{IShellLinkW, ILFree, KF_FLAG_DONT_VERIFY, SHGetKnownFolderPath, SHOpenFolderAndSelectItems, SHParseDisplayName, SLGP_RAWPATH, ShellLink};
use windows::core::{GUID, Interface, PCWSTR};

/// 바로 가기 경로·인자 버퍼(글자). 인자가 이만큼 차면 잘린 것으로 본다.
const LINK_CHARS: usize = 32_768;
/// 버전 정보 상한(16 MiB).
const MAX_VERSION_INFO: u32 = 16 << 20;

fn hr(e: windows::core::Error) -> BackendError {
    BackendError::Os(e.code().0 as u32)
}

/// 이 스레드의 COM 초기화 한 번(짝은 drop 에서).
struct ComScope(bool);

impl ComScope {
    fn enter() -> ComScope {
        // SAFETY: 예약 인자 NULL. 결과가 성공(S_OK·S_FALSE)일 때만 drop 에서 짝을 맞춘다.
        let r = unsafe { CoInitializeEx(None, COINIT_APARTMENTTHREADED | COINIT_DISABLE_OLE1DDE) };
        ComScope(r.is_ok())
    }
}

impl Drop for ComScope {
    fn drop(&mut self) {
        if self.0 {
            // SAFETY: 같은 스레드에서 성공한 CoInitializeEx 와 짝.
            unsafe { CoUninitialize() };
        }
    }
}

fn from_wide_buf(buf: &[u16]) -> String {
    let end = buf.iter().position(|&c| c == 0).unwrap_or(buf.len());
    String::from_utf16_lossy(&buf[..end])
}

/// 알려진 폴더 경로. 실패면 `None`.
pub(super) fn known_folder(id: &GUID) -> Option<String> {
    // SAFETY: 알려진 폴더 GUID 상수, 존재 확인·생성 없음(KF_FLAG_DONT_VERIFY), 토큰 NULL(현재 사용자).
    let p = unsafe { SHGetKnownFolderPath(id, KF_FLAG_DONT_VERIFY, None) }.ok()?;
    // SAFETY: 성공한 결과는 NUL 로 끝나는 문자열 — 복사한 뒤 문서대로 CoTaskMemFree 로 푼다.
    let s = unsafe { p.to_string() }.ok();
    unsafe { CoTaskMemFree(Some(p.0 as *const core::ffi::c_void)) };
    s.filter(|v| !v.is_empty())
}

/// 환경 변수 펼치기.
pub(super) fn expand(text: &str) -> Option<String> {
    let src = wide(text);
    let mut buf = vec![0u16; text.len().max(64) * 2 + 64];
    for _ in 0..4 {
        // SAFETY: NUL 로 끝나는 원본과 쓰기 가능한 버퍼(크기는 슬라이스 길이로 넘어간다). 원본과 버퍼는 다른 메모리.
        let n = unsafe { windows::Win32::System::Environment::ExpandEnvironmentStringsW(PCWSTR(src.as_ptr()), Some(&mut buf)) } as usize;
        if n == 0 {
            return None;
        }
        if n <= buf.len() {
            return Some(from_wide_buf(&buf[..n]));
        }
        if n > 1 << 20 {
            return None;
        }
        buf.resize(n, 0);
    }
    None
}

/// 바로 가기 읽기(`Resolve` 없음).
pub(super) fn read_shortcut(path: &str) -> Result<Shortcut, BackendError> {
    let _com = ComScope::enter();
    // SAFETY: 셸 링크 클래스 하나를 프로세스 안에 만든다(바깥 객체 없음).
    let link: IShellLinkW = unsafe { CoCreateInstance(&ShellLink, None, CLSCTX_INPROC_SERVER) }.map_err(hr)?;
    let file: IPersistFile = link.cast().map_err(hr)?;
    let w = wide(path);
    // SAFETY: NUL 로 끝나는 절대 경로, 읽기 모드.
    unsafe { file.Load(PCWSTR(w.as_ptr()), STGM_READ) }.map_err(hr)?;
    let mut target = vec![0u16; LINK_CHARS];
    // SAFETY: 버퍼 길이를 슬라이스로 넘긴다. pfd = NULL(추가 정보 없음 — 문서), 원래 경로(SLGP_RAWPATH).
    unsafe { link.GetPath(&mut target, std::ptr::null_mut(), SLGP_RAWPATH.0 as u32) }.map_err(hr)?;
    let mut args = vec![0u16; LINK_CHARS];
    // SAFETY: 버퍼 길이를 슬라이스로 넘긴다.
    unsafe { link.GetArguments(&mut args) }.map_err(hr)?;
    let raw_target = from_wide_buf(&target);
    let arguments = from_wide_buf(&args);
    let arguments_truncated = arguments.encode_utf16().count() >= LINK_CHARS - 1;
    Ok(Shortcut { raw_target, arguments, arguments_truncated })
}

/// 파일을 실행하지 않고 그 폴더를 열어 선택한다.
pub(super) fn open_folder_select(path: &str) -> Result<(), BackendError> {
    let _com = ComScope::enter();
    let w = wide(path);
    let mut pidl: *mut windows::Win32::UI::Shell::Common::ITEMIDLIST = std::ptr::null_mut();
    // SAFETY: NUL 로 끝나는 경로, 바인드 문맥 없음, 속성 질의 없음. 성공하면 pidl 을 받는다(실패면 NULL — 문서).
    unsafe { SHParseDisplayName(PCWSTR(w.as_ptr()), None, &mut pidl, 0, None) }.map_err(hr)?;
    if pidl.is_null() {
        return Err(BackendError::Os(0x8000_4005));
    }
    // SAFETY: 항목 하나를 가리키는 완전한 pidl, 선택 배열 없음(cidl 0 → 부모 폴더를 열고 그 항목을 선택 — 문서), 플래그 0.
    let r = unsafe { SHOpenFolderAndSelectItems(pidl, None, 0) };
    // SAFETY: SHParseDisplayName 이 준 pidl 을 한 번만 푼다.
    unsafe { ILFree(Some(pidl)) };
    r.map_err(hr)
}

/// `VerQueryValueW` 로 버퍼 안의 (포인터, 길이)를 얻는다. 포인터가 버퍼 밖이면 `None`.
fn query(block: &[u8], sub: &str) -> Option<(usize, usize)> {
    let w = wide(sub);
    let mut ptr: *mut core::ffi::c_void = std::ptr::null_mut();
    let mut len = 0u32;
    // SAFETY: block 은 GetFileVersionInfoW 가 채운 버퍼, 하위 블록 이름은 NUL 로 끝나는 UTF-16, 출력은 지역 변수.
    let ok = unsafe { windows::Win32::Storage::FileSystem::VerQueryValueW(block.as_ptr().cast(), PCWSTR(w.as_ptr()), &mut ptr, &mut len) };
    if !ok.as_bool() || ptr.is_null() || len == 0 {
        return None;
    }
    let start = (ptr as usize).checked_sub(block.as_ptr() as usize)?;
    if start >= block.len() {
        return None;
    }
    Some((start, len as usize))
}

/// 버전 정보 `CompanyName`(빈 값이면 `None`).
pub(super) fn company_name(path: &str) -> Option<String> {
    let w = wide(path);
    // SAFETY: NUL 로 끝나는 경로, 핸들 출력 없음.
    let size = unsafe { windows::Win32::Storage::FileSystem::GetFileVersionInfoSizeW(PCWSTR(w.as_ptr()), None) };
    if size == 0 || size > MAX_VERSION_INFO {
        return None;
    }
    let mut block = vec![0u8; size as usize];
    // SAFETY: block 은 size 바이트 쓰기 가능.
    unsafe { windows::Win32::Storage::FileSystem::GetFileVersionInfoW(PCWSTR(w.as_ptr()), None, size, block.as_mut_ptr().cast()) }.ok()?;
    let mut pairs: Vec<(u16, u16)> = Vec::new();
    if let Some((start, len)) = query(&block, r"\VarFileInfo\Translation") {
        let end = start.checked_add(len)?.min(block.len());
        for c in block[start..end].chunks_exact(4) {
            pairs.push((u16::from_le_bytes([c[0], c[1]]), u16::from_le_bytes([c[2], c[3]])));
        }
    }
    pairs.extend([(0x0409, 0x04B0), (0x0409, 0x04E4)]);
    for (lang, cp) in pairs {
        let Some((start, chars)) = query(&block, &format!(r"\StringFileInfo\{lang:04x}{cp:04x}\CompanyName")) else { continue };
        let end = start.checked_add(chars.checked_mul(2)?)?.min(block.len());
        let units: Vec<u16> = block[start..end].chunks_exact(2).map(|c| u16::from_le_bytes([c[0], c[1]])).collect();
        let s = from_wide_buf(&units);
        let s = s.trim();
        if !s.is_empty() {
            return Some(s.to_owned());
        }
    }
    None
}

/// 시스템 폴더·Windows 폴더.
pub(super) fn search_dirs() -> Vec<String> {
    let mut out = Vec::new();
    let mut buf = vec![0u16; 1024];
    // SAFETY: 쓰기 가능한 버퍼(길이는 슬라이스로). 반환 = 글자 수(NUL 제외), 모자라면 필요한 크기 — 그때는 건너뛴다.
    let n = unsafe { windows::Win32::System::SystemInformation::GetSystemDirectoryW(Some(&mut buf)) } as usize;
    if n > 0 && n < buf.len() {
        out.push(String::from_utf16_lossy(&buf[..n]));
    }
    // SAFETY: 위와 같다.
    let n = unsafe { windows::Win32::System::SystemInformation::GetWindowsDirectoryW(Some(&mut buf)) } as usize;
    if n > 0 && n < buf.len() {
        out.push(String::from_utf16_lossy(&buf[..n]));
    }
    out
}
