//! 클라우드 작업의 OS 주입점 — 속성 계층([`CloudFs`])과 동기화 앱 실행 여부([`ClientProbe`]).
//!
//! 운영 구현은 R3-T0 의 읽기 접점(`storage::fsops::read` — 열거·`FILE_READ_ATTRIBUTES` + 재분석 지점 자신 열기)을
//! 그대로 쓰고, 속성 쓰기만 [`super::online_only`] 의 유일 함수로 넘긴다(MASTERPLAN-R3 D-9 3번 — 속성 쓰기 허용 위치).
//! 시험은 가짜 계층을 넣어 루트 0·1·사라짐, PINNED, 쓰기 실패, 재측정 크기 변화를 만든다(실제 OneDrive 를 쓰지 않음).

use crate::storage::fsops::FsError;
use crate::storage::fsops::read::{self, HandleInfo, Visit, WalkEvent, WalkSummary};
use std::path::Path;

/// 온라인 전용 작업이 쓰는 파일 시스템 동작.
pub trait CloudFs {
    /// `root` 아래를 걷는다([`read::walk`] 와 같은 약속 — 이름 대리 재분석 지점에는 들어가지 않고, 루트가 이름 대리면
    /// `Refused("root_is_name_surrogate")`).
    fn walk(&self, root: &Path, visit: &mut dyn FnMut(WalkEvent<'_>) -> Visit) -> Result<WalkSummary, FsError>;
    /// 따라가지 않고 속성 읽기 권한으로만 열어 메타데이터(속성·태그·`AllocationSize`)를 읽는다. 데이터는 읽지 않는다.
    fn stat(&self, path: &Path) -> Result<HandleInfo, FsError>;
    /// 파일 속성을 이 값으로 쓴다. 호출자([`super::online_only`])가 설정 가능 비트 + `UNPINNED` 만 넘긴다.
    fn set_attributes(&self, path: &Path, attributes: u32) -> Result<(), FsError>;
}

/// 운영 파일 시스템.
#[derive(Clone, Copy, Debug, Default)]
pub struct WinCloudFs;

impl CloudFs for WinCloudFs {
    fn walk(&self, root: &Path, visit: &mut dyn FnMut(WalkEvent<'_>) -> Visit) -> Result<WalkSummary, FsError> {
        read::walk(root, visit)
    }

    fn stat(&self, path: &Path) -> Result<HandleInfo, FsError> {
        read::stat_no_follow(path)
    }

    fn set_attributes(&self, path: &Path, attributes: u32) -> Result<(), FsError> {
        super::online_only::write_attributes(path, attributes)
    }
}

/// 동기화 앱이 실행 중인가.
pub trait ClientProbe {
    /// 실행 파일 이름(대소문자 무시)의 프로세스가 하나라도 있으면 `true`. 목록을 못 읽으면 `Err`(Win32 번호).
    fn is_running(&self, exe_name: &str) -> Result<bool, i64>;
}

/// 운영: 프로세스 스냅샷(R1 수집기의 Toolhelp 열거 — 읽기 전용).
#[derive(Clone, Copy, Debug, Default)]
pub struct WinClientProbe;

impl ClientProbe for WinClientProbe {
    fn is_running(&self, exe_name: &str) -> Result<bool, i64> {
        let list = crate::collector::processes::enumerate().map_err(|e| e.code)?;
        Ok(list.iter().any(|p| p.exe_name.eq_ignore_ascii_case(exe_name)))
    }
}
