// 보강 대조군 — 허구 입력. ReplaceFileW 는 hookcfg/fileio.rs 에만 허용된다(R4-T5a). 다른 파일의 교체 호출은 실패해야 한다.
use windows::Win32::Storage::FileSystem::{REPLACE_FILE_FLAGS, ReplaceFileW};
use windows::core::{HSTRING, PCWSTR};

pub fn swap_settings(target: &HSTRING, replacement: &HSTRING) {
    let _ = unsafe { ReplaceFileW(target, replacement, PCWSTR::null(), REPLACE_FILE_FLAGS(0), None, None) };
}
