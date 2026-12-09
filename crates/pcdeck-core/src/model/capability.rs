//! 능력 검사 결과 (03 A7, §4.5 `capability_probe`) — `diagnostics.capabilities` 의 응답과
//! `event_log` 기록에 같이 쓴다.

use crate::event_log::{Actor, EventKind, EventRecord, Level, is_identifier};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ProbeResult {
    Ok,
    Unavailable,
    Error,
}

impl ProbeResult {
    pub fn as_str(self) -> &'static str {
        match self {
            ProbeResult::Ok => "ok",
            ProbeResult::Unavailable => "unavailable",
            ProbeResult::Error => "error",
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CapabilityStatus {
    /// IF-10 표의 행 이름을 snake_case 로 (예: `pdh_page_input`).
    pub capability: String,
    pub result: ProbeResult,
    /// OS 오류 번호 (없으면 `None` → detail 에서 키를 뺀다).
    pub code: Option<i64>,
}

impl CapabilityStatus {
    /// `event_log` 행으로 바꾼다. 성공은 info, 그 밖은 warn.
    pub fn to_event(&self, ts_ms: i64) -> Option<EventRecord> {
        if !is_identifier(&self.capability, 64) {
            return None;
        }
        let level = if self.result == ProbeResult::Ok { Level::Info } else { Level::Warn };
        let mut rec = EventRecord::new(EventKind::CapabilityProbe, level, Actor::System, ts_ms)
            .detail("capability", self.capability.as_str())
            .detail("result", self.result.as_str());
        if let Some(code) = self.code {
            rec = rec.detail("code", code);
        }
        Some(rec)
    }
}
