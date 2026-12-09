// 양성 대조군 — 허구 입력. 클라우드 속성 쓰기 위치.
use windows::Win32::Storage::FileSystem::SetFileAttributesW;

pub fn apply(_: ()) {
    let _ = SetFileAttributesW;
}
