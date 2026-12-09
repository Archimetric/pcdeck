// 허구 고정 입력(R12-T8 음성 대조군) — 앱 크레이트의 도구 대시보드 작업 + 문자열 속 `//` 뒤 코드
fn open_store() {
    let u = "ms-windows-store://pdp/?ProductId=x"; let _ = unsafe { ShellExecuteW(None, None, &u, None, None, 1) };
}
