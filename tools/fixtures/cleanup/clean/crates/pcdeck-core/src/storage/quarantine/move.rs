// 양성 대조군 — 허구 입력. remove_verified_duplicate 호출자 1/2 — 해시 일치 확인 뒤 증서를 만든다.
use crate::storage::fsops::{remove::VerifiedDuplicateProof, remove_verified_duplicate};

pub fn finish(hash_equal: bool) {
    if hash_equal {
        remove_verified_duplicate(VerifiedDuplicateProof(1));
    }
}
