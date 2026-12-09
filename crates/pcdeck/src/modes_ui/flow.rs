//! 작업 모드 화면 흐름 — 모두 화면 스레드에서, **앱 상태를 빌리지 않은 채로** 부른다(창을 만들고 옮기는 호출이 있다).
//!
//! - 패널 모드 버튼 → [`open_preview_slot`] → 미리보기 카드("만드는 중" → 내용) → [적용] → [`start_apply`](작업 스레드)
//!   → 결과 말풍선 + 막대 "수업 모드 12분" + 패널 [되돌리기]. 모드가 없거나 할 일이 없으면 "대시보드에서 닫을 프로그램을
//!   먼저 고르세요" 대신 "[수업] 모드에 닫을 프로그램이 아직 없습니다 / 대시보드에서 고르세요" + [고르러 가기](대시보드 작업 모드 탭).
//! - [되돌리기](패널·트레이·말풍선) → [`request_revert`] → 결과 말풍선(F-02.17 `restore_note`), `ask_user` 항목은
//!   [다시 실행]/[건너뛰기] 말풍선을 하나씩.
//! - 시작 시 복구(F-02.13): `recover()` 결과마다 "진행 중이던 모드가 있습니다" + [되돌리기] / [그대로 두기](`can_keep`).
//! - 말풍선은 한 번에 하나, 줄을 선다(카운트다운은 맨 앞). 자리는 막대 → (알림 말풍선) → (패널) → (미리보기) 아래로 쌓는다.
//!   막대가 안 보이면(전체 화면·숨김) 띄우지 않고 기다린다. 발표 모드면 결과 말풍선은 띄우지 않고(막대 색만 — F-01.15)
//!   나머지는 발표 모드가 끝날 때까지 기다린다.

use super::card::{self, BTN_DPI, BTN_TIMEOUT, Card, CardKind, CardWin};
use super::model::{self, Busy, CardText, ModeSlot, Tone};
use super::worker::{self, Job, ModeResult, Unavail};
use super::{BubbleSpec, PreviewCtx, PreviewPhase, notify_listeners};
use crate::app::{self, capture_exclude_for_new_window, log, with};
use crate::links::{self, DashboardTab};
use crate::ui_text;
use crate::win;
use pcdeck_core::home::DataHome;
use pcdeck_core::ipc::modes::{ModeCommand, ModePayload, ScreenTrigger};
use pcdeck_core::modes::{Preset, RunState, TriggerSource};
use windows::Win32::Foundation::RECT;
use windows::Win32::UI::WindowsAndMessaging::{DestroyWindow, IsWindowVisible, KillTimer, SetTimer};

/// 주 창의 카운트다운 타이머 번호(1초).
pub const COUNTDOWN_TIMER: usize = 3;
const COUNTDOWN_MS: u32 = 1000;
const BTN_1: u8 = 1;
const BTN_2: u8 = 2;
const BTN_3: u8 = 3;
/// 결과 말풍선은 손대지 않으면 30초 뒤 닫힌다(알림 말풍선과 같은 값).
const RESULT_AUTO_CLOSE_MS: u32 = 30_000;
/// "알림만" 트리거·해제 제안은 2분 뒤 닫힌다(아무것도 하지 않음).
const OFFER_AUTO_CLOSE_MS: u32 = 120_000;
/// 최근 실행 몇 개를 읽어 두나 (막대·패널은 가장 최근 진행 중인 것만 쓴다).
const RUNS_LIMIT: u32 = 10;

// ---------------------------------------------------------------- 시작·상태 갱신

/// 시작 때 한 번 (막대를 만든 뒤). 안전 모드면 엔진을 만들지 않는다(`mod.rs` 머리말).
pub fn init(home: &DataHome, safe_mode: bool, done_msg: u32) {
    if safe_mode {
        // 엔진은 없지만 요청에는 답해야 한다(대시보드의 동작 요청 → LOCAL_REFUSED, 같은 응답 경로)
        worker::set_done_msg(done_msg);
        worker::set_unavailable(Some(Unavail::SafeMode));
        log("mode-engine not started (safe mode - no engine or triggers)");
        return;
    }
    if !worker::start(home, done_msg) {
        return;
    }
    worker::submit(Job::Recover, Box::new(on_recover));
    worker::ack_settings(); // 시작 때의 설정 적용(apply_settings "startup")은 엔진보다 먼저라 여기서 한 번
    refresh_state();
}

fn on_recover(r: ModeResult) {
    match r {
        Ok(ModePayload::Recovery(items)) => {
            log(&format!(
                "mode-recovery items={} [{}]",
                items.len(),
                items
                    .iter()
                    .map(|i| format!("run={} name={} found={} done={} uncertain={} interrupted={} can_keep={}", i.run_id, i.preset_name, i.found_state, i.done_count, i.uncertain_count, i.interrupted_count, i.can_keep))
                    .collect::<Vec<_>>()
                    .join("; ")
            ));
            with(|a| a.modes.recovery = items.clone());
            for it in items {
                enqueue(BubbleSpec::Recovery(it), false);
            }
            show_next_bubble();
        }
        Ok(other) => log(&format!("mode-recovery unexpected={other:?}")),
        Err(e) => log(&format!("mode-recovery-failed code={:?} msg={}", e.code, e.message_ko)),
    }
    refresh_state();
}

/// 모드 목록·최근 실행을 다시 읽는다(상태를 바꾸는 요청이 끝날 때마다).
pub fn refresh_state() {
    if worker::unavailable().is_some() {
        return;
    }
    worker::submit(
        Job::Command(ModeCommand::List),
        Box::new(|r| {
            if let Ok(ModePayload::Presets(p)) = r {
                with(|a| a.modes.presets = p);
                changed();
            }
        }),
    );
    worker::submit(
        Job::Command(ModeCommand::Runs { limit: RUNS_LIMIT }),
        Box::new(|r| {
            if let Ok(ModePayload::Runs { runs, recovery, busy_run }) = r {
                with(|a| {
                    let m = &mut a.modes;
                    m.runs = runs;
                    m.recovery = recovery;
                    m.loaded = true;
                    // "직접 확인"(F-02.6) = 지금 적용된 실행의 적용 결과에서 — 다시 시작해도 같은 표시
                    m.attention = match m.current_run() {
                        Some(r) if r.run.state == RunState::Active => r.apply.needs_attention.clone(),
                        _ => Vec::new(),
                    };
                    if busy_run.is_none() && !worker::slow_busy() {
                        m.busy = None;
                    }
                });
                changed();
            }
        }),
    );
}

/// 막대·패널·트레이 다시 그리기 + 대시보드 알림 + 트리거 감시 대상 갱신.
pub fn changed() {
    super::triggers::sync_watch();
    app::refresh();
    notify_listeners();
}

// ---------------------------------------------------------------- 미리보기

fn slot_label(slot: ModeSlot, presets: &[Preset]) -> String {
    match slot {
        ModeSlot::Builtin(kind) => {
            model::builtin_label(kind).to_owned()
        }
        ModeSlot::Custom(id) => presets.iter().find(|p| p.id == id).map(|p| p.name.clone()).unwrap_or_default(),
    }
}

/// 패널 모드 버튼 (F-02.3 — 아무것도 실행하지 않고 미리보기부터).
pub fn open_preview_slot(slot: ModeSlot) {
    let Some((preset, label)) =
        with(|a| (model::preset_for(&a.modes.presets, slot).cloned(), slot_label(slot, &a.modes.presets)))
    else {
        return;
    };
    let name = preset.as_ref().map(|p| p.name.clone()).unwrap_or(label);
    open_preview(Some(slot), preset, name, ScreenTrigger::Manual);
}

/// 알림에서 [켜기] (트리거 "알림만" — 토큰이 필요한 `alert_click`).
pub fn open_preview_preset(preset_id: i64, trigger: ScreenTrigger) {
    let preset = with(|a| a.modes.presets.iter().find(|p| p.id == preset_id).cloned()).flatten();
    let name = preset.as_ref().map(|p| p.name.clone()).unwrap_or_else(|| ui_text::text("native.modes.fallback_name").into());
    open_preview(None, preset, name, trigger);
}

fn loading_card(name: &str) -> Card {
    Card::new(
        CardText {
            title: ui_text::format("native.modes.pv.title", &[("t", &model::mode_title(name))]),
            lines: vec![(ui_text::text("native.modes.preview.loading").into(), Tone::Muted)],
        },
        &[(BTN_2, ui_text::text("native.modes.card.cancel"), true)],
    )
}

/// 비어 있는 모드를 눌렀을 때의 카드 (R2c UX-1) — 상태를 먼저 말하고 [고르러 가기] 가 대시보드 작업 모드 탭을 연다.
fn empty_card(name: &str) -> Card {
    Card::new(
        CardText {
            title: model::empty_mode_head(name),
            lines: vec![(model::empty_mode_tail().into(), Tone::Warn), (model::empty_mode_note().into(), Tone::Muted)],
        },
        &[(BTN_3, model::empty_mode_go_label(), true), (BTN_2, ui_text::text("native.modes.card.close"), true)],
    )
}

fn open_preview(slot: Option<ModeSlot>, preset: Option<Preset>, name: String, trigger: ScreenTrigger) {
    let Some(generation) = with(|a| {
        if a.modes.busy.is_some() {
            return None;
        }
        a.modes.preview_gen += 1;
        Some(a.modes.preview_gen)
    })
    .flatten() else {
        log("mode-preview-refused busy (apply or undo in progress)");
        return;
    };
    let empty = preset.as_ref().is_none_or(model::preset_is_empty);
    let ctx = PreviewCtx {
        generation,
        slot,
        preset_id: preset.as_ref().map(|p| p.id),
        name: name.clone(),
        trigger,
        phase: if empty { PreviewPhase::Empty } else { PreviewPhase::Loading },
    };
    with(|a| {
        a.modes.preview_ctx = Some(ctx);
        a.modes.optimize = None; // 같은 카드 자리 — 일괄 최적화 카드는 거둔다
    });
    let card = if empty { empty_card(&name) } else { loading_card(&name) };
    if !put_card(CardKind::Preview, card, None) {
        with(|a| a.modes.preview_ctx = None);
        return;
    }
    log(&format!(
        "mode-preview-open generation={generation} slot={slot:?} preset={:?} name={name} trigger={} empty={empty}",
        preset.as_ref().map(|p| p.id),
        model::trigger_name(trigger)
    ));
    if empty {
        log(&format!("mode-preview-empty text=\"{}\"", model::empty_mode_sentence(&name)));
    }
    let Some(p) = preset.filter(|_| !empty) else { return };
    worker::submit(Job::Command(ModeCommand::Preview { preset_id: p.id }), Box::new(move |r| on_preview(generation, &name, r)));
}

fn on_preview(generation: u64, name: &str, r: ModeResult) {
    let Some(masked) = with(|a| {
        let live = a.modes.preview_ctx.as_ref().is_some_and(|c| c.generation == generation);
        live.then_some(a.presentation_active)
    })
    .flatten() else {
        log(&format!("mode-preview-stale generation={generation} (preview already closed)"));
        return;
    };
    let (card, phase) = match r {
        Ok(ModePayload::Preview(p)) => {
            let (text, has_work) = model::preview_text(name, &p, masked);
            log(&format!(
                "mode-preview-ready generation={generation} preset={} close={} throttle={} keep_awake={} cloud={:?} freed_commit={} has_work={has_work} targets={:?} skipped={:?}",
                p.plan.preset_id,
                p.plan.close_count(),
                p.plan.throttle_count(),
                p.plan.keep_awake(),
                p.plan.cloud_targets(),
                p.plan.expected_freed_commit(),
                model::preview_targets(&p),
                p.plan
                    .actions
                    .iter()
                    .filter(|a| a.status != pcdeck_core::modes::ActionStatus::Pending)
                    .map(|a| format!("{}:{}:{}", a.target, a.status, a.reason.unwrap_or("")))
                    .collect::<Vec<_>>()
            ));
            (Card::new(text, &[(BTN_1, ui_text::text("native.modes.card.apply"), has_work), (BTN_2, ui_text::text("native.modes.card.cancel"), true)]), PreviewPhase::Ready { token: p.token.clone(), has_work })
        }
        Ok(other) => {
            log(&format!("mode-preview unexpected={other:?}"));
            return;
        }
        Err(e) => (
            Card::new(
                CardText {
                    title: ui_text::format("native.modes.pv.title", &[("t", &model::mode_title(name))]),
                    lines: vec![(e.message(ui_text::lang()), Tone::Warn)],
                },
                &[(BTN_2, ui_text::text("native.modes.card.close"), true)],
            ),
            PreviewPhase::Error,
        ),
    };
    with(|a| {
        if let Some(c) = a.modes.preview_ctx.as_mut() {
            c.phase = phase;
        }
    });
    put_card(CardKind::Preview, card, None);
}

fn apply_from_preview() {
    let ctx = with(|a| a.modes.preview_ctx.clone()).flatten();
    let Some(PreviewCtx { phase: PreviewPhase::Ready { token, has_work: true }, preset_id: Some(id), name, trigger, .. }) = ctx
    else {
        log("mode-apply-ignored (preview not ready or nothing to do)");
        return;
    };
    close_card(CardKind::Preview, "apply");
    start_apply(id, name, Some(token), trigger);
}

// ---------------------------------------------------------------- 적용·되돌리기

/// 적용 요청 (작업 스레드). 토큰 없음 = 자동 적용(카운트다운이 확인).
pub fn start_apply(preset_id: i64, name: String, token: Option<String>, trigger: ScreenTrigger) {
    with(|a| {
        a.modes.busy = Some(Busy::Applying(name.clone()));
        a.modes.attention.clear();
    });
    log(&format!("mode-apply-start preset={preset_id} name={name} trigger={}", model::trigger_name(trigger)));
    changed();
    worker::submit(
        Job::Command(ModeCommand::Apply { preset_id, preview_token: token, trigger }),
        Box::new(move |r| on_apply_result(&name, &r, true)),
    );
}

/// 카운트다운이 낸 사건의 출처 — 예약 카드(`sched` 제목이 있음)면 `Schedule`, 그 밖은 `Auto`(코어 `trigger::auto_source` 와 같은 갈래).
pub fn countdown_source(sched: Option<&str>) -> TriggerSource {
    if sched.is_some() { TriggerSource::Schedule } else { TriggerSource::Auto }
}

/// 카운트다운 끝의 자동 적용(토큰 없음 — `ScreenTrigger::Auto`). 기록 출처는 `src`(R7 S4 — 예약이면 `schedule`).
fn start_auto_apply(preset_id: i64, name: String, src: TriggerSource) {
    with(|a| {
        a.modes.busy = Some(Busy::Applying(name.clone()));
        a.modes.attention.clear();
    });
    log(&format!("mode-apply-start preset={preset_id} name={name} trigger=auto source={}", src.as_str()));
    changed();
    worker::submit(
        Job::CountdownCommand(ModeCommand::Apply { preset_id, preview_token: None, trigger: ScreenTrigger::Auto }, src),
        Box::new(move |r| on_apply_result(&name, &r, true)),
    );
}

/// 적용 결과 처리. `bubble` = 결과 말풍선을 띄울까(대시보드가 보낸 적용은 대시보드가 결과를 보여 준다).
pub fn on_apply_result(name: &str, r: &ModeResult, bubble: bool) {
    with(|a| a.modes.busy = None);
    match r {
        Ok(ModePayload::Applied(o)) => {
            log(&format!(
                "mode-applied run={} state={} existing={} summary=\"{}\" attention={:?} commit={:?}->{:?} items={:?}",
                o.run_id,
                o.state,
                o.existing,
                o.summary.text_ko(),
                o.summary.needs_attention,
                o.commit_before,
                o.commit_after,
                o.summary.items.iter().map(|i| format!("{}:{}:{}", i.target, i.status, i.reason.as_deref().unwrap_or(""))).collect::<Vec<_>>()
            ));
            let masked = with(|a| {
                if !o.existing {
                    a.modes.attention = o.summary.needs_attention.clone();
                    a.modes.last_line = Some(model::apply_line(o));
                }
                a.presentation_active
            })
            .unwrap_or(true);
            if bubble {
                enqueue(BubbleSpec::Result(model::apply_result(name, o, masked)), false);
            }
        }
        Ok(other) => log(&format!("mode-apply unexpected={other:?}")),
        Err(e) => {
            log(&format!("mode-apply-failed code={:?} msg={}", e.code, e.message_ko));
            if bubble {
                enqueue(
                    BubbleSpec::Result(CardText {
                        title: ui_text::format("native.modes.apply.failed", &[("t", &model::mode_title(name))]),
                        lines: vec![(e.message(ui_text::lang()), Tone::Warn)],
                    }),
                    false,
                );
            }
        }
    }
    show_next_bubble();
    refresh_state();
}

/// [되돌리기] (패널·트레이·시험 제어). 복구 대기 실행이 있으면 그것, 아니면 지금 실행.
pub fn request_revert(source: &str) {
    let target = with(|a| {
        if a.modes.busy.is_some() {
            return None;
        }
        // 이름은 말풍선 제목용 — 일괄 최적화 ② 는 "일괄 최적화 ②"(막대·패널과 같게, R2c-T4 A2)
        let m = &a.modes;
        let name = |id: Option<i64>, n: &str| model::revert_name(id, n, &m.presets, m.optimize_preset_id);
        m.recovery
            .first()
            .map(|r| (r.run_id, name(r.preset_id, &r.preset_name)))
            .or_else(|| m.current_run().map(|r| (r.run.id, name(r.run.preset_id, &r.run.preset_name))))
    })
    .flatten();
    match target {
        Some((run_id, name)) => {
            log(&format!("mode-revert-requested source={source} run={run_id}"));
            start_revert(run_id, name);
        }
        None => log(&format!("mode-revert-ignored source={source} (nothing to undo, or already in progress)")),
    }
}

fn start_revert(run_id: i64, name: String) {
    // 같은 실행의 복구 안내가 줄에 있거나 떠 있으면 거둔다
    let showing_recovery = with(|a| {
        a.modes.queue.retain(|s| !matches!(s, BubbleSpec::Recovery(r) if r.run_id == run_id));
        a.modes.busy = Some(Busy::Reverting(name.clone()));
        matches!(&a.modes.bubble_spec, Some(BubbleSpec::Recovery(r)) if r.run_id == run_id)
    });
    if showing_recovery == Some(true) {
        close_card(CardKind::Bubble, "revert_requested");
    }
    changed();
    worker::submit(Job::Command(ModeCommand::Revert { run_id }), Box::new(move |r| on_revert_result(&name, &r, true)));
}

pub fn on_revert_result(name: &str, r: &ModeResult, bubble: bool) {
    with(|a| a.modes.busy = None);
    match r {
        Ok(ModePayload::Reverted(o)) => {
            log(&format!(
                "mode-reverted run={} state={} already={} in_progress={} summary=\"{}\" restore_note={:?} leftover={} ask_user={:?}",
                o.run_id,
                o.state,
                o.already,
                o.in_progress,
                o.summary.text_ko(),
                o.summary.restore_note,
                o.leftover.len(),
                o.summary.ask_user
            ));
            let masked = with(|a| {
                a.modes.attention.clear();
                a.modes.last_line = Some(model::revert_line(o));
                a.modes.recovery.retain(|x| x.run_id != o.run_id);
                a.presentation_active
            })
            .unwrap_or(true);
            if bubble {
                enqueue(BubbleSpec::Result(model::revert_result(name, o, masked)), false);
            }
            for id in &o.summary.ask_user {
                let target = o.summary.items.iter().find(|i| i.action_id == *id).map(|i| i.target.clone()).unwrap_or_default();
                enqueue(BubbleSpec::Ask { action_id: *id, target }, false);
            }
        }
        Ok(other) => log(&format!("mode-revert unexpected={other:?}")),
        Err(e) => {
            log(&format!("mode-revert-failed code={:?} msg={}", e.code, e.message_ko));
            if bubble {
                enqueue(
                    BubbleSpec::Result(CardText {
                        title: ui_text::format("native.modes.revert.failed", &[("t", &model::mode_title(name))]),
                        lines: vec![(e.message(ui_text::lang()), Tone::Warn)],
                    }),
                    false,
                );
            }
        }
    }
    show_next_bubble();
    refresh_state();
}

fn keep(run_id: i64) {
    worker::submit(
        Job::Command(ModeCommand::Keep { run_id }),
        Box::new(move |r| {
            match &r {
                Ok(ModePayload::Kept(o)) => {
                    log(&format!("mode-kept run={} state={} summary=\"{}\"", o.run_id, o.state, o.summary.text_ko()));
                    with(|a| {
                        a.modes.recovery.retain(|x| x.run_id != run_id);
                        a.modes.last_line = Some(ui_text::format("native.modes.keep.line", &[("s", &model::summary_text(&o.summary))]));
                    });
                }
                Ok(other) => log(&format!("mode-keep unexpected={other:?}")),
                Err(e) => {
                    log(&format!("mode-keep-failed code={:?} msg={}", e.code, e.message_ko));
                    enqueue(
                        BubbleSpec::Result(CardText { title: ui_text::text("native.modes.keep.failed").into(), lines: vec![(e.message(ui_text::lang()), Tone::Warn)] }),
                        false,
                    );
                }
            }
            show_next_bubble();
            refresh_state();
        }),
    );
}

fn relaunch(action_id: i64, target: String) {
    worker::submit(
        Job::Command(ModeCommand::Relaunch { action_id }),
        Box::new(move |r| {
            let masked = with(|a| a.presentation_active).unwrap_or(true);
            let who = model::mask(&target, masked);
            let text = match &r {
                Ok(ModePayload::Relaunched { launched: true }) => CardText {
                    title: ui_text::format("native.modes.relaunch.done", &[("who", &who)]),
                    lines: vec![(ui_text::text("native.modes.note.restore").into(), Tone::Muted)],
                },
                Ok(ModePayload::Relaunched { launched: false }) => CardText {
                    title: ui_text::format("native.modes.relaunch.already", &[("who", &who)]),
                    lines: vec![(ui_text::text("native.modes.relaunch.already_line").into(), Tone::Muted)],
                },
                Ok(other) => CardText { title: ui_text::text("native.modes.card.relaunch").into(), lines: vec![(format!("{other:?}"), Tone::Muted)] },
                Err(e) => CardText {
                    title: ui_text::format("native.modes.relaunch.failed", &[("who", &who)]),
                    lines: vec![(e.message(ui_text::lang()), Tone::Warn)],
                },
            };
            log(&format!("mode-relaunch action={action_id} result={:?}", r.as_ref().map(|_| ()).map_err(|e| e.code)));
            enqueue(BubbleSpec::Result(text), false);
            show_next_bubble();
        }),
    );
}

/// 다른 곳(대시보드)에서 복원 정책 `ask` 항목을 이미 처리했다 — 그 항목의 [다시 실행]/[건너뛰기] 말풍선을 줄에서 빼고,
/// 떠 있으면 닫는다(같은 항목을 두 번 묻지 않는다, R2-T3c).
pub fn forget_ask(action_id: i64) {
    let showing = with(|a| {
        a.modes.queue.retain(|s| !matches!(s, BubbleSpec::Ask { action_id: id, .. } if *id == action_id));
        matches!(&a.modes.bubble_spec, Some(BubbleSpec::Ask { action_id: id, .. }) if *id == action_id)
    });
    if showing == Some(true) {
        close_card(CardKind::Bubble, "ask_resolved_elsewhere");
        show_next_bubble();
    }
}

// ---------------------------------------------------------------- 말풍선 줄

/// 줄에 넣는다(`front` = 맨 앞 — 카운트다운). 발표 모드면 결과는 띄우지 않는다(막대 색만, F-01.15).
pub fn enqueue(spec: BubbleSpec, front: bool) {
    let r = with(|a| {
        if a.presentation_active && matches!(spec, BubbleSpec::Result(_)) {
            return "dropped_presentation";
        }
        if front {
            a.modes.queue.push_front(spec.clone());
        } else {
            a.modes.queue.push_back(spec.clone());
        }
        "queued"
    });
    log(&format!("mode-bubble-{} kind={} front={front}", r.unwrap_or("busy"), spec.kind_name()));
}

fn card_for(spec: &BubbleSpec, masked: bool) -> (Card, Option<u32>) {
    match spec {
        BubbleSpec::Result(t) => (Card::new(t.clone(), &[(BTN_1, ui_text::text("native.modes.card.close"), true)]), Some(RESULT_AUTO_CLOSE_MS)),
        BubbleSpec::Recovery(r) => {
            let mut b = vec![(BTN_1, ui_text::text(if r.can_keep { "native.modes.revert" } else { "native.modes.revert_resume" }), true)];
            if r.can_keep {
                b.push((BTN_2, ui_text::text("native.modes.card.keep"), true));
            }
            (Card::new(model::recovery_text(r), &b), None)
        }
        BubbleSpec::Ask { target, .. } => (Card::new(model::ask_text(target, masked), &[(BTN_1, ui_text::text("native.modes.card.relaunch"), true), (BTN_2, ui_text::text("native.modes.card.skip"), true)]), None),
        BubbleSpec::Trigger { name, exe, sched, .. } => {
            let on = ui_text::format("native.modes.card.turn_on", &[("t", &model::mode_title(name))]);
            let text = match sched {
                Some(title) => model::schedule_text(title),
                None => model::trigger_text(name, exe.as_deref(), masked),
            };
            (Card::new(text, &[(BTN_1, on.as_str(), true), (BTN_2, ui_text::text("native.modes.card.later"), true)]), Some(OFFER_AUTO_CLOSE_MS))
        }
        BubbleSpec::Release { name, exe, .. } => {
            let off = ui_text::format("native.modes.card.turn_off", &[("t", &model::mode_title(name))]);
            (Card::new(model::release_text(name, exe, masked), &[(BTN_1, off.as_str(), true), (BTN_2, ui_text::text("native.modes.card.later"), true)]), Some(OFFER_AUTO_CLOSE_MS))
        }
        BubbleSpec::Countdown { name, exe, release_run, left, sched, .. } => {
            let mut text = model::countdown_text(name, *left, release_run.is_some(), exe.as_deref(), masked);
            if let Some(title) = sched {
                // 예약이 낸 카운트다운: 이유 줄 = 예약 카드 제목 (메모리 부족 문장이 아니다)
                text.lines[0] = (title.clone(), model::Tone::Normal);
            }
            (Card::new(text, &[(BTN_1, ui_text::text("native.modes.card.cancel"), true)]), None)
        }
    }
}

/// 줄 맨 앞 말풍선을 띄울 수 있으면 띄운다.
pub fn show_next_bubble() {
    let next = with(|a| {
        if a.modes.bubble.is_some() || a.quitting || a.safe_mode() || a.presentation_active {
            return None;
        }
        let visible = a.bar.as_ref().is_some_and(|b| unsafe { IsWindowVisible(b.hwnd) }.as_bool());
        if !visible {
            return None;
        }
        let spec = a.modes.queue.pop_front()?;
        a.modes.bubble_spec = Some(spec.clone());
        Some((spec, a.presentation_active))
    })
    .flatten();
    let Some((spec, masked)) = next else { return };
    let (card, auto) = card_for(&spec, masked);
    if !put_card(CardKind::Bubble, card, auto) {
        with(|a| {
            a.modes.bubble_spec = None;
            a.modes.queue.push_front(spec);
        });
        return;
    }
    if matches!(spec, BubbleSpec::Countdown { .. }) {
        unsafe {
            SetTimer(Some(app::main_hwnd()), COUNTDOWN_TIMER, COUNTDOWN_MS, None);
        }
    }
    log(&format!("mode-bubble-shown kind={}", spec.kind_name()));
}

// ---------------------------------------------------------------- 카드 창

/// 카드를 띄우거나(없으면 만들고) 내용을 바꾼다. 막대가 안 보이면 false. 긴 줄은 카드 너비에서 줄바꿈한다
/// (`card::layout_measured` — 실제 글꼴로 잰다, 잘리지 않게).
pub(super) fn put_card(kind: CardKind, card: Card, auto_close: Option<u32>) -> bool {
    let Some(Some((pill, dpi, hinst, existing))) = with(|a| {
        let b = a.bar.as_ref()?;
        if !unsafe { IsWindowVisible(b.hwnd) }.as_bool() || a.quitting {
            return None;
        }
        let existing = a.modes.card_mut(kind).as_ref().map(|c| (c.hwnd, c.dpi));
        Some((b.geometry.pill_rect(), b.geometry.dpi, a.hinst, existing))
    }) else {
        log(&format!("mode-card-skipped kind={kind:?} (bar not visible)"));
        return false;
    };
    let w = pill.right - pill.left;
    let layout = card::layout_measured(dpi, w, &card);
    let text = card.accessible_text(kind);
    let wrapped = layout.multi.iter().filter(|m| **m).count();
    let hwnd = match existing {
        Some((hwnd, old_dpi)) if old_dpi == dpi => {
            with(|a| {
                if let Some(c) = a.modes.card_mut(kind).as_mut() {
                    c.card = card;
                    c.layout = layout;
                }
            });
            hwnd
        }
        _ => {
            if existing.is_some() {
                close_card(kind, "dpi_changed_recreate");
            }
            let rect = RECT { left: pill.left, top: pill.bottom, right: pill.left + w, bottom: pill.bottom + layout.h };
            let hwnd = match card::create(hinst, kind, &rect, &layout) {
                Ok(h) => h,
                Err(e) => {
                    log(&format!("mode-card-create-failed kind={kind:?} {e}"));
                    return false;
                }
            };
            let aff = capture_exclude_for_new_window(hwnd);
            with(|a| *a.modes.card_mut(kind) = Some(CardWin::new(hwnd, kind, dpi, card, layout)));
            log(&format!("mode-card-created kind={kind:?} hwnd=0x{:x} {} {}", win::raw(hwnd), win::describe_styles(hwnd), aff.describe()));
            hwnd
        }
    };
    crate::bar::set_text_and_redraw(hwnd, &text);
    relayout_cards();
    let fg_before = unsafe { windows::Win32::UI::WindowsAndMessaging::GetForegroundWindow() };
    card::show(hwnd, auto_close);
    let fg_after = unsafe { windows::Win32::UI::WindowsAndMessaging::GetForegroundWindow() };
    let (rk, rbox) = win::region_box(hwnd);
    log(&format!(
        "mode-card-shown kind={kind:?} rect={} rgn_type={rk} rgn_box={} foreground_changed={} wrapped_lines={wrapped} text={text:?}",
        win::rect_str(&win::window_rect(hwnd)),
        win::rect_str(&rbox),
        fg_before != fg_after
    ));
    true
}

pub fn close_card(kind: CardKind, reason: &str) {
    let c = with(|a| {
        if kind == CardKind::Preview {
            a.modes.preview_ctx = None;
            a.modes.optimize = None;
        } else {
            a.modes.bubble_spec = None;
        }
        a.modes.card_mut(kind).take()
    })
    .flatten();
    if let Some(c) = c {
        unsafe {
            let _ = DestroyWindow(c.hwnd);
        }
        log(&format!("mode-card-destroyed kind={kind:?} reason={reason} hwnd=0x{:x}", win::raw(c.hwnd)));
    }
    if kind == CardKind::Bubble {
        unsafe {
            let _ = KillTimer(Some(app::main_hwnd()), COUNTDOWN_TIMER);
        }
    }
    relayout_cards();
}

/// 카드 자리: 막대 아래로 알림 말풍선·패널·미리보기·모드 말풍선 순서로 쌓는다(겹치지 않게). 아래로 쌓아 작업 영역(작업
/// 표시줄 위)을 넘으면 패널 옆에 둔다(R2c-T3a — 일괄 최적화 카드는 키가 커서 패널 아래로는 화면 밖으로 나간다).
pub fn relayout_cards() {
    let plan = with(|a| {
        let b = a.bar.as_ref()?;
        let pill = b.geometry.pill_rect();
        let gap = win::px(b.geometry.dpi, 6.0);
        let mut below = pill.bottom;
        if let Some(n) = &a.bubble {
            below = below.max(win::window_rect(n.hwnd).bottom);
        }
        let panel = a.panel.as_ref().map(|p| win::window_rect(p.hwnd));
        if let Some(p) = panel {
            below = below.max(p.bottom);
        }
        // R7 S6: 막대가 놓인 모니터의 작업 영역(막대를 다른 모니터·띠로 놓아도 카드가 따라간다)
        let work = crate::bar::monitor_of(Some(b.geometry.bar_rect())).map(|m| m.2);
        let cards: Vec<_> = [CardKind::Preview, CardKind::Bubble]
            .into_iter()
            .filter_map(|k| a.modes.card_mut(k).as_ref().map(|c| (c.hwnd, c.layout.clone())))
            .collect();
        let sizes: Vec<(i32, i32)> = cards.iter().map(|(_, l)| (l.w, l.h)).collect();
        let rects = card::stack_rects(pill, below, panel, work, gap, &sizes);
        Some(cards.into_iter().zip(rects).map(|((h, l), r)| (h, r, l)).collect::<Vec<_>>())
    })
    .flatten();
    for (hwnd, r, l) in plan.unwrap_or_default() {
        card::place(hwnd, &r, &l);
    }
}

/// 카드 버튼·시간 초과 (`WM_APP_MODE_UI`).
pub fn on_card_message(wparam: usize) {
    let Some(kind) = CardKind::from_raw(wparam >> 8) else { return };
    let id = (wparam & 0xff) as u8;
    log(&format!("mode-card-action kind={kind:?} button={id}"));
    if kind == CardKind::Preview && with(|a| a.modes.optimize.is_some()) == Some(true) {
        return super::optimize::on_button(id); // 일괄 최적화 카드 (R2c-T3a)
    }
    match kind {
        CardKind::Preview => match id {
            BTN_1 => apply_from_preview(),
            BTN_3 => {
                close_card(CardKind::Preview, "edit");
                crate::app::close_panel("open_dashboard_modes");
                links::open_dashboard(DashboardTab::Modes);
            }
            _ => close_card(CardKind::Preview, if id == BTN_DPI { "dpi_changed" } else { "cancel" }),
        },
        CardKind::Bubble => {
            let Some(spec) = with(|a| a.modes.bubble_spec.clone()).flatten() else { return };
            close_card(CardKind::Bubble, match id {
                BTN_TIMEOUT => "timeout",
                BTN_DPI => "dpi_changed",
                _ => "button",
            });
            if id == BTN_DPI && !matches!(spec, BubbleSpec::Result(_)) {
                enqueue(spec, true); // 다시 띄운다(내용을 잃지 않게)
            } else if id != BTN_TIMEOUT {
                bubble_action(spec, id);
            }
            show_next_bubble();
        }
    }
}

fn bubble_action(spec: BubbleSpec, id: u8) {
    match (spec, id) {
        (BubbleSpec::Recovery(r), BTN_1) => start_revert(r.run_id, r.preset_name),
        (BubbleSpec::Recovery(r), BTN_2) => keep(r.run_id),
        (BubbleSpec::Ask { action_id, target }, BTN_1) => relaunch(action_id, target),
        (BubbleSpec::Trigger { preset_id, .. }, BTN_1) => open_preview_preset(preset_id, ScreenTrigger::AlertClick),
        (BubbleSpec::Release { run_id, name, .. }, BTN_1) => start_revert(run_id, name),
        (BubbleSpec::Countdown { preset_id, sched, .. }, BTN_1) => {
            worker::submit(
                Job::CountdownCommand(ModeCommand::CountdownCancel { preset_id }, countdown_source(sched.as_deref())),
                Box::new(move |r| log(&format!("mode-countdown-cancelled preset={preset_id} recorded={}", r.is_ok()))),
            );
        }
        (s, i) => log(&format!("mode-bubble-dismissed kind={} button={i}", s.kind_name())),
    }
}

/// 주 창 1초 타이머: 카운트다운 (F-02.14 `auto_apply=1`).
pub fn on_countdown_tick() {
    let r = with(|a| match a.modes.bubble_spec.as_mut() {
        Some(BubbleSpec::Countdown { left, .. }) => {
            *left = left.saturating_sub(1);
            Some((a.modes.bubble_spec.clone(), a.presentation_active))
        }
        _ => None,
    })
    .flatten();
    let Some((Some(spec), masked)) = r else {
        unsafe {
            let _ = KillTimer(Some(app::main_hwnd()), COUNTDOWN_TIMER);
        }
        return;
    };
    let BubbleSpec::Countdown { preset_id, name, release_run, left, sched, .. } = &spec else { return };
    if *left == 0 {
        close_card(CardKind::Bubble, "countdown_done");
        log(&format!("mode-countdown-done preset={preset_id} release={release_run:?} schedule={}", sched.is_some()));
        match release_run {
            Some(run_id) => start_revert(*run_id, name.clone()),
            None => start_auto_apply(*preset_id, name.clone(), countdown_source(sched.as_deref())),
        }
        show_next_bubble();
    } else {
        let (card, _) = card_for(&spec, masked);
        put_card(CardKind::Bubble, card, None);
    }
}

// ---------------------------------------------------------------- 막대 보임·발표 모드·종료

/// 막대가 숨거나(전체 화면·숨김) 다시 보일 때.
pub fn on_bar_visibility(visible: bool) {
    if visible {
        show_next_bubble();
        return;
    }
    close_card(CardKind::Preview, "bar_hidden");
    if let Some(spec) = with(|a| a.modes.bubble_spec.clone()).flatten() {
        close_card(CardKind::Bubble, "bar_hidden");
        enqueue(spec, true);
    }
}

/// 발표 모드가 바뀌었으면: 켜짐 → 떠 있는 카드를 거둔다(말풍선은 줄로, 결과는 버림), 꺼짐 → 기다리던 말풍선.
pub fn sync_presentation() {
    let Some((now, before)) = with(|a| {
        let before = a.modes.presentation_seen;
        a.modes.presentation_seen = a.presentation_active;
        (a.presentation_active, before)
    }) else {
        return;
    };
    if now == before {
        return;
    }
    if now {
        close_card(CardKind::Preview, "presentation_mode");
        if let Some(spec) = with(|a| a.modes.bubble_spec.clone()).flatten() {
            close_card(CardKind::Bubble, "presentation_mode");
            if !matches!(spec, BubbleSpec::Result(_)) {
                with(|a| a.modes.queue.push_front(spec));
            }
        }
    } else {
        show_next_bubble();
    }
}

/// 종료 시작(`quit`) — 카드를 닫는다. 작업 스레드는 `after_loop` 에서 [`worker::stop`].
pub fn close_all() {
    close_card(CardKind::Preview, "quit");
    close_card(CardKind::Bubble, "quit");
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn empty_mode_card_states_the_status_first() {
        let c = empty_card("수업");
        assert_eq!(c.text.title, "[수업] 모드에 닫을 프로그램이 아직 없습니다");
        assert_eq!(c.text.lines[0].0, "대시보드에서 고르세요");
        let labels: Vec<(&str, bool)> = c.buttons.iter().map(|b| (b.label.as_str(), b.enabled)).collect();
        assert_eq!(labels, [("고르러 가기", true), ("닫기", true)], "주 버튼이 첫 번째, 닫기 유지");
        assert_eq!(c.buttons[0].id, BTN_3, "[고르러 가기] 는 예전 [편집] 과 같은 대시보드 열기 버튼");
        assert_eq!(c.buttons[1].id, BTN_2);
        let t = c.accessible_text(CardKind::Preview);
        assert!(t.contains("[수업] 모드에 닫을 프로그램이 아직 없습니다 | 대시보드에서 고르세요"), "{t}");
        assert!(!t.contains("편집"), "'편집' 처럼 보이는 문구가 없다: {t}");
        assert_eq!(model::empty_mode_sentence("수업"), "[수업] 모드에 닫을 프로그램이 아직 없습니다 — 대시보드에서 고르세요");
    }

    #[test]
    fn empty_mode_card_uses_real_mode_name() {
        assert_eq!(empty_card("녹화").text.title, "[녹화] 모드에 닫을 프로그램이 아직 없습니다");
        assert_eq!(empty_card("발표 모드").text.title, "[발표] 모드에 닫을 프로그램이 아직 없습니다", "이름이 이미 '모드' 로 끝나면 겹치지 않는다");
        assert_eq!(empty_card("  내 모드  ").text.title, "[내] 모드에 닫을 프로그램이 아직 없습니다");
        assert_eq!(empty_card("").text.title, "[작업] 모드에 닫을 프로그램이 아직 없습니다");
    }

    #[test]
    fn empty_mode_card_fits_bar_width_at_all_dpi() {
        // 제목이 막대 너비(360 DIP) 카드 안에서 한 줄 영역을 넘지 않는지는 레이아웃이 보장한다 — 버튼이 겹치지 않는지만 본다
        for dpi in [96, 120, 144, 192] {
            let c = empty_card("수업");
            let l = card::layout(dpi, win::px(dpi, 360.0), &c);
            assert!(l.buttons[0].1.right <= l.buttons[1].1.left && l.buttons[0].1.left >= 0, "dpi {dpi}");
        }
    }
}
