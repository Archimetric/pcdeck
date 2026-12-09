//! 시스템 드라이브 여유 (F-01.13, 막대 디스크 칩 F-01.16).
//!
//! 여유 = `GetDiskFreeSpaceExW` 의 `lpFreeBytesAvailableToCaller`(이 사용자가 실제로 쓸 수 있는
//! 양 — 쿼터가 있으면 그 반영). 전체 = `lpTotalNumberOfBytes`. 시스템 드라이브는
//! `GetSystemWindowsDirectoryW` 의 앞 3글자(`C:\`)다 — 환경 변수가 아니라 OS 에 묻는다.
//!
//! `disk_low` 알림 판정은 T4 가 한다. 여기서는 **판정 입력과 경계 규칙**만 둔다.

use super::os::{OsError, wide};
use windows::Win32::Storage::FileSystem::GetDiskFreeSpaceExW;
use windows::Win32::System::SystemInformation::GetSystemWindowsDirectoryW;
use windows::core::PCWSTR;

/// 여유가 이 퍼센트 **미만**이면 부족 (F-01.13).
pub const DISK_LOW_FREE_PERCENT: i64 = 15;
/// 여유가 이 바이트 **미만**이면 부족 (F-01.13 "20GB"). 03 의 "20GB" 는 **2^30 기준 20 GB** 로 읽는다
/// (R1-T3 CTO 결정 ① — 화면 "GB" = 2^30, Windows 탐색기와 같은 숫자. `model::BYTES_PER_GB`).
pub const DISK_LOW_FREE_BYTES: i64 = 20 * crate::model::BYTES_PER_GB;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct DiskReading {
    /// 시스템 드라이브 문자 대문자 (`C`). PhysicalDisk 인스턴스 고를 때 쓴다.
    pub letter: Option<char>,
    pub free_bytes: i64,
    pub total_bytes: i64,
}

/// 시스템 드라이브 루트(`C:\`)의 UTF-16(NUL 포함)과 문자.
pub fn system_drive() -> Result<(Vec<u16>, Option<char>), OsError> {
    let mut buf = [0u16; 260];
    // SAFETY: buf 는 쓰기 가능한 260 칸 버퍼.
    let n = unsafe { GetSystemWindowsDirectoryW(Some(&mut buf)) } as usize;
    if n < 3 || n >= buf.len() {
        return Err(OsError::new("GetSystemWindowsDirectoryW", 0));
    }
    let (first, colon, slash) = (buf[0], buf[1], buf[2]);
    if colon != u16::from(b':') || slash != u16::from(b'\\') {
        return Err(OsError::new("GetSystemWindowsDirectoryW(no drive letter)", 0));
    }
    let letter = char::from_u32(u32::from(first)).filter(char::is_ascii_alphabetic).map(|c| c.to_ascii_uppercase());
    let root: String = [first, colon, slash].iter().filter_map(|&c| char::from_u32(u32::from(c))).collect();
    Ok((wide(&root), letter))
}

pub fn read_disk() -> Result<DiskReading, OsError> {
    let (root, letter) = system_drive()?;
    let (mut avail, mut total) = (0u64, 0u64);
    // SAFETY: root 는 NUL 로 끝나는 UTF-16, 두 출력은 유효한 u64 자리.
    unsafe { GetDiskFreeSpaceExW(PCWSTR(root.as_ptr()), Some(&mut avail), Some(&mut total), None) }
        .map_err(|e| OsError::from_win("GetDiskFreeSpaceExW", &e))?;
    let free_bytes = i64::try_from(avail).map_err(|_| OsError::new("GetDiskFreeSpaceExW(value range)", 0))?;
    let total_bytes = i64::try_from(total).map_err(|_| OsError::new("GetDiskFreeSpaceExW(value range)", 0))?;
    Ok(DiskReading { letter, free_bytes, total_bytes })
}

/// 여유 비율 0~1. 전체가 0 이하·여유가 음수면 `None`, 여유가 전체보다 크게 보고되면 1 로 자른다.
pub fn disk_free_ratio(free: i64, total: i64) -> Option<f64> {
    if total <= 0 || free < 0 {
        return None;
    }
    Some((free as f64 / total as f64).min(1.0))
}

/// F-01.13: 여유 < 15% 또는 여유 < 20GB. 전체를 모르면 `None`(판정 불가 — 알림을 만들지 않는다).
/// 비율은 부동소수점이 아니라 정수 곱으로 비교한다(경계 15.000…% 가 틀어지지 않게).
pub fn is_disk_low(free: i64, total: i64) -> Option<bool> {
    if total <= 0 || free < 0 {
        return None;
    }
    let below_percent = i128::from(free) * 100 < i128::from(total) * i128::from(DISK_LOW_FREE_PERCENT);
    Some(below_percent || free < DISK_LOW_FREE_BYTES)
}

#[cfg(test)]
mod tests {
    use super::*;

    const GB: i64 = crate::model::BYTES_PER_GB;

    #[test]
    fn ratio_boundaries() {
        assert_eq!(disk_free_ratio(50, 100), Some(0.5));
        assert_eq!(disk_free_ratio(0, 100), Some(0.0));
        assert_eq!(disk_free_ratio(100, 100), Some(1.0));
        assert_eq!(disk_free_ratio(150, 100), Some(1.0)); // 자름
        assert_eq!(disk_free_ratio(10, 0), None);
        assert_eq!(disk_free_ratio(10, -5), None);
        assert_eq!(disk_free_ratio(-1, 100), None);
    }

    #[test]
    fn low_by_percent_exact_boundary() {
        // 1000 GB 중 150 GB = 정확히 15% -> 부족 아님, 1바이트 모자라면 부족
        assert_eq!(is_disk_low(150 * GB, 1000 * GB), Some(false));
        assert_eq!(is_disk_low(150 * GB - 1, 1000 * GB), Some(true));
    }

    #[test]
    fn low_by_absolute_boundary() {
        // 20 GB 정확히 = 부족 아님, 1바이트 모자라면 부족 (비율은 충분히 높게)
        assert_eq!(is_disk_low(20 * GB, 100 * GB), Some(false));
        assert_eq!(is_disk_low(20 * GB - 1, 100 * GB), Some(true));
        // 20GB 이상이어도 비율이 15% 미만이면 부족
        assert_eq!(is_disk_low(100 * GB, 1000 * GB), Some(true));
    }

    /// "20GB" = 2^30 기준: 21,474,836,480 바이트. 십진 20,000,000,000 은 이제 부족이다.
    #[test]
    fn twenty_gb_is_binary() {
        assert_eq!(DISK_LOW_FREE_BYTES, 21_474_836_480);
        assert_eq!(is_disk_low(20_000_000_000, 100 * GB), Some(true));
        assert_eq!(is_disk_low(21_474_836_480, 100 * GB), Some(false));
    }

    #[test]
    fn unknown_is_none_and_small_disks() {
        assert_eq!(is_disk_low(5, 0), None);
        assert_eq!(is_disk_low(-1, 100), None);
        // 작은 디스크: 전체 10GB, 여유 9GB -> 비율은 높아도 20GB 미만이라 부족
        assert_eq!(is_disk_low(9 * GB, 10 * GB), Some(true));
        // 여유가 전체와 같은 빈 큰 디스크
        assert_eq!(is_disk_low(500 * GB, 500 * GB), Some(false));
    }

    #[test]
    fn real_system_drive() {
        let d = read_disk().expect("disk");
        assert!(d.total_bytes > 0);
        assert!(d.free_bytes >= 0 && d.free_bytes <= d.total_bytes);
        assert!(d.letter.is_some());
    }
}
