// 허구 고정 입력(R12-T8 양성 대조군) — 도구 범위 밖 앱 파일(업데이트 재시작)은 도구 규칙의 대상이 아니다
fn restart(cmd: &str) {
    let ok = unsafe { CreateProcessW(app, cmd, None, None, false, 0, None, None, &si, &mut pi) };
}
