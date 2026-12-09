// 보강 대조군 — 허구 입력. 삭제 클래스 이름으로, 그리고 클래스를 숫자로 숨겨서 SetFileInformationByHandle 을 부른다.
use windows::Win32::Storage::FileSystem::{FileDispositionInfoEx, SetFileInformationByHandle, FILE_INFO_BY_HANDLE_CLASS};

pub unsafe fn by_name(h: windows::Win32::Foundation::HANDLE, info: *const core::ffi::c_void) {
    let _ = SetFileInformationByHandle(h, FileDispositionInfoEx, info, 8);
}

pub unsafe fn by_number(h: windows::Win32::Foundation::HANDLE, info: *const core::ffi::c_void) {
    let _ = SetFileInformationByHandle(h, FILE_INFO_BY_HANDLE_CLASS(21), info, 8);
}
