// 보강 대조군 — 허구 입력. 규칙 일치 함수 밖에서 증서 타입에 impl 을 얹고 튜플 형태로 만든다.
impl RegenerableProof {
    pub fn forged() -> Self {
        Self { path: String::new(), file_id: 0 }
    }
}

pub fn tuple_form() -> PurgeProof {
    PurgeProof(7)
}
