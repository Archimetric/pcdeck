//! 열거 계층 — 엔진은 OS 를 직접 부르지 않고 이 트레이트를 거친다. 운영은 [`OsLister`](= `fsops::read`), 시험은 가짜
//! 열거 계층(심볼릭 링크를 만들 권한이 없는 PC 에서 태그 판정을 시험하려고 — MASTERPLAN-R3 T1 행 "가짜 열거 계층").
//!
//! 세 함수 모두 **읽기 전용**이다. 파일 내용을 열지 않는다(D-3).

use crate::storage::fsops::FsError;
use crate::storage::fsops::read::{self, DirEntry};
use std::ops::ControlFlow;
use std::path::Path;

pub trait Lister {
    /// `dir` 바로 아래 항목을 `out` 에 더한다(`.`·`..` 제외, 정렬 없음). 호출자는 `dir` 가 이름 대리 재분석 지점이 아님을
    /// 먼저 확인한다(엔진은 그런 폴더를 쌓지 않는다).
    fn list(&self, dir: &Path, out: &mut Vec<DirEntry>) -> Result<(), FsError>;

    /// 파일 하나의 로컬 차지 바이트(`fsops::read::local_size` 규칙 — 자리표시자는 압축 크기, `RECALL_ON_OPEN` 은 0).
    /// 크기를 알아내지 못하면 0(모르는 값을 더하지 않는다).
    fn local_size(&self, path: &Path, entry: &DirEntry) -> u64;

    /// 경로가 있는가 — 따라가지 않고 속성 읽기 권한만으로 열어 본다(`.git` 표지 확인용).
    fn exists_no_follow(&self, path: &Path) -> bool;
}

/// 실제 파일 시스템.
pub struct OsLister;

impl Lister for OsLister {
    fn list(&self, dir: &Path, out: &mut Vec<DirEntry>) -> Result<(), FsError> {
        read::list_dir(dir, &mut |e| {
            out.push(e);
            ControlFlow::Continue(())
        })
        .map(|_| ())
    }

    fn local_size(&self, path: &Path, entry: &DirEntry) -> u64 {
        read::local_size(path, entry).unwrap_or(0)
    }

    fn exists_no_follow(&self, path: &Path) -> bool {
        read::stat_no_follow(path).is_ok()
    }
}
