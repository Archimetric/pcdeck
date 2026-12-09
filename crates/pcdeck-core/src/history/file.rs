//! 쓰다 만 파일을 남기지 않는 저장 (F-11.2 — 03 `[R7 S7]`): 대상과 **같은 폴더**의 임시 파일에 끝까지 쓰고(`flush` + `sync_all`) 닫은
//! 뒤 이름을 대상으로 바꾼다. 같은 볼륨 안의 이름 바꾸기라 대상 이름에는 다 쓴 파일만 나타난다.
//!
//! 이 저장소에서 파일 이동 호출은 허용 위치에서만 쓴다(`tools/check_cleanup_paths.py` ②). **이 파일의 `fs::rename` 1건은 허용 목록에
//! 있다(CTO 결정 2026-11-19, 최대 1건)** — 사용자가 저장 대화상자에서 고른(덮어쓰기는 대화상자가 물어 확인한) 대상으로 우리가 방금 만든 같은
//! 폴더 임시 파일을 옮기는 것뿐이고, `safemode/mod.rs` 의 "설정 임시 파일 교체" 와 같은 모양이다.
//!
//! 임시 파일은 지우지 않는다(삭제 호출 허용 위치 밖 — 개발 규칙 §12). 이름은 대상마다 하나로 고정(`.<대상 이름>.pcdeck-tmp`)이라 실패하면
//! 그 한 파일만 남고, 같은 대상으로 다시 저장하면 그 파일을 비우고 다시 써서 이름을 바꾼다(쌓이지 않는다).

use std::fs::{File, OpenOptions};
use std::io::{self, BufWriter, Write};
use std::path::{Path, PathBuf};

/// 임시 파일 이름 끝.
pub const TEMP_SUFFIX: &str = ".pcdeck-tmp";

/// 대상 옆 임시 파일 경로(대상 이름이 없으면 `None`).
pub fn temp_path(target: &Path) -> Option<PathBuf> {
    let name = target.file_name()?.to_str()?;
    Some(target.with_file_name(format!(".{name}{TEMP_SUFFIX}")))
}

/// `write` 로 임시 파일을 채우고 대상 이름으로 바꾼다. `write` 가 실패하면 대상은 그대로(없던 파일은 생기지 않는다).
pub fn write_replacing(target: &Path, write: impl FnOnce(&mut BufWriter<File>) -> io::Result<()>) -> io::Result<()> {
    let temp = temp_path(target).ok_or_else(|| io::Error::new(io::ErrorKind::InvalidInput, "the target has no file name"))?;
    let file = OpenOptions::new().write(true).create(true).truncate(true).open(&temp)?;
    let mut out = BufWriter::with_capacity(256 * 1024, file);
    write(&mut out)?;
    out.flush()?;
    let file = out.into_inner().map_err(io::IntoInnerError::into_error)?;
    file.sync_all()?;
    drop(file);
    std::fs::rename(&temp, target)
}
