//! 일괄 최적화 공용 (R2c-T2) — 수동 전용 문지기, 내장 모드, 지금 메모리.

use super::super::optimize::MemoryNow;
use super::super::store;
use super::super::types::*;
use super::{Engine, ModeError, Requester};
use crate::event_log::Actor;

impl Engine {
    /// F-18.9 수동 전용: 화면에서 사용자가 직접 누른 요청(`Requester::user()`)만 통과. 자동 적용·알림 버튼·원격·일정은
    /// 거부 — 일괄 최적화의 모든 실행 진입 함수가 맨 먼저 부른다.
    pub(super) fn optimize_manual_only(req: &Requester) -> Result<(), ModeError> {
        if req.actor == Actor::User && req.trigger == TriggerSource::Manual && req.device_id.is_none() {
            Ok(())
        } else {
            Err(ModeError::ManualOnly)
        }
    }

    /// 지금의 커밋 차지·가용·전체 물리 메모리.
    pub(super) fn memory_now(&self) -> MemoryNow {
        let mem = self.os.memory();
        MemoryNow {
            commit_bytes: mem.map(|m| m.0),
            avail_phys_bytes: mem.map(|m| m.1),
            total_phys_bytes: self.os.phys_total(),
        }
    }

    /// 내장 일괄 최적화 모드(없으면 빈 상태로 만든다 — D-4).
    pub(super) fn optimize_preset(&self) -> Result<Preset, ModeError> {
        Ok(store::optimize::ensure_and_get(self.db().conn(), crate::now_ms())?)
    }
}
