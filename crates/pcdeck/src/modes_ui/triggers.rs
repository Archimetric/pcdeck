//! 트리거 (F-02.14·F-02.16) — 사건을 모아 엔진의 순수 판정(`modes::trigger::decide_apply`·`decide_release`)에 넘기고,
//! 결과대로 "알림만" 말풍선([켜기]/[나중에]) 또는 `countdown_sec` 카운트다운 말풍선([취소])을 줄에 넣는다.
//!
//! 사건(P0 둘 + R7 예약):
//! - **압박 알림**: 알림 엔진이 `pressure_commit` 을 새로 열 때(다시 알림은 아님) — `notify::flow` 가 [`on_pressure_alert`].
//! - **지정 프로그램 시작/종료**: 켜진 모드의 `process_started` 트리거 이름만 본다. 수집기의 프로세스 표본은 기본 60초
//!   간격이라 "시작하면 곧" 에 늦다 — 그래서 감시할 이름이 **하나라도 있을 때만** 2초마다 Toolhelp 이름 목록
//!   (`collector::processes::enumerate`, 프로세스를 열지 않는 읽기 하나)을 떠서 그 이름들이 있는지만 본다. 감시할 이름이
//!   없으면 아무것도 하지 않는다(비용 0). 한 번 뜨는 비용은 `dump` 의 `cost_us` 로 남긴다.
//!   처음 본 이름은 사건 없이 상태만 채운다(앱을 켤 때 이미 떠 있던 프로그램으로 모드가 켜지지 않게).
//!
//! - **모드 예약**(F-15.1, R7-S3): 같은 2초 틱에서 코어 `ScheduleTracker::poll(entries_from_presets(모드 목록), 현지 시각)` 이 낸
//!   `Fired` 마다 **같은 길**(`decide_apply` → 카드 줄)로 보낸다 — 새 자동 전환 동작은 없다(MASTERPLAN-R7 D-5). 카드 제목은
//!   `Fired::card_title`. 현지 시각은 `agenda_ui::now_local`(시험 모드만 시험 명령 `clock …` 으로 주입 — 그때 기록을 새로 시작한다).
//!   예약이 없으면 판정 함수만 돌고 끝난다(목록이 비면 비용 0 에 가깝다).
//!
//! 발표 모드에서는 카운트다운을 "알림만" 으로 낮춘다 — 말풍선이 안 보이는 동안 [취소] 없이 자동 적용되지 않게(F-01.15).
//! 카운트다운 끝의 자동 적용·[취소] 기록은 기존 `ScreenTrigger::Auto` 길(`modes_ui::worker` → 코어 `modes::handler::handle`)이라
//! `trigger_source` 가 `schedule` 이 아니라 `auto` 다. 코어에 출처를 넘기는 `handler::handle_with_auto_source` 가 생겼지만(R7 S4
//! 작업 중 — `docs/r7/S2S3-CORE-RESULT.md` "사양대로 못 했거나 해석한 것" 1) 작업 줄 연결은 이 조각에서 하지 않았다(`docs/r7/S1-RESULT.md`).

use super::{BubbleSpec, flow};
use crate::app::{log, with};
use pcdeck_core::collector::processes;
use pcdeck_core::modes::schedule::{self, Fired, LocalDateTime, ScheduleTracker};
use pcdeck_core::modes::trigger::{TriggerDecision, TriggerEvent, decide_apply, decide_release};
use pcdeck_core::modes::{RunState, TriggerKind};
use std::collections::BTreeMap;
use std::time::Instant;

/// 프로세스 이름 감시 간격 = 주 창 0.5초 틱 × 4 = 2초.
pub const POLL_EVERY_TICKS: u64 = 4;

#[derive(Default, Debug)]
pub struct ProcWatch {
    /// 감시할 실행 파일 이름(소문자) — 켜진 모드의 `process_started` 트리거
    pub names: Vec<String>,
    /// 이름 → 지난번에 실행 중이었나
    pub present: BTreeMap<String, bool>,
    pub polls: u64,
    pub last_cost_us: u128,
    pub max_cost_us: u128,
}

/// 모드 예약 판정 상태 (R7-S3).
#[derive(Default, Debug)]
pub struct SchedWatch {
    pub tracker: ScheduleTracker,
    pub polls: u64,
    pub fired: u64,
    pub last_now: Option<LocalDateTime>,
}

impl SchedWatch {
    /// 시계를 바꿨을 때(시험 모드 시각 주입) — 앞선 실제 시각 기록이 새 시각의 판정을 막지 않게 새로 시작한다.
    pub fn reset(&mut self) {
        self.tracker = ScheduleTracker::new();
    }
}

/// 예약 판정 (2초 틱). 낸 것마다 기존 트리거 길로.
fn poll_schedule() {
    let fired = with(|a| {
        if !a.modes.loaded || a.quitting {
            return None;
        }
        let entries = schedule::entries_from_presets(&a.modes.presets);
        let now = crate::agenda_ui::now_local();
        let w = &mut a.modes.sched;
        w.polls += 1;
        w.last_now = Some(now);
        let f = w.tracker.poll(&entries, now);
        w.fired += f.len() as u64;
        Some((f, now, entries.len()))
    })
    .flatten();
    let Some((fired, now, n)) = fired else { return };
    for f in fired {
        log(&format!(
            "mode-trigger-schedule preset={} at={} before={} alert_at={} late={} entries={n} now={now}",
            f.preset_id,
            schedule::hhmm(f.schedule.at_min()),
            f.schedule.before_min(),
            f.alert_at,
            f.late
        ));
        offer_apply(TriggerEvent::Schedule(&f), None, Some((&f, now)));
    }
}

/// 모드 목록이 바뀌면 감시할 이름을 다시 정한다.
pub fn sync_watch() {
    with(|a| {
        let mut names: Vec<String> = a
            .modes
            .presets
            .iter()
            .filter(|p| p.enabled)
            .flat_map(|p| p.triggers.iter())
            .filter(|t| t.kind == TriggerKind::ProcessStarted)
            .filter_map(|t| t.param.as_deref().map(str::to_ascii_lowercase))
            .collect();
        names.sort();
        names.dedup();
        let w = &mut a.modes.watch;
        if w.names != names {
            w.present.retain(|k, _| names.contains(k));
            crate::app::log(&format!("mode-trigger-watch names={names:?}"));
            w.names = names;
        }
    });
}

/// 주 창 틱에서 2초마다.
pub fn poll() {
    poll_schedule();
    let names = with(|a| if a.modes.loaded && !a.quitting { a.modes.watch.names.clone() } else { Vec::new() }).unwrap_or_default();
    if names.is_empty() {
        return;
    }
    let t0 = Instant::now();
    let procs = match processes::enumerate() {
        Ok(p) => p,
        Err(e) => return log(&format!("mode-trigger-poll-failed err={e}")),
    };
    let cost = t0.elapsed().as_micros();
    let now: Vec<(String, bool)> =
        names.iter().map(|n| (n.clone(), procs.iter().any(|p| p.exe_name.eq_ignore_ascii_case(n)))).collect();
    let events = with(|a| {
        let w = &mut a.modes.watch;
        w.polls += 1;
        w.last_cost_us = cost;
        w.max_cost_us = w.max_cost_us.max(cost);
        let mut ev = Vec::new();
        for (n, is) in now {
            if let Some(&was) = w.present.get(&n)
                && was != is
            {
                ev.push((n.clone(), is));
            }
            w.present.insert(n, is);
        }
        ev
    })
    .unwrap_or_default();
    for (exe, started) in events {
        log(&format!("mode-trigger-process exe={exe} started={started} poll_cost_us={cost}"));
        if started {
            offer_apply(TriggerEvent::ProcessStarted(&exe), Some(&exe), None);
        } else {
            offer_release(&exe);
        }
    }
}

/// `pressure_commit` 알림이 새로 열림.
pub fn on_pressure_alert() {
    offer_apply(TriggerEvent::PressureAlert, None, None);
}

fn already_offered(q: &std::collections::VecDeque<BubbleSpec>, shown: Option<&BubbleSpec>, id: i64) -> bool {
    q.iter().chain(shown).any(|s| match s {
        BubbleSpec::Trigger { preset_id, .. } => *preset_id == id,
        BubbleSpec::Countdown { preset_id, release_run: None, .. } => *preset_id == id,
        _ => false,
    })
}

/// `sched` = 예약이 낸 사건이면 (Fired, 지금 현지 시각) — 카드 제목을 만든다.
fn offer_apply(ev: TriggerEvent<'_>, exe: Option<&str>, sched: Option<(&Fired, LocalDateTime)>) {
    let Some((decisions, presentation)) = with(|a| {
        let m = &a.modes;
        let d: Vec<(i64, String, TriggerDecision)> = m
            .presets
            .iter()
            .map(|p| {
                let active = m
                    .runs
                    .iter()
                    .find(|r| r.run.preset_id == Some(p.id) && r.run.state.blocks_same_preset())
                    .map(|r| r.run.state);
                (p.id, p.name.clone(), decide_apply(p, ev, active))
            })
            .filter(|(id, _, d)| *d != TriggerDecision::Ignore && !already_offered(&m.queue, m.bubble_spec.as_ref(), *id))
            .collect();
        (d, a.presentation_active)
    }) else {
        return;
    };
    for (preset_id, name, d) in decisions {
        log(&format!("mode-trigger-decision event={ev:?} preset={preset_id} decision={d:?} presentation={presentation}"));
        let exe = exe.map(str::to_owned);
        let title = sched.map(|(f, now)| super::model::schedule_title(&name, f.minutes_left(now)));
        match d {
            TriggerDecision::Countdown { sec } if !presentation => {
                flow::enqueue(BubbleSpec::Countdown { preset_id, name, exe, release_run: None, left: sec, sched: title }, true)
            }
            TriggerDecision::Countdown { .. } | TriggerDecision::NotifyOnly => {
                flow::enqueue(BubbleSpec::Trigger { preset_id, name, exe, sched: title }, false)
            }
            TriggerDecision::Ignore => {}
        }
    }
    flow::show_next_bubble();
}

fn offer_release(exe: &str) {
    let Some(Some((run_id, name, d, presentation))) = with(|a| {
        let m = &a.modes;
        let run = m.runs.iter().find(|r| r.run.state == RunState::Active)?;
        let preset = m.presets.iter().find(|p| Some(p.id) == run.run.preset_id)?;
        Some((run.run.id, run.run.preset_name.clone(), decide_release(preset, exe, &run.run), a.presentation_active))
    }) else {
        return;
    };
    log(&format!("mode-release-decision exe={exe} run={run_id} decision={d:?} presentation={presentation}"));
    let preset_id = with(|a| a.modes.current_run().and_then(|r| r.run.preset_id)).flatten().unwrap_or(0);
    match d {
        TriggerDecision::Countdown { sec } if !presentation => flow::enqueue(
            BubbleSpec::Countdown { preset_id, name, exe: Some(exe.to_owned()), release_run: Some(run_id), left: sec, sched: None },
            true,
        ),
        TriggerDecision::Countdown { .. } | TriggerDecision::NotifyOnly => {
            flow::enqueue(BubbleSpec::Release { run_id, name, exe: exe.to_owned() }, false)
        }
        TriggerDecision::Ignore => {}
    }
    flow::show_next_bubble();
}
