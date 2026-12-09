//! 시스템 전체 CPU 사용률 (두 시점 차) — `resource_samples.cpu_percent` 의 기준 (03 §4.3):
//! "시스템 전체 사용률을 전체 논리 프로세서 수로 나눈 값". `GetSystemTimes` 는 모든 프로세서의
//! 시간을 합쳐 주므로 (커널 + 사용자 − 유휴) / (커널 + 사용자) 가 곧 그 값이다.
//! 커널 시간에는 유휴 시간이 들어 있다(문서: 커널 시간은 유휴 시간을 포함).

use super::os::{OsError, filetime_u64};
use windows::Win32::Foundation::FILETIME;
use windows::Win32::System::Threading::GetSystemTimes;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct SystemTimes {
    pub idle: u64,
    pub kernel: u64,
    pub user: u64,
}

pub fn read_system_times() -> Result<SystemTimes, OsError> {
    let (mut idle, mut kernel, mut user) = (FILETIME::default(), FILETIME::default(), FILETIME::default());
    // SAFETY: 세 FILETIME 은 유효한 출력 자리.
    unsafe { GetSystemTimes(Some(&mut idle), Some(&mut kernel), Some(&mut user)) }
        .map_err(|e| OsError::from_win("GetSystemTimes", &e))?;
    Ok(SystemTimes { idle: filetime_u64(idle), kernel: filetime_u64(kernel), user: filetime_u64(user) })
}

/// 두 시점 사이 사용률 0~100. 시간이 안 흘렀거나(분모 0) 값이 거꾸로 가면 `None`.
pub fn cpu_percent(prev: SystemTimes, cur: SystemTimes) -> Option<f64> {
    let kernel = cur.kernel.checked_sub(prev.kernel)?;
    let user = cur.user.checked_sub(prev.user)?;
    let idle = cur.idle.checked_sub(prev.idle)?;
    let total = kernel.checked_add(user)?;
    if total == 0 {
        return None;
    }
    let busy = total.saturating_sub(idle);
    Some((busy as f64 / total as f64 * 100.0).clamp(0.0, 100.0))
}

/// 논리 프로세서 수 (모든 프로세서 그룹). 읽지 못하면 표준 라이브러리 값, 그것도 못 읽으면 1.
pub fn logical_processors() -> u32 {
    // SAFETY: 부작용 없는 조회. ALL_PROCESSOR_GROUPS = 모든 프로세서 그룹의 활성 프로세서 수.
    let n = unsafe {
        windows::Win32::System::Threading::GetActiveProcessorCount(windows::Win32::System::Threading::ALL_PROCESSOR_GROUPS)
    };
    if n > 0 {
        return n;
    }
    std::thread::available_parallelism().map(|n| u32::try_from(n.get()).unwrap_or(1)).unwrap_or(1)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn t(idle: u64, kernel: u64, user: u64) -> SystemTimes {
        SystemTimes { idle, kernel, user }
    }

    #[test]
    fn busy_fraction_from_deltas() {
        // 구간 동안 kernel 100(그중 idle 60) + user 100 -> 총 200, 유휴 60 -> 70%
        let p = cpu_percent(t(1000, 5000, 3000), t(1060, 5100, 3100)).unwrap();
        assert!((p - 70.0).abs() < 1e-9, "{p}");
    }

    #[test]
    fn fully_idle_and_fully_busy() {
        assert_eq!(cpu_percent(t(0, 0, 0), t(100, 100, 0)), Some(0.0));
        assert_eq!(cpu_percent(t(0, 0, 0), t(0, 0, 100)), Some(100.0));
    }

    #[test]
    fn no_elapsed_time_or_backwards_is_none() {
        assert_eq!(cpu_percent(t(5, 5, 5), t(5, 5, 5)), None);
        assert_eq!(cpu_percent(t(10, 10, 10), t(9, 20, 20)), None);
        assert_eq!(cpu_percent(t(10, 10, 10), t(20, 5, 20)), None);
    }

    #[test]
    fn idle_larger_than_total_is_clamped_to_zero() {
        assert_eq!(cpu_percent(t(0, 0, 0), t(300, 100, 0)), Some(0.0));
    }

    #[test]
    fn real_times_move_forward() {
        let a = read_system_times().unwrap();
        let mut x = 0u64;
        let start = std::time::Instant::now();
        while start.elapsed().as_millis() < 80 {
            x = x.wrapping_add(1);
        }
        std::hint::black_box(x);
        let b = read_system_times().unwrap();
        let p = cpu_percent(a, b).expect("시간이 흘렀다");
        assert!((0.0..=100.0).contains(&p));
        assert!(logical_processors() >= 1);
    }
}
