// 보강 대조군 — 허구 입력. 매크로 본문 안의 지우기.
macro_rules! nuke {
    ($p:expr) => {
        std::fs::remove_dir_all($p)
    };
}

pub fn go(p: &str) -> std::io::Result<()> {
    nuke!(p)
}
