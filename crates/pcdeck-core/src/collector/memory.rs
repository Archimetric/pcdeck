//! 커밋 차지·가용 물리 메모리 (F-01.4, IF-10 행 1).
//!
//! 공식 문서 대조 (S-10 행 1, 2026-11-06 확인): `GetPerformanceInfo` 의 `PERFORMANCE_INFORMATION` 에서
//! `CommitTotal`·`CommitLimit`·`PhysicalAvailable`·`PhysicalTotal` 은 **페이지 수**다(바이트 = `PageSize`
//! 곱). `CommitLimit` 은 "pagefile 을 늘리지 않고 커밋할 수 있는 현재 최대치" 로 pagefile 이
//! 늘면 같이 늘어나는 소프트 한도다. `GlobalMemoryStatusEx` 의 `ullTotalPageFile` 은 "시스템 또는
//! 현재 프로세스 중 작은 쪽" 이라 쓰지 않는다.

use super::os::OsError;
use windows::Win32::System::ProcessStatus::{GetPerformanceInfo, PERFORMANCE_INFORMATION};

/// `resource_samples` 의 NOT NULL 네 칸.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct MemoryReading {
    pub commit_used_bytes: i64,
    pub commit_limit_bytes: i64,
    pub avail_phys_bytes: i64,
    pub total_phys_bytes: i64,
}

impl MemoryReading {
    /// 페이지 수 → 바이트. 페이지 크기가 0 이거나 `i64` 를 넘으면 `None`(0 으로 채우지 않는다).
    pub fn from_pages(
        commit_total: usize,
        commit_limit: usize,
        phys_available: usize,
        phys_total: usize,
        page_size: usize,
    ) -> Option<MemoryReading> {
        if page_size == 0 {
            return None;
        }
        Some(MemoryReading {
            commit_used_bytes: pages_to_bytes(commit_total, page_size)?,
            commit_limit_bytes: pages_to_bytes(commit_limit, page_size)?,
            avail_phys_bytes: pages_to_bytes(phys_available, page_size)?,
            total_phys_bytes: pages_to_bytes(phys_total, page_size)?,
        })
    }
}

pub fn pages_to_bytes(pages: usize, page_size: usize) -> Option<i64> {
    let bytes = (pages as u128).checked_mul(page_size as u128)?;
    i64::try_from(bytes).ok()
}

pub fn read_memory() -> Result<MemoryReading, OsError> {
    let mut info = PERFORMANCE_INFORMATION::default();
    let cb = std::mem::size_of::<PERFORMANCE_INFORMATION>() as u32;
    info.cb = cb;
    // SAFETY: info 는 cb 바이트 크기의 올바른 구조체다.
    unsafe { GetPerformanceInfo(&mut info, cb) }.map_err(|e| OsError::from_win("GetPerformanceInfo", &e))?;
    MemoryReading::from_pages(info.CommitTotal, info.CommitLimit, info.PhysicalAvailable, info.PhysicalTotal, info.PageSize)
        .ok_or(OsError::new("GetPerformanceInfo(value range)", 0))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn converts_pages_to_bytes() {
        let m = MemoryReading::from_pages(1000, 2000, 300, 4000, 4096).unwrap();
        assert_eq!(m.commit_used_bytes, 4_096_000);
        assert_eq!(m.commit_limit_bytes, 8_192_000);
        assert_eq!(m.avail_phys_bytes, 1_228_800);
        assert_eq!(m.total_phys_bytes, 16_384_000);
    }

    #[test]
    fn zero_page_size_and_overflow_are_none_not_zero() {
        assert!(MemoryReading::from_pages(1, 1, 1, 1, 0).is_none());
        assert!(pages_to_bytes(usize::MAX, 4096).is_none());
        assert_eq!(pages_to_bytes(0, 4096), Some(0));
    }

    #[test]
    fn real_machine_values_are_consistent() {
        let m = read_memory().expect("GetPerformanceInfo");
        assert!(m.commit_limit_bytes > 0 && m.commit_used_bytes > 0);
        assert!(m.total_phys_bytes > 0);
        assert!(m.avail_phys_bytes > 0 && m.avail_phys_bytes <= m.total_phys_bytes);
        // 커밋 상한은 보통 물리 메모리 이상(pagefile 없는 구성도 있어 절반으로 느슨하게)
        assert!(m.commit_limit_bytes >= m.total_phys_bytes / 2);
    }
}
