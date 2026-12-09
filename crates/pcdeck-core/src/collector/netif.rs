//! 물리 네트워크 어댑터 판별 (E1 네트워크 계측의 이중 합산 방지, S-10 행 21).
//!
//! `GetIfTable2` 의 `MIB_IF_ROW2` 에서 `InterfaceAndOperStatusFlags.HardwareInterface`(비트 0 — "소프트웨어가
//! 아닌 하드웨어 인터페이스")가 켜져 있고 종류(`Type`)가 이더넷(6)·Wi-Fi(71)·모바일 광대역(243·244)인
//! 어댑터의 `Description` 을 PDH 인스턴스 이름 모양으로 바꿔 돌려준다. 읽지 못하면 빈 목록 —
//! 호출한 쪽(`pdh_agg::physical_network_instances`)이 이름 표지로만 거른다.

use super::os::{from_wide, OsError};
use super::pdh_agg::pdh_sanitize;
use windows::Win32::NetworkManagement::IpHelper::{FreeMibTable, GetIfTable2, MIB_IF_ROW2, MIB_IF_TABLE2};

const IF_TYPE_ETHERNET_CSMACD: u32 = 6;
const IF_TYPE_IEEE80211: u32 = 71;
const IF_TYPE_WWANPP: u32 = 243;
const IF_TYPE_WWANPP2: u32 = 244;
const HARDWARE_INTERFACE_BIT: u8 = 0x01;

/// 행 하나를 보고 물리 어댑터인지 (순수 — 시험 가능).
pub fn is_physical_row(if_type: u32, flags_bitfield: u8) -> bool {
    let kind_ok = matches!(if_type, IF_TYPE_ETHERNET_CSMACD | IF_TYPE_IEEE80211 | IF_TYPE_WWANPP | IF_TYPE_WWANPP2);
    kind_ok && flags_bitfield & HARDWARE_INTERFACE_BIT != 0
}

/// 물리 어댑터의 PDH 모양 이름(소문자) 목록. 연결 상태는 따지지 않는다(끊긴 어댑터는 값이 0).
pub fn hardware_adapter_names() -> Result<Vec<String>, OsError> {
    let mut table: *mut MIB_IF_TABLE2 = std::ptr::null_mut();
    // SAFETY: table 은 유효한 출력 포인터 자리. 성공하면 FreeMibTable 로 반드시 돌려준다.
    let status = unsafe { GetIfTable2(&mut table) };
    if status.0 != 0 || table.is_null() {
        return Err(OsError::new("GetIfTable2", i64::from(status.0)));
    }
    let mut names = Vec::new();
    // SAFETY: GetIfTable2 가 NumEntries 개의 연속된 MIB_IF_ROW2 를 채워 줬다. Table 은 그 첫 원소 자리다.
    unsafe {
        let count = (*table).NumEntries as usize;
        let first: *const MIB_IF_ROW2 = std::ptr::addr_of!((*table).Table).cast();
        for i in 0..count {
            let row = &*first.add(i);
            if is_physical_row(row.Type, row.InterfaceAndOperStatusFlags._bitfield) {
                names.push(pdh_sanitize(&from_wide(&row.Description)));
            }
        }
        FreeMibTable(table as *const core::ffi::c_void);
    }
    names.sort();
    names.dedup();
    Ok(names)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn physical_row_rules() {
        assert!(is_physical_row(6, 0x01)); // 이더넷 + 하드웨어
        assert!(is_physical_row(71, 0x05)); // Wi-Fi, 다른 비트가 같이 켜져도 비트 0 만 본다
        assert!(is_physical_row(243, 0x01));
        assert!(!is_physical_row(6, 0x00)); // 소프트웨어(터널·가상)
        assert!(!is_physical_row(24, 0x01)); // 소프트웨어 루프백 종류
        assert!(!is_physical_row(131, 0x01)); // 터널 종류
        assert!(!is_physical_row(71, 0x04));
    }

    #[test]
    fn real_machine_lists_without_error() {
        // 어댑터가 하나도 없는 PC 에서도 오류가 아니라 빈 목록이다
        let names = hardware_adapter_names().expect("GetIfTable2");
        for n in &names {
            assert_eq!(*n, n.to_lowercase());
        }
    }
}
