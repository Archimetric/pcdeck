//! 일괄 최적화 ① — 작업 집합 줄이기와 그 전후 작업 집합 읽기 (F-18.3·D-2, R2c-T2).
//!
//! **이 파일이 금지 호출 검사(`tools/check_forbidden_calls.py`)의 허용 위치 1곳이다** — 03 F-00.1 이 정한 "일괄 최적화
//! ① 실행 경로 1곳". 다른 파일에는 이 호출의 이름을 쓰지 않는다(주석 포함).
//!
//! 공식 문서 대조(2026-11-11, learn.microsoft.com — 보고서 표에 URL):
//! - 작업 집합 줄이기 호출(memoryapi.h, `SetProcessWorkingSetSizeEx`): 최소·최대 두 인자가 모두 `(SIZE_T)-1` 이면
//!   "가능한 만큼 그 프로세스의 작업 집합에서 페이지를 내보낸다". 핸들에 **`PROCESS_SET_QUOTA`** 권한이 필요하다.
//!   `Flags` 0 = 최소·최대를 강제하지 않는 기본 동작(HARDWS 플래그를 쓰지 않는다 — 크기를 고정하지 않는다).
//!   실패면 0 → 마지막 오류.
//! - `GetProcessMemoryInfo`: 핸들에 `PROCESS_QUERY_INFORMATION` 또는 `PROCESS_QUERY_LIMITED_INFORMATION`.
//!   `PROCESS_MEMORY_COUNTERS.WorkingSetSize` = 현재 작업 집합 바이트.
//!
//! 열기 권한은 `PROCESS_SET_QUOTA | PROCESS_QUERY_LIMITED_INFORMATION` 둘뿐이다(`procs::open_checked` 가 QUERY_LIMITED
//! 를 더하고 생성 시각을 확인한다 — 번호 재사용이면 `target_gone`). 읽기도 같은 권한으로 열어서, 줄일 수 없는 대상
//! (관리자 프로세스 등 — 무결성 수준이 높으면 접근 거부)은 계획 때 `access_denied` 로 드러난다.
//!
//! 하지 않는 것: 프로세스 닫기·대기 목록 비우기·시스템 캐시 줄이기·관리자 권한 요청(F-00.1·F-00.7·F-18.3).

use super::procs::open_checked;
use crate::collector::os::{OwnedHandle, win32_code};
use crate::modes::os::{ActFail, Instance};
use windows::Win32::System::Memory::{SETPROCESSWORKINGSETSIZEEX_FLAGS, SetProcessWorkingSetSizeEx};
use windows::Win32::System::ProcessStatus::{GetProcessMemoryInfo, PROCESS_MEMORY_COUNTERS};
use windows::Win32::System::Threading::PROCESS_SET_QUOTA;

/// 문서의 `(SIZE_T)-1` — 두 인자에 같이 넣으면 "가능한 만큼 내보내기".
const SIZE_T_MINUS_ONE: usize = usize::MAX;

/// 기본 동작(최소·최대를 강제하지 않음).
const NO_HARD_LIMITS: SETPROCESSWORKINGSETSIZEEX_FLAGS = SETPROCESSWORKINGSETSIZEEX_FLAGS(0);

fn open_for_trim(pid: u32, created: u64) -> Result<OwnedHandle, ActFail> {
    open_checked(pid, created, PROCESS_SET_QUOTA)
}

fn read_ws(h: &OwnedHandle) -> Result<i64, ActFail> {
    let mut c = PROCESS_MEMORY_COUNTERS { cb: std::mem::size_of::<PROCESS_MEMORY_COUNTERS>() as u32, ..Default::default() };
    // SAFETY: c 는 cb 바이트의 올바른 구조체, h 는 QUERY_LIMITED 권한이 있는 유효한 핸들.
    unsafe { GetProcessMemoryInfo(h.0, &mut c, c.cb) }.map_err(|e| ActFail::os(win32_code(e.code().0 as u32)))?;
    Ok(i64::try_from(c.WorkingSetSize).unwrap_or(i64::MAX))
}

/// 작업 집합 바이트 — 줄이기와 같은 권한으로 연다(모듈 설명).
pub fn working_set(pid: u32, created: u64) -> Result<i64, ActFail> {
    read_ws(&open_for_trim(pid, created)?)
}

/// 작업 집합을 가능한 만큼 내보낸다. 증서 확인은 부르는 쪽(`WinOs::trim_cleared`)이 했다 — 이 모듈 밖에서는 보이지 않는다.
pub(super) fn trim(inst: &Instance) -> Result<(), ActFail> {
    let h = open_for_trim(inst.pid, inst.created)?;
    // SAFETY: h 는 SET_QUOTA 권한이 있는 유효한 핸들, 나머지 인자는 값.
    unsafe { SetProcessWorkingSetSizeEx(h.0, SIZE_T_MINUS_ONE, SIZE_T_MINUS_ONE, NO_HARD_LIMITS) }
        .map_err(|e| ActFail::os(win32_code(e.code().0 as u32)))
}
