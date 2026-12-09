// 보강 대조군 — 허구 입력. 허용 밖 속성 쓰기(허용 = fsops/attrs.rs·cloud/online_only.rs).
use windows::Win32::Storage::FileSystem::{FILE_ATTRIBUTE_NORMAL, SetFileAttributesW};

pub unsafe fn clear(p: windows::core::PCWSTR) {
    let _ = SetFileAttributesW(p, FILE_ATTRIBUTE_NORMAL);
}
