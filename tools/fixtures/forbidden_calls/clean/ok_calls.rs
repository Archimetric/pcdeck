// 양성 대조군 - 비슷하지만 금지가 아닌 이름. check_forbidden_calls.py 가 통과해야 한다.
fn fine() {
    PostMessageW(hwnd, WM_CLOSE, 0, 0); // 정상 종료 요청 (F-02.5)
    GetProcessMemoryInfo(handle, &mut counters, size);
    let killed = "skill"; // 낱말 일부
    QueryWorkingSet(handle, buf, len);
    ExitProcess_is_not_listed();
}
