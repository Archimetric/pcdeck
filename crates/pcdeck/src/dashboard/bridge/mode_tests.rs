//! 다리의 모드 명령 시험 — 가짜 Windows 세계 + 진짜 엔진(시험 데이터 폴더의 진짜 DB).
//!
//! 확인하는 것: ① 조회·편집 8개는 작업표로 간다 ② 적용·되돌리기 등 동작 5개는 엔진을 만나지 않고 앱 작업 스레드
//! 길(`Routed::App`)로, 카운트다운 취소는 거부, 토큰 없는·자동 적용은 거부(R2-T3c) ③ 잘못된 요청은 엔진을 건드리지 않는다 ④ AC-09(보호 항목 저장 거부 · DB 행 0) ⑤ AC-46 의 본체 쪽 절반(후보에 미리 체크 없음 ·
//! 보호 후보는 근거와 함께 표시된다). 화면(DOM) 쪽은 실행 중인 대시보드에서 따로 본다.

use super::*;
use pcdeck_core::db::Database;
use pcdeck_core::home::{DataHome, ENV_HOME, MapEnv, ProtectedRoots, RunMode};
use pcdeck_core::json::{self, Value};
use pcdeck_core::modes::clearance::ClearedInstance;
use pcdeck_core::modes::judge::{JudgeInput, JudgeOutcome, JudgeSnapshot, ProtectJudge, TargetJudge};
use pcdeck_core::modes::os::{ActFail, Instance, ModeOs, ProcInfo, ThrottleState};
use pcdeck_core::modes::types::reason;
use pcdeck_core::protect::ProtectAction;

const MIC: &str = "mic-app.exe"; // 이름은 모르는 회의 앱 — 행동(마이크 사용 중)으로만 보호된다
const GIB: i64 = 1 << 30;

struct FakeOs {
    procs: Vec<ProcInfo>,
}

fn proc(pid: u32, ppid: u32, name: &str, commit: i64) -> ProcInfo {
    ProcInfo {
        pid,
        ppid,
        exe_name: name.into(),
        created: Some(130_000_000_000_000_000 + u64::from(pid)),
        commit_bytes: Some(commit),
        access_denied: false,
    }
}

impl ModeOs for FakeOs {
    fn self_pid(&self) -> u32 {
        4242
    }
    fn processes(&self) -> Result<Vec<ProcInfo>, ActFail> {
        Ok(self.procs.clone())
    }
    fn exe_path(&self, _: u32, _: u64) -> Option<String> {
        None
    }
    fn memory(&self) -> Option<(i64, i64)> {
        Some((20 * GIB, 8 * GIB))
    }
    fn is_alive(&self, _: u32, _: u64) -> bool {
        false
    }
    fn running_with_path(&self, _: &str) -> bool {
        false
    }
    fn close_cleared(&self, _: &[ClearedInstance], _: u32) -> Result<(), ActFail> {
        panic!("대시보드 시험은 닫기를 부르지 않는다");
    }
    fn throttle_read(&self, _: &Instance) -> Result<ThrottleState, ActFail> {
        Err(ActFail::new(reason::NOT_SUPPORTED))
    }
    fn throttle_apply(&self, _: &ClearedInstance) -> Result<(), ActFail> {
        panic!("대시보드 시험은 효율 모드를 바꾸지 않는다");
    }
    fn throttle_restore(&self, _: &Instance, _: &ThrottleState) -> Result<(), ActFail> {
        panic!("대시보드 시험은 효율 모드를 바꾸지 않는다");
    }
    fn power_schemes(&self) -> Result<Vec<String>, ActFail> {
        Ok(vec!["381b4222-f694-41f0-9685-ff5bb260df2e".into()])
    }
    fn active_scheme(&self) -> Result<String, ActFail> {
        Ok("381b4222-f694-41f0-9685-ff5bb260df2e".into())
    }
    fn set_scheme(&self, _: &str) -> Result<(), ActFail> {
        panic!("대시보드 시험은 전원 계획을 바꾸지 않는다");
    }
    fn keep_awake(&self, _: i64, _: bool) -> Result<(), ActFail> {
        panic!("대시보드 시험은 절전 방지를 쥐지 않는다");
    }
    fn launch(&self, _: &str, _: Option<&str>) -> Result<(), ActFail> {
        panic!("대시보드 시험은 프로그램을 실행하지 않는다");
    }
    fn cloud_stop_cleared(&self, _: &ClearedInstance, _: u32) -> Result<(), ActFail> {
        panic!("대시보드 시험은 동기화 앱을 끄지 않는다");
    }
    fn cloud_start(&self, _: &str) -> Result<(), ActFail> {
        panic!("대시보드 시험은 동기화 앱을 켜지 않는다");
    }
}

/// 이름 보호는 진짜 판정자와 같고, 행동 보호는 `MIC` 하나만 흉내 낸다.
struct FakeJudge;

struct FakeSnap;

impl JudgeSnapshot for FakeSnap {
    fn judge(&self, target: &ProcInfo, _: ProtectAction) -> JudgeOutcome {
        if let Some(label) = ProtectJudge.name_protected(&target.exe_name, &JudgeInput::default()) {
            return JudgeOutcome::Protected(label);
        }
        if target.exe_name.eq_ignore_ascii_case(MIC) {
            return JudgeOutcome::Protected("protected_camera_in_use");
        }
        JudgeOutcome::Cleared
    }
}

impl TargetJudge for FakeJudge {
    fn snapshot(&self, _: &JudgeInput) -> Box<dyn JudgeSnapshot> {
        Box::new(FakeSnap)
    }
    fn name_protected(&self, exe_name: &str, input: &JudgeInput) -> Option<&'static str> {
        ProtectJudge.name_protected(exe_name, input)
    }
}

fn test_engine() -> Arc<Engine> {
    // 이 시험 묶음이 끝날 때 정리된다(R-018) — 엔진이 DB 를 쥔 채 돌려지므로 가드 대신 프로세스 끝 청소에 맡긴다. 만들기 전에 등록한다
    let root = crate::test_dir::fresh_path("pcdeck-bin-unit-modes", "e");
    crate::test_dir::own(&root);
    std::fs::create_dir_all(&root).unwrap();
    let home = DataHome::resolve(
        RunMode::Test,
        &MapEnv::default().with(ENV_HOME, root.as_os_str()),
        ProtectedRoots { production: std::env::temp_dir().join("pcdeck-bin-unit-fake-prod"), others: Vec::new(), broad: Vec::new() },
    )
    .unwrap();
    let db = Database::open(&home, "0.0.0-test", 1).unwrap();
    let procs = vec![
        proc(100, 4, "chrome.exe", 4 * GIB),
        proc(101, 100, "chrome.exe", GIB),
        proc(110, 4, "discord.exe", 2 * GIB),
        proc(120, 4, "notepad.exe", GIB / 4),
        proc(130, 4, "explorer.exe", GIB / 2),
        proc(140, 4, "Zoom.exe", GIB),
        proc(150, 4, "claude.exe", GIB),
        proc(160, 4, MIC, GIB / 2),
        proc(4242, 4, "pcdeck.exe", GIB / 8),
    ];
    Arc::new(Engine::new(db, Arc::new(FakeOs { procs }), Arc::new(FakeJudge)))
}

struct ModeHost {
    engine: Option<Arc<Engine>>,
    asked: usize,
}

impl ModeHost {
    fn with_engine() -> ModeHost {
        ModeHost { engine: Some(test_engine()), asked: 0 }
    }
}

impl Host for ModeHost {
    fn mode_engine(&mut self) -> Result<Arc<Engine>, CoreError> {
        self.asked += 1;
        self.engine.clone().ok_or_else(|| busy("host.mode_not_ready"))
    }
    fn overview(&mut self) -> Result<Overview, CoreError> {
        panic!("모드 시험은 R1 명령을 부르지 않는다")
    }
    fn processes_top(&mut self, _: usize) -> Result<Payload, CoreError> {
        panic!("모드 시험은 R1 명령을 부르지 않는다")
    }
    fn config_get(&mut self, _: Option<&[String]>) -> Result<Vec<SettingEntry>, CoreError> {
        panic!("모드 시험은 R1 명령을 부르지 않는다")
    }
    fn config_set(&mut self, _: &str, _: &str) -> Result<SettingEntry, CoreError> {
        panic!("모드 시험은 R1 명령을 부르지 않는다")
    }
    fn diagnostics(&mut self) -> Result<Payload, CoreError> {
        panic!("모드 시험은 R1 명령을 부르지 않는다")
    }
    fn safemode_clear(&mut self) -> Result<bool, CoreError> {
        panic!("모드 시험은 R1 명령을 부르지 않는다")
    }
    fn subscribe_overview(&mut self) {
        panic!("모드 시험은 R1 명령을 부르지 않는다")
    }
}

fn ask(host: &mut ModeHost, id: u32, cmd: &str, args: &str) -> Value {
    let text = if args.is_empty() {
        format!(r#"{{"v":1,"id":{id},"cmd":"{cmd}"}}"#)
    } else {
        format!(r#"{{"v":1,"id":{id},"cmd":"{cmd}","args":{args}}}"#)
    };
    let out = handle(&text, host);
    json::parse(&out).unwrap_or_else(|e| panic!("응답이 JSON 이 아님: {out} ({e:?})"))
}

fn ok_of(v: &Value) -> &Value {
    v.get("ok").unwrap_or_else(|| panic!("ok 응답이어야 함: {v:?}"))
}

fn error_of(v: &Value) -> (String, String) {
    let e = v.get("error").unwrap_or_else(|| panic!("error 응답이어야 함: {v:?}"));
    (e.get("code").unwrap().as_str().unwrap().to_owned(), e.get("message_ko").unwrap().as_str().unwrap().to_owned())
}

fn preset(name: &str, items: &str) -> String {
    format!(r#"{{"preset":{{"name":"{name}","kind":"custom","items":[{items}]}}}}"#)
}

fn close_item(exe: &str) -> String {
    format!(r#"{{"item_type":"close_app","exe_name":"{exe}"}}"#)
}

#[test]
fn allowed_commands_become_jobs_and_get_ok_answers() {
    let mut host = ModeHost::with_engine();
    let saved = ask(&mut host, 1, "modes.save", &preset("회의 전", &close_item("discord.exe")));
    let id = ok_of(&saved).get("id").unwrap().as_i64().unwrap();
    for (n, cmd, args) in [
        (2, "modes.list", String::new()),
        (3, "modes.candidates", r#"{"limit":10}"#.to_owned()),
        (4, "modes.preview", format!(r#"{{"preset_id":{id}}}"#)),
        (5, "modes.runs", r#"{"limit":5}"#.to_owned()),
        (6, "modes.recovery", String::new()),
        (10, "modes.power_plans", String::new()),
    ] {
        let v = ask(&mut host, n, cmd, &args);
        assert!(v.get("ok").is_some(), "{cmd} -> {v:?}");
        assert_eq!(v.get("id").unwrap().as_i64(), Some(i64::from(n)));
    }
    let list = ask(&mut host, 7, "modes.list", "");
    assert_eq!(ok_of(&list).get("presets").unwrap().as_array().unwrap().len(), 1);
    let deleted = ask(&mut host, 8, "modes.delete", &format!(r#"{{"id":{id}}}"#));
    assert_eq!(ok_of(&deleted).get("existed").unwrap().as_bool(), Some(true));
    // 웹뷰 경로: 모드 명령은 화면 스레드에서 끝내지 않고 작업표로 나간다
    let text = r#"{"v":1,"id":9,"cmd":"modes.list"}"#;
    assert!(matches!(route(text, &mut host), Routed::Mode(job) if job.id() == 9 && job.command_name() == "modes.list"));
}

/// 상태를 바꾸는 동작 5개는 다리 스레드에서 엔진을 부르지 않고 앱의 모드 작업 스레드 길로 간다(`links::mode_request`).
/// 카운트다운 취소는 막대 말풍선 전용이라 거부, 대시보드의 적용은 미리보기 토큰이 있는 수동 적용만.
#[test]
fn action_commands_go_to_the_app_lane_and_countdown_cancel_is_refused() {
    let mut host = ModeHost::with_engine();
    for (cmd, args) in [
        ("modes.apply", r#"{"preset_id":1,"preview_token":"t"}"#),
        ("modes.apply", r#"{"preset_id":1,"preview_token":"t","trigger":"manual"}"#),
        ("modes.revert", r#"{"run_id":1}"#),
        ("modes.keep", r#"{"run_id":1}"#),
        ("modes.mark_done", r#"{"run_id":1}"#),
        ("modes.relaunch", r#"{"action_id":1}"#),
    ] {
        let v = ask(&mut host, 3, cmd, args);
        assert_eq!(v.get("routed").and_then(Value::as_str), Some("app"), "{cmd} -> {v:?}");
        assert_eq!(v.get("cmd").and_then(Value::as_str), Some(cmd));
        assert_eq!(v.get("id").unwrap().as_i64(), Some(3));
    }
    for (args, why) in [
        (r#"{"preset_id":1}"#, "토큰 없음"),
        (r#"{"preset_id":1,"trigger":"auto"}"#, "자동 적용(토큰 없음)"),
        (r#"{"preset_id":1,"preview_token":"t","trigger":"auto"}"#, "자동 적용"),
        (r#"{"preset_id":1,"preview_token":"t","trigger":"alert_click"}"#, "알림 클릭은 막대 몫"),
    ] {
        let (code, message) = error_of(&ask(&mut host, 4, "modes.apply", args));
        assert_eq!(code, "INVALID_REQUEST", "{why}");
        assert!(message.contains("미리보기"), "{why}: {message}");
    }
    let v = ask(&mut host, 5, "modes.countdown_cancel", r#"{"preset_id":1}"#);
    let (code, message) = error_of(&v);
    assert_eq!(code, "UNSUPPORTED_TYPE");
    assert!(message.contains("말풍선"), "{message}");
    assert_eq!(v.get("id").unwrap().as_i64(), Some(5));
    assert_eq!(host.asked, 0, "다리 스레드는 동작 명령으로 엔진을 붙잡지 않는다");
    // 웹뷰 경로에서도 같은 길
    let text = r#"{"v":1,"id":9,"cmd":"modes.revert","args":{"run_id":7}}"#;
    assert!(matches!(route(text, &mut host), Routed::App { id: 9, command: ModeCommand::Revert { run_id: 7 } }));
    // 이름 목록: 조회·편집 8 + 동작 5 + 카운트다운 취소 1 = 14
    let reads = ["modes.list", "modes.candidates", "modes.save", "modes.delete", "modes.preview", "modes.runs", "modes.recovery", "modes.power_plans"];
    assert_eq!(ModeCommand::NAMES.len(), reads.len() + 5 + 1);
    assert!(reads.iter().all(|a| ModeCommand::NAMES.contains(a)));
}

/// 저장·삭제가 성공한 작업표 응답에만 "모드 목록이 바뀜" 표시가 붙는다(막대·패널이 다시 읽는다).
#[test]
fn only_successful_edits_mark_presets_changed() {
    let mut host = ModeHost::with_engine();
    let job = |host: &mut ModeHost, text: &str| match route(text, host) {
        Routed::Mode(job) => job.run(),
        _ => panic!("작업표여야 함: {text}"),
    };
    let saved = job(&mut host, r#"{"v":1,"id":1,"cmd":"modes.save","args":{"preset":{"name":"a","items":[{"item_type":"close_app","exe_name":"discord.exe"}]}}}"#);
    assert!(saved.presets_changed, "{}", saved.text);
    let refused = job(&mut host, r#"{"v":1,"id":2,"cmd":"modes.save","args":{"preset":{"name":"b","items":[{"item_type":"close_app","exe_name":"explorer.exe"}]}}}"#);
    assert!(!refused.presets_changed, "거부된 저장은 아무것도 바꾸지 않았다");
    let listed = job(&mut host, r#"{"v":1,"id":3,"cmd":"modes.list"}"#);
    assert!(!listed.presets_changed);
    let id = json::parse(&saved.text).unwrap().get("ok").unwrap().get("id").unwrap().as_i64().unwrap();
    let deleted = job(&mut host, &format!(r#"{{"v":1,"id":4,"cmd":"modes.delete","args":{{"id":{id}}}}}"#));
    assert!(deleted.presets_changed);
}

/// `modes.power_plans`(R2-T3c): 이 가짜 PC 는 계획 1개 → 고를 수 없음 + 안내. 읽기만 한다(가짜 OS 의 `set_scheme` 은 패닉).
#[test]
fn power_plans_with_a_single_plan_are_not_selectable() {
    let mut host = ModeHost::with_engine();
    let v = ask(&mut host, 1, "modes.power_plans", "");
    let ok = ok_of(&v);
    assert_eq!(ok.get("selectable").unwrap().as_bool(), Some(false));
    assert!(ok.get("message_ko").unwrap().as_str().unwrap().contains("1개뿐"));
    let plans = ok.get("plans").unwrap().as_array().unwrap();
    assert_eq!(plans.len(), 1);
    assert_eq!(plans[0].get("active").unwrap().as_bool(), Some(true));
    assert_eq!(error_of(&ask(&mut host, 2, "modes.power_plans", r#"{"x":1}"#)).0, "INVALID_REQUEST", "인자 없음");
}

#[test]
fn malformed_mode_requests_never_reach_the_engine() {
    let mut host = ModeHost::with_engine();
    let cases: [(&str, &str, &str); 9] = [
        ("modes.nope", "", "UNSUPPORTED_TYPE"),
        ("modes.list", r#"{"x":1}"#, "INVALID_REQUEST"),
        ("modes.candidates", r#"{"limit":0}"#, "INVALID_REQUEST"),
        ("modes.candidates", r#"{"limit":51}"#, "INVALID_REQUEST"),
        ("modes.save", "", "INVALID_REQUEST"),
        ("modes.save", r#"{"preset":{"name":"a","items":[{"item_type":"close_app","exe_name":"C:\\x\\a.exe"}]}}"#, "INVALID_REQUEST"),
        ("modes.save", r#"{"preset":{"name":"a","kind":"bogus"}}"#, "INVALID_REQUEST"),
        ("modes.delete", r#"{"id":0}"#, "INVALID_REQUEST"),
        ("modes.preview", r#"{"preset_id":"1"}"#, "INVALID_REQUEST"),
    ];
    for (cmd, args, code) in cases {
        let v = ask(&mut host, 5, cmd, args);
        assert_eq!(error_of(&v).0, code, "{cmd} {args}");
        assert_eq!(v.get("id").unwrap().as_i64(), Some(5), "{cmd}");
    }
    assert_eq!(host.asked, 0);
    // 엔진이 없을 때(앱이 아직 준비되지 않음)는 BUSY — 페이지가 다시 묻는다
    let mut none = ModeHost { engine: None, asked: 0 };
    assert_eq!(error_of(&ask(&mut none, 1, "modes.list", "")).0, "BUSY");
}

/// AC-09: 닫을 프로그램에 보호 항목을 넣으려 하면 거부되고 이유가 오며 DB 에 아무것도 생기지 않는다.
#[test]
fn ac09_protected_items_are_refused_and_nothing_is_written() {
    let mut host = ModeHost::with_engine();
    for exe in ["explorer.exe", "Explorer.EXE", "claude.exe", "node.exe", "Zoom.exe", "WindowsTerminal.exe", "obs64.exe", "pcdeck.exe"] {
        let v = ask(&mut host, 2, "modes.save", &preset("거부", &format!("{},{}", close_item("discord.exe"), close_item(exe))));
        let (code, message) = error_of(&v);
        assert_eq!(code, "INVALID_REQUEST", "{exe}");
        assert!(message.contains("보호 목록") || message.contains("pcdeck 자신"), "{exe}: {message}");
        assert!(message.contains(exe), "이유에 어떤 프로그램인지가 있어야 한다: {message}");
    }
    let list = ask(&mut host, 3, "modes.list", "");
    assert!(ok_of(&list).get("presets").unwrap().as_array().unwrap().is_empty(), "DB 에 모드 행 0");
    // 같은 이름의 정상 모드는 저장된다(대조군) — 거부가 이름 때문이 아님
    let fine = ask(&mut host, 4, "modes.save", &preset("거부", &close_item("discord.exe")));
    assert!(fine.get("ok").is_some(), "{fine:?}");
}

/// AC-46 의 본체 쪽: 후보에는 미리 체크된 것이 없고, 보호 후보는 근거 코드와 함께 온다(화면이 걸러 보인다).
#[test]
fn ac46_candidates_come_unchecked_in_commit_order_with_protection_reasons() {
    let mut host = ModeHost::with_engine();
    let v = ask(&mut host, 1, "modes.candidates", r#"{"limit":50}"#);
    let list = ok_of(&v).get("candidates").unwrap().as_array().unwrap();
    assert!(list.len() >= 5);
    let commits: Vec<i64> = list.iter().map(|c| c.get("commit_bytes").unwrap().as_i64().unwrap()).collect();
    assert!(commits.windows(2).all(|w| w[0] >= w[1]), "커밋 순 {commits:?}");
    for c in list {
        assert_eq!(c.get("checked").unwrap().as_bool(), Some(false), "미리 체크 없음: {c:?}");
        assert_eq!(c.get("warning_ko").unwrap().as_str(), Some("닫으면 저장하지 않은 작업이 사라질 수 있습니다"));
    }
    let find = |name: &str| list.iter().find(|c| c.get("exe_name").unwrap().as_str().unwrap().eq_ignore_ascii_case(name));
    for protected in ["explorer.exe", "Zoom.exe", "claude.exe", "pcdeck.exe"] {
        let c = find(protected).unwrap_or_else(|| panic!("{protected} 가 목록에 있어야 근거를 보인다"));
        assert!(c.get("protected").unwrap().as_str().is_some(), "{protected} 는 보호 근거가 있어야 한다");
    }
    assert_eq!(find(MIC).unwrap().get("protected").unwrap().as_str(), Some("protected_camera_in_use"));
    for free in ["chrome.exe", "discord.exe", "notepad.exe"] {
        assert!(matches!(find(free).unwrap().get("protected").unwrap(), Value::Null), "{free} 는 보호가 아니다");
    }
    // 같은 이름은 한 줄로 묶인다
    assert_eq!(find("chrome.exe").unwrap().get("process_count").unwrap().as_i64(), Some(2));
}

#[test]
fn preview_carries_the_unsaved_work_warning_and_no_token_is_needed_to_read_it() {
    let mut host = ModeHost::with_engine();
    let saved = ask(&mut host, 1, "modes.save", &preset("정리", &format!("{},{}", close_item("discord.exe"), close_item("chrome.exe"))));
    let id = ok_of(&saved).get("id").unwrap().as_i64().unwrap();
    let v = ask(&mut host, 2, "modes.preview", &format!(r#"{{"preset_id":{id}}}"#));
    let ok = ok_of(&v);
    let warnings: Vec<&str> = ok.get("warnings").unwrap().as_array().unwrap().iter().filter_map(Value::as_str).collect();
    assert!(warnings.contains(&"닫으면 저장하지 않은 작업이 사라질 수 있습니다"), "{warnings:?}");
    assert_eq!(ok.get("plan").unwrap().get("close_count").unwrap().as_i64(), Some(2));
    // 미리보기는 아무것도 실행·기록하지 않는다
    let runs = ask(&mut host, 3, "modes.runs", "");
    assert!(ok_of(&runs).get("runs").unwrap().as_array().unwrap().is_empty());
}

// ---------------------------------------------------------------- 일괄 최적화 (R2c-T3b)

fn job_of(host: &mut ModeHost, text: &str) -> JobReply {
    match route(text, host) {
        Routed::Mode(job) => job.run(),
        _ => panic!("작업표여야 함: {text}"),
    }
}

fn opt_req(id: u32, cmd: &str, args: &str) -> String {
    format!(r#"{{"v":1,"id":{id},"cmd":"{cmd}","args":{args}}}"#)
}

/// 읽기·미리보기·목록 저장은 작업표로 간다(화면 스레드를 막지 않는다). 목록은 미리 체크 없이 오고 03 원문 문구가 그대로 실린다.
#[test]
fn optimize_reads_become_jobs_with_the_core_phrases_and_no_precheck() {
    use pcdeck_core::modes::optimize::text;
    let mut host = ModeHost::with_engine();
    for (cmd, args) in [
        ("optimize.heavy_list", "{}"),
        ("optimize.protected_list", "{}"),
        ("optimize.runs", r#"{"limit":5}"#),
        ("optimize.preview", r#"{"step":"close"}"#),
        ("optimize.preview", r#"{"step":"trim"}"#),
        ("optimize.heavy_save", r#"{"items":[]}"#),
    ] {
        let t = opt_req(9, cmd, args);
        assert!(matches!(route(&t, &mut host), Routed::Mode(job) if job.id() == 9 && job.command_name() == cmd), "{cmd}");
    }
    assert_eq!(host.asked, 6, "작업표마다 엔진 핸들을 한 번 받는다");
    let v = ask(&mut host, 1, "optimize.heavy_list", "{}");
    let ok = ok_of(&v);
    assert_eq!(ok.get("row_warning_ko").unwrap().as_str(), Some(text::ROW_WARNING));
    assert_eq!(ok.get("browser_note_ko").unwrap().as_str(), Some(text::BROWSER_NOTE));
    assert_eq!(ok.get("empty_ko").unwrap().as_str(), Some(text::EMPTY_LIST));
    let cands = ok.get("candidates").unwrap().as_array().unwrap();
    assert!(cands.len() >= 5);
    for c in cands {
        assert_eq!(c.get("checked").unwrap().as_bool(), Some(false), "미리 체크 없음: {c:?}");
        assert_eq!(c.get("in_list").unwrap().as_bool(), Some(false), "저장 전에는 목록에 든 것 없음: {c:?}");
    }
    assert!(ok.get("items").unwrap().as_array().unwrap().is_empty());
    let prot = ask(&mut host, 2, "optimize.protected_list", "{}");
    assert_eq!(ok_of(&prot).get("notice_ko").unwrap().as_str(), Some(text::PROTECTED_NOTICE));
    let runs = ask(&mut host, 3, "optimize.runs", "{}");
    assert!(ok_of(&runs).get("runs").unwrap().as_array().unwrap().is_empty());
}

/// 목록 저장: 성공하면 `in_list` 로 돌아오고 막대·패널이 다시 읽게 표시된다. 보호 이름은 이유와 함께 거부되고 아무것도 바뀌지 않는다.
#[test]
fn optimize_list_save_marks_presets_changed_and_protected_names_are_refused() {
    let mut host = ModeHost::with_engine();
    let saved = job_of(&mut host, &opt_req(1, "optimize.heavy_save", r#"{"items":[{"exe_name":"discord.exe"}]}"#));
    assert!(saved.presets_changed, "{}", saved.text);
    let list = ask(&mut host, 2, "optimize.heavy_list", "{}");
    let ok = ok_of(&list);
    let cands = ok.get("candidates").unwrap().as_array().unwrap();
    let in_list: Vec<&str> = cands
        .iter()
        .filter(|c| c.get("in_list").unwrap().as_bool() == Some(true))
        .filter_map(|c| c.get("exe_name").unwrap().as_str())
        .collect();
    assert_eq!(in_list, ["discord.exe"], "저장한 것만 체크 표시");
    assert_eq!(ok.get("items").unwrap().as_array().unwrap().len(), 1);

    for exe in ["explorer.exe", "claude.exe", "Zoom.exe", "pcdeck.exe", MIC] {
        let items = format!(r#"{{"items":[{{"exe_name":"discord.exe"}},{{"exe_name":"{exe}"}}]}}"#);
        let refused = job_of(&mut host, &opt_req(3, "optimize.heavy_save", &items));
        assert!(!refused.presets_changed, "{exe}: 거부된 저장은 아무것도 바꾸지 않았다");
        let (code, message) = error_of(&json::parse(&refused.text).unwrap());
        assert_eq!(code, "INVALID_REQUEST", "{exe}");
        assert!(message.contains(exe), "이유에 어떤 프로그램인지가 있어야 한다: {message}");
    }
    let after = ask(&mut host, 4, "optimize.heavy_list", "{}");
    assert_eq!(ok_of(&after).get("items").unwrap().as_array().unwrap().len(), 1, "거부 뒤에도 저장된 목록은 그대로");

    // 미리보기(읽기): 저장한 한 줄이 계획에 나온다. 아무것도 실행·기록하지 않는다
    let pv = ask(&mut host, 5, "optimize.preview", r#"{"step":"close"}"#);
    let pv = ok_of(&pv);
    assert_eq!(pv.get("items").unwrap().as_array().unwrap().len(), 1);
    assert_eq!(pv.get("empty").unwrap().as_bool(), Some(false));
    let runs = ask(&mut host, 6, "optimize.runs", "{}");
    assert!(ok_of(&runs).get("runs").unwrap().as_array().unwrap().is_empty(), "미리보기는 실행 기록을 만들지 않는다");
}

/// F-18.9: 대시보드의 `optimize.apply` 는 ①·② 모두, 토큰이 있어도 없어도 엔진을 만나기 전에 거부된다(실행은 패널 전용).
#[test]
fn optimize_apply_is_refused_before_the_engine_is_touched() {
    let mut host = ModeHost::with_engine();
    for args in [
        r#"{"step":"trim"}"#,
        r#"{"step":"close"}"#,
        r#"{"step":"trim","preview_token":"ot1"}"#,
        r#"{"step":"trim","preview_token":"ot1","confirm_meeting":true}"#,
        r#"{"step":"close","preview_token":"ot1"}"#,
    ] {
        let v = ask(&mut host, 7, "optimize.apply", args);
        let (code, message) = error_of(&v);
        assert_eq!(code, "LOCAL_REFUSED", "{args}");
        assert!(message.contains("패널") && message.contains("대시보드"), "{message}");
        assert_eq!(v.get("id").unwrap().as_i64(), Some(7));
        assert!(!matches!(route(&opt_req(7, "optimize.apply", args), &mut host), Routed::Mode(_) | Routed::App { .. }));
    }
    assert_eq!(host.asked, 0, "거부는 엔진을 붙잡지 않는다");
    // R-048: 기준 상태 네 명령도 막대 카드 전용 — 읽기·저장·미리보기·실행 모두 거부
    for (cmd, args) in [
        ("optimize.baseline_info", "{}"),
        ("optimize.baseline_save", r#"{"replace":true}"#),
        ("optimize.baseline_preview", "{}"),
        ("optimize.baseline_apply", r#"{"preview_token":"ob1","names":["a.exe"]}"#),
    ] {
        assert!(OptimizeCommand::NAMES.contains(&cmd));
        assert_eq!(error_of(&ask(&mut host, 8, cmd, args)).0, "LOCAL_REFUSED", "{cmd}");
    }
    assert_eq!(host.asked, 0);
    // 허용 목록: 10개 명령 중 apply 와 기준 상태 넷이 빠진다
    let allowed = ["optimize.preview", "optimize.heavy_list", "optimize.heavy_save", "optimize.protected_list", "optimize.runs"];
    assert_eq!(OptimizeCommand::NAMES.len(), allowed.len() + 1 + 4);
    assert!(allowed.iter().all(|a| OptimizeCommand::NAMES.contains(a)));
    let apply = OptimizeCommand::Apply { step: pcdeck_core::modes::optimize::Step::Close, preview_token: None, confirm_meeting: false };
    assert!(!dashboard_allows_optimize(&apply));
    assert!(dashboard_allows_optimize(&OptimizeCommand::HeavyList));
    // 음성 대조군: 같은 길로 작업 모드 `modes.list` 는 그대로 작업표가 된다(거부가 길 전체를 막는 게 아님)
    assert!(matches!(route(r#"{"v":1,"id":1,"cmd":"modes.list"}"#, &mut host), Routed::Mode(_)));
}

/// 잘못된 일괄 최적화 요청은 이유(INVALID_REQUEST)와 함께 엔진을 만나지 않고 끝난다. 모르는 명령은 UNSUPPORTED_TYPE 그대로.
#[test]
fn malformed_optimize_requests_never_reach_the_engine() {
    let mut host = ModeHost::with_engine();
    let cases: [(&str, &str, &str); 9] = [
        ("optimize.preview", r#"{"step":"both"}"#, "INVALID_REQUEST"),
        ("optimize.preview", "{}", "INVALID_REQUEST"),
        ("optimize.apply", r#"{"step":"trim","trigger":"auto"}"#, "INVALID_REQUEST"),
        ("optimize.heavy_list", r#"{"x":1}"#, "INVALID_REQUEST"),
        ("optimize.heavy_save", r#"{"items":[{"exe_name":"a.exe","item_type":"throttle_app"}]}"#, "INVALID_REQUEST"),
        ("optimize.heavy_save", r#"{"items":[{"exe_name":"C:\\x\\a.exe"}]}"#, "INVALID_REQUEST"),
        ("optimize.heavy_save", "{}", "INVALID_REQUEST"),
        ("optimize.runs", r#"{"limit":0}"#, "INVALID_REQUEST"),
        ("optimize.nope", "{}", "UNSUPPORTED_TYPE"),
    ];
    for (cmd, args, code) in cases {
        let v = ask(&mut host, 5, cmd, args);
        assert_eq!(error_of(&v).0, code, "{cmd} {args}");
        assert_eq!(v.get("id").unwrap().as_i64(), Some(5), "{cmd}");
    }
    assert_eq!(host.asked, 0);
    // 엔진이 아직 없으면 BUSY — 페이지가 다시 묻는다
    let mut none = ModeHost { engine: None, asked: 0 };
    assert_eq!(error_of(&ask(&mut none, 1, "optimize.heavy_list", "{}")).0, "BUSY");
}
