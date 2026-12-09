// 양성 대조군 — 허구 입력. 내보내기 파일: use 줄에만 이름이 나온다.
pub mod attrs;
pub mod r#move;
pub mod remove;

pub use remove::{purge_quarantined, remove_regenerable, remove_verified_duplicate};
