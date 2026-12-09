//! 일괄 최적화 엔진 시험 (R2c-T2, 03 F-18.1~F-18.10·IF-06 `optimize_*`·I1·I7) — 가짜 Windows 세계([`World`]) +
//! 주입 판정자([`FakeJudge`]). 실제 OS 시험은 `optimize_real.rs`, 실제 보호 판정 표 시험은 `optimize_protect.rs`.
//!
//! 이 파일은 cargo 기능 `fake-judge`(시험 증서)를 쓴다 — `pcdeck-core` 의 `[dev-dependencies]` 자기 자신으로만 켜진다.

mod common;
mod modes_support;

use modes_support::{CloseBehavior, FakeJudge, TRIMMED_WS, World};
use pcdeck_core::db::Database;
use pcdeck_core::home::DataHome;
use pcdeck_core::modes::clearance::Clearance;
use pcdeck_core::modes::clearance::fake_judge::fake_judge_clearance;
use pcdeck_core::modes::fault::FaultPoint;
use pcdeck_core::modes::judge::{JudgeInput, JudgeOutcome, JudgeSnapshot, TargetJudge};
use pcdeck_core::modes::optimize::{Step, text};
use pcdeck_core::modes::os::ProcInfo;
use pcdeck_core::modes::store::{ItemInput, PresetInput};
use pcdeck_core::modes::types::*;
use pcdeck_core::modes::{Engine, ModeError, Requester, TrimRecheck};
use pcdeck_core::protect::{ProtectAction, ProtectionSummary};
use rusqlite::Connection;
use std::sync::atomic::Ordering;
use std::sync::{Arc, Mutex};
use std::time::Duration;

const MIB: i64 = 1024 * 1024;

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
        Engine::new(db, self.world.clone(), self.judge.clone()).with_optimize_settle(Duration::ZERO)
    }

    fn raw(&self) -> Connection {
        Connection::open(self.home.db_path()).unwrap()
    }

    fn count(&self, table: &str) -> i64 {
        self.raw().query_row(&format!("SELECT count(*) FROM {table}"), [], |r| r.get(0)).unwrap()
    }

    /// (대상, 상태, 이유, before_state_json)
    fn rows(&self, run_id: i64) -> Vec<(String, String, Option<String>, String)> {
        let c = self.raw();
        let mut s = c
            .prepare("SELECT target, status, reason, before_state_json FROM mode_run_actions WHERE run_id = ?1 ORDER BY seq")
            .unwrap();
        s.query_map([run_id], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?))).unwrap().map(Result::unwrap).collect()
    }

    fn row_of(&self, run_id: i64, target: &str) -> (String, Option<String>) {
        let r = self.rows(run_id).into_iter().find(|r| r.0 == target).unwrap_or_else(|| panic!("{target} 행 없음"));
        (r.1, r.2)
    }

    fn run(&self, run_id: i64) -> (String, Option<i64>, Option<i64>, Option<i64>) {
        self.raw()
            .query_row(
                "SELECT state, recovered_at_ms, commit_after_bytes, avail_phys_recheck_bytes FROM mode_runs WHERE id = ?1",
                [run_id],
                |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?)),
            )
            .unwrap()
    }

    fn trims(&self) -> Vec<String> {
        self.world.calls().into_iter().filter(|c| c.starts_with("trim:")).collect()
    }

    fn trim(&self, e: &Engine, confirm: bool) -> Result<pcdeck_core::modes::optimize::OptimizeApplied, ModeError> {
        let p = e.optimize_preview_trim().unwrap();
        e.optimize_apply_trim(&Requester::user(), p.token.as_deref(), confirm)
    }
}

fn close_item(exe: &str) -> ItemInput {
    ItemInput {
        item_type: ItemType::CloseApp,
        exe_name: exe.into(),
        display_name: None,
        exe_path: None,
        custom_args: None,
        restore_policy: RestorePolicy::Relaunch,
        close_timeout_ms: 8000,
        enabled: true,
    }
}

fn class_preset(items: Vec<ItemInput>) -> PresetInput {
    PresetInput {
        id: None,
        name: "수업".into(),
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

// ---------------------------------------------------------------- ① 미리보기·대상 고르기

/// F-18.1 ①·F-18.3: 대상 수·작업 집합 합·제외 이유별 개수. DB 에 실행 기록을 쓰지 않는다.
#[test]
fn trim_preview_counts_targets_and_each_exclusion_reason_and_writes_no_run() {
    let rig = Rig::new("opt-trim-preview");
    let w = &rig.world;
    let free = w.spawn("free.exe", CloseBehavior::Obey);
    let denied = w.spawn("admin-tool.exe", CloseBehavior::Obey);
    w.edit(denied, |p| p.trim_denied = true);
    let other = w.spawn("other-user.exe", CloseBehavior::Obey);
    w.edit(other, |p| p.other_user = true);
    let unknown = w.spawn("unknown-owner.exe", CloseBehavior::Obey);
    w.edit(unknown, |p| p.owner_unknown = true);
    w.spawn("claude.exe", CloseBehavior::Obey);
    let music = w.spawn("music.exe", CloseBehavior::Obey);
    rig.judge.playback.lock().unwrap().insert(music);
    let fg = w.spawn("editor.exe", CloseBehavior::Obey);
    let fg_child = w.spawn_child("editor-helper.exe", CloseBehavior::Obey, fg);
    w.spawn("elevated.exe", CloseBehavior::Elevated); // 열 수 없음 — 대상 범위 밖(세지 않음)
    // pcdeck 자신(999)의 창이 맨 앞, 그다음이 사용자의 앞 창
    *w.front.lock().unwrap() = Some(vec![w.self_pid, fg]);
    *rig.judge.names.lock().unwrap() = vec!["claude.exe".into()];

    let e = rig.engine();
    let p = e.optimize_preview_trim().unwrap();
    let targets: Vec<u32> = p.plan.targets.iter().map(|t| t.pid).collect();
    assert_eq!(targets, vec![free], "대상은 free 하나: {:?}", p.plan);
    assert_eq!(p.plan.working_set_total(), 300 * MIB);
    let ex = p.plan.excluded;
    assert_eq!((ex.protected, ex.playback, ex.foreground, ex.permission), (1, 1, 2, 2), "{ex:?}");
    assert_eq!(p.plan.refused.len(), 1);
    assert_eq!((p.plan.refused[0].pid, p.plan.refused[0].reason), (denied, reason::ELEVATED_PROCESS));
    assert!(!p.plan.targets.iter().any(|t| [fg, fg_child, music, other, unknown].contains(&t.pid)));
    assert!(p.token.is_some() && p.blocked.is_none() && !p.meeting_warning);
    assert_eq!(p.memory.in_use_bytes(), Some((16 << 30) - (8 << 30)));
    assert_eq!((rig.count("mode_runs"), rig.count("mode_run_actions")), (0, 0), "미리보기는 실행 기록을 쓰지 않는다");
    assert!(w.calls().is_empty(), "미리보기는 OS 를 바꾸지 않는다");
}

/// 앞 창을 판정하지 못하면(판정 실패) 모든 후보를 뺀다 — 실행하면 줄일 것이 없다.
#[test]
fn foreground_unknown_excludes_every_candidate() {
    let rig = Rig::new("opt-trim-fg-unknown");
    rig.world.spawn("a.exe", CloseBehavior::Obey);
    rig.world.spawn("b.exe", CloseBehavior::Obey);
    *rig.world.front.lock().unwrap() = None;
    let e = rig.engine();
    let p = e.optimize_preview_trim().unwrap();
    assert!(p.plan.targets.is_empty() && p.plan.foreground_unknown);
    assert_eq!(p.plan.excluded.foreground, 2);
    assert_eq!(e.optimize_apply_trim(&Requester::user(), p.token.as_deref(), false).unwrap_err(), ModeError::NothingToTrim);
    assert_eq!(rig.count("mode_runs"), 0);
}

// ---------------------------------------------------------------- ① 실행

/// F-18.3·F-18.7·I1: 기록 후 실행 → 줄이기 → completed, 전후 값, 거부 행. 닫기·다른 동작 없음.
#[test]
fn trim_records_every_row_first_then_trims_and_completes() {
    let rig = Rig::new("opt-trim-apply");
    let a = rig.world.spawn("a.exe", CloseBehavior::Obey);
    let b = rig.world.spawn("b.exe", CloseBehavior::Obey);
    let denied = rig.world.spawn("admin-tool.exe", CloseBehavior::Obey);
    rig.world.edit(denied, |p| p.trim_denied = true);

    // 첫 동작 직전에 멈추면: 실행 행·모든 동작 행(before 포함)이 이미 있고 OS 는 아무것도 하지 않았다(I1)
    let seen = Arc::new(Mutex::new(None));
    let (s2, h) = (seen.clone(), rig.home.db_path());
    let e = rig.engine().with_fault_hook(Box::new(move |p| {
        if p == FaultPoint::AfterPlanRecorded {
            let c = Connection::open(&h).unwrap();
            let n: i64 = c.query_row("SELECT count(*) FROM mode_run_actions WHERE status='pending'", [], |r| r.get(0)).unwrap();
            *s2.lock().unwrap() = Some(n);
        }
        false
    }));
    let out = rig.trim(&e, false).unwrap();
    assert_eq!(*seen.lock().unwrap(), Some(2), "두 대상의 대기 행이 실행 전에 기록됨");
    assert_eq!(out.step, Step::Trim);
    assert_eq!(out.outcome.state, RunState::Completed);
    let rows = rig.rows(out.outcome.run_id);
    assert_eq!(rows.len(), 3);
    assert_eq!(rig.row_of(out.outcome.run_id, "a.exe"), ("done".into(), None));
    assert_eq!(rig.row_of(out.outcome.run_id, "b.exe"), ("done".into(), None));
    assert_eq!(rig.row_of(out.outcome.run_id, "admin-tool.exe"), ("refused".into(), Some("elevated_process".into())));
    let before_a = &rows.iter().find(|r| r.0 == "a.exe").unwrap().3;
    assert!(before_a.contains(&format!("\"working_set_bytes\":{}", 300 * MIB)), "{before_a}");
    assert!(before_a.contains(&format!("\"pid\":{a}")));
    assert_eq!(rig.world.proc(a).unwrap().ws, TRIMMED_WS);
    assert_eq!(rig.world.proc(b).unwrap().ws, TRIMMED_WS);
    assert_eq!(rig.world.proc(denied).unwrap().ws, 300 * MIB);
    assert!(rig.world.calls().iter().all(|c| c.starts_with("trim:")), "닫기·효율 모드 등 다른 동작 없음: {:?}", rig.world.calls());
    assert_eq!(rig.world.count("a.exe") + rig.world.count("b.exe"), 2, "닫지 않음");
    let (state, recovered, commit_after, recheck) = rig.run(out.outcome.run_id);
    assert_eq!((state.as_str(), recovered, recheck), ("completed", None, None));
    assert!(commit_after.is_some() && out.outcome.avail_before.is_some() && out.outcome.avail_after.is_some());
    assert_eq!((out.outcome.summary.success, out.outcome.summary.refused), (2, 1));
    assert!(out.recheck_due_at_ms.is_some());
    // ① 은 되돌릴 것이 없다 — 되돌리기 요청은 거부
    assert!(matches!(e.revert(out.outcome.run_id, &Requester::user()), Err(ModeError::InvalidState(_))));
}

/// F-18.7: "10초 뒤" 값을 재기 전에 기다린다(시험은 대기를 줄여 확인). 운영 기본은 10초.
#[test]
fn trim_waits_the_settle_time_before_the_after_values() {
    assert_eq!(pcdeck_core::modes::engine::OPTIMIZE_SETTLE, Duration::from_secs(10));
    let rig = Rig::new("opt-trim-settle");
    rig.world.spawn("a.exe", CloseBehavior::Obey);
    let db = Database::open(&rig.home, "0.2.0-test", pcdeck_core::now_ms()).unwrap();
    let e = Engine::new(db, rig.world.clone(), rig.judge.clone()).with_optimize_settle(Duration::from_millis(400));
    let t = std::time::Instant::now();
    rig.trim(&e, false).unwrap();
    assert!(t.elapsed() >= Duration::from_millis(400));
}

/// 확인 토큰: ① 토큰만, 기록 커밋 뒤 한 번. 모드 토큰·없는 토큰·쓴 토큰은 PREVIEW_EXPIRED.
#[test]
fn trim_needs_its_own_fresh_single_use_token() {
    let rig = Rig::new("opt-trim-token");
    rig.world.spawn("a.exe", CloseBehavior::Obey);
    rig.world.spawn("x.exe", CloseBehavior::Obey);
    let e = rig.engine();
    assert_eq!(e.optimize_apply_trim(&Requester::user(), None, false).unwrap_err(), ModeError::PreviewExpired);
    let mode = e.save_preset(&class_preset(vec![close_item("x.exe")])).unwrap();
    let mode_token = e.preview(mode).unwrap().token;
    assert_eq!(e.optimize_apply_trim(&Requester::user(), Some(&mode_token), false).unwrap_err(), ModeError::PreviewExpired);
    let p = e.optimize_preview_trim().unwrap();
    let tok = p.token.unwrap();
    // 계획 실패(줄일 것 없음)면 토큰은 남는다 — 같은 토큰으로 다시
    *rig.world.front.lock().unwrap() = None;
    assert_eq!(e.optimize_apply_trim(&Requester::user(), Some(&tok), false).unwrap_err(), ModeError::NothingToTrim);
    *rig.world.front.lock().unwrap() = Some(Vec::new());
    e.optimize_apply_trim(&Requester::user(), Some(&tok), false).unwrap();
    assert_eq!(e.optimize_apply_trim(&Requester::user(), Some(&tok), false).unwrap_err(), ModeError::PreviewExpired);
    // ① 토큰으로 일반 모드 적용 불가
    let p = e.optimize_preview_trim().unwrap();
    assert_eq!(e.apply(mode, &Requester::user(), p.token.as_deref()).unwrap_err(), ModeError::PreviewExpired);
}

/// F-18.9 수동 전용: 화면에서 직접 누른 사용자만. 자동·알림·원격 요청자는 ①·② 모두 거부, 작업 모드 경로(자동 적용·
/// 카운트다운)로는 내장 모드를 실행할 수 없고 트리거 판정도 무시한다.
#[test]
fn optimize_runs_only_for_a_manual_user_request() {
    let rig = Rig::new("opt-manual-only");
    rig.world.spawn("a.exe", CloseBehavior::Obey);
    let e = rig.engine();
    e.optimize_heavy_save(vec![close_item("a.exe")]).unwrap();
    let remote = Requester { actor: pcdeck_core::event_log::Actor::Remote, trigger: TriggerSource::Remote, device_id: Some("dev-1".into()) };
    let schedule = Requester { actor: pcdeck_core::event_log::Actor::Auto, trigger: TriggerSource::Schedule, device_id: None };
    for req in [Requester::auto(), Requester::alert_click(), remote, schedule] {
        let t = e.optimize_preview_trim().unwrap().token;
        assert_eq!(e.optimize_apply_trim(&req, t.as_deref(), true).unwrap_err(), ModeError::ManualOnly, "{req:?}");
        let c = e.optimize_preview_close().unwrap().token;
        assert_eq!(e.optimize_apply_close(&req, c.as_deref()).unwrap_err(), ModeError::ManualOnly, "{req:?}");
    }
    let id = e.optimize_heavy_list().unwrap().preset_id;
    for req in [Requester::auto(), Requester::user(), Requester::alert_click()] {
        assert!(matches!(e.apply(id, &req, None), Err(ModeError::InvalidState(_))), "작업 모드 경로로 내장 모드 실행 불가");
    }
    assert!(matches!(e.preview(id), Err(ModeError::InvalidState(_))));
    let preset = pcdeck_core::modes::store::get_preset(&rig.raw(), id).unwrap().unwrap();
    let ev = pcdeck_core::modes::trigger::TriggerEvent::PressureAlert;
    let auto = pcdeck_core::modes::Preset { auto_apply: true, triggers: vec![Trigger { kind: TriggerKind::Pressure, param: None }], ..preset };
    assert_eq!(pcdeck_core::modes::trigger::decide_apply(&auto, ev, None), pcdeck_core::modes::trigger::TriggerDecision::Ignore);
    assert_eq!(rig.count("mode_runs"), 0);
    assert!(rig.world.calls().is_empty());
}

/// F-18.10: 회의·녹화 중(또는 판정 실패)이면 경고 + 한 번 더 확인. 상태는 매번 새로 판정(래치 없음).
#[test]
fn meeting_warning_needs_confirmation_and_is_judged_fresh_every_time() {
    let rig = Rig::new("opt-meeting");
    rig.world.spawn("a.exe", CloseBehavior::Obey);
    let e = rig.engine();
    rig.judge.meeting.store(true, Ordering::SeqCst);
    let p = e.optimize_preview_trim().unwrap();
    assert!(p.meeting_warning);
    let tok = p.token.unwrap();
    assert_eq!(e.optimize_apply_trim(&Requester::user(), Some(&tok), false).unwrap_err(), ModeError::MeetingConfirmRequired);
    assert!(rig.trims().is_empty() && rig.count("mode_runs") == 0, "확인 없이는 아무것도 하지 않는다");
    assert!(ModeError::MeetingConfirmRequired.to_core_error().message_ko.contains(text::MEETING_WARNING));
    e.optimize_apply_trim(&Requester::user(), Some(&tok), true).unwrap();
    assert_eq!(rig.trims().len(), 1);
    // 회의가 끝나면 다음 미리보기에서 바로 경고 없음(고정되지 않음)
    rig.judge.meeting.store(false, Ordering::SeqCst);
    assert!(!e.optimize_preview_trim().unwrap().meeting_warning);
    // 판정 재료의 요약을 모름 = 판정 실패 = 경고
    rig.judge.no_summary.store(true, Ordering::SeqCst);
    assert!(e.optimize_preview_trim().unwrap().meeting_warning);
    // 미리보기 때는 조용했는데 실행 때 회의가 시작되면 실행 때 판정이 이긴다
    rig.judge.no_summary.store(false, Ordering::SeqCst);
    let p = e.optimize_preview_trim().unwrap();
    assert!(!p.meeting_warning);
    rig.judge.meeting.store(true, Ordering::SeqCst);
    assert_eq!(e.optimize_apply_trim(&Requester::user(), p.token.as_deref(), false).unwrap_err(), ModeError::MeetingConfirmRequired);
}

/// F-18.10: [수업]·[녹화] 가 active 면 ① 비활성(토큰 없음·적용 거부). 되돌리면 바로 다시 쓸 수 있다(래치 없음).
#[test]
fn class_or_record_active_disables_trim_until_it_is_reverted() {
    let rig = Rig::new("opt-class-blocks");
    rig.world.spawn("a.exe", CloseBehavior::Obey);
    rig.world.spawn("x.exe", CloseBehavior::Obey);
    let e = rig.engine();
    let tok = e.optimize_preview_trim().unwrap().token;
    for kind in [PresetKind::Class, PresetKind::Record] {
        let id = e.save_preset(&PresetInput { name: format!("모드-{kind}"), kind, ..class_preset(vec![close_item("x.exe")]) }).unwrap();
        let pv = e.preview(id).unwrap();
        let run = e.apply(id, &Requester::user(), Some(&pv.token)).unwrap();
        let p = e.optimize_preview_trim().unwrap();
        assert!(p.token.is_none());
        assert_eq!(p.blocked.as_ref().map(|b| b.code()), Some("mode_active"));
        assert!(p.blocked.unwrap().message_ko().contains(&format!("[모드-{kind}]")));
        assert!(matches!(e.optimize_apply_trim(&Requester::user(), tok.as_deref(), true), Err(ModeError::TrimBlocked(_))));
        e.revert(run.run_id, &Requester::user()).unwrap();
        assert!(e.optimize_preview_trim().unwrap().blocked.is_none(), "되돌리면 바로 활성");
    }
    // [개발]·사용자 모드는 ① 을 막지 않는다
    let id = e.save_preset(&PresetInput { name: "개발".into(), kind: PresetKind::Dev, ..class_preset(vec![close_item("x.exe")]) }).unwrap();
    let pv = e.preview(id).unwrap();
    e.apply(id, &Requester::user(), Some(&pv.token)).unwrap();
    assert!(e.optimize_preview_trim().unwrap().blocked.is_none());
    assert!(rig.trims().is_empty());
}

/// I7: 계획 뒤 실행 직전까지 바뀐 것 — 새 행동 보호·소리 재생·사용자가 그 창으로 옮김·번호 재사용 — 은 실행 직전 판정이
/// 잡는다. 바뀌지 않은 대상만 줄인다.
#[test]
fn execution_recheck_catches_changes_after_the_plan() {
    let rig = Rig::new("opt-trim-recheck");
    let w = rig.world.clone();
    let mic = w.spawn("mic-later.exe", CloseBehavior::Obey);
    let music = w.spawn("music-later.exe", CloseBehavior::Obey);
    let fg = w.spawn("focus-later.exe", CloseBehavior::Obey);
    let reused = w.spawn("reused.exe", CloseBehavior::Obey);
    let keep = w.spawn("plain.exe", CloseBehavior::Obey);
    let (w2, j2) = (w.clone(), rig.judge.clone());
    let e = rig.engine().with_fault_hook(Box::new(move |p| {
        if p == FaultPoint::AfterPlanRecorded {
            j2.pids.lock().unwrap().insert(mic);
            j2.playback.lock().unwrap().insert(music);
            *w2.front.lock().unwrap() = Some(vec![fg]);
            w2.edit(reused, |p| p.created += 7); // 같은 번호, 다른 프로세스
        }
        false
    }));
    let out = rig.trim(&e, false).unwrap();
    let id = out.outcome.run_id;
    assert_eq!(rig.row_of(id, "mic-later.exe"), ("refused".into(), Some("PROTECTED_TARGET".into())));
    assert_eq!(rig.row_of(id, "music-later.exe"), ("refused".into(), Some("PROTECTED_TARGET".into())));
    assert_eq!(rig.row_of(id, "focus-later.exe"), ("refused".into(), Some("foreground_window".into())));
    assert_eq!(rig.row_of(id, "reused.exe"), ("skipped".into(), Some("target_gone".into())));
    assert_eq!(rig.row_of(id, "plain.exe"), ("done".into(), None));
    assert_eq!(rig.trims(), vec!["trim:plain.exe".to_owned()]);
    assert_eq!(w.proc(keep).unwrap().ws, TRIMMED_WS);
    for pid in [mic, music, fg, reused] {
        assert_eq!(w.proc(pid).unwrap().ws, 300 * MIB, "보호된 대상의 작업 집합은 그대로");
    }
}

/// 증서 돌려쓰기(trim): 판정은 통과시키지만 다른 프로세스의 증서를 내주는 판정자 → 모두 PROTECTED_TARGET, 줄이기 0.
#[test]
fn trim_refuses_a_clearance_of_another_process() {
    struct Swapped(Mutex<Option<(u32, u64)>>, Arc<FakeJudge>);
    struct Snap(Option<(u32, u64)>, Box<dyn JudgeSnapshot>);
    impl JudgeSnapshot for Snap {
        fn judge(&self, t: &ProcInfo, a: ProtectAction) -> JudgeOutcome {
            self.1.judge(t, a)
        }
        fn clear(&self, t: &ProcInfo, a: ProtectAction) -> Result<Clearance, &'static str> {
            let (pid, created) = self.0.unwrap_or((t.pid, t.created.unwrap_or(0)));
            Ok(fake_judge_clearance(pid, created, a))
        }
        fn summary(&self) -> Option<ProtectionSummary> {
            Some(ProtectionSummary::default())
        }
    }
    impl TargetJudge for Swapped {
        fn snapshot(&self, i: &JudgeInput) -> Box<dyn JudgeSnapshot> {
            Box::new(Snap(*self.0.lock().unwrap(), self.1.snapshot(i)))
        }
        fn name_protected(&self, _: &str, _: &JudgeInput) -> Option<&'static str> {
            None
        }
    }
    let rig = Rig::new("opt-trim-swap");
    let a = rig.world.spawn("a.exe", CloseBehavior::Obey);
    let victim = rig.world.spawn("victim.exe", CloseBehavior::Obey);
    let victim_id = (victim, rig.world.proc(victim).unwrap().created);
    rig.judge.names.lock().unwrap().push("victim.exe".into()); // victim 은 보호 — 대상 아님
    let judge = Arc::new(Swapped(Mutex::new(Some(victim_id)), rig.judge.clone()));
    let db = Database::open(&rig.home, "0.2.0-test", pcdeck_core::now_ms()).unwrap();
    let e = Engine::new(db, rig.world.clone(), judge.clone()).with_optimize_settle(Duration::ZERO);
    let p = e.optimize_preview_trim().unwrap();
    let out = e.optimize_apply_trim(&Requester::user(), p.token.as_deref(), false).unwrap();
    assert_eq!(rig.row_of(out.outcome.run_id, "a.exe"), ("refused".into(), Some("PROTECTED_TARGET".into())));
    assert!(rig.trims().is_empty(), "{:?}", rig.world.calls());
    assert_eq!((rig.world.proc(a).unwrap().ws, rig.world.proc(victim).unwrap().ws), (300 * MIB, 300 * MIB));
    // 대조: 제 증서면 줄인다(위 거부가 증서 때문임을 확인)
    *judge.0.lock().unwrap() = None;
    let p = e.optimize_preview_trim().unwrap();
    e.optimize_apply_trim(&Requester::user(), p.token.as_deref(), false).unwrap();
    assert_eq!(rig.trims(), vec!["trim:a.exe".to_owned()]);
}

// ---------------------------------------------------------------- ① 강제 중단

fn trim_points() -> Vec<FaultPoint> {
    let mut v = vec![FaultPoint::AfterPlanRecorded];
    for s in 1..=2 {
        v.extend([
            FaultPoint::BeforeAction(s),
            FaultPoint::AfterActionStarted(s),
            FaultPoint::AfterActionOs(s),
            FaultPoint::AfterActionRecorded(s),
        ]);
    }
    v.push(FaultPoint::BeforeFinalize);
    v
}

/// §8.4: ① 의 모든 동작 경계에서 강제 중단 → 다시 시작하면 `recover` 가 묻지 않고 `completed` 로 마감, 대기 행 0
/// (반쯤 상태 0). 시작 표시 뒤 끊긴 행은 "실행 여부 모름"(failed/interrupted_midway). 엔진은 다시 ① 을 할 수 있다.
#[test]
fn trim_interrupted_at_every_boundary_is_closed_as_completed_on_restart() {
    for point in trim_points() {
        let rig = Rig::new("opt-trim-crash");
        rig.world.spawn("a.exe", CloseBehavior::Obey);
        rig.world.spawn("b.exe", CloseBehavior::Obey);
        let e = rig.engine().with_fault_hook(Box::new(move |p| p == point));
        assert_eq!(rig.trim(&e, false).unwrap_err(), ModeError::Interrupted, "{point:?}");
        drop(e);
        let run_id: i64 = rig.raw().query_row("SELECT id FROM mode_runs", [], |r| r.get(0)).unwrap();
        assert_eq!(rig.run(run_id).0, "applying", "{point:?}: 중단 직후는 applying");

        let e = rig.engine();
        let items = e.recover().unwrap();
        assert!(items.is_empty(), "{point:?}: ① 은 복구 안내를 띄우지 않는다 {items:?}");
        let (state, recovered, _, _) = rig.run(run_id);
        assert_eq!(state, "completed", "{point:?}");
        assert!(recovered.is_some(), "{point:?}");
        let rows = rig.rows(run_id);
        assert_eq!(rows.len(), 2);
        for (t, st, why, _) in &rows {
            assert_ne!(st, "pending", "{point:?}: {t} 대기 행이 남음");
            match st.as_str() {
                "done" => assert!(why.is_none()),
                "skipped" => assert_eq!(why.as_deref(), Some("interrupted"), "{point:?}"),
                "failed" => assert_eq!(why.as_deref(), Some("interrupted_midway"), "{point:?}"),
                other => panic!("{point:?}: 뜻밖의 상태 {other}"),
            }
        }
        assert!(matches!(e.revert(run_id, &Requester::user()), Err(ModeError::InvalidState(_))), "되돌리기 없음");
        assert!(e.pending_recovery().unwrap().is_empty());
        // 엔진이 묶이지 않았다 — 다시 ① 을 할 수 있다
        let again = rig.trim(&e, false).unwrap();
        assert_eq!(again.outcome.state, RunState::Completed, "{point:?}");
    }
}

// ---------------------------------------------------------------- 5분 뒤 값

/// F-18.7·D-3: 5분 뒤 가용 메모리는 화면 쪽 워커가 부르는 함수가 한 번만 채운다. 때 전·너무 늦음·두 번째는 쓰지 않는다.
#[test]
fn trim_recheck_fills_the_five_minute_value_once_at_its_due_time() {
    let rig = Rig::new("opt-recheck");
    rig.world.spawn("a.exe", CloseBehavior::Obey);
    rig.world.spawn("x.exe", CloseBehavior::Obey);
    let e = rig.engine();
    assert_eq!(e.optimize_trim_recheck_delay(), Duration::from_secs(300), "03 §4.6 기본 300초");
    pcdeck_core::settings::store::set(&rig.raw(), "optimize_trim_recheck_sec", "60", pcdeck_core::now_ms()).unwrap();
    assert_eq!(e.optimize_trim_recheck_delay(), Duration::from_secs(60));
    let st = pcdeck_core::settings::store::entry(&rig.raw(), "optimize_trim_recheck_sec").unwrap().state;
    assert!(matches!(st, Some(pcdeck_core::settings::ApplyState::Applied { .. })), "엔진이 읽고 ack: {st:?}");

    let out = rig.trim(&e, false).unwrap();
    let id = out.outcome.run_id;
    let due = out.recheck_due_at_ms.unwrap();
    let applied: i64 = rig.raw().query_row("SELECT applied_at_ms FROM mode_runs WHERE id=?1", [id], |r| r.get(0)).unwrap();
    assert_eq!(due, applied + 60_000);
    assert_eq!(e.optimize_trim_recheck(id, due - 1).unwrap(), TrimRecheck::NotDue { due_at_ms: due });
    assert_eq!(rig.run(id).3, None);
    let filled = e.optimize_trim_recheck(id, due + 5).unwrap();
    assert_eq!(filled, TrimRecheck::Filled(8 << 30));
    assert_eq!(rig.run(id).3, Some(8 << 30));
    assert_eq!(e.optimize_trim_recheck(id, due + 10).unwrap(), TrimRecheck::Already(8 << 30));

    // 너무 늦게 불림(그 전에 꺼짐·절전) → NULL 그대로
    let late = rig.trim(&e, false).unwrap();
    let due = late.recheck_due_at_ms.unwrap();
    assert_eq!(e.optimize_trim_recheck(late.outcome.run_id, due + 10 * 60_000).unwrap(), TrimRecheck::Missed);
    assert_eq!(rig.run(late.outcome.run_id).3, None);

    // ① 이 아닌 실행에는 쓰지 않는다
    let mode = e.save_preset(&class_preset(vec![close_item("x.exe")])).unwrap();
    let pv = e.preview(mode).unwrap();
    let run = e.apply(mode, &Requester::user(), Some(&pv.token)).unwrap();
    assert!(matches!(e.optimize_trim_recheck(run.run_id, pcdeck_core::now_ms() + 3_600_000), Err(ModeError::InvalidState(_))));
    // 기록 화면: ① 행에 5분 뒤 값
    let runs = e.optimize_runs(10).unwrap();
    assert_eq!(runs.iter().find(|r| r.view.run.id == id).unwrap().avail_phys_recheck_bytes, Some(8 << 30));
    assert!(runs.iter().all(|r| r.step == Step::Trim));
}

// ---------------------------------------------------------------- ②

/// F-18.5·F-18.6·F-18.8: ② 는 작업 모드 엔진 그대로 — 닫기(WM_CLOSE) → active → [되돌리기] → reverted + 다시 실행.
#[test]
fn close_step_reuses_the_mode_engine_and_reverts() {
    let rig = Rig::new("opt-close");
    let a = rig.world.spawn("heavy-a.exe", CloseBehavior::Obey);
    let b = rig.world.spawn("heavy-b.exe", CloseBehavior::Obey);
    rig.world.set_commit(a, 2 << 30);
    rig.world.set_commit(b, 1 << 30);
    let e = rig.engine();
    let list = e.optimize_heavy_list().unwrap();
    assert!(list.items.is_empty(), "처음엔 빈 목록(미리 체크 없음)");
    assert!(list.candidates.len() >= 2 && list.candidates[0].exe_name == "heavy-a.exe", "커밋 순");
    e.optimize_heavy_save(vec![close_item("heavy-a.exe"), close_item("heavy-b.exe")]).unwrap();
    let p = e.optimize_preview_close().unwrap();
    assert!(!p.empty);
    assert_eq!(p.lines.len(), 2);
    assert!(p.lines.iter().all(|l| l.will_close));
    assert_eq!(p.expected_freed_commit_bytes, 3 << 30);
    let out = e.optimize_apply_close(&Requester::user(), p.token.as_deref()).unwrap();
    assert_eq!((out.step, out.outcome.state, out.recheck_due_at_ms), (Step::Close, RunState::Active, None));
    assert_eq!(rig.world.count("heavy-a.exe") + rig.world.count("heavy-b.exe"), 0);
    // ② 가 active 인 동안에도 ① 은 쓸 수 있다(되돌릴 것 없는 별도 실행)
    rig.world.spawn("bg.exe", CloseBehavior::Obey);
    rig.trim(&e, false).unwrap();
    let r = e.revert(out.outcome.run_id, &Requester::user()).unwrap();
    assert_eq!(r.state, RunState::Reverted);
    assert_eq!(rig.world.count("heavy-a.exe") + rig.world.count("heavy-b.exe"), 2, "다시 실행됨");
    let steps: Vec<Step> = e.optimize_runs(10).unwrap().iter().map(|r| r.step).collect();
    assert_eq!(steps, vec![Step::Trim, Step::Close]);
}

/// F-18.8: 고른 프로그램이 없으면 ② 미리보기는 비어 있고 토큰 없음, 적용은 "닫을 앱을 먼저 고르세요".
#[test]
fn close_step_with_an_empty_list_is_disabled() {
    let rig = Rig::new("opt-close-empty");
    let e = rig.engine();
    let p = e.optimize_preview_close().unwrap();
    assert!(p.empty && p.token.is_none() && p.lines.is_empty());
    let err = e.optimize_apply_close(&Requester::user(), None).unwrap_err();
    assert_eq!(err, ModeError::PreviewExpired, "토큰 없음이 먼저");
    // 토큰을 받은 뒤 목록을 비웠다면: 저장으로 내용이 바뀌어 토큰이 만료 — 새 미리보기는 빈 상태
    rig.world.spawn("x.exe", CloseBehavior::Obey);
    e.optimize_heavy_save(vec![ItemInput { enabled: false, ..close_item("x.exe") }]).unwrap();
    assert!(e.optimize_preview_close().unwrap().empty, "꺼 둔 항목뿐이면 빈 목록");
    assert_eq!(ModeError::HeavyListEmpty.to_core_error().message_ko, text::EMPTY_LIST);
    assert_eq!(ModeError::HeavyListEmpty.if06_code(), "PRESET_EMPTY");
    assert_eq!(rig.count("mode_runs"), 0);
}

/// D-4: 목록 저장은 작업 모드 저장 검사 그대로(이름 보호·지금 실행 중 보호 = V9-D1 즉시 거부). 내장 모드는 `modes.*` 로
/// 고치거나 지우거나 목록에 보이지 않는다(원격 목록 제외 포함).
#[test]
fn heavy_list_save_uses_mode_save_checks_and_the_builtin_is_isolated_from_modes_commands() {
    let rig = Rig::new("opt-heavy-save");
    let mic = rig.world.spawn("mic-app.exe", CloseBehavior::Obey);
    rig.judge.pids.lock().unwrap().insert(mic);
    *rig.judge.names.lock().unwrap() = vec!["claude.exe".into()];
    let e = rig.engine();
    assert!(matches!(e.optimize_heavy_save(vec![close_item("claude.exe")]), Err(ModeError::Invalid(_))));
    assert!(matches!(e.optimize_heavy_save(vec![close_item("mic-app.exe")]), Err(ModeError::Invalid(_))), "V9-D1");
    let throttle = ItemInput { item_type: ItemType::ThrottleApp, ..close_item("x.exe") };
    let id = e.optimize_heavy_save(vec![throttle]).unwrap();
    let saved = e.optimize_heavy_list().unwrap();
    assert_eq!(saved.preset_id, id);
    assert!(saved.items.iter().all(|i| i.item_type == ItemType::CloseApp), "② 목록은 닫기 항목만");

    assert!(e.presets().unwrap().iter().all(|p| p.kind != PresetKind::Optimize), "작업 모드 목록·원격 목록에 없음");
    assert_eq!(pcdeck_core::modes::store::count_presets(&rig.raw()).unwrap(), 0);
    let hijack = PresetInput { id: Some(id), name: "가로채기".into(), kind: PresetKind::Custom, ..class_preset(vec![]) };
    assert!(matches!(e.save_preset(&hijack), Err(ModeError::Invalid(_))), "modes.save 로 내장 모드를 바꿀 수 없음");
    assert!(matches!(e.delete_preset(id), Err(ModeError::InvalidState(_))));
    let fake_builtin = PresetInput { name: "일괄 최적화 사본".into(), ..class_preset(vec![]) };
    assert!(matches!(e.save_preset(&fake_builtin), Err(ModeError::Invalid(_))), "내장 이름 예약");
    let kind_optimize = PresetInput { kind: PresetKind::Optimize, name: "x".into(), ..class_preset(vec![]) };
    assert!(matches!(e.save_preset(&kind_optimize), Err(ModeError::Invalid(_))));
    assert_eq!(rig.raw().query_row("SELECT count(*) FROM mode_presets WHERE kind='optimize'", [], |r| r.get::<_, i64>(0)).unwrap(), 1);
}

/// 사용자가 R2c 전에 "일괄 최적화" 라는 이름의 모드를 만들어 두었어도 내장 모드는 만들어진다(이름 뒤에 번호).
#[test]
fn builtin_is_created_even_if_its_name_is_taken() {
    let rig = Rig::new("opt-name-taken");
    let e = rig.engine();
    let now = pcdeck_core::now_ms();
    rig.raw()
        .execute(
            "INSERT INTO mode_presets (name, kind, created_at_ms, updated_at_ms) VALUES ('일괄 최적화', 'custom', ?1, ?1)",
            [now],
        )
        .unwrap();
    let id = e.optimize_heavy_list().unwrap().preset_id;
    let name: String = rig.raw().query_row("SELECT name FROM mode_presets WHERE id=?1", [id], |r| r.get(0)).unwrap();
    assert_eq!(name, "일괄 최적화 2");
}

/// AC-55 ② 부분: DB 에 보호 항목을 직접 넣어도 실행 단계에서 PROTECTED_TARGET, 프로그램은 그대로.
#[test]
fn protected_item_put_straight_into_the_db_is_refused_by_close() {
    let rig = Rig::new("opt-close-db-protected");
    rig.world.spawn("claude.exe", CloseBehavior::Obey);
    rig.world.spawn("free.exe", CloseBehavior::Obey);
    let e = rig.engine();
    let id = e.optimize_heavy_save(vec![close_item("free.exe")]).unwrap();
    rig.raw()
        .execute(
            "INSERT INTO mode_preset_items (preset_id, seq, item_type, exe_name) VALUES (?1, 9, 'close_app', 'claude.exe')",
            [id],
        )
        .unwrap();
    *rig.judge.names.lock().unwrap() = vec!["claude.exe".into()];
    let p = e.optimize_preview_close().unwrap();
    let claude = p.lines.iter().find(|l| l.exe_name == "claude.exe").unwrap();
    assert!(!claude.will_close && claude.reason == Some("PROTECTED_TARGET"));
    let out = e.optimize_apply_close(&Requester::user(), p.token.as_deref()).unwrap();
    assert_eq!(rig.row_of(out.outcome.run_id, "claude.exe"), ("refused".into(), Some("PROTECTED_TARGET".into())));
    assert_eq!(rig.world.count("claude.exe"), 1);
    assert_eq!(rig.world.count("free.exe"), 0);
}

/// ② 의 강제 중단은 작업 모드 복구 그대로(복구 안내 → 되돌리기). F-18.7: ② 도 마무리 전 "10초 뒤" 를 기다린다.
#[test]
fn close_step_interrupt_recovers_like_a_mode_and_waits_the_settle_time() {
    let rig = Rig::new("opt-close-crash");
    rig.world.spawn("heavy.exe", CloseBehavior::Obey);
    let e = rig.engine().with_fault_hook(Box::new(|p| p == FaultPoint::AfterActionRecorded(1)));
    e.optimize_heavy_save(vec![close_item("heavy.exe")]).unwrap();
    let p = e.optimize_preview_close().unwrap();
    assert_eq!(e.optimize_apply_close(&Requester::user(), p.token.as_deref()).unwrap_err(), ModeError::Interrupted);
    drop(e);
    let e = rig.engine();
    let items = e.recover().unwrap();
    assert_eq!(items.len(), 1);
    let r = e.revert(items[0].run_id, &Requester::user()).unwrap();
    assert_eq!(r.state, RunState::Reverted);
    assert_eq!(rig.world.count("heavy.exe"), 1, "되돌리기로 다시 실행");

    let db = Database::open(&rig.home, "0.2.0-test", pcdeck_core::now_ms()).unwrap();
    let e = Engine::new(db, rig.world.clone(), rig.judge.clone()).with_optimize_settle(Duration::from_millis(400));
    let p = e.optimize_preview_close().unwrap();
    let t = std::time::Instant::now();
    e.optimize_apply_close(&Requester::user(), p.token.as_deref()).unwrap();
    assert!(t.elapsed() >= Duration::from_millis(400));
}
