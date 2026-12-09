//! 메모리 추이 선의 값 (R7-S0 **임시 연결** — S1 에서 공급원 쪽으로 옮긴다).
//!
//! 지금 화면 쪽에는 지난 값의 기록이 없다(`feed.rs` 는 마지막 값만 쓴다, 수집기의 1분 표본은 DB 에만 있다). 그래서 S0 은
//! 패널 내용 계산(`model::build`)이 새 개요를 받을 때마다 커밋 비율 하나를 여기에 적는다 — 패널이 닫혀 있어도
//! `refresh_views` 가 틱(5초)마다 `build` 를 부르므로 패널을 열기 전의 값도 쌓인다. 같은 개요(`ts_ms` 가 같거나 이전)는 두 번
//! 적지 않는다(`open_panel` 과 `refresh_views` 가 같은 값으로 부른다).
//!
//! 앱을 다시 시작하면 비어서 시작한다(메모리에만 있다). 최근 [`CAP`] 개 = 5초 틱이면 약 10분.

use std::cell::RefCell;
use std::collections::VecDeque;

/// 남기는 값 수 (5초 틱 × 120 = 10분)
pub const CAP: usize = 120;

#[derive(Debug, Default)]
pub struct Trend {
    last_ts: Option<i64>,
    values: VecDeque<f64>,
}

impl Trend {
    /// `ts_ms` 가 지난번보다 뒤일 때만 적는다. 0~1 밖·숫자 아님은 버린다.
    pub fn observe(&mut self, ts_ms: i64, ratio: f64) -> bool {
        if !ratio.is_finite() || self.last_ts.is_some_and(|t| ts_ms <= t) {
            return false;
        }
        self.last_ts = Some(ts_ms);
        self.values.push_back(ratio.clamp(0.0, 1.0));
        while self.values.len() > CAP {
            self.values.pop_front();
        }
        true
    }

    /// 오래된 것부터.
    pub fn values(&self) -> Vec<f64> {
        self.values.iter().copied().collect()
    }
}

thread_local! {
    /// UI 스레드 하나에만 있다(`build` 는 UI 스레드에서만 불린다).
    static TREND: RefCell<Trend> = RefCell::new(Trend::default());
}

pub fn observe(ts_ms: i64, ratio: f64) {
    TREND.with(|t| t.borrow_mut().observe(ts_ms, ratio));
}

pub fn snapshot() -> Vec<f64> {
    TREND.with(|t| t.borrow().values())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn dedup_by_timestamp_and_cap() {
        let mut t = Trend::default();
        assert!(t.observe(1000, 0.5));
        assert!(!t.observe(1000, 0.6), "같은 개요는 한 번만");
        assert!(!t.observe(999, 0.6), "이전 시각은 버림");
        assert!(!t.observe(2000, f64::NAN));
        assert!(t.observe(2000, 1.7));
        assert_eq!(t.values(), vec![0.5, 1.0]);
        for i in 0..(CAP as i64 + 10) {
            t.observe(10_000 + i, 0.25);
        }
        assert_eq!(t.values().len(), CAP);
    }
}
