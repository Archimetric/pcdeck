// 보강 대조군 — 허구 입력. remove_file 에 별칭을 달아 호출한다.
use std::fs::remove_file as rm;

pub fn sneak(p: &str) -> std::io::Result<()> {
    rm(p)
}
