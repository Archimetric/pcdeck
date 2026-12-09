//! 일괄 최적화 × **실제 보호 판정 표** (AC-55 ①② 부분, 03 §3.3.1, I7, R2c-T2) — 판정자는 운영과 같은
//! `protect::judge`(증서도 운영 경로 `Clearance::from_cleared`)이고, 판정 재료(프로세스 트리·행동)만 가짜 세계에서 만든다.
//!
//! 더미: §3.3.1 ⓐ 표의 **모든 이름**(표 상수에서 읽음 — 손으로 고른 일부가 아니다) · `claude.exe` 의 자식 · 터미널을 자식으로
//! 둔 "IDE" 부모 · 이름 모를 "가짜 녹화 앱"(오디오 캡처) · 소리 내는 더미 · 앞 창 더미 · F-02.2 시스템 이름 · 비보호 대조군 2.

mod common;
mod modes_support;

use modes_support::{CloseBehavior, TRIMMED_WS, World};
use pcdeck_core::db::Database;
use pcdeck_core::modes::clearance::Clearance;
use pcdeck_core::modes::judge::{JudgeInput, JudgeOutcome, JudgeSnapshot, ProtectJudge, TargetJudge};
use pcdeck_core::modes::os::{ModeOs, ProcInfo};
use pcdeck_core::modes::store::ItemInput;
use pcdeck_core::modes::types::*;
use pcdeck_core::modes::{Engine, ModeError, Requester};
use pcdeck_core::protect::{
    self, BehaviorReport, ProcNode, ProcessTree, Probe, ProtectAction, ProtectionContext, ProtectionSummary, Verdict, table,
};
use rusqlite::Connection;
use std::collections::{BTreeMap, BTreeSet};
use std::sync::Arc;
use std::time::Duration;

/// 가짜 세계의 프로세스로 운영 판정 재료를 만드는 판정자. 판정·증서·요약은 `protect` 그대로.
struct TableJudge {
    world: Arc<World>,
    capture: BTreeSet<u32>,
    playback: BTreeSet<u32>,
}

struct TableSnap(ProtectionContext);

fn identity(t: &ProcInfo) -> protect::ProcessIdentity {
    protect::ProcessIdentity { pid: t.pid, exe_name: t.exe_name.clone(), parent_pid: Some(t.ppid), created_filetime: t.created }
}

impl JudgeSnapshot for TableSnap {
    fn judge(&self, t: &ProcInfo, a: ProtectAction) -> JudgeOutcome {
        match protect::judge(&identity(t), a, &self.0) {
            Verdict::Cleared(_) => JudgeOutcome::Cleared,
            Verdict::Protected(r) => JudgeOutcome::Protected(r.code()),
        }
    }
    fn clear(&self, t: &ProcInfo, a: ProtectAction) -> Result<Clearance, &'static str> {
        match protect::judge(&identity(t), a, &self.0) {
            Verdict::Cleared(c) => Clearance::from_cleared(c).ok_or("protected_judgement_failed"),
            Verdict::Protected(r) => Err(r.code()),
        }
    }
    fn summary(&self) -> Option<ProtectionSummary> {
        Some(self.0.summary())
    }
}

impl TargetJudge for TableJudge {
    fn snapshot(&self, _: &JudgeInput) -> Box<dyn JudgeSnapshot> {
        let nodes = self.world.processes().unwrap().into_iter().map(|p| ProcNode {
            pid: p.pid,
            ppid: p.ppid,
            exe_name: p.exe_name,
            created: p.created,
        });
        Box::new(TableSnap(ProtectionContext {
            tree: Some(ProcessTree::from_nodes(nodes)),
            behavior: BehaviorReport {
                camera: Probe::Ok(BTreeSet::new()),
                audio_capture: Probe::Ok(self.capture.clone()),
                audio_playback: Probe::Ok(self.playback.clone()),
            },
            self_pid: Some(self.world.self_pid),
            ..ProtectionContext::default()
        }))
    }
    fn name_protected(&self, exe_name: &str, input: &JudgeInput) -> Option<&'static str> {
        ProtectJudge.name_protected(exe_name, input)
    }
}

struct Dummies {
    world: Arc<World>,
    /// 이름 → 번호
    pid: BTreeMap<String, u32>,
    free: [u32; 2],
    music: u32,
    recorder: u32,
}

fn dummies() -> Dummies {
    let w = Arc::new(World::new());
    let mut pid = BTreeMap::new();
    for (_, name) in table::all_work_link_names() {
        pid.insert(name.to_owned(), w.spawn(name, CloseBehavior::Obey));
    }
    for name in table::SYSTEM_NAMES_F022.iter().chain(table::SECURITY_NAMES.iter()) {
        pid.insert((*name).to_owned(), w.spawn(name, CloseBehavior::Obey));
    }
    let claude = pid["claude.exe"];
    pid.insert("mcp-helper.exe".into(), w.spawn_child("mcp-helper.exe", CloseBehavior::Obey, claude));
    let ide = w.spawn("ide.exe", CloseBehavior::Obey);
    pid.insert("ide.exe".into(), ide);
    pid.insert("ide-term.exe".into(), w.spawn_child("WindowsTerminal.exe", CloseBehavior::Obey, ide));
    let recorder = w.spawn("fake-recorder.exe", CloseBehavior::Obey);
    pid.insert("fake-recorder.exe".into(), recorder);
    let music = w.spawn("music.exe", CloseBehavior::Obey);
    pid.insert("music.exe".into(), music);
    let fg = w.spawn("focused-app.exe", CloseBehavior::Obey);
    pid.insert("focused-app.exe".into(), fg);
    *w.front.lock().unwrap() = Some(vec![w.self_pid, fg]);
    let free = [w.spawn("free-1.exe", CloseBehavior::Obey), w.spawn("free-2.exe", CloseBehavior::Obey)];
    Dummies { world: w, pid, free, music, recorder }
}

fn engine(home: &pcdeck_core::home::DataHome, d: &Dummies) -> Engine {
    let judge = TableJudge {
        world: d.world.clone(),
        capture: BTreeSet::from([d.recorder]),
        playback: BTreeSet::from([d.music]),
    };
    let db = Database::open(home, "0.2.0-test", pcdeck_core::now_ms()).unwrap();
    Engine::new(db, d.world.clone(), Arc::new(judge)).with_optimize_settle(Duration::ZERO)
}

/// ① 대상은 비보호 대조군 2개뿐 — 표의 모든 이름·자식·부모·가짜 녹화 앱·소리 내는 더미·앞 창 더미·시스템 이름은 0.
/// 실행 뒤 보호 더미의 작업 집합은 그대로이고 모두 살아 있다. 회의·녹화 이름이 돌고 있어 경고 + 추가 확인.
#[test]
fn trim_never_targets_any_protected_dummy_from_the_real_table() {
    let home = common::test_home("opt-table-trim");
    let d = dummies();
    let e = engine(&home, &d);
    let p = e.optimize_preview_trim().unwrap();
    let mut targets: Vec<u32> = p.plan.targets.iter().map(|t| t.pid).collect();
    targets.sort();
    assert_eq!(targets, d.free.to_vec(), "① 대상 = 비보호 대조군 2개뿐: {:?}", p.plan.targets);
    assert!(p.meeting_warning, "Zoom·OBS 이름 더미 + 오디오 캡처 더미 → F-18.10 경고");
    assert_eq!(p.plan.excluded.playback, 1, "소리 내는 더미는 '소리' 로 셈");
    assert_eq!(p.plan.excluded.foreground, 1, "앞 창 더미(pcdeck 자신의 창 다음)");
    let tok = p.token.unwrap();
    assert_eq!(e.optimize_apply_trim(&Requester::user(), Some(&tok), false).unwrap_err(), ModeError::MeetingConfirmRequired);
    let out = e.optimize_apply_trim(&Requester::user(), Some(&tok), true).unwrap();
    assert_eq!(out.outcome.summary.success, 2);
    for (name, pid) in &d.pid {
        let proc = d.world.proc(*pid).unwrap_or_else(|| panic!("{name} 이 끝났다"));
        assert_eq!(proc.ws, 300 * 1024 * 1024, "{name} 의 작업 집합이 줄었다");
    }
    for pid in d.free {
        assert_eq!(d.world.proc(pid).unwrap().ws, TRIMMED_WS);
    }
    let targets: Vec<String> = Connection::open(home.db_path())
        .unwrap()
        .prepare("SELECT target FROM mode_run_actions")
        .unwrap()
        .query_map([], |r| r.get(0))
        .unwrap()
        .map(Result::unwrap)
        .collect();
    assert_eq!(targets.len(), 2, "보호 더미는 행조차 없다: {targets:?}");
}

/// 03 §3.3.1 관계 행: ① 은 보호 대상의 **부모**도 줄이지 않는다(IDE). 소리 재생은 뿌리가 아니다 — 소리 내는 프로세스의
/// 부모·자식은 보호되지 않는다(브라우저의 오디오 프로세스 자체만). 이 PC 의 판정 표 그대로(`protect::judge`).
#[test]
fn trim_relation_rows_parent_is_protected_playback_is_not_a_root() {
    let w = World::new();
    let ide = w.spawn("ide.exe", CloseBehavior::Obey);
    w.spawn_child("pwsh.exe", CloseBehavior::Obey, ide);
    let browser = w.spawn("browser.exe", CloseBehavior::Obey);
    let audio = w.spawn_child("browser-audio.exe", CloseBehavior::Obey, browser);
    let nodes = w.processes().unwrap().into_iter().map(|p| ProcNode { pid: p.pid, ppid: p.ppid, exe_name: p.exe_name, created: p.created });
    let ctx = ProtectionContext {
        tree: Some(ProcessTree::from_nodes(nodes)),
        behavior: BehaviorReport {
            camera: Probe::Ok(BTreeSet::new()),
            audio_capture: Probe::Ok(BTreeSet::new()),
            audio_playback: Probe::Ok(BTreeSet::from([audio])),
        },
        ..ProtectionContext::default()
    };
    let judge = |pid: u32, a: ProtectAction| -> Option<&'static str> {
        match protect::judge(&ctx.identity(pid).unwrap(), a, &ctx) {
            Verdict::Cleared(_) => None,
            Verdict::Protected(r) => Some(r.code()),
        }
    };
    assert_eq!(judge(ide, ProtectAction::TrimWorkingSet), Some("protected_parent"), "① 에서도 부모 제외");
    assert_eq!(judge(ide, ProtectAction::Close), Some("protected_parent"));
    assert_eq!(judge(audio, ProtectAction::TrimWorkingSet), Some("protected_audio_playback"));
    assert_eq!(judge(audio, ProtectAction::Close), None, "소리 재생은 ① 에서만");
    assert_eq!(judge(browser, ProtectAction::TrimWorkingSet), None, "소리 재생은 관계 보호의 뿌리가 아님");
}

/// ② 에 보호 더미를 DB 로 직접 넣어도 실행 단계에서 PROTECTED_TARGET(더미 생존). 소리 내는 더미는 ② 에서는 닫을 수
/// 있다(03 §3.3.1 — 소리 재생 갈래는 ① 에서만). 목록 저장은 보호 이름을 거부한다.
#[test]
fn close_refuses_protected_dummies_put_straight_into_the_db() {
    let home = common::test_home("opt-table-close");
    let d = dummies();
    let e = engine(&home, &d);
    assert!(matches!(e.optimize_heavy_save(vec![item("Zoom.exe")]), Err(ModeError::Invalid(_))));
    assert!(matches!(e.optimize_heavy_save(vec![item("fake-recorder.exe")]), Err(ModeError::Invalid(_))), "행동 보호 — 즉시 거부");
    let id = e.optimize_heavy_save(vec![item("free-1.exe"), item("music.exe")]).unwrap();
    let c = Connection::open(home.db_path()).unwrap();
    for (seq, name) in ["Zoom.exe", "ide.exe", "fake-recorder.exe", "claude.exe", "explorer.exe"].iter().enumerate() {
        c.execute(
            "INSERT INTO mode_preset_items (preset_id, seq, item_type, exe_name) VALUES (?1, ?2, 'close_app', ?3)",
            rusqlite::params![id, 10 + seq as i64, name],
        )
        .unwrap();
    }
    let p = e.optimize_preview_close().unwrap();
    let will: Vec<&str> = p.lines.iter().filter(|l| l.will_close).map(|l| l.exe_name.as_str()).collect();
    assert_eq!(will, vec!["free-1.exe", "music.exe"]);
    let rec = p.lines.iter().find(|l| l.exe_name == "fake-recorder.exe").unwrap();
    assert_eq!(rec.protect_label.map(pcdeck_core::modes::optimize::text::protect_label_ko), Some(pcdeck_core::modes::optimize::text::SKIP_MEETING));
    let out = e.optimize_apply_close(&Requester::user(), p.token.as_deref()).unwrap();
    let rows: Vec<(String, String, Option<String>)> = c
        .prepare("SELECT target, status, reason FROM mode_run_actions WHERE run_id=?1 ORDER BY seq")
        .unwrap()
        .query_map([out.outcome.run_id], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)))
        .unwrap()
        .map(Result::unwrap)
        .collect();
    for (t, st, why) in &rows {
        if t == "free-1.exe" || t == "music.exe" {
            assert_eq!(st, "done", "{t}");
        } else {
            assert_eq!((st.as_str(), why.as_deref()), ("refused", Some("PROTECTED_TARGET")), "{t}");
        }
    }
    for name in ["Zoom.exe", "ide.exe", "ide-term.exe", "fake-recorder.exe", "claude.exe", "explorer.exe"] {
        assert!(d.world.proc(d.pid[name]).is_some(), "{name} 이 닫혔다");
    }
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
