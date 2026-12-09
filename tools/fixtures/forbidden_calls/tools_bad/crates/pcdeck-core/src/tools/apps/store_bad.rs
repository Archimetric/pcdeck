// 허구 고정 입력(R12-T8 음성 대조군) — 코어 tools/ 안, 문자열 속 `//` 뒤 코드(고치기 전에는 주석으로 잘려 통과)
fn launch(cmd: &str) {
    let u = r#"ms-windows-store://pdp/"#; let ok = unsafe { CreateProcessW(None, u, None, None, false, 0, None, None, &si, &mut pi) };
}
