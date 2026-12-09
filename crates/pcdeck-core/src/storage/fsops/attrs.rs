//! 속성·시각 쓰기 (MASTERPLAN-R3 D-6 ④ 대체 경로, D-8 "폴더 수정 시각 복원"). 정리 경로 검사기(D-9 ③·보강)의 허용
//! 위치다. 함수는 `fsops` 안에서만 부를 수 있다(`remove.rs` 의 읽기 전용 해제 대체 경로, `move.rs` 의 복사한 폴더 시각).
//!
//! 공식 문서 대조(learn.microsoft.com, 2026-11-12):
//! - `SetFileInformationByHandle(FileBasicInfo, FILE_BASIC_INFO)`: 핸들에 쓰기 권한(`FILE_WRITE_ATTRIBUTES`)이 있어야 한다.
//!   `FileAttributes` 를 **0 으로 주면 속성을 바꾸지 않는다** — 그래서 읽기 전용만 떼어 0 이 되면 `FILE_ATTRIBUTE_NORMAL`(0x80)
//!   을 넘긴다. 시각 칸 0 = 그 시각을 바꾸지 않음(NTFS 의미 — `FILE_BASIC_INFORMATION`).

use super::{ATTR_READONLY, FsError};
use windows::Win32::Foundation::HANDLE;
use windows::Win32::Storage::FileSystem::{FILE_BASIC_INFO, FileBasicInfo, SetFileInformationByHandle};

/// `FILE_ATTRIBUTE_NORMAL` — 다른 속성이 하나도 없을 때만 쓰는 값.
const ATTR_NORMAL: u32 = 0x0000_0080;

fn set_basic(h: HANDLE, info: &FILE_BASIC_INFO) -> Result<(), FsError> {
    let size = u32::try_from(std::mem::size_of::<FILE_BASIC_INFO>()).map_err(|_| FsError::os("SetFileInformationByHandle", 0))?;
    // SAFETY: h 는 호출자가 FILE_WRITE_ATTRIBUTES 로 연 유효한 핸들, info 는 FILE_BASIC_INFO 크기의 읽기 가능한 값.
    unsafe { SetFileInformationByHandle(h, FileBasicInfo, (info as *const FILE_BASIC_INFO).cast(), size) }
        .map_err(|e| FsError::from_win("SetFileInformationByHandle(FileBasicInfo)", &e))
}

/// 읽기 전용 속성만 끈다(나머지 속성·시각 그대로). `current` = 핸들로 읽은 지금 속성. 이미 꺼져 있으면 아무것도 안 한다.
/// 직접 삭제 처분 플래그 `IGNORE_READONLY_ATTRIBUTE` 를 쓸 수 없는 파일 시스템(FAT·exFAT 등)의 대체 경로.
pub(in crate::storage::fsops) fn clear_readonly(h: HANDLE, current: u32) -> Result<(), FsError> {
    if current & ATTR_READONLY == 0 {
        return Ok(());
    }
    let mut attrs = current & !ATTR_READONLY;
    if attrs == 0 {
        attrs = ATTR_NORMAL;
    }
    set_basic(h, &FILE_BASIC_INFO { FileAttributes: attrs, ..FILE_BASIC_INFO::default() })
}

/// 마지막 수정 시각만 `ms`(Unix 밀리초)로 쓴다 — 다른 볼륨으로 복사한 폴더의 시각을 원본과 맞출 때(복사는 폴더 시각을
/// 옮기지 않는다). 속성 칸 0 = 속성 그대로.
pub(in crate::storage::fsops) fn set_last_write(h: HANDLE, ms: i64) -> Result<(), FsError> {
    const EPOCH_DIFF_100NS: i64 = 116_444_736_000_000_000;
    let ft = ms.saturating_mul(10_000).saturating_add(EPOCH_DIFF_100NS);
    if ft <= 0 {
        return Ok(()); // 1601 이전 — 쓸 수 없는 값은 건너뛴다(시각은 해시에 들어가지 않는다)
    }
    set_basic(h, &FILE_BASIC_INFO { LastWriteTime: ft, ..FILE_BASIC_INFO::default() })
}
