// 대조군 ⓔ — 허구 입력. 허용 파일(move.rs) 안이라도 덮어쓰기 플래그는 허용 0곳이다.
use windows::Win32::Storage::FileSystem::{MoveFileExW, MOVEFILE_REPLACE_EXISTING};

pub unsafe fn overwrite(from: windows::core::PCWSTR, to: windows::core::PCWSTR) {
    let _ = MoveFileExW(from, to, MOVEFILE_REPLACE_EXISTING);
}
