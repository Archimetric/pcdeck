//! 보호 판정 — 이 PC 실측 (읽기 전용: 프로세스 목록·오디오 세션·카메라 활동 보고만 읽는다).
//! `cargo test -p pcdeck-core --test protect_live -- --nocapture` 로 수치를 본다.

use pcdeck_core::protect::{self, CaptureOptions, ProtectAction, ProtectionContext};
use std::time::{Duration, Instant};

#[test]
fn live_probe_reports_and_cost() {
    let opts = CaptureOptions { self_pid: None, ..CaptureOptions::default() };
    // 판정 재료 모으기가 이 프로세스에 남기는 메모리(오디오·MF DLL 적재) — 상주 메모리 상한(F-D2) 근거.
    let mem = || match pcdeck_core::collector::processes::read_process(std::process::id()) {
        pcdeck_core::collector::processes::ProcState::Read(d) => (d.commit_bytes, d.working_set_bytes),
        _ => (0, 0),
    };
    let before = mem();
    // 첫 호출(DLL 적재 포함)과 이어지는 호출을 따로 잰다.
    let mut ctxs = Vec::new();
    for i in 0..3 {
        let ctx = ProtectionContext::capture(&opts);
        let s = &ctx.stats;
        println!(
            "capture#{i}: total={}us tree={}us audio={}us camera={}us procs={} unreadable={} endpoints(cap,ren)={:?} sessions={} cam_cb={} cam_reports={} cam_first_cb_us={:?}",
            s.total_us, s.tree_us, s.audio_us, s.camera_us, s.process_count, s.unreadable_count, s.audio_endpoints,
            s.audio_sessions, s.camera_callbacks, s.camera_reports, s.camera_first_callback_us
        );
        println!(
            "  camera={:?}\n  capture={:?}\n  playback={:?}",
            ctx.behavior.camera, ctx.behavior.audio_capture, ctx.behavior.audio_playback
        );
        ctxs.push(ctx);
    }
    let after = mem();
    println!(
        "self memory: commit {} -> {} KiB (+{}), working set {} -> {} KiB (+{})",
        before.0 / 1024, after.0 / 1024, (after.0 - before.0) / 1024,
        before.1 / 1024, after.1 / 1024, (after.1 - before.1) / 1024
    );
    let ctx = ctxs.pop().unwrap();
    assert!(ctx.tree.is_some(), "프로세스 트리를 읽어야 함");
    assert!(!ctx.behavior.audio_capture.is_failed(), "오디오 캡처 판정이 이 PC 에서 돼야 함: {:?}", ctx.behavior.audio_capture);
    assert!(!ctx.behavior.audio_playback.is_failed(), "재생 판정: {:?}", ctx.behavior.audio_playback);
    assert!(!ctx.behavior.camera.is_failed(), "카메라 판정: {:?}", ctx.behavior.camera);

    for action in [ProtectAction::Close, ProtectAction::TrimWorkingSet] {
        let t = Instant::now();
        let all = ctx.judge_all(action);
        let took = t.elapsed();
        let cleared = all.iter().filter(|(_, r)| r.is_ok()).count();
        let mut by_reason = std::collections::BTreeMap::new();
        for (_, r) in &all {
            if let Err(d) = r {
                *by_reason.entry(d.reason.code()).or_insert(0usize) += 1;
            }
        }
        println!("judge_all({action:?}): {} procs, cleared {cleared}, {took:?}, protected by reason {by_reason:?}", all.len());
    }
    let sum = ctx.summary();
    println!("summary: {sum:?} trim_warn={} protected_running={}", sum.trim_needs_warning(), sum.protected_running());
    let _ = protect::ERROR_CODE;
    let _ = Duration::ZERO;
}
