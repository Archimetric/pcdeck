// 허구 고정 입력(R12-T1b 양성 대조군) — 도구 소스 밖(앱의 자식 프로세스 시작)의 CreateProcessW 는 이 규칙의 범위가 아니다.
fn launch(exe: &str) {
    let ok = unsafe { CreateProcessW(exe, cmd, None, None, false, 0, None, None, &si, &mut pi) };
}
