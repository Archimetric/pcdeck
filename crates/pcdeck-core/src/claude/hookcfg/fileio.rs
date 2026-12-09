//! 설정 파일·되돌림 기록의 파일 입출력 — **`hookcfg` 의 유일한 파일 열기·교체 지점**이다(정적 시험
//! `claude_hookcfg.rs::hookcfg_file_io_only_in_fileio` 가 고정: 이 파일 밖의 `hookcfg/*.rs` 에는 열기·목록·교체 호출 0).
//!
//! | 함수 | 하는 일 |
//! |---|---|
//! | [`stat`] | 열지 않고 속성만(없음·폴더·읽기 전용·재분석 지점(심볼릭 링크·정션)) |
//! | [`read_capped`] | 상한 이하면 전부 읽기 |
//! | [`create_new`] | 없는 파일만 새로 만들기(있으면 실패 — 덮어쓰지 않음) |
//! | [`write_temp`] | 같은 폴더 임시 파일을 처음부터 쓰기(있으면 덮어씀 — 우리 고정 이름) + 디스크 반영 |
//! | [`replace`] | `ReplaceFileW` — 임시 파일로 대상 교체(성공하면 임시 이름은 남지 않음) |
//! | [`list_names`] · [`ensure_dir`] | 되돌림 기록 폴더(pcdeck 데이터 폴더 안)의 이름 목록·만들기 |
//!
//! 지우는 호출은 없다(삭제 금지 — 정리 경로 검사기 D-9 ①). 이동·복사 계열(`fs::rename`·`MoveFile*`·`CopyFile*`)도 없다.
//!
//! ## `ReplaceFileW` 공식 문서 대조(learn.microsoft.com sdk-api `nf-winbase-replacefilew`, 2026-11-12)
//! - 대상은 `GENERIC_READ|DELETE|SYNCHRONIZE`, 공유 `READ|WRITE|DELETE` 로 열린다 → 다른 프로그램이 공유 없이 열고 있으면 실패.
//! - 대상의 생성 시각·짧은 이름·객체 ID·**DACL**·암호화·압축·명명 스트림을 보존한다. 결과 파일의 파일 ID 는 교체 파일의 것.
//! - `REPLACEFILE_WRITE_THROUGH`(0x1) = "This value is not supported" → 쓰지 않는다. 대신 임시 파일을 `FlushFileBuffers` 한 뒤 교체.
//! - 백업 이름(`lpBackupFileName`) = NULL — 원본 사본을 남기지 않는다(C-2). 그 대가로 실패 코드별 상태가 아래처럼 된다:
//!   - 1175 `ERROR_UNABLE_TO_REMOVE_REPLACED`: 두 파일 모두 원래 이름 그대로(무변경)
//!   - 1176 `ERROR_UNABLE_TO_MOVE_REPLACEMENT`: 백업 이름이 없으면 **대상이 사라지고** 교체 파일은 임시 이름 그대로
//!   - 1177 `ERROR_UNABLE_TO_MOVE_REPLACEMENT_2`: 대상은 **다른 이름으로** 남고 교체 파일은 임시 이름 그대로
//!   - 그 밖: 두 파일 모두 원래 이름 그대로
//!   → 서비스는 실패하면 다시 읽어 확인하고, 대상이 없으면 메모리의 원본 바이트로 [`create_new`] 해 즉시 복구한다.
//! - 문서에 "원자적" 이라는 보장 문구는 없다(미대조 가정 H-W1 — 같은 볼륨 이름 바꾸기 묶음으로 동작한다고 본다).

use std::io::Write;
use std::os::windows::fs::MetadataExt;
use std::path::Path;
use windows::Win32::Storage::FileSystem::{REPLACE_FILE_FLAGS, ReplaceFileW};
use windows::core::{HSTRING, PCWSTR};

const FILE_ATTRIBUTE_READONLY: u32 = 0x1;
const FILE_ATTRIBUTE_DIRECTORY: u32 = 0x10;
const FILE_ATTRIBUTE_REPARSE_POINT: u32 = 0x400;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum IoFail {
    Missing,
    TooLarge,
    /// 이미 있음(`create_new`)
    Exists,
    /// Win32 오류 코드(0 = 알 수 없음·덜 씀)
    Os(u32),
}

fn os(e: &std::io::Error) -> IoFail {
    match e.kind() {
        std::io::ErrorKind::NotFound => IoFail::Missing,
        std::io::ErrorKind::AlreadyExists => IoFail::Exists,
        _ => IoFail::Os(e.raw_os_error().map_or(0, |c| c as u32)),
    }
}

/// 열지 않고 본 속성.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Stat {
    pub len: u64,
    pub readonly: bool,
    pub directory: bool,
    /// 심볼릭 링크·정션 등(따라가지 않고 본 값)
    pub reparse: bool,
}

/// 링크를 따라가지 않고 속성만 본다. 없으면 `Ok(None)`.
pub fn stat(path: &Path) -> Result<Option<Stat>, IoFail> {
    match std::fs::symlink_metadata(path) {
        Ok(m) => {
            let a = m.file_attributes();
            Ok(Some(Stat {
                len: m.len(),
                readonly: a & FILE_ATTRIBUTE_READONLY != 0,
                directory: a & FILE_ATTRIBUTE_DIRECTORY != 0,
                reparse: a & FILE_ATTRIBUTE_REPARSE_POINT != 0 || m.file_type().is_symlink(),
            }))
        }
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(None),
        Err(e) => Err(os(&e)),
    }
}

/// `max` 바이트 이하면 전부 읽는다.
pub fn read_capped(path: &Path, max: u64) -> Result<Vec<u8>, IoFail> {
    use std::io::Read;
    let f = std::fs::File::open(path).map_err(|e| os(&e))?;
    let len = f.metadata().map_err(|e| os(&e))?.len();
    if len > max {
        return Err(IoFail::TooLarge);
    }
    let mut out = Vec::with_capacity(len as usize);
    f.take(max + 1).read_to_end(&mut out).map_err(|e| os(&e))?;
    if out.len() as u64 > max {
        return Err(IoFail::TooLarge);
    }
    Ok(out)
}

fn write_all_flush(f: &mut std::fs::File, data: &[u8]) -> Result<(), IoFail> {
    f.write_all(data).map_err(|e| os(&e))?;
    f.sync_all().map_err(|e| os(&e))
}

/// 없는 파일만 새로 만든다(있으면 [`IoFail::Exists`]).
pub fn create_new(path: &Path, data: &[u8]) -> Result<(), IoFail> {
    let mut f = std::fs::OpenOptions::new().write(true).create_new(true).open(path).map_err(|e| os(&e))?;
    write_all_flush(&mut f, data)
}

/// 임시 파일을 처음부터 쓴다(있으면 내용을 비우고 덮어씀 — 우리 고정 이름만 넘어온다).
pub fn write_temp(path: &Path, data: &[u8]) -> Result<(), IoFail> {
    let mut f = std::fs::OpenOptions::new().write(true).create(true).truncate(true).open(path).map_err(|e| os(&e))?;
    write_all_flush(&mut f, data)
}

/// `target` 을 `replacement` 로 교체한다(백업 없음, 플래그 0). 실패 = Win32 오류 코드.
pub fn replace(target: &Path, replacement: &Path) -> Result<(), u32> {
    let t = HSTRING::from(target.as_os_str());
    let r = HSTRING::from(replacement.as_os_str());
    // SAFETY: t·r 은 NUL 로 끝나는 경로 문자열이고 호출 동안 살아 있다. 백업 이름 NULL, 예약 인자 None(문서: reserved).
    unsafe { ReplaceFileW(&t, &r, PCWSTR::null(), REPLACE_FILE_FLAGS(0), None, None) }
        .map_err(|e| (e.code().0 as u32) & 0xFFFF)
}

/// 폴더가 없으면 만든다(pcdeck 데이터 폴더 아래 되돌림 기록 폴더만 — Claude 홈에는 폴더를 만들지 않는다).
pub fn ensure_dir(dir: &Path) -> Result<(), IoFail> {
    std::fs::create_dir_all(dir).map_err(|e| os(&e))
}

/// 폴더 안 파일 이름 목록(없으면 빈 목록).
pub fn list_names(dir: &Path) -> Result<Vec<String>, IoFail> {
    let rd = match std::fs::read_dir(dir) {
        Ok(rd) => rd,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(Vec::new()),
        Err(e) => return Err(os(&e)),
    };
    let mut out = Vec::new();
    for e in rd {
        let e = e.map_err(|e| os(&e))?;
        if let Some(n) = e.file_name().to_str() {
            out.push(n.to_owned());
        }
    }
    Ok(out)
}
