//! 일괄 최적화 실행 결과 (R2c-T3a, 03 F-18.7) — 느린 줄 `optimize.apply` 의 응답을 받아 결과 카드를 띄우고, ① 이면
//! 5분 뒤 값 예약([`worker::schedule_trim_recheck`])을 건 뒤 그 응답을 결과 카드에 덧붙인다. 모두 화면 스레드에서, 앱 상태를
//! 빌리지 않은 채로 불린다.
//!
//! 이 파일은 실행 명령을 만들지 않는다 — 실행 요청은 [`super::optimize`] 의 비공개 `start_apply` 하나(F-18.9). 이 파일은
//! 그 요청의 응답 처리만 한다. 실패하면 미리보기를 새로 받아(래치 없음) 버튼 상태를 다시 정한다.
//! (R2c-T4 A3: `optimize.rs` 에서 책임 단위로 나눔 — 동작 변화 없음)

use super::flow::refresh_state;
use super::optimize::{render, request_previews};
use super::optimize_model::{self as om, Recheck, ResultView};
use pcdeck_core::modes::optimize::TrimPart;
use super::optimize_state::{OptPhase, OptimizeCtx};
use super::worker::{self, OptimizeResult, RecheckResult};
use crate::app::{log, with};
use pcdeck_core::ipc::optimize::OptimizePayload;
use pcdeck_core::modes::engine::TrimRecheck;
use pcdeck_core::modes::optimize::{OptimizeApplied, Step};

/// `optimize.apply` 응답. `total` = 실행을 누를 때 미리보기가 알려 준 전체 물리 메모리(사용 중 메모리 계산용).
pub(super) fn on_applied(step: Step, total: Option<i64>, r: OptimizeResult) {
    with(|a| a.modes.busy = None);
    match r {
        Ok(OptimizePayload::Applied(a)) => {
            let o = &a.outcome;
            log(&format!(
                "optimize-applied step={} run={} state={} existing={} summary=\"{}\" attention={:?} commit={:?}->{:?} avail={:?}->{:?} recheck_due_at_ms={:?} items={:?}",
                a.step.as_str(),
                o.run_id,
                o.state,
                o.existing,
                o.summary.text_ko(),
                o.summary.needs_attention,
                o.commit_before,
                o.commit_after,
                o.avail_before,
                o.avail_after,
                a.recheck_due_at_ms,
                o.summary.items.iter().map(|i| format!("{}:{}:{}", i.target, i.status, i.reason.as_deref().unwrap_or(""))).collect::<Vec<_>>()
            ));
            let now = pcdeck_core::now_ms();
            let recheck = match (a.step, a.recheck_due_at_ms) {
                (Step::Trim, Some(due)) => Recheck::Waiting { minutes: om::minutes_until(due, now) },
                (Step::Trim, None) => Recheck::Missed { minutes: 5 },
                (Step::Close, _) => Recheck::NotApplicable,
            };
            if let (Step::Trim, Some(due)) = (a.step, a.recheck_due_at_ms) {
                let run_id = o.run_id;
                worker::schedule_trim_recheck(run_id, due, Box::new(move |r| on_recheck(run_id, r)));
            }
            show_result(&a, total, recheck);
        }
        Ok(other) => log(&format!("optimize-apply unexpected={other:?}")),
        Err(e) => {
            // 오류(토큰 만료·회의 확인 필요·엔진 바쁨·수업 켜짐 등) — 문자열을 해석하지 않고 미리보기를 새로 받아 버튼 상태를
            // 다시 정한다(F-18.10 은 매번 새로 판정 — 래치 없음).
            log(&format!("optimize-apply-failed step={} code={:?} msg={}", step.as_str(), e.code, e.message_ko));
            let generation = with(|a| {
                a.modes.preview_gen += 1;
                a.modes.preview_ctx = None;
                a.modes.optimize = Some(OptimizeCtx::new(
                    a.modes.preview_gen,
                    OptPhase::Preview,
                    Some(crate::ui_text::format(
                        "native.optimize.run_failed",
                        &[("step", super::model::step_mark(step)), ("why", &e.message(crate::ui_text::lang()))],
                    )),
                ));
                a.modes.preview_gen
            });
            if let Some(g) = generation
                && render()
            {
                request_previews(g);
            }
        }
    }
    refresh_state();
}

fn show_result(a: &OptimizeApplied, total: Option<i64>, recheck: Recheck) {
    let presentation = with(|x| {
        x.modes.last_line = Some(om::result_line(a));
        if a.step == Step::Close && !a.outcome.existing {
            x.modes.attention = a.outcome.summary.needs_attention.clone();
        }
        x.presentation_active
    })
    .unwrap_or(true);
    if presentation {
        // 발표 모드: 결과 카드는 띄우지 않는다(작업 모드 결과 말풍선과 같다 — F-01.15). 패널 한 줄·막대에는 남는다.
        with(|x| x.modes.optimize = None);
        log("optimize-result-not-shown presentation_mode");
        return;
    }
    with(|x| {
        x.modes.preview_gen += 1;
        x.modes.preview_ctx = None;
        x.modes.optimize = Some(OptimizeCtx::new(
            x.modes.preview_gen,
            OptPhase::Result(Box::new(ResultView { applied: a.clone(), total_phys: total, recheck })),
            None,
        ));
    });
    let shown = render();
    log(&format!("optimize-result-card step={} run={} shown={shown}", a.step.as_str(), a.outcome.run_id));
}

/// 5분 뒤 값 (느린 줄 예약의 응답). 결과 카드가 그 실행을 보이는 중이면 줄을 덧붙이고, 아니면 기록만.
/// 기준 상태 실행(R-048)에 이어진 ① 도 같은 응답을 쓴다.
pub(super) fn on_recheck(run_id: i64, r: RecheckResult) {
    let update = |rc: &mut Recheck| {
        let minutes = match rc {
            Recheck::Waiting { minutes } => *minutes,
            _ => 5,
        };
        *rc = match &r {
            Ok(TrimRecheck::Filled(avail)) | Ok(TrimRecheck::Already(avail)) => Recheck::Filled { minutes, avail: *avail },
            Ok(TrimRecheck::Missed) | Ok(TrimRecheck::NotDue { .. }) => Recheck::Missed { minutes },
            Err(e) => Recheck::Failed { minutes, why: e.message_ko.clone() },
        };
    };
    let card_open = with(|a| match a.modes.optimize.as_mut().map(|c| &mut c.phase) {
        Some(OptPhase::Result(v)) if v.applied.outcome.run_id == run_id => {
            update(&mut v.recheck);
            Some(om::recheck_line(&v.recheck, v.applied.outcome.avail_after, v.total_phys))
        }
        Some(OptPhase::BaselineResult(v)) if matches!(&v.applied.trim, TrimPart::Ran { outcome, .. } if outcome.run_id == run_id) => {
            update(&mut v.recheck);
            Some(om::recheck_line(&v.recheck, v.applied.after().1, v.applied.total_phys_bytes))
        }
        _ => None,
    })
    .flatten();
    log(&format!(
        "optimize-recheck run={run_id} result={:?} card_open={} line={:?}",
        r.as_ref().map_err(|e| (e.code, e.message_ko.clone())),
        card_open.is_some(),
        card_open.clone().flatten()
    ));
    if card_open.is_some() {
        render();
    }
}
