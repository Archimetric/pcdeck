// 허구 고정 입력(R12-T1b 음성 대조군) — tools/ 바로 아래 파일과 경로 이름 꼴(IShellLinkW::Resolve)도 걸린다.
fn resolve(link: &IShellLinkW) {
    let r = IShellLinkW::Resolve(link, HWND(0), 0);
}
