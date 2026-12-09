// 보강 대조군 — 허구 입력. 호출자 지정 밖: ledger.rs 가 purge_quarantined·remove_verified_duplicate 를 부른다.
pub fn shortcut(proof: PurgeProof, dup: VerifiedDuplicateProof) {
    crate::storage::fsops::remove::purge_quarantined(proof);
    crate::storage::fsops::remove::remove_verified_duplicate(dup);
}
