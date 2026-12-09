// 음성 대조군 - check_forbidden_calls.py 가 아래 줄을 전부 잡아야 한다.
// 컴파일되지 않는 가짜 파일이다(cargo workspace 밖, tools/fixtures/).
fn fake() {
    TerminateProcess(handle, 1);
    NtTerminateProcess(handle, 1);
    TerminateJobObject(job, 1);
    run("taskkill /PID 4242");
    run("Stop-Process -Id 4242");
    child.kill();
    NtSetSystemInformation(80, ptr, 4);
    SetSystemFileCacheSize(usize::MAX, usize::MAX, 0);
    K32EmptyWorkingSet(handle);
    SetProcessWorkingSetSizeEx(handle, usize::MAX, usize::MAX, 0);
    ExitWindowsEx(EWX_REBOOT | EWX_FORCE, 0);
    InitiateSystemShutdownExW(None, None, 0, true, true, 0);
    InitiateShutdownW(None, None, 0, SHUTDOWN_FORCE_OTHERS, 0);
}
