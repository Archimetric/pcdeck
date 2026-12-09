// 보강 대조군 — 허구 입력. 허용 밖 이동·복사 세 가지.
use windows::Win32::Storage::FileSystem::{CopyFileExW, MoveFileExW};

pub fn relocate(a: &std::path::Path, b: &std::path::Path) -> std::io::Result<u64> {
    std::fs::copy(a, b)
}

pub unsafe fn win_move(a: windows::core::PCWSTR, b: windows::core::PCWSTR) {
    let _ = MoveFileExW(a, b, Default::default());
    let _ = CopyFileExW(a, b, None, None, None, Default::default());
}
