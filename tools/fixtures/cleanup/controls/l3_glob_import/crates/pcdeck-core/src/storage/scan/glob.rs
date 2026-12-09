// 보강 대조군 — 허구 입력. 글롭 import 뒤 맨 이름 copy 호출.
use std::fs::*;

pub fn sneak(a: &str, b: &str) -> std::io::Result<u64> {
    copy(a, b)
}
