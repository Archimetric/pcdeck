//! 이 PC 의 OS 빌드 번호 (SPEC-R6 §4.3 `OS_TOO_OLD` — 목록의 `min_os_build` 와 비교).
//!
//! `ntdll!RtlGetVersion` 을 실행 중에 찾아 부른다(storage `placeholder.rs` 와 같은 `GetModuleHandleW` + `GetProcAddress` 방식). 사용자 모드
//! `GetVersionExW` 는 앱 매니페스트가 없는 실행 파일(시험 실행 파일 포함)에 낮은 버전을 돌려주므로 쓰지 않는다.
//! 공식 문서 대조(learn.microsoft.com wdm `RtlGetVersion`, 2026-11-20): "RtlGetVersion returns STATUS_SUCCESS", "the kernel-mode
//! equivalent of the user-mode GetVersionEx function", 호출자가 `dwOSVersionInfoSize` 에 구조체 크기를 넣는다. 사용자 모드에서 ntdll
//! 내보내기로 부르는 것은 문서에 적혀 있지 않다(부분 대조 — S4-RESULT). 찾지 못하거나 실패하면 0 → `min_os_build` 가 0 보다 크면
//! `OS_TOO_OLD`(설치하지 않는 쪽).

use windows::Win32::System::LibraryLoader::{GetModuleHandleW, GetProcAddress};
use windows::Win32::System::SystemInformation::OSVERSIONINFOW;

type RtlGetVersion = unsafe extern "system" fn(*mut OSVERSIONINFOW) -> i32;

/// OS 빌드 번호(실패 = 0).
pub fn current() -> u32 {
    // SAFETY: ntdll.dll 은 모든 프로세스에 올라와 있다(참조 수를 늘리지 않는 GetModuleHandleW). 이름은 상수 ANSI 문자열.
    let proc = unsafe {
        let Ok(module) = GetModuleHandleW(windows::core::w!("ntdll.dll")) else {
            return 0;
        };
        GetProcAddress(module, windows::core::s!("RtlGetVersion"))
    };
    let Some(proc) = proc else {
        return 0;
    };
    // SAFETY: RtlGetVersion 의 문서 시그니처(PRTL_OSVERSIONINFOW → NTSTATUS)로 바꾼다.
    let f: RtlGetVersion = unsafe { std::mem::transmute::<unsafe extern "system" fn() -> isize, RtlGetVersion>(proc) };
    let mut info = OSVERSIONINFOW { dwOSVersionInfoSize: std::mem::size_of::<OSVERSIONINFOW>() as u32, ..Default::default() };
    // SAFETY: info 는 크기 칸을 채운 OSVERSIONINFOW, 호출 동안 살아 있다.
    let st = unsafe { f(&mut info) };
    if st == 0 { info.dwBuildNumber } else { 0 }
}

#[cfg(test)]
mod tests {
    #[test]
    fn this_pc_reports_a_windows_10_or_later_build() {
        // Windows 10 1507 = 10240. 매니페스트 없는 시험 실행 파일에서도 실제 값(GetVersionExW 의 9200 이 아님).
        assert!(super::current() >= 10240, "{}", super::current());
    }
}
