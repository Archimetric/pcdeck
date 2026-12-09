// 허구 고정 입력(R12-T8 음성 대조군) — 캡처 제외 자리
fn check(file: &str) -> bool {
    unsafe { WinVerifyTrust(HWND(0), &mut action, &mut data) == 0 }
}
