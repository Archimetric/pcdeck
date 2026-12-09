// 양성 대조군 — 허구 입력. remove_regenerable 의 유일한 호출자.
use crate::storage::fsops::{remove_regenerable, remove::RegenerableProof};

pub fn run(proof: RegenerableProof) {
    remove_regenerable(proof);
}
