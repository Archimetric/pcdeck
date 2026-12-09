//! 모드 엔진 반증 시험 (03 §8.4 모드 엔진 행 전부, AC-05·07·08·09, I1~I8) — 가짜 Windows 세계 위에서.
//! 실제 창·프로세스로 하는 시험은 `modes_real.rs`.

mod common;
mod modes_support;

use modes_support::{BALANCED, CloseBehavior, FakeJudge, HIGH_PERF, NORMAL, World};
use pcdeck_core::db::Database;
use pcdeck_core::home::DataHome;
use pcdeck_core::modes::fault::FaultPoint;
use pcdeck_core::modes::os::{IDLE_PRIORITY_CLASS, ModeOs};
use pcdeck_core::modes::plan::PowerNote;
use pcdeck_core::modes::store::{ItemInput, PresetInput};
use pcdeck_core::modes::trigger::{self, TriggerDecision, TriggerEvent};
use pcdeck_core::modes::types::*;
use pcdeck_core::modes::{Engine, ModeError, Requester};
use rusqlite::Connection;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Barrier, Mutex};

const ALPHA: &str = "alpha.exe"; // 닫기 — 순순히 닫힘
const BETA: &str = "beta.exe"; // 닫기 — "저장할까요?" 로 거부
const GAMMA: &str = "gamma.exe"; // 효율 모드
const ONEDRIVE: &str = "OneDrive.exe";

struct Rig {
    home: DataHome,
    world: Arc<World>,
    judge: Arc<FakeJudge>,
}

impl Rig {
    fn new(name: &str) -> Rig {
        Rig { home: common::test_home(name), world: Arc::new(World::new()), judge: Arc::new(FakeJudge::default()) }
    }

    fn engine(&self) -> Engine {
        let db = Database::open(&self.home, "0.2.0-test", pcdeck_core::now_ms()).unwrap();
        Engine::new(db, self.world.clone(), self.judge.clone())
    }

    fn raw(&self) -> Connection {
        Connection::open(self.home.db_path()).unwrap()
    }

    fn count(&self, table: &str) -> i64 {
        self.raw().query_row(&format!("SELECT count(*) FROM {table}"), [], |r| r.get(0)).unwrap()
    }

    fn statuses(&self, run_id: i64) -> Vec<(i64, String, Option<String>)> {
        let c = self.raw();
        let mut s = c.prepare("SELECT seq, status, reason FROM mode_run_actions WHERE run_id = ?1 ORDER BY seq").unwrap();
        s.query_map([run_id], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?))).unwrap().map(Result::unwrap).collect()
    }

    fn run_state(&self, run_id: i64) -> (String, Option<i64>) {
        self.raw()
            .query_row("SELECT state, recovered_at_ms FROM mode_runs WHERE id = ?1", [run_id], |r| Ok((r.get(0)?, r.get(1)?)))
            .unwrap()
    }
}

fn item(t: ItemType, exe: &str) -> ItemInput {
    ItemInput {
        item_type: t,
        exe_name: exe.into(),
        display_name: None,
        exe_path: None,
        custom_args: None,
        restore_policy: RestorePolicy::Relaunch,
        close_timeout_ms: 8000,
        enabled: true,
    }
}

fn preset(name: &str, items: Vec<ItemInput>) -> PresetInput {
    PresetInput {
        id: None,
        name: name.into(),
        kind: PresetKind::Class,
        enabled: true,
        triggers: Vec::new(),
        auto_apply: false,
        countdown_sec: 10,
        power_plan_guid: None,
        keep_awake: false,
        pause_cloud: false,
        items,
    }
}

/// 여섯 동작 전부를 가진 모드: 닫기 2(하나는 거부) · 효율 모드 · 전원 · 절전 방지 · 동기화.
fn full_preset() -> PresetInput {
    PresetInput {
        power_plan_guid: Some(HIGH_PERF.into()),
        keep_awake: true,
        pause_cloud: true,
        ..preset("수업", vec![item(ItemType::CloseApp, ALPHA), item(ItemType::CloseApp, BETA), item(ItemType::ThrottleApp, GAMMA)])
    }
}

fn populate(world: &World) {
    world.spawn(ALPHA, CloseBehavior::Obey);
    world.spawn(BETA, CloseBehavior::Dialog);
    world.spawn(GAMMA, CloseBehavior::Obey);
    world.spawn(ONEDRIVE, CloseBehavior::Obey);
}

fn apply_with_preview(e: &Engine, id: i64) -> pcdeck_core::modes::ApplyOutcome {
    let p = e.preview(id).unwrap();
    e.apply(id, &Requester::user(), Some(&p.token)).unwrap()
}

// ---------------------------------------------------------------- 미리보기·기록 순서

#[test]
fn preview_shows_plan_and_writes_nothing() {
    let rig = Rig::new("modes-preview");
    populate(&rig.world);
    let e = rig.engine();
    let id = e.save_preset(&full_preset()).unwrap();
    let before = (rig.count("mode_runs"), rig.count("mode_run_actions"), rig.count("event_log"));
    let p = e.preview(id).unwrap();
    assert_eq!(before, (rig.count("mode_runs"), rig.count("mode_run_actions"), rig.count("event_log")), "미리보기는 DB 에 쓰지 않는다");
    assert!(rig.world.calls().is_empty(), "미리보기는 OS 를 바꾸지 않는다");
    assert_eq!(p.plan.close_count(), 2);
    assert_eq!(p.plan.throttle_count(), 1);
    assert!(p.plan.keep_awake());
    assert_eq!(p.plan.cloud_targets(), vec![ONEDRIVE]);
    assert_eq!(p.plan.power, PowerNote::Change { from: BALANCED.into(), to: HIGH_PERF.into() });
    assert_eq!(p.plan.expected_freed_commit(), 200 * 1024 * 1024);
    assert!(p.warnings.contains(&"닫으면 저장하지 않은 작업이 사라질 수 있습니다"));
    assert!(p.warnings.iter().any(|w| w.starts_with("실험적")));
    assert!(p.commit_now.is_some() && !p.token.is_empty());
}

#[test]
fn ac05_interrupt_before_first_action_leaves_run_and_three_pending_rows() {
    let rig = Rig::new("modes-ac05");
    for n in ["a1.exe", "a2.exe", "a3.exe"] {
        rig.world.spawn(n, CloseBehavior::Obey);
    }
    let e = rig.engine().with_fault_hook(Box::new(|p| p == FaultPoint::BeforeAction(1)));
    let id = e
        .save_preset(&preset("셋", vec![item(ItemType::CloseApp, "a1.exe"), item(ItemType::CloseApp, "a2.exe"), item(ItemType::CloseApp, "a3.exe")]))
        .unwrap();
    assert_eq!(e.apply(id, &Requester::auto(), None).unwrap_err(), ModeError::Interrupted);
    drop(e);
    // "재시작" 전 DB 그대로: 실행 1 + 대기 3 (I1 — 실행 전에 모두 기록됨)
    let c = rig.raw();
    let (runs, state): (i64, String) =
        c.query_row("SELECT count(*), max(state) FROM mode_runs", [], |r| Ok((r.get(0)?, r.get(1)?))).unwrap();
    assert_eq!((runs, state.as_str()), (1, "applying"));
    let pending: i64 = c
        .query_row(
            "SELECT count(*) FROM mode_run_actions WHERE status='pending' AND before_state_json <> '' AND executed_at_ms IS NULL",
            [],
            |r| r.get(0),
        )
        .unwrap();
    assert_eq!(pending, 3);
    assert!(rig.world.calls().is_empty(), "첫 동작 전이라 OS 는 그대로");
    assert_eq!(rig.world.count("a1.exe") + rig.world.count("a2.exe") + rig.world.count("a3.exe"), 3);
}

// ---------------------------------------------------------------- 정상 적용·되돌리기

#[test]
fn full_apply_then_revert_twice_is_idempotent_and_restores_everything() {
    let rig = Rig::new("modes-full");
    populate(&rig.world);
    let initial = rig.world.fingerprint();
    let gamma_pid = rig.world.by_name(GAMMA)[0].pid;
    let beta_pid = rig.world.by_name(BETA)[0].pid;
    let e = rig.engine();
    let id = e.save_preset(&full_preset()).unwrap();

    let out = apply_with_preview(&e, id);
    assert_eq!(out.state, RunState::Active);
    assert!(!out.existing);
    assert_eq!(out.summary.text_ko(), "성공 5 · 거부 1 · 실패 0 · 건너뜀 0");
    assert_eq!(out.summary.needs_attention, vec![BETA.to_owned()], "막대 '직접 확인' 대상");
    assert!(out.commit_before.unwrap() > out.commit_after.unwrap(), "F-02.10 전후 커밋");
    assert!(out.avail_before.is_some() && out.avail_after.is_some());
    let st = rig.statuses(out.run_id);
    assert_eq!(st[1], (2, "refused".into(), Some("dialog_suspected".into())), "AC-06 거부 + 이유");
    assert!(rig.world.proc(beta_pid).is_some(), "I5: 거부된 프로그램은 살아 있다");
    assert_eq!(rig.world.count(ALPHA), 0);
    assert_eq!(rig.world.proc(gamma_pid).unwrap().throttle.priority, IDLE_PRIORITY_CLASS);
    assert_eq!(rig.world.active_scheme().unwrap(), HIGH_PERF);
    assert!(rig.world.awake.lock().unwrap().contains(&out.run_id));
    assert_eq!(rig.world.count(ONEDRIVE), 0);
    let (refused, failed, freed): (i64, i64, i64) = rig
        .raw()
        .query_row(
            "SELECT r.refused_count, r.failed_count, (SELECT commit_freed_bytes FROM mode_run_actions WHERE run_id=r.id AND seq=1) FROM mode_runs r WHERE id=?1",
            [out.run_id],
            |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)),
        )
        .unwrap();
    assert_eq!((refused, failed, freed), (1, 0, 100 * 1024 * 1024));

    // 되돌리기 1회차
    let calls_before = rig.world.calls().len();
    let r1 = e.revert(out.run_id, &Requester::user()).unwrap();
    assert_eq!(r1.state, RunState::Reverted);
    assert!(!r1.already);
    assert_eq!(r1.summary.text_ko(), "성공 5 · 거부 0 · 실패 0 · 건너뜀 1");
    assert!(r1.summary.restore_note.unwrap().contains("이전 작업 내용이 돌아오는지는 각 프로그램에 따라 다릅니다"));
    // I4: seq 역순 (동기화 → 절전 → 전원 → 효율 → 닫기)
    let revert_calls: Vec<String> = rig.world.calls()[calls_before..].to_vec();
    let order: Vec<&str> = revert_calls.iter().map(|c| c.split(':').next().unwrap()).collect();
    assert_eq!(order, vec!["cloud_start", "awake", "power", "throttle", "launch"], "{revert_calls:?}");
    assert_eq!(rig.world.fingerprint(), initial, "모든 것이 적용 전으로");

    // 되돌리기 2회차 (AC-07) — 아무것도 하지 않고 같은 결과
    let calls_mid = rig.world.calls().len();
    let r2 = e.revert(out.run_id, &Requester::user()).unwrap();
    assert!(r2.already);
    assert_eq!(r2.state, RunState::Reverted);
    assert_eq!(r2.summary, r1.summary);
    assert_eq!(rig.world.calls().len(), calls_mid, "두 번째 되돌리기는 OS 를 부르지 않는다");
    assert_eq!(rig.world.active_scheme().unwrap(), BALANCED, "AC-07 전원 원복");

    // event_log: 행위자와 함께 applied·reverted
    let c = rig.raw();
    let events: Vec<(String, String, String)> = c
        .prepare("SELECT actor, level, detail_json FROM event_log WHERE kind='mode_event' AND run_id=?1 ORDER BY id")
        .unwrap()
        .query_map([out.run_id], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)))
        .unwrap()
        .map(Result::unwrap)
        .collect();
    assert_eq!(events.len(), 2);
    assert!(events[0].2.contains("\"event\":\"applied\"") && events[0].0 == "user" && events[0].1 == "warn");
    assert!(events[1].2.contains("\"event\":\"reverted\""));
    let cloud: i64 = c.query_row("SELECT count(*) FROM event_log WHERE kind='cloud_event'", [], |r| r.get(0)).unwrap();
    assert_eq!(cloud, 2, "stop_client + restart_client");
}

#[test]
fn duplicate_apply_returns_existing_run_even_concurrently() {
    let rig = Rig::new("modes-dup");
    populate(&rig.world);
    let e = Arc::new(rig.engine());
    let id = e.save_preset(&preset("개발", vec![item(ItemType::ThrottleApp, GAMMA)])).unwrap();
    let barrier = Arc::new(Barrier::new(2));
    let handles: Vec<_> = (0..2)
        .map(|_| {
            let (e, b) = (e.clone(), barrier.clone());
            std::thread::spawn(move || {
                b.wait();
                e.apply(id, &Requester::auto(), None).unwrap()
            })
        })
        .collect();
    let outs: Vec<_> = handles.into_iter().map(|h| h.join().unwrap()).collect();
    assert_eq!(outs[0].run_id, outs[1].run_id, "F-02.15 같은 run");
    assert_eq!(outs.iter().filter(|o| o.existing).count(), 1);
    assert_eq!(rig.count("mode_runs"), 1);
    let third = e.apply(id, &Requester::auto(), None).unwrap();
    assert!(third.existing && third.run_id == outs[0].run_id);
    assert_eq!(rig.world.calls().iter().filter(|c| c.starts_with("throttle")).count(), 1, "효율 모드 1번만");
}

#[test]
fn second_mode_is_busy_while_first_is_applying_and_revert_waits() {
    let rig = Rig::new("modes-busy");
    populate(&rig.world);
    let barrier = Arc::new(Barrier::new(2));
    let b2 = barrier.clone();
    let fired = Arc::new(AtomicBool::new(false));
    let f2 = fired.clone();
    let e = Arc::new(rig.engine().with_fault_hook(Box::new(move |p| {
        if p == FaultPoint::AfterPlanRecorded && !f2.swap(true, Ordering::SeqCst) {
            b2.wait(); // 다른 스레드가 시도할 때까지 적용을 붙잡아 둔다
            b2.wait();
        }
        false
    })));
    let one = e.save_preset(&preset("하나", vec![item(ItemType::CloseApp, ALPHA)])).unwrap();
    let two = e.save_preset(&preset("둘", vec![item(ItemType::ThrottleApp, GAMMA)])).unwrap();
    let e1 = e.clone();
    let t = std::thread::spawn(move || e1.apply(one, &Requester::auto(), None).unwrap());
    barrier.wait();
    assert_eq!(e.apply(two, &Requester::auto(), None).unwrap_err(), ModeError::EngineBusy, "I6");
    let run_id = e.busy_run().unwrap();
    assert_eq!(e.revert(run_id, &Requester::user()).unwrap_err(), ModeError::EngineBusy, "적용 중 되돌리기 불가");
    assert!(e.apply(one, &Requester::auto(), None).unwrap().existing, "같은 모드는 진행 중 run 을 돌려준다");
    barrier.wait();
    let out = t.join().unwrap();
    assert_eq!(out.state, RunState::Active);
    assert_eq!(e.busy_run(), None);
    let two_now = e.apply(two, &Requester::auto(), None).unwrap();
    assert_eq!(two_now.state, RunState::Active, "끝난 뒤에는 다른 모드도 적용된다(활성은 여러 개 가능)");
}

// ---------------------------------------------------------------- 반증: 동작 경계마다 중단

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Choice {
    Revert,
    Keep,
}

fn record_points() -> Vec<FaultPoint> {
    let rig = Rig::new("modes-points");
    populate(&rig.world);
    let seen = Arc::new(Mutex::new(Vec::new()));
    let s2 = seen.clone();
    let e = rig.engine().with_fault_hook(Box::new(move |p| {
        s2.lock().unwrap().push(p);
        false
    }));
    let id = e.save_preset(&full_preset()).unwrap();
    let out = e.apply(id, &Requester::auto(), None).unwrap();
    e.revert(out.run_id, &Requester::user()).unwrap();
    let v = seen.lock().unwrap().clone();
    v
}

fn is_revert_point(p: FaultPoint) -> bool {
    matches!(
        p,
        FaultPoint::AfterRevertStarted
            | FaultPoint::BeforeRevertAction(_)
            | FaultPoint::AfterRevertOs(_)
            | FaultPoint::AfterRevertRecorded(_)
            | FaultPoint::BeforeRevertFinalize
    )
}

/// 03 §8.4: 계획 기록 직후, 각 동작 직전·직후(시작 표시 뒤·OS 뒤·기록 뒤), 되돌리기 각 동작 직전·직후에 중단 →
/// 새 엔진(재시작)으로 복구 → 모든 경계에서 "반쯤 적용된" 상태 0. 적용 단계 중단은 [되돌리기]·[그대로 두기→되돌리기]
/// 두 갈래 모두.
#[test]
fn interrupt_at_every_boundary_then_recover_leaves_no_half_applied_state() {
    let points = record_points();
    let apply_points = points.iter().filter(|p| !is_revert_point(**p)).count();
    let revert_points = points.len() - apply_points;
    assert_eq!(apply_points, 1 + 6 * 4 + 1, "계획 기록 직후 + 동작 6개 × 4 경계 + 마무리 직전: {points:?}");
    assert_eq!(revert_points, 1 + 5 * 3 + 1, "되돌리기 시작 + 되돌릴 동작 5개 × 3 경계 + 마무리 직전");

    let mut scenarios = 0;
    for (i, point) in points.iter().copied().enumerate() {
        let choices: &[Choice] = if is_revert_point(point) { &[Choice::Revert] } else { &[Choice::Revert, Choice::Keep] };
        for &choice in choices {
            scenarios += 1;
            let rig = Rig::new(&format!("modes-fault-{i}-{choice:?}"));
            populate(&rig.world);
            let initial = rig.world.fingerprint();
            let fired = Arc::new(AtomicBool::new(false));
            let f2 = fired.clone();
            let e = rig.engine().with_fault_hook(Box::new(move |p| p == point && !f2.swap(true, Ordering::SeqCst)));
            let id = e.save_preset(&full_preset()).unwrap();
            let applied = e.apply(id, &Requester::auto(), None);
            let run_id = if is_revert_point(point) {
                let out = applied.unwrap();
                assert_eq!(e.revert(out.run_id, &Requester::user()).unwrap_err(), ModeError::Interrupted, "{point:?}");
                out.run_id
            } else {
                assert_eq!(applied.unwrap_err(), ModeError::Interrupted, "{point:?}");
                rig.raw().query_row("SELECT id FROM mode_runs", [], |r| r.get(0)).unwrap()
            };
            assert!(fired.load(Ordering::SeqCst));
            // 강제 종료와 같은 효과: 엔진(코어)을 버리고, 코어 스레드가 쥐던 절전 방지는 OS 가 푼다
            drop(e);
            rig.world.core_died();

            // 재시작
            let e2 = rig.engine();
            let items = e2.recover().unwrap();
            assert_eq!(items.len(), 1, "{point:?}: 복구 안내 1건");
            let item = &items[0];
            assert_eq!(item.run_id, run_id);
            assert!(
                rig.statuses(run_id).iter().all(|(_, s, _)| s != "pending"),
                "{point:?}: 복구 뒤 대기 행이 남지 않는다"
            );
            let req = Requester::user();
            if choice == Choice::Keep {
                assert!(item.can_keep);
                let kept = e2.keep(run_id, &req).unwrap();
                assert_eq!(kept.state, RunState::Active, "{point:?}");
                assert!(e2.pending_recovery().unwrap().is_empty());
            }
            let r = e2.revert(run_id, &req).unwrap();
            assert_eq!(r.state, RunState::Reverted, "{point:?} {choice:?}: {:?}", rig.statuses(run_id));
            let (state, recovered) = rig.run_state(run_id);
            assert_eq!(state, "reverted");
            assert!(recovered.is_some(), "{point:?}: recovered_at_ms 기록 (AC-08)");
            for (seq, s, why) in rig.statuses(run_id) {
                assert!(
                    matches!(s.as_str(), "reverted" | "refused" | "skipped") || (s == "failed" && why.as_deref() != Some("interrupted_midway")),
                    "{point:?} {choice:?}: seq {seq} 가 '{s}'({why:?}) 로 남음 — 반쯤 적용"
                );
            }
            assert_eq!(rig.world.fingerprint(), initial, "{point:?} {choice:?}: 세계가 적용 전과 같아야 함");
            assert_eq!(rig.world.count(ALPHA), 1, "{point:?}: 두 번 다시 실행하지 않는다");
            assert_eq!(rig.world.count(BETA), 1, "{point:?}: 거부된 프로그램은 살아 있다(I5)");
            // 다시 되돌려도 아무 일 없음
            let n = rig.world.calls().len();
            assert!(e2.revert(run_id, &req).unwrap().already);
            assert_eq!(rig.world.calls().len(), n);
        }
    }
    assert_eq!(scenarios, 26 * 2 + 17);
}

#[test]
fn ac08_applying_interrupted_recover_revert_sets_recovered_at() {
    let rig = Rig::new("modes-ac08");
    populate(&rig.world);
    let e = rig.engine().with_fault_hook(Box::new(|p| p == FaultPoint::AfterActionRecorded(1)));
    let id = e.save_preset(&full_preset()).unwrap();
    assert_eq!(e.apply(id, &Requester::auto(), None).unwrap_err(), ModeError::Interrupted);
    drop(e);
    rig.world.core_died();
    assert_eq!(rig.world.count(ALPHA), 0, "첫 동작은 끝났다");
    let e2 = rig.engine();
    let items = e2.recover().unwrap();
    assert_eq!((items[0].found_state, items[0].done_count, items[0].interrupted_count), (RunState::Applying, 1, 5));
    let r = e2.revert(items[0].run_id, &Requester::user()).unwrap();
    assert_eq!(r.state, RunState::Reverted);
    assert_eq!(rig.world.count(ALPHA), 1, "완료된 동작이 복원됨");
    let (_, rec) = rig.run_state(items[0].run_id);
    assert!(rec.is_some());
    let recovered: i64 = rig
        .raw()
        .query_row("SELECT count(*) FROM event_log WHERE kind='mode_event' AND detail_json LIKE '%recovered%'", [], |r| r.get(0))
        .unwrap();
    assert_eq!(recovered, 1);
}

#[test]
fn recovery_keep_reacquires_keep_awake_and_active_run_found_at_start_is_offered() {
    let rig = Rig::new("modes-keep");
    populate(&rig.world);
    let e = rig.engine();
    let id = e.save_preset(&full_preset()).unwrap();
    let out = e.apply(id, &Requester::auto(), None).unwrap();
    drop(e);
    rig.world.core_died(); // 모드가 켜진 채 PC·pcdeck 이 꺼졌다
    let e2 = rig.engine();
    let items = e2.recover().unwrap();
    assert_eq!((items.len(), items[0].found_state, items[0].can_keep), (1, RunState::Active, true));
    let kept = e2.keep(out.run_id, &Requester::user()).unwrap();
    assert_eq!(kept.state, RunState::Active);
    assert!(rig.world.awake.lock().unwrap().contains(&out.run_id), "절전 방지를 다시 쥔다");
    assert!(rig.run_state(out.run_id).1.is_some());
    assert!(matches!(e2.keep(out.run_id, &Requester::user()), Err(ModeError::InvalidState(_))), "복구는 한 번");
}

#[test]
fn reverting_found_at_start_cannot_be_kept_only_continued() {
    let rig = Rig::new("modes-reverting");
    populate(&rig.world);
    let e = rig.engine().with_fault_hook(Box::new(|p| p == FaultPoint::AfterRevertRecorded(6)));
    let id = e.save_preset(&full_preset()).unwrap();
    let out = e.apply(id, &Requester::auto(), None).unwrap();
    assert!(e.revert(out.run_id, &Requester::user()).is_err());
    drop(e);
    let e2 = rig.engine();
    let items = e2.recover().unwrap();
    assert_eq!((items[0].found_state, items[0].can_keep), (RunState::Reverting, false));
    assert!(matches!(e2.keep(out.run_id, &Requester::user()), Err(ModeError::InvalidState(_))));
    assert_eq!(e2.revert(out.run_id, &Requester::user()).unwrap().state, RunState::Reverted);
}

#[test]
fn revert_failed_has_two_exits_retry_and_mark_done() {
    let rig = Rig::new("modes-revfail");
    populate(&rig.world);
    let e = rig.engine();
    let id = e.save_preset(&preset("효율", vec![item(ItemType::ThrottleApp, GAMMA), item(ItemType::CloseApp, ALPHA)])).unwrap();
    let out = e.apply(id, &Requester::auto(), None).unwrap();
    let gamma = rig.world.by_name(GAMMA)[0].pid;
    rig.world.procs.lock().unwrap().iter_mut().find(|p| p.pid == gamma).unwrap().throttle_denied = true;
    let r = e.revert(out.run_id, &Requester::user()).unwrap();
    assert_eq!(r.state, RunState::RevertFailed);
    assert_eq!(r.leftover.len(), 1);
    assert_eq!(rig.world.count(ALPHA), 1, "다른 동작은 복원됨");
    // 출구 1: 다시 시도 — 원인이 풀리면 reverted
    rig.world.procs.lock().unwrap().iter_mut().find(|p| p.pid == gamma).unwrap().throttle_denied = false;
    let again = e.revert(out.run_id, &Requester::user()).unwrap();
    assert_eq!(again.state, RunState::Reverted);
    assert_eq!(rig.world.proc(gamma).unwrap().throttle, NORMAL);
    assert_eq!(rig.world.count(ALPHA), 1, "이미 복원한 행은 건너뜀(I4)");

    // 출구 2: 완료로 표시
    let out2 = e.apply(id, &Requester::auto(), None).unwrap();
    rig.world.procs.lock().unwrap().iter_mut().find(|p| p.pid == gamma).unwrap().throttle_denied = true;
    assert_eq!(e.revert(out2.run_id, &Requester::user()).unwrap().state, RunState::RevertFailed);
    let done = e.mark_resolved(out2.run_id, &Requester::user()).unwrap();
    assert_eq!(done.state, RunState::Reverted);
    assert_eq!(done.leftover.len(), 1, "행의 revert_failed 기록은 남는다");
}

// ---------------------------------------------------------------- 보호 (I7) · 닫기 거부 갈래

#[test]
fn ac09_protected_names_are_rejected_at_save_with_reason_and_no_rows() {
    let rig = Rig::new("modes-ac09");
    *rig.judge.names.lock().unwrap() = vec!["explorer.exe".into(), "claude.exe".into()];
    let e = rig.engine();
    for bad in ["explorer.exe", "EXPLORER.EXE", "claude.exe", "pcdeck.exe"] {
        let err = e.save_preset(&preset("나쁜", vec![item(ItemType::CloseApp, bad)])).unwrap_err();
        let ModeError::Invalid(msg) = err else { panic!("{bad}: Invalid 여야 함") };
        let msg = msg.render(pcdeck_core::i18n::Lang::Ko);
        assert!(msg.contains(bad), "이유에 대상 이름: {msg}");
    }
    let err = e
        .save_preset(&PresetInput {
            triggers: vec![Trigger { kind: TriggerKind::ProcessStarted, param: Some("Zoom.exe".into()) }],
            ..preset("트리거", vec![item(ItemType::ThrottleApp, "zoom.exe")])
        })
        .unwrap_err();
    assert!(matches!(err, ModeError::Invalid(m) if m.render(pcdeck_core::i18n::Lang::Ko).contains("트리거")));
    let err = e
        .save_preset(&PresetInput {
            triggers: vec![Trigger { kind: TriggerKind::Schedule, param: None }],
            ..preset("일정", vec![])
        })
        .unwrap_err();
    assert!(matches!(err, ModeError::Invalid(_)), "schedule 은 P1");
    assert_eq!((rig.count("mode_presets"), rig.count("mode_preset_items")), (0, 0), "DB 에 행이 생기지 않는다");
}

#[test]
fn protected_item_inserted_directly_into_db_is_refused_at_execution() {
    let rig = Rig::new("modes-direct");
    rig.world.spawn("explorer.exe", CloseBehavior::Obey);
    let e = rig.engine();
    let id = e.save_preset(&preset("직접", vec![item(ItemType::CloseApp, ALPHA)])).unwrap();
    rig.raw()
        .execute(
            "INSERT INTO mode_preset_items (preset_id, seq, item_type, exe_name) VALUES (?1, 0, 'close_app', 'explorer.exe')",
            [id],
        )
        .unwrap();
    *rig.judge.names.lock().unwrap() = vec!["explorer.exe".into()];
    let out = e.apply(id, &Requester::auto(), None).unwrap();
    let st = rig.statuses(out.run_id);
    assert_eq!(st[0], (1, "refused".into(), Some("PROTECTED_TARGET".into())), "{st:?}");
    assert_eq!(rig.world.count("explorer.exe"), 1);
    assert!(!rig.world.calls().iter().any(|c| c.contains("explorer")), "닫기 요청조차 보내지 않음");
}

#[test]
fn protection_that_appears_between_plan_and_execution_refuses_the_action() {
    let rig = Rig::new("modes-i7");
    let alpha = rig.world.spawn(ALPHA, CloseBehavior::Obey);
    let judge = rig.judge.clone();
    let world = rig.world.clone();
    // 계획 뒤, 실행 직전에 alpha 가 마이크를 켜고(행동 보호) 그 자식으로 보호 대상이 생긴다
    let e = rig.engine().with_fault_hook(Box::new(move |p| {
        if p == FaultPoint::BeforeAction(1) {
            judge.pids.lock().unwrap().insert(alpha);
            world.spawn_child("node.exe", CloseBehavior::NoWindow, alpha);
        }
        false
    }));
    let id = e.save_preset(&preset("i7", vec![item(ItemType::CloseApp, ALPHA)])).unwrap();
    let before = rig.judge.snapshots.load(Ordering::SeqCst);
    let out = e.apply(id, &Requester::auto(), None).unwrap();
    assert_eq!(rig.statuses(out.run_id)[0], (1, "refused".into(), Some("PROTECTED_TARGET".into())));
    assert!(rig.world.proc(alpha).is_some());
    assert!(rig.judge.snapshots.load(Ordering::SeqCst) - before >= 2, "계획 때 + 실행 직전 = 판정 2번 이상");
}

#[test]
fn pid_reuse_between_plan_and_execution_is_not_closed() {
    let rig = Rig::new("modes-pidreuse");
    let alpha = rig.world.spawn(ALPHA, CloseBehavior::Obey);
    let world = rig.world.clone();
    let e = rig.engine().with_fault_hook(Box::new(move |p| {
        if p == FaultPoint::BeforeAction(1) {
            // 원래 alpha 가 끝나고 같은 번호로 다른(같은 이름) 프로세스가 생겼다
            let mut old = world.proc(alpha).unwrap();
            world.vanish_for_test(alpha);
            old.created += 1;
            world.procs.lock().unwrap().push(old);
        }
        false
    }));
    let id = e.save_preset(&preset("재사용", vec![item(ItemType::CloseApp, ALPHA)])).unwrap();
    let out = e.apply(id, &Requester::auto(), None).unwrap();
    assert_eq!(rig.statuses(out.run_id)[0], (1, "skipped".into(), Some("target_gone".into())));
    assert_eq!(rig.world.count(ALPHA), 1, "번호만 같은 새 프로세스는 건드리지 않는다");
    assert!(!rig.world.calls().iter().any(|c| c.starts_with("wm_close")));
}

#[test]
fn refusal_branches_no_window_elevated_timeout_access_denied() {
    let rig = Rig::new("modes-refuse");
    rig.world.spawn("svc.exe", CloseBehavior::NoWindow);
    rig.world.spawn("admin.exe", CloseBehavior::Elevated);
    rig.world.spawn("stubborn.exe", CloseBehavior::Ignore);
    let locked = rig.world.spawn("locked.exe", CloseBehavior::Obey);
    rig.world.procs.lock().unwrap().iter_mut().find(|p| p.pid == locked).unwrap().throttle_denied = true;
    rig.world.spawn(ALPHA, CloseBehavior::Obey);
    let e = rig.engine();
    let id = e
        .save_preset(&preset(
            "거부들",
            vec![
                item(ItemType::CloseApp, "svc.exe"),
                item(ItemType::CloseApp, "admin.exe"),
                item(ItemType::CloseApp, "stubborn.exe"),
                item(ItemType::ThrottleApp, "locked.exe"),
                item(ItemType::CloseApp, "absent.exe"),
                item(ItemType::CloseApp, ALPHA),
            ],
        ))
        .unwrap();
    let out = e.apply(id, &Requester::auto(), None).unwrap();
    let st = rig.statuses(out.run_id);
    let reasons: Vec<(String, Option<String>)> = st.into_iter().map(|(_, s, r)| (s, r)).collect();
    assert_eq!(
        reasons,
        vec![
            ("refused".into(), Some("no_window".into())),
            ("refused".into(), Some("elevated_process".into())),
            ("refused".into(), Some("timeout".into())),
            ("refused".into(), Some("access_denied".into())),
            ("skipped".into(), Some("not_running".into())),
            ("done".into(), None),
        ],
        "나머지 항목은 계속 진행(AC-06)"
    );
    for n in ["svc.exe", "admin.exe", "stubborn.exe", "locked.exe"] {
        assert_eq!(rig.world.count(n), 1, "{n} 살아 있음 — 강제 종료 없음(I5·I8)");
    }
    assert_eq!(out.state, RunState::Active, "부분 실패여도 active (F-02.10)");
    assert_eq!(out.summary.text_ko(), "성공 1 · 거부 4 · 실패 0 · 건너뜀 1");
}

#[test]
fn power_plan_only_when_two_or_more_schemes_and_cloud_skipped_when_not_running() {
    let rig = Rig::new("modes-power1");
    *rig.world.schemes.lock().unwrap() = vec![BALANCED.into()];
    let e = rig.engine();
    let id = e
        .save_preset(&PresetInput { power_plan_guid: Some(HIGH_PERF.into()), pause_cloud: true, ..preset("전원", vec![]) })
        .unwrap();
    let p = e.preview(id).unwrap();
    assert_eq!(p.plan.power, PowerNote::SinglePlanOnly);
    assert!(p.plan.actions.iter().all(|a| a.action_type != ActionType::SetPowerPlan), "구성표 1개면 전원 동작 없음");
    let out = e.apply(id, &Requester::user(), Some(&p.token)).unwrap();
    assert_eq!(rig.statuses(out.run_id), vec![(1, "skipped".into(), Some("not_running".into()))]);
    assert!(!rig.world.calls().iter().any(|c| c.starts_with("power")));
}

// ---------------------------------------------------------------- 미리보기 토큰

#[test]
fn manual_apply_needs_fresh_single_use_preview_token() {
    let rig = Rig::new("modes-token");
    populate(&rig.world);
    let e = rig.engine();
    let id = e.save_preset(&preset("토큰", vec![item(ItemType::ThrottleApp, GAMMA)])).unwrap();
    assert_eq!(e.apply(id, &Requester::user(), None).unwrap_err(), ModeError::PreviewExpired);
    assert_eq!(e.apply(id, &Requester::user(), Some("가짜")).unwrap_err(), ModeError::PreviewExpired);
    let p = e.preview(id).unwrap();
    // 미리보기 뒤 모드가 바뀌면 그 토큰은 무효
    e.save_preset(&PresetInput { id: Some(id), ..preset("토큰2", vec![item(ItemType::ThrottleApp, GAMMA)]) }).unwrap();
    assert_eq!(e.apply(id, &Requester::user(), Some(&p.token)).unwrap_err(), ModeError::PreviewExpired);
    let p2 = e.preview(id).unwrap();
    let out = e.apply(id, &Requester::user(), Some(&p2.token)).unwrap();
    e.revert(out.run_id, &Requester::user()).unwrap();
    assert_eq!(e.apply(id, &Requester::user(), Some(&p2.token)).unwrap_err(), ModeError::PreviewExpired, "한 번만");
    assert_eq!(rig.count("mode_runs"), 1);
}

// ---------------------------------------------------------------- 모드 목록·삭제·후보

#[test]
fn delete_keeps_run_history_and_candidates_mark_protected() {
    let rig = Rig::new("modes-delete");
    populate(&rig.world);
    rig.world.spawn("claude.exe", CloseBehavior::NoWindow);
    *rig.judge.names.lock().unwrap() = vec!["claude.exe".into()];
    let e = rig.engine();
    let id = e.save_preset(&preset("지울것", vec![item(ItemType::ThrottleApp, GAMMA)])).unwrap();
    let out = e.apply(id, &Requester::auto(), None).unwrap();
    assert!(matches!(e.delete_preset(id), Err(ModeError::InvalidState(_))), "적용 중엔 못 지움");
    e.revert(out.run_id, &Requester::user()).unwrap();
    assert!(e.delete_preset(id).unwrap());
    let (pid, name): (Option<i64>, String) =
        rig.raw().query_row("SELECT preset_id, preset_name FROM mode_runs", [], |r| Ok((r.get(0)?, r.get(1)?))).unwrap();
    assert_eq!((pid, name.as_str()), (None, "지울것"));
    assert_eq!(rig.count("mode_preset_items"), 0);
    let c = e.candidates(10).unwrap();
    assert!(c.iter().find(|x| x.exe_name == "claude.exe").unwrap().protected.is_some());
    assert!(c.iter().find(|x| x.exe_name == ALPHA).unwrap().protected.is_none());
    let runs = e.runs(10).unwrap();
    assert_eq!(runs[0].run.state, RunState::Reverted);
    assert!(runs[0].revert.is_some());
}

// ---------------------------------------------------------------- 트리거 판정 (F-02.14·F-02.16)

#[test]
fn trigger_decisions() {
    let rig = Rig::new("modes-trigger");
    let e = rig.engine();
    let notify = e
        .save_preset(&PresetInput {
            triggers: vec![Trigger { kind: TriggerKind::ProcessStarted, param: Some("Zoom.exe".into()) }],
            ..preset("알림만", vec![])
        })
        .unwrap();
    let auto = e
        .save_preset(&PresetInput {
            triggers: vec![Trigger { kind: TriggerKind::Pressure, param: None }, Trigger { kind: TriggerKind::ProcessStarted, param: Some("Zoom.exe".into()) }],
            auto_apply: true,
            countdown_sec: 10,
            ..preset("자동", vec![])
        })
        .unwrap();
    let list = e.presets().unwrap();
    let p_notify = list.iter().find(|p| p.id == notify).unwrap();
    let p_auto = list.iter().find(|p| p.id == auto).unwrap();
    let ev = TriggerEvent::ProcessStarted("zoom.exe");
    assert_eq!(trigger::decide_apply(p_notify, ev, None), TriggerDecision::NotifyOnly, "AC-10 auto_apply=0 은 알림만");
    assert_eq!(trigger::decide_apply(p_auto, ev, None), TriggerDecision::Countdown { sec: 10 }, "AC-10 auto_apply=1 은 10초");
    assert_eq!(trigger::decide_apply(p_auto, TriggerEvent::PressureAlert, None), TriggerDecision::Countdown { sec: 10 });
    assert_eq!(trigger::decide_apply(p_notify, TriggerEvent::PressureAlert, None), TriggerDecision::Ignore);
    assert_eq!(trigger::decide_apply(p_auto, ev, Some(RunState::Active)), TriggerDecision::Ignore, "이미 활성");
    assert_eq!(trigger::decide_apply(p_auto, TriggerEvent::ProcessStarted("obs64.exe"), None), TriggerDecision::Ignore);
    e.countdown_cancelled(auto, TriggerSource::Auto).unwrap();
    let n: i64 = rig.raw().query_row("SELECT count(*) FROM event_log WHERE kind='countdown_cancelled' AND actor='user'", [], |r| r.get(0)).unwrap();
    assert_eq!(n, 1);
    // F-02.16: 자동 적용된 모드의 트리거 프로그램이 끝나면 해제 제안
    let out = e.apply(auto, &Requester::auto(), None);
    assert!(matches!(out, Err(ModeError::PresetEmpty)), "항목 없는 모드는 적용할 것이 없다");
    let run = Run {
        id: 1,
        preset_id: Some(auto),
        preset_name: "자동".into(),
        trigger_source: TriggerSource::Auto,
        requested_by_device_id: None,
        auto_applied: true,
        state: RunState::Active,
        started_at_ms: 0,
        applied_at_ms: Some(0),
        reverted_at_ms: None,
        recovered_at_ms: None,
        commit_before_bytes: None,
        commit_after_bytes: None,
        avail_phys_before_bytes: None,
        avail_phys_after_bytes: None,
        refused_count: 0,
        failed_count: 0,
        note: None,
    };
    assert_eq!(trigger::decide_release(p_auto, "ZOOM.EXE", &run), TriggerDecision::Countdown { sec: 10 });
    assert_eq!(trigger::decide_release(p_auto, "chrome.exe", &run), TriggerDecision::Ignore);
    let manual = Run { trigger_source: TriggerSource::Manual, ..run };
    assert_eq!(trigger::decide_release(p_auto, "zoom.exe", &manual), TriggerDecision::Ignore, "수동 적용은 해제 제안 없음");
}

// ---------------------------------------------------------------- 설정 protected_extra_json (R2-T2b, IF-08)

/// 판정자가 받은 판정 입력을 기록한다(나머지는 [`FakeJudge`] 그대로).
struct RecordingJudge {
    inner: FakeJudge,
    seen: Mutex<Vec<Option<String>>>,
}

impl pcdeck_core::modes::judge::TargetJudge for RecordingJudge {
    fn snapshot(&self, input: &pcdeck_core::modes::judge::JudgeInput) -> Box<dyn pcdeck_core::modes::judge::JudgeSnapshot> {
        self.seen.lock().unwrap().push(input.user_list_json.clone());
        self.inner.snapshot(input)
    }
    fn name_protected(&self, exe_name: &str, input: &pcdeck_core::modes::judge::JudgeInput) -> Option<&'static str> {
        self.inner.name_protected(exe_name, input)
    }
}

/// 03 §4.6 `protected_extra_json`: `config.set` 으로 저장한 값이 엔진의 모든 판정 입력(계획·실행 직전)에 그대로
/// 들어가고, 엔진(소비 모듈 `mode_engine`)이 적용 확인(ack)을 남긴다. 깨진 값(DB 를 손으로 고침)은 ack 하지 않는다.
#[test]
fn protected_extra_json_reaches_every_judgement_and_is_acked_by_the_mode_engine() {
    use pcdeck_core::settings::{ApplyState, store as settings_store};
    let rig = Rig::new("modes-user-list");
    populate(&rig.world);
    let judge = Arc::new(RecordingJudge { inner: FakeJudge::default(), seen: Mutex::new(Vec::new()) });
    let db = Database::open(&rig.home, "0.2.0-test", pcdeck_core::now_ms()).unwrap();
    let e = Engine::new(db, rig.world.clone(), judge.clone());

    let value = r#"["Code","cursor.exe"]"#;
    {
        let c = rig.raw();
        let entry = settings_store::set(&c, "protected_extra_json", value, 10).unwrap();
        assert_eq!((entry.consumer.as_str(), entry.state), ("mode_engine", Some(ApplyState::Pending)));
        assert!(settings_store::set(&c, "protected_extra_json", r#"["C:\x.exe"]"#, 11).is_err(), "경로는 저장 전에 거부");
    }
    assert!(e.ack_settings().unwrap(), "판정 경로가 값을 읽을 수 있으면 ack");
    assert!(!e.ack_settings().unwrap(), "이미 적용됨 — 다시 ack 하지 않는다(event_log 한 줄)");
    let state = settings_store::entry(&rig.raw(), "protected_extra_json").unwrap().state;
    assert!(matches!(state, Some(ApplyState::Applied { ref by, .. }) if by == "mode_engine"), "{state:?}");

    let id = e.save_preset(&preset("목록", vec![item(ItemType::CloseApp, ALPHA), item(ItemType::ThrottleApp, GAMMA)])).unwrap();
    judge.seen.lock().unwrap().clear();
    let out = apply_with_preview(&e, id);
    let seen = judge.seen.lock().unwrap().clone();
    assert_eq!(seen.len(), 1 + 1 + 2, "미리보기 1 + 적용 계획 1 + 실행 직전 2");
    assert!(seen.iter().all(|s| s.as_deref() == Some(value)), "모든 판정에 설정 원문 그대로: {seen:?}");
    e.revert(out.run_id, &Requester::user()).unwrap();

    // 새 값 저장 → 적용(apply)이 ack 한다
    let newer = r#"["Code"]"#;
    settings_store::set(&rig.raw(), "protected_extra_json", newer, 20).unwrap();
    let out = apply_with_preview(&e, id);
    let state = settings_store::entry(&rig.raw(), "protected_extra_json").unwrap().state;
    assert!(matches!(state, Some(ApplyState::Applied { ref by, .. }) if by == "mode_engine"), "적용이 ack: {state:?}");
    e.revert(out.run_id, &Requester::user()).unwrap();

    // DB 를 손으로 고친 깨진 값: 판정 입력에는 그대로 간다(판정자가 모두 보호), ack 는 하지 않는다
    rig.raw()
        .execute(
            "UPDATE settings SET value = '[1]', applied_at_ms = NULL, applied_by = NULL WHERE setting_key = 'protected_extra_json'",
            [],
        )
        .unwrap();
    assert!(!e.ack_settings().unwrap());
    assert_eq!(settings_store::entry(&rig.raw(), "protected_extra_json").unwrap().state, Some(ApplyState::Pending));
}

// ---------------------------------------------------------------- R2-T3c 결함 묶음 회귀 시험

/// 첫 판정을 붙잡아 두는 판정자 — 적용의 계획 판정이 도는 동안(카메라 대기 흉내) 다른 호출이 막히는지 본다.
struct HoldingJudge {
    inner: FakeJudge,
    hold_next: AtomicBool,
    entered: Mutex<std::sync::mpsc::Sender<()>>,
    release: Mutex<std::sync::mpsc::Receiver<()>>,
}

impl pcdeck_core::modes::judge::TargetJudge for HoldingJudge {
    fn snapshot(&self, input: &pcdeck_core::modes::judge::JudgeInput) -> Box<dyn pcdeck_core::modes::judge::JudgeSnapshot> {
        if self.hold_next.swap(false, Ordering::SeqCst) {
            let _ = self.entered.lock().unwrap().send(());
            let _ = self.release.lock().unwrap().recv_timeout(std::time::Duration::from_secs(20));
        }
        self.inner.snapshot(input)
    }
    fn name_protected(&self, exe_name: &str, input: &pcdeck_core::modes::judge::JudgeInput) -> Option<&'static str> {
        self.inner.name_protected(exe_name, input)
    }
}

/// 다른 스레드에서 돌려 `limit` 안에 끝나는지(막히지 않는지) 본다.
fn finishes_within<T: Send + 'static>(limit: std::time::Duration, f: impl FnOnce() -> T + Send + 'static) -> Option<T> {
    let (tx, rx) = std::sync::mpsc::channel();
    std::thread::spawn(move || {
        let _ = tx.send(f());
    });
    rx.recv_timeout(limit).ok()
}

/// ⓑ 적용의 계획 판정은 잠금 밖에서 한다 — 판정이 붙잡혀 있는 동안에도 목록·기록·복구 조회와 미리보기가 바로 답한다.
/// 그동안 되돌리기는 ENGINE_BUSY, 그 모드의 저장·삭제는 거부, 같은 모드의 두 번째 적용은 기다렸다가 같은 실행을 받는다
/// (F-02.15). 기록 후 실행(I1)은 그대로(계획 중에는 아무 행도 없다).
#[test]
fn apply_plans_outside_the_locks_so_reads_are_not_blocked() {
    let rig = Rig::new("modes-t3c-locks");
    populate(&rig.world);
    let (entered_tx, entered_rx) = std::sync::mpsc::channel();
    let (release_tx, release_rx) = std::sync::mpsc::channel();
    let judge = Arc::new(HoldingJudge {
        inner: FakeJudge::default(),
        hold_next: AtomicBool::new(false),
        entered: Mutex::new(entered_tx),
        release: Mutex::new(release_rx),
    });
    let db = Database::open(&rig.home, "0.2.0-test", pcdeck_core::now_ms()).unwrap();
    let e = Arc::new(Engine::new(db, rig.world.clone(), judge.clone()));
    let one = e.save_preset(&preset("하나", vec![item(ItemType::CloseApp, ALPHA)])).unwrap();
    let two = e.save_preset(&preset("둘", vec![item(ItemType::ThrottleApp, GAMMA)])).unwrap();
    // 다른 실행 하나(되돌리기 거부 확인용) — 먼저 적용해 둔다
    let other = e.apply(two, &Requester::auto(), None).unwrap();

    judge.hold_next.store(true, Ordering::SeqCst);
    let e1 = e.clone();
    let applying = std::thread::spawn(move || e1.apply(one, &Requester::auto(), None));
    entered_rx.recv_timeout(std::time::Duration::from_secs(10)).expect("계획 판정에 들어감");

    let fast = std::time::Duration::from_secs(2);
    let e2 = e.clone();
    let reads = finishes_within(fast, move || (e2.presets().unwrap().len(), e2.runs(10).unwrap().len(), e2.pending_recovery().unwrap().len()));
    assert_eq!(reads, Some((2, 1, 0)), "계획 판정 중에도 목록·기록·복구 조회가 바로 답한다");
    let e2 = e.clone();
    assert!(finishes_within(fast, move || e2.preview(two).is_ok()).unwrap(), "미리보기도 막히지 않는다");
    assert_eq!(e.revert(other.run_id, &Requester::user()).unwrap_err(), ModeError::EngineBusy, "I6: 계획 중 되돌리기 불가");
    assert!(
        matches!(e.save_preset(&PresetInput { id: Some(one), ..preset("하나2", vec![item(ItemType::CloseApp, ALPHA)]) }), Err(ModeError::InvalidState(_))),
        "계획 중인 모드는 고칠 수 없다"
    );
    assert!(matches!(e.delete_preset(one), Err(ModeError::InvalidState(_))), "계획 중인 모드는 지울 수 없다");
    assert_eq!(rig.count("mode_runs"), 1, "계획 중에는 아직 아무것도 기록하지 않았다");
    // 같은 모드를 또 누르면 기다렸다가 같은 실행을 받는다
    let e3 = e.clone();
    let same = std::thread::spawn(move || e3.apply(one, &Requester::auto(), None));
    std::thread::sleep(std::time::Duration::from_millis(100));
    release_tx.send(()).unwrap();
    let first = applying.join().unwrap().unwrap();
    let second = same.join().unwrap().unwrap();
    assert_eq!(first.state, RunState::Active);
    assert!(!first.existing && second.existing && second.run_id == first.run_id, "F-02.15");
    assert_eq!(rig.count("mode_runs"), 2);
    assert_eq!(rig.world.calls().iter().filter(|c| c.starts_with("wm_close")).count(), 1, "닫기는 한 번");
    // 계획 자리는 비워졌다 — 되돌리기·저장이 다시 된다
    e.revert(first.run_id, &Requester::user()).unwrap();
    e.save_preset(&PresetInput { id: Some(one), ..preset("하나2", vec![item(ItemType::CloseApp, ALPHA)]) }).unwrap();
}

/// ⓑ 계획 중 오류가 나도 계획 자리는 비워진다(다음 적용·되돌리기가 영영 막히지 않는다).
#[test]
fn failed_plan_releases_the_planning_slot() {
    let rig = Rig::new("modes-t3c-slot");
    populate(&rig.world);
    let e = rig.engine();
    let id = e.save_preset(&preset("슬롯", vec![item(ItemType::CloseApp, ALPHA)])).unwrap();
    rig.world.fail_processes.store(true, Ordering::SeqCst);
    assert!(matches!(e.apply(id, &Requester::auto(), None), Err(ModeError::Os(_))));
    rig.world.fail_processes.store(false, Ordering::SeqCst);
    let out = e.apply(id, &Requester::auto(), None).unwrap();
    assert_eq!(out.state, RunState::Active, "자리가 남아 있었다면 30초 기다린 뒤 ENGINE_BUSY");
    e.revert(out.run_id, &Requester::user()).unwrap();
}

/// ⓐ3 확인 토큰은 성공한 적용(실행 기록 커밋)에서만 소모된다 — 계획이 실패하면 같은 토큰으로 다시 누를 수 있다.
#[test]
fn preview_token_survives_a_failed_plan_and_is_spent_by_the_successful_apply() {
    let rig = Rig::new("modes-t3c-token");
    populate(&rig.world);
    let e = rig.engine();
    let id = e.save_preset(&preset("토큰", vec![item(ItemType::ThrottleApp, GAMMA)])).unwrap();
    let p = e.preview(id).unwrap();
    rig.world.fail_processes.store(true, Ordering::SeqCst);
    assert!(matches!(e.apply(id, &Requester::user(), Some(&p.token)), Err(ModeError::Os(_))), "계획 실패");
    assert_eq!(rig.count("mode_runs"), 0);
    rig.world.fail_processes.store(false, Ordering::SeqCst);
    let out = e.apply(id, &Requester::user(), Some(&p.token)).expect("같은 토큰으로 다시");
    assert_eq!(out.state, RunState::Active);
    e.revert(out.run_id, &Requester::user()).unwrap();
    assert_eq!(e.apply(id, &Requester::user(), Some(&p.token)).unwrap_err(), ModeError::PreviewExpired, "성공한 뒤에는 한 번만");
    // 다른 실행이 진행 중이라 거부된 적용도 토큰을 쓰지 않는다
    let other = e.save_preset(&preset("다른", vec![item(ItemType::CloseApp, ALPHA)])).unwrap();
    let p2 = e.preview(id).unwrap();
    rig.raw().execute("UPDATE mode_runs SET state = 'reverting' WHERE id = ?1", [out.run_id]).unwrap();
    assert_eq!(e.apply(id, &Requester::user(), Some(&p2.token)).unwrap_err(), ModeError::EngineBusy);
    rig.raw().execute("UPDATE mode_runs SET state = 'reverted' WHERE id = ?1", [out.run_id]).unwrap();
    assert!(e.apply(id, &Requester::user(), Some(&p2.token)).is_ok(), "ENGINE_BUSY 뒤 같은 토큰으로");
    let _ = other;
}

/// ⓐ2 닫기 확보량 = 실제로 끝난 인스턴스의 **실행 직전** 커밋 합. 계획 때 합(미리보기 예상)과 다르다 — 창 없는
/// 같은 이름 인스턴스는 남고, 계획 뒤 커밋이 바뀌었을 수 있다. 전후 커밋(F-02.10)은 따로 기록된다.
#[test]
fn freed_commit_counts_only_instances_that_actually_closed_at_their_execution_time_value() {
    const MIB: i64 = 1024 * 1024;
    let rig = Rig::new("modes-t3c-freed");
    let main = rig.world.spawn(ALPHA, CloseBehavior::Obey);
    let helper = rig.world.spawn(ALPHA, CloseBehavior::Background);
    rig.world.set_commit(helper, 300 * MIB);
    let world = rig.world.clone();
    let db = Database::open(&rig.home, "0.2.0-test", pcdeck_core::now_ms()).unwrap();
    let e = Engine::new(db, rig.world.clone(), rig.judge.clone()).with_fault_hook(Box::new(move |p| {
        if p == FaultPoint::AfterPlanRecorded {
            world.set_commit(main, 150 * MIB); // 계획 뒤, 실행 전에 메모리가 늘었다
        }
        false
    }));
    let id = e.save_preset(&preset("확보", vec![item(ItemType::CloseApp, ALPHA)])).unwrap();
    assert_eq!(e.preview(id).unwrap().plan.expected_freed_commit(), 400 * MIB, "미리보기 = 계획 때 합(예상)");
    let out = e.apply(id, &Requester::auto(), None).unwrap();
    let (freed, after, planned): (Option<i64>, String, String) = rig
        .raw()
        .query_row(
            "SELECT commit_freed_bytes, after_state_json, before_state_json FROM mode_run_actions WHERE run_id = ?1 AND seq = 1",
            [out.run_id],
            |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)),
        )
        .unwrap();
    assert_eq!(freed, Some(150 * MIB), "닫힌 창 있는 인스턴스의 실행 직전 값만 (계획 때 합 400 MiB 아님)");
    assert!(after.contains("\"closed\":1") && after.contains("\"still_running\":1"), "{after}");
    assert!(planned.contains(&format!("\"commit_bytes\":{}", 400 * MIB)), "계획 기록은 그대로: {planned}");
    assert!(rig.world.proc(helper).is_some(), "창 없는 인스턴스는 남았다");
    assert!(out.commit_before.is_some() && out.commit_after.is_some(), "전후 커밋은 따로");
}

/// ⓐ1 되돌리기 요약: 실제로 다시 실행한 것만 성공, 물어보기로 남긴 것은 "물어봄". [다시 실행] 하면 그 행이 성공으로
/// 바뀌고 같은 항목을 다시 묻지 않는다.
#[test]
fn revert_summary_separates_asked_items_and_relaunch_resolves_them() {
    let rig = Rig::new("modes-t3c-ask");
    rig.world.spawn(ALPHA, CloseBehavior::Obey);
    rig.world.spawn("delta.exe", CloseBehavior::Obey);
    let e = rig.engine();
    let mut ask = item(ItemType::CloseApp, "delta.exe");
    ask.restore_policy = RestorePolicy::Ask;
    let id = e.save_preset(&preset("물어봄", vec![item(ItemType::CloseApp, ALPHA), ask])).unwrap();
    let out = e.apply(id, &Requester::auto(), None).unwrap();
    assert_eq!(out.summary.text_ko(), "성공 2 · 거부 0 · 실패 0 · 건너뜀 0");
    let r = e.revert(out.run_id, &Requester::user()).unwrap();
    assert_eq!((r.summary.success, r.summary.asked), (1, 1), "예전 결함: 성공 2");
    assert_eq!(r.summary.text_ko(), "성공 1 · 거부 0 · 실패 0 · 건너뜀 0 · 물어봄 1");
    assert_eq!(r.summary.ask_user.len(), 1);
    assert!(r.summary.restore_note.is_some(), "alpha 는 실제로 다시 실행했다");
    let asked = r.summary.ask_user[0];
    assert!(e.relaunch_asked(asked).unwrap(), "[다시 실행]");
    let again = e.revert(out.run_id, &Requester::user()).unwrap();
    assert!(again.already);
    assert_eq!(again.summary.text_ko(), "성공 2 · 거부 0 · 실패 0 · 건너뜀 0", "다시 실행한 행은 성공으로");
    assert!(again.summary.ask_user.is_empty(), "다시 묻지 않는다");
    assert!(matches!(e.relaunch_asked(asked), Err(ModeError::InvalidState(_))), "한 번 처리한 항목");
    assert_eq!(rig.world.count("delta.exe"), 1);
}

/// ⓐ1 같은 유형: 이미 실행 중이라 [다시 실행] 할 것이 없으면 건너뜀(이미 실행 중)으로 남는다.
#[test]
fn relaunch_of_an_already_running_asked_item_becomes_skipped() {
    let rig = Rig::new("modes-t3c-ask-running");
    rig.world.spawn("delta.exe", CloseBehavior::Obey);
    let e = rig.engine();
    let mut ask = item(ItemType::CloseApp, "delta.exe");
    ask.restore_policy = RestorePolicy::Ask;
    let id = e.save_preset(&preset("물어봄2", vec![ask])).unwrap();
    let out = e.apply(id, &Requester::auto(), None).unwrap();
    let r = e.revert(out.run_id, &Requester::user()).unwrap();
    rig.world.launch("C:\\Apps\\delta.exe", None).unwrap(); // 사용자가 직접 다시 켰다
    assert!(!e.relaunch_asked(r.summary.ask_user[0]).unwrap(), "이미 실행 중 — 다시 실행하지 않는다");
    let s = e.revert(out.run_id, &Requester::user()).unwrap().summary;
    assert_eq!(s.text_ko(), "성공 0 · 거부 0 · 실패 0 · 건너뜀 1");
    assert_eq!(s.items[0].reason.as_deref(), Some(reason::ALREADY_RUNNING));
}

/// ⓔ `modes.power_plans`: 계획이 2개 이상이면 고를 수 있고, 1개면 안내만. 이름이 없으면 식별자만(기본 구현).
#[test]
fn power_plans_are_selectable_only_with_two_or_more() {
    let rig = Rig::new("modes-t3c-power");
    let e = rig.engine();
    let two = e.power_plans();
    assert!(two.selectable() && two.message_ko().is_none());
    assert_eq!(two.plans.iter().filter(|p| p.active).map(|p| p.guid.as_str()).collect::<Vec<_>>(), vec![BALANCED]);
    *rig.world.schemes.lock().unwrap() = vec![BALANCED.into()];
    let one = e.power_plans();
    assert!(!one.selectable());
    assert!(one.message_ko().unwrap().contains("1개뿐"), "{:?}", one.message_ko());
    assert!(rig.world.calls().iter().all(|c| !c.starts_with("power")), "읽기만 — 전원 계획을 바꾸지 않는다");
}
