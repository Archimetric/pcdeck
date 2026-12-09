// 허구 고정 입력(R12-T8 음성 대조군, 구현 검토 R12I-L3) — 코어 tools/ 밖이지만 R12 가 OS 를 부르는 자리(휴지통 실행기)
fn empty_bin(root: &str) {
    let _ = unsafe { ShellExecuteW(None, None, root, None, None, SW_SHOW) };
}
