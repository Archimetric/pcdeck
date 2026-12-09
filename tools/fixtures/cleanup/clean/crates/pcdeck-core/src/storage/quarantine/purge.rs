// 양성 대조군 — 허구 입력. purge_quarantined 의 유일한 호출자.
use crate::storage::fsops::{purge_quarantined, remove::PurgeProof};

pub fn purge(confirmed: bool) {
    if confirmed {
        purge_quarantined(PurgeProof(3));
    }
}
