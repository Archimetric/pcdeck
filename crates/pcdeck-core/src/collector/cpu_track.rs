//! 프로세스별 누적 CPU 시간(100ns)에서 **구간 증가분**을 구한다 — 순수 로직.
//!
//! 한 구간(epoch) = 이전 `finish_epoch` 부터 이번 `finish_epoch` 까지. 구간 중에 프로세스마다
//! `delta` 를 부르고, 구간이 끝나면 `finish_epoch(지금 시각)` 으로 기록을 넘긴다.
//!
//! 규칙
//! - 첫 구간은 비교 대상이 없어 모든 `delta` 가 `None` (0 이 아니다).
//! - 프로세스 식별은 (번호, 생성 시각) — 번호가 재사용돼도 다른 프로세스로 센다.
//! - 이전 구간에 없던 프로세스: 생성 시각이 이전 구간 끝 이후면 지금까지의 CPU 시간 전부가 이번
//!   구간 몫이라 그 값을 쓰고, 그보다 오래된 프로세스(그때는 못 읽었던 것)는 증가분을 모르므로 `None`.
//! - 누적값이 줄어든 경우(있을 수 없지만)는 `None`.

use std::collections::HashMap;

type Key = (u32, u64);

#[derive(Default)]
pub struct CpuTracker {
    prev: HashMap<Key, u64>,
    cur: HashMap<Key, u64>,
    /// 이전 구간이 끝난 시각 (FILETIME 100ns). 없으면 아직 첫 구간.
    prev_epoch_end: Option<u64>,
}

impl CpuTracker {
    pub fn new() -> CpuTracker {
        CpuTracker::default()
    }

    /// 이번 구간의 증가분. `created` = 프로세스 생성 시각(FILETIME), `cpu_100ns` = 커널+사용자 누적.
    pub fn delta(&mut self, pid: u32, created: u64, cpu_100ns: u64) -> Option<u64> {
        let key = (pid, created);
        self.cur.insert(key, cpu_100ns);
        let epoch_end = self.prev_epoch_end?;
        match self.prev.get(&key) {
            Some(&before) => cpu_100ns.checked_sub(before),
            None if created >= epoch_end => Some(cpu_100ns),
            None => None,
        }
    }

    /// 지난 구간의 길이(100ns). 첫 구간이거나 시계가 거꾸로 갔으면 `None`.
    pub fn window(&self, now_filetime: u64) -> Option<u64> {
        self.prev_epoch_end.and_then(|end| now_filetime.checked_sub(end)).filter(|w| *w > 0)
    }

    /// 구간을 닫는다: 이번에 본 프로세스들이 다음 구간의 비교 기준이 된다(사라진 프로세스는 버려진다).
    pub fn finish_epoch(&mut self, now_filetime: u64) {
        self.prev = std::mem::take(&mut self.cur);
        self.prev_epoch_end = Some(now_filetime);
    }
}

/// 증가분 합 → 사용률 0~100 (전체 논리 프로세서 수로 나눈 값, 03 §4.3 기준).
pub fn percent_of_all_cpus(delta_sum_100ns: u64, window_100ns: u64, logical_cpus: u32) -> Option<f64> {
    if window_100ns == 0 || logical_cpus == 0 {
        return None;
    }
    let capacity = window_100ns as f64 * f64::from(logical_cpus);
    Some((delta_sum_100ns as f64 / capacity * 100.0).clamp(0.0, 100.0))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn first_epoch_has_no_deltas() {
        let mut t = CpuTracker::new();
        assert_eq!(t.delta(10, 100, 5_000), None);
        assert_eq!(t.window(10_000), None);
    }

    #[test]
    fn second_epoch_gives_increase() {
        let mut t = CpuTracker::new();
        t.delta(10, 100, 5_000);
        t.finish_epoch(1_000);
        assert_eq!(t.delta(10, 100, 8_000), Some(3_000));
        assert_eq!(t.window(11_000), Some(10_000));
    }

    #[test]
    fn pid_reuse_is_a_different_process() {
        let mut t = CpuTracker::new();
        t.delta(10, 100, 9_000_000);
        t.finish_epoch(1_000);
        // 같은 번호, 다른 생성 시각 = 새 프로세스. 구간 끝(1000) 이후에 생겼으니 CPU 시간 전부가 증가분
        assert_eq!(t.delta(10, 1_500, 700), Some(700));
    }

    #[test]
    fn unseen_old_process_is_unknown_not_huge() {
        let mut t = CpuTracker::new();
        t.delta(10, 100, 1);
        t.finish_epoch(1_000);
        // 생성 시각 200 (< 구간 끝) 인데 이전 구간에 없던 프로세스 -> 증가분 불명
        assert_eq!(t.delta(77, 200, 123_456_789), None);
    }

    #[test]
    fn exited_processes_are_forgotten_and_backwards_is_none() {
        let mut t = CpuTracker::new();
        t.delta(1, 1, 100);
        t.delta(2, 1, 100);
        t.finish_epoch(10);
        t.delta(1, 1, 150);
        t.finish_epoch(20);
        // 2번은 사라졌다가 같은 키로 다시 나타나도 기준이 없다(생성 시각 1 < 20)
        assert_eq!(t.delta(2, 1, 200), None);
        assert_eq!(t.delta(1, 1, 120), None); // 줄어든 값
    }

    #[test]
    fn window_rejects_clock_going_backwards() {
        let mut t = CpuTracker::new();
        t.finish_epoch(5_000);
        assert_eq!(t.window(4_000), None);
        assert_eq!(t.window(5_000), None);
        assert_eq!(t.window(5_001), Some(1));
    }

    #[test]
    fn percent_math() {
        // 창 10s(= 1e8 x 100ns), 8 프로세서, 증가분 합 4e8 -> 4e8 / (1e8*8) = 50%
        assert_eq!(percent_of_all_cpus(400_000_000, 100_000_000, 8), Some(50.0));
        assert_eq!(percent_of_all_cpus(0, 100_000_000, 8), Some(0.0));
        assert_eq!(percent_of_all_cpus(u64::MAX, 100, 1), Some(100.0)); // 자름
        assert_eq!(percent_of_all_cpus(5, 0, 8), None);
        assert_eq!(percent_of_all_cpus(5, 5, 0), None);
    }
}
