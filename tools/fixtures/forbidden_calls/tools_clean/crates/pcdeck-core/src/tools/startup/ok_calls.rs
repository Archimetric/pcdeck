//! 허구 고정 입력(R12-T1b 양성 대조군) — 도구 소스의 주석은 보지 않는다: ShellExecute 를 쓰지 않는다, runas 없음,
//! CreateProcess 와 같은 접두 후보를 계산할 뿐, WinVerifyTrust 대신 버전 정보, IShellLinkW::Resolve 를 부르지 않는다,
//! LookupAccountNameW 는 쓰지 않는다.

fn resolve_program(expanded: &str) -> Option<String> {
    // 비슷한 이름은 통과(소문자 함수 이름·다른 낱말)
    let runasync = 1; // 단어 경계 — runas 가 아니다
    let shell_execute_like = 2;
    let create_process_prefixes = 3;
    None
}

// R12-T3 양성: 주석 안 RemoveForAllUsers·RemovePackageWithOptionsAsync 는 보지 않는다, 비슷한 이름은 통과
fn remove_current_user(pm: &PackageManager, name: &HSTRING) {
    let remove_for_all_users_flag = false;
    let RemoveForAllUsersCount = 0;
    let op = pm.RemovePackageAsync(name);
}

// R12-T2 양성: 주석 안 RunEx·DeleteFolder 는 보지 않는다, 비슷한 이름은 통과
fn run_current(task: &IRegisteredTask) {
    let run_ex_like = 1;
    let RunExtra = 2;
    let DeleteFolderCount = 0;
    let r = unsafe { task.Run(&VARIANT::default()) };
}

fn open_folder(path: &str) {
    let _ = unsafe { SHOpenFolderAndSelectItems(pidl, None, 0) };
}
