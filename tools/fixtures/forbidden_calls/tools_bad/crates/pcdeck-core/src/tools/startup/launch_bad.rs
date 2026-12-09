// 허구 고정 입력(R12-T1b 음성 대조군) — 도구 소스에 금지 호출이 하나씩 있다. 줄마다 규칙 하나.
fn open_target(path: &str) {
    let _ = unsafe { ShellExecuteW(None, w!("open"), path, None, None, SW_SHOW) };
}

fn elevate(exe: &str) {
    let info = SHELLEXECUTEINFOW { lpVerb: w!("RunAs"), ..Default::default() };
}

fn spawn(cmd: &str) {
    let ok = unsafe { CreateProcessW(None, cmd, None, None, false, 0, None, None, &si, &mut pi) };
}

fn signer(file: &str) -> bool {
    unsafe { WinVerifyTrust(HWND(0), &mut action, &mut data) == 0 }
}

fn target_of(link: &IShellLinkW) {
    unsafe { link.Resolve(HWND(0), 0).ok() };
}

fn sid_of(name: &str) {
    let ok = unsafe { LookupAccountNameW(None, name, sid, &mut n, dom, &mut d, &mut use_) };
}

// R12-T3: 모든 사용자 제거 옵션과 옵션을 받는 제거 겹지정 — 줄마다 규칙 하나
fn remove_everywhere(pm: &PackageManager, name: &HSTRING) {
    let opts = RemovalOptions::RemoveForAllUsers;
    let op = pm.RemovePackageWithOptionsAsync(name, opts);
}

// R12-T2: 예약 작업 — 비활성 작업에 S_OK 인 RunEx·작업 폴더 삭제 — 줄마다 규칙 하나
fn run_and_drop(task: &IRegisteredTask, root: &ITaskFolder) {
    let r = unsafe { task.RunEx(&VARIANT::default(), 0, 0, &BSTR::new()) };
    let d = unsafe { root.DeleteFolder(&BSTR::from("Sub"), 0) };
}
