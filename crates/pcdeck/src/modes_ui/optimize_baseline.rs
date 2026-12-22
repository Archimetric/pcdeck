//! 기준 상태로 되돌리기 화면 흐름 (R-048, 03 F-18.11~F-18.14) — 일괄 최적화 카드의 한 갈래. 모두 화면 스레드에서, **앱 상태를
//! 빌리지 않은 채로** 부른다.
//!
//! - 일괄 최적화 카드를 열면 저장한 기준을 함께 묻는다([`request_info`]).
//! - [지금을 기준으로 저장] → 기준이 없으면 바로 저장, 있으면 확인 카드 → [새 기준으로 바꾸기].
//! - [기준 상태로] → **아무것도 실행하지 않고** 미리보기 → 앱 줄을 눌러 체크를 바꿈 → [체크한 앱 닫기] → [`start_run`](느린 줄 —
//!   닫기 대기 + 10초 + ① 10초) → 결과 카드. 실패하면 미리보기를 새로 받아 같은 카드로 돌아온다(래치 없음, 꺼 둔 체크는 유지).
//!
//! **수동 전용(F-18.9)**: `OptimizeCommand::BaselineApply` 를 만드는 곳은 이 파일의 비공개 [`start_run`] 하나이고 부르는 곳은 카드 버튼
//! 처리([`on_button`]) 뿐이다 — `optimize.rs` 의 시험이 앱 크레이트 전체를 훑어 확인한다.

use super::card::CardKind;
use super::flow::{changed, close_card, refresh_state, show_next_bubble};
use super::model::{self, Busy, Tone};
use super::optimize::render;
use super::optimize_baseline_model::{self as bm, BaselineResult, BaselineUi};
use super::optimize_model::{Recheck, minutes_until};
use super::optimize_result::on_recheck;
use super::optimize_state::{OptPhase, OptimizeCtx};
use super::worker::{self, OptimizeResult};
use super::BubbleSpec;
use crate::app::{log, with};
use crate::ui_text;
use pcdeck_core::ipc::optimize::{OptimizeCommand, OptimizePayload};
use pcdeck_core::modes::optimize::{BaselineApplied, TrimPart};

fn unexpected(other: &OptimizePayload) -> String {
    ui_text::format("native.optimize.unexpected_reply", &[("other", &format!("{other:?}"))])
}

/// 카드(`generation`)가 아직 살아 있으면 기준 쪽 값을 고친다. 반환: 고쳤는가.
fn update(generation: u64, f: impl FnOnce(&mut OptimizeCtx) -> bool) -> bool {
    with(|a| a.modes.optimize.as_mut().filter(|c| c.generation == generation).is_some_and(f)) == Some(true)
}

// ---------------------------------------------------------------- 저장한 기준

/// 저장한 기준을 묻는다(빠른 줄).
pub(super) fn request_info(generation: u64) {
    worker::submit_optimize(
        OptimizeCommand::BaselineInfo,
        Box::new(move |r| {
            let info = match r {
                Ok(OptimizePayload::BaselineInfo(b)) => Ok(b),
                Ok(other) => Err(unexpected(&other)),
                Err(e) => Err(e.message(ui_text::lang())),
            };
            log(&format!("optimize-baseline-info generation={generation} info={info:?}"));
            let live = update(generation, |c| {
                c.baseline.info = Some(info);
                matches!(c.phase, OptPhase::Preview)
            });
            if live {
                render();
            }
        }),
    );
}

/// 기준 저장 — 프로그램에는 아무 일도 하지 않는다. 저장하는 동안은 "읽는 중" 이라 버튼이 꺼진다.
fn save(generation: u64, replace: bool) {
    update(generation, |c| {
        c.phase = OptPhase::Preview;
        c.baseline.info = None;
        c.baseline.note = None;
        true
    });
    log(&format!("optimize-baseline-save replace={replace}"));
    render();
    worker::submit_optimize(
        OptimizeCommand::BaselineSave { replace },
        Box::new(move |r| {
            let saved = match r {
                Ok(OptimizePayload::BaselineSaved(b)) => Ok(b),
                Ok(other) => Err(unexpected(&other)),
                Err(e) => Err(e.message(ui_text::lang())),
            };
            log(&format!("optimize-baseline-saved result={saved:?}"));
            let failed = saved.is_err();
            let live = update(generation, |c| {
                match saved {
                    Ok(b) => {
                        c.baseline.note = Some((ui_text::text("native.optimize.baseline.saved_now").to_owned(), Tone::Normal));
                        c.baseline.info = Some(Ok(Some(b)));
                    }
                    Err(why) => c.baseline.note = Some((why, Tone::Warn)),
                }
                matches!(c.phase, OptPhase::Preview)
            });
            if failed {
                request_info(generation); // 버튼 상태를 저장된 값에서 다시 정한다
            }
            if live {
                render();
            }
        }),
    );
}

// ---------------------------------------------------------------- 미리보기

/// 기준 상태 미리보기를 (다시) 묻는다. 실행하지 않는다.
fn request_preview(generation: u64) {
    let mut seq = 0;
    let live = update(generation, |c| {
        c.phase = OptPhase::BaselinePreview;
        c.baseline.preview = None;
        c.baseline.seq += 1;
        seq = c.baseline.seq;
        true
    });
    if !live || !render() {
        return;
    }
    worker::submit_optimize(
        OptimizeCommand::BaselinePreview,
        Box::new(move |r| {
            let p = match r {
                Ok(OptimizePayload::BaselinePreview(p)) => Ok(*p),
                Ok(other) => Err(unexpected(&other)),
                Err(e) => Err(e.message(ui_text::lang())),
            };
            let mut what = String::from("stale");
            let live = update(generation, |c| {
                if c.baseline.seq != seq {
                    return false;
                }
                c.baseline.preview = Some(p);
                what = c.baseline.describe();
                c.phase == OptPhase::BaselinePreview
            });
            log(&format!("optimize-baseline-preview-ready generation={generation} seq={seq} live={live} {what}"));
            if live {
                render();
            }
        }),
    );
}

// ---------------------------------------------------------------- 카드 버튼·줄

/// 기준 상태 갈래의 버튼·앱 줄 (`optimize::on_button` 이 넘긴다).
pub(super) fn on_button(id: u8) {
    let Some(Some((generation, phase, masked))) =
        with(|a| a.modes.optimize.as_ref().map(|c| (c.generation, c.phase.clone(), a.presentation_active)))
    else {
        return;
    };
    match (id, phase) {
        (bm::BTN_SAVE, OptPhase::Preview) => {
            let info = with(|a| a.modes.optimize.as_ref().and_then(|c| c.baseline.info.clone())).flatten();
            match info {
                Some(Ok(None)) => save(generation, false),
                Some(Ok(Some(_))) => {
                    update(generation, |c| {
                        c.phase = OptPhase::BaselineReplace;
                        true
                    });
                    render();
                }
                _ => log("optimize-baseline-save-ignored (saved baseline not read yet)"),
            }
        }
        (bm::BTN_REPLACE, OptPhase::BaselineReplace) => save(generation, true),
        (bm::BTN_OPEN, OptPhase::Preview) => {
            update(generation, |c| {
                c.baseline.note = None;
                true
            });
            request_preview(generation);
        }
        (bm::BTN_RUN, OptPhase::BaselinePreview) => {
            match with(|a| a.modes.optimize.as_ref().and_then(|c| c.baseline.runnable(masked))).flatten() {
                Some((token, names)) => start_run(token, names),
                None => log("optimize-baseline-run-ignored (nothing checked, no preview or names hidden)"),
            }
        }
        (line, OptPhase::BaselinePreview) if line >= bm::LINE_FIRST && !masked => {
            if update(generation, |c| c.baseline.toggle(line)) {
                render();
            }
        }
        (id, phase) => log(&format!("optimize-baseline-action-ignored button={id} phase={phase:?}")),
    }
}

// ---------------------------------------------------------------- 실행·결과

/// 실행 요청 (느린 줄). **카드 버튼에서만** 불린다(머리말 "수동 전용").
fn start_run(token: String, names: Vec<String>) {
    log(&format!("optimize-baseline-run-start names={names:?}"));
    let unchecked = with(|a| {
        a.modes.busy = Some(Busy::Baseline);
        a.modes.attention.clear();
        let c = a.modes.optimize.as_mut()?;
        c.phase = OptPhase::BaselineRunning;
        c.note = None;
        c.baseline.note = None;
        Some(c.baseline.unchecked.clone())
    })
    .flatten()
    .unwrap_or_default();
    changed();
    render();
    worker::submit_optimize(
        OptimizeCommand::BaselineApply { preview_token: Some(token), names },
        Box::new(move |r| on_applied(unchecked, r)),
    );
}

fn on_applied(unchecked: std::collections::BTreeSet<String>, r: OptimizeResult) {
    with(|a| a.modes.busy = None);
    let why = match r {
        Ok(OptimizePayload::BaselineApplied(a)) => {
            show_result(*a);
            refresh_state();
            return;
        }
        Ok(other) => unexpected(&other),
        Err(e) => {
            log(&format!("optimize-baseline-run-failed code={:?} msg={}", e.code, e.message_ko));
            e.message(ui_text::lang())
        }
    };
    // 실패(토큰 만료·엔진 바쁨·그 사이 앱이 끝남 등) — 이유를 보이고 미리보기를 새로 받는다. 꺼 둔 체크는 유지한다
    let generation = with(|a| {
        a.modes.preview_gen += 1;
        a.modes.preview_ctx = None;
        let mut c = OptimizeCtx::new(a.modes.preview_gen, OptPhase::BaselinePreview, None);
        c.baseline = BaselineUi {
            unchecked,
            note: Some((ui_text::format("native.optimize.baseline.run_failed", &[("why", &why)]), Tone::Warn)),
            ..BaselineUi::default()
        };
        a.modes.optimize = Some(c);
        a.modes.preview_gen
    });
    if let Some(g) = generation {
        request_preview(g);
        super::optimize::request_previews(g); // [돌아가기] 로 갈 카드
    }
    refresh_state();
}

/// 넘겨받은 앞 실행(F-18.14)의 복구 안내를 거둔다 — 그 실행은 끝나서 [되돌리기] 가 되지 않는다. 실행이 성공했다면 이 내장 모드의
/// 남은 복구 대기는 넘겨받은 것뿐이다(중단된 실행이 있으면 엔진이 바쁨으로 거부했다).
fn forget_replaced_recovery() {
    let showing = with(|a| {
        let m = &mut a.modes;
        let mine = |s: &BubbleSpec| {
            matches!(s, BubbleSpec::Recovery(r) if model::is_optimize_preset(r.preset_id, &r.preset_name, &m.presets, m.optimize_preset_id))
        };
        m.queue.retain(|s| !mine(s));
        let showing = m.bubble_spec.as_ref().is_some_and(mine);
        m.recovery.retain(|r| !model::is_optimize_preset(r.preset_id, &r.preset_name, &m.presets, m.optimize_preset_id));
        showing
    });
    if showing == Some(true) {
        close_card(CardKind::Bubble, "run_replaced");
        show_next_bubble();
    }
}

fn show_result(a: BaselineApplied) {
    let o = &a.close;
    log(&format!(
        "optimize-baseline-applied run={} state={} summary=\"{}\" attention={:?} commit={:?}->{:?} trim={:?} items={:?}",
        o.run_id,
        o.state,
        o.summary.text_ko(),
        o.summary.needs_attention,
        o.commit_before,
        a.after().0,
        match &a.trim {
            TrimPart::Ran { outcome, .. } => format!("run={} {}", outcome.run_id, outcome.summary.text_ko()),
            TrimPart::Skipped(s) => format!("skipped={s:?}"),
        },
        o.summary.items.iter().map(|i| format!("{}:{}:{}", i.target, i.status, i.reason.as_deref().unwrap_or(""))).collect::<Vec<_>>()
    ));
    forget_replaced_recovery();
    let recheck = match &a.trim {
        TrimPart::Ran { outcome, recheck_due_at_ms: Some(due) } => {
            let run_id = outcome.run_id;
            worker::schedule_trim_recheck(run_id, *due, Box::new(move |r| on_recheck(run_id, r)));
            Recheck::Waiting { minutes: minutes_until(*due, pcdeck_core::now_ms()) }
        }
        TrimPart::Ran { .. } => Recheck::Missed { minutes: 5 },
        TrimPart::Skipped(_) => Recheck::NotApplicable,
    };
    let run_id = o.run_id;
    let presentation = with(|x| {
        x.modes.last_line = Some(bm::result_line(&a));
        x.modes.attention = a.close.summary.needs_attention.clone();
        if x.presentation_active {
            x.modes.optimize = None; // 발표 모드: 결과 카드는 띄우지 않는다(①·② 와 같다 — F-01.15)
            return true;
        }
        x.modes.preview_gen += 1;
        x.modes.preview_ctx = None;
        let phase = OptPhase::BaselineResult(Box::new(BaselineResult { applied: a, recheck }));
        x.modes.optimize = Some(OptimizeCtx::new(x.modes.preview_gen, phase, None));
        false
    });
    let shown = presentation == Some(false) && render();
    log(&format!("optimize-baseline-result-card run={run_id} shown={shown}"));
}
