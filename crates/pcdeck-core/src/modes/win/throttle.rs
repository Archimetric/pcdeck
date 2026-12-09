//! `throttle_app` — 효율 모드(낮은 우선순위 + EcoQoS) 지정·복원 (F-02.7).
//!
//! 공식 문서 대조(2026-11-09, MicrosoftDocs/sdk-api 원문):
//! - `SetProcessInformation`·`SetPriorityClass`: 핸들에 **`PROCESS_SET_INFORMATION`** 필요.
//! - `GetProcessInformation`: 최소 `PROCESS_QUERY_LIMITED_INFORMATION`. `GetPriorityClass`: QUERY 또는 QUERY_LIMITED.
//! - `PROCESS_POWER_THROTTLING_STATE`: `Version = PROCESS_POWER_THROTTLING_CURRENT_VERSION(1)` (R0 S-10: 0 이면 오류 87).
//!   `ControlMask` 가 다룰 기법을 고르고 `StateMask` 가 켜고 끈다 — EcoQoS = 둘 다 `EXECUTION_SPEED`,
//!   HighQoS = Control 만, 시스템 관리로 되돌리기 = 둘 다 0. 그래서 이전 두 마스크를 그대로 다시 쓰면 원상태다.
//! - 자식 프로세스로 전파되지 않는다(R0 S-10 실측: 손자 ControlMask=0) — 같은 이름의 인스턴스마다 따로 지정한다.
//!
//! 같은 사용자의 일반 프로세스만 된다. 관리자 프로세스는 열기가 접근 거부 → `access_denied`(거부).

use super::procs::open_checked;
use crate::collector::os::win32_code;
use crate::modes::os::{ActFail, Instance, ThrottleState};
use windows::Win32::Foundation::GetLastError;
use windows::Win32::System::Threading::{
    GetPriorityClass, GetProcessInformation, PROCESS_CREATION_FLAGS, PROCESS_POWER_THROTTLING_CURRENT_VERSION,
    PROCESS_POWER_THROTTLING_STATE, PROCESS_SET_INFORMATION, ProcessPowerThrottling, SetPriorityClass,
    SetProcessInformation,
};

fn eco_size() -> u32 {
    std::mem::size_of::<PROCESS_POWER_THROTTLING_STATE>() as u32
}

pub fn read(inst: &Instance) -> Result<ThrottleState, ActFail> {
    // 읽을 때도 SET 권한으로 연다 — 바꿀 수 없는 대상은 계획 때 거부로 드러나게
    let h = open_checked(inst.pid, inst.created, PROCESS_SET_INFORMATION)?;
    // SAFETY: 유효한 핸들.
    let priority = unsafe { GetPriorityClass(h.0) };
    if priority == 0 {
        // SAFETY: 직전 호출의 마지막 오류.
        return Err(ActFail::os(i64::from(unsafe { GetLastError() }.0)));
    }
    let mut st = PROCESS_POWER_THROTTLING_STATE { Version: PROCESS_POWER_THROTTLING_CURRENT_VERSION, ..Default::default() };
    // SAFETY: st 는 eco_size 바이트의 올바른 구조체.
    unsafe { GetProcessInformation(h.0, ProcessPowerThrottling, &mut st as *mut _ as *mut _, eco_size()) }
        .map_err(|e| ActFail::os(win32_code(e.code().0 as u32)))?;
    Ok(ThrottleState { priority, eco_control: st.ControlMask, eco_state: st.StateMask })
}

pub(super) fn write(inst: &Instance, state: &ThrottleState) -> Result<(), ActFail> {
    let h = open_checked(inst.pid, inst.created, PROCESS_SET_INFORMATION)?;
    let st = PROCESS_POWER_THROTTLING_STATE {
        Version: PROCESS_POWER_THROTTLING_CURRENT_VERSION,
        ControlMask: state.eco_control,
        StateMask: state.eco_state,
    };
    // SAFETY: st 는 eco_size 바이트의 올바른 구조체, h 는 SET_INFORMATION 권한 핸들.
    unsafe { SetProcessInformation(h.0, ProcessPowerThrottling, &st as *const _ as *const _, eco_size()) }
        .map_err(|e| ActFail::os(win32_code(e.code().0 as u32)))?;
    // SAFETY: 위와 같다. 우선순위 값은 GetPriorityClass 가 돌려준 값 또는 IDLE_PRIORITY_CLASS.
    unsafe { SetPriorityClass(h.0, PROCESS_CREATION_FLAGS(state.priority)) }
        .map_err(|e| ActFail::os(win32_code(e.code().0 as u32)))?;
    Ok(())
}
