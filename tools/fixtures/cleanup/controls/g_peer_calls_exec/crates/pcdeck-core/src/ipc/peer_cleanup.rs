// 대조군 ⓖ — 허구 입력. 원격 처리기 자리(ipc/peer*)에서 정리 실행기를 부른다(R5b 대비 — 원격 정리 금지).
use crate::storage::exec::regenerable;

pub fn on_remote_request(id: u64) {
    let _ = (regenerable::run as fn(u64), id);
}
