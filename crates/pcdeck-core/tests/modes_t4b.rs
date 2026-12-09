//! R2-T4b 회귀 시험 — 결함 D2(저장 때 지금 실행 중인 인스턴스의 보호 판정)·D3(거부 이유의 근거 우선순위).
//! D1(`resource_samples.active_run_id`)은 `collector.rs` 에 있다. 가짜 Windows 세계 위에서 돈다.

mod common;
mod modes_support;

use modes_support::{CloseBehavior, FakeJudge, World};
use pcdeck_core::db::Database;
use pcdeck_core::home::DataHome;
use pcdeck_core::modes::store::{ItemInput, PresetInput};
use pcdeck_core::modes::types::*;
use pcdeck_core::modes::{Engine, ModeError, Requester};
use rusqlite::Connection;
use std::sync::Arc;
use std::sync::atomic::Ordering;

const RECORDER: &str = "recorder-x.exe"; // 이름은 모르는데 지금 마이크를 쓰는 프로그램
const PLAIN: &str = "plain.exe";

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

fn rejected_msg(r: Result<i64, ModeError>) -> String {
    match r {
        Err(ModeError::Invalid(m)) => m.render(pcdeck_core::i18n::Lang::Ko),
        other => panic!("저장 거부(Invalid) 여야 함: {other:?}"),
    }
}

// ---------------------------------------------------------------- D2

#[test]
fn d2_save_rejects_an_item_whose_running_instance_is_protected_by_behavior() {
    let rig = Rig::new("t4b-d2-behavior");
    let rec = rig.world.spawn(RECORDER, CloseBehavior::Obey);
    rig.world.spawn(PLAIN, CloseBehavior::Obey);
    rig.judge.pids.lock().unwrap().insert(rec); // 지금 오디오 캡처 중
    let e = rig.engine();

    let msg = rejected_msg(e.save_preset(&preset("녹음", vec![item(ItemType::CloseApp, PLAIN), item(ItemType::CloseApp, RECORDER)])));
    assert!(msg.contains(RECORDER) && msg.contains("protected_audio_capture"), "이유에 대상과 근거: {msg}");
    assert!(!msg.contains(PLAIN), "보호가 아닌 항목은 이유에 없다: {msg}");
    assert_eq!((rig.count("mode_presets"), rig.count("mode_preset_items")), (0, 0), "거부된 저장은 DB 에 아무것도 쓰지 않는다");

    // 효율 모드 항목도 같다 (동작 종류만 다르다)
    rejected_msg(e.save_preset(&preset("녹음2", vec![item(ItemType::ThrottleApp, RECORDER)])));

    // 보호가 풀리면 같은 내용이 저장된다 — 판정은 저장하는 그 순간의 모습이다
    rig.judge.pids.lock().unwrap().clear();
    e.save_preset(&preset("녹음", vec![item(ItemType::CloseApp, RECORDER)])).unwrap();
}

#[test]
fn d2_save_rejects_by_relation_child_of_a_protected_program() {
    let rig = Rig::new("t4b-d2-relation");
    let parent = rig.world.spawn("claude.exe", CloseBehavior::Obey);
    rig.world.spawn_child("mcp-worker.exe", CloseBehavior::Obey, parent);
    rig.judge.pids.lock().unwrap().insert(parent);
    let e = rig.engine();
    let msg = rejected_msg(e.save_preset(&preset("자식", vec![item(ItemType::CloseApp, "mcp-worker.exe")])));
    assert!(msg.contains("mcp-worker.exe") && msg.contains("protected_child"), "{msg}");
    assert_eq!(rig.count("mode_preset_items"), 0);
}

#[test]
fn d2_not_running_items_are_saved_and_empty_modes_do_not_judge() {
    let rig = Rig::new("t4b-d2-notrunning");
    let e = rig.engine();
    // 지금 실행 중이 아닌 항목 — 보호가 될지 알 수 없다(실행 때 판정). 저장된다.
    e.save_preset(&preset("꺼진", vec![item(ItemType::CloseApp, RECORDER)])).unwrap();
    let before = rig.judge.snapshots.load(Ordering::SeqCst);
    // 항목이 없으면 판정 재료(프로세스 표본·카메라 대기)를 모으지 않는다
    e.save_preset(&preset("빈", vec![])).unwrap();
    assert_eq!(rig.judge.snapshots.load(Ordering::SeqCst), before, "빈 모드 저장은 판정을 하지 않는다");
}

#[test]
fn d2_one_judging_snapshot_per_save() {
    let rig = Rig::new("t4b-d2-cost");
    rig.world.spawn(PLAIN, CloseBehavior::Obey);
    let e = rig.engine();
    let before = rig.judge.snapshots.load(Ordering::SeqCst);
    e.save_preset(&preset("비용", vec![item(ItemType::CloseApp, PLAIN), item(ItemType::CloseApp, "other.exe")])).unwrap();
    assert_eq!(rig.judge.snapshots.load(Ordering::SeqCst) - before, 1, "저장 한 번 = 판정 재료 한 번(카메라 대기도 한 번)");
}

#[test]
fn d2_editing_a_saved_mode_into_a_protected_item_is_rejected_and_leaves_the_old_rows() {
    let rig = Rig::new("t4b-d2-edit");
    let rec = rig.world.spawn(RECORDER, CloseBehavior::Obey);
    rig.world.spawn(PLAIN, CloseBehavior::Obey);
    let e = rig.engine();
    let id = e.save_preset(&preset("수정", vec![item(ItemType::CloseApp, PLAIN)])).unwrap();
    rig.judge.pids.lock().unwrap().insert(rec);
    rejected_msg(e.save_preset(&PresetInput { id: Some(id), ..preset("수정", vec![item(ItemType::CloseApp, RECORDER)]) }));
    let items: Vec<String> = rig
        .raw()
        .prepare("SELECT exe_name FROM mode_preset_items WHERE preset_id = ?1")
        .unwrap()
        .query_map([id], |r| r.get(0))
        .unwrap()
        .map(Result::unwrap)
        .collect();
    assert_eq!(items, vec![PLAIN.to_owned()], "거부된 수정은 기존 항목을 그대로 둔다");
}

#[test]
fn d2_unreadable_instances_alone_do_not_block_but_a_protected_one_among_them_does() {
    let rig = Rig::new("t4b-d2-weak");
    // 읽을 수 없는 인스턴스뿐 = "판정 실패" 근거뿐 → 저장은 통과(실행이 elevated_process 로 거부한다)
    rig.world.spawn("admin.exe", CloseBehavior::Elevated);
    let e = rig.engine();
    let id = e.save_preset(&preset("관리자", vec![item(ItemType::CloseApp, "admin.exe")])).unwrap();
    let out = e.apply(id, &Requester::auto(), None).unwrap();
    assert_eq!(rig.statuses(out.run_id)[0], (1, "refused".into(), Some("elevated_process".into())));

    // 같은 이름에 읽을 수 없는 인스턴스와 진짜 보호 인스턴스가 섞이면 → 거부, 근거는 진짜 근거
    rig.world.spawn("mixed.exe", CloseBehavior::Elevated);
    let prot = rig.world.spawn("mixed.exe", CloseBehavior::Obey);
    rig.judge.pids.lock().unwrap().insert(prot);
    let msg = rejected_msg(e.save_preset(&preset("섞임", vec![item(ItemType::CloseApp, "mixed.exe")])));
    assert!(msg.contains("protected_audio_capture"), "읽을 수 없는 인스턴스의 '판정 실패' 가 아니라 진짜 근거: {msg}");
}

#[test]
fn d2_same_executable_is_reported_once_and_every_protected_item_is_listed() {
    let rig = Rig::new("t4b-d2-list");
    let a = rig.world.spawn("rec-a.exe", CloseBehavior::Obey);
    let b = rig.world.spawn("rec-b.exe", CloseBehavior::Obey);
    rig.judge.pids.lock().unwrap().extend([a, b]);
    let e = rig.engine();
    let msg = rejected_msg(e.save_preset(&preset(
        "둘",
        vec![item(ItemType::CloseApp, "rec-a.exe"), item(ItemType::ThrottleApp, "rec-a.exe"), item(ItemType::CloseApp, "rec-b.exe")],
    )));
    assert_eq!(msg.matches("rec-a.exe").count(), 1, "{msg}");
    assert!(msg.contains("rec-a.exe, rec-b.exe"), "{msg}");
}

/// 실행 직전 재판정(I7)은 그대로다 — 저장 뒤에 보호가 생긴 항목은 실행에서 거부된다.
#[test]
fn d2_run_time_rejudging_is_unchanged() {
    let rig = Rig::new("t4b-d2-i7");
    let rec = rig.world.spawn(RECORDER, CloseBehavior::Obey);
    let e = rig.engine();
    let id = e.save_preset(&preset("나중", vec![item(ItemType::CloseApp, RECORDER)])).unwrap(); // 저장 때는 보호가 아니었다
    rig.judge.pids.lock().unwrap().insert(rec); // 저장 뒤에 녹음 시작
    let out = e.apply(id, &Requester::auto(), None).unwrap();
    assert_eq!(rig.statuses(out.run_id)[0], (1, "refused".into(), Some("PROTECTED_TARGET".into())));
    assert_eq!(rig.world.count(RECORDER), 1);
}

// ---------------------------------------------------------------- D3

/// 같은 이름의 인스턴스 중 읽을 수 없는 것이 앞에 있어도, 하나라도 진짜 보호면 이유는 PROTECTED_TARGET 이다.
#[test]
fn d3_protected_label_wins_over_an_unreadable_instance_in_either_order() {
    for unreadable_first in [true, false] {
        let rig = Rig::new("t4b-d3");
        let prot = if unreadable_first {
            rig.world.spawn("conhost-like.exe", CloseBehavior::Elevated);
            rig.world.spawn("conhost-like.exe", CloseBehavior::Obey)
        } else {
            let p = rig.world.spawn("conhost-like.exe", CloseBehavior::Obey);
            rig.world.spawn("conhost-like.exe", CloseBehavior::Elevated);
            p
        };
        let e = rig.engine();
        let id = e
            .save_preset(&preset(
                "D3",
                vec![item(ItemType::CloseApp, "conhost-like.exe"), item(ItemType::ThrottleApp, "conhost-like.exe")],
            ))
            .unwrap();
        rig.judge.pids.lock().unwrap().insert(prot); // 저장 뒤에 보호가 생김 → 계획이 판정
        let p = e.preview(id).unwrap();
        assert_eq!(p.plan.actions.len(), 2);
        for a in &p.plan.actions {
            assert_eq!(a.status, ActionStatus::Refused, "{a:?}");
            assert_eq!(a.reason, Some(reason::PROTECTED_TARGET), "unreadable_first={unreadable_first}: {a:?}");
            assert_eq!(a.protect_label, Some("protected_audio_capture"));
        }
        let out = e.apply(id, &Requester::auto(), None).unwrap();
        assert!(rig.statuses(out.run_id).iter().all(|(_, s, r)| s == "refused" && r.as_deref() == Some("PROTECTED_TARGET")));
        assert_eq!(rig.world.count("conhost-like.exe"), 2, "아무것도 닫히지 않음");
    }
}

/// 읽을 수 없는 인스턴스뿐이면 지금처럼 권한 문제(elevated_process) — 우선순위가 이 구분을 지운 것은 아니다.
#[test]
fn d3_only_unreadable_instances_still_report_the_permission_reason() {
    let rig = Rig::new("t4b-d3-control");
    rig.world.spawn("admin2.exe", CloseBehavior::Elevated);
    rig.world.spawn("admin2.exe", CloseBehavior::Elevated);
    let e = rig.engine();
    let id = e.save_preset(&preset("D3대조", vec![item(ItemType::CloseApp, "admin2.exe")])).unwrap();
    let p = e.preview(id).unwrap();
    assert_eq!(p.plan.actions[0].reason, Some(reason::ELEVATED_PROCESS));
}

/// `judge_all` 단위: 순서와 무관하게 자기 자신 > 진짜 근거 > 판정 실패.
#[test]
fn d3_judge_all_priority_self_then_real_label_then_judgement_failed() {
    use pcdeck_core::modes::judge::{JudgeOutcome, JudgeSnapshot};
    use pcdeck_core::modes::os::ProcInfo;
    use pcdeck_core::modes::plan::{LABEL_JUDGEMENT_FAILED, judge_all};
    use pcdeck_core::protect::ProtectAction;
    struct ByPid;
    impl JudgeSnapshot for ByPid {
        fn judge(&self, t: &ProcInfo, _: ProtectAction) -> JudgeOutcome {
            match t.pid {
                1 => JudgeOutcome::Protected(LABEL_JUDGEMENT_FAILED),
                2 => JudgeOutcome::Protected("protected_system"),
                3 => JudgeOutcome::Protected("protected_builtin_name"),
                _ => JudgeOutcome::Cleared,
            }
        }
    }
    let p = |pid| ProcInfo { pid, ppid: 0, exe_name: "x.exe".into(), created: Some(1), commit_bytes: None, access_denied: false };
    let (weak, a, b, clear, me) = (p(1), p(2), p(3), p(4), p(9));
    let all = |v: &[&ProcInfo]| judge_all(v, ProtectAction::Close, 9, &ByPid);
    assert_eq!(all(&[&weak]), Some(LABEL_JUDGEMENT_FAILED));
    assert_eq!(all(&[&weak, &a]), Some("protected_system"));
    assert_eq!(all(&[&a, &weak]), Some("protected_system"));
    assert_eq!(all(&[&weak, &clear, &b, &a]), Some("protected_builtin_name"), "진짜 근거가 여럿이면 첫 번째");
    assert_eq!(all(&[&weak, &me, &a]), Some("protected_self"), "자기 자신이 가장 먼저");
    assert_eq!(all(&[&clear]), None);
    assert_eq!(all(&[]), None);
}
