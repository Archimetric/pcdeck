//! 일괄 최적화 ① 의 대상 조건 두 가지 — "현재 사용자 소유" · "앞에 떠 있는 창의 프로세스가 아님" (F-18.3, R2c-T2).
//! 모두 읽기 전용이다.
//!
//! 공식 문서 대조(2026-11-11, learn.microsoft.com — 보고서 표에 URL):
//! - `OpenProcessToken`: 프로세스 핸들에 `PROCESS_QUERY_LIMITED_INFORMATION` 이면 된다. 토큰은 `TOKEN_QUERY` 로 연다.
//!   `GetTokenInformation(TokenUser)` 는 `TOKEN_USER`(SID) 를 준다 — 버퍼 크기를 먼저 묻고(오류 122) 다시 부른다.
//!   두 SID 는 `EqualSid` 로 비교한다.
//! - `GetForegroundWindow`: 사용자가 지금 쓰는 창. 창이 활성을 잃는 순간 등에는 NULL 일 수 있다 → 판정 실패로 돌려준다
//!   (① 은 그때 모든 대상을 뺀다 — fail-closed).
//! - `GetWindowThreadProcessId`: 창을 만든 스레드 번호를 돌려주고(0 = 실패) 두 번째 인자에 프로세스 번호를 쓴다.
//! - `GetWindow(GW_HWNDNEXT)`: Z 순서에서 아래 창. `IsWindowVisible`·`IsIconic`(최소화)·`WS_EX_TOOLWINDOW`(작업 표시줄에
//!   안 보이는 도구 창)로 "화면에 떠 있는 일반 창" 만 센다.

use super::procs::open_checked;
use crate::collector::os::{OwnedHandle, win32_code};
use crate::modes::os::ActFail;
use crate::modes::types::reason;
use windows::Win32::Foundation::{GetLastError, HANDLE, HWND};
use windows::Win32::Security::{EqualSid, GetTokenInformation, TOKEN_QUERY, TOKEN_USER, TokenUser};
use windows::Win32::System::Threading::{GetCurrentProcess, OpenProcessToken, PROCESS_QUERY_LIMITED_INFORMATION};
use windows::Win32::UI::WindowsAndMessaging::{
    GW_HWNDNEXT, GWL_EXSTYLE, GetForegroundWindow, GetWindow, GetWindowLongW, GetWindowThreadProcessId, IsIconic,
    IsWindowVisible, WS_EX_TOOLWINDOW,
};

/// 앞에서부터 이만큼의 창만 본다(사용자의 앞 창을 찾는 데 충분 — pcdeck 자신의 창 몇 개를 건너뛴다).
const FRONT_WINDOWS_MAX: usize = 8;
/// Z 순서를 따라 내려가며 보는 창의 상한(보이지 않는 창이 아주 많아도 끝나게).
const WALK_MAX: usize = 4096;

/// `TOKEN_USER` 를 담을 버퍼(SID 가 구조체 뒤에 붙는다 — 8바이트 정렬).
fn token_user(process: HANDLE) -> Result<Vec<u64>, ActFail> {
    let mut token = HANDLE::default();
    // SAFETY: process 는 QUERY_LIMITED 권한 핸들(또는 의사 핸들), token 은 출력 자리.
    unsafe { OpenProcessToken(process, TOKEN_QUERY, &mut token) }.map_err(|e| denied_or_os(e.code().0 as u32))?;
    let token = OwnedHandle(token);
    let mut need = 0u32;
    // SAFETY: 크기만 묻는다(버퍼 없음) — 오류 122(버퍼 부족)가 정상.
    let _ = unsafe { GetTokenInformation(token.0, TokenUser, None, 0, &mut need) };
    if need == 0 || need > 4096 {
        return Err(ActFail::os(i64::from(need)));
    }
    let mut buf = vec![0u64; (need as usize).div_ceil(8)];
    // SAFETY: buf 는 need 바이트 이상, 8바이트 정렬.
    unsafe { GetTokenInformation(token.0, TokenUser, Some(buf.as_mut_ptr().cast()), need, &mut need) }
        .map_err(|e| ActFail::os(win32_code(e.code().0 as u32)))?;
    Ok(buf)
}

fn denied_or_os(hresult: u32) -> ActFail {
    match win32_code(hresult) {
        5 => ActFail { reason: reason::ACCESS_DENIED, code: Some(5) },
        c => ActFail::os(c),
    }
}

fn sid_of(buf: &[u64]) -> windows::Win32::Security::PSID {
    // SAFETY: buf 는 GetTokenInformation(TokenUser) 가 채운 TOKEN_USER 로 시작한다(정렬 8).
    unsafe { (*(buf.as_ptr().cast::<TOKEN_USER>())).User.Sid }
}

/// 그 프로세스가 pcdeck 과 같은 사용자 소유인가.
pub fn same_user(pid: u32, created: u64) -> Result<bool, ActFail> {
    // SAFETY: 의사 핸들 — 닫지 않는다.
    let mine = token_user(unsafe { GetCurrentProcess() })?;
    let h = open_checked(pid, created, PROCESS_QUERY_LIMITED_INFORMATION)?;
    let theirs = token_user(h.0)?;
    // SAFETY: 두 SID 는 각 버퍼 안에 있고 버퍼가 살아 있는 동안만 쓴다.
    Ok(unsafe { EqualSid(sid_of(&mine), sid_of(&theirs)) }.is_ok())
}

fn pid_of(hwnd: HWND) -> Option<u32> {
    let mut pid = 0u32;
    // SAFETY: hwnd 는 창 핸들, pid 는 지역 변수.
    let tid = unsafe { GetWindowThreadProcessId(hwnd, Some(&mut pid)) };
    (tid != 0 && pid != 0).then_some(pid)
}

fn is_plain_visible(hwnd: HWND) -> bool {
    // SAFETY: 세 호출 모두 창 핸들만 읽는다(없어진 창이면 거짓·0).
    unsafe {
        IsWindowVisible(hwnd).as_bool()
            && !IsIconic(hwnd).as_bool()
            && (GetWindowLongW(hwnd, GWL_EXSTYLE) as u32 & WS_EX_TOOLWINDOW.0) == 0
    }
}

/// 앞 창부터 Z 순서로 화면에 떠 있는 일반 창의 프로세스 번호(중복 없이, 최대 [`FRONT_WINDOWS_MAX`]).
/// 앞 창은 보이는지와 무관하게 언제나 첫 번째다. 앞 창이 없거나 그 프로세스를 모르면 `Err`(판정 실패).
pub fn front_window_pids() -> Result<Vec<u32>, ActFail> {
    // SAFETY: 인자 없음.
    let fg = unsafe { GetForegroundWindow() };
    if fg.is_invalid() {
        return Err(ActFail::new(reason::FOREGROUND_WINDOW));
    }
    let Some(first) = pid_of(fg) else {
        // SAFETY: 직전 호출의 마지막 오류.
        return Err(ActFail::os(i64::from(unsafe { GetLastError() }.0)));
    };
    let mut out = vec![first];
    let mut cur = fg;
    for _ in 0..WALK_MAX {
        if out.len() >= FRONT_WINDOWS_MAX {
            break;
        }
        // SAFETY: cur 는 창 핸들. 더 없으면 Err 또는 NULL.
        match unsafe { GetWindow(cur, GW_HWNDNEXT) } {
            Ok(next) if !next.is_invalid() => cur = next,
            _ => break,
        }
        if is_plain_visible(cur)
            && let Some(pid) = pid_of(cur)
            && !out.contains(&pid)
        {
            out.push(pid);
        }
    }
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;
    use windows::Win32::Security::{CreateWellKnownSid, PSID, WinLocalSystemSid};

    /// 소유자 비교가 실제로 SID 를 가른다(이 PC 에서 열 수 있는 프로세스는 모두 같은 사용자라 운영 경로로는 "다름" 을 볼 수
    /// 없다 — 2026-11-11 진단). 내 토큰의 SID 는 나와 같고 LocalSystem SID 와는 다르다.
    #[test]
    fn token_sid_comparison_discriminates() {
        // SAFETY: 의사 핸들.
        let mine = token_user(unsafe { GetCurrentProcess() }).unwrap();
        let again = token_user(unsafe { GetCurrentProcess() }).unwrap();
        let mut system = vec![0u64; 16];
        let mut size = (system.len() * 8) as u32;
        // SAFETY: system 은 size 바이트.
        unsafe { CreateWellKnownSid(WinLocalSystemSid, None, Some(PSID(system.as_mut_ptr().cast())), &mut size) }.unwrap();
        // SAFETY: 세 SID 는 각 버퍼 안에 있다.
        unsafe {
            assert!(EqualSid(sid_of(&mine), sid_of(&again)).is_ok());
            assert!(EqualSid(sid_of(&mine), PSID(system.as_mut_ptr().cast())).is_err());
        }
        assert_eq!(same_user(std::process::id(), self_created()), Ok(true));
    }

    fn self_created() -> u64 {
        crate::modes::win::procs::processes()
            .unwrap()
            .into_iter()
            .find(|p| p.pid == std::process::id())
            .and_then(|p| p.created)
            .unwrap()
    }
}
