//! 설치기의 **유일한** 파일 변경 지점 — 지우기·이름 바꾸기·목록 원자 교체·복사·빈 폴더 지우기 (`tools/check_cleanup_paths.py`
//! 허용 목록: "CTO 결정 2026-11-20 [위임] SPEC-R6 §2"). 다른 모듈은 이 파일의 함수로만 파일을 바꾼다(새 파일 쓰기 `create_new`
//! 는 덮어쓰지 않으므로 예외 — `write_new`).
//!
//! 지우는 경우는 셋뿐이다(SPEC-R6 §2.2·§2.4):
//! 1. 제거 ⑥ — 설치 목록에 있는 이름이면서 SHA-256 이 목록과 같은 파일, `pending_old` 의 파일, 목록 파일 자신, 빈 설치 폴더.
//! 2. 설치·업데이트 ③ — 교체 뒤 남은 `.<이름>.pcdeck-old`(못 지우면 목록의 `pending_old` 로 넘긴다).
//! 3. 설치·업데이트 실패 정리 — 이번 실행이 쓴 `.<이름>.pcdeck-new`(또는 지난 실패가 남긴 같은 이름).
//!
//! 지울 때는 **재분석 지점을 따라가지 않는다**: `FILE_FLAG_OPEN_REPARSE_POINT` 로 그 이름 자체를 열고, 열린 핸들의 속성이
//! 재분석 지점·폴더면 손대지 않는다. 해시 대조와 지우기는 **같은 핸들**로 한다(대조한 파일 = 지운 파일 — 열고 나서 바뀌치기
//! 할 틈 없음). 지우기 = 그 핸들에 `FileDispositionInfo`(닫힐 때 삭제).

use crate::sha256::Sha256;
use std::ffi::OsStr;
use std::os::windows::ffi::OsStrExt;
use std::path::Path;
use windows::Win32::Foundation::{CloseHandle, GENERIC_READ, HANDLE};
use windows::Win32::Storage::FileSystem::{
    BY_HANDLE_FILE_INFORMATION, CopyFileW, CreateDirectoryW, CreateFileW, DELETE, FILE_ATTRIBUTE_DIRECTORY,
    FILE_ATTRIBUTE_REPARSE_POINT, FILE_DISPOSITION_INFO, FILE_FLAG_BACKUP_SEMANTICS, FILE_FLAG_OPEN_REPARSE_POINT,
    FILE_SHARE_DELETE, FILE_SHARE_READ, FileDispositionInfo, GetFileAttributesW, GetFileInformationByHandle,
    INVALID_FILE_ATTRIBUTES, MOVEFILE_REPLACE_EXISTING, MOVEFILE_WRITE_THROUGH, MoveFileExW, OPEN_EXISTING, ReadFile,
    RemoveDirectoryW, SetFileInformationByHandle,
};
use windows::core::PCWSTR;

/// NUL 로 끝나는 UTF-16 경로.
pub fn wide(p: &Path) -> Vec<u16> {
    wide_os(p.as_os_str())
}

pub fn wide_os(s: &OsStr) -> Vec<u16> {
    s.encode_wide().chain(std::iter::once(0)).collect()
}

/// 기록용 고유 번호: 그 이름이 보통 파일·보통 폴더가 아님(재분석 지점 등 — 손대지 않음). Win32 번호와 겹치지 않는 사용자 정의 영역.
pub const NOT_PLAIN: u32 = 0xE000_0001;

/// `windows` 오류 → Win32 오류 번호(Win32 계열이 아니면 HRESULT 그대로).
pub fn win32(e: &windows::core::Error) -> u32 {
    let h = e.code().0 as u32;
    if h & 0xFFFF_0000 == 0x8007_0000 { h & 0xFFFF } else { h }
}

/// 그 이름에 무엇이 있는가(마지막 조각이 재분석 지점이어도 따라가지 않는다 — `GetFileAttributesW` 는 링크 자신의 속성을 준다).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    Missing,
    File,
    Dir,
    /// 심볼릭 링크·정션 등(파일이든 폴더든)
    Reparse,
}

pub fn kind(p: &Path) -> Result<Kind, u32> {
    let w = wide(p);
    let a = unsafe { GetFileAttributesW(PCWSTR(w.as_ptr())) };
    if a == INVALID_FILE_ATTRIBUTES {
        let e = unsafe { windows::Win32::Foundation::GetLastError() }.0;
        return if e == 2 || e == 3 { Ok(Kind::Missing) } else { Err(e) };
    }
    Ok(if a & FILE_ATTRIBUTE_REPARSE_POINT.0 != 0 {
        Kind::Reparse
    } else if a & FILE_ATTRIBUTE_DIRECTORY.0 != 0 {
        Kind::Dir
    } else {
        Kind::File
    })
}

/// 지우기 결과. `Kept` 는 남겼다는 뜻 — 실패가 아니라 규칙대로 남긴 경우(재분석 지점·해시 다름)도 포함한다.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Removed {
    Deleted,
    Missing,
    Kept(Keep),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Keep {
    Reparse,
    Directory,
    HashMismatch,
    /// Win32 오류(실행 중인 파일·공유 위반 등)
    Failed(u32),
}

impl Keep {
    pub fn code(self) -> String {
        match self {
            Keep::Reparse => "reparse".to_owned(),
            Keep::Directory => "directory".to_owned(),
            Keep::HashMismatch => "hash_mismatch".to_owned(),
            Keep::Failed(e) => format!("win32_{e}"),
        }
    }
}

struct Owned(HANDLE);

impl Drop for Owned {
    fn drop(&mut self) {
        unsafe {
            let _ = CloseHandle(self.0);
        }
    }
}

/// 그 이름의 **파일**을 (재분석 지점을 따라가지 않고) 열어, `expect_sha` 가 있으면 같은 핸들로 읽은 내용의 SHA-256 이 같을 때만
/// 지운다. 폴더·재분석 지점·해시 다름은 남긴다.
pub fn remove_file_checked(p: &Path, expect_sha: Option<&str>) -> Removed {
    let w = wide(p);
    let h = match unsafe {
        CreateFileW(
            PCWSTR(w.as_ptr()),
            GENERIC_READ.0 | DELETE.0,
            FILE_SHARE_READ | FILE_SHARE_DELETE,
            None,
            OPEN_EXISTING,
            FILE_FLAG_OPEN_REPARSE_POINT | FILE_FLAG_BACKUP_SEMANTICS,
            None,
        )
    } {
        Ok(h) => Owned(h),
        Err(e) => {
            let code = win32(&e);
            return if code == 2 || code == 3 { Removed::Missing } else { Removed::Kept(Keep::Failed(code)) };
        }
    };
    let mut info = BY_HANDLE_FILE_INFORMATION::default();
    if let Err(e) = unsafe { GetFileInformationByHandle(h.0, &mut info) } {
        return Removed::Kept(Keep::Failed(win32(&e)));
    }
    if info.dwFileAttributes & FILE_ATTRIBUTE_REPARSE_POINT.0 != 0 {
        return Removed::Kept(Keep::Reparse);
    }
    if info.dwFileAttributes & FILE_ATTRIBUTE_DIRECTORY.0 != 0 {
        return Removed::Kept(Keep::Directory);
    }
    if let Some(want) = expect_sha {
        match hash_handle(h.0) {
            Ok(got) if got == want => {}
            Ok(_) => return Removed::Kept(Keep::HashMismatch),
            Err(e) => return Removed::Kept(Keep::Failed(e)),
        }
    }
    let disp = FILE_DISPOSITION_INFO { DeleteFile: true };
    match unsafe {
        SetFileInformationByHandle(
            h.0,
            FileDispositionInfo,
            (&raw const disp).cast(),
            std::mem::size_of::<FILE_DISPOSITION_INFO>() as u32,
        )
    } {
        Ok(()) => Removed::Deleted, // 핸들이 닫히면(Owned drop) 지워진다
        Err(e) => Removed::Kept(Keep::Failed(win32(&e))),
    }
}

/// 열린 핸들을 처음부터 끝까지 읽어 SHA-256(소문자 16진).
fn hash_handle(h: HANDLE) -> Result<String, u32> {
    let mut s = Sha256::new();
    let mut buf = vec![0u8; 64 * 1024];
    loop {
        let mut got = 0u32;
        unsafe { ReadFile(h, Some(&mut buf), Some(&mut got), None) }.map_err(|e| win32(&e))?;
        if got == 0 {
            break;
        }
        s.update(&buf[..got as usize]);
    }
    Ok(crate::sha256::hex(&s.finish()))
}

/// 파일 내용의 SHA-256(재분석 지점이면 `Err`). 설치 직후 대조·제거 전 `pcdeck.exe` 대조에 쓴다.
pub fn hash_file(p: &Path) -> Result<String, u32> {
    match kind(p)? {
        Kind::File => {}
        Kind::Missing => return Err(2),
        Kind::Dir | Kind::Reparse => return Err(NOT_PLAIN),
    }
    let w = wide(p);
    let h = Owned(
        unsafe {
            CreateFileW(
                PCWSTR(w.as_ptr()),
                GENERIC_READ.0,
                FILE_SHARE_READ,
                None,
                OPEN_EXISTING,
                FILE_FLAG_OPEN_REPARSE_POINT,
                None,
            )
        }
        .map_err(|e| win32(&e))?,
    );
    hash_handle(h.0)
}

/// 덮어쓰지 않는 새 파일 쓰기(이미 있으면 `Err(80 ERROR_FILE_EXISTS)`) + 디스크 반영.
pub fn write_new(p: &Path, bytes: &[u8]) -> Result<(), u32> {
    use std::io::Write;
    let mut f = std::fs::OpenOptions::new()
        .write(true)
        .create_new(true)
        .open(p)
        .map_err(|e| e.raw_os_error().unwrap_or(0) as u32)?;
    f.write_all(bytes).map_err(|e| e.raw_os_error().unwrap_or(0) as u32)?;
    f.sync_all().map_err(|e| e.raw_os_error().unwrap_or(0) as u32)
}

/// 이름 바꾸기(덮어쓰지 않음). 같은 폴더 안에서만 쓴다.
pub fn rename(from: &Path, to: &Path) -> Result<(), u32> {
    let (f, t) = (wide(from), wide(to));
    unsafe { MoveFileExW(PCWSTR(f.as_ptr()), PCWSTR(t.as_ptr()), MOVEFILE_WRITE_THROUGH) }.map_err(|e| win32(&e))
}

/// 설치 목록 원자 교체 `[R-11]`: 같은 폴더의 임시 파일을 목록 이름으로 `MoveFileExW(REPLACE_EXISTING|WRITE_THROUGH)`.
/// 덮어쓰기 이동은 이 한 곳뿐이다(대상 = 설치 폴더의 `install-manifest.json` 하나).
pub fn replace_manifest(tmp: &Path, manifest: &Path) -> Result<(), u32> {
    let (f, t) = (wide(tmp), wide(manifest));
    unsafe { MoveFileExW(PCWSTR(f.as_ptr()), PCWSTR(t.as_ptr()), MOVEFILE_REPLACE_EXISTING | MOVEFILE_WRITE_THROUGH) }
        .map_err(|e| win32(&e))
}

/// 제거 ⑤: 설치기를 방금 만든 새 임시 폴더로 복사(대상이 이미 있으면 실패).
pub fn copy_new(from: &Path, to: &Path) -> Result<(), u32> {
    let (f, t) = (wide(from), wide(to));
    unsafe { CopyFileW(PCWSTR(f.as_ptr()), PCWSTR(t.as_ptr()), true) }.map_err(|e| win32(&e))
}

/// 새 폴더 만들기(이미 있으면 `Err(183)`).
pub fn create_dir_new(p: &Path) -> Result<(), u32> {
    let w = wide(p);
    unsafe { CreateDirectoryW(PCWSTR(w.as_ptr()), None) }.map_err(|e| win32(&e))
}

/// 빈 설치 폴더 지우기 — 재분석 지점이면 손대지 않는다. 비어 있지 않으면 OS 가 거부한다(`ERROR_DIR_NOT_EMPTY` 145).
pub fn remove_empty_dir(p: &Path) -> Result<(), u32> {
    match kind(p)? {
        Kind::Dir => {}
        Kind::Missing => return Ok(()),
        Kind::Reparse | Kind::File => return Err(NOT_PLAIN),
    }
    let w = wide(p);
    unsafe { RemoveDirectoryW(PCWSTR(w.as_ptr())) }.map_err(|e| win32(&e))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::test_dir::TestDir;

    #[test]
    fn checked_removal_rules() {
        let d = TestDir::new("pcdeck-setup-tests", "fsops");
        let f = d.path().join("a.bin");
        std::fs::write(&f, b"hello").unwrap();
        let sha = crate::sha256::hex_of(b"hello");
        assert_eq!(hash_file(&f), Ok(sha.clone()));
        // 해시가 다르면 남김
        let other = crate::sha256::hex_of(b"other");
        assert_eq!(remove_file_checked(&f, Some(&other)), Removed::Kept(Keep::HashMismatch));
        assert!(f.exists());
        // 같으면 지움
        assert_eq!(remove_file_checked(&f, Some(&sha)), Removed::Deleted);
        assert!(!f.exists());
        assert_eq!(remove_file_checked(&f, None), Removed::Missing);
        // 폴더는 남김
        let sub = d.path().join("sub");
        std::fs::create_dir(&sub).unwrap();
        assert_eq!(remove_file_checked(&sub, None), Removed::Kept(Keep::Directory));
        assert_eq!(kind(&sub), Ok(Kind::Dir));
        // 빈 폴더 지우기 / 비어 있지 않으면 거부
        std::fs::write(sub.join("x"), b"1").unwrap();
        assert_eq!(remove_empty_dir(&sub), Err(145));
        assert_eq!(remove_file_checked(&sub.join("x"), None), Removed::Deleted);
        assert_eq!(remove_empty_dir(&sub), Ok(()));
        assert_eq!(kind(&sub), Ok(Kind::Missing));
    }

    #[test]
    fn write_rename_replace() {
        let d = TestDir::new("pcdeck-setup-tests", "fsops-rename");
        let a = d.path().join("a");
        let b = d.path().join("b");
        write_new(&a, b"1").unwrap();
        assert_eq!(write_new(&a, b"2"), Err(80));
        write_new(&b, b"2").unwrap();
        // 덮어쓰지 않는 이름 바꾸기는 대상이 있으면 실패
        assert_eq!(rename(&a, &b), Err(183));
        replace_manifest(&a, &b).unwrap();
        assert_eq!(std::fs::read(&b).unwrap(), b"1");
        assert!(!a.exists());
        copy_new(&b, &a).unwrap();
        assert!(copy_new(&b, &a).is_err());
        create_dir_new(&d.path().join("n")).unwrap();
        assert_eq!(create_dir_new(&d.path().join("n")), Err(183));
    }
}
