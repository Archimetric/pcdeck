//! 프로세스 목록·열기·경로·생존 확인 — 모두 읽기 전용(열기 권한은 용도별 최소).
//!
//! 공식 문서 대조(2026-11-09, MicrosoftDocs/sdk-api 원문): `GetProcessTimes` 의 생성 시각으로 번호 재사용을
//! 가른다(같은 번호라도 생성 시각이 다르면 다른 프로세스). `QueryFullProcessImageNameW` 는
//! `PROCESS_QUERY_LIMITED_INFORMATION` 이면 되고 `PROCESS_NAME_WIN32`(0)는 Win32 경로 형식이다.
//! 프로세스 객체는 끝나면 신호 상태가 된다 → `WaitForSingleObject(h, 0) == WAIT_OBJECT_0` 이면 끝난 것.

use crate::collector::os::{OwnedHandle, filetime_u64, from_wide, win32_code};
use crate::collector::processes::{ProcState, enumerate, read_process};
use crate::modes::os::{ActFail, ProcInfo};
use crate::modes::types::reason;
use windows::Win32::Foundation::{FILETIME, WAIT_OBJECT_0};
use windows::Win32::System::Threading::{
    GetProcessTimes, OpenProcess, PROCESS_ACCESS_RIGHTS, PROCESS_NAME_WIN32, PROCESS_QUERY_LIMITED_INFORMATION,
    PROCESS_SYNCHRONIZE, QueryFullProcessImageNameW, WaitForSingleObject,
};

const ERROR_ACCESS_DENIED: i64 = 5;
const ERROR_INVALID_PARAMETER: i64 = 87;

pub fn processes() -> Result<Vec<ProcInfo>, ActFail> {
    let raw = enumerate().map_err(|e| ActFail::os(e.code))?;
    let mut out = Vec::with_capacity(raw.len());
    for r in raw {
        match read_process(r.pid) {
            ProcState::Read(d) => out.push(ProcInfo {
                pid: r.pid,
                ppid: r.ppid,
                exe_name: r.exe_name,
                created: d.created,
                commit_bytes: Some(d.commit_bytes),
                access_denied: false,
            }),
            ProcState::Unreadable => out.push(ProcInfo {
                pid: r.pid,
                ppid: r.ppid,
                exe_name: r.exe_name,
                created: None,
                commit_bytes: None,
                access_denied: true,
            }),
            ProcState::Gone => {}
        }
    }
    Ok(out)
}

/// 번호로 열고 생성 시각이 같은지 확인한다. 실패: 접근 거부 → `access_denied`, 없음·다른 프로세스 → `target_gone`.
pub fn open_checked(pid: u32, created: u64, access: PROCESS_ACCESS_RIGHTS) -> Result<OwnedHandle, ActFail> {
    // SAFETY: 인자는 값, 반환 핸들은 OwnedHandle 이 닫는다.
    let h = unsafe { OpenProcess(access | PROCESS_QUERY_LIMITED_INFORMATION, false, pid) }.map_err(|e| {
        match win32_code(e.code().0 as u32) {
            ERROR_ACCESS_DENIED => ActFail { reason: reason::ACCESS_DENIED, code: Some(ERROR_ACCESS_DENIED) },
            ERROR_INVALID_PARAMETER => ActFail::new(reason::TARGET_GONE),
            c => ActFail::os(c),
        }
    })?;
    let h = OwnedHandle(h);
    let (mut c, mut x, mut k, mut u) = (FILETIME::default(), FILETIME::default(), FILETIME::default(), FILETIME::default());
    // SAFETY: h 는 QUERY_LIMITED 권한이 있는 유효한 핸들, 네 출력은 올바른 구조체.
    unsafe { GetProcessTimes(h.0, &mut c, &mut x, &mut k, &mut u) }.map_err(|e| ActFail::os(win32_code(e.code().0 as u32)))?;
    if filetime_u64(c) != created {
        return Err(ActFail::new(reason::TARGET_GONE));
    }
    Ok(h)
}

pub fn has_exited(h: &OwnedHandle) -> bool {
    // SAFETY: SYNCHRONIZE 권한으로 연 유효한 핸들, 대기 0ms.
    (unsafe { WaitForSingleObject(h.0, 0) }) == WAIT_OBJECT_0
}

fn image_path(h: &OwnedHandle) -> Option<String> {
    let mut buf = vec![0u16; 32_768];
    let mut len = buf.len() as u32;
    // SAFETY: buf 는 len 개 u16, h 는 QUERY_LIMITED 권한 핸들.
    unsafe { QueryFullProcessImageNameW(h.0, PROCESS_NAME_WIN32, windows::core::PWSTR(buf.as_mut_ptr()), &mut len) }
        .ok()?;
    buf.truncate(len as usize);
    Some(from_wide(&buf))
}

pub fn exe_path(pid: u32, created: u64) -> Option<String> {
    let h = open_checked(pid, created, PROCESS_QUERY_LIMITED_INFORMATION).ok()?;
    image_path(&h)
}

pub fn is_alive(pid: u32, created: u64) -> bool {
    match open_checked(pid, created, PROCESS_SYNCHRONIZE) {
        Ok(h) => !has_exited(&h),
        // 접근 거부 = 그 번호·시각의 프로세스가 있다는 뜻(열 수 없을 뿐)
        Err(f) => f.reason == reason::ACCESS_DENIED,
    }
}

/// 이 경로의 실행 파일로 도는 프로세스가 있는가. 같은 파일 이름인 것만 열어 본다.
pub fn running_with_path(path: &str) -> bool {
    let Some(file) = std::path::Path::new(path).file_name().map(|f| f.to_string_lossy().into_owned()) else {
        return false;
    };
    image_paths_named(&file).iter().any(|got| got.eq_ignore_ascii_case(path))
}

/// 실행 파일 이름(`a.exe`, 대소문자 무시)이 같은 프로세스들의 이미지 경로(Win32 형식). 열 수 없는 것(다른 사용자·관리자 — 접근 거부)과
/// 그사이 끝난 것은 빠진다. 열기 권한은 `PROCESS_QUERY_LIMITED_INFORMATION` 하나 — 읽기만(시작 프로그램 메모리 칸, R13 T-C D-12).
pub fn image_paths_named(file: &str) -> Vec<String> {
    let Ok(list) = enumerate() else { return Vec::new() };
    list.iter()
        .filter(|p| p.exe_name.eq_ignore_ascii_case(file))
        .filter_map(|p| {
            // SAFETY: 위 open_checked 와 같다(생성 시각은 보지 않는다 — 경로만 읽는다). 반환 핸들은 OwnedHandle 이 닫는다.
            let h = unsafe { OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, false, p.pid) }.ok()?;
            image_path(&OwnedHandle(h))
        })
        .collect()
}
