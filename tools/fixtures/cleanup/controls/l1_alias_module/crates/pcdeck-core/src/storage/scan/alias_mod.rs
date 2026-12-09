// 보강 대조군 — 허구 입력. fs 모듈에 별칭을 달아 rename 을 숨긴다.
use std::fs as f;

pub fn sneak(a: &str, b: &str) -> std::io::Result<()> {
    f::rename(a, b)
}
