// 보강 대조군 — 허구 입력. 이름을 문자열 리터럴로 GetProcAddress 에 넘겨 가져오기 표를 피한다.
pub unsafe fn resolve(module: windows::Win32::Foundation::HMODULE) {
    let _f = windows::Win32::System::LibraryLoader::GetProcAddress(module, windows::core::s!("DeleteFileW"));
}
