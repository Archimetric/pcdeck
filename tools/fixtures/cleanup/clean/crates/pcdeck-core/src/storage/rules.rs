// 양성 대조군 — 허구 입력. 증서 생성은 규칙 일치 함수에서만.
use crate::storage::fsops::remove::RegenerableProof;

pub fn match_rule(path: String, file_id: u64) -> Option<RegenerableProof> {
    Some(RegenerableProof { path, file_id })
}
