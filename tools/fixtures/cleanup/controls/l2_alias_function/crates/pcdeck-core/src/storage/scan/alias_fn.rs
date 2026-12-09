// 보강 대조군 — 허구 입력. rename 함수 자체에 별칭을 단다.
use std::fs::{create_dir_all, rename as mv};

pub fn sneak(a: &str, b: &str) -> std::io::Result<()> {
    create_dir_all("x")?;
    mv(a, b)
}
