//! 저장공간 엔진의 OS 접점 (MASTERPLAN-R3 D-1). 다른 저장공간 모듈은 파일 시스템을 직접 부르지 않고 여기를 거친다.
//!
//! R3-T0 이 둔 것 — **읽기 전용**:
//! - [`read`]: 디렉터리 열거(`FindFirstFileExW`)·속성·재분석 태그·로컬 크기·`AllocationSize`·파일 ID
//! - [`volume`]: 볼륨 GUID 경로·마운트 목록·드라이브 종류·버스 종류·여유 공간
//! - [`hash`]: Windows CNG SHA-256 + 폴더 목록 해시
//! - [`placeholder`]: 클라우드 자리표시자 노출 모드(스레드 단위, 실패 시 프로세스 단위)
//!
//! R3-T3 이 더한 것 — **파일을 바꾸는 OS 호출은 이 세 파일에만 있다**(D-9 정리 경로 검사기가 강제):
//! - [`remove`]: 삭제 호출의 유일한 위치. 공개 함수 3개(`remove_regenerable`·`remove_verified_duplicate`·
//!   `purge_quarantined`)가 각자 증서(D-7)를 소유권으로 받는다.
//! - [`r#move`]: 이동·복사의 유일한 위치. 공개 함수는 격리 원장 행을 먼저 커밋했다는 표([`crate::storage::quarantine::ledger::MoveTicket`])
//!   를 받는다(기록 먼저 — F-03.8 ①).
//! - [`attrs`]: 속성·시각 쓰기(읽기 전용 해제 대체 경로·복사한 폴더의 수정 시각). `fsops` 밖에서는 부를 수 없다.
//!
//! 경로 규칙: OS 에 넘기는 경로는 항상 [`verbatim_wide`] 로 만든 `\\?\` 형식이다(긴 경로 — 공식 문서 "Naming Files,
//! Paths, and Namespaces": `\\?\` 는 문자열 해석을 끄고 32,767 자까지 허용). `\\?\` 뒤에서는 `.`·`..` 정리가 일어나지
//! 않으므로 **정규화는 호출자(R3-T1 `pathguard`)가 먼저** 하고, 여기서는 정규화되지 않은 모양을 거부만 한다.

pub mod attrs;
pub mod hash;
pub mod r#move;
pub mod placeholder;
pub mod read;
pub mod remove;
pub mod volume;

use crate::collector::os::{OsError, OwnedHandle, win32_code};
use std::ffi::OsStr;
use std::fmt;
use std::os::windows::ffi::OsStrExt;
use std::path::Path;
use windows::Win32::Storage::FileSystem::{
    CreateFileW, FILE_FLAG_BACKUP_SEMANTICS, FILE_FLAG_OPEN_REPARSE_POINT, FILE_SHARE_DELETE, FILE_SHARE_READ,
    FILE_SHARE_WRITE, OPEN_EXISTING,
};
use windows::core::PCWSTR;

/// Win32 오류 번호 중 호출자가 자주 가르는 것.
pub const ERROR_FILE_NOT_FOUND: i64 = 2;
pub const ERROR_PATH_NOT_FOUND: i64 = 3;
pub const ERROR_ACCESS_DENIED: i64 = 5;
pub const ERROR_SHARING_VIOLATION: i64 = 32;
pub const ERROR_NO_MORE_FILES: i64 = 18;
pub const ERROR_MORE_DATA: i64 = 234;
/// 클라우드 제공자가 실행 중이 아님(S-4 #1 — 꺼진 OneDrive 의 자리표시자 읽기).
pub const ERROR_CLOUD_FILE_PROVIDER_NOT_RUNNING: i64 = 362;
pub const ERROR_INVALID_FUNCTION: i64 = 1;
/// 다른 볼륨으로의 이름 바꾸기(`MoveFileExW` 에 `MOVEFILE_COPY_ALLOWED` 없음).
pub const ERROR_NOT_SAME_DEVICE: i64 = 17;
pub const ERROR_NOT_SUPPORTED: i64 = 50;
pub const ERROR_FILE_EXISTS: i64 = 80;
pub const ERROR_INVALID_PARAMETER: i64 = 87;
pub const ERROR_DIR_NOT_EMPTY: i64 = 145;
pub const ERROR_ALREADY_EXISTS: i64 = 183;
/// `CopyFileExW` 를 진행 콜백이 멈춤.
pub const ERROR_REQUEST_ABORTED: i64 = 1235;

/// 경로를 **따라가지 않고**(`FILE_FLAG_OPEN_REPARSE_POINT`, 폴더도 열리게 `FILE_FLAG_BACKUP_SEMANTICS`) `access` 로 연다.
/// 공유는 읽기·쓰기·삭제 모두 허용 — 다른 프로그램의 열기를 막지 않는다. 다른 프로그램이 공유를 허락하지 않고 열어 둔
/// 상태면 `ERROR_SHARING_VIOLATION`(공식 문서 CreateFileW `dwShareMode`). 데이터는 읽지 않는다.
pub(crate) fn open_no_follow(path: &Path, access: u32) -> Result<OwnedHandle, FsError> {
    let wide = verbatim_wide(path)?;
    // SAFETY: wide 는 NUL 로 끝나는 UTF-16. 보안 속성·템플릿 없음.
    let handle = unsafe {
        CreateFileW(
            PCWSTR(wide.as_ptr()),
            access,
            FILE_SHARE_READ | FILE_SHARE_WRITE | FILE_SHARE_DELETE,
            None,
            OPEN_EXISTING,
            FILE_FLAG_BACKUP_SEMANTICS | FILE_FLAG_OPEN_REPARSE_POINT,
            None,
        )
    }
    .map_err(|e| FsError::from_win("CreateFileW", &e))?;
    Ok(OwnedHandle(handle))
}

/// 저장공간 OS 접점의 오류. 메시지에 경로·파일 이름을 넣지 않는다(§0 텔레메트리 — 로그·알림에 경로 금지).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum FsError {
    /// OS 호출 실패(API 이름 + Win32 번호).
    Os(OsError),
    /// 경로 모양이 OS 에 넘길 수 없는 꼴(상대·UNC·장치·`.`·`..` 등). 값은 짧은 사유 코드.
    BadPath(&'static str),
    /// 안전 규칙으로 거부(이름 대리 재분석 지점·클라우드 자리표시자 등). 값은 짧은 사유 코드.
    Refused(&'static str),
    /// 호출자가 진행 콜백으로 멈췄다.
    Cancelled,
}

impl FsError {
    pub fn os(api: &'static str, code: i64) -> FsError {
        FsError::Os(OsError::new(api, code))
    }

    pub fn from_win(api: &'static str, e: &windows::core::Error) -> FsError {
        FsError::Os(OsError::new(api, win32_code(e.code().0 as u32)))
    }

    /// Win32 오류 번호(OS 오류일 때만).
    pub fn code(&self) -> Option<i64> {
        match self {
            FsError::Os(e) => Some(e.code),
            _ => None,
        }
    }

    pub fn is_not_found(&self) -> bool {
        matches!(self.code(), Some(ERROR_FILE_NOT_FOUND | ERROR_PATH_NOT_FOUND))
    }

    pub fn is_access_denied(&self) -> bool {
        self.code() == Some(ERROR_ACCESS_DENIED)
    }

    /// 다른 프로그램이 공유를 허락하지 않고 열어 둔 상태(잠금 탐침 — D-6 ④).
    pub fn is_sharing_violation(&self) -> bool {
        self.code() == Some(ERROR_SHARING_VIOLATION)
    }
}

impl fmt::Display for FsError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            FsError::Os(e) => write!(f, "{e}"),
            FsError::BadPath(why) => write!(f, "path shape refused ({why})"),
            FsError::Refused(why) => write!(f, "refused by a safety rule ({why})"),
            FsError::Cancelled => f.write_str("cancelled"),
        }
    }
}

impl std::error::Error for FsError {}

// ---- 파일 속성 비트 (공식 문서 "File Attribute Constants" 의 값 — 단위 시험이 windows 크레이트 상수와 대조) ----
pub const ATTR_READONLY: u32 = 0x0000_0001;
pub const ATTR_HIDDEN: u32 = 0x0000_0002;
pub const ATTR_SYSTEM: u32 = 0x0000_0004;
pub const ATTR_DIRECTORY: u32 = 0x0000_0010;
pub const ATTR_ARCHIVE: u32 = 0x0000_0020;
pub const ATTR_SPARSE_FILE: u32 = 0x0000_0200;
pub const ATTR_REPARSE_POINT: u32 = 0x0000_0400;
pub const ATTR_OFFLINE: u32 = 0x0000_1000;
/// 디렉터리 열거에서만 보인다. 켜져 있으면 **여는 것만으로** 원격에서 가져온다(문서) — 열지 않는다.
pub const ATTR_RECALL_ON_OPEN: u32 = 0x0004_0000;
/// 사용자 의도 "항상 이 장치에 유지"(클라우드).
pub const ATTR_PINNED: u32 = 0x0008_0000;
/// 사용자 의도 "온라인 전용"(클라우드).
pub const ATTR_UNPINNED: u32 = 0x0010_0000;
/// 데이터가 다 로컬에 있지 않다 — **읽으면** 원격에서 가져온다(폴더면 열거가 가져온다).
pub const ATTR_RECALL_ON_DATA_ACCESS: u32 = 0x0040_0000;

// ---- 재분석 태그 (공식 문서 "Reparse Point Tags" — 값은 winnt.h, windows 크레이트 상수와 단위 시험으로 대조) ----
/// 비트 29 = 이름 대리(N). `IsReparseTagNameSurrogate` 매크로와 같은 판정.
pub const REPARSE_NAME_SURROGATE_BIT: u32 = 0x2000_0000;
pub const IO_REPARSE_TAG_MOUNT_POINT: u32 = 0xA000_0003;
pub const IO_REPARSE_TAG_SYMLINK: u32 = 0xA000_000C;
/// `IO_REPARSE_TAG_CLOUD` — `CLOUD_1`~`CLOUD_F` 는 이 값에 비트 12~15(`IO_REPARSE_TAG_CLOUD_MASK`)를 더한 것.
pub const IO_REPARSE_TAG_CLOUD: u32 = 0x9000_001A;
pub const IO_REPARSE_TAG_CLOUD_MASK: u32 = 0x0000_F000;

/// 정션·심볼릭 링크·마운트 지점처럼 다른 이름을 대신하는 재분석 지점인가(`IsReparseTagNameSurrogate`).
pub const fn is_name_surrogate_tag(tag: u32) -> bool {
    tag & REPARSE_NAME_SURROGATE_BIT != 0
}

/// 클라우드 파일 API(`IO_REPARSE_TAG_CLOUD`·`CLOUD_1`~`CLOUD_F`)의 재분석 태그인가.
pub const fn is_cloud_tag(tag: u32) -> bool {
    tag & !IO_REPARSE_TAG_CLOUD_MASK == IO_REPARSE_TAG_CLOUD
}

/// 데이터를 건드리면(읽기·열기) 원격에서 가져오게 되는 클라우드·HSM 표시가 있는가 — 해시·이동 대상에서 빼는 기준
/// (§0 "클라우드 안": 해시 계산이 내려받기를 일으킨다).
pub const fn has_recall_attrs(attributes: u32) -> bool {
    attributes & (ATTR_RECALL_ON_DATA_ACCESS | ATTR_RECALL_ON_OPEN | ATTR_OFFLINE) != 0
}

/// FILETIME(1601 기준 100ns) → Unix 밀리초. 1970 이전은 음수, 넘치면 포화.
pub fn filetime_to_unix_ms(ft: u64) -> i64 {
    const EPOCH_DIFF_100NS: i128 = 116_444_736_000_000_000;
    let ms = (i128::from(ft) - EPOCH_DIFF_100NS).div_euclid(10_000);
    i64::try_from(ms).unwrap_or(if ms < 0 { i64::MIN } else { i64::MAX })
}

const BACKSLASH: u16 = b'\\' as u16;
const SLASH: u16 = b'/' as u16;
const COLON: u16 = b':' as u16;
const DOT: u16 = b'.' as u16;
const QUESTION: u16 = b'?' as u16;

/// 정규화된 절대 경로 → `\\?\` 형식 UTF-16(끝에 NUL). 받는 모양:
/// - `X:\…` (드라이브 문자 절대 경로) → `\\?\X:\…`
/// - `\\?\X:\…`·`\\?\Volume{…}\…` (이미 확장 길이) → 그대로
///
/// 거부(`BadPath`): 상대 경로·`X:상대`·UNC(`\\서버\…`, `\\?\UNC\…`)·장치 경로(`\\.\…`)·`/` 섞임·`.`·`..` 조각·
/// 빈 조각(`\\`)·NUL. 끝의 `\` 하나는 떼어 낸다(루트 `X:\` 는 그대로).
pub fn verbatim_wide(path: &Path) -> Result<Vec<u16>, FsError> {
    let units: Vec<u16> = path.as_os_str().encode_wide().collect();
    verbatim_units(&units).map(|mut v| {
        v.push(0);
        v
    })
}

/// [`verbatim_wide`] 와 같되 NUL 없이, `OsString` 으로 (std 파일 API 에 넘길 때).
pub fn verbatim_path(path: &Path) -> Result<std::path::PathBuf, FsError> {
    use std::os::windows::ffi::OsStringExt;
    let units = verbatim_units(&path.as_os_str().encode_wide().collect::<Vec<u16>>())?;
    Ok(std::path::PathBuf::from(std::ffi::OsString::from_wide(&units)))
}

fn verbatim_units(units: &[u16]) -> Result<Vec<u16>, FsError> {
    if units.contains(&0) {
        return Err(FsError::BadPath("nul"));
    }
    if units.contains(&SLASH) {
        return Err(FsError::BadPath("forward_slash"));
    }
    let prefix: [u16; 4] = [BACKSLASH, BACKSLASH, QUESTION, BACKSLASH];
    let (mut out, body): (Vec<u16>, &[u16]) = if units.starts_with(&prefix) {
        let rest = &units[4..];
        let upper: Vec<u16> = rest.iter().take(4).map(|&c| if (97..=122).contains(&c) { c - 32 } else { c }).collect();
        if upper == [b'U' as u16, b'N' as u16, b'C' as u16, BACKSLASH] {
            return Err(FsError::BadPath("unc"));
        }
        if is_drive_root_prefix(rest) {
            (prefix.to_vec(), rest)
        } else if starts_with_ascii_ci(rest, "Volume{") {
            (prefix.to_vec(), rest)
        } else {
            return Err(FsError::BadPath("verbatim_unknown"));
        }
    } else if units.starts_with(&[BACKSLASH, BACKSLASH]) {
        return Err(FsError::BadPath("unc_or_device"));
    } else if is_drive_root_prefix(units) {
        (prefix.to_vec(), units)
    } else {
        return Err(FsError::BadPath("not_absolute"));
    };
    // body = "X:\…" 또는 "Volume{…}\…" — 첫 조각(드라이브·볼륨) 뒤의 조각들을 검사
    let first_sep = body.iter().position(|&c| c == BACKSLASH).ok_or(FsError::BadPath("no_root"))?;
    // 첫 조각("X:\" 의 콜론·"Volume{…}\")은 그대로, 그 뒤 조각의 콜론(대체 데이터 스트림)은 아래에서 거부
    let head = &body[..=first_sep];
    let mut tail = &body[first_sep + 1..];
    if tail.last() == Some(&BACKSLASH) {
        tail = &tail[..tail.len() - 1];
    }
    out.extend_from_slice(head);
    if !tail.is_empty() {
        for seg in tail.split(|&c| c == BACKSLASH) {
            if seg.is_empty() {
                return Err(FsError::BadPath("empty_segment"));
            }
            if seg == [DOT] || seg == [DOT, DOT] {
                return Err(FsError::BadPath("dot_segment"));
            }
            if seg.contains(&COLON) {
                return Err(FsError::BadPath("stream_or_colon"));
            }
        }
        out.extend_from_slice(tail);
    }
    Ok(out)
}

/// `X:\` 로 시작하는가.
fn is_drive_root_prefix(u: &[u16]) -> bool {
    u.len() >= 3 && u[0] < 128 && (u[0] as u8).is_ascii_alphabetic() && u[1] == COLON && u[2] == BACKSLASH
}

fn starts_with_ascii_ci(u: &[u16], ascii: &str) -> bool {
    u.len() >= ascii.len()
        && u.iter().zip(ascii.bytes()).all(|(&c, b)| c < 128 && (c as u8).eq_ignore_ascii_case(&b))
}

/// `OsStr` → UTF-16(NUL 없음).
pub(crate) fn units_of(s: &OsStr) -> Vec<u16> {
    s.encode_wide().collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::PathBuf;

    fn v(s: &str) -> Result<String, FsError> {
        verbatim_path(&PathBuf::from(s)).map(|p| p.to_string_lossy().into_owned())
    }

    #[test]
    fn verbatim_accepts_normalized_absolute() {
        assert_eq!(v(r"C:\Users\a\b").unwrap(), r"\\?\C:\Users\a\b");
        assert_eq!(v(r"C:\Users\a\b\").unwrap(), r"\\?\C:\Users\a\b");
        assert_eq!(v(r"c:\").unwrap(), r"\\?\c:\");
        assert_eq!(v(r"\\?\D:\x\한글 폴더").unwrap(), r"\\?\D:\x\한글 폴더");
        assert_eq!(
            v(r"\\?\Volume{0a1b2c3d-0000-1111-2222-333344445555}\pcdeck-quarantine\1").unwrap(),
            r"\\?\Volume{0a1b2c3d-0000-1111-2222-333344445555}\pcdeck-quarantine\1"
        );
        assert_eq!(
            v(r"\\?\Volume{0a1b2c3d-0000-1111-2222-333344445555}\").unwrap(),
            r"\\?\Volume{0a1b2c3d-0000-1111-2222-333344445555}\"
        );
        let w = verbatim_wide(&PathBuf::from(r"C:\a")).unwrap();
        assert_eq!(w.last(), Some(&0));
    }

    #[test]
    fn verbatim_rejects_unnormalized_and_remote() {
        let bad = [
            (r"Users\a", "not_absolute"),
            (r"C:Users", "not_absolute"),
            (r"\Users\a", "not_absolute"),
            (r"\\server\share\a", "unc_or_device"),
            (r"\\.\C:", "unc_or_device"),
            (r"\\?\UNC\server\share", "unc"),
            (r"\\?\unc\server\share", "unc"),
            (r"\\?\GLOBALROOT\Device\x", "verbatim_unknown"),
            (r"C:/Users/a", "forward_slash"),
            (r"C:\a\..\b", "dot_segment"),
            (r"C:\a\.\b", "dot_segment"),
            (r"C:\a\\b", "empty_segment"),
            (r"C:\a\file.txt:stream", "stream_or_colon"),
        ];
        for (p, why) in bad {
            assert_eq!(v(p), Err(FsError::BadPath(why)), "{p}");
        }
    }

    #[test]
    fn attribute_constants_match_windows_crate() {
        use windows::Win32::Storage::FileSystem as fs;
        assert_eq!(ATTR_READONLY, fs::FILE_ATTRIBUTE_READONLY.0);
        assert_eq!(ATTR_HIDDEN, fs::FILE_ATTRIBUTE_HIDDEN.0);
        assert_eq!(ATTR_SYSTEM, fs::FILE_ATTRIBUTE_SYSTEM.0);
        assert_eq!(ATTR_DIRECTORY, fs::FILE_ATTRIBUTE_DIRECTORY.0);
        assert_eq!(ATTR_ARCHIVE, fs::FILE_ATTRIBUTE_ARCHIVE.0);
        assert_eq!(ATTR_SPARSE_FILE, fs::FILE_ATTRIBUTE_SPARSE_FILE.0);
        assert_eq!(ATTR_REPARSE_POINT, fs::FILE_ATTRIBUTE_REPARSE_POINT.0);
        assert_eq!(ATTR_OFFLINE, fs::FILE_ATTRIBUTE_OFFLINE.0);
        assert_eq!(ATTR_RECALL_ON_OPEN, fs::FILE_ATTRIBUTE_RECALL_ON_OPEN.0);
        assert_eq!(ATTR_PINNED, fs::FILE_ATTRIBUTE_PINNED.0);
        assert_eq!(ATTR_UNPINNED, fs::FILE_ATTRIBUTE_UNPINNED.0);
        assert_eq!(ATTR_RECALL_ON_DATA_ACCESS, fs::FILE_ATTRIBUTE_RECALL_ON_DATA_ACCESS.0);
        // 재분석 태그 상수는 windows 크레이트의 `Win32_System_SystemServices` 기능에 있다 — 그 기능을 켜지 않으려고
        // 크레이트 0.62.2 메타데이터 값(10진)을 옮겨 대조한다(winnt.h 와 같은 원천).
        assert_eq!(IO_REPARSE_TAG_MOUNT_POINT, 2_684_354_563);
        assert_eq!(IO_REPARSE_TAG_SYMLINK, 2_684_354_572);
        assert_eq!(IO_REPARSE_TAG_CLOUD, 2_415_919_130);
        assert_eq!(IO_REPARSE_TAG_CLOUD_MASK, 61_440);
    }

    #[test]
    fn reparse_tag_classes() {
        assert!(is_name_surrogate_tag(IO_REPARSE_TAG_MOUNT_POINT), "정션·마운트 지점");
        assert!(is_name_surrogate_tag(IO_REPARSE_TAG_SYMLINK));
        assert!(!is_name_surrogate_tag(IO_REPARSE_TAG_CLOUD), "클라우드 폴더는 진짜 폴더 — 들어간다(D-3)");
        assert!(!is_name_surrogate_tag(0x8000_0013), "DEDUP");
        assert!(!is_name_surrogate_tag(0x8000_0017), "WOF");
        assert!(is_cloud_tag(0x9000_001A));
        assert!(is_cloud_tag(0x9000_601A), "S-3 실측 태그(CLOUD_6)");
        assert!(is_cloud_tag(0x9000_F01A));
        assert!(!is_cloud_tag(0x9000_001B));
        assert!(!is_cloud_tag(IO_REPARSE_TAG_SYMLINK));
        assert!(has_recall_attrs(ATTR_RECALL_ON_DATA_ACCESS | ATTR_ARCHIVE));
        assert!(has_recall_attrs(ATTR_OFFLINE));
        assert!(has_recall_attrs(ATTR_RECALL_ON_OPEN));
        assert!(!has_recall_attrs(ATTR_PINNED | ATTR_REPARSE_POINT | ATTR_SPARSE_FILE));
    }

    #[test]
    fn filetime_conversion() {
        assert_eq!(filetime_to_unix_ms(116_444_736_000_000_000), 0);
        assert_eq!(filetime_to_unix_ms(116_444_736_000_000_000 + 10_000_000), 1_000);
        assert_eq!(filetime_to_unix_ms(116_444_736_000_000_000 - 10_000), -1);
        assert_eq!(filetime_to_unix_ms(0), -11_644_473_600_000);
        assert!(filetime_to_unix_ms(u64::MAX) > 0);
    }
}
