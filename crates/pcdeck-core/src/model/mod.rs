//! 수집기·화면·DB 가 함께 쓰는 값 타입.

pub mod capability;
pub mod overview;
pub mod sample;

pub use capability::{CapabilityStatus, ProbeResult};
pub use overview::{BYTES_PER_GB, BarView, CAUTION_RATIO, DANGER_RATIO, GaugeLevel, Overview, RedrawGate};
pub use sample::{
    AppSelfSample, OTHERS_EXE, ProcessGroup, ProcessSnapshot, ResourceSample, SNAPSHOT_DB_TOP, UNREADABLE_EXE,
    commit_ratio,
};
