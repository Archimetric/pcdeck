// 양성 대조군 — 허구 입력. 설정 임시 파일 교체 1곳(기존 허용).
pub fn save(tmp: &std::path::Path, path: &std::path::Path) -> std::io::Result<()> {
    std::fs::write(tmp, b"state")?;
    std::fs::rename(tmp, path)
}
