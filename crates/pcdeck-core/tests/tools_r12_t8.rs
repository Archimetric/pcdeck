//! R12-T8 구현 보안 검토 수정(`docs/r12/SECURITY-REVIEW-R12-IMPL.md` · `security-impl/findings.json`)의 반증 시험. **실제 작업 스케줄러·
//! 레지스트리·패키지는 건드리지 않는다**(RG5 — 가짜 뒷단만, DB·보관 폴더는 `%TEMP%\pcdeck-core-tests\` 새 폴더, 끝에 정리).
//!
//! - R12I-M1: 예약 작업 COM 호출이 뒷단 기다림 상한을 넘기면(`BackendError::Timeout`) 행을 `failed` 로 닫지 않고 `pending`(결과 모름) →
//!   늦게 끝난 뒤 다음 목록에서 실제 상태로 확정 → 지운 작업이면 [되돌리기] 가 살아 있다. Windows 가 결국 거부했으면 `not_applied`.
//! - R12I-M2: 지우기 직전 **보관할 바로 그 XML** 을 Windows 해석(`NewTask`+`put_XmlText`)으로 되돌리기와 같은 판정에 넣어 통과할 때만 삭제
//!   (URI 없음·사용자 표기 다름·보호 대상으로 바뀜·열거 정의와 다름 → 거부·변경 0·보관 0·기록 0).
//! - R12I-M3: `.cmd`·`.bat`·`.lnk` 등의 줄기 대조, `cmd.exe` 가 도는 배치 파일, 실행기 인자, 짧은 이름(8.3) 펼치기(실패 = 보호), 바로 가기의
//!   바로 가기(최대 2단계), npm 전역 설치 Claude Code 의 실제 두 형태.
//! - R12I-L2: `target_ref` 가 길이가 바뀌는 대소문자 글자에서 꺼지지 않고, 기기 이름도 가린다.
//! - R12I-L4: 앱 제거가 도는 동안 공용 잠금이 처음 한도를 넘겨도 다른 변경은 `BUSY`.
//! - R12I-L5: `*.confirm_risk` 는 대시보드 전용.

mod common;

use pcdeck_core::db::Database;
use pcdeck_core::error::ErrorCode;
use pcdeck_core::home::{DataHome, MapEnv, ProtectedRoots, RunMode};
use pcdeck_core::i18n::Lang;
use pcdeck_core::ipc::tools::tasks::{TasksCommand, handle};
use pcdeck_core::ipc::tools::{self, Bridge};
use pcdeck_core::protect::static_judge::{
    StaticReason, StaticVerdict, command_line_candidates, judge_static_resolving, judge_static_with, shortcut_candidates,
};
use pcdeck_core::protect::table::NameCategory;
use pcdeck_core::tools::lock::ToolsLock;
use pcdeck_core::tools::startup::backend::Shortcut;
use pcdeck_core::tools::startup::backend_fake::{FakeStartupBackend, sz};
use pcdeck_core::tools::startup::model::{DriveKind, Location, target_ref};
use pcdeck_core::tools::startup::{Limits, StartupService};
use pcdeck_core::tools::tasks::backend_fake::{FakeTasksBackend, my_def, task_of};
use pcdeck_core::tools::tasks::model::{Action, RawTask, TaskDef};
use pcdeck_core::tools::tasks::{ListView, PreviewResult, TaskAction, TasksService};
use pcdeck_core::winset::types::{ChangeResult, ChangeState};
use rusqlite::Connection;
use std::sync::Arc;
use std::time::Duration;

const NOW: i64 = 1_700_000_000_000;
const TOOL: &str = r"C:\Tools\backup.exe";
const DELETE_BLOCKED: &str = "이 작업은 지우면 다시 등록할 수 없습니다 — 끄기를 쓰세요";

/// 시험 데이터 폴더 + DB(필드 선언 순서로 버려진다 — DB 를 먼저 닫고 폴더를 마지막에 지운다).
struct Env {
    db: Database,
    home: DataHome,
    _guard: common::TestDir,
}

fn env(name: &str) -> Env {
    let guard = common::fresh_guard(name);
    let e = MapEnv::default().with("PCDECK_HOME", guard.path().as_os_str());
    let home = DataHome::resolve(RunMode::Test, &e, ProtectedRoots::from_os().unwrap()).unwrap();
    let db = Database::open(&home, "0.1.0-test", 1_000).unwrap();
    Env { db, home, _guard: guard }
}

fn mine(path: &str) -> RawTask {
    task_of(path, Some(my_def(path, TOOL, "--quiet")))
}

fn with(path: &str, f: impl FnOnce(&mut TaskDef)) -> RawTask {
    let mut d = my_def(path, TOOL, "--quiet");
    f(&mut d);
    task_of(path, Some(d))
}

fn id_of(v: &ListView, path: &str) -> String {
    v.tasks.iter().find(|(_, e)| e.task.path == path).map(|(id, _)| id.clone()).unwrap_or_else(|| panic!("{path} 없음"))
}

fn rows(conn: &Connection) -> i64 {
    conn.query_row("SELECT count(*) FROM setting_changes", [], |r| r.get(0)).unwrap()
}

fn result_state(conn: &Connection, id: i64) -> (String, String) {
    conn.query_row("SELECT result, state FROM setting_changes WHERE id = ?1", [id], |r| Ok((r.get(0)?, r.get(1)?))).unwrap()
}

fn vault_files(e: &Env) -> usize {
    std::fs::read_dir(e.home.tasks_vault_dir()).map(|d| d.count()).unwrap_or(0)
}

fn s(v: &[&str]) -> Vec<String> {
    v.iter().map(|x| (*x).to_owned()).collect()
}

fn wait_until(what: &str, max: Duration, mut done: impl FnMut() -> bool) {
    let start = std::time::Instant::now();
    while !done() {
        assert!(start.elapsed() < max, "{what}: {max:?} 안에 끝나지 않음");
        std::thread::sleep(Duration::from_millis(10));
    }
}

// ---------------------------------------------------------------- R12I-M1 시간 초과 = 결과 모름

#[test]
fn m1_a_delete_past_the_com_wait_stays_pending_then_settles_ok_and_stays_revertible() {
    let e = env("t8-m1-delete");
    let fake = FakeTasksBackend::new();
    fake.add(mine(r"\Mine"));
    let svc = TasksService::new(fake.clone(), e.home.tasks_vault_dir());
    let v = svc.list(e.db.conn(), NOW).unwrap();
    fake.set_times_out(r"\Mine");
    let out = svc.action(e.db.conn(), &id_of(&v, r"\Mine"), TaskAction::Delete, &v.preview_token, NOW + 1).unwrap();
    // 고치기 전: Timeout 이 Windows 거부 갈래로 가서 failed·not_applied 로 확정됐다(R12I-M1)
    assert_eq!((out.result, out.state, out.error_code.as_deref()), (Some(ChangeResult::Pending), Some(ChangeState::Pending), None), "{out:?}");
    let change = out.change_id.unwrap();
    assert_eq!(result_state(e.db.conn(), change), ("pending".to_owned(), "pending".to_owned()));
    assert_eq!(vault_files(&e), 1, "보관 파일은 삭제 전에 이미 있다");
    // 늦게 끝난 Windows 일 → 다음 목록(재확정 포함)이 실제 상태로 확정
    fake.finish_late(true);
    assert!(!fake.exists(r"\Mine"));
    let listed = handle(&svc, e.db.conn(), TasksCommand::List, NOW + 2, Lang::Ko).unwrap();
    assert!(listed.get("tasks").is_some());
    assert_eq!(result_state(e.db.conn(), change), ("ok".to_owned(), "applied".to_owned()));
    let v = svc.list(e.db.conn(), NOW + 3).unwrap();
    assert!(v.deleted.iter().any(|d| d.change_id == change), "지운 작업 목록에 있다: {:?}", v.deleted);
    // [되돌리기] 가 살아 있다
    let PreviewResult::Ready(p) = svc.revert_preview(e.db.conn(), change, NOW + 4).unwrap() else { panic!("되돌리기 미리보기가 거부됨") };
    let back = svc.revert(e.db.conn(), change, Some(&p.preview_token), NOW + 5).unwrap();
    assert_eq!((back.result, back.original_state), (Some(ChangeResult::Ok), Some(ChangeState::Reverted)), "{back:?}");
    assert!(fake.exists(r"\Mine"));
}

#[test]
fn m1_a_late_windows_refusal_is_settled_not_applied_and_enable_and_restore_timeouts_stay_pending() {
    let e = env("t8-m1-other");
    let fake = FakeTasksBackend::new();
    fake.add(mine(r"\Gone"));
    fake.add(mine(r"\Flip"));
    let svc = TasksService::new(fake.clone(), e.home.tasks_vault_dir());
    let conn = e.db.conn();
    // ① 삭제 시간 초과 → 결국 Windows 가 거부(작업 그대로) → not_applied(Ok 로 단정하지 않음)
    let v = svc.list(conn, NOW).unwrap();
    fake.set_times_out(r"\Gone");
    let out = svc.action(conn, &id_of(&v, r"\Gone"), TaskAction::Delete, &v.preview_token, NOW + 1).unwrap();
    assert_eq!(out.result, Some(ChangeResult::Pending));
    fake.finish_late(false);
    let rep = svc.recover_pending(conn, NOW + 2).unwrap();
    assert_eq!((rep.ok, rep.not_applied), (0, 1), "{rep:?}");
    assert_eq!(result_state(conn, out.change_id.unwrap()), ("not_applied".to_owned(), "not_applied".to_owned()));
    // ② 끄기 시간 초과 → pending → 늦게 꺼짐 → ok
    let v = svc.list(conn, NOW + 3).unwrap();
    fake.set_times_out(r"\Flip");
    let out = svc.action(conn, &id_of(&v, r"\Flip"), TaskAction::Disable, &v.preview_token, NOW + 4).unwrap();
    assert_eq!((out.result, out.state), (Some(ChangeResult::Pending), Some(ChangeState::Pending)), "{out:?}");
    fake.finish_late(true);
    assert_eq!(svc.recover_pending(conn, NOW + 5).unwrap().ok, 1);
    assert_eq!(result_state(conn, out.change_id.unwrap()), ("ok".to_owned(), "applied".to_owned()));
    // ③ 되돌리기 등록 시간 초과 → pending(원래 행은 아직 revert_failed 아님) → 늦게 등록됨 → 되돌림 확정
    let v = svc.list(conn, NOW + 6).unwrap();
    let del = svc.action(conn, &id_of(&v, r"\Flip"), TaskAction::Delete, &v.preview_token, NOW + 7).unwrap();
    let change = del.change_id.unwrap();
    assert_eq!(del.result, Some(ChangeResult::Ok));
    let PreviewResult::Ready(p) = svc.revert_preview(conn, change, NOW + 8).unwrap() else { panic!() };
    fake.set_times_out(r"\Flip");
    let back = svc.revert(conn, change, Some(&p.preview_token), NOW + 9).unwrap();
    assert_eq!((back.result, back.state), (Some(ChangeResult::Pending), Some(ChangeState::Pending)), "{back:?}");
    assert_eq!(result_state(conn, change).1, "applied", "원래 행을 revert_failed 로 단정하지 않는다");
    fake.finish_late(true);
    assert_eq!(svc.recover_pending(conn, NOW + 10).unwrap().ok, 1);
    assert_eq!(result_state(conn, back.change_id.unwrap()), ("ok".to_owned(), "reverted".to_owned()));
    assert_eq!(result_state(conn, change).1, "reverted");
}

// ---------------------------------------------------------------- R12I-M2 삭제 전 되돌리기 가능성 사전 검사

#[test]
fn m2_delete_is_refused_when_the_saved_xml_could_not_be_registered_again() {
    let e = env("t8-m2");
    let fake = FakeTasksBackend::new();
    for p in [r"\NoUri", r"\Upn", r"\BecomesProtected", r"\Drift", r"\OtherUri", r"\Fine"] {
        fake.add(mine(p));
    }
    let xml = |path: &str, f: fn(&mut TaskDef)| {
        let mut d = my_def(path, TOOL, "--quiet");
        f(&mut d);
        fake.set_xml_def(path, d);
    };
    xml(r"\NoUri", |d| d.uri.clear());
    xml(r"\Upn", |d| d.principal.user_id = "tester@pc1.example".into());
    xml(r"\BecomesProtected", |d| {
        d.actions = vec![Action::Exec { path: r"C:\Users\tester\AppData\Roaming\npm\claude.cmd".into(), arguments: String::new(), working_dir: String::new() }]
    });
    xml(r"\Drift", |d| d.description = "열거와 다른 정의".into());
    xml(r"\OtherUri", |d| d.uri = r"\Elsewhere".into());
    let svc = TasksService::new(fake.clone(), e.home.tasks_vault_dir());
    let v = svc.list(e.db.conn(), NOW).unwrap();
    for p in [r"\NoUri", r"\Upn", r"\BecomesProtected", r"\Drift", r"\OtherUri"] {
        // 목록 때는 열거 정의만 보므로 [삭제] 가 있다 — 지우기 직전 보관할 XML 의 Windows 해석이 걸러야 한다
        assert!(v.tasks.iter().any(|(_, en)| en.task.path == p && en.verdict.delete_allowed()), "{p}");
        let err = svc.action(e.db.conn(), &id_of(&v, p), TaskAction::Delete, &v.preview_token, NOW + 1).unwrap_err();
        assert_eq!((err.code, err.message_ko.as_str()), (ErrorCode::InvalidRequest, DELETE_BLOCKED), "{p}");
        assert!(fake.exists(p), "{p}: 지우지 않았다");
    }
    // 고치기 전: 다섯 작업이 모두 지워지고 지운 뒤에야 되돌리기가 vault_mismatch/vault_principal 로 막혔다
    assert!(fake.changes().is_empty(), "삭제 호출 0: {:?}", fake.changes());
    assert_eq!((rows(e.db.conn()), vault_files(&e)), (0, 0), "기록 0·보관 0");
    // 대조: 보관할 XML 이 열거 정의와 같은 작업은 지워지고 되돌릴 수 있다
    let out = svc.action(e.db.conn(), &id_of(&v, r"\Fine"), TaskAction::Delete, &v.preview_token, NOW + 2).unwrap();
    assert_eq!(out.result, Some(ChangeResult::Ok), "{out:?}");
    assert!(matches!(svc.revert_preview(e.db.conn(), out.change_id.unwrap(), NOW + 3).unwrap(), PreviewResult::Ready(_)));
}

// ---------------------------------------------------------------- R12I-M3 보호 후보 확장

fn verdict_of(line: &str) -> StaticVerdict {
    judge_static_with(&command_line_candidates(line).expect("나눌 수 있는 줄"), None)
}

fn name(c: NameCategory) -> StaticVerdict {
    StaticVerdict::Protected(StaticReason::BuiltinName(c))
}

#[test]
fn m3_script_launchers_runners_and_npm_claude_code_are_protected() {
    // npm 전역 설치 Claude Code 의 실제 두 형태(고치기 전: 첫째는 Cleared — 후보가 `…claude.cmd` 하나, ⓐ 이름 아님)
    assert_eq!(verdict_of(r"C:\Users\u\AppData\Roaming\npm\claude.cmd"), name(NameCategory::ClaudeCode));
    assert_eq!(verdict_of(r#""C:\Users\u\AppData\Roaming\npm\claude.cmd" --resume"#), name(NameCategory::ClaudeCode));
    assert_eq!(
        verdict_of(r#""C:\Program Files\nodejs\node.exe" "C:\Users\u\AppData\Roaming\npm\node_modules\@anthropic-ai\claude-code\cli.js""#),
        name(NameCategory::Node)
    );
    // 확장자 없는 첫 토큰도 줄기 → claude.exe
    assert_eq!(verdict_of("claude --continue"), name(NameCategory::ClaudeCode));
    // 줄기 대조: .bat .ps1 .vbs .js .wsf .lnk .msc .cpl .scr .com
    for (line, cat) in [
        (r"C:\x\zoom.bat", NameCategory::VideoMeeting),
        (r"C:\x\obs64.ps1", NameCategory::Recording),
        (r"C:\x\claude.vbs", NameCategory::ClaudeCode),
        (r"C:\x\node.js", NameCategory::Node),
        (r"C:\x\pwsh.wsf", NameCategory::TerminalShell),
        (r"C:\x\Zoom.lnk", NameCategory::VideoMeeting),
        (r"C:\x\obs64.msc", NameCategory::Recording),
        (r"C:\x\zoom.cpl", NameCategory::VideoMeeting),
        (r"C:\x\zoom.scr", NameCategory::VideoMeeting),
        (r"C:\x\claude.com", NameCategory::ClaudeCode),
    ] {
        assert_eq!(verdict_of(line), name(cat), "{line}");
    }
    // 배치 파일은 cmd.exe 가 돈다 — 이름과 관계없이 터미널·셸(M-5 '셸 실행기도 잠금', 검토서의 start-zoom.bat)
    assert_eq!(verdict_of(r"C:\x\start-zoom.bat"), name(NameCategory::TerminalShell));
    assert_eq!(verdict_of(r"C:\x\backup.cmd /quiet"), name(NameCategory::TerminalShell));
    // 인자 속 스크립트·실행기 인자
    assert_eq!(verdict_of(r"C:\Windows\System32\wscript.exe //B C:\x\claude.vbs"), name(NameCategory::ClaudeCode));
    assert_eq!(verdict_of(r"rundll32.exe C:\x\zoom.dll,Start"), name(NameCategory::VideoMeeting));
    assert_eq!(verdict_of(r#"mshta "C:\x\obs64.hta""#), name(NameCategory::Recording));
    assert_eq!(verdict_of(r"cscript C:\x\job.wsf claude"), name(NameCategory::ClaudeCode), "실행기 인자 줄기");
    assert_eq!(
        judge_static_with(&shortcut_candidates(r"C:\Windows\System32\rundll32.exe", r"C:\x\obs64.dll,Run").unwrap(), None),
        name(NameCategory::Recording)
    );
    // pcdeck 자신의 바로 가기·스크립트
    assert_eq!(verdict_of(r"C:\x\pcdeck.lnk"), StaticVerdict::Protected(StaticReason::SelfProgram));
    // 대조: 보통 프로그램·보통 스크립트 인자는 그대로
    assert_eq!(verdict_of(r#""C:\Program Files\Vendor\tray.exe" /min"#), StaticVerdict::Cleared);
    assert_eq!(verdict_of(r#""C:\Program Files\Vendor\tray.exe" C:\x\notes.vbs"#), StaticVerdict::Cleared);
}

#[test]
fn m3_short_names_are_expanded_and_unexpandable_ones_are_protected() {
    let short = r"C:\PROGRA~1\WINDOW~1\WINDOW~1.EXE";
    let c = command_line_candidates(short).unwrap();
    // 펼칠 수단 없음 = 보호(고치기 전: Cleared)
    assert_eq!(judge_static_with(&c, None), StaticVerdict::Protected(StaticReason::JudgementFailed));
    let to_terminal = |p: &str| (p.eq_ignore_ascii_case(r"C:\PROGRA~1\WINDOW~1\WINDOW~1.EXE")).then(|| r"C:\Program Files\WindowsApps\WindowsTerminal.exe".to_owned());
    assert_eq!(judge_static_resolving(&c, None, &to_terminal), name(NameCategory::TerminalShell));
    let to_tray = |_: &str| Some(r"C:\Program Files\Vendor\tray.exe".to_owned());
    assert_eq!(judge_static_resolving(&c, None, &to_tray), StaticVerdict::Cleared);
    // 짧은 이름이 아닌 `~` (뒤에 숫자 없음)는 펼치지 않는다
    assert_eq!(judge_static_resolving(&s(&[r"C:\x\~tray.exe"]), None, &|_| panic!("묻지 않는다")), StaticVerdict::Cleared);
}

#[test]
fn m3_startup_entries_follow_shortcut_chains_and_expand_short_names_on_fixed_drives_only() {
    const FOLDER: &str = r"C:\Users\tester\AppData\Roaming\Microsoft\Windows\Start Menu\Programs\Startup";
    let db = common::open_test_db("t8-m3-startup");
    let fake = FakeStartupBackend::new();
    fake.set_env("APPDATA", r"C:\Users\tester\AppData\Roaming");
    fake.put_file(r"C:\Program Files\Vendor\tray.exe", Some("Vendor"));
    let lnk = |t: &str| Some(Shortcut { raw_target: t.to_owned(), arguments: String::new(), arguments_truncated: false });
    fake.add_run(Location::HkcuRun, "ClaudeCmd", sz(r"%APPDATA%\npm\claude.cmd"));
    fake.add_run(Location::HkcuRun, "ClaudeNode", sz(r#""C:\Program Files\nodejs\node.exe" "%APPDATA%\npm\node_modules\@anthropic-ai\claude-code\cli.js""#));
    fake.add_run(Location::HkcuRun, "Tray", sz(r#""C:\Program Files\Vendor\tray.exe" /min"#));
    fake.set_folder(Location::UserFolder, FOLDER, &["claude.cmd", "Chain.lnk", "Deep.lnk", "Short.lnk", "ShortUnknown.lnk", "Remote.lnk", "Tray.lnk"]);
    fake.put_shortcut(&format!(r"{FOLDER}\Chain.lnk"), lnk(r"C:\x\helper.lnk"));
    fake.put_shortcut(r"C:\x\helper.lnk", lnk(r"C:\Program Files\Zoom\bin\Zoom.exe"));
    fake.put_shortcut(&format!(r"{FOLDER}\Deep.lnk"), lnk(r"C:\x\a.lnk"));
    fake.put_shortcut(r"C:\x\a.lnk", lnk(r"C:\x\b.lnk"));
    fake.put_shortcut(r"C:\x\b.lnk", lnk(r"C:\Program Files\Vendor\tray.exe"));
    fake.put_shortcut(&format!(r"{FOLDER}\Short.lnk"), lnk(r"C:\PROGRA~1\WINDOW~1\WINDOW~1.EXE"));
    fake.put_long_path(r"C:\PROGRA~1\WINDOW~1\WINDOW~1.EXE", r"C:\Program Files\WindowsApps\WindowsTerminal.exe");
    fake.put_shortcut(&format!(r"{FOLDER}\ShortUnknown.lnk"), lnk(r"C:\PROGRA~2\TOOLS~1\X~1.EXE"));
    fake.put_shortcut(&format!(r"{FOLDER}\Remote.lnk"), lnk(r"\\host\share\next.lnk"));
    fake.put_shortcut(&format!(r"{FOLDER}\Tray.lnk"), lnk(r"C:\Program Files\Vendor\tray.exe"));
    fake.set_drive('E', DriveKind::Removable);
    let svc = StartupService::new(fake.clone());
    let v = svc.list(NOW).unwrap();
    let find = |loc: Location, n: &str| v.items.iter().find(|(_, e)| e.location == loc && e.value_name == n).unwrap_or_else(|| panic!("{n} 없음"));
    for (loc, n, code) in [
        (Location::HkcuRun, "ClaudeCmd", "protected_claude_code"),
        (Location::HkcuRun, "ClaudeNode", "protected_node"),
        (Location::UserFolder, "claude.cmd", "protected_claude_code"),
        (Location::UserFolder, "Chain.lnk", "protected_video_meeting"),
        (Location::UserFolder, "Deep.lnk", "protected_judgement_failed"),
        (Location::UserFolder, "Short.lnk", "protected_terminal_shell"),
        (Location::UserFolder, "ShortUnknown.lnk", "protected_judgement_failed"),
        (Location::UserFolder, "Remote.lnk", "protected_judgement_failed"),
    ] {
        let (id, e) = find(loc, n);
        assert_eq!(e.verdict.reason().map(|r| r.code()), Some(code), "{n}");
        assert!(!e.switchable(), "{n}");
        assert_eq!(svc.set(db.conn(), id, false, &v.preview_token, NOW + 1).unwrap_err().code, ErrorCode::ProtectedTarget, "{n}");
    }
    for n in ["Tray"] {
        assert!(find(Location::HkcuRun, n).1.switchable(), "대조 {n}");
    }
    assert!(find(Location::UserFolder, "Tray.lnk").1.switchable(), "대조 Tray.lnk");
    assert!(fake.writes().is_empty(), "보호 대상 쓰기 0");
    // 네트워크 경로는 바로 가기를 읽지도·짧은 이름을 묻지도 않는다(M-9)
    assert!(!fake.opened().iter().any(|p| p.starts_with(r"\\")), "{:?}", fake.opened());
    // 3단계째(b.lnk)는 읽지 않는다
    assert!(!fake.opened().iter().any(|p| p.eq_ignore_ascii_case(r"C:\x\b.lnk")), "{:?}", fake.opened());
}

#[test]
fn m3_task_exec_paths_with_scripts_and_short_names_are_locked() {
    let e = env("t8-m3-tasks");
    let fake = FakeTasksBackend::new();
    let exec = |p: &str| vec![Action::Exec { path: p.to_owned(), arguments: String::new(), working_dir: String::new() }];
    fake.add(with(r"\NpmClaude", |d| d.actions = exec(r"C:\Users\tester\AppData\Roaming\npm\claude.cmd")));
    fake.add(with(r"\ShortTerm", |d| d.actions = exec(r"C:\PROGRA~1\WINDOW~1\WINDOW~1.EXE")));
    fake.put_long_path(r"C:\PROGRA~1\WINDOW~1\WINDOW~1.EXE", r"C:\Program Files\WindowsApps\WindowsTerminal.exe");
    fake.add(with(r"\ShortUnknown", |d| d.actions = exec(r"C:\PROGRA~2\X~1.EXE")));
    fake.add(mine(r"\Plain"));
    let svc = TasksService::new(fake.clone(), e.home.tasks_vault_dir());
    let v = svc.list(e.db.conn(), NOW).unwrap();
    for (p, code) in [(r"\NpmClaude", "protected_claude_code"), (r"\ShortTerm", "protected_terminal_shell"), (r"\ShortUnknown", "protected_judgement_failed")] {
        let en = &v.tasks.iter().find(|(_, x)| x.task.path == p).unwrap().1;
        assert_eq!(en.verdict.locked().map(|r| r.code()), Some(code), "{p}");
        for a in TaskAction::ALL {
            assert_eq!(svc.action(e.db.conn(), &id_of(&v, p), a, &v.preview_token, NOW + 1).unwrap_err().code, ErrorCode::ProtectedTarget, "{p} {a:?}");
        }
    }
    assert!(v.tasks.iter().find(|(_, x)| x.task.path == r"\Plain").unwrap().1.verdict.actionable());
    assert!(fake.changes().is_empty() && rows(e.db.conn()) == 0);
}

// ---------------------------------------------------------------- R12I-L2 target_ref 마스킹

#[test]
fn l2_target_ref_masks_case_length_changing_names_and_the_device_name() {
    // 고치기 전: 소문자 길이가 바뀌는 글자가 섞이면 원문 그대로(fail-open)
    let r = target_ref("İ-Sync-ann", &s(&["ann"]));
    assert_eq!(r, "İ-Sync-*");
    assert_eq!(target_ref("İSTANBUL-ANN-backup", &s(&["Ann"])), "İSTANBUL-*-backup");
    // 찾은 자리가 원문 글자 경계와 어긋나면 전체를 가린다(fail-closed)
    assert_eq!(target_ref("Aİ-run", &s(&["ai"])), "*");
    // 기기 이름
    assert_eq!(target_ref("Backup-DESKTOP-CANARY9", &s(&["tester", "DESKTOP-CANARY9"])), "Backup-*");
    // 실제 뒷단의 가림 조각에 기기 이름(COMPUTERNAME)이 들어 있다 — 값은 출력하지 않는다(읽기만)
    use pcdeck_core::tools::startup::backend::StartupBackend;
    let terms = pcdeck_core::tools::startup::backend_win::WinStartupBackend.user_terms();
    if let Ok(c) = std::env::var("COMPUTERNAME")
        && c.chars().count() >= 2
    {
        assert!(terms.iter().any(|t| t.eq_ignore_ascii_case(&c)), "기기 이름이 가림 조각에 없음");
    }
}

#[test]
fn l2_device_name_canary_never_reaches_the_change_log() {
    let db = common::open_test_db("t8-l2-canary");
    let fake = FakeStartupBackend::new();
    fake.set_user_terms(&["tester", "DESKTOP-CANARY9"]);
    fake.put_file(r"C:\Program Files\Vendor\tray.exe", Some("Vendor"));
    fake.add_run(Location::HkcuRun, "Sync-DESKTOP-CANARY9-İtester", sz(r#""C:\Program Files\Vendor\tray.exe""#));
    let svc = StartupService::new(fake.clone());
    let v = svc.list(NOW).unwrap();
    let (id, _) = v.items.iter().find(|(_, e)| e.value_name.starts_with("Sync-")).unwrap();
    svc.set(db.conn(), id, false, &v.preview_token, NOW + 1).unwrap();
    let all: Vec<String> = db
        .conn()
        .prepare("SELECT coalesce(target_ref,'') || coalesce(before_json,'') || coalesce(after_json,'') || coalesce(verified_json,'') FROM setting_changes")
        .unwrap()
        .query_map([], |r| r.get(0))
        .unwrap()
        .map(Result::unwrap)
        .collect();
    assert!(!all.is_empty());
    for t in &all {
        assert!(!t.to_lowercase().contains("canary9") && !t.to_lowercase().contains("tester"), "{t}");
    }
}

// ---------------------------------------------------------------- R12I-L4 앱 제거 중 공용 잠금

#[test]
fn l4_a_long_app_removal_keeps_the_shared_lock_past_the_default_give_up() {
    use pcdeck_core::tools::apps::AppsService;
    use pcdeck_core::tools::apps::backend_fake::{FakeAppsBackend, store_package};
    let e = env("t8-l4");
    let lock = ToolsLock::new();
    // 낡음 기준을 아주 짧게 — 고치기 전에는 제거가 도는 중에 잠금이 넘겨졌다
    let limits = Limits { list: Duration::from_secs(10), action: Duration::from_secs(30), give_up: Duration::from_millis(100) };
    let apps_fake = FakeAppsBackend::new();
    apps_fake.add(store_package("Vendor.Calc", "Calculator"));
    let apps = Arc::new(AppsService::with_lock(apps_fake.clone(), limits, lock.clone()));
    let tasks_fake = FakeTasksBackend::new();
    tasks_fake.add(mine(r"\Mine"));
    let tasks = TasksService::with_lock(tasks_fake.clone(), e.home.tasks_vault_dir(), limits, lock.clone());
    let av = apps.list(e.db.conn(), NOW).unwrap();
    let app_id = av.apps[0].0.clone();
    let risk = apps.confirm_risk(std::slice::from_ref(&app_id), &av.preview_token, NOW).unwrap();
    let tv = tasks.list(e.db.conn(), NOW).unwrap();
    apps_fake.set_remove_delay(Duration::from_millis(700));
    let db2 = Database::open(&e.home, "0.1.0-test", 1_000).unwrap();
    let (a2, tok) = (Arc::clone(&apps), av.preview_token.clone());
    let worker = std::thread::spawn(move || a2.remove(db2.conn(), &[app_id], &tok, Some(&risk), NOW + 1));
    wait_until("앱 제거 시작", Duration::from_secs(5), || !apps_fake.removals().is_empty());
    std::thread::sleep(Duration::from_millis(300));
    assert!(lock.is_busy(), "제거가 도는 동안 잠금은 살아 있다");
    let err = tasks.action(e.db.conn(), &tv.tasks[0].0, TaskAction::Disable, &tv.preview_token, NOW + 2).unwrap_err();
    assert_eq!(err.code, ErrorCode::Busy);
    assert!(worker.join().unwrap().is_ok());
    assert!(tasks_fake.changes().is_empty(), "BUSY 로 거부된 변경은 호출 0");
    assert!(!lock.is_busy(), "제거가 끝나면 풀린다");
}

// ---------------------------------------------------------------- R12I-L5 *.confirm_risk 는 대시보드 전용

#[test]
fn l5_every_confirm_risk_command_is_dashboard_only() {
    for text in [
        r#"{"v":1,"id":1,"cmd":"storage.confirm_risk","args":{"token":"t"}}"#,
        r#"{"v":1,"id":2,"cmd":"winset.confirm_risk","args":{"preview_token":"t","keys":["a"]}}"#,
        r#"{"v":1,"id":3,"cmd":"Storage.Confirm_Risk","args":{}}"#,
        r#"{"v":1,"id":4,"cmd":"future.thing.confirm_risk","args":{}}"#,
    ] {
        // 고치기 전: storage.confirm_risk 는 Ok(막대·패널 쪽에서 통과)
        assert_eq!(tools::check_text(Bridge::BarPanel, text).unwrap_err().error.code, ErrorCode::LocalRefused, "{text}");
        assert!(tools::check_text(Bridge::Dashboard, text).is_ok(), "{text}");
    }
    for text in [r#"{"v":1,"id":5,"cmd":"storage.status","args":{}}"#, r#"{"v":1,"id":6,"cmd":"confirm_risk","args":{}}"#] {
        assert!(tools::check_text(Bridge::BarPanel, text).is_ok(), "{text}");
    }
}
