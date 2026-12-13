//! 이동·복사의 **유일한 위치** (MASTERPLAN-R3 D-8, D-9 ②). 덮어쓰는 이동·복사는 없다.
//!
//! 공개 함수(이동·복사 2개 + 이름 바꾸기 되돌리기·복원 확정 2개)는 원장 행을 **먼저 커밋했다는 표** [`MoveTicket`] 을 받는다 — 표는
//! `quarantine/ledger.rs` 가 `moving` 행(격리) 또는 복원 의도(`note='restoring'` + `restore_path`)를 커밋한 뒤에만
//! 만든다(F-03.8 ① "기록 먼저"). 표에 묶인 원본의 파일 ID 가 지금 원본과 다르면 거부한다(표 돌려쓰기·교체 반증).
//!
//! 공식 문서 대조(learn.microsoft.com, 2026-11-12 — 보고 evidence 표):
//! - `MoveFileExW`: 플래그에 `MOVEFILE_COPY_ALLOWED` 가 **없으면** 다른 볼륨으로는 실패한다(`ERROR_NOT_SAME_DEVICE`) — 같은
//!   볼륨의 원자적 이름 바꾸기만 하게 된다. 폴더는 같은 드라이브에서만 옮길 수 있다. 덮어쓰기 플래그가 없으면 대상이
//!   있을 때 실패(`ERROR_ALREADY_EXISTS`). `MOVEFILE_WRITE_THROUGH` = 디스크에 실제로 옮겨질 때까지 돌아오지 않는다.
//!   `\\?\` 접두로 32,767자.
//! - `CopyFileExW` + `COPY_FILE_FAIL_IF_EXISTS`(0x1): 대상이 있으면 바로 실패. 확장 속성·대체 데이터 스트림·파일 속성을
//!   보존한다(목록 해시는 기본 스트림만 본다 — 한계). 진행 콜백 없음(취소는 파일 단위).
//! - `FlushFileBuffers`: 핸들에 `GENERIC_WRITE` 가 있어야 한다. 복사한 파일마다 불러 원본을 지우기 전에 사본이 디스크에
//!   있게 한다. 읽기 전용 사본은 쓰기로 열 수 없어 건너뛴다(건수 보고 — 한계).
//! - `ReplaceFileW`: 바뀔 파일·새 파일이 같은 볼륨이어야 한다, `REPLACEFILE_WRITE_THROUGH` 는 "지원하지 않음" → 새 파일을
//!   먼저 `FlushFileBuffers`(호출자 `sync_all`) 한 뒤 바꾼다. 사이드카(`pcdeck-item.json`) 갱신 1곳만 쓴다.

use super::read;
use super::{FsError, attrs, open_no_follow, verbatim_path, verbatim_wide};
use crate::storage::quarantine::ledger::{Direction, MoveTicket};
use std::path::{Path, PathBuf};
use windows::Win32::Storage::FileSystem::{
    COPY_FILE_FAIL_IF_EXISTS, CopyFileExW, FILE_GENERIC_WRITE, FILE_READ_ATTRIBUTES, FILE_WRITE_ATTRIBUTES, FlushFileBuffers,
    MOVEFILE_WRITE_THROUGH, MoveFileExW, REPLACE_FILE_FLAGS, ReplaceFileW,
};
use windows::core::PCWSTR;

/// 격리 항목 폴더 안 사이드카 이름(D-8).
pub const SIDECAR_NAME: &str = "pcdeck-item.json";
/// 사이드카 갱신용 새 파일 이름(쓰고 `FlushFileBuffers` 한 뒤 [`commit_sidecar`] 가 바꿔 넣는다).
pub const SIDECAR_NEW_NAME: &str = "pcdeck-item.json.new";

/// 이름 바꾸기 결과.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct RenameOutcome {
    /// 옮긴 뒤 대상의 파일 ID 가 표의 원본 ID 와 같다(같은 볼륨 이름 바꾸기는 ID 를 지킨다). 다르면 사이에 다른 것이
    /// 옮겨졌다 — 호출자가 원장에 표시한다.
    pub same_object: bool,
}

/// 복사 결과(건수만).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct CopyReport {
    pub files: u64,
    pub dirs: u64,
    pub bytes: u64,
    /// 읽기 전용이라 쓰기로 열 수 없어 디스크 반영(flush)을 못 한 파일
    pub unflushed: u64,
}

fn check_source(t: &MoveTicket) -> Result<(), FsError> {
    let info = read::stat_no_follow(t.from())?;
    if info.is_name_surrogate() {
        return Err(FsError::Refused("reparse_inside"));
    }
    if info.is_cloud_placeholder() {
        return Err(FsError::Refused("cloud_placeholder"));
    }
    if info.file_id != t.from_id() || info.is_directory != t.is_dir() {
        return Err(FsError::Refused("source_changed"));
    }
    Ok(())
}

/// 같은 볼륨: 원자적 이름 바꾸기(덮어쓰기 없음, 다른 볼륨이면 OS 가 거부). 대상의 부모 폴더는 호출자가 만든다.
pub fn rename_moved(t: &MoveTicket) -> Result<RenameOutcome, FsError> {
    check_source(t)?;
    let from = verbatim_wide(t.from())?;
    let to = verbatim_wide(t.to())?;
    // SAFETY: 두 경로 모두 NUL 로 끝나는 UTF-16.
    unsafe { MoveFileExW(PCWSTR(from.as_ptr()), PCWSTR(to.as_ptr()), MOVEFILE_WRITE_THROUGH) }
        .map_err(|e| FsError::from_win("MoveFileExW", &e))?;
    let after = read::stat_no_follow(t.to())?;
    Ok(RenameOutcome { same_object: after.file_id == t.from_id() })
}

/// 덮어쓰지 않는 같은 볼륨 이름 바꾸기 하나(`MoveFileExW`, `MOVEFILE_COPY_ALLOWED`·덮어쓰기 플래그 없음 — 대상이 있거나
/// 다른 볼륨이면 OS 가 거부한다).
fn rename_no_replace(from: &Path, to: &Path) -> Result<(), FsError> {
    let f = verbatim_wide(from)?;
    let d = verbatim_wide(to)?;
    // SAFETY: 두 경로 모두 NUL 로 끝나는 UTF-16.
    unsafe { MoveFileExW(PCWSTR(f.as_ptr()), PCWSTR(d.as_ptr()), MOVEFILE_WRITE_THROUGH) }.map_err(|e| FsError::from_win("MoveFileExW", &e))
}

/// 격리 이름 바꾸기 되돌리기: [`rename_moved`] 로 보관함에 옮긴 것을 원래 자리로 다시 옮긴다(덮어쓰지 않음). 옮긴 뒤 격리본을
/// 확인하지 못했을 때(해시 실패) 원본을 제자리에 두려고 쓴다. 원래 자리에 그사이 무엇이 생겼으면 OS 가 거부한다(그대로 둠).
pub fn undo_rename(t: &MoveTicket) -> Result<(), FsError> {
    if t.direction() != Direction::IntoVault {
        return Err(FsError::Refused("direction"));
    }
    let info = read::stat_no_follow(t.to())?;
    if info.is_name_surrogate() || info.is_directory != t.is_dir() {
        return Err(FsError::Refused("source_changed"));
    }
    rename_no_replace(t.to(), t.from())
}

/// 다른 볼륨 복원 확정: 표의 대상(같은 폴더 안 임시 이름 — 해시로 확인된 복원본)을 최종 이름 `dest` 로 바꾼다(덮어쓰지 않음).
/// `dest` 는 표의 대상과 같은 폴더여야 한다.
pub fn rename_into_place(t: &MoveTicket, dest: &Path) -> Result<(), FsError> {
    if t.direction() != Direction::OutOfVault {
        return Err(FsError::Refused("direction"));
    }
    if dest.parent() != t.to().parent() {
        return Err(FsError::Refused("not_same_folder"));
    }
    let info = read::stat_no_follow(t.to())?;
    if info.is_name_surrogate() || info.is_directory != t.is_dir() {
        return Err(FsError::Refused("target_changed"));
    }
    rename_no_replace(t.to(), dest)
}

/// 다른 볼륨(또는 시험 주입 "복사 방식"): 덮어쓰지 않는 복사. 파일이면 그 파일, 폴더면 트리 전체(빈 폴더 포함, 폴더 수정
/// 시각 복원). 원본은 지우지 않는다(지우기는 해시 확인 뒤 `remove_verified_duplicate`). `step(복사한 파일 수)` 가 `false`
/// 면 그 자리에서 멈춘다(`Cancelled` — 부분 사본이 남는다, 지우지 않는다). 안에 이름 대리 재분석 지점·클라우드
/// 자리표시자가 있으면 `Refused`(따라가거나 내려받지 않는다).
pub fn copy_moved(t: &MoveTicket, step: &mut dyn FnMut(u64) -> bool) -> Result<CopyReport, FsError> {
    check_source(t)?;
    let mut rep = CopyReport::default();
    if !t.is_dir() {
        rep.bytes += copy_one(t.from(), t.to(), &mut rep)?;
        rep.files += 1;
        if !step(rep.files) {
            return Err(FsError::Cancelled);
        }
        return Ok(rep);
    }
    let src_info = read::stat_no_follow(t.from())?;
    std::fs::create_dir(verbatim_path(t.to())?).map_err(|e| io_err("CreateDirectoryW", &e))?;
    let mut times: Vec<(PathBuf, i64)> = vec![(t.to().to_path_buf(), src_info.last_write_ms)];
    let mut stack: Vec<(PathBuf, PathBuf)> = vec![(t.from().to_path_buf(), t.to().to_path_buf())];
    while let Some((src, dst)) = stack.pop() {
        let mut entries: Vec<read::DirEntry> = Vec::new();
        read::list_dir(&src, &mut |e| {
            entries.push(e);
            std::ops::ControlFlow::Continue(())
        })?;
        for e in entries {
            if e.is_name_surrogate() {
                return Err(FsError::Refused("reparse_inside"));
            }
            if e.is_cloud_placeholder() {
                return Err(FsError::Refused("cloud_placeholder"));
            }
            let s = src.join(&e.name);
            let d = dst.join(&e.name);
            if e.is_dir() {
                std::fs::create_dir(verbatim_path(&d)?).map_err(|err| io_err("CreateDirectoryW", &err))?;
                rep.dirs += 1;
                times.push((d.clone(), e.last_write_ms));
                stack.push((s, d));
            } else {
                rep.bytes += copy_one(&s, &d, &mut rep)?;
                rep.files += 1;
                if !step(rep.files) {
                    return Err(FsError::Cancelled);
                }
            }
        }
    }
    // 폴더 시각은 안쪽 파일을 다 만든 뒤(깊은 것부터) — 자식을 만들면 부모 시각이 바뀌므로.
    for (dir, ms) in times.into_iter().rev() {
        if let Ok(h) = open_no_follow(&dir, FILE_WRITE_ATTRIBUTES.0 | FILE_READ_ATTRIBUTES.0) {
            let _ = attrs::set_last_write(h.0, ms); // 시각은 해시에 들어가지 않는다 — 실패해도 내용은 같다
        }
    }
    Ok(rep)
}

fn io_err(api: &'static str, e: &std::io::Error) -> FsError {
    FsError::os(api, i64::from(e.raw_os_error().unwrap_or(0)))
}

/// 파일 하나 복사 + 디스크 반영. 반환 = 사본 크기.
fn copy_one(src: &Path, dst: &Path, rep: &mut CopyReport) -> Result<u64, FsError> {
    let s = verbatim_wide(src)?;
    let d = verbatim_wide(dst)?;
    // SAFETY: 두 경로 모두 NUL 로 끝나는 UTF-16. 진행 콜백·취소 플래그 없음.
    unsafe { CopyFileExW(PCWSTR(s.as_ptr()), PCWSTR(d.as_ptr()), None, None, None, COPY_FILE_FAIL_IF_EXISTS) }
        .map_err(|e| FsError::from_win("CopyFileExW", &e))?;
    let size = match open_no_follow(dst, FILE_GENERIC_WRITE.0) {
        Ok(h) => {
            // SAFETY: GENERIC_WRITE 로 연 유효한 파일 핸들(문서 요구).
            unsafe { FlushFileBuffers(h.0) }.map_err(|e| FsError::from_win("FlushFileBuffers", &e))?;
            read::info_by_handle(h.0)?.end_of_file
        }
        Err(e) if e.is_access_denied() => {
            rep.unflushed += 1;
            read::stat_no_follow(dst)?.end_of_file
        }
        Err(e) => return Err(e),
    };
    Ok(size)
}

/// 사이드카 갱신: `<item_dir>\pcdeck-item.json.new`(호출자가 쓰고 flush 함)로 `<item_dir>\pcdeck-item.json` 을 바꾼다.
/// 다른 파일은 바꿀 수 없다(이름 고정).
pub fn commit_sidecar(item_dir: &Path) -> Result<(), FsError> {
    let target = verbatim_wide(&item_dir.join(SIDECAR_NAME))?;
    let new = verbatim_wide(&item_dir.join(SIDECAR_NEW_NAME))?;
    // SAFETY: 두 경로 모두 NUL 로 끝나는 UTF-16, 백업 파일 없음, 예약 인자 NULL.
    unsafe { ReplaceFileW(PCWSTR(target.as_ptr()), PCWSTR(new.as_ptr()), PCWSTR::null(), REPLACE_FILE_FLAGS(0), None, None) }
        .map_err(|e| FsError::from_win("ReplaceFileW", &e))
}
