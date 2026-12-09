//! 동작 증서 반증 시험 (R2c-T1, MASTERPLAN-R2C D-1) — 프로세스 대상 동작은 실행 직전 판정의 증서가 그 대상에 묶여야
//! 실행된다.
//!
//! 이 파일은 cargo 기능 `fake-judge`(시험 증서 생성자)를 쓴다 — `pcdeck-core` 의 `[dev-dependencies]` 자기 자신으로만
//! 켜진다. 운영 OS 구현(`WinOs`)의 원시 접점 거부 확인은 존재하지 않는 프로세스 번호로만 한다(거부가 깨져도 아무
//! 프로세스도 건드리지 않게).

mod common;
mod modes_support;

use modes_support::{CloseBehavior, NORMAL, World};
use pcdeck_core::db::Database;
use pcdeck_core::modes::clearance::fake_judge::fake_judge_clearance;
use pcdeck_core::modes::clearance::{Clearance, ClearedInstance};
use pcdeck_core::modes::judge::{JudgeInput, JudgeOutcome, JudgeSnapshot, TargetJudge};
use pcdeck_core::modes::os::{Instance, ModeOs, ProcInfo};
use pcdeck_core::modes::store::{ItemInput, PresetInput};
use pcdeck_core::modes::types::*;
use pcdeck_core::modes::win::WinOs;
use pcdeck_core::modes::{Engine, Requester};
use pcdeck_core::protect::{
    self, BehaviorReport, ProcNode, ProcessTree, ProtectAction, ProtectionContext, Probe, Verdict,
};
use rusqlite::Connection;
use std::collections::BTreeSet;
use std::sync::{Arc, Mutex};

const ALPHA: &str = "alpha.exe";
const GAMMA: &str = "gamma.exe";
const ONEDRIVE: &str = "OneDrive.exe";

fn inst(pid: u32, created: u64) -> Instance {
    Instance { pid, created, path: None }
}

// ---------------------------------------------------------------- 묶기·꺼내기 (단위)

#[test]
fn clearance_binds_only_to_the_same_pid_and_creation_time() {
    let ok = ClearedInstance::bind(inst(10, 500), fake_judge_clearance(10, 500, ProtectAction::Close)).unwrap();
    assert_eq!(ok.instance_for(ProtectAction::Close).unwrap(), &inst(10, 500));

    let other_pid = ClearedInstance::bind(inst(10, 500), fake_judge_clearance(11, 500, ProtectAction::Close));
    assert_eq!(other_pid.unwrap_err().reason, reason::PROTECTED_TARGET, "다른 번호의 증서");

    // 번호 재사용: 번호는 같고 생성 시각이 다르다 — 다른 프로세스다
    let reused = ClearedInstance::bind(inst(10, 500), fake_judge_clearance(10, 501, ProtectAction::Close));
    assert_eq!(reused.unwrap_err().reason, reason::PROTECTED_TARGET, "번호 재사용된 프로세스의 증서");
}

#[test]
fn clearance_for_one_action_cannot_be_used_for_another() {
    let throttle = ClearedInstance::bind(inst(10, 500), fake_judge_clearance(10, 500, ProtectAction::Throttle)).unwrap();
    assert_eq!(throttle.instance_for(ProtectAction::Close).unwrap_err().reason, reason::PROTECTED_TARGET);
    assert_eq!(throttle.instance_for(ProtectAction::TrimWorkingSet).unwrap_err().reason, reason::PROTECTED_TARGET);

    // 가짜 세계의 동작 함수(기본 구현)도 종류가 다른 증서를 거부하고 원시 접점까지 가지 않는다
    let world = World::new();
    let pid = world.spawn(ALPHA, CloseBehavior::Obey);
    let created = world.proc(pid).unwrap().created;
    let wrong = ClearedInstance::bind(inst(pid, created), fake_judge_clearance(pid, created, ProtectAction::Throttle)).unwrap();
    assert_eq!(world.close_cleared(&[wrong], 1000).unwrap_err().reason, reason::PROTECTED_TARGET);
    let wrong = ClearedInstance::bind(inst(pid, created), fake_judge_clearance(pid, created, ProtectAction::Close)).unwrap();
    assert_eq!(world.throttle_apply(&wrong).unwrap_err().reason, reason::PROTECTED_TARGET);
    assert!(world.calls().is_empty(), "OS 호출 0: {:?}", world.calls());
    assert_eq!(world.proc(pid).unwrap().throttle, NORMAL);
}

/// 운영 경로의 증서: `protect::judge` 의 `ClearedTarget` → `Clearance` 는 판정한 그 프로세스를 가리킨다.
#[test]
fn production_clearance_comes_from_protect_judge_and_names_the_judged_process() {
    let node = |pid: u32, ppid: u32, name: &str, created: u64| ProcNode { pid, ppid, exe_name: name.into(), created: Some(created) };
    let ctx = ProtectionContext {
        tree: Some(ProcessTree::from_nodes(vec![
            node(4, 0, "System", 1),
            node(1, 4, "explorer.exe", 10),
            node(200, 1, ALPHA, 2000),
            node(300, 1, "beta.exe", 3000),
        ])),
        behavior: BehaviorReport {
            camera: Probe::Ok(BTreeSet::new()),
            audio_capture: Probe::Ok(BTreeSet::new()),
            audio_playback: Probe::Ok(BTreeSet::new()),
        },
        ..ProtectionContext::default()
    };
    let id = ctx.identity(200).unwrap();
    let Verdict::Cleared(t) = protect::judge(&id, ProtectAction::Close, &ctx) else { panic!("alpha 는 보호 대상이 아니다") };
    let c = Clearance::from_cleared(t).unwrap();
    assert_eq!((c.pid(), c.created(), c.action()), (200, 2000, ProtectAction::Close));
    // 그 증서를 beta 에 쓰려 하면 거부
    assert_eq!(ClearedInstance::bind(inst(300, 3000), c).unwrap_err().reason, reason::PROTECTED_TARGET);
}

/// 운영 OS 구현의 동작 함수는 종류가 다른 증서를 OS 를 부르기 전에 거부한다. 증서 없는 원시 접점은 R2c-T2 에서 trait 에서
/// 빠졌다(이 시험이 그 함수들을 부르지 못하는 것 자체가 확인 — 컴파일되지 않는다). 존재하지 않는 번호로만 확인한다.
#[test]
fn production_os_action_functions_refuse_a_clearance_for_another_action() {
    let os = WinOs::new();
    let ghost = Instance { pid: 0xFFFF_FFF0, created: 1, path: Some("C:\\no-such\\OneDrive.exe".into()) };
    let bind = |a: ProtectAction| ClearedInstance::bind(ghost.clone(), fake_judge_clearance(ghost.pid, 1, a)).unwrap();
    assert_eq!(os.close_cleared(&[bind(ProtectAction::Throttle)], 0).unwrap_err().reason, reason::PROTECTED_TARGET);
    assert_eq!(os.throttle_apply(&bind(ProtectAction::Close)).unwrap_err().reason, reason::PROTECTED_TARGET);
    assert_eq!(os.cloud_stop_cleared(&bind(ProtectAction::TrimWorkingSet), 0).unwrap_err().reason, reason::PROTECTED_TARGET);
    assert_eq!(os.trim_cleared(&bind(ProtectAction::Close)).unwrap_err().reason, reason::PROTECTED_TARGET);
    // 종류가 맞는 증서라도 그 번호의 프로세스가 없으면 OS 가 대상 없음으로 끝낸다(아무것도 바꾸지 않음)
    assert_eq!(os.trim_cleared(&bind(ProtectAction::TrimWorkingSet)).unwrap_err().reason, reason::TARGET_GONE);
}

// ---------------------------------------------------------------- 엔진 반증: 증서 돌려쓰기

/// 판정은 통과시키지만 증서는 **다른 프로세스**(`victim`)의 것을 내주는 판정자 — 판정자 버그·증서 돌려쓰기 흉내.
struct SwappedClearanceJudge {
    victim: Mutex<Option<(u32, u64)>>,
}

struct SwappedSnap(Option<(u32, u64)>);

impl JudgeSnapshot for SwappedSnap {
    fn judge(&self, _: &ProcInfo, _: ProtectAction) -> JudgeOutcome {
        JudgeOutcome::Cleared
    }

    fn clear(&self, target: &ProcInfo, action: ProtectAction) -> Result<Clearance, &'static str> {
        let (pid, created) = self.0.unwrap_or((target.pid, target.created.unwrap_or(0)));
        Ok(fake_judge_clearance(pid, created, action))
    }
}

impl TargetJudge for SwappedClearanceJudge {
    fn snapshot(&self, _: &JudgeInput) -> Box<dyn JudgeSnapshot> {
        Box::new(SwappedSnap(*self.victim.lock().unwrap()))
    }

    fn name_protected(&self, _: &str, _: &JudgeInput) -> Option<&'static str> {
        None
    }
}

fn item(t: ItemType, exe: &str) -> ItemInput {
    ItemInput {
        item_type: t,
        exe_name: exe.into(),
        display_name: None,
        exe_path: None,
        custom_args: None,
        restore_policy: RestorePolicy::None,
        close_timeout_ms: 8000,
        enabled: true,
    }
}

fn statuses(home: &pcdeck_core::home::DataHome, run_id: i64) -> Vec<(String, String, Option<String>)> {
    let c = Connection::open(home.db_path()).unwrap();
    let mut s = c
        .prepare("SELECT action_type, status, reason FROM mode_run_actions WHERE run_id = ?1 ORDER BY seq")
        .unwrap();
    s.query_map([run_id], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?))).unwrap().map(Result::unwrap).collect()
}

#[test]
fn clearance_of_another_process_is_refused_at_execution_and_nothing_is_touched() {
    let home = common::test_home("modes-clearance-swap");
    let world = Arc::new(World::new());
    let alpha = world.spawn(ALPHA, CloseBehavior::Obey);
    let gamma = world.spawn(GAMMA, CloseBehavior::Obey);
    world.spawn(ONEDRIVE, CloseBehavior::Obey);
    // 증서는 판정 대상과 상관없는 다른 프로세스(같은 세계의 victim)의 것
    let victim = world.spawn("victim.exe", CloseBehavior::Obey);
    let victim_id = (victim, world.proc(victim).unwrap().created);
    let judge = Arc::new(SwappedClearanceJudge { victim: Mutex::new(Some(victim_id)) });
    let db = Database::open(&home, "0.2.0-test", pcdeck_core::now_ms()).unwrap();
    let e = Engine::new(db, world.clone(), judge.clone());
    let id = e
        .save_preset(&PresetInput {
            id: None,
            name: "돌려쓰기".into(),
            kind: PresetKind::Class,
            enabled: true,
            triggers: Vec::new(),
            auto_apply: false,
            countdown_sec: 10,
            power_plan_guid: None,
            keep_awake: false,
            pause_cloud: true,
            items: vec![item(ItemType::CloseApp, ALPHA), item(ItemType::ThrottleApp, GAMMA)],
        })
        .unwrap();
    let p = e.preview(id).unwrap();
    let out = e.apply(id, &Requester::user(), Some(&p.token)).unwrap();
    let st = statuses(&home, out.run_id);
    let refused = |t: &str| (t.to_owned(), "refused".to_owned(), Some("PROTECTED_TARGET".to_owned()));
    assert_eq!(st, vec![refused("close_app"), refused("throttle_app"), refused("pause_cloud")], "{st:?}");
    assert!(world.calls().is_empty(), "OS 동작 0: {:?}", world.calls());
    assert!(world.proc(alpha).is_some() && world.proc(victim).is_some() && world.count(ONEDRIVE) == 1);
    assert_eq!(world.proc(gamma).unwrap().throttle, NORMAL);

    // 대조: 같은 판정자가 제 증서를 내주면 같은 모드가 실행된다(위 거부가 증서 때문임을 확인)
    *judge.victim.lock().unwrap() = None;
    e.revert(out.run_id, &Requester::user()).ok();
    let p = e.preview(id).unwrap();
    let out = e.apply(id, &Requester::user(), Some(&p.token)).unwrap();
    let st = statuses(&home, out.run_id);
    assert!(st.iter().all(|(_, s, _)| s == "done"), "{st:?}");
    assert!(world.proc(alpha).is_none(), "제 증서면 닫힌다");
    assert!(world.proc(victim).is_some(), "victim 은 끝까지 그대로");
}
