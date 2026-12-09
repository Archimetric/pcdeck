//! R7 S4 (S3 넘김 "결정이 필요한 것 1") — 예약으로 자동 적용된 실행은 `trigger_source=schedule`·`auto_applied=1` 로, 예약 카운트다운의
//! [취소] 는 `countdown_cancelled.trigger_source=schedule` 로 남는다. 기존 경로(`handle`)는 `auto` 그대로.

mod common;
mod modes_support;

use modes_support::{CloseBehavior, FakeJudge, World};
use pcdeck_core::db::Database;
use pcdeck_core::event_log::Actor;
use pcdeck_core::home::{DataHome, MapEnv, ProtectedRoots, RunMode};
use pcdeck_core::ipc::modes::{ModeCommand, ScreenTrigger};
use pcdeck_core::modes::handler::{handle, handle_with_auto_source};
use pcdeck_core::modes::store::{ItemInput, PresetInput};
use pcdeck_core::modes::types::*;
use pcdeck_core::modes::{Engine, Requester};
use rusqlite::Connection;
use std::sync::Arc;

/// 엔진 + 시험 폴더 가드(엔진이 먼저 버려진다 — R-018).
struct Rig {
    engine: Engine,
    home: DataHome,
    _dir: common::TestDir,
}

fn rig(name: &str) -> Rig {
    let world = Arc::new(World::new());
    for exe in ["alpha.exe", "beta.exe", "gamma.exe"] {
        world.spawn(exe, CloseBehavior::Obey);
    }
    let judge = Arc::new(FakeJudge::default());
    let dir = common::fresh_guard(name);
    let env = MapEnv::default().with("PCDECK_HOME", dir.path().as_os_str());
    let home = DataHome::resolve(RunMode::Test, &env, ProtectedRoots::from_os().unwrap()).unwrap();
    let db = Database::open(&home, "0.7.0-test", 1).unwrap();
    Rig { engine: Engine::new(db, world, judge), home, _dir: dir }
}

fn preset(name: &str, exe: &str) -> PresetInput {
    PresetInput {
        id: None,
        name: name.into(),
        kind: PresetKind::Class,
        enabled: true,
        triggers: vec![Trigger { kind: TriggerKind::Schedule, param: Some("days=1,2,3,4,5,6,7;at=10:00;before=10".into()) }],
        auto_apply: true,
        countdown_sec: 10,
        power_plan_guid: None,
        keep_awake: false,
        pause_cloud: false,
        items: vec![ItemInput {
            item_type: ItemType::ThrottleApp,
            exe_name: exe.into(),
            display_name: None,
            exe_path: None,
            custom_args: None,
            restore_policy: RestorePolicy::Relaunch,
            close_timeout_ms: 8000,
            enabled: true,
        }],
    }
}

fn run_row(c: &Connection, run_id: i64) -> (String, i64) {
    c.query_row("SELECT trigger_source, auto_applied FROM mode_runs WHERE id = ?1", [run_id], |r| Ok((r.get(0)?, r.get(1)?))).unwrap()
}

fn cancel_sources(c: &Connection) -> Vec<String> {
    let mut s = c.prepare("SELECT detail_json FROM event_log WHERE kind = 'countdown_cancelled' ORDER BY id").unwrap();
    s.query_map([], |r| r.get::<_, String>(0)).unwrap().map(Result::unwrap).collect()
}

#[test]
fn schedule_auto_apply_records_schedule_and_auto_applied() {
    let r = rig("s4-sched-source-apply");
    let a = r.engine.save_preset(&preset("예약 A", "alpha.exe")).unwrap();
    let b = r.engine.save_preset(&preset("예약 B", "beta.exe")).unwrap();
    let c = r.engine.save_preset(&preset("압박 C", "gamma.exe")).unwrap();
    // 엔진 직접(앱이 `Requester { actor: Auto, trigger: auto_source(ev) }` 로 부르는 길)
    let req = Requester { actor: Actor::Auto, trigger: TriggerSource::Schedule, device_id: None };
    let out_a = r.engine.apply(a, &req, None).unwrap();
    // IF-09 경로(막대의 카운트다운 끝 → `modes.apply trigger:auto`)에 출처를 실어 보냄
    let cmd = ModeCommand::Apply { preset_id: b, preview_token: None, trigger: ScreenTrigger::Auto };
    let out_b = match handle_with_auto_source(&r.engine, cmd, TriggerSource::Schedule).unwrap() {
        pcdeck_core::ipc::modes::ModePayload::Applied(o) => o,
        other => panic!("{other:?}"),
    };
    // 기존 `handle` 은 `auto` 그대로
    let cmd = ModeCommand::Apply { preset_id: c, preview_token: None, trigger: ScreenTrigger::Auto };
    let out_c = match handle(&r.engine, cmd).unwrap() {
        pcdeck_core::ipc::modes::ModePayload::Applied(o) => o,
        other => panic!("{other:?}"),
    };
    let conn = Connection::open(r.home.db_path()).unwrap();
    assert_eq!(run_row(&conn, out_a.run_id), ("schedule".to_owned(), 1));
    assert_eq!(run_row(&conn, out_b.run_id), ("schedule".to_owned(), 1));
    assert_eq!(run_row(&conn, out_c.run_id), ("auto".to_owned(), 1));
}

#[test]
fn countdown_cancel_keeps_its_trigger_source_and_rejects_other_sources() {
    let r = rig("s4-sched-source-cancel");
    let a = r.engine.save_preset(&preset("예약 A", "alpha.exe")).unwrap();
    let cancel = || ModeCommand::CountdownCancel { preset_id: a };
    handle_with_auto_source(&r.engine, cancel(), TriggerSource::Schedule).unwrap();
    handle(&r.engine, cancel()).unwrap();
    // 수동·알림·원격은 토큰 없는 적용 길이 되므로 `auto` 로 바뀐다
    handle_with_auto_source(&r.engine, cancel(), TriggerSource::Remote).unwrap();
    handle_with_auto_source(&r.engine, cancel(), TriggerSource::Manual).unwrap();
    let conn = Connection::open(r.home.db_path()).unwrap();
    let got = cancel_sources(&conn);
    assert_eq!(got.len(), 4);
    assert!(got[0].contains("\"trigger_source\":\"schedule\""), "{}", got[0]);
    for d in &got[1..] {
        assert!(d.contains("\"trigger_source\":\"auto\""), "{d}");
    }
    // 원격 출처를 넣어도 자동 적용은 원격 행위자가 되지 않는다(토큰 없는 원격 적용 없음)
    let cmd = ModeCommand::Apply { preset_id: a, preview_token: None, trigger: ScreenTrigger::Auto };
    handle_with_auto_source(&r.engine, cmd, TriggerSource::Remote).unwrap();
    let (src, auto): (String, i64) =
        conn.query_row("SELECT trigger_source, auto_applied FROM mode_runs ORDER BY id DESC LIMIT 1", [], |x| Ok((x.get(0)?, x.get(1)?))).unwrap();
    assert_eq!((src.as_str(), auto), ("auto", 1));
}
