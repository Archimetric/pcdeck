// 대조군 ⓐ — 허구 입력. cloud/ 에서 표준 라이브러리로 파일을 지운다(허용 위치는 remove.rs 뿐).
pub fn forget(p: &std::path::Path) -> std::io::Result<()> {
    std::fs::remove_file(p)
}
