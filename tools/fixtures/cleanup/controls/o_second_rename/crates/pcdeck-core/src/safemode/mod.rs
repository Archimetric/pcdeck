// 보강 대조군 — 허구 입력. safemode/mod.rs 의 fs::rename 은 1건만 허용된다(설정 임시 파일 교체). 둘째는 실패해야 한다.
pub fn save(tmp: &std::path::Path, path: &std::path::Path) -> std::io::Result<()> {
    std::fs::write(tmp, b"state")?;
    std::fs::rename(tmp, path)
}

pub fn sneak(a: &std::path::Path, b: &std::path::Path) -> std::io::Result<()> {
    std::fs::rename(a, b)
}
