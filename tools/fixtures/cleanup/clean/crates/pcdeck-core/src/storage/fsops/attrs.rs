// 양성 대조군 — 허구 입력. 속성 쓰기 위치 1(읽기 전용 해제).
use windows::Win32::Storage::FileSystem::{SetFileAttributesW, SetFileInformationByHandle};

pub fn clear_readonly(_: ()) {
    let _ = (SetFileAttributesW, SetFileInformationByHandle);
}
