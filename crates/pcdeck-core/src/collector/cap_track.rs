//! 능력 상태가 **바뀐 것만** 골라낸다 — `capability_probe` 이벤트가 표본마다 쌓이지 않게 (AC-49).
//!
//! 처음 본 능력은 상태와 무관하게 "바뀐 것"이다(정상도 한 번 기록 — 시작 시 능력 검사, A7). 이후에는
//! `result` 또는 `code` 가 달라질 때만 다시 알린다.

use crate::model::{CapabilityStatus, ProbeResult};
use std::collections::HashMap;

#[derive(Default)]
pub struct CapabilityTracker {
    last: HashMap<String, (ProbeResult, Option<i64>)>,
}

impl CapabilityTracker {
    pub fn new() -> CapabilityTracker {
        CapabilityTracker::default()
    }

    /// 이번 상태 목록 중 이전과 다른(또는 처음 보는) 것.
    pub fn changed(&mut self, statuses: &[CapabilityStatus]) -> Vec<CapabilityStatus> {
        let mut out = Vec::new();
        for s in statuses {
            let now = (s.result, s.code);
            if self.last.get(&s.capability) != Some(&now) {
                self.last.insert(s.capability.clone(), now);
                out.push(s.clone());
            }
        }
        out
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn st(name: &str, result: ProbeResult, code: Option<i64>) -> CapabilityStatus {
        CapabilityStatus { capability: name.to_owned(), result, code }
    }

    #[test]
    fn first_sighting_is_reported_including_ok() {
        let mut t = CapabilityTracker::new();
        let c = t.changed(&[st("a", ProbeResult::Ok, None), st("b", ProbeResult::Unavailable, Some(7))]);
        assert_eq!(c.len(), 2);
    }

    #[test]
    fn same_state_is_silent_change_is_reported() {
        let mut t = CapabilityTracker::new();
        t.changed(&[st("a", ProbeResult::Ok, None)]);
        assert!(t.changed(&[st("a", ProbeResult::Ok, None)]).is_empty());
        let c = t.changed(&[st("a", ProbeResult::Error, Some(3))]);
        assert_eq!(c.len(), 1);
        assert_eq!(c[0].result, ProbeResult::Error);
        // 같은 실패가 계속되면 조용
        assert!(t.changed(&[st("a", ProbeResult::Error, Some(3))]).is_empty());
        // 코드만 달라져도 알린다
        assert_eq!(t.changed(&[st("a", ProbeResult::Error, Some(4))]).len(), 1);
        // 복구도 알린다
        assert_eq!(t.changed(&[st("a", ProbeResult::Ok, None)]).len(), 1);
    }
}
