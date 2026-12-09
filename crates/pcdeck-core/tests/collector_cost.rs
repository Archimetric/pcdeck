//! 수집 1회 비용: 시간과 메모리 증가 (상주 상한 0.1 GB 대비).
//!
//! 이 파일은 시험이 하나뿐이다 — 같은 프로세스에서 다른 시험이 동시에 메모리를 쓰면 증가량이 오염되므로
//! 별도 시험 실행 파일로 분리했다. 값은 `--nocapture` 로 보고하고, 단언은 느슨한 상한만 둔다.

use pcdeck_core::collector::pdh::PdhPaths;
use pcdeck_core::collector::{Sampler, SelfTracker};
use std::time::Duration;

#[test]
fn collection_cost_time_and_memory_growth() {
    let mut sampler = Sampler::new(&PdhPaths::default());
    let mut tracker = SelfTracker::new();
    // 워밍업 20회(첫 호출의 지연 초기화·캐시가 증가량에 섞이지 않게) 뒤를 기준점으로 삼는다
    for _ in 0..20 {
        let tick = sampler.tick();
        let _ = sampler.full_sample(&tick);
        std::thread::sleep(Duration::from_millis(20));
    }
    let base = tracker.sample(pcdeck_core::now_ms(), false, "t").expect("기준점");

    let n = 200usize;
    let (mut tick_us, mut full_us, mut self_us) = (Vec::new(), Vec::new(), Vec::new());
    for i in 0..n {
        std::thread::sleep(Duration::from_millis(20));
        let tick = sampler.tick();
        tick_us.push(tick.micros);
        let full = sampler.full_sample(&tick).expect("표본");
        full_us.push(full.micros);
        if i % 10 == 0 {
            let t = std::time::Instant::now();
            tracker.sample(pcdeck_core::now_ms(), false, "t").expect("자기 표본");
            self_us.push(t.elapsed().as_micros() as u64);
        }
    }
    let last = tracker.sample(pcdeck_core::now_ms(), false, "t").expect("마지막");
    tick_us.sort_unstable();
    full_us.sort_unstable();
    self_us.sort_unstable();
    let med = |v: &[u64]| v[v.len() / 2];
    let growth = last.core_private_bytes - base.core_private_bytes;
    eprintln!(
        "[보고] 수집 비용: 틱 중앙값 {} µs (최대 {}), 표본 중앙값 {} µs (최대 {}), 자기 표본 중앙값 {} µs",
        med(&tick_us),
        tick_us.last().copied().unwrap_or(0),
        med(&full_us),
        full_us.last().copied().unwrap_or(0),
        med(&self_us)
    );
    eprintln!(
        "[보고] 메모리 증가 ({n}회 수집 후): 커밋 {:+.2} MiB ({:.1} -> {:.1}), Private WS {:?} -> {:?} MiB",
        growth as f64 / 1_048_576.0,
        base.core_private_bytes as f64 / 1_048_576.0,
        last.core_private_bytes as f64 / 1_048_576.0,
        base.private_working_set_bytes.map(|b| b as f64 / 1_048_576.0),
        last.private_working_set_bytes.map(|b| b as f64 / 1_048_576.0)
    );
    assert!(med(&full_us) < 2_000_000, "표본 한 번이 2초를 넘으면 안 된다");
    assert!(growth < 10 * 1024 * 1024, "{n}회 수집으로 커밋이 10 MiB 이상 늘었다(누수 의심): {growth}");
}
