//! "최근 5분 가용 메모리 최소" (F-01.4) — 틱 값(기본 5초마다)으로 메모리 안에서 구한다.
//!
//! 표본(`resource_samples`)은 표본 간격(기본 60초, 설정 10~3600초)마다만 쓰이므로 표본만 보면 표본 사이
//! 틱에서 보인 저점을 놓친다. 그래서 틱 값을 시각과 함께 창 길이만큼 들고 있다가 최소를 낸다. 칸 수가 아니라
//! **시각**으로 자른다(시험의 짧은 틱, 절전 복귀 뒤 시각 틈에도 맞게). 앱을 막 켰을 때는 창이 아직 틱으로 차지
//! 않았다 — 그동안만 호출자가 DB 표본 최소를 함께 본다([`AvailWindow::needs_recorded`]).

use std::collections::VecDeque;

/// 들고 있는 틱 값 수 상한 (안전 장치 — 틱 하한 50ms × 5분 = 6000 칸보다 크다).
const MAX_ENTRIES: usize = 8192;

pub struct AvailWindow {
    window_ms: i64,
    /// (시각 ms, 가용 물리 메모리 바이트), 시각 오름차순.
    ticks: VecDeque<(i64, i64)>,
    /// 지금 덱이 끊김 없이 담기 시작한 시각 (첫 틱, 또는 시계가 뒤로 간 뒤 첫 틱).
    since_ms: Option<i64>,
}

impl AvailWindow {
    pub fn new(window_ms: i64) -> AvailWindow {
        AvailWindow { window_ms, ticks: VecDeque::new(), since_ms: None }
    }

    /// 이번 틱 값을 넣고 창 밖으로 나간 앞쪽 값을 버린다.
    pub fn push(&mut self, ts_ms: i64, avail_bytes: i64) {
        if self.ticks.back().is_some_and(|&(last, _)| ts_ms < last) {
            // 시계가 뒤로 갔다 — 이전 시각 기준 값은 창 판정이 맞지 않으므로 새로 시작한다
            self.ticks.clear();
            self.since_ms = None;
        }
        if self.since_ms.is_none() {
            self.since_ms = Some(ts_ms);
        }
        self.ticks.push_back((ts_ms, avail_bytes));
        let cutoff = ts_ms - self.window_ms;
        while self.ticks.front().is_some_and(|&(t, _)| t < cutoff) {
            self.ticks.pop_front();
        }
        while self.ticks.len() > MAX_ENTRIES {
            self.ticks.pop_front();
        }
    }

    /// 창 안 틱 값의 최소 (아직 아무것도 없으면 `None`).
    pub fn min(&self) -> Option<i64> {
        self.ticks.iter().map(|&(_, v)| v).min()
    }

    /// 창의 앞부분이 아직 틱 값으로 차지 않았는가 (시작 직후) — 그동안만 DB 표본 최소를 함께 본다.
    pub fn needs_recorded(&self, ts_ms: i64) -> bool {
        self.since_ms.is_none_or(|s| s > ts_ms - self.window_ms)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const W: i64 = 5 * 60 * 1000;

    #[test]
    fn low_value_between_samples_stays_for_the_whole_window() {
        // 표본 간격과 무관하게, 틱에서 본 저점은 다음 틱에 값이 회복돼도 5분 동안 최소로 남는다
        let mut w = AvailWindow::new(W);
        w.push(0, 2_000);
        w.push(5_000, 300);
        w.push(10_000, 2_000);
        assert_eq!(w.min(), Some(300));
        w.push(5_000 + W, 2_100); // 300 을 본 시각이 정확히 창 끝 -> 아직 안
        assert_eq!(w.min(), Some(300));
        w.push(5_001 + W, 2_100); // 창 밖 -> 버림
        assert_eq!(w.min(), Some(2_000));
    }

    #[test]
    fn cuts_by_time_not_by_count() {
        // 100ms 틱(시험)이든 긴 틈(절전 복귀)이든 시각으로 자른다
        let mut w = AvailWindow::new(W);
        for i in 0..100 {
            w.push(i * 100, 1_000 + i);
        }
        assert_eq!(w.min(), Some(1_000));
        w.push(60 * 60 * 1000, 5_000); // 한 시간 뒤 — 이전 값은 모두 창 밖
        assert_eq!(w.min(), Some(5_000));
    }

    #[test]
    fn recorded_samples_only_until_the_window_is_covered() {
        let mut w = AvailWindow::new(W);
        assert!(w.needs_recorded(0));
        w.push(1_000, 10);
        assert!(w.needs_recorded(1_000));
        assert!(w.needs_recorded(1_000 + W - 1));
        assert!(!w.needs_recorded(1_000 + W));
        // 긴 틈 뒤에도 다시 DB 를 보지 않는다 (그 틈의 표본도 없다)
        w.push(1_000 + 3 * W, 20);
        assert!(!w.needs_recorded(1_000 + 3 * W));
    }

    #[test]
    fn clock_moving_back_restarts_the_window() {
        let mut w = AvailWindow::new(W);
        w.push(10 * W, 5);
        w.push(10 * W + 5_000, 50);
        w.push(W, 70); // 시계가 뒤로 — 앞선 값은 판정 불가라 버리고 DB 를 다시 본다
        assert_eq!(w.min(), Some(70));
        assert!(w.needs_recorded(W));
    }

    #[test]
    fn entry_count_is_capped() {
        let mut w = AvailWindow::new(i64::MAX / 4);
        for i in 0..(MAX_ENTRIES as i64 + 10) {
            w.push(i, i);
        }
        assert_eq!(w.ticks.len(), MAX_ENTRIES);
        assert_eq!(w.min(), Some(10));
    }
}
