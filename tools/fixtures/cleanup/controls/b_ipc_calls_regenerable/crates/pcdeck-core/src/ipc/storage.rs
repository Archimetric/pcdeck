// 대조군 ⓑ — 허구 입력. ipc/ 에서 remove_regenerable 을 직접 부른다(호출자는 storage/exec/regenerable.rs 뿐).
use crate::storage::fsops::remove_regenerable;

pub fn handle(proof: crate::storage::rules::RegenerableProof) {
    remove_regenerable(proof);
}
