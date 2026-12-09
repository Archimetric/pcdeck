//! 중계기 쪽 클라이언트 — 파이프를 열고, 서버 프로세스가 **같은 사용자**인지 확인한 뒤에만 메시지 하나를 쓴다.
//!
//! - 열기: `CreateFileW(OPEN_EXISTING, GENERIC_WRITE, SECURITY_SQOS_PRESENT | SECURITY_IDENTIFICATION)` — 서버는 이
//!   연결로 클라이언트를 식별 수준까지만 가장할 수 있다(대리 실행 불가). 서버가 없으면 `ERROR_FILE_NOT_FOUND` 로 즉시 끝난다.
//! - 바쁨: `ERROR_PIPE_BUSY` 면 `WaitNamedPipeW(30 ms)` 한 번, 그래도 안 되면 버린다(D-2). 인스턴스가 하나도 없으면
//!   `WaitNamedPipeW` 는 시간과 무관하게 바로 돌아온다(문서).
//! - 서버 확인: `GetNamedPipeServerProcessId` → 그 프로세스 토큰의 사용자 SID == 내 SID 일 때만 쓴다. 다른 사용자가 이름을
//!   먼저 만들었거나(선점) 프로세스를 열 수 없으면 **보내지 않는다**(토큰 유출 방지, fail-closed — Claude Code 에는 영향 없음).
//!
//! 이 모듈은 출력(표준 출력·오류)을 쓰지 않는다. 오류는 값으로만 돌려준다.

use super::sec::{self, Owned, win32_of};
use windows::Win32::Foundation::{ERROR_FILE_NOT_FOUND, ERROR_PIPE_BUSY, GENERIC_WRITE};
use windows::Win32::Storage::FileSystem::{
    CreateFileW, FILE_SHARE_NONE, OPEN_EXISTING, SECURITY_IDENTIFICATION, SECURITY_SQOS_PRESENT, WriteFile,
};
use windows::Win32::System::Pipes::{GetNamedPipeServerProcessId, WaitNamedPipeW};
use windows::core::HSTRING;

/// 바쁠 때 한 번 기다리는 시간(ms, D-2).
pub const BUSY_WAIT_MS: u32 = 30;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SendError {
    /// 서버 없음(`ERROR_FILE_NOT_FOUND`) — 코어 꺼짐·이름 남음
    NotFound,
    /// 모든 인스턴스가 바쁨(30 ms 기다린 뒤에도)
    Busy,
    /// 서버 프로세스가 다른 사용자이거나 확인할 수 없음
    ServerNotSameUser,
    /// 그 밖의 열기 실패(Win32 오류)
    Open(u32),
    /// 쓰기 실패(Win32 오류, 0 = 덜 씀)
    Write(u32),
}

fn open(name: &HSTRING) -> Result<Owned, u32> {
    // SAFETY: name 은 NUL 로 끝나는 UTF-16. 보안 속성 없음(새 개체를 만들지 않는다), 템플릿 없음.
    unsafe {
        CreateFileW(
            name,
            GENERIC_WRITE.0,
            FILE_SHARE_NONE,
            None,
            OPEN_EXISTING,
            SECURITY_SQOS_PRESENT | SECURITY_IDENTIFICATION,
            None,
        )
    }
    .map(Owned)
    .map_err(|e| win32_of(&e))
}

/// 열기(바쁨이면 30 ms 한 번 기다림).
pub fn connect(pipe_name: &str) -> Result<Owned, SendError> {
    let name = HSTRING::from(pipe_name);
    match open(&name) {
        Ok(h) => Ok(h),
        Err(c) if c == ERROR_FILE_NOT_FOUND.0 => Err(SendError::NotFound),
        Err(c) if c == ERROR_PIPE_BUSY.0 => {
            // SAFETY: name 은 NUL 로 끝나는 UTF-16.
            if !unsafe { WaitNamedPipeW(&name, BUSY_WAIT_MS) }.as_bool() {
                return Err(SendError::Busy);
            }
            match open(&name) {
                Ok(h) => Ok(h),
                Err(c) if c == ERROR_FILE_NOT_FOUND.0 => Err(SendError::NotFound),
                Err(c) if c == ERROR_PIPE_BUSY.0 => Err(SendError::Busy),
                Err(c) => Err(SendError::Open(c)),
            }
        }
        Err(c) => Err(SendError::Open(c)),
    }
}

/// 연결된 파이프의 서버 프로세스가 나와 같은 사용자인가.
pub fn server_is_same_user(pipe: &Owned) -> bool {
    let mut pid = 0u32;
    // SAFETY: pipe 는 파이프 클라이언트 핸들, pid 는 지역 변수.
    if unsafe { GetNamedPipeServerProcessId(pipe.0, &mut pid) }.is_err() || pid == 0 {
        return false;
    }
    match (sec::current_user(), sec::user_of_pid(pid)) {
        (Ok(me), Ok(server)) => me.same_as(&server),
        _ => false,
    }
}

/// 메시지 하나를 보낸다(열기 → 서버 사용자 확인 → 쓰기 → 닫기).
pub fn send(pipe_name: &str, msg: &[u8]) -> Result<(), SendError> {
    let pipe = connect(pipe_name)?;
    if !server_is_same_user(&pipe) {
        return Err(SendError::ServerNotSameUser);
    }
    let mut written = 0u32;
    // SAFETY: pipe 는 쓰기 권한 핸들, msg 는 유효한 버퍼, 동기 쓰기(메시지 모드 — 한 번 = 메시지 하나).
    unsafe { WriteFile(pipe.0, Some(msg), Some(&mut written), None) }.map_err(|e| SendError::Write(win32_of(&e)))?;
    if written as usize != msg.len() {
        return Err(SendError::Write(0));
    }
    Ok(())
}
