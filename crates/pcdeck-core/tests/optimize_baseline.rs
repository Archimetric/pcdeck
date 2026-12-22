//! 기준 상태로 되돌리기 엔진 시험 (R-048, 03 F-18.11~F-18.14) — 가짜 Windows 세계([`World`]) + 주입 판정자([`FakeJudge`]).
//! 실제 창으로 하는 시험은 `modes_real.rs` 의 `real_baseline_run_…`.

mod common;
mod modes_support;

use modes_support::{CloseBehavior, FakeJudge, World};
use pcdeck_core::db::Database;
use pcdeck_core::home::DataHome;
use pcdeck_core::modes::fault::FaultPoint;
use pcdeck_core::modes::optimize::baseline::BASELINE_LINES_MAX;
use pcdeck_core::modes::optimize::{BaselineApplied, BaselinePreview, TrimPart, TrimSkip};
use pcdeck_core::modes::store::{ItemInput, PresetInput};
use pcdeck_core::modes::types::*;
use pcdeck_core::modes::{Engine, ModeError, Requester};
use pcdeck_core::settings::{SettingError, defs, store};
use rusqlite::Connection;
use std::sync::Arc;
use std::sync::atomic::Ordering;
use std::time::Duration;

const MIB: i64 = 1024 * 1024;

struct Rig {
    home: DataHome,
    world: Arc<World>,
    judge: Arc<FakeJudge>,
}

impl Rig {
    /// 기준 앱 둘(`base.exe`·보호 이름 `claude.exe`)이 떠 있는 PC.
    fn new(name: &str) -> Rig {
        let rig = Rig {
            home: common::test_home(name),
            world: Arc::new(World::new()),
            judge: Arc::new(FakeJudge::with_names(&["claude.exe", "node.exe"])),
        };
        rig.world.spawn("base.exe", CloseBehavior::Obey);
        rig.world.spawn("claude.exe", CloseBehavior::Obey);
        rig
    }

    fn engine(&self) -> Engine {
        let db = Database::open(&self.home, "0.2.0-test", pcdeck_core::now_ms()).unwrap();
        Engine::new(db, self.world.clone(), self.judge.clone()).with_optimize_settle(Duration::ZERO)
    }

    /// 기준을 저장한 엔진.
    fn saved(&self) -> Engine {
        let e = self.engine();
        e.optimize_baseline_save(&Requester::user(), false).unwrap();
        e
    }

    fn raw(&self) -> Connection {
        Connection::open(self.home.db_path()).unwrap()
    }

    fn state(&self, run_id: i64) -> String {
        self.raw().query_row("SELECT state FROM mode_runs WHERE id = ?1", [run_id], |r| r.get(0)).unwrap()
    }

    fn count(&self, sql: &str) -> i64 {
        self.raw().query_row(sql, [], |r| r.get(0)).unwrap()
    }

    fn runs(&self) -> i64 {
        self.count("SELECT count(*) FROM mode_runs")
    }

    fn open(&self, name: &str, commit_mib: i64) -> u32 {
        let pid = self.world.spawn(name, CloseBehavior::Obey);
        self.world.set_commit(pid, commit_mib * MIB);
        pid
    }

    fn closes(&self) -> Vec<String> {
        self.world.calls().into_iter().filter(|c| c.starts_with("wm_close:")).collect()
    }
}

fn names(p: &BaselinePreview) -> Vec<&str> {
    p.lines.iter().map(|l| l.exe_name.as_str()).collect()
}

fn run(e: &Engine, pick: &[&str]) -> Result<BaselineApplied, ModeError> {
    let p = e.optimize_preview_baseline()?;
    let pick: Vec<String> = pick.iter().map(|s| s.to_string()).collect();
    e.optimize_apply_baseline(&Requester::user(), p.token.as_deref(), &pick)
}

fn item(exe: &str) -> ItemInput {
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

// ---------------------------------------------------------------- 기준 저장 (F-18.11)

#[test]
fn save_keeps_only_names_and_numbers_survives_restart_and_touches_no_program() {
    let rig = Rig::new("base-save");
    let e = rig.engine();
    assert_eq!(e.optimize_baseline_info().unwrap(), None);
    assert_eq!(e.optimize_preview_baseline().unwrap_err(), ModeError::NoBaseline);
    let s = e.optimize_baseline_save(&Requester::user(), false).unwrap();
    assert_eq!((s.name_count, s.commit_bytes, s.in_use_bytes), (2, Some(200 * MIB), Some(8 << 30)));
    assert!(rig.world.calls().is_empty(), "프로그램에 아무 일도 하지 않는다");
    assert_eq!(rig.runs(), 0);
    let raw: String =
        rig.raw().query_row("SELECT value FROM settings WHERE setting_key = 'optimize_baseline_json'", [], |r| r.get(0)).unwrap();
    assert!(raw.contains("\"base.exe\"") && !raw.contains("Apps") && !raw.contains('\\'), "경로가 없다: {raw}");
    drop(e);
    assert_eq!(rig.engine().optimize_baseline_info().unwrap(), Some(s), "다시 시작해도 남는다");
}

#[test]
fn replacing_needs_a_second_confirmation() {
    let rig = Rig::new("base-replace");
    let e = rig.saved();
    let first = e.optimize_baseline_info().unwrap().unwrap();
    rig.open("later.exe", 10);
    assert_eq!(e.optimize_baseline_save(&Requester::user(), false).unwrap_err(), ModeError::BaselineExists);
    assert_eq!(e.optimize_baseline_info().unwrap(), Some(first));
    assert_eq!(e.optimize_baseline_save(&Requester::user(), true).unwrap().name_count, 3);
}

#[test]
fn a_broken_value_reads_as_no_baseline_and_can_be_saved_over() {
    let rig = Rig::new("base-broken");
    let e = rig.saved();
    rig.raw().execute("UPDATE settings SET value = '{\"v\":1}' WHERE setting_key = 'optimize_baseline_json'", []).unwrap();
    assert_eq!(e.optimize_baseline_info().unwrap(), None);
    assert_eq!(e.optimize_preview_baseline().unwrap_err(), ModeError::NoBaseline);
    e.optimize_baseline_save(&Requester::user(), false).expect("막힌 상태가 아니다");
    assert!(e.optimize_preview_baseline().is_ok());
}

#[test]
fn the_setting_is_an_internal_key_with_a_strict_check() {
    let rig = Rig::new("base-key");
    let _ = rig.saved();
    let c = rig.raw();
    assert!(matches!(store::set(&c, defs::OPTIMIZE_BASELINE_KEY, "", 1), Err(SettingError::ReadOnlyKey)));
    let def = defs::def(defs::OPTIMIZE_BASELINE_KEY).unwrap();
    assert_eq!((def.default, def.consumer), ("", defs::CONSUMER_MODE_ENGINE));
    assert!((def.validate)("").is_ok() && (def.validate)("{}").is_err());
    let raw: String =
        c.query_row("SELECT value FROM settings WHERE setting_key = ?1", [defs::OPTIMIZE_BASELINE_KEY], |r| r.get(0)).unwrap();
    assert!((def.validate)(&raw).is_ok());
    assert!(!defs::DEFS.iter().any(|d| d.key == defs::OPTIMIZE_BASELINE_KEY), "설정 화면 목록에 나오지 않는다");
    let (_, issues) = store::load(&c).unwrap();
    assert!(issues.is_empty(), "모르는 키로 보고되지 않는다: {issues:?}");
}

// ---------------------------------------------------------------- 미리보기 (F-18.12)

#[test]
fn preview_offers_new_windowed_unprotected_programs_by_commit_and_counts_the_rest() {
    let rig = Rig::new("base-preview");
    let e = rig.saved();
    rig.open("small.exe", 50);
    rig.open("Big.exe", 900);
    rig.open("Big.exe", 100);
    rig.open("BASE.EXE", 500); // 기준에 있는 이름(대소문자만 다름)
    rig.open("node.exe", 700); // 보호 이름
    let busy = rig.open("meeting.exe", 800); // 행동 보호
    rig.judge.pids.lock().unwrap().insert(busy);
    rig.world.spawn("tray.exe", CloseBehavior::NoWindow);
    rig.world.spawn("admin.exe", CloseBehavior::Elevated);
    let before = rig.world.fingerprint();
    let p = e.optimize_preview_baseline().unwrap();
    assert_eq!(names(&p), ["Big.exe", "small.exe"]);
    assert_eq!(p.lines[0].commit_bytes, 1000 * MIB, "같은 이름의 프로세스를 합친다");
    assert_eq!((p.skipped.protected, p.skipped.no_window, p.skipped.permission), (2, 1, 1));
    assert_eq!((p.hidden, p.replaces_run), (0, false));
    assert!(p.token.is_some());
    assert_eq!(rig.world.fingerprint(), before);
    assert!(rig.world.calls().is_empty());
    assert_eq!(rig.runs(), 0, "미리보기는 기록하지 않는다");
}

#[test]
fn nothing_is_offered_when_the_window_list_is_unknown_or_nothing_is_new() {
    let rig = Rig::new("base-nowindows");
    let e = rig.saved();
    let p = e.optimize_preview_baseline().unwrap();
    assert!(p.lines.is_empty() && p.token.is_none() && p.skipped.total() == 0);
    rig.open("new.exe", 10);
    rig.world.windows_unknown.store(true, Ordering::SeqCst);
    let p = e.optimize_preview_baseline().unwrap();
    assert!(p.lines.is_empty() && p.token.is_none());
    assert_eq!(p.skipped.no_window, 1);
}

#[test]
fn programs_beyond_the_card_are_counted_and_can_not_be_closed() {
    let rig = Rig::new("base-cap");
    let e = rig.saved();
    for i in 0..BASELINE_LINES_MAX as i64 + 3 {
        rig.open(&format!("app{i:02}.exe"), 1000 - i);
    }
    let p = e.optimize_preview_baseline().unwrap();
    assert_eq!((p.lines.len(), p.hidden), (BASELINE_LINES_MAX, 3));
    let hidden = format!("app{:02}.exe", BASELINE_LINES_MAX);
    assert!(!names(&p).contains(&hidden.as_str()));
    for pick in [vec![hidden.clone()], vec!["app00.exe".to_owned(), hidden]] {
        let r = e.optimize_apply_baseline(&Requester::user(), p.token.as_deref(), &pick);
        assert_eq!(r.unwrap_err(), ModeError::NotOffered);
    }
    assert!(rig.closes().is_empty() && rig.runs() == 0, "하나라도 보이지 않은 이름이면 통째로 거부");
    let all: Vec<String> = names(&p).iter().map(|s| s.to_string()).collect();
    e.optimize_apply_baseline(&Requester::user(), p.token.as_deref(), &all).unwrap();
    assert_eq!(rig.closes().len(), BASELINE_LINES_MAX);
    assert_eq!(e.optimize_preview_baseline().unwrap().lines.len(), 3, "나머지는 다음 미리보기에서 보인다");
}

// ---------------------------------------------------------------- 실행 (F-18.13)

#[test]
fn run_closes_only_the_checked_programs_then_trims_and_can_be_undone() {
    let rig = Rig::new("base-run");
    let e = rig.saved();
    e.optimize_heavy_save(vec![item("heavy.exe")]).unwrap();
    let heavy_before = e.optimize_heavy_list().unwrap().items;
    rig.open("a.exe", 300);
    rig.open("keep.exe", 200);
    rig.open("node.exe", 100);
    let r = run(&e, &["A.EXE", "a.exe"]).unwrap();
    assert_eq!(rig.closes(), ["wm_close:a.exe"]);
    for alive in ["keep.exe", "base.exe", "claude.exe", "node.exe"] {
        assert_eq!(rig.world.count(alive), 1, "{alive}");
    }
    assert_eq!((r.close.state, r.close.existing, r.close.summary.success), (RunState::Active, false, 1));
    let TrimPart::Ran { outcome, recheck_due_at_ms } = &r.trim else { panic!("① 이 이어져야 한다: {:?}", r.trim) };
    assert_eq!(outcome.state, RunState::Completed);
    assert!(recheck_due_at_ms.is_some());
    let last = rig.world.calls();
    assert!(last.iter().position(|c| c.starts_with("trim:")) > last.iter().position(|c| c.starts_with("wm_close:")), "닫기 다음에 ①");
    assert!(!last.contains(&"trim:claude.exe".to_owned()) && !last.contains(&"trim:node.exe".to_owned()));
    assert_eq!(r.after(), (outcome.commit_after, outcome.avail_after));
    assert_eq!(r.close.commit_before.unwrap() - r.after().0.unwrap(), 300 * MIB);
    assert_eq!(e.optimize_heavy_list().unwrap().items, heavy_before, "② 목록은 그대로");
    assert_eq!(e.revert(r.close.run_id, &Requester::user()).unwrap().state, RunState::Reverted);
    assert_eq!(rig.world.count("a.exe"), 1, "닫은 앱이 다시 열린다");
}

#[test]
fn a_program_that_asks_to_save_is_left_running_with_a_reason() {
    let rig = Rig::new("base-dialog");
    let e = rig.saved();
    rig.world.spawn("editor.exe", CloseBehavior::Dialog);
    rig.open("a.exe", 10);
    let r = run(&e, &["editor.exe", "a.exe"]).unwrap();
    assert_eq!((rig.world.count("editor.exe"), rig.world.count("a.exe")), (1, 0));
    assert_eq!((r.close.summary.success, r.close.summary.refused), (1, 1));
    assert_eq!(r.close.summary.needs_attention, ["editor.exe"]);
}

#[test]
fn protection_that_starts_after_the_preview_still_wins() {
    let rig = Rig::new("base-late-protect");
    let e = rig.saved();
    let call = rig.open("call.exe", 10);
    rig.open("a.exe", 10);
    let p = e.optimize_preview_baseline().unwrap();
    rig.judge.pids.lock().unwrap().insert(call); // 그 사이 마이크를 쓰기 시작
    let r = e.optimize_apply_baseline(&Requester::user(), p.token.as_deref(), &["call.exe".into(), "a.exe".into()]).unwrap();
    assert_eq!((rig.world.count("call.exe"), rig.world.count("a.exe")), (1, 0));
    assert!(r.close.summary.items.iter().any(|i| i.target == "call.exe" && i.reason.as_deref() == Some(reason::PROTECTED_TARGET)));
}

#[test]
fn requests_that_do_not_match_what_was_shown_are_refused_without_any_effect() {
    let rig = Rig::new("base-refuse");
    let e = rig.saved();
    rig.open("a.exe", 10);
    rig.open("node.exe", 10);
    rig.world.spawn("tray.exe", CloseBehavior::NoWindow);
    let user = Requester::user();
    let a = ["a.exe".to_owned()];
    let p = e.optimize_preview_baseline().unwrap();
    let tok = p.token.as_deref();
    for bad in ["base.exe", "claude.exe", "node.exe", "tray.exe", "unknown.exe"] {
        assert_eq!(e.optimize_apply_baseline(&user, tok, &[bad.to_owned()]).unwrap_err(), ModeError::NotOffered, "{bad}");
    }
    assert_eq!(e.optimize_apply_baseline(&user, tok, &[]).unwrap_err(), ModeError::NotOffered);
    assert_eq!(e.optimize_apply_baseline(&user, None, &a).unwrap_err(), ModeError::PreviewExpired);
    let trim = e.optimize_preview_trim().unwrap().token;
    assert_eq!(e.optimize_apply_baseline(&user, trim.as_deref(), &a).unwrap_err(), ModeError::PreviewExpired, "① 토큰은 안 된다");
    assert_eq!(e.optimize_apply_trim(&user, tok, false).unwrap_err(), ModeError::PreviewExpired, "기준 토큰으로 ① 도 안 된다");
    assert_eq!(e.optimize_apply_close(&user, tok).unwrap_err(), ModeError::PreviewExpired);
    for other in [Requester::auto(), Requester::alert_click()] {
        assert_eq!(e.optimize_apply_baseline(&other, tok, &a).unwrap_err(), ModeError::ManualOnly);
        assert_eq!(e.optimize_baseline_save(&other, true).unwrap_err(), ModeError::ManualOnly);
    }
    // 미리보기 뒤 기준이 바뀌면 만료 — a.exe 는 이제 기준 안의 이름이다
    std::thread::sleep(Duration::from_millis(5));
    e.optimize_baseline_save(&user, true).unwrap();
    assert_eq!(e.optimize_apply_baseline(&user, tok, &a).unwrap_err(), ModeError::PreviewExpired);
    assert!(rig.world.calls().is_empty() && rig.runs() == 0, "{:?}", rig.world.calls());
}

#[test]
fn a_token_works_once() {
    let rig = Rig::new("base-once");
    let e = rig.saved();
    rig.open("a.exe", 10);
    let p = e.optimize_preview_baseline().unwrap();
    let a = ["a.exe".to_owned()];
    e.optimize_apply_baseline(&Requester::user(), p.token.as_deref(), &a).unwrap();
    rig.open("a.exe", 10);
    let again = e.optimize_apply_baseline(&Requester::user(), p.token.as_deref(), &a);
    assert_eq!(again.unwrap_err(), ModeError::PreviewExpired);
    assert_eq!(rig.world.count("a.exe"), 1);
}

// ---------------------------------------------------------------- ① 건너뛰기

#[test]
fn meeting_or_class_mode_skips_only_the_trim_step() {
    let rig = Rig::new("base-skip-trim");
    let e = rig.saved();
    rig.judge.meeting.store(true, Ordering::SeqCst);
    rig.open("a.exe", 10);
    let r = run(&e, &["a.exe"]).unwrap();
    assert_eq!(r.trim, TrimPart::Skipped(TrimSkip::Meeting));
    assert_eq!((rig.world.count("a.exe"), r.close.state), (0, RunState::Active));
    assert_eq!(r.after(), (r.close.commit_after, r.close.avail_after));
    rig.judge.meeting.store(false, Ordering::SeqCst);

    let class = e
        .save_preset(&PresetInput {
            id: None,
            name: "수업".into(),
            kind: PresetKind::Class,
            enabled: true,
            triggers: Vec::new(),
            auto_apply: false,
            countdown_sec: 10,
            power_plan_guid: None,
            keep_awake: true,
            pause_cloud: false,
            items: Vec::new(),
        })
        .unwrap();
    let t = e.preview(class).unwrap().token;
    e.apply(class, &Requester::user(), Some(&t)).unwrap();
    rig.open("a.exe", 10);
    let r = run(&e, &["a.exe"]).unwrap();
    assert_eq!(r.trim, TrimPart::Skipped(TrimSkip::ModeActive("수업".into())));
    assert_eq!(rig.world.count("a.exe"), 0);
    assert!(!rig.world.calls().iter().any(|c| c.starts_with("trim:")));
    assert_eq!(rig.count("SELECT count(*) FROM mode_runs WHERE state = 'active'"), 2, "수업 실행은 건드리지 않는다");
}

// ---------------------------------------------------------------- 앞선 실행이 적용 중 (F-18.14)

#[test]
fn the_same_app_can_be_opened_and_cleaned_up_again_every_day() {
    let rig = Rig::new("base-daily");
    let e = rig.saved();
    let mut last = 0;
    for day in 0..4 {
        rig.open("a.exe", 10);
        let p = e.optimize_preview_baseline().unwrap();
        assert_eq!(p.replaces_run, day > 0, "카드가 되돌리기가 바뀐다고 알린다");
        let r = run(&e, &["a.exe"]).unwrap();
        assert_eq!((rig.world.count("a.exe"), r.close.existing), (0, false), "{day}일째");
        assert_eq!(rig.count("SELECT count(*) FROM mode_runs WHERE state = 'active'"), 1, "I6");
        if day > 0 {
            assert_eq!(rig.state(last), "completed");
            let err = e.revert(last, &Requester::user()).unwrap_err();
            assert_eq!(err, ModeError::InvalidState("modes.err.replaced_run"));
        }
        last = r.close.run_id;
    }
    assert_eq!(e.revert(last, &Requester::user()).unwrap().state, RunState::Reverted);
    assert_eq!(rig.world.count("a.exe"), 1);
}

#[test]
fn an_active_step_two_run_is_taken_over_even_after_a_restart() {
    let rig = Rig::new("base-after-close");
    let e = rig.saved();
    rig.open("heavy.exe", 10);
    e.optimize_heavy_save(vec![item("heavy.exe")]).unwrap();
    let t = e.optimize_preview_close().unwrap().token;
    let two = e.optimize_apply_close(&Requester::user(), t.as_deref()).unwrap().outcome.run_id;
    drop(e);
    let e = rig.engine();
    assert_eq!(e.recover().unwrap().len(), 1, "다시 시작하면 복구 안내 대상");
    rig.open("a.exe", 10);
    let r = run(&e, &["a.exe"]).unwrap();
    assert_eq!((rig.state(two).as_str(), r.close.state), ("completed", RunState::Active));
    assert!(e.pending_recovery().unwrap().is_empty(), "넘겨받은 실행은 복구 안내에서 빠진다");
    assert_eq!(rig.world.count("heavy.exe"), 0, "앞서 닫은 앱을 다시 열지 않는다");
}

#[test]
fn nothing_to_close_keeps_the_earlier_undo() {
    let rig = Rig::new("base-nothing");
    let e = rig.saved();
    rig.open("a.exe", 10);
    let first = run(&e, &["a.exe"]).unwrap().close.run_id;
    let pid = rig.open("b.exe", 10);
    let p = e.optimize_preview_baseline().unwrap();
    rig.world.vanish_for_test(pid);
    let r = e.optimize_apply_baseline(&Requester::user(), p.token.as_deref(), &["b.exe".into()]);
    assert_eq!(r.unwrap_err(), ModeError::NothingToClose);
    assert_eq!(rig.state(first), "active");
    assert_eq!(e.revert(first, &Requester::user()).unwrap().state, RunState::Reverted);
}

#[test]
fn an_interrupted_run_is_offered_for_recovery_and_then_no_longer_blocks() {
    let rig = Rig::new("base-crash");
    let e = rig.saved();
    rig.open("a.exe", 10);
    let first = run(&e, &["a.exe"]).unwrap().close.run_id;
    drop(e);
    rig.open("a.exe", 10);
    let db = Database::open(&rig.home, "0.2.0-test", pcdeck_core::now_ms()).unwrap();
    let e = Engine::new(db, rig.world.clone(), rig.judge.clone())
        .with_optimize_settle(Duration::ZERO)
        .with_fault_hook(Box::new(|p| p == FaultPoint::AfterPlanRecorded));
    assert_eq!(run(&e, &["a.exe"]).unwrap_err(), ModeError::Interrupted);
    assert_eq!(rig.state(first), "completed", "넘겨받기와 새 기록은 한 트랜잭션");
    drop(e);
    let e = rig.engine();
    let items = e.recover().unwrap();
    assert_eq!(items.len(), 1);
    assert_eq!(run(&e, &["a.exe"]).unwrap_err(), ModeError::EngineBusy, "중단된 실행은 사용자가 먼저 정한다");
    e.keep(items[0].run_id, &Requester::user()).unwrap();
    run(&e, &["a.exe"]).expect("[그대로 두기] 뒤에는 다시 쓸 수 있다");
    assert_eq!(rig.world.count("a.exe"), 0);
}
