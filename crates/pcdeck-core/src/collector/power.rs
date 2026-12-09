//! 배터리 사용 여부 (`resource_samples.on_battery`).
//!
//! `GetSystemPowerStatus` 의 `ACLineStatus`: 0 = 전원 어댑터 꺼짐(배터리 사용), 1 = 켜짐, 255 = 알 수 없음.
//! 알 수 없으면 `None` (0/1 로 지어내지 않는다). 데스크톱은 보통 1.

use super::os::OsError;
use windows::Win32::System::Power::{GetSystemPowerStatus, SYSTEM_POWER_STATUS};

pub fn on_battery_from_ac_status(ac_line_status: u8) -> Option<bool> {
    match ac_line_status {
        0 => Some(true),
        1 => Some(false),
        _ => None,
    }
}

pub fn read_on_battery() -> Result<Option<bool>, OsError> {
    let mut status = SYSTEM_POWER_STATUS::default();
    // SAFETY: status 는 유효한 출력 자리.
    unsafe { GetSystemPowerStatus(&mut status) }.map_err(|e| OsError::from_win("GetSystemPowerStatus", &e))?;
    Ok(on_battery_from_ac_status(status.ACLineStatus))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ac_status_mapping() {
        assert_eq!(on_battery_from_ac_status(0), Some(true));
        assert_eq!(on_battery_from_ac_status(1), Some(false));
        assert_eq!(on_battery_from_ac_status(255), None);
        assert_eq!(on_battery_from_ac_status(7), None);
    }

    #[test]
    fn real_machine_reads() {
        assert!(read_on_battery().is_ok());
    }
}
