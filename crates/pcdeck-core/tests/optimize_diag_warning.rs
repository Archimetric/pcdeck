//! R2c-T4 A4 진단 — **읽기 전용**: 이 PC 에서 ① 미리보기 `meeting_warning`(F-18.10)이 왜 참인지 갈래별로 본다.
//! 어떤 프로세스도 바꾸지 않는다(프로세스 목록·오디오 세션 열거·카메라 활동 모니터 조회만, 줄이기·닫기 권한으로 열지 않음).
//! 수동 실행: `cargo test -p pcdeck-core --test optimize_diag_warning -- --ignored --nocapture`.
//!
//! 경고 = `ProtectionSummary::trim_needs_warning` = ⓐ 회의·녹화 이름 실행 중 / ⓑ 카메라·오디오 캡처 중 프로세스 있음 /
//! 카메라·오디오 캡처 갈래 판정 불가·실패 / 프로세스 트리 못 읽음. 운영 판정(`ProtectJudge` → `CaptureOptions::default`)과
//! 같은 옵션으로 여러 번 모아 어느 갈래가 참인지, 그 이름·프로세스가 무엇인지 찍는다. 카메라 갈래는 대기 시간을 늘려도
//! 결과가 바뀌는지 따로 본다(판정 실패가 대기 시간 탓인지).

use pcdeck_core::modes::judge::{JudgeInput, ProtectJudge, TargetJudge};
use pcdeck_core::protect::{CaptureOptions, Probe, ProtectionContext, camera, table};
use std::time::Duration;

fn probe_text(p: &Probe, ctx: &ProtectionContext) -> String {
    match p {
        Probe::Ok(set) => {
            let named: Vec<String> = set
                .iter()
                .map(|pid| {
                    let name = ctx.tree.as_ref().and_then(|t| t.get(*pid)).map(|n| n.exe_name.clone()).unwrap_or_else(|| "(트리에 없음)".into());
                    format!("{pid}:{name}")
                })
                .collect();
            format!("Ok({named:?})")
        }
        other => format!("{other:?}"),
    }
}

#[test]
#[ignore = "읽기 전용 진단 — 수동 실행"]
fn diagnose_meeting_warning_on_this_pc_read_only() {
    for round in 1..=5 {
        let ctx = ProtectionContext::capture(&CaptureOptions::default());
        let s = ctx.summary();
        let mut meeting: Vec<String> = Vec::new();
        let mut work_link = std::collections::BTreeMap::<String, u32>::new();
        if let Some(tree) = &ctx.tree {
            for n in tree.nodes() {
                if let Some(c) = table::work_link_category(&n.exe_name) {
                    *work_link.entry(n.exe_name.to_lowercase()).or_default() += 1;
                    if c.is_meeting_or_recording() {
                        meeting.push(format!("{}:{} ({})", n.pid, n.exe_name, c.label()));
                    }
                }
            }
        }
        println!("[진단 {round}] 경고 = {} · 요약 {s:?}", s.trim_needs_warning());
        println!("[진단 {round}]   ⓐ 회의·녹화 이름 실행 중: {meeting:?}");
        println!("[진단 {round}]   ⓐ 이름 보호 실행 중(이름별 개수): {work_link:?}");
        println!("[진단 {round}]   ⓑ 카메라: {}", probe_text(&ctx.behavior.camera, &ctx));
        println!("[진단 {round}]   ⓑ 오디오 캡처: {}", probe_text(&ctx.behavior.audio_capture, &ctx));
        println!("[진단 {round}]   ⓑ 오디오 재생(① 전용 제외, 경고와 무관): {}", probe_text(&ctx.behavior.audio_playback, &ctx));
        println!("[진단 {round}]   재료 수치 {:?}", ctx.stats);
        std::thread::sleep(Duration::from_millis(500));
    }
    // 운영 판정자 경로 그대로(엔진이 쓰는 것)
    for round in 1..=3 {
        let snap = ProtectJudge.snapshot(&JudgeInput::default());
        let s = snap.summary();
        println!("[운영 판정자 {round}] 요약 {s:?} · 경고 {:?}", s.as_ref().map(|x| x.trim_needs_warning()));
    }
    // 카메라 대기 시간만 바꿔 본다(운영 기본 1000 ms)
    for wait in [1000u64, 3000, 5000] {
        let c = camera::probe(Duration::from_millis(wait));
        println!(
            "[카메라 대기 {wait} ms] {:?} · 콜백 {} · 보고 {} · 첫 콜백 {:?} µs",
            c.probe, c.callbacks, c.reports, c.first_callback_us
        );
    }
}
