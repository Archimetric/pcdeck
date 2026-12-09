// 양성 대조군 — 허구 입력. 이동·복사 유일 위치. 덮어쓰기 플래그는 없다.
use std::fs::{copy, rename};
use windows::Win32::Storage::FileSystem::{CopyFileExW, MoveFileExW, MoveFileWithProgressW, FileRenameInfoEx, SetFileInformationByHandle};

pub fn same_volume(a: &std::path::Path, b: &std::path::Path) -> std::io::Result<()> {
    rename(a, b)
}

pub fn cross_volume(a: &std::path::Path, b: &std::path::Path) -> std::io::Result<u64> {
    copy(a, b)
}

pub fn win(_: ()) {
    let _ = (CopyFileExW, MoveFileExW, MoveFileWithProgressW, FileRenameInfoEx, SetFileInformationByHandle);
}
