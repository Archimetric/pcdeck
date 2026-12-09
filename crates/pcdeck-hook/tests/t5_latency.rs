//! R4-T5 지연 재측정 (04-metrics S-9 행, MASTERPLAN-R4 §4 게이트 5) — #[ignore], 단독 실행.
//!
//! 실제 `pcdeck-hook.exe`(release 를 재려면 `PCDECK_HOOK_EXE=<저장소>\target\release\pcdeck-hook.exe`) 1회 호출의
//! 생성 직전 → 종료 확인 시간을, 수신기 상태 4가지 × 2가지 부하로 잰다.
//!   - 수신기 켬: 코어 수신기(`Receiver`, 앱과 같은 코드·기본 설정 — 인스턴스 4·읽기 상한 500 ms)
//!   - 꺼짐: 데이터 폴더는 있는데 연결 정보(`run/hook.pipe`) 없음 — 코어가 한 번도 안 켜졌거나 정리된 상태
//!   - 이름 남음: 연결 정보는 있는데 서버 없음 — 코어 비정상 종료
//!   - 바쁨: 인스턴스 4개를 모두 붙잡음 — 중계기는 30 ms 한 번 기다린 뒤 버린다(드문 최악)
//!   × 1세션 100회(연속) · 4동시 각 100회(스레드 4개가 각자 연속 호출)
//! 합격선(04 S-9): 1세션 평균 ≤ 50 ms · p95 ≤ 150 ms, 4동시 p95 ≤ 300 ms.
//! 더해 오류 주입의 엄격 시간(단독 실행): 깨진 입력·16 MiB 초과·홈 없음·토큰 없음 → 800 ms 미만, 입력이 닫히지 않음 → 800 ms 상한 근처.
//! 입력은 카나리가 든 실제 크기의 훅 JSON(약 0.6 KB). 실행: `cargo test -j 2 -p pcdeck-hook --test t5_latency -- --ignored --nocapture --test-threads=1`
//! 기계가 읽는 줄: `T5LAT <상태> <부하> n=… mean=… p50=… p95=… max=… verdict=PASS|FAIL`, `T5FAULT <경우> …`.

mod t5_common;

use pcdeck_core::claude::receiver::{self, client};
use std::path::{Path, PathBuf};
use std::time::Duration;
use t5_common::*;

fn n_calls() -> usize {
    std::env::var("PCDECK_MEASURE_N").ok().and_then(|v| v.parse().ok()).unwrap_or(100)
}

fn input(c: &Canaries, i: usize) -> Vec<u8> {
    hook_json("PreToolUse", &format!("5f2d1c9e-lat0-4a4a-9b9b-{i:012}"), r"C:\fake\work\lat", c, "")
}

fn one_session(home: Option<&Path>, n: usize, c: &Canaries) -> Vec<f64> {
    (0..n)
        .map(|i| {
            let o = run_hook(&["--event", "PreToolUse"], home, Stdin::Bytes(input(c, i % 4)), &[]);
            assert!(o.silent_zero(), "{o:?}");
            o.ms()
        })
        .collect()
}

fn four_sessions(home: Option<PathBuf>, n: usize) -> (Vec<f64>, Vec<f64>) {
    let threads: Vec<_> = (0..4)
        .map(|t| {
            let home = home.clone();
            std::thread::spawn(move || {
                let c = Canaries::new();
                (0..n)
                    .map(|_| {
                        let o = run_hook(&["--event", "PreToolUse"], home.as_deref(), Stdin::Bytes(input(&c, t)), &[]);
                        assert!(o.silent_zero(), "{o:?}");
                        o.ms()
                    })
                    .collect::<Vec<f64>>()
            })
        })
        .collect();
    let per: Vec<Vec<f64>> = threads.into_iter().map(|t| t.join().unwrap()).collect();
    let worst_thread_p95 = per.iter().map(|v| stats(v.clone()).p95).collect();
    (per.into_iter().flatten().collect(), worst_thread_p95)
}

fn report(state: &str, seq: Vec<f64>, conc: (Vec<f64>, Vec<f64>)) -> bool {
    let s = stats(seq);
    let seq_ok = s.mean <= 50.0 && s.p95 <= 150.0;
    println!("T5LAT {state} 1session {s} verdict={}", if seq_ok { "PASS" } else { "FAIL" });
    let (all, per_thread) = conc;
    let cs = stats(all);
    let conc_ok = cs.p95 <= 300.0;
    println!(
        "T5LAT {state} 4concurrent {cs} verdict={} per_thread_p95={:?}",
        if conc_ok { "PASS" } else { "FAIL" },
        per_thread.iter().map(|v| format!("{v:.1}")).collect::<Vec<_>>()
    );
    seq_ok && conc_ok
}

#[test]
#[ignore]
fn measure_s9_latency() {
    let n = n_calls();
    let exe = exe();
    println!("exe={} bytes={}", exe.file_name().unwrap().to_string_lossy(), std::fs::metadata(&exe).map(|m| m.len()).unwrap_or(0));
    let c = Canaries::new();
    // 시동(첫 실행의 디스크 캐시 효과 제외 — 5회 버림)
    let warm = fresh("lat-warm");
    let _ = one_session(Some(warm.as_path()), 5, &c);
    let mut all_ok = true;

    // 켬
    let (on, r, col) = live("lat-on", |_| {});
    let seq = one_session(Some(on.as_path()), n, &c);
    let conc = four_sessions(Some(on.clone()), n);
    let got = col.settle(n * 5, Duration::from_secs(5));
    let accepted = got.iter().filter(|g| matches!(g, Got::Accepted(_))).count();
    let rejected = got.len() - accepted;
    let stats_r = r.stop();
    all_ok &= report("on", seq, conc);
    println!("T5LAT on received accepted={accepted} rejected={rejected} (초당 50건 제한 거부 포함 — 중계기 지연과 무관) stats={stats_r:?}");

    // 꺼짐(연결 정보 없음)
    let off = fresh("lat-off");
    let seq = one_session(Some(off.as_path()), n, &c);
    let conc = four_sessions(Some(off.clone()), n);
    all_ok &= report("off_no_pipe_file", seq, conc);

    // 이름 남음
    let (stale, r, _c) = live("lat-stale", |_| {});
    r.stop();
    assert!(receiver::read_pipe_name(&receiver::run_dir(&stale)).is_some(), "연결 정보가 남아 있어야 함");
    let seq = one_session(Some(stale.as_path()), n, &c);
    let conc = four_sessions(Some(stale.clone()), n);
    all_ok &= report("stale_name", seq, conc);

    // 바쁨(인스턴스 4개 전부 붙잡음)
    let (busy, r, _c) = live("lat-busy", |cfg| cfg.read_deadline_ms = 600_000);
    let holds: Vec<_> = (0..4).map(|_| client::connect(r.pipe_name()).unwrap()).collect();
    let seq = one_session(Some(busy.as_path()), n, &c);
    let conc = four_sessions(Some(busy.clone()), n);
    all_ok &= report("busy_all4", seq, conc);
    drop(holds);
    r.stop();
    println!("T5LAT overall verdict={}", if all_ok { "PASS" } else { "FAIL" });
}

#[test]
#[ignore]
fn measure_fault_deadlines() {
    let c = Canaries::new();
    let reps = 10;
    let none = fresh("flt-none");
    let (live_home, r, _col) = live("flt-live", |_| {});
    let no_token = fresh("flt-notoken");
    std::fs::create_dir_all(receiver::run_dir(&no_token)).unwrap();
    receiver::write_pipe_name(&receiver::run_dir(&no_token), r.pipe_name()).unwrap();
    let mut big = input(&c, 0);
    big.truncate(big.len() - 1);
    big.extend_from_slice(b",\"pad\":\"");
    big.resize(16 * 1024 * 1024 + 64, b'a');
    big.extend_from_slice(b"\"}");
    type Case<'a> = (&'a str, Option<&'a Path>, Box<dyn Fn() -> Stdin + 'a>, f64);
    let cases: Vec<Case> = vec![
        ("broken_stdin", Some(live_home.as_path()), Box::new(|| Stdin::Bytes(b"{\"hook_event_name\":\"PreTo".to_vec())), 800.0),
        ("over_16mib", Some(live_home.as_path()), Box::new(|| Stdin::Bytes(big.clone())), 800.0),
        ("no_home", None, Box::new(|| Stdin::Bytes(input(&c, 0))), 800.0),
        ("no_pipe_file", Some(none.as_path()), Box::new(|| Stdin::Bytes(input(&c, 0))), 800.0),
        ("token_missing", Some(no_token.as_path()), Box::new(|| Stdin::Bytes(input(&c, 0))), 800.0),
        // 자체 상한 800 ms(중계기 시계, main 진입부터) + 프로세스 생성·종료
        ("stdin_never_closed", Some(live_home.as_path()), Box::new(|| Stdin::HoldOpen), 1_000.0),
    ];
    let mut ok = true;
    for (name, home, mk, limit) in cases {
        let v: Vec<f64> = (0..reps)
            .map(|_| {
                let o = run_hook(&["--event", "PreToolUse"], home, mk(), &[]);
                assert!(o.silent_zero(), "{name}: {o:?}");
                o.ms()
            })
            .collect();
        let s = stats(v);
        let pass = s.max < limit;
        ok &= pass;
        println!("T5FAULT {name} {s} limit<{limit} verdict={}", if pass { "PASS" } else { "FAIL" });
    }
    r.stop();
    println!("T5FAULT overall verdict={}", if ok { "PASS" } else { "FAIL" });
}
