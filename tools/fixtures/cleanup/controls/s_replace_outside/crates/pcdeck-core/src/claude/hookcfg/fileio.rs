// 보강 대조군 — 허구 입력. 허용 파일(fileio.rs) 안이라도 교체는 가져오기 1 + 호출 1(2건)까지다. 둘째 호출은 실패해야 한다.
use windows::Win32::Storage::FileSystem::{REPLACE_FILE_FLAGS, ReplaceFileW};
use windows::core::{HSTRING, PCWSTR};

pub fn replace(target: &HSTRING, replacement: &HSTRING) -> bool {
    unsafe { ReplaceFileW(target, replacement, PCWSTR::null(), REPLACE_FILE_FLAGS(0), None, None) }.is_ok()
}

pub fn replace_again(target: &HSTRING, replacement: &HSTRING) -> bool {
    unsafe { ReplaceFileW(target, replacement, PCWSTR::null(), REPLACE_FILE_FLAGS(0), None, None) }.is_ok()
}
