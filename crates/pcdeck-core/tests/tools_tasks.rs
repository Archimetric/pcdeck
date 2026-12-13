//! R12-T2 예약 작업(F-32) — 가짜 뒷단 반증 시험(SPEC-R12 §6 단위). **실제 작업 스케줄러는 건드리지 않는다**(RG5 — 개발자 계정의 예약 작업을
//! 만들거나 끄거나 지우지 않음, 가짜 뒷단만). DB·보관 폴더는 `%TEMP%\pcdeck-core-tests\` 새 폴더(시험 범위 가드 — 실패해도 끝에 정리).
//!
//! 덮는 것: M-2 내 작업 판정 반증(`UserId` 빈 값·`BUILTIN\Users`·다른 SID·`GroupId` 만·`\microsoft\x\` 소문자 폴더·`RunLevel=Highest` → 버튼
//! 없음·`ELEVATION_REQUIRED`·변경 0, `\MicrosoftEdgeUpdate…` 루트 이름은 ③ 에 걸리지 않음) / M-3 ⓐ~ⓓ 각각 어긴 작업 → [삭제] 없음·삭제 0 /
//! 보호(Exec 여러 개 중 두 번째가 claude.exe·ComHandler) → 자물쇠·`PROTECTED_TARGET` / 삭제 → 보관(해시 이름·artifact_ref) → 되돌리기 왕복 /
//! 보관 파일 변조·없음 → `vault_mismatch` / 보관 정의 주체 바꿈 → `vault_principal` / 미리보기 뒤 바뀜 → `PREVIEW_EXPIRED` / 다시 읽기 불일치 →
//! `readback_mismatch` / D-5 비활성 작업 실행 → `task_disabled` / L-2 중지 `S_FALSE` → `not_applied` / 켜기·끄기 왕복·되돌리기·안 바뀜 / Windows
//! 접근 거부 → `ELEVATION_REQUIRED` 기록 / H-1 주입 이름 정규화 / 막대·패널 → `LOCAL_REFUSED` / 만료 식별자 → `PREVIEW_EXPIRED` / 도구 공용 잠금
//! `BUSY`(앱 제거 ↔ 시작 프로그램 ↔ 예약 작업) / M-10 시간 초과 / 시작 때 재확정 / AC-108 류 카나리(작업 이름 속 SID·명령줄 사용자 경로·보관 XML
//! 인자) → DB·event_log·요약 내보내기 0, `tools-vault\` 는 내보내기 밖.

mod common;

use pcdeck_core::db::Database;
use pcdeck_core::error::ErrorCode;
use pcdeck_core::home::{DataHome, MapEnv, ProtectedRoots, RunMode};
use pcdeck_core::i18n::Lang;
use pcdeck_core::ipc::tools::tasks::{TasksCommand, TasksRequest, handle, handle_limited};
use pcdeck_core::ipc::tools::{self, Bridge};
use pcdeck_core::ipc::{ModeRequest, decode_any};
use pcdeck_core::json::{self, Value};
use pcdeck_core::tools::lock::ToolsLock;
use pcdeck_core::tools::startup::Limits;
use pcdeck_core::tools::tasks::backend_fake::{FakeTasksBackend, ME_SID, fake_xml, my_def, task_of};
use pcdeck_core::tools::tasks::model::{
    Action, CATALOG_KEY_DELETE, CATALOG_KEY_ENABLED, LOGON_PASSWORD, LOGON_S4U, RUNLEVEL_HIGHEST, TRIGGER_BOOT, TaskDef, Trigger,
};
use pcdeck_core::tools::tasks::payload::list_value;
use pcdeck_core::tools::tasks::vault;
use pcdeck_core::tools::tasks::{ListView, PreviewResult, TaskAction, TasksService};
use pcdeck_core::winset::types::{ChangeResult, ChangeState};
use rusqlite::Connection;
use rusqlite::types::ValueRef;
use std::sync::Arc;
use std::time::Duration;

const NOW: i64 = 1_700_000_000_000;
const TOOL: &str = r"C:\Tools\backup.exe";

/// 시험 데이터 폴더 + DB(가드가 버려질 때 — 패닉 포함 — 폴더째 정리). 필드는 선언 순서로 버려진다: DB 를 먼저 닫고 폴더를 마지막에 지운다.
struct Env {
    db: Database,
    home: DataHome,
    guard: common::TestDir,
}

fn env(name: &str) -> Env {
    let guard = common::fresh_guard(name);
    let e = MapEnv::default().with("PCDECK_HOME", guard.path().as_os_str());
    let home = DataHome::resolve(RunMode::Test, &e, ProtectedRoots::from_os().unwrap()).unwrap();
    let db = Database::open(&home, "0.1.0-test", 1_000).unwrap();
    Env { db, home, guard }
}

fn service(e: &Env, fake: &FakeTasksBackend) -> TasksService<FakeTasksBackend> {
    TasksService::new(fake.clone(), e.home.tasks_vault_dir())
}

fn mine(path: &str) -> pcdeck_core::tools::tasks::model::RawTask {
    task_of(path, Some(my_def(path, TOOL, "--quiet")))
}

fn with(path: &str, f: impl FnOnce(&mut TaskDef)) -> pcdeck_core::tools::tasks::model::RawTask {
    let mut d = my_def(path, TOOL, "--quiet");
    f(&mut d);
    task_of(path, Some(d))
}

fn id_of(v: &ListView, path: &str) -> String {
    v.tasks.iter().find(|(_, e)| e.task.path == path).map(|(id, _)| id.clone()).unwrap_or_else(|| panic!("{path} 없음"))
}

fn entry<'a>(v: &'a ListView, path: &str) -> &'a pcdeck_core::tools::tasks::TaskEntry {
    &v.tasks.iter().find(|(_, e)| e.task.path == path).unwrap_or_else(|| panic!("{path} 없음")).1
}

fn rows(conn: &Connection) -> i64 {
    conn.query_row("SELECT count(*) FROM setting_changes", [], |r| r.get(0)).unwrap()
}

fn row(conn: &Connection, id: i64) -> (String, String, String, String, Option<String>, Option<String>, Option<String>) {
    conn.query_row(
        "SELECT catalog_key, direction, result, state, error_code, artifact_ref, target_ref FROM setting_changes WHERE id = ?1",
        [id],
        |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?, r.get(4)?, r.get(5)?, r.get(6)?)),
    )
    .unwrap()
}

fn vault_files(e: &Env) -> usize {
    std::fs::read_dir(e.home.tasks_vault_dir()).map(|d| d.count()).unwrap_or(0)
}

// ---------------------------------------------------------------- ① M-2 내 작업 판정

#[test]
fn m2_not_mine_tasks_have_no_buttons_and_are_refused_without_changes() {
    let e = env("tasks-m2");
    let fake = FakeTasksBackend::new();
    fake.add(mine(r"\Mine"));
    fake.add(with(r"\EmptyUser", |d| d.principal.user_id.clear()));
    fake.add(with(r"\Users", |d| d.principal.user_id = r"BUILTIN\Users".into()));
    fake.add(with(r"\OtherSid", |d| d.principal.user_id = "S-1-5-21-9-9-9-1002".into()));
    fake.add(with(r"\GroupOnly", |d| {
        d.principal.user_id.clear();
        d.principal.group_id = "S-1-5-32-545".into();
    }));
    fake.add(with(r"\microsoft\x\Lower", |_| {}));
    fake.add(with(r"\Highest", |d| d.principal.run_level = Some(RUNLEVEL_HIGHEST)));
    fake.add(with(r"\MicrosoftEdgeUpdateTaskUserS-1-5-21", |_| {}));
    fake.add(with(r"\ByName", |d| d.principal.user_id = r"pc1\TESTER".into()));
    let svc = service(&e, &fake);
    let v = svc.list(e.db.conn(), NOW).unwrap();
    for p in [r"\Mine", r"\MicrosoftEdgeUpdateTaskUserS-1-5-21", r"\ByName"] {
        assert!(entry(&v, p).verdict.actionable(), "{p}: 버튼이 있어야 한다");
        assert!(entry(&v, p).buttons().contains(&"run"), "{p}");
    }
    assert!(entry(&v, r"\OtherSid").verdict.owner == pcdeck_core::tools::tasks::model::Owner::OtherAccount);
    for p in [r"\EmptyUser", r"\Users", r"\OtherSid", r"\GroupOnly", r"\microsoft\x\Lower", r"\Highest"] {
        let en = entry(&v, p);
        assert!(!en.verdict.actionable() && en.buttons().is_empty() && !en.verdict.delete_allowed(), "{p}: 버튼 없음");
        for a in TaskAction::ALL {
            let err = svc.action(e.db.conn(), &id_of(&v, p), a, &v.preview_token, NOW + 1).unwrap_err();
            assert_eq!(err.code, ErrorCode::ElevationRequired, "{p} {a:?}");
        }
    }
    assert!(fake.changes().is_empty(), "변경 호출 0: {:?}", fake.changes());
    assert_eq!(rows(e.db.conn()), 0, "기록 0");
    // payload 꼬리표
    let body = list_value(&v, Lang::Ko);
    let tasks = body.get("tasks").and_then(Value::as_array).unwrap();
    let other = tasks.iter().find(|t| t.get("name").and_then(Value::as_str) == Some("OtherSid")).unwrap();
    assert_eq!(other.get("other_account").and_then(Value::as_bool), Some(true));
    assert_eq!(other.get("other_account_text").and_then(Value::as_str), Some("다른 계정이 만든 작업"));
    assert_eq!(other.get("view_only_reason").and_then(Value::as_str), Some("not_mine"));
}

// ---------------------------------------------------------------- ② M-3 [삭제] 조건

#[test]
fn m3_each_violated_condition_removes_the_delete_button_and_deletes_nothing() {
    let e = env("tasks-m3");
    let fake = FakeTasksBackend::new();
    fake.add(with(r"\Password", |d| d.principal.logon_type = Some(LOGON_PASSWORD)));
    fake.add(with(r"\Boot", |d| d.triggers.push(Trigger { kind: TRIGGER_BOOT, enabled: true, start: String::new(), end: String::new() })));
    fake.add(with(r"\Sub\InFolder", |_| {}));
    fake.add(mine(r"\NoValidate"));
    fake.set_validate_fails(r"\NoValidate");
    fake.add(with(r"\S4u", |d| d.principal.logon_type = Some(LOGON_S4U)));
    let svc = service(&e, &fake);
    let v = svc.list(e.db.conn(), NOW).unwrap();
    // S-15 실측(2026-11-30): S4U 는 보통 사용자가 다시 등록할 수 없어 ⓐ 밖, 하위 폴더는 다시 등록되어 삭제 허용
    for (p, block) in [(r"\Password", "logon_type"), (r"\Boot", "boot_trigger"), (r"\S4u", "logon_type")] {
        let en = entry(&v, p);
        assert!(en.verdict.actionable(), "{p}: 끄기는 된다");
        assert!(!en.verdict.delete_allowed() && !en.buttons().contains(&"delete"), "{p}");
        assert_eq!(en.verdict.delete_block.map(|b| b.code()), Some(block));
        let err = svc.action(e.db.conn(), &id_of(&v, p), TaskAction::Delete, &v.preview_token, NOW + 1).unwrap_err();
        assert_eq!((err.code, err.message_ko.as_str()), (ErrorCode::InvalidRequest, "이 작업은 지우면 다시 등록할 수 없습니다 — 끄기를 쓰세요"));
    }
    assert!(entry(&v, r"\Sub\InFolder").verdict.delete_allowed(), "하위 폴더는 S-15 실측 뒤 허용");
    // ⓓ: 목록 때는 알 수 없고 삭제 직전 검증이 실패 → 삭제 0·보관 0·기록 0
    assert!(entry(&v, r"\NoValidate").verdict.delete_allowed());
    let err = svc.action(e.db.conn(), &id_of(&v, r"\NoValidate"), TaskAction::Delete, &v.preview_token, NOW + 2).unwrap_err();
    assert_eq!(err.code, ErrorCode::InvalidRequest);
    assert!(fake.changes().is_empty(), "{:?}", fake.changes());
    assert_eq!(fake.calls(), vec![r"validate \NoValidate".to_owned()], "검증만 불렸다");
    assert_eq!((rows(e.db.conn()), vault_files(&e)), (0, 0));
    let body = list_value(&v, Lang::Ko);
    let pw = body.get("tasks").and_then(Value::as_array).unwrap().iter().find(|t| t.get("name").and_then(Value::as_str) == Some("Password")).unwrap();
    assert_eq!(pw.get("delete_block_text").and_then(Value::as_str), Some("이 작업은 지우면 다시 등록할 수 없습니다 — 끄기를 쓰세요"));
}

// ---------------------------------------------------------------- ③ 보호(불변식 2 · M-5 ④)

#[test]
fn protected_actions_lock_the_task_and_refuse_every_action() {
    let e = env("tasks-protect");
    let fake = FakeTasksBackend::new();
    fake.add(with(r"\SecondClaude", |d| {
        d.actions.push(Action::Exec { path: r"%LOCALAPPDATA%\AnthropicClaude\claude.exe".into(), arguments: String::new(), working_dir: String::new() })
    }));
    fake.add(with(r"\ComHandler", |d| d.actions.push(Action::Other(5))));
    fake.add(with(r"\Self", |d| {
        d.actions = vec![Action::Exec { path: pcdeck_core::tools::tasks::backend_fake::SELF_EXE.into(), arguments: String::new(), working_dir: String::new() }]
    }));
    fake.add(with(r"\ZoomArg", |d| {
        d.actions = vec![Action::Exec { path: r"C:\x\launcher.exe".into(), arguments: r#"--run "C:\Program Files\Zoom\bin\Zoom.exe""#.into(), working_dir: String::new() }]
    }));
    let svc = service(&e, &fake);
    let v = svc.list(e.db.conn(), NOW).unwrap();
    for (p, code) in [
        (r"\SecondClaude", "protected_claude_code"),
        (r"\ComHandler", "protected_judgement_failed"),
        (r"\Self", "protected_self"),
        (r"\ZoomArg", "protected_video_meeting"),
    ] {
        let en = entry(&v, p);
        assert_eq!(en.verdict.locked().map(|r| r.code()), Some(code), "{p}");
        assert!(en.buttons().is_empty(), "{p}");
        for a in TaskAction::ALL {
            assert_eq!(svc.action(e.db.conn(), &id_of(&v, p), a, &v.preview_token, NOW + 1).unwrap_err().code, ErrorCode::ProtectedTarget, "{p} {a:?}");
        }
    }
    assert!(fake.changes().is_empty() && rows(e.db.conn()) == 0);
}

// ---------------------------------------------------------------- ④ 삭제 → 보관 → 되돌리기

fn delete_one(e: &Env, svc: &TasksService<FakeTasksBackend>, path: &str) -> i64 {
    let v = svc.list(e.db.conn(), NOW).unwrap();
    let out = svc.action(e.db.conn(), &id_of(&v, path), TaskAction::Delete, &v.preview_token, NOW + 1).unwrap();
    assert_eq!((out.result, out.state), (Some(ChangeResult::Ok), Some(ChangeState::Applied)), "{out:?}");
    out.change_id.unwrap()
}

#[test]
fn delete_saves_the_definition_then_revert_registers_the_same_bytes_again() {
    let e = env("tasks-roundtrip");
    let fake = FakeTasksBackend::new();
    fake.add(mine(r"\Mine"));
    let original_def = fake.get(r"\Mine").unwrap().def.unwrap();
    let svc = service(&e, &fake);
    let change = delete_one(&e, &svc, r"\Mine");
    assert!(!fake.exists(r"\Mine"), "지워졌다");
    // 보관: 이름 = 내용 해시, artifact_ref = 같은 해시, 바이트 = get_Xml 글자(UTF-16LE+BOM)
    let (key, dir, result, state, code, artifact, tref) = row(e.db.conn(), change);
    assert_eq!((key.as_str(), dir.as_str(), result.as_str(), state.as_str(), code), (CATALOG_KEY_DELETE, "delete", "ok", "applied", None));
    let sha = artifact.expect("artifact_ref");
    let file = e.home.tasks_vault_dir().join(format!("{sha}.xml"));
    let bytes = std::fs::read(&file).unwrap();
    assert_eq!(vault::digest(&bytes).unwrap(), sha);
    assert_eq!(vault::decode(&bytes).unwrap(), fake_xml(&original_def));
    assert_eq!(tref.as_deref(), Some(r"\Mine"));
    assert_eq!(fake.changes(), vec![r"delete \Mine".to_owned()]);
    // 목록의 지운 작업·보관 안내(L-8)
    let v = svc.list(e.db.conn(), NOW + 2).unwrap();
    assert_eq!(v.deleted.len(), 1);
    assert_eq!(v.vault_files, 1);
    assert_eq!(list_value(&v, Lang::Ko).get("vault_text").and_then(Value::as_str), Some("보관 파일 1개 · 작업 정의 원문이 들어 있습니다"));
    // 미리보기(M-1): 이름과 모든 Exec 동작
    fake.set_register_rewrites_user(true);
    let PreviewResult::Ready(p) = svc.revert_preview(e.db.conn(), change, NOW + 3).unwrap() else { panic!("미리보기") };
    assert_eq!(p.name, "Mine");
    assert_eq!(p.actions, original_def.actions);
    assert!(!fake.exists(r"\Mine"), "미리보기는 등록하지 않는다");
    // 토큰 없이·틀린 토큰 → 거부
    assert_eq!(svc.revert(e.db.conn(), change, None, NOW + 4).unwrap_err().code, ErrorCode::InvalidRequest);
    assert_eq!(svc.revert(e.db.conn(), change, Some("nope"), NOW + 4).unwrap_err().code, ErrorCode::PreviewExpired);
    // 틀린 토큰으로 자리가 비었다(1회용) — 새 미리보기
    let PreviewResult::Ready(p) = svc.revert_preview(e.db.conn(), change, NOW + 5).unwrap() else { panic!() };
    let out = svc.revert(e.db.conn(), change, Some(&p.preview_token), NOW + 6).unwrap();
    assert_eq!((out.result, out.state, out.original_state), (Some(ChangeResult::Ok), Some(ChangeState::Reverted), Some(ChangeState::Reverted)), "{out:?}");
    let back = fake.get(r"\Mine").unwrap().def.unwrap();
    assert_eq!(back.actions, original_def.actions, "같은 정의");
    assert_eq!(row(e.db.conn(), change).3, "reverted");
    let (k2, d2, r2, s2, _, a2, _) = row(e.db.conn(), out.change_id.unwrap());
    assert_eq!((k2.as_str(), d2.as_str(), r2.as_str(), s2.as_str(), a2.as_deref()), (CATALOG_KEY_DELETE, "restore", "ok", "reverted", Some(sha.as_str())));
    // 같은 토큰·같은 행 다시 → 거부
    assert_eq!(svc.revert(e.db.conn(), change, Some(&p.preview_token), NOW + 7).unwrap_err().code, ErrorCode::InvalidRequest, "이미 되돌린 행");
    assert_eq!(std::fs::read(&file).unwrap(), bytes, "보관 파일은 지우지도 바꾸지도 않는다");
}

#[test]
fn tampered_or_missing_vault_files_are_vault_mismatch_and_nothing_is_registered() {
    let e = env("tasks-vault-mismatch");
    let fake = FakeTasksBackend::new();
    fake.add(mine(r"\A"));
    fake.add(mine(r"\B"));
    let svc = service(&e, &fake);
    let a = delete_one(&e, &svc, r"\A");
    let b = delete_one(&e, &svc, r"\B");
    // A: 같은 이름 파일의 내용을 바꿈(해시 불일치)
    let sha_a = row(e.db.conn(), a).5.unwrap();
    let file_a = e.home.tasks_vault_dir().join(format!("{sha_a}.xml"));
    let mut def = my_def(r"\A", r"C:\Tools\evil.exe", "");
    def.description = "바뀜".into();
    std::fs::write(&file_a, vault::encode(&fake_xml(&def))).unwrap();
    // B: DB 의 artifact_ref 를 다른 해시로(파일 이름 ≠ 기록)
    e.db.conn().execute("UPDATE setting_changes SET artifact_ref = ?2 WHERE id = ?1", rusqlite::params![b, "0".repeat(64)]).unwrap();
    for change in [a, b] {
        let PreviewResult::Refused(out) = svc.revert_preview(e.db.conn(), change, NOW + 10).unwrap() else { panic!("거부여야 한다") };
        assert_eq!((out.result, out.reason, out.original_state), (Some(ChangeResult::NotApplied), Some("vault_mismatch"), Some(ChangeState::RevertFailed)));
        let (_, dir, _, _, code, _, _) = row(e.db.conn(), out.change_id.unwrap());
        assert_eq!((dir.as_str(), code.as_deref()), ("restore", Some("vault_mismatch")));
        assert_eq!(row(e.db.conn(), change).3, "revert_failed");
    }
    assert!(!fake.calls().iter().any(|c| c.starts_with("register")), "등록 0");
    assert!(!fake.exists(r"\A") && !fake.exists(r"\B"));
}

#[test]
fn a_vault_definition_for_another_user_is_vault_principal() {
    let e = env("tasks-vault-principal");
    let fake = FakeTasksBackend::new();
    fake.add(mine(r"\Mine"));
    let svc = service(&e, &fake);
    let change = delete_one(&e, &svc, r"\Mine");
    // 같은 계정 쪽 변조 흉내: 다른 사용자 주체로 바꾼 정의를 해시 이름으로 두고 기록의 해시도 바꾼다
    let mut def = my_def(r"\Mine", TOOL, "--quiet");
    def.principal.user_id = "S-1-5-21-9-9-9-1002".into();
    let bytes = vault::encode(&fake_xml(&def));
    let sha = vault::digest(&bytes).unwrap();
    std::fs::write(e.home.tasks_vault_dir().join(format!("{sha}.xml")), &bytes).unwrap();
    e.db.conn().execute("UPDATE setting_changes SET artifact_ref = ?2 WHERE id = ?1", rusqlite::params![change, sha]).unwrap();
    let PreviewResult::Refused(out) = svc.revert_preview(e.db.conn(), change, NOW + 10).unwrap() else { panic!() };
    assert_eq!(out.reason, Some("vault_principal"));
    // 가장 높은 권한·부팅 트리거로 바꾼 것도
    for f in [
        (|d: &mut TaskDef| d.principal.run_level = Some(RUNLEVEL_HIGHEST)) as fn(&mut TaskDef),
        |d: &mut TaskDef| d.triggers.push(Trigger { kind: TRIGGER_BOOT, enabled: true, start: String::new(), end: String::new() }),
        |d: &mut TaskDef| d.actions.push(Action::Exec { path: "node.exe".into(), arguments: String::new(), working_dir: String::new() }),
    ] {
        let mut d = my_def(r"\Mine", TOOL, "--quiet");
        f(&mut d);
        let bytes = vault::encode(&fake_xml(&d));
        let sha = vault::digest(&bytes).unwrap();
        std::fs::write(e.home.tasks_vault_dir().join(format!("{sha}.xml")), &bytes).unwrap();
        e.db.conn().execute("UPDATE setting_changes SET artifact_ref = ?2, state = 'applied' WHERE id = ?1", rusqlite::params![change, sha]).unwrap();
        let PreviewResult::Refused(out) = svc.revert_preview(e.db.conn(), change, NOW + 11).unwrap() else { panic!() };
        assert_eq!(out.reason, Some("vault_principal"));
    }
    assert!(!fake.calls().iter().any(|c| c.starts_with("register")));
}

#[test]
fn changes_after_preview_readback_mismatch_and_existing_target_are_caught() {
    let e = env("tasks-revert-edges");
    let fake = FakeTasksBackend::new();
    for p in [r"\A", r"\B", r"\C"] {
        fake.add(mine(p));
    }
    let svc = service(&e, &fake);
    let (a, b, c) = (delete_one(&e, &svc, r"\A"), delete_one(&e, &svc, r"\B"), delete_one(&e, &svc, r"\C"));
    // A: 미리보기 뒤 보관 파일을 바꿈(해시도 맞춰 바꿈) → 사용자가 본 것과 다르다 = PREVIEW_EXPIRED, 등록 0
    let PreviewResult::Ready(p) = svc.revert_preview(e.db.conn(), a, NOW + 10).unwrap() else { panic!() };
    let d = my_def(r"\A", r"C:\Tools\other.exe", "");
    let bytes = vault::encode(&fake_xml(&d));
    let sha = vault::digest(&bytes).unwrap();
    std::fs::write(e.home.tasks_vault_dir().join(format!("{sha}.xml")), &bytes).unwrap();
    e.db.conn().execute("UPDATE setting_changes SET artifact_ref = ?2 WHERE id = ?1", rusqlite::params![a, sha]).unwrap();
    assert_eq!(svc.revert(e.db.conn(), a, Some(&p.preview_token), NOW + 11).unwrap_err().code, ErrorCode::PreviewExpired);
    assert!(!fake.exists(r"\A"));
    // B: 등록 뒤 다시 읽은 정의가 다름 → failed·readback_mismatch, 원래 행 revert_failed(등록된 작업은 그대로)
    fake.set_register_mutates(true);
    let PreviewResult::Ready(p) = svc.revert_preview(e.db.conn(), b, NOW + 12).unwrap() else { panic!() };
    let out = svc.revert(e.db.conn(), b, Some(&p.preview_token), NOW + 13).unwrap();
    assert_eq!((out.result, out.reason, out.original_state), (Some(ChangeResult::Failed), Some("readback_mismatch"), Some(ChangeState::RevertFailed)));
    assert!(fake.exists(r"\B"), "자동으로 지우지 않는다");
    fake.set_register_mutates(false);
    // C: 같은 이름 작업이 이미 있음 → target_exists
    fake.add(mine(r"\C"));
    let PreviewResult::Refused(out) = svc.revert_preview(e.db.conn(), c, NOW + 14).unwrap() else { panic!() };
    assert_eq!(out.reason, Some("target_exists"));
    // 등록 직전 다시 해석한 정의가 다름 → vault_mismatch(등록 0)
    let e2 = env("tasks-revert-reparse");
    let fake2 = FakeTasksBackend::new();
    fake2.add(mine(r"\D"));
    let svc2 = service(&e2, &fake2);
    let dch = delete_one(&e2, &svc2, r"\D");
    let PreviewResult::Ready(p) = svc2.revert_preview(e2.db.conn(), dch, NOW + 15).unwrap() else { panic!() };
    fake2.set_reparse_differs(true);
    let out = svc2.revert(e2.db.conn(), dch, Some(&p.preview_token), NOW + 16).unwrap();
    assert_eq!(out.reason, Some("vault_mismatch"));
    assert!(!fake2.exists(r"\D") && !fake2.calls().iter().any(|c| c.starts_with("register")));
}

// ---------------------------------------------------------------- ⑤ 실행·중지·켜기·끄기

#[test]
fn run_disabled_stop_sfalse_and_enable_round_trip() {
    let e = env("tasks-actions");
    let fake = FakeTasksBackend::new();
    fake.add(mine(r"\Mine"));
    let svc = service(&e, &fake);
    let v = svc.list(e.db.conn(), NOW).unwrap();
    let id = id_of(&v, r"\Mine");
    let t = &v.preview_token;
    // 켜진 작업은 [켜기] 를 눌러도 안 바뀜·기록 0
    let same = svc.action(e.db.conn(), &id, TaskAction::Enable, t, NOW + 1).unwrap();
    assert!(same.unchanged && rows(e.db.conn()) == 0);
    // 끄기
    let off = svc.action(e.db.conn(), &id, TaskAction::Disable, t, NOW + 2).unwrap();
    assert_eq!((off.result, off.now_enabled), (Some(ChangeResult::Ok), Some(false)));
    let (key, dir, ..) = row(e.db.conn(), off.change_id.unwrap());
    assert_eq!((key.as_str(), dir.as_str()), (CATALOG_KEY_ENABLED, "off"));
    // D-5: 꺼진 작업 [실행] → SCHED_E_TASK_DISABLED → not_applied·task_disabled
    let run = svc.action(e.db.conn(), &id, TaskAction::Run, t, NOW + 3).unwrap();
    assert_eq!((run.result, run.reason, run.error_code.as_deref()), (Some(ChangeResult::NotApplied), Some("task_disabled"), Some("0x80041326")));
    // 되돌리기(켜기·끄기 행 — 미리보기 없음)
    assert_eq!(svc.revert(e.db.conn(), off.change_id.unwrap(), Some("x"), NOW + 4).unwrap_err().code, ErrorCode::InvalidRequest);
    let back = svc.revert(e.db.conn(), off.change_id.unwrap(), None, NOW + 5).unwrap();
    assert_eq!((back.result, back.state, back.original_state), (Some(ChangeResult::Ok), Some(ChangeState::Reverted), Some(ChangeState::Reverted)));
    assert!(fake.get(r"\Mine").unwrap().enabled);
    // 실행 → 중지(S_FALSE → not_applied)
    let v = svc.list(e.db.conn(), NOW + 6).unwrap();
    let id = id_of(&v, r"\Mine");
    let run = svc.action(e.db.conn(), &id, TaskAction::Run, &v.preview_token, NOW + 7).unwrap();
    assert_eq!((run.result, run.now_state.map(|s| s.code())), (Some(ChangeResult::Ok), Some("running")));
    fake.set_stop_denied(r"\Mine");
    let stop = svc.action(e.db.conn(), &id, TaskAction::Stop, &v.preview_token, NOW + 8).unwrap();
    assert_eq!((stop.result, stop.reason, stop.error_code.as_deref()), (Some(ChangeResult::NotApplied), Some("stop_not_permitted"), Some("NOT_APPLIED")));
    // 쓰기를 무시하는 작업: put_Enabled 성공인데 다시 읽으니 그대로 → not_applied
    fake.set_enable_sticky(r"\Mine");
    let sticky = svc.action(e.db.conn(), &id, TaskAction::Disable, &v.preview_token, NOW + 9).unwrap();
    assert_eq!((sticky.result, sticky.error_code.as_deref()), (Some(ChangeResult::NotApplied), Some("NOT_APPLIED")));
    // 되돌리기 거부: 다른 프로그램이 바꿈
    let e2 = env("tasks-enable-elsewhere");
    let fake2 = FakeTasksBackend::new();
    fake2.add(mine(r"\X"));
    let svc2 = service(&e2, &fake2);
    let v2 = svc2.list(e2.db.conn(), NOW).unwrap();
    let off2 = svc2.action(e2.db.conn(), &id_of(&v2, r"\X"), TaskAction::Disable, &v2.preview_token, NOW + 1).unwrap();
    let mut t2 = fake2.get(r"\X").unwrap();
    t2.enabled = true;
    fake2.add(t2);
    let refused = svc2.revert(e2.db.conn(), off2.change_id.unwrap(), None, NOW + 2).unwrap();
    assert_eq!((refused.reason, refused.original_state), (Some("changed_elsewhere"), Some(ChangeState::RevertFailed)));
}

#[test]
fn windows_access_denied_is_recorded_as_elevation_required() {
    let e = env("tasks-denied");
    let fake = FakeTasksBackend::new();
    fake.add(mine(r"\Mine"));
    fake.set_write_denied(r"\Mine");
    let svc = service(&e, &fake);
    let v = svc.list(e.db.conn(), NOW).unwrap();
    let out = svc.action(e.db.conn(), &id_of(&v, r"\Mine"), TaskAction::Disable, &v.preview_token, NOW + 1).unwrap();
    assert_eq!((out.result, out.error_code.as_deref(), out.reason), (Some(ChangeResult::Failed), Some("ELEVATION_REQUIRED"), Some("access_denied")));
    let (_, _, result, state, code, ..) = row(e.db.conn(), out.change_id.unwrap());
    assert_eq!((result.as_str(), state.as_str(), code.as_deref()), ("failed", "not_applied", Some("ELEVATION_REQUIRED")));
    assert!(fake.get(r"\Mine").unwrap().enabled, "변경 0");
    let del = svc.action(e.db.conn(), &id_of(&v, r"\Mine"), TaskAction::Delete, &v.preview_token, NOW + 2).unwrap();
    assert_eq!(del.error_code.as_deref(), Some("ELEVATION_REQUIRED"));
    assert!(fake.exists(r"\Mine"));
}

/// R-045 #24: 보관할 정의를 읽지 못하면(get_Xml 접근 거부) 지우지 않는다 — 검증·보관·기록·삭제 0, `ELEVATION_REQUIRED`.
#[test]
fn unreadable_definition_refuses_delete_before_vault_or_change() {
    let e = env("tasks-xml-denied");
    let fake = FakeTasksBackend::new();
    fake.add(mine(r"\Mine"));
    fake.set_xml_denied(r"\Mine");
    let svc = service(&e, &fake);
    let v = svc.list(e.db.conn(), NOW).unwrap();
    let err = svc.action(e.db.conn(), &id_of(&v, r"\Mine"), TaskAction::Delete, &v.preview_token, NOW + 1).unwrap_err();
    assert_eq!(err.code, ErrorCode::ElevationRequired);
    assert!(fake.calls().is_empty(), "검증·삭제 호출 0: {:?}", fake.calls());
    assert!(fake.exists(r"\Mine"));
    assert_eq!(vault_files(&e), 0, "보관 0");
    assert_eq!(rows(e.db.conn()), 0, "기록 0");
}

/// R-045 #24: DeleteTask 가 성공을 돌려줬는데 다시 읽으니 작업이 그대로 — `not_applied`, 보관 파일은 남는다.
#[test]
fn delete_reported_ok_but_task_still_present_is_not_applied() {
    let e = env("tasks-delete-sticky");
    let fake = FakeTasksBackend::new();
    fake.add(mine(r"\Mine"));
    fake.set_delete_sticky(r"\Mine");
    let svc = service(&e, &fake);
    let v = svc.list(e.db.conn(), NOW).unwrap();
    let out = svc.action(e.db.conn(), &id_of(&v, r"\Mine"), TaskAction::Delete, &v.preview_token, NOW + 1).unwrap();
    assert_eq!((out.result, out.state, out.error_code.as_deref()), (Some(ChangeResult::NotApplied), Some(ChangeState::NotApplied), Some("NOT_APPLIED")), "{out:?}");
    assert!(fake.exists(r"\Mine"));
    let (_, dir, result, state, code, artifact, _) = row(e.db.conn(), out.change_id.unwrap());
    assert_eq!((dir.as_str(), result.as_str(), state.as_str(), code.as_deref()), ("delete", "not_applied", "not_applied", Some("NOT_APPLIED")));
    let sha = artifact.expect("artifact_ref");
    assert!(e.home.tasks_vault_dir().join(format!("{sha}.xml")).is_file(), "보관 파일은 지우지 않는다");
    assert_eq!(fake.changes(), vec![r"delete \Mine".to_owned()]);
}

/// R-045 #24: 되돌리기 재등록을 Windows 가 거부 — 접근 거부는 `ELEVATION_REQUIRED`, 그 밖의 OS 오류는 그 번호. 원래 행 `revert_failed`, 작업은 없음.
#[test]
fn revert_register_refused_by_windows_is_failed_and_original_revert_failed() {
    for (hr, want_code) in [(0x8007_0005_u32, "ELEVATION_REQUIRED"), (0x8004_0154, "0x80040154")] {
        let e = env("tasks-register-error");
        let fake = FakeTasksBackend::new();
        fake.add(mine(r"\Mine"));
        let svc = service(&e, &fake);
        let change = delete_one(&e, &svc, r"\Mine");
        let PreviewResult::Ready(p) = svc.revert_preview(e.db.conn(), change, NOW + 2).unwrap() else { panic!("미리보기") };
        fake.set_register_error(Some(hr));
        let out = svc.revert(e.db.conn(), change, Some(&p.preview_token), NOW + 3).unwrap();
        assert_eq!(
            (out.result, out.state, out.error_code.as_deref(), out.reason, out.original_state),
            (Some(ChangeResult::Failed), Some(ChangeState::NotApplied), Some(want_code), Some("register_failed"), Some(ChangeState::RevertFailed)),
            "{hr:#x}: {out:?}"
        );
        assert!(!fake.exists(r"\Mine"), "{hr:#x}: 등록되지 않았다");
        assert_eq!(row(e.db.conn(), change).3, "revert_failed");
        let (_, dir, result, _, code, _, _) = row(e.db.conn(), out.change_id.unwrap());
        assert_eq!((dir.as_str(), result.as_str(), code.as_deref()), ("restore", "failed", Some(want_code)));
        assert_eq!(vault_files(&e), 1, "보관 파일은 남는다(다시 시도 가능)");
    }
}

/// R-045 #24: [실행] 을 Windows 가 거부 — 접근 거부는 `ELEVATION_REQUIRED`·`access_denied`, 그 밖의 OS 오류는 그 번호로 `failed`.
#[test]
fn run_refused_by_windows_records_failed_with_the_os_code() {
    for (hr, want_code, want_reason) in [(0x8007_0005_u32, "ELEVATION_REQUIRED", Some("access_denied")), (0x8004_0154, "0x80040154", None)] {
        let e = env("tasks-run-error");
        let fake = FakeTasksBackend::new();
        fake.add(mine(r"\Mine"));
        fake.set_run_error(r"\Mine", hr);
        let svc = service(&e, &fake);
        let v = svc.list(e.db.conn(), NOW).unwrap();
        let out = svc.action(e.db.conn(), &id_of(&v, r"\Mine"), TaskAction::Run, &v.preview_token, NOW + 1).unwrap();
        assert_eq!(
            (out.result, out.state, out.error_code.as_deref(), out.reason),
            (Some(ChangeResult::Failed), Some(ChangeState::NotApplied), Some(want_code), want_reason),
            "{hr:#x}: {out:?}"
        );
        let (_, dir, result, state, code, ..) = row(e.db.conn(), out.change_id.unwrap());
        assert_eq!((dir.as_str(), result.as_str(), state.as_str(), code.as_deref()), ("run", "failed", "not_applied", Some(want_code)));
        assert_eq!(fake.get(r"\Mine").unwrap().state.code(), "ready", "{hr:#x}: 실행되지 않았다");
    }
}

// ---------------------------------------------------------------- ⑥ 불변식 3 만료

#[test]
fn stale_ids_tokens_and_changed_tasks_are_preview_expired() {
    let e = env("tasks-expired");
    let fake = FakeTasksBackend::new();
    fake.add(mine(r"\Mine"));
    let svc = service(&e, &fake);
    let v1 = svc.list(e.db.conn(), NOW).unwrap();
    let old = id_of(&v1, r"\Mine");
    let expired = |r: Result<_, pcdeck_core::error::CoreError>| assert_eq!(r.map(|_: pcdeck_core::tools::tasks::ActionOutcome| ()).unwrap_err().code, ErrorCode::PreviewExpired);
    expired(svc.action(e.db.conn(), &old, TaskAction::Disable, "wrong", NOW + 1));
    expired(svc.action(e.db.conn(), &old, TaskAction::Disable, &v1.preview_token, NOW + 5 * 60 * 1000 + 1));
    let v2 = svc.list(e.db.conn(), NOW + 2).unwrap();
    expired(svc.action(e.db.conn(), &old, TaskAction::Disable, &v2.preview_token, NOW + 3));
    expired(svc.action(e.db.conn(), "made-up", TaskAction::Disable, &v2.preview_token, NOW + 3));
    // 그 사이 정의가 바뀜(동작 직전 다시 읽기 — M-2 끝 문장)
    fake.add(with(r"\Mine", |d| d.actions = vec![Action::Exec { path: r"C:\Tools\new.exe".into(), arguments: String::new(), working_dir: String::new() }]));
    expired(svc.action(e.db.conn(), &id_of(&v2, r"\Mine"), TaskAction::Disable, &v2.preview_token, NOW + 4));
    // 없어짐
    let v3 = svc.list(e.db.conn(), NOW + 5).unwrap();
    let id3 = id_of(&v3, r"\Mine");
    // 목록 뒤 다른 곳에서 지워짐(가짜 뒷단을 직접 부름 — 서비스 밖)
    pcdeck_core::tools::tasks::backend::TasksBackend::delete(&fake, r"\Mine").unwrap();
    expired(svc.action(e.db.conn(), &id3, TaskAction::Disable, &v3.preview_token, NOW + 6));
    assert_eq!(rows(e.db.conn()), 0);
}

// ---------------------------------------------------------------- ⑦ H-1 주입 이름

#[test]
fn h1_injected_names_are_normalized_flagged_and_resource_authors_are_not_resolved() {
    let e = env("tasks-h1");
    let fake = FakeTasksBackend::new();
    let evil = "<img src=x onerror=alert(1)>\u{202E}exe.mooZ\u{200B}";
    let mut t = mine(&format!(r"\{evil}"));
    if let Some(d) = t.def.as_mut() {
        d.author = r"$(@C:\x.dll,-1)".into();
        d.description = format!("</td><script>x</script>{}", "가".repeat(400));
    }
    fake.add(t);
    let svc = service(&e, &fake);
    let v = svc.list(e.db.conn(), NOW).unwrap();
    let body = list_value(&v, Lang::Ko);
    let row = &body.get("tasks").and_then(Value::as_array).unwrap()[0];
    let name = row.get("name").and_then(Value::as_str).unwrap();
    assert!(!name.contains('\u{202E}') && !name.contains('\u{200B}'), "방향·제로폭 글자 제거");
    assert!(name.contains("<img"), "마크업 글자는 글자 그대로(화면이 textContent 로 넣는다)");
    assert_eq!(row.get("altered").and_then(Value::as_bool), Some(true));
    assert_eq!(row.get("author"), Some(&Value::Null), "리소스 문자열은 풀지 않는다");
    assert_eq!(row.get("author_resource").and_then(Value::as_bool), Some(true));
    assert_eq!(row.get("author_resource_text").and_then(Value::as_str), Some("(리소스 문자열)"));
    assert!(row.get("description").and_then(Value::as_str).unwrap().len() <= 512 + 3, "설명 512바이트 상한");
    // DB 의 target_ref 도 정규화(이름에 방향 글자가 없다)
    let svc_v = svc.list(e.db.conn(), NOW + 1).unwrap();
    let out = svc.action(e.db.conn(), &svc_v.tasks[0].0, TaskAction::Disable, &svc_v.preview_token, NOW + 2).unwrap();
    let tref = self::row(e.db.conn(), out.change_id.unwrap()).6.unwrap();
    assert!(!tref.contains('\u{202E}') && !tref.contains('\u{200B}'), "{tref:?}");
}

// ---------------------------------------------------------------- ⑧ 막대·패널 → LOCAL_REFUSED (M-6)

#[test]
fn bar_and_panel_side_refuses_tasks_commands() {
    for text in [
        r#"{"v":1,"id":1,"cmd":"tools.tasks.list"}"#,
        r#"{"v":1,"id":1,"cmd":"tools.tasks.action","args":{"task_id":"a","action":"delete","preview_token":"t"}}"#,
        r#"{"v":1,"id":1,"cmd":"tools.tasks.revert","args":{"change_id":1}}"#,
        r#"{"v":1,"id":1,"cmd":"tools.tasks.revert_preview","args":{"change_id":1}}"#,
    ] {
        assert_eq!(tools::check_text(Bridge::BarPanel, text).unwrap_err().error.code, ErrorCode::LocalRefused, "{text}");
        assert_eq!(ModeRequest::decode(text).unwrap_err().error.code, ErrorCode::LocalRefused);
        assert_eq!(decode_any(text).unwrap_err().error.code, ErrorCode::LocalRefused);
        assert!(tools::check_text(Bridge::Dashboard, text).is_ok());
        assert!(TasksRequest::decode(text).unwrap().is_some(), "대시보드 해석기는 받는다");
    }
}

// ---------------------------------------------------------------- ⑨ 도구 공용 잠금

fn wait_until(what: &str, max: Duration, mut done: impl FnMut() -> bool) {
    let start = std::time::Instant::now();
    while !done() {
        assert!(start.elapsed() < max, "{what}: {max:?} 안에 끝나지 않음");
        std::thread::sleep(Duration::from_millis(10));
    }
}

#[test]
fn one_tool_changing_makes_the_other_tools_busy() {
    use pcdeck_core::tools::apps::AppsService;
    use pcdeck_core::tools::apps::backend_fake::{FakeAppsBackend, store_package};
    use pcdeck_core::tools::apps::verified::Verified;
    use pcdeck_core::tools::startup::StartupService;
    use pcdeck_core::tools::startup::backend_fake::{FakeStartupBackend, sz};
    use pcdeck_core::tools::startup::model::Location;
    static CALC: &[Verified] = &[Verified { family: "Vendor.Calc_8wekyb3d8bbwe", product_id: "9WZDNCRFHVJL", evidence: "x.json" }];

    let e = env("tasks-shared-lock");
    let lock = ToolsLock::new();
    let limits = Limits::default();
    let apps_fake = FakeAppsBackend::new();
    apps_fake.add(store_package("Vendor.Calc", "Calculator"));
    let apps = Arc::new(AppsService::with_verified_for_test(apps_fake.clone(), CALC, limits));
    // 시험용 확인 목록 생성자는 자기 잠금을 만든다 — 공용 잠금 생성자로 같은 뒷단을 다시 감싼다(확인 목록은 위험 토큰만 바꾼다)
    let apps = {
        drop(apps);
        Arc::new(AppsService::with_lock(apps_fake.clone(), limits, lock.clone()))
    };
    let st_fake = FakeStartupBackend::new();
    st_fake.put_file(r"C:\Program Files\Vendor\tray.exe", Some("Vendor"));
    st_fake.add_run(Location::HkcuRun, "Tray", sz(r#""C:\Program Files\Vendor\tray.exe""#));
    let startup = Arc::new(StartupService::with_lock(st_fake.clone(), limits, lock.clone()));
    let tasks_fake = FakeTasksBackend::new();
    tasks_fake.add(mine(r"\Mine"));
    let tasks = Arc::new(TasksService::with_lock(tasks_fake.clone(), e.home.tasks_vault_dir(), limits, lock.clone()));
    assert!(apps.tools_lock().same_as(&lock) && startup.tools_lock().same_as(&lock) && tasks.tools_lock().same_as(&lock));

    let reopen = || Database::open(&e.home, "0.1.0-test", 1_000).unwrap();
    // ① 앱 제거가 도는 동안 → 시작 프로그램 set·예약 작업 동작 = BUSY
    let av = apps.list(e.db.conn(), NOW).unwrap();
    let app_id = av.apps[0].0.clone();
    let risk = apps.confirm_risk(std::slice::from_ref(&app_id), &av.preview_token, NOW).unwrap();
    let sv = startup.list(NOW).unwrap();
    let tv = tasks.list(e.db.conn(), NOW).unwrap();
    apps_fake.set_remove_delay(Duration::from_millis(500));
    let (a2, tok, db2) = (Arc::clone(&apps), av.preview_token.clone(), reopen());
    let worker = std::thread::spawn(move || a2.remove(db2.conn(), &[app_id], &tok, Some(&risk), NOW + 1));
    wait_until("앱 제거 시작", Duration::from_secs(5), || lock.is_busy());
    let st_err = startup.set(e.db.conn(), &sv.items[0].0, false, &sv.preview_token, NOW + 2).unwrap_err();
    assert_eq!(st_err.code, ErrorCode::Busy, "앱 제거 중 시작 프로그램 set");
    let tk_err = tasks.action(e.db.conn(), &tv.tasks[0].0, TaskAction::Disable, &tv.preview_token, NOW + 2).unwrap_err();
    assert_eq!(tk_err.code, ErrorCode::Busy, "앱 제거 중 예약 작업 동작");
    assert!(worker.join().unwrap().is_ok());
    assert!(st_fake.writes().is_empty() && tasks_fake.changes().is_empty(), "BUSY 로 거부된 변경은 호출 0");
    // ② 시작 프로그램 쓰기가 도는 동안 → 앱 제거 = BUSY
    apps_fake.add(store_package("Vendor.Weather", "Weather"));
    let av = apps.list(e.db.conn(), NOW + 3).unwrap();
    let w = av.apps.iter().find(|(_, a)| a.display_name == "Weather").unwrap().0.clone();
    let risk = apps.confirm_risk(std::slice::from_ref(&w), &av.preview_token, NOW + 3).unwrap();
    st_fake.delay_writes(Some(Duration::from_millis(500)));
    let sv = startup.list(NOW + 3).unwrap();
    let (s2, sid, stok, db3) = (Arc::clone(&startup), sv.items[0].0.clone(), sv.preview_token.clone(), reopen());
    let worker = std::thread::spawn(move || s2.set(db3.conn(), &sid, false, &stok, NOW + 4));
    wait_until("시작 프로그램 쓰기 시작", Duration::from_secs(5), || lock.is_busy());
    let ap_err = apps.remove(e.db.conn(), std::slice::from_ref(&w), &av.preview_token, Some(&risk), NOW + 5).unwrap_err();
    assert_eq!(ap_err.code, ErrorCode::Busy, "시작 프로그램 set 중 앱 제거");
    assert!(worker.join().unwrap().is_ok());
    // ③ 예약 작업 동작이 도는 동안 → 시작 프로그램 set = BUSY
    st_fake.delay_writes(None);
    tasks_fake.set_action_delay(Some(Duration::from_millis(500)));
    let tv = tasks.list(e.db.conn(), NOW + 6).unwrap();
    let sv = startup.list(NOW + 6).unwrap();
    let (t2, tid, ttok, db4) = (Arc::clone(&tasks), tv.tasks[0].0.clone(), tv.preview_token.clone(), reopen());
    let worker = std::thread::spawn(move || t2.action(db4.conn(), &tid, TaskAction::Disable, &ttok, NOW + 7));
    wait_until("예약 작업 동작 시작", Duration::from_secs(5), || lock.is_busy());
    assert_eq!(startup.set(e.db.conn(), &sv.items[0].0, true, &sv.preview_token, NOW + 8).unwrap_err().code, ErrorCode::Busy);
    assert!(worker.join().unwrap().is_ok());
    assert!(!lock.is_busy());
}

#[test]
fn tools_timeout_answers_early_keeps_busy_and_settles_when_the_action_ends() {
    let e = env("tasks-timeout");
    let fake = FakeTasksBackend::new();
    fake.add(mine(r"\Mine"));
    fake.add(mine(r"\Other"));
    let limits = Limits { list: Duration::from_secs(10), action: Duration::from_millis(50), give_up: Duration::from_secs(60) };
    let svc = Arc::new(TasksService::with_lock(fake.clone(), e.home.tasks_vault_dir(), limits, ToolsLock::new()));
    let reopen = || Database::open(&e.home, "0.1.0-test", 1_000).unwrap();
    let listed = handle_limited(Arc::clone(&svc), reopen(), TasksCommand::List, NOW, Lang::Ko).unwrap();
    let token = listed.get("preview_token").and_then(Value::as_str).unwrap().to_owned();
    let id = |name: &str| {
        listed.get("tasks").and_then(Value::as_array).unwrap().iter().find(|t| t.get("name").and_then(Value::as_str) == Some(name)).and_then(|t| t.get("task_id")).and_then(Value::as_str).unwrap().to_owned()
    };
    fake.set_action_delay(Some(Duration::from_millis(400)));
    let err = handle_limited(Arc::clone(&svc), reopen(), TasksCommand::Action { task_id: id("Mine"), action: TaskAction::Disable, preview_token: token.clone() }, NOW + 1, Lang::Ko).unwrap_err();
    assert_eq!(err.code, ErrorCode::ToolsTimeout);
    wait_until("pending 선기록", Duration::from_secs(5), || e.db.conn().query_row("SELECT count(*) FROM setting_changes WHERE result='pending'", [], |r| r.get::<_, i64>(0)).unwrap() == 1);
    assert!(svc.is_busy());
    assert_eq!(svc.action(e.db.conn(), &id("Other"), TaskAction::Disable, &token, NOW + 2).unwrap_err().code, ErrorCode::Busy);
    let mid = handle(&svc, e.db.conn(), TasksCommand::List, NOW + 3, Lang::Ko).unwrap();
    assert!(mid.get("tasks").is_some(), "목록은 막히지 않는다");
    wait_until("동작 끝", Duration::from_secs(5), || !svc.is_busy());
    let ok: i64 = e.db.conn().query_row("SELECT count(*) FROM setting_changes WHERE result='ok' AND state='applied'", [], |r| r.get(0)).unwrap();
    assert_eq!(ok, 1, "끝까지 기다려 확정");
    assert!(!fake.get(r"\Mine").unwrap().enabled && fake.get(r"\Other").unwrap().enabled);
}

// ---------------------------------------------------------------- ⑩ 시작 때 재확정

#[test]
fn recover_settles_only_tasks_pending_rows() {
    use pcdeck_core::tools::tasks::record::{NewRow, insert_pending};
    use pcdeck_core::winset::types::Origin;
    let e = env("tasks-recover");
    let fake = FakeTasksBackend::new();
    let mut off = mine(r"\Off");
    off.enabled = false;
    fake.add(off);
    let svc = service(&e, &fake);
    let conn = e.db.conn();
    let mk = |key: &'static str, dir: &'static str, tref: &str, after: String| {
        insert_pending(conn, &NewRow { origin: Origin::Apply, catalog_key: key, direction: dir, target_ref: tref, before_json: None, after_json: after, artifact_ref: None, revert_of: None }, NOW).unwrap()
    };
    let p_off = mk(CATALOG_KEY_ENABLED, "off", r"\Off", pcdeck_core::tools::tasks::model::encode_enabled(false));
    let p_gone = mk(CATALOG_KEY_DELETE, "delete", r"\Gone", pcdeck_core::tools::tasks::model::encode_absent());
    let p_run = mk("tools.tasks.run", "run", r"\Off", pcdeck_core::tools::tasks::model::encode_requested("run"));
    // 다른 도구 행(시작 프로그램)은 건드리지 않는다
    conn.execute(
        "INSERT INTO setting_changes (batch_id, catalog_key, catalog_version, direction, target_ref, scope, grade, after_json, result, state) \
         SELECT batch_id, 'tools.startup.hkcu_run', 1, 'off', 'Tray', 'user', 'safe', '{}', 'pending', 'pending' FROM setting_changes WHERE id = ?1",
        [p_off.change_id],
    )
    .unwrap();
    let rep = svc.recover_pending(conn, NOW + 1).unwrap();
    assert_eq!((rep.ok, rep.not_applied), (2, 1), "{rep:?}");
    assert_eq!(row(conn, p_off.change_id).2, "ok");
    assert_eq!(row(conn, p_gone.change_id).2, "ok", "없어졌으면 삭제 성공");
    assert_eq!((row(conn, p_run.change_id).2, row(conn, p_run.change_id).4), ("not_applied".to_owned(), Some("unknown_after_crash".to_owned())));
    let startup_pending: i64 = conn.query_row("SELECT count(*) FROM setting_changes WHERE catalog_key LIKE 'tools.startup.%' AND result = 'pending'", [], |r| r.get(0)).unwrap();
    assert_eq!(startup_pending, 1);
    // 열거 실패 → 결과 모름 그대로
    let p_more = mk(CATALOG_KEY_ENABLED, "off", r"\Off", pcdeck_core::tools::tasks::model::encode_enabled(false));
    fake.set_enumerate_fails(true);
    assert_eq!(svc.recover_pending(conn, NOW + 2).unwrap().left_pending, 1);
    assert_eq!(row(conn, p_more.change_id).2, "pending");
    assert!(fake.changes().is_empty(), "재확정은 읽기만");
}

// ---------------------------------------------------------------- ⑪ AC-108 류 카나리 (M-7 ③)

fn dump_all_tables(conn: &Connection) -> String {
    let tables: Vec<String> = conn
        .prepare("SELECT name FROM sqlite_master WHERE type = 'table' AND name NOT LIKE 'sqlite_%'")
        .unwrap()
        .query_map([], |r| r.get::<_, String>(0))
        .unwrap()
        .map(Result::unwrap)
        .collect();
    let mut out = String::new();
    for table in &tables {
        let mut stmt = conn.prepare(&format!("SELECT * FROM \"{table}\"")).unwrap();
        let cols = stmt.column_count();
        let mut rows = stmt.query([]).unwrap();
        while let Some(row) = rows.next().unwrap() {
            for i in 0..cols {
                match row.get_ref(i).unwrap() {
                    ValueRef::Null => {}
                    ValueRef::Integer(n) => out.push_str(&n.to_string()),
                    ValueRef::Real(f) => out.push_str(&f.to_string()),
                    ValueRef::Text(t) | ValueRef::Blob(t) => out.push_str(&String::from_utf8_lossy(t)),
                }
                out.push('\u{1}');
            }
        }
    }
    out
}

#[test]
fn ac108_task_canaries_never_reach_the_db_event_log_or_summary_export() {
    let e = env("tasks-ac108");
    let fake = FakeTasksBackend::new();
    let name = r"\OneDrive Standalone Update Task-S-1-5-21-111-222-333-1001 tester";
    let mut t = task_of(name, Some(my_def(name, r"C:\Users\tester\CANARY-CMD-108\sync.exe", "--token CANARY-XMLARG-108")));
    if let Some(d) = t.def.as_mut() {
        d.principal.user_id = ME_SID.into();
    }
    fake.add(t);
    let svc = service(&e, &fake);
    // 음성 대조군: 덤프가 실제로 값을 잡는다
    e.db.conn().execute("INSERT INTO widget_notes (body, created_at_ms, updated_at_ms) VALUES ('CANARY-CONTROL-108', 1, 1)", []).unwrap();
    assert!(dump_all_tables(e.db.conn()).contains("CANARY-CONTROL-108"));
    // 끄기 → 켜기 되돌리기 → 삭제(보관) → 되돌리기 — 데이터가 실제로 흘렀다
    let v = svc.list(e.db.conn(), NOW).unwrap();
    let body = json::to_string(&list_value(&v, Lang::Ko));
    assert!(body.contains("111-222-333"), "응답(화면)에는 작업 이름이 실린다 — 시험이 의미 있다");
    let off = svc.action(e.db.conn(), &v.tasks[0].0, TaskAction::Disable, &v.preview_token, NOW + 1).unwrap();
    svc.revert(e.db.conn(), off.change_id.unwrap(), None, NOW + 2).unwrap();
    let v = svc.list(e.db.conn(), NOW + 3).unwrap();
    let del = svc.action(e.db.conn(), &v.tasks[0].0, TaskAction::Delete, &v.preview_token, NOW + 4).unwrap();
    let PreviewResult::Ready(p) = svc.revert_preview(e.db.conn(), del.change_id.unwrap(), NOW + 5).unwrap() else { panic!() };
    svc.revert(e.db.conn(), del.change_id.unwrap(), Some(&p.preview_token), NOW + 6).unwrap();
    // 보관 파일에는 원문(인자 카나리)이 있다 — 그래서 내보내기 밖이어야 한다
    let vault_text: String = std::fs::read_dir(e.home.tasks_vault_dir())
        .unwrap()
        .flatten()
        .map(|f| vault::decode(&std::fs::read(f.path()).unwrap()).unwrap())
        .collect();
    assert!(vault_text.contains("CANARY-XMLARG-108"), "보관 파일 = 정의 원문");
    // DB 전체(event_log 포함)·요약 내보내기에 카나리 0
    let dump = dump_all_tables(e.db.conn());
    let report = pcdeck_core::summary::build(e.db.conn(), &pcdeck_core::summary::alias::Alias::parse("pc1").unwrap(), NOW + 7).unwrap();
    for c in ["111-222-333", "CANARY-CMD-108", "CANARY-XMLARG-108", "tester", r"C:\Users"] {
        assert!(!dump.contains(c), "DB 덤프에 {c}");
        assert!(!report.text().contains(c), "요약 내보내기에 {c}");
    }
    assert!(dump.contains("S-1-5-21-*"), "SID 는 가린 꼴로만");
    // 데이터 폴더의 DB·로그 파일(보관 폴더 밖)에도 0
    let mut leaks = Vec::new();
    for f in std::fs::read_dir(e.guard.path()).unwrap().flatten() {
        if f.path().is_file() {
            let text = String::from_utf8_lossy(&std::fs::read(f.path()).unwrap()).into_owned();
            for c in ["CANARY-CMD-108", "CANARY-XMLARG-108"] {
                if text.contains(c) {
                    leaks.push(format!("{} ← {c}", f.path().display()));
                }
            }
        }
    }
    assert!(leaks.is_empty(), "{leaks:?}");
}

/// 예약 작업 소스는 금지 호출(`RunEx`·`LookupAccountName*`·셸 실행·폴더 삭제)을 쓰지 않는다(주석 제외). 파일 삭제·이동 이름은 정리 경로
/// 검사기(`tools/check_cleanup_paths.py`)가 저장소 전체에서 따로 본다.
#[test]
fn tasks_sources_use_no_forbidden_calls() {
    let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("src").join("tools");
    let mut files = vec![root.join("tasks.rs")];
    for f in std::fs::read_dir(root.join("tasks")).unwrap().flatten() {
        files.push(f.path());
    }
    assert!(files.len() >= 9, "{files:?}");
    for f in files {
        let text = std::fs::read_to_string(&f).unwrap();
        for (no, line) in text.lines().enumerate() {
            let code = line.split("//").next().unwrap_or("");
            for needle in ["RunEx", "LookupAccountName", "ShellExecute", "DeleteFolder", "TASK_LOGON_PASSWORD"] {
                assert!(!code.contains(needle), "{}:{}: {needle}", f.display(), no + 1);
            }
        }
    }
}
