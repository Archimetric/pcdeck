//! `<데이터 폴더>\run\` 의 연결 정보 파일 읽기·쓰기 — **이 파일이 수신기·토큰 쪽의 유일한 파일 열기 지점**이다.
//!
//! 다루는 파일은 두 개뿐이고 경로는 늘 [`super::run_dir`] + 고정 이름으로만 만든다(Claude 홈·세션 폴더를 가리키는 경로는
//! 이 모듈에 오지 않는다): `hook.pipe`(파이프 이름 공지, 비밀 아님) · `hook.token`(DPAPI 로 감싼 설치 토큰).
//! `claude/*.rs` 의 열기 지점 1곳 정적 검사(R4-T1 AC-21 — `sessions.rs::open_limited`)는 세션 폴더를 지키는 검사라
//! 이 하위 폴더를 보지 않는다. 이 모듈의 열기 지점 = [`read_capped`]·[`write_private`]·[`write_plain`] 셋(정적 시험
//! `claude_receiver.rs::run_files_are_the_only_open_points` 가 고정).
//!
//! 원자적 교체(임시 파일 + 이름 바꾸기)는 쓰지 않는다 — 이름 바꾸기 호출은 저장공간 정리 경로의 허용 위치에만 둔다
//! (`tools/check_cleanup_paths.py` D-9 ②). 쓰는 도중 중계기가 읽으면 모양·풀기 검사에서 떨어져 그 한 번은 보내지 않는다
//! (fail-open, Claude Code 영향 없음).

use super::sec::{self, Owned, SecurityDescriptor, win32_of};
use std::io::Read;
use std::path::Path;
use windows::Win32::Foundation::GENERIC_WRITE;
use windows::Win32::Security::Authorization::{SE_FILE_OBJECT, SetNamedSecurityInfoW};
use windows::Win32::Security::{
    ACL, DACL_SECURITY_INFORMATION, GetSecurityDescriptorDacl, PROTECTED_DACL_SECURITY_INFORMATION,
};
use windows::Win32::Storage::FileSystem::{
    CREATE_ALWAYS, CreateFileW, FILE_ATTRIBUTE_NORMAL, FILE_SHARE_NONE, FlushFileBuffers, WriteFile,
};
use windows::core::HSTRING;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum FileError {
    Missing,
    TooLarge,
    /// Win32 오류(0 = 알 수 없음·덜 씀)
    Io(u32),
    /// 사용자 SID·보안 기술자·ACL 걸기 실패
    Security(u32),
}

fn io_code(e: &std::io::Error) -> u32 {
    e.raw_os_error().map_or(0, |c| c as u32)
}

/// `max` 바이트 이하면 전부 읽는다. 더 크면 [`FileError::TooLarge`](끝까지 읽지 않는다).
pub fn read_capped(path: &Path, max: u64) -> Result<Vec<u8>, FileError> {
    let f = match std::fs::File::open(path) {
        Ok(f) => f,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Err(FileError::Missing),
        Err(e) => return Err(FileError::Io(io_code(&e))),
    };
    let len = f.metadata().map_err(|e| FileError::Io(io_code(&e)))?.len();
    if len > max {
        return Err(FileError::TooLarge);
    }
    let mut out = Vec::with_capacity(len as usize);
    f.take(max + 1).read_to_end(&mut out).map_err(|e| FileError::Io(io_code(&e)))?;
    if out.len() as u64 > max {
        return Err(FileError::TooLarge);
    }
    Ok(out)
}

/// 비밀 아닌 짧은 파일(공지)을 덮어쓴다 — 한 번의 쓰기.
pub fn write_plain(path: &Path, data: &[u8]) -> Result<(), FileError> {
    std::fs::write(path, data).map_err(|e| FileError::Io(io_code(&e)))
}

/// 소유자·SYSTEM 만 읽고 쓸 수 있는 파일로 `data` 를 쓴다(덮어씀). 보호된 DACL 을 먼저 걸고 내용을 쓴다.
/// `CreateFileW` 는 이미 있는 파일을 열 때 보안 속성을 무시하므로(문서) `SetNamedSecurityInfoW` 로 다시 건다
/// (`SetFileSecurity` 는 문서상 obsolete). 소유자이므로 `WRITE_DAC` 없이도 된다.
pub fn write_private(path: &Path, data: &[u8]) -> Result<(), FileError> {
    let user = sec::current_user().map_err(FileError::Security)?;
    let sid = user.sid_string().map_err(FileError::Security)?;
    let sd = SecurityDescriptor::from_sddl(&sec::private_file_sddl(&sid)).map_err(FileError::Security)?;
    let sa = sd.attributes();
    let wide = HSTRING::from(path.as_os_str());
    // SAFETY: wide 는 NUL 로 끝나는 경로, sa 는 sd 가 살아 있는 동안만 쓴다. 공유 없음(쓰는 동안 다른 핸들 없음).
    let h = unsafe {
        CreateFileW(&wide, GENERIC_WRITE.0, FILE_SHARE_NONE, Some(&sa), CREATE_ALWAYS, FILE_ATTRIBUTE_NORMAL, None)
    }
    .map_err(|e| FileError::Io(win32_of(&e)))?;
    let h = Owned(h);
    let mut present = windows::core::BOOL::default();
    let mut defaulted = windows::core::BOOL::default();
    let mut dacl: *mut ACL = std::ptr::null_mut();
    // SAFETY: sd 는 살아 있는 자기 상대 보안 기술자, 출력 자리는 지역 변수. dacl 은 sd 안을 가리킨다(sd 가 사는 동안만 씀).
    unsafe { GetSecurityDescriptorDacl(sd.raw(), &mut present, &mut dacl, &mut defaulted) }
        .map_err(|e| FileError::Security(win32_of(&e)))?;
    if !present.as_bool() || dacl.is_null() {
        return Err(FileError::Security(0));
    }
    // SAFETY: wide 는 NUL 로 끝나는 경로, dacl 은 위 sd 안의 유효한 ACL.
    let rc = unsafe {
        SetNamedSecurityInfoW(
            &wide,
            SE_FILE_OBJECT,
            DACL_SECURITY_INFORMATION | PROTECTED_DACL_SECURITY_INFORMATION,
            None,
            None,
            Some(dacl.cast_const()),
            None,
        )
    };
    if rc.0 != 0 {
        return Err(FileError::Security(rc.0));
    }
    let mut written = 0u32;
    // SAFETY: h 는 쓰기 권한 핸들, data 는 유효한 버퍼, 동기 쓰기.
    unsafe { WriteFile(h.0, Some(data), Some(&mut written), None) }.map_err(|e| FileError::Io(win32_of(&e)))?;
    if written as usize != data.len() {
        return Err(FileError::Io(0));
    }
    // SAFETY: h 는 유효한 파일 핸들.
    unsafe { FlushFileBuffers(h.0) }.map_err(|e| FileError::Io(win32_of(&e)))?;
    Ok(())
}
