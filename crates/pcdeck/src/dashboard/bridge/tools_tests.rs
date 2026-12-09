//! 다리의 도구 명령 (R12-T4 — `tools.pcinfo.get`·`tools.pcinfo.reveal_serial`) — `tools.` 를 다른 묶음·막대·패널 해석기보다 먼저 가르는 순서,
//! 발표 모드 읽기(화면 스레드, 작업에 실림), 모르는 `tools.*`·인자 거부, 값이 응답에만 있음. 이 PC 를 읽기만 하는 시험이 하나 있다
//! (실제 조회기 — 일련번호 원문은 출력·단정하지 않는다).

use super::*;
use pcdeck_core::json::{self, Value};

/// R1 명령·모드 엔진을 부르면 안 되는 호스트 + 발표 모드 값.
struct Present(Option<bool>);

impl Host for Present {
    fn mode_engine(&mut self) -> Result<Arc<Engine>, CoreError> {
        panic!("도구 시험은 모드 엔진을 부르지 않는다")
    }
    fn overview(&mut self) -> Result<Overview, CoreError> {
        panic!("도구 시험은 R1 명령을 부르지 않는다")
    }
    fn processes_top(&mut self, _: usize) -> Result<Payload, CoreError> {
        panic!("도구 시험은 R1 명령을 부르지 않는다")
    }
    fn config_get(&mut self, _: Option<&[String]>) -> Result<Vec<SettingEntry>, CoreError> {
        panic!("도구 시험은 R1 명령을 부르지 않는다")
    }
    fn config_set(&mut self, _: &str, _: &str) -> Result<SettingEntry, CoreError> {
        panic!("도구 시험은 R1 명령을 부르지 않는다")
    }
    fn diagnostics(&mut self) -> Result<Payload, CoreError> {
        panic!("도구 시험은 R1 명령을 부르지 않는다")
    }
    fn safemode_clear(&mut self) -> Result<bool, CoreError> {
        panic!("도구 시험은 R1 명령을 부르지 않는다")
    }
    fn subscribe_overview(&mut self) {
        panic!("도구 시험은 R1 명령을 부르지 않는다")
    }
    fn presentation_active(&mut self) -> bool {
        // `None` = 이 메서드를 재정의하지 않은 호스트(기본 = 가리는 쪽)와 같은 값
        self.0.unwrap_or(true)
    }
}

/// 재정의하지 않은 호스트 — 기본 구현(참)을 그대로 쓴다.
struct DefaultHost;

impl Host for DefaultHost {
    fn mode_engine(&mut self) -> Result<Arc<Engine>, CoreError> {
        panic!("도구 시험은 모드 엔진을 부르지 않는다")
    }
    fn overview(&mut self) -> Result<Overview, CoreError> {
        panic!("도구 시험은 R1 명령을 부르지 않는다")
    }
    fn processes_top(&mut self, _: usize) -> Result<Payload, CoreError> {
        panic!("도구 시험은 R1 명령을 부르지 않는다")
    }
    fn config_get(&mut self, _: Option<&[String]>) -> Result<Vec<SettingEntry>, CoreError> {
        panic!("도구 시험은 R1 명령을 부르지 않는다")
    }
    fn config_set(&mut self, _: &str, _: &str) -> Result<SettingEntry, CoreError> {
        panic!("도구 시험은 R1 명령을 부르지 않는다")
    }
    fn diagnostics(&mut self) -> Result<Payload, CoreError> {
        panic!("도구 시험은 R1 명령을 부르지 않는다")
    }
    fn safemode_clear(&mut self) -> Result<bool, CoreError> {
        panic!("도구 시험은 R1 명령을 부르지 않는다")
    }
    fn subscribe_overview(&mut self) {
        panic!("도구 시험은 R1 명령을 부르지 않는다")
    }
}

fn text(id: i64, cmd: &str, args: &str) -> String {
    if args.is_empty() {
        format!(r#"{{"v":1,"id":{id},"cmd":"{cmd}"}}"#)
    } else {
        format!(r#"{{"v":1,"id":{id},"cmd":"{cmd}","args":{args}}}"#)
    }
}

fn parsed(out: &str) -> Value {
    json::parse(out).unwrap_or_else(|e| panic!("JSON 아님: {out} ({e:?})"))
}

fn code_of(out: &str) -> String {
    parsed(out).get("error").and_then(|e| e.get("code")).and_then(Value::as_str).unwrap_or("").to_owned()
}

/// 도구 명령은 작업 스레드로 간다(`Routed::Mode`) — 막대·화면 스레드에서 조회하지 않는다. 발표 모드 값은 라우팅 때(화면 스레드) 읽혀 작업에 실린다.
#[test]
fn tools_commands_go_to_the_worker_with_the_presentation_value_read_on_the_screen_thread() {
    for (name, id) in [("tools.pcinfo.get", 11), ("tools.pcinfo.reveal_serial", 12)] {
        for shown in [false, true] {
            match route(&text(id, name, ""), &mut Present(Some(shown))) {
                Routed::Mode(job) => {
                    assert_eq!((job.id(), job.command_name()), (id, name));
                    match job.command {
                        JobCommand::Tools(_, presentation) => assert_eq!(presentation, shown, "{name}"),
                        _ => panic!("{name}: 도구 작업이 아니다"),
                    }
                }
                _ => panic!("{name}: 작업 스레드로 가야 한다"),
            }
        }
        // 호스트가 재정의하지 않으면 가리는 쪽(참)
        let Routed::Mode(job) = route(&text(id, name, ""), &mut DefaultHost) else { panic!("{name}") };
        assert!(matches!(job.command, JobCommand::Tools(_, true)), "{name}: 기본은 발표 모드로 본다");
    }
}

#[test]
fn unknown_tools_commands_and_arguments_are_rejected_in_the_bridge() {
    // R12-T1b: `tools.startup.list` 는 이제 시작 프로그램 해석기가 받는다(아래 시험) — 시작 프로그램 묶음의 모르는 이름(삭제 명령은 없다, F-31.3)으로 바꿈
    for cmd in ["tools.anything", "tools.startup.delete", "TOOLS.STARTUP.LIST", "tools.pcinfo", "Tools.pcinfo.get", "tools."] {
        let Routed::Reply(out) = route(&text(1, cmd, ""), &mut DefaultHost) else { panic!("{cmd}: 작업이 되면 안 된다") };
        assert_eq!(code_of(&out), "UNSUPPORTED_TYPE", "{cmd}");
    }
    let Routed::Reply(out) = route(&text(2, "tools.pcinfo.get", r#"{"all":true}"#), &mut DefaultHost) else { panic!("인자 거부") };
    assert_eq!(code_of(&out), "INVALID_REQUEST");
    assert_eq!(parsed(&out).get("id").and_then(Value::as_i64), Some(2));
}

/// 실제 조회기로 한 바퀴(이 PC 읽기만): 발표 모드면 기기 이름 `●●●`·일련번호 거절, 아니면 이름이 보이고 일련번호는 가려져 있다.
#[test]
fn get_and_reveal_through_the_bridge_on_this_pc() {
    let shown = parsed(&handle(&text(21, "tools.pcinfo.get", ""), &mut Present(Some(false))));
    let ok = shown.get("ok").unwrap_or_else(|| panic!("{shown:?}"));
    for name in ["cpu", "memory_bytes", "gpus", "drives", "os", "device_name", "serial_masked"] {
        assert!(ok.get(name).is_some(), "{name}");
    }
    assert!(ok.get("device_name").and_then(Value::as_str).is_some_and(|s| !s.is_empty() && s != "●●●"));

    let hidden = parsed(&handle(&text(22, "tools.pcinfo.get", ""), &mut Present(Some(true))));
    assert_eq!(hidden.get("ok").unwrap().get("device_name").and_then(Value::as_str), Some("●●●"));

    let refused = handle(&text(23, "tools.pcinfo.reveal_serial", ""), &mut Present(Some(true)));
    assert_eq!(code_of(&refused), "LOCAL_REFUSED");
    assert_eq!(parsed(&refused).get("error").unwrap().get("message_ko").and_then(Value::as_str), Some("발표 모드에서는 보이지 않습니다"));

    let revealed = parsed(&handle(&text(24, "tools.pcinfo.reveal_serial", ""), &mut Present(Some(false))));
    assert!(revealed.get("ok").is_some_and(|o| o.get("serial").is_some()), "{revealed:?}");
}

// ---------------------------------------------------------------- 시작 프로그램 (R12-T1b — `tools.startup.*`)

use crate::dashboard::startup_job::{self, AppStartupBackend};
use pcdeck_core::home::{DataHome, ENV_HOME, MapEnv, ProtectedRoots, RunMode};
use pcdeck_core::tools::startup::backend_fake::{FakeStartupBackend, sz};
use pcdeck_core::tools::startup::model::{ApprovedSlot, Location};

const TRAY: &str = r"C:\Program Files\Vendor\tray.exe";

fn startup_home(name: &str) -> DataHome {
    let root = crate::test_dir::fresh_path("pcdeck-bin-unit-startup", name);
    crate::test_dir::own(&root);
    std::fs::create_dir_all(&root).unwrap();
    DataHome::resolve(
        RunMode::Test,
        &MapEnv::default().with(ENV_HOME, root.as_os_str()),
        ProtectedRoots { production: std::env::temp_dir().join("pcdeck-bin-unit-fake-prod"), others: Vec::new(), broad: Vec::new() },
    )
    .unwrap()
}

/// 가짜 뒷단 서비스를 자리에 넣는다. 돌려주는 가짜는 같은 메모리 상태를 나눠 쓴다(실제 레지스트리·시작 폴더 0 — RG5).
fn install_startup(name: &str) -> FakeStartupBackend {
    let fake = FakeStartupBackend::new();
    fake.put_file(TRAY, Some("Vendor Inc."));
    fake.add_run(Location::HkcuRun, "Tray", sz(&format!(r#""{TRAY}""#)));
    startup_job::install_for_test(Some(AppStartupBackend::Fake(fake.clone())), &startup_home(name));
    fake
}

fn ask(cmd: &str, args: &str) -> Value {
    parsed(&handle(&text(31, cmd, args), &mut DefaultHost))
}

/// 다리 순서: `tools.startup.*` 는 이 PC 정보 해석기보다 먼저 시작 프로그램 해석기로 — 서비스가 없으면 LOCAL_REFUSED, 있으면 작업 스레드 길.
#[test]
fn startup_commands_route_before_pcinfo_to_the_worker_or_refuse_without_service() {
    let _g = startup_job::test_lock();
    startup_job::install_for_test(None, &startup_home("none"));
    let all = [
        ("tools.startup.list", ""),
        ("tools.startup.set", r#"{"entry_id":"a","enabled":false,"preview_token":"t"}"#),
        ("tools.startup.open_location", r#"{"entry_id":"a"}"#),
        ("tools.startup.revert", r#"{"change_id":3}"#),
    ];
    for (cmd, args) in all {
        let Routed::Reply(out) = route(&text(5, cmd, args), &mut DefaultHost) else { panic!("{cmd}: 서비스 없음은 바로 답한다") };
        assert_eq!(code_of(&out), "LOCAL_REFUSED", "{cmd}");
    }
    // 해석 오류는 서비스 유무와 무관(인자 검사가 먼저)
    let Routed::Reply(out) = route(&text(6, "tools.startup.revert", r#"{"change_id":"3"}"#), &mut DefaultHost) else { panic!() };
    assert_eq!(code_of(&out), "INVALID_REQUEST");
    let _fake = install_startup("route");
    for (cmd, args) in all {
        match route(&text(7, cmd, args), &mut DefaultHost) {
            Routed::Mode(job) => {
                assert_eq!((job.id(), job.command_name()), (7, cmd));
                assert!(matches!(job.command, JobCommand::Startup(..)), "{cmd}: 시작 프로그램 작업");
            }
            _ => panic!("{cmd}: 작업 스레드 길이어야 한다"),
        }
    }
    startup_job::install_for_test(None, &startup_home("route-end"));
}

/// 가짜 뒷단 위의 한 바퀴(목록 → 끄기 → 되돌리기 → 같은 행 다시 → 거부). 쓴 곳은 메모리 가짜뿐.
#[test]
fn startup_flow_through_the_bridge_touches_only_the_fake_backend() {
    let _g = startup_job::test_lock();
    let fake = install_startup("flow");
    let listed = ask("tools.startup.list", "");
    let ok = listed.get("ok").unwrap_or_else(|| panic!("{listed:?}"));
    let token = ok.get("preview_token").and_then(Value::as_str).unwrap().to_owned();
    let entry = &ok.get("entries").and_then(Value::as_array).unwrap()[0];
    let id = entry.get("entry_id").and_then(Value::as_str).unwrap().to_owned();
    assert_eq!(entry.get("name").and_then(Value::as_str), Some("Tray"));

    let off = ask("tools.startup.set", &format!(r#"{{"entry_id":"{id}","enabled":false,"preview_token":"{token}"}}"#));
    let off = off.get("ok").unwrap_or_else(|| panic!("{off:?}"));
    assert_eq!(off.get("result").and_then(Value::as_str), Some("ok"));
    assert_eq!(fake.approved(ApprovedSlot::HkcuRun, "Tray").unwrap().data[0], 3, "쓴 곳은 가짜 뒷단(메모리)");
    let change_id = off.get("change_id").and_then(Value::as_i64).unwrap();

    let back = ask("tools.startup.revert", &format!(r#"{{"change_id":{change_id}}}"#));
    let back = back.get("ok").unwrap_or_else(|| panic!("{back:?}"));
    assert_eq!(back.get("result").and_then(Value::as_str), Some("ok"));
    assert_eq!(back.get("original_state").and_then(Value::as_str), Some("reverted"));
    assert_eq!(fake.approved(ApprovedSlot::HkcuRun, "Tray").unwrap().data[0], 2);
    let again = ask("tools.startup.revert", &format!(r#"{{"change_id":{change_id}}}"#));
    assert_eq!(again.get("error").and_then(|e| e.get("code")).and_then(Value::as_str), Some("INVALID_REQUEST"));
    assert_eq!(fake.writes().len(), 2, "끄기 1 + 되돌리기 1");
    startup_job::install_for_test(None, &startup_home("flow-end"));
}

// ---------------------------------------------------------------- 기본 앱 (R12-T3 — `tools.apps.*`)

use crate::dashboard::apps_job::{self, AppAppsBackend};
use pcdeck_core::tools::apps::backend_fake::{FakeAppsBackend, store_package};

/// 가짜 뒷단 서비스를 자리에 넣는다(실제 패키지·프로세스·Store 0 — RG5).
fn install_apps(name: &str) -> FakeAppsBackend {
    let fake = FakeAppsBackend::new();
    fake.add(store_package("Vendor.Calc", "Calculator"));
    apps_job::install_for_test(Some(AppAppsBackend::Fake(fake.clone())), &startup_home(name));
    fake
}

/// 다리 순서: `tools.apps.*` 는 이 PC 정보 해석기보다 먼저 기본 앱 해석기로 — 서비스가 없으면 LOCAL_REFUSED, 있으면 작업 스레드 길.
#[test]
fn apps_commands_route_before_pcinfo_to_the_worker_or_refuse_without_service() {
    let _g = apps_job::test_lock();
    apps_job::install_for_test(None, &startup_home("apps-none"));
    let all = [
        ("tools.apps.list", ""),
        ("tools.apps.confirm_risk", r#"{"package_ids":["a"],"preview_token":"t"}"#),
        ("tools.apps.remove", r#"{"package_ids":["a"],"preview_token":"t"}"#),
        ("tools.apps.open_store", r#"{"package_id":"a"}"#),
    ];
    for (cmd, args) in all {
        let Routed::Reply(out) = route(&text(5, cmd, args), &mut DefaultHost) else { panic!("{cmd}: 서비스 없음은 바로 답한다") };
        assert_eq!(code_of(&out), "LOCAL_REFUSED", "{cmd}");
    }
    // 해석 오류(취소된 인자 all_users 포함)는 서비스 유무와 무관
    let Routed::Reply(out) = route(&text(6, "tools.apps.remove", r#"{"package_ids":["a"],"preview_token":"t","all_users":true}"#), &mut DefaultHost) else { panic!() };
    assert_eq!(code_of(&out), "INVALID_REQUEST");
    let Routed::Reply(out) = route(&text(6, "tools.apps.reinstall", ""), &mut DefaultHost) else { panic!() };
    assert_eq!(code_of(&out), "UNSUPPORTED_TYPE");
    let _fake = install_apps("apps-route");
    for (cmd, args) in all {
        match route(&text(7, cmd, args), &mut DefaultHost) {
            Routed::Mode(job) => {
                assert_eq!((job.id(), job.command_name()), (7, cmd));
                assert!(matches!(job.command, JobCommand::Apps(_)), "{cmd}: 기본 앱 작업");
            }
            _ => panic!("{cmd}: 작업 스레드 길이어야 한다"),
        }
    }
    apps_job::install_for_test(None, &startup_home("apps-route-end"));
}

/// 가짜 뒷단 위의 한 바퀴(목록 → 토큰 없이 거부 → 경고 창 토큰 → 제거 → Store 열기). 바뀐 곳은 메모리 가짜뿐.
#[test]
fn apps_flow_through_the_bridge_touches_only_the_fake_backend() {
    let _g = apps_job::test_lock();
    let fake = install_apps("apps-flow");
    let listed = ask("tools.apps.list", "");
    let ok = listed.get("ok").unwrap_or_else(|| panic!("{listed:?}"));
    let token = ok.get("preview_token").and_then(Value::as_str).unwrap().to_owned();
    let app = &ok.get("apps").and_then(Value::as_array).unwrap()[0];
    let id = app.get("package_id").and_then(Value::as_str).unwrap().to_owned();
    assert_eq!((app.get("name").and_then(Value::as_str), app.get("grade").and_then(Value::as_str)), (Some("Calculator"), Some("risk")));

    let refused = ask("tools.apps.remove", &format!(r#"{{"package_ids":["{id}"],"preview_token":"{token}"}}"#));
    assert_eq!(refused.get("error").and_then(|e| e.get("code")).and_then(Value::as_str), Some("RISK_NOT_CONFIRMED"));
    assert!(fake.removals().is_empty(), "경고 창 토큰 없이 제거 0");
    let risk = ask("tools.apps.confirm_risk", &format!(r#"{{"package_ids":["{id}"],"preview_token":"{token}"}}"#));
    let risk_token = risk.get("ok").and_then(|o| o.get("risk_token")).and_then(Value::as_str).unwrap_or_else(|| panic!("{risk:?}")).to_owned();
    let done = ask("tools.apps.remove", &format!(r#"{{"package_ids":["{id}"],"preview_token":"{token}","risk_token":"{risk_token}"}}"#));
    let item = &done.get("ok").and_then(|o| o.get("items")).and_then(Value::as_array).unwrap_or_else(|| panic!("{done:?}"))[0];
    assert_eq!((item.get("result").and_then(Value::as_str), item.get("state").and_then(Value::as_str)), (Some("ok"), Some("irreversible")));
    assert_eq!(fake.removals(), vec!["Vendor.Calc_1.2.3.0_x64__8wekyb3d8bbwe".to_owned()], "제거는 가짜 뒷단(메모리)에서만");
    let opened = ask("tools.apps.open_store", &format!(r#"{{"package_id":"{id}"}}"#));
    assert_eq!(opened.get("ok").and_then(|o| o.get("opened")).and_then(Value::as_bool), Some(true), "{opened:?}");
    assert_eq!(fake.launches(), ["ms-windows-store://pdp/?PFN=Vendor.Calc_8wekyb3d8bbwe"]);
    apps_job::install_for_test(None, &startup_home("apps-flow-end"));
}

// ---------------------------------------------------------------- 예약 작업 (R12-T2 — `tools.tasks.*`)

use crate::dashboard::tasks_job::{self, AppTasksBackend};
use pcdeck_core::tools::tasks::backend_fake::{FakeTasksBackend, my_def, task_of};

/// 가짜 뒷단 서비스를 자리에 넣는다(실제 작업 스케줄러 0 — RG5).
fn install_tasks(name: &str) -> FakeTasksBackend {
    let fake = FakeTasksBackend::new();
    fake.add(task_of(r"\Backup", Some(my_def(r"\Backup", r"C:\Tools\backup.exe", "--quiet"))));
    tasks_job::install_for_test(Some(AppTasksBackend::Fake(fake.clone())), &startup_home(name));
    fake
}

/// 다리 순서: `tools.tasks.*` 는 이 PC 정보 해석기보다 먼저 예약 작업 해석기로 — 서비스가 없으면 LOCAL_REFUSED, 있으면 작업 스레드 길.
#[test]
fn tasks_commands_route_before_pcinfo_to_the_worker_or_refuse_without_service() {
    let _g = tasks_job::test_lock();
    tasks_job::install_for_test(None, &startup_home("tasks-none"));
    let all = [
        ("tools.tasks.list", ""),
        ("tools.tasks.action", r#"{"task_id":"a","action":"run","preview_token":"t"}"#),
        ("tools.tasks.revert_preview", r#"{"change_id":3}"#),
        ("tools.tasks.revert", r#"{"change_id":3}"#),
    ];
    for (cmd, args) in all {
        let Routed::Reply(out) = route(&text(5, cmd, args), &mut DefaultHost) else { panic!("{cmd}: 서비스 없음은 바로 답한다") };
        assert_eq!(code_of(&out), "LOCAL_REFUSED", "{cmd}");
    }
    // 해석 오류(취소된 인자 elevated_read 포함)는 서비스 유무와 무관
    let Routed::Reply(out) = route(&text(6, "tools.tasks.list", r#"{"elevated_read":true}"#), &mut DefaultHost) else { panic!() };
    assert_eq!(code_of(&out), "INVALID_REQUEST");
    let Routed::Reply(out) = route(&text(6, "tools.tasks.create", ""), &mut DefaultHost) else { panic!() };
    assert_eq!(code_of(&out), "UNSUPPORTED_TYPE");
    let _fake = install_tasks("tasks-route");
    for (cmd, args) in all {
        match route(&text(7, cmd, args), &mut DefaultHost) {
            Routed::Mode(job) => {
                assert_eq!((job.id(), job.command_name()), (7, cmd));
                assert!(matches!(job.command, JobCommand::Tasks(_)), "{cmd}: 예약 작업 작업");
            }
            _ => panic!("{cmd}: 작업 스레드 길이어야 한다"),
        }
    }
    tasks_job::install_for_test(None, &startup_home("tasks-route-end"));
}

/// 가짜 뒷단 위의 한 바퀴(목록 → 끄기 → 되돌리기 → 삭제 → 미리보기 → 되돌리기). 바뀐 곳은 메모리 가짜와 시험 데이터 폴더뿐.
#[test]
fn tasks_flow_through_the_bridge_touches_only_the_fake_backend() {
    let _g = tasks_job::test_lock();
    let fake = install_tasks("tasks-flow");
    let listed = ask("tools.tasks.list", "");
    let ok = listed.get("ok").unwrap_or_else(|| panic!("{listed:?}"));
    let token = ok.get("preview_token").and_then(Value::as_str).unwrap().to_owned();
    let task = &ok.get("tasks").and_then(Value::as_array).unwrap()[0];
    let id = task.get("task_id").and_then(Value::as_str).unwrap().to_owned();
    assert_eq!((task.get("name").and_then(Value::as_str), task.get("mine").and_then(Value::as_bool)), (Some("Backup"), Some(true)));
    let off = ask("tools.tasks.action", &format!(r#"{{"task_id":"{id}","action":"disable","preview_token":"{token}"}}"#));
    let off = off.get("ok").unwrap_or_else(|| panic!("{off:?}"));
    assert_eq!(off.get("result").and_then(Value::as_str), Some("ok"));
    let change = off.get("change_id").and_then(Value::as_i64).unwrap();
    let back = ask("tools.tasks.revert", &format!(r#"{{"change_id":{change}}}"#));
    assert_eq!(back.get("ok").and_then(|o| o.get("original_state")).and_then(Value::as_str), Some("reverted"), "{back:?}");
    let del = ask("tools.tasks.action", &format!(r#"{{"task_id":"{id}","action":"delete","preview_token":"{token}"}}"#));
    let change = del.get("ok").and_then(|o| o.get("change_id")).and_then(Value::as_i64).unwrap_or_else(|| panic!("{del:?}"));
    assert!(!fake.exists(r"\Backup"));
    let pv = ask("tools.tasks.revert_preview", &format!(r#"{{"change_id":{change}}}"#));
    let preview = pv.get("ok").and_then(|o| o.get("preview")).unwrap_or_else(|| panic!("{pv:?}"));
    let ptoken = preview.get("preview_token").and_then(Value::as_str).unwrap().to_owned();
    assert_eq!(preview.get("actions").and_then(Value::as_array).unwrap()[0].get("path").and_then(Value::as_str), Some(r"C:\Tools\backup.exe"));
    let done = ask("tools.tasks.revert", &format!(r#"{{"change_id":{change},"preview_token":"{ptoken}"}}"#));
    assert_eq!(done.get("ok").and_then(|o| o.get("result")).and_then(Value::as_str), Some("ok"), "{done:?}");
    assert!(fake.exists(r"\Backup"));
    assert_eq!(fake.changes(), vec![r"enable \Backup false", r"enable \Backup true", r"delete \Backup", r"register \Backup"]);
    tasks_job::install_for_test(None, &startup_home("tasks-flow-end"));
}

// ---------------------------------------------------------------- 이 PC 정보 화면의 캡처 제외 (R12-T6 — `dashboard.capture_view`, M-7 ①)

use super::super::capture_view;

/// 창 속성 호출 대신 받은 값을 적어 두는 호스트.
struct CaptureHost {
    seen: Vec<bool>,
    answer: capture_view::CaptureView,
}

impl Host for CaptureHost {
    fn mode_engine(&mut self) -> Result<Arc<Engine>, CoreError> {
        panic!("캡처 시험은 모드 엔진을 부르지 않는다")
    }
    fn overview(&mut self) -> Result<Overview, CoreError> {
        panic!("캡처 시험은 R1 명령을 부르지 않는다")
    }
    fn processes_top(&mut self, _: usize) -> Result<Payload, CoreError> {
        panic!("캡처 시험은 R1 명령을 부르지 않는다")
    }
    fn config_get(&mut self, _: Option<&[String]>) -> Result<Vec<SettingEntry>, CoreError> {
        panic!("캡처 시험은 R1 명령을 부르지 않는다")
    }
    fn config_set(&mut self, _: &str, _: &str) -> Result<SettingEntry, CoreError> {
        panic!("캡처 시험은 R1 명령을 부르지 않는다")
    }
    fn diagnostics(&mut self) -> Result<Payload, CoreError> {
        panic!("캡처 시험은 R1 명령을 부르지 않는다")
    }
    fn safemode_clear(&mut self) -> Result<bool, CoreError> {
        panic!("캡처 시험은 R1 명령을 부르지 않는다")
    }
    fn subscribe_overview(&mut self) {
        panic!("캡처 시험은 R1 명령을 부르지 않는다")
    }
    fn capture_view(&mut self, sensitive: bool) -> capture_view::CaptureView {
        self.seen.push(sensitive);
        self.answer
    }
}

/// 화면 스레드에서 바로 답한다(작업 스레드 아님), 인자를 푼 뒤에만 호스트를 부른다, 기본 호스트는 "켜짐·제외 안 됨"(= 화면 경고).
#[test]
fn capture_view_is_answered_on_the_screen_thread_through_the_host() {
    let mut host = CaptureHost { seen: Vec::new(), answer: capture_view::CaptureView { wanted: true, excluded: true } };
    let Routed::Reply(out) = route(&text(41, "dashboard.capture_view", r#"{"sensitive":true}"#), &mut host) else { panic!("바로 답해야 한다") };
    let v = parsed(&out);
    let ok = v.get("ok").unwrap_or_else(|| panic!("{out}"));
    assert_eq!((ok.get("wanted"), ok.get("excluded")), (Some(&Value::Bool(true)), Some(&Value::Bool(true))));
    let Routed::Reply(_) = route(&text(42, "dashboard.capture_view", r#"{"sensitive":false}"#), &mut host) else { panic!() };
    assert_eq!(host.seen, vec![true, false]);
    for bad in [r#"{}"#, r#"{"sensitive":"yes"}"#, r#"{"sensitive":true,"hwnd":1}"#] {
        let Routed::Reply(out) = route(&text(43, "dashboard.capture_view", bad), &mut host) else { panic!() };
        assert_eq!(code_of(&out), "INVALID_REQUEST", "{bad}");
    }
    assert_eq!(host.seen.len(), 2, "인자 오류에는 창을 건드리지 않는다");
    let Routed::Reply(out) = route(&text(44, "dashboard.capture_view", r#"{"sensitive":true}"#), &mut DefaultHost) else { panic!() };
    let v = parsed(&out);
    assert_eq!(v.get("ok").and_then(|o| o.get("excluded")), Some(&Value::Bool(false)), "기본 호스트 = 제외 못 함(화면이 경고)");
}

// ---------------------------------------------------------------- 응답 모양 고정 (tests/r12/tools_payload_shapes.json — 화면 자기 시험이 대조)

use pcdeck_core::tools::pcinfo::{Probe, RawDrive, RawGpu, RawOs};
use std::path::PathBuf;

struct ShapeProbe;

impl Probe for ShapeProbe {
    fn cpu_name(&self) -> Option<String> {
        Some("Shape CPU".into())
    }
    fn logical_cores(&self) -> Option<u32> {
        Some(8)
    }
    fn memory_total_bytes(&self) -> Option<u64> {
        Some(16 << 30)
    }
    fn gpus(&self) -> Option<Vec<RawGpu>> {
        Some(vec![RawGpu { name: "Shape GPU".into(), vram_bytes: Some(4 << 30) }])
    }
    fn drives(&self) -> Option<Vec<RawDrive>> {
        Some(vec![RawDrive { letter: 'C', total_bytes: Some(1 << 40), free_bytes: Some(1 << 39), fs: Some("NTFS".into()) }])
    }
    fn os(&self) -> Option<RawOs> {
        Some(RawOs { product_name: Some("Windows 11 Pro".into()), display_version: Some("25H2".into()), build: Some(26200), ubr: Some(7) })
    }
    fn device_name(&self) -> Option<String> {
        Some("SHAPE-PC".into())
    }
    fn serial(&self) -> Option<String> {
        Some("SHAPE12345".into())
    }
}

fn tools_fixture_path() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("..").join("..").join("tests").join("r12").join("tools_payload_shapes.json")
}

/// 모양 = 객체 → 키별 모양, 배열 → 첫 원소의 모양, 수 → "number", 글자 → "string", 참거짓 → "bool", null → null(종류를 따지지 않음).
fn shape(v: &Value) -> Value {
    match v {
        Value::Null => Value::Null,
        Value::Bool(_) => Value::from("bool"),
        Value::Number(_) => Value::from("number"),
        Value::String(_) => Value::from("string"),
        Value::Array(a) => Value::Array(a.first().map(shape).into_iter().collect()),
        Value::Object(o) => Value::Object(o.iter().map(|(k, x)| (k.clone(), shape(x))).collect()),
    }
}

fn okv(cmd: &str, args: &str) -> Value {
    let out = ask(cmd, args);
    out.get("ok").cloned().unwrap_or_else(|| panic!("{cmd}: {out:?}"))
}

fn sv(v: &Value, k: &str) -> String {
    v.get(k).and_then(Value::as_str).unwrap_or_else(|| panic!("{k}: {v:?}")).to_owned()
}

fn iv(v: &Value, k: &str) -> i64 {
    v.get(k).and_then(Value::as_i64).unwrap_or_else(|| panic!("{k}: {v:?}"))
}

fn first(v: &Value, k: &str) -> Value {
    v.get(k).and_then(Value::as_array).and_then(|a| a.first()).cloned().unwrap_or_else(|| panic!("{k}: {v:?}"))
}

fn nonempty(v: &Value, k: &str) -> bool {
    v.get(k).and_then(Value::as_array).is_some_and(|a| !a.is_empty())
}

fn put(o: &mut json::Object, k: &str, v: Vec<Value>) {
    o.insert(k.into(), Value::Array(v.iter().map(shape).collect()));
}

fn tool_shapes() -> Value {
    let mut o = json::Object::new();
    o.insert(
        "_about".into(),
        Value::from("tools.*·dashboard.capture_view 응답 모양(R12-T6) — crates/pcdeck/src/dashboard/bridge/tools_tests.rs 가 실제 처리기(가짜 뒷단·가짜 조회기)로 만든다. 손으로 고치지 말고 PCDECK_UPDATE_SHAPES=1 로 그 시험을 돌린다. 화면 자기 시험(tests/r12/tools_unit.js)의 가짜 응답은 이 모양을 따라야 한다."),
    );
    // 이 PC 정보 — 가짜 조회기 + 실제 처리기
    let get = pcdeck_core::ipc::tools::handle(&ShapeProbe, pcdeck_core::ipc::tools::ToolsCommand::PcinfoGet, false).unwrap();
    let reveal = pcdeck_core::ipc::tools::handle(&ShapeProbe, pcdeck_core::ipc::tools::ToolsCommand::PcinfoRevealSerial, false).unwrap();
    put(&mut o, "tools.pcinfo.get", vec![get]);
    put(&mut o, "tools.pcinfo.reveal_serial", vec![reveal]);
    put(&mut o, "dashboard.capture_view", vec![capture_view::value(capture_view::CaptureView { wanted: true, excluded: true })]);

    // 시작 프로그램 — 목록 → 끄기 → 되돌리기 → 파일 위치 열기
    let _fake = install_startup("shapes");
    let list = okv("tools.startup.list", "");
    let e = first(&list, "entries");
    let off = okv("tools.startup.set", &format!(r#"{{"entry_id":"{}","enabled":false,"preview_token":"{}"}}"#, sv(&e, "entry_id"), sv(&list, "preview_token")));
    let back = okv("tools.startup.revert", &format!(r#"{{"change_id":{}}}"#, iv(&off, "change_id")));
    let list2 = okv("tools.startup.list", "");
    let opened = okv("tools.startup.open_location", &format!(r#"{{"entry_id":"{}"}}"#, sv(&first(&list2, "entries"), "entry_id")));
    put(&mut o, "tools.startup.list", vec![list]);
    put(&mut o, "tools.startup.set", vec![off]);
    put(&mut o, "tools.startup.revert", vec![back]);
    put(&mut o, "tools.startup.open_location", vec![opened]);
    startup_job::install_for_test(None, &startup_home("shapes-end"));

    // 기본 앱 — 목록 → 위험 확인 → 제거 → 목록(제거한 앱) → 스토어
    let fake = FakeAppsBackend::new();
    fake.add(store_package("Vendor.Calc", "Calculator"));
    fake.add(store_package("Vendor.Notes", "Notes"));
    apps_job::install_for_test(Some(AppAppsBackend::Fake(fake.clone())), &startup_home("apps-shapes"));
    let list = okv("tools.apps.list", "");
    let id = sv(&first(&list, "apps"), "package_id");
    let token = sv(&list, "preview_token");
    let risk = okv("tools.apps.confirm_risk", &format!(r#"{{"package_ids":["{id}"],"preview_token":"{token}"}}"#));
    let removed = okv("tools.apps.remove", &format!(r#"{{"package_ids":["{id}"],"preview_token":"{token}","risk_token":"{}"}}"#, sv(&risk, "risk_token")));
    let list2 = okv("tools.apps.list", "");
    assert!(nonempty(&list2, "removed") && nonempty(&list2, "apps"), "{list2:?}");
    let store = okv("tools.apps.open_store", &format!(r#"{{"package_id":"{}"}}"#, sv(&first(&list2, "removed"), "package_id")));
    put(&mut o, "tools.apps.list", vec![list2]);
    put(&mut o, "tools.apps.confirm_risk", vec![risk]);
    put(&mut o, "tools.apps.remove", vec![removed]);
    put(&mut o, "tools.apps.open_store", vec![store]);
    apps_job::install_for_test(None, &startup_home("apps-shapes-end"));

    // 예약 작업 — 목록 → 끄기 → 되돌리기 → 삭제 → 목록(지운 작업) → 되돌리기 미리보기 → 되돌리기
    let fake = FakeTasksBackend::new();
    fake.add(task_of(r"\Backup", Some(my_def(r"\Backup", r"C:\Tools\backup.exe", "--quiet"))));
    fake.add(task_of(r"\Sync", Some(my_def(r"\Sync", r"C:\Tools\sync.exe", ""))));
    tasks_job::install_for_test(Some(AppTasksBackend::Fake(fake.clone())), &startup_home("tasks-shapes"));
    let list = okv("tools.tasks.list", "");
    let id = sv(&first(&list, "tasks"), "task_id");
    let off = okv("tools.tasks.action", &format!(r#"{{"task_id":"{id}","action":"disable","preview_token":"{}"}}"#, sv(&list, "preview_token")));
    let back = okv("tools.tasks.revert", &format!(r#"{{"change_id":{}}}"#, iv(&off, "change_id")));
    let list1 = okv("tools.tasks.list", "");
    let id = sv(&first(&list1, "tasks"), "task_id");
    let del = okv("tools.tasks.action", &format!(r#"{{"task_id":"{id}","action":"delete","preview_token":"{}"}}"#, sv(&list1, "preview_token")));
    let list2 = okv("tools.tasks.list", "");
    assert!(nonempty(&list2, "deleted") && nonempty(&list2, "tasks"), "{list2:?}");
    let pv = okv("tools.tasks.revert_preview", &format!(r#"{{"change_id":{}}}"#, iv(&del, "change_id")));
    let preview = pv.get("preview").cloned().unwrap_or_else(|| panic!("{pv:?}"));
    let done = okv("tools.tasks.revert", &format!(r#"{{"change_id":{},"preview_token":"{}"}}"#, iv(&preview, "change_id"), sv(&preview, "preview_token")));
    put(&mut o, "tools.tasks.list", vec![list2]);
    put(&mut o, "tools.tasks.action", vec![off, del]);
    put(&mut o, "tools.tasks.revert_preview", vec![pv]);
    put(&mut o, "tools.tasks.revert", vec![back, done]);
    tasks_job::install_for_test(None, &startup_home("tasks-shapes-end"));
    Value::Object(o)
}

/// 화면 자기 시험의 가짜 응답이 따르는 모양 = 실제 처리기의 응답 모양. 본체 응답을 바꾸면 이 시험이 알리고, `PCDECK_UPDATE_SHAPES=1` 로 다시 쓴다.
#[test]
fn tools_payload_shapes_match_fixture() {
    let _a = startup_job::test_lock();
    let _b = apps_job::test_lock();
    let _c = tasks_job::test_lock();
    let want = json::to_string_pretty(&tool_shapes()).replace("\r\n", "\n") + "\n";
    let path = tools_fixture_path();
    if std::env::var("PCDECK_UPDATE_SHAPES").ok().as_deref() == Some("1") {
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(&path, &want).unwrap();
        return;
    }
    let have = std::fs::read_to_string(&path).unwrap_or_default().replace("\r\n", "\n");
    assert_eq!(have, want, "tests/r12/tools_payload_shapes.json 이 실제 응답 모양과 다르다 — PCDECK_UPDATE_SHAPES=1 로 다시 써라");
}
