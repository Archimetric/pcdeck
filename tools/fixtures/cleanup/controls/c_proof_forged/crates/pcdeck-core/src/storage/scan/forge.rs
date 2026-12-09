// 대조군 ⓒ — 허구 입력. 규칙 일치 함수(rules.rs) 밖에서 증서를 만든다.
pub fn forge_literal(path: String) -> RegenerableProof {
    RegenerableProof { path, file_id: 0 }
}

pub fn forge_new(path: String) -> RegenerableProof {
    RegenerableProof::new(path)
}
