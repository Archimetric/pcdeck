// 대조군 ⓓ — 허구 입력. windows 크레이트 경로를 통째로 써서 호출한다(use 줄 없이).
pub fn nuke(wide: &[u16]) {
    unsafe {
        let _ = windows::Win32::Storage::FileSystem::DeleteFileW(windows::core::PCWSTR(wide.as_ptr()));
    }
}
