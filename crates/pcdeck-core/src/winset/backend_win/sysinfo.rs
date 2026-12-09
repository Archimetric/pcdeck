//! 조건 판정 입력 중 OS 에 묻는 것 — 판(Home/Pro…)·배터리 유무·CPU 아키텍처 (F-24.12). 모두 읽기 전용.
//! GPU 제조사는 R9 에서 판정하지 않는다(GPU 범주 R11).

use crate::winset::backend::{Arch, Edition};
use windows::Win32::System::Power::{GetSystemPowerStatus, SYSTEM_POWER_STATUS};
use windows::Win32::System::SystemInformation::{
    GetNativeSystemInfo, GetProductInfo, OS_PRODUCT_TYPE, PROCESSOR_ARCHITECTURE_AMD64, PROCESSOR_ARCHITECTURE_ARM64, SYSTEM_INFO,
};

/// 165(0xA5, 흔히 `PRODUCT_PRO_FOR_EDUCATION_N` 으로 알려짐)는 GetProductInfo 문서 표에 없다(R9-API-EVIDENCE U-3 — 문서 표는 164 까지).
/// "Pro 계열 추정" 일 뿐이라 판정에 쓰지 않는다 — `Other` 로 둔다(판 조건이 붙은 항목에서는 "맞지 않음"). 원격 시험 PC 실측·winnt.h 확인 뒤 옮긴다.
pub const PRODUCT_165_UNDOCUMENTED: u32 = 165;

/// `GetProductInfo(10, 0, 0, 0)` → 판. 제품 번호(winnt.h `PRODUCT_*`): Home = CORE 계열 98~101, Pro = 48·49·161·162·164,
/// Enterprise = 4·27·70·72·84, Education = 121·122. 165 는 위 상수 주석.
pub fn edition() -> Edition {
    let mut t = OS_PRODUCT_TYPE(0);
    // SAFETY: 출력 자리 하나.
    if !unsafe { GetProductInfo(10, 0, 0, 0, &mut t) }.as_bool() {
        return Edition::Unknown;
    }
    match t.0 {
        98..=101 => Edition::Home,
        48 | 49 | 161 | 162 | 164 => Edition::Pro,
        PRODUCT_165_UNDOCUMENTED => Edition::Other, // Pro 계열 추정 — 문서 없음(위 주석)
        4 | 27 | 70 | 72 | 84 => Edition::Enterprise,
        121 | 122 => Edition::Education,
        0 => Edition::Unknown,
        _ => Edition::Other,
    }
}

/// 배터리가 있으면 노트북으로 본다(`BatteryFlag` 128 = 배터리 없음, 255 = 알 수 없음).
pub fn has_battery() -> Option<bool> {
    let mut s = SYSTEM_POWER_STATUS::default();
    // SAFETY: 출력 자리 하나.
    unsafe { GetSystemPowerStatus(&mut s) }.ok()?;
    match s.BatteryFlag {
        255 => None,
        128 => Some(false),
        _ => Some(true),
    }
}

pub fn arch() -> Arch {
    let mut info = SYSTEM_INFO::default();
    // SAFETY: 출력 자리 하나.
    unsafe { GetNativeSystemInfo(&mut info) };
    // SAFETY: 공용체의 아키텍처 칸 — GetNativeSystemInfo 가 채운다.
    let a = unsafe { info.Anonymous.Anonymous.wProcessorArchitecture };
    if a == PROCESSOR_ARCHITECTURE_AMD64 {
        Arch::X64
    } else if a == PROCESSOR_ARCHITECTURE_ARM64 {
        Arch::Arm64
    } else {
        Arch::Other
    }
}
