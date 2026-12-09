// 보강 대조군 — 허구 입력. 나머지 삭제 계열 이름 전부(D-9 ① 목록): 재부팅 삭제·닫을 때 삭제·셸 파일 작업·NT 삭제.
use windows::Win32::Storage::FileSystem::{FILE_FLAG_DELETE_ON_CLOSE, MOVEFILE_DELAY_UNTIL_REBOOT, RemoveDirectoryW};
use windows::Win32::UI::Shell::{IFileOperation, SHFileOperationW};

extern "system" {
    fn NtDeleteFile(attrs: *const core::ffi::c_void) -> i32;
}

pub fn names() {
    let _ = (FILE_FLAG_DELETE_ON_CLOSE, MOVEFILE_DELAY_UNTIL_REBOOT, RemoveDirectoryW, SHFileOperationW);
    let _: Option<IFileOperation> = None;
    let _ = NtDeleteFile;
}
