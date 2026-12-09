//! 대시보드의 "Claude Code 연결" 명령(`claude.hook_status`·`hook_preview`·`hook_install`·`hook_remove`, R4-T4b — MASTERPLAN-R4 D-8,
//! IF-09)이 닿는 곳: 설정 병합 서비스(코어 `claude::hookcfg::HookService`)를 하나 만들고, 명령 하나를 처리하고, 연결·해제의
//! `claude_hook_config` 기록을 화면 스레드로 넘긴다.
//!
//! - **Claude 홈 결정은 앱 시작 때 한 번**(R4-T5a): `app::startup` 이 `claude_ui::home::decide_at_startup` 으로 정한 값
//!   (코어 규칙 `ClaudeHome::resolve` + 폴더 있음 검사)을 막대 쪽(`claude_ui::init`)과 이 모듈이 같이 쓴다. 이 모듈은 명령줄·환경을
//!   따로 읽지 않는다. 운영 = `CLAUDE_CONFIG_DIR` 또는 `%USERPROFILE%\.claude`, 시험 모드 = `--claude-home <폴더>` 로만.
//! - **연결 카드의 존재 조건 = Claude 홈 폴더 있음 하나**(D-8·F-04.1). `claude_chip_enabled`=0 이나 안전 모드여도 카드는 있다 —
//!   칩은 표시 선택이고, 칩을 꺼도 [연결 해제] 길은 남아야 한다. 그때는 수신기가 없으므로 신호 판정이 `not_receiving` 이다.
//! - 서비스는 **처음 쓸 때** 한 번 만든다(`service`). 시작 결정에 Claude 홈이 없으면(시험 모드에 `--claude-home` 없음·실제 홈과
//!   겹침·폴더 없음) `None` — 화면은 "Claude 폴더 없음" 으로 읽는다(F-04.1).
//! - `claude.hook_status` 의 `signal`(마지막 훅 신호·"연결했지만 신호 없음", 코어 `claude::signals`): DB 사실은 화면 스레드가
//!   읽어(`AppHost::claude_signal_input` — 질의 3번) 작업에 실어 보내고, 판정은 작업 스레드가 설정 파일 상태와 합쳐 한다.
//! - 설정 파일 읽기·해시·쓰기는 작업 스레드에서만(`bridge::ModeJob::run`) — 화면 스레드는 기다리지 않는다.
//! - `claude_hook_config` 이벤트(`install`·`remove`·`verify_failed`·`restored_from_backup`)는 작업 스레드가 대기열에 넣고,
//!   응답을 받은 화면 스레드가 [`flush_events`] 로 DB 에 쓴다(`app::with` 는 화면 스레드 전용).

use crate::app;
use crate::claude_ui::home::ClaudeStart;
use pcdeck_core::claude::hookcfg::ident::HOOK_EXE_NAME;
use pcdeck_core::claude::hookcfg::{HookPlan, HookService, HookServiceConfig};
use pcdeck_core::claude::signals::{self, HookSignalFacts};
use pcdeck_core::error::CoreError;
use pcdeck_core::event_log::{Actor, EventKind, EventRecord, Level};
use pcdeck_core::home::RunMode;
use pcdeck_core::ipc::ClaudeCommand;
use pcdeck_core::ipc::claude::{outcome_value, preview_value, status_connected, status_value};
use pcdeck_core::json::Value;
use std::path::PathBuf;
use std::sync::{Arc, Mutex, OnceLock};

/// 화면 스레드가 `claude.hook_status` 를 작업으로 넘길 때 함께 싣는 신호 사실(DB 질의 결과 + 수신기 동작 여부).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct SignalInput {
    pub facts: HookSignalFacts,
    pub receiving: bool,
}

static SERVICE: OnceLock<Option<Arc<HookService>>> = OnceLock::new();
/// (이벤트 이름, 수준, 시각) — 작업 스레드가 넣고 화면 스레드가 꺼낸다.
static EVENTS: Mutex<Vec<(&'static str, Level, i64)>> = Mutex::new(Vec::new());

/// 등록할 이벤트 계획. **T5 의 지연 판정이 `PreToolUse` 미등록(축소안, F-04.5)을 정하면 여기 한 곳만 바꾼다**
/// (`.without_pre_tool_use()`) — 화면은 `planned_events` 를 읽어 그 사실을 한 줄로 보인다.
fn plan(mode: RunMode) -> HookPlan {
    HookPlan::r4_default().with_test_mode_arg(mode == RunMode::Test)
}

/// 시작 결정 → 서비스 설정. Claude 홈이 없으면 `Err(이유 이름)` (순수 — 시험 대상).
fn config_from(start: &ClaudeStart, data_dir: PathBuf, hook_exe: PathBuf) -> Result<HookServiceConfig, &'static str> {
    let home = start.core_home().ok_or_else(|| start.home.reason())?.clone();
    Ok(HookServiceConfig { home, data_dir, hook_exe, plan: plan(start.mode), managed_settings: None })
}

fn build() -> Option<Arc<HookService>> {
    let root = super::ROOT.get()?.clone();
    let Some(start) = crate::claude_ui::home::started() else {
        app::log("dashboard-claude unavailable (no start decision)");
        return None;
    };
    let hook_exe = std::env::current_exe().ok()?.with_file_name(HOOK_EXE_NAME);
    let cfg = match config_from(start, root, hook_exe) {
        Ok(c) => c,
        Err(reason) => {
            // 경로는 기록하지 않는다 — 이유 이름만
            app::log(&format!("dashboard-claude unavailable (no Claude home reason={reason})"));
            return None;
        }
    };
    match HookService::new(cfg) {
        Ok(s) => Some(Arc::new(s)),
        Err(e) => {
            app::log(&format!("dashboard-claude unavailable (service {})", e.code()));
            None
        }
    }
}

/// 병합 서비스(처음 부를 때 한 번 만든다). 없으면 이 PC·이 실행에는 Claude 연결 기능이 없다(F-04.1).
pub(super) fn service() -> Option<Arc<HookService>> {
    SERVICE.get_or_init(build).clone()
}

/// 서비스가 없을 때 `claude.hook_status` 의 응답 — 화면은 이 값을 보면 카드를 만들지 않는다.
pub(super) fn unavailable_status() -> Value {
    Value::object([("claude_home_found", Value::from(false)), ("state", Value::from("unavailable"))])
}

fn push_event(event: &'static str, level: Level, now: i64) {
    app::log(&format!("dashboard-claude-hook event={event}"));
    EVENTS.lock().unwrap_or_else(std::sync::PoisonError::into_inner).push((event, level, now));
}

/// 화면 스레드: 신호 판정에 쓸 DB 사실을 읽는다(질의 3번 — `claude::signals::hook_signal_facts`). 실패하면 `None`(판정 없이 상태만).
pub(super) fn signal_input(db: &pcdeck_core::db::Database, receiving: bool) -> Option<SignalInput> {
    match signals::hook_signal_facts(db.conn()) {
        Ok(facts) => Some(SignalInput { facts, receiving }),
        Err(e) => {
            app::log(&format!("dashboard-claude signal-facts-failed {e}"));
            None
        }
    }
}

/// 명령 하나를 처리한다(작업 스레드). 응답 값은 코어 `ipc::claude` 가 만든 그대로 — 화면 쪽에서 고쳐 쓰지 않는다.
/// `signal` = `claude.hook_status` 에 붙일 신호 사실(화면 스레드가 읽음 — 없으면 `signal:null`).
pub(super) fn run(svc: &HookService, command: ClaudeCommand, signal: Option<SignalInput>) -> Result<Value, CoreError> {
    let now = pcdeck_core::now_ms();
    let mut log = |event: &'static str, level: Level| push_event(event, level, now);
    match command {
        ClaudeCommand::HookStatus => {
            let st = svc.status();
            let report = signal.map(|s| signals::signal_report(status_connected(&st), s.receiving, &s.facts, now));
            Ok(status_value(&st, report.as_ref()))
        }
        ClaudeCommand::HookPreview { action, remove_legacy } => {
            svc.preview(action, remove_legacy, now).map(|p| preview_value(&p)).map_err(|e| e.to_core())
        }
        ClaudeCommand::HookInstall { token } => svc.install(&token, now, &mut log).map(|o| outcome_value(&o)).map_err(|e| e.to_core()),
        ClaudeCommand::HookRemove { token } => svc.remove(&token, now, &mut log).map(|o| outcome_value(&o)).map_err(|e| e.to_core()),
    }
}

/// 화면 스레드: 대기열의 `claude_hook_config` 이벤트를 DB 에 쓴다. 앱 상태가 빌려져 있어 쓰지 못한 것은 대기열에 되돌린다.
pub(super) fn flush_events() {
    let pending = std::mem::take(&mut *EVENTS.lock().unwrap_or_else(std::sync::PoisonError::into_inner));
    for (event, level, ts) in pending {
        let rec = EventRecord::new(EventKind::ClaudeHookConfig, level, Actor::User, ts).detail("event", event);
        if app::with(|a| a.write_event(&rec)).is_none() {
            EVENTS.lock().unwrap_or_else(std::sync::PoisonError::into_inner).push((event, level, ts));
        }
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use super::*;
    use pcdeck_core::claude::hookcfg::{ClaudeHome, RealClaudeRoots};
    use pcdeck_core::claude::signals::SILENT_AFTER_MS;
    use pcdeck_core::home::{MapEnv, ProcessEnv};
    use pcdeck_core::ipc::ClaudeRequest;
    use pcdeck_core::json;

    /// 앱 시작 결정과 같은 길(`ClaudeStart::from_decision` → `config_from`)로 가짜 홈을 정한다.
    fn start_for(claude: &std::path::Path, folder_exists: bool) -> ClaudeStart {
        let real = RealClaudeRoots::from_os(&ProcessEnv).unwrap();
        let core = ClaudeHome::resolve(RunMode::Test, Some(claude), &MapEnv::default(), real);
        ClaudeStart::from_decision(RunMode::Test, core, &|_| folder_exists)
    }

    /// 시험용 서비스: 가짜 Claude 홈 + 가짜 데이터 폴더(모두 %TEMP% 아래 새 폴더). 실제 `~/.claude` 는 열지 않는다.
    fn fake_service(tag: &str) -> (HookService, PathBuf) {
        // 이 시험 묶음이 끝날 때 정리된다(R-018) — 서비스가 폴더를 쥔 채 돌려지므로 가드 대신 프로세스 끝 청소에 맡긴다
        let base = crate::test_dir::fresh_path("pcdeck-r4t4b-unit", tag);
        crate::test_dir::own(&base);
        let claude = base.join("claude-home");
        std::fs::create_dir_all(&claude).unwrap();
        let cfg = config_from(&start_for(&claude, true), base.join("data"), PathBuf::from(r"C:\fake\install\pcdeck-hook.exe")).unwrap();
        (HookService::new(cfg).unwrap(), claude)
    }

    fn run0(svc: &HookService, c: ClaudeCommand) -> Result<Value, CoreError> {
        run(svc, c, None)
    }

    /// T5a ⑤: 서비스 설정은 시작 결정에서만 나온다 — 시험 모드 표시·폴더가 그대로 이어지고, 폴더가 없으면 서비스가 없다.
    #[test]
    fn config_comes_from_the_start_decision() {
        let claude = std::env::temp_dir().join(format!("pcdeck-r4t5a-unit-cfg-{}", std::process::id())).join("claude-home");
        let cfg = config_from(&start_for(&claude, true), PathBuf::from(r"C:\fake\data"), PathBuf::from(r"C:\fake\pcdeck-hook.exe")).unwrap();
        assert_eq!(cfg.home.dir(), claude.as_path());
        assert!(cfg.plan.test_mode_arg, "시험 모드 결정 → 중계기 인자 --test-mode");
        assert_eq!(config_from(&start_for(&claude, false), PathBuf::new(), PathBuf::new()).err(), Some("folder_missing"));
        let src = include_str!("claude_job.rs");
        let code: String = src.lines().take_while(|l| !l.starts_with("#[cfg(test)]")).filter(|l| !l.trim_start().starts_with("//")).collect();
        assert!(!code.contains("env::args") && !code.contains("arg_from") && !code.contains("RunMode::detect"), "명령줄을 직접 읽지 않는다");
    }

    /// T5a ②: `claude.hook_status.signal` — 연결 전 not_connected, 연결 뒤 수신기 꺼짐 = not_receiving, 활동 5분 + 신호 0 = silent,
    /// 신호 있음 = receiving + 마지막 시각. 신호 사실이 없으면 `signal:null`.
    #[test]
    fn hook_status_carries_signal_verdict() {
        let (svc, claude) = fake_service("signal");
        std::fs::write(claude.join("settings.json"), "{}\n").unwrap();
        let status = |sig: Option<SignalInput>| ok(run(&svc, command(r#"{"v":1,"id":1,"cmd":"claude.hook_status"}"#), sig));
        let verdict = |v: &Value| v.get("signal").and_then(|s| s.get("verdict")).and_then(Value::as_str).map(str::to_owned);
        assert!(status(None).get("signal").is_some_and(Value::is_null), "사실 없음 → signal:null");
        let now = pcdeck_core::now_ms();
        let quiet = SignalInput { facts: HookSignalFacts { activity_after_ms: Some(now - SILENT_AFTER_MS - 1_000), ..Default::default() }, receiving: true };
        assert_eq!(verdict(&status(Some(quiet))).as_deref(), Some("not_connected"));

        let pv = ok(run0(&svc, command(r#"{"v":1,"id":2,"cmd":"claude.hook_preview","args":{"action":"install"}}"#)));
        let token = pv.get("token").and_then(Value::as_str).unwrap().to_owned();
        ok(run0(&svc, command(&format!(r#"{{"v":1,"id":3,"cmd":"claude.hook_install","args":{{"token":"{token}"}}}}"#))));
        assert_eq!(verdict(&status(Some(quiet))).as_deref(), Some("silent"));
        assert_eq!(verdict(&status(Some(SignalInput { receiving: false, ..quiet }))).as_deref(), Some("not_receiving"));
        let fine = SignalInput { facts: HookSignalFacts { last_hook_ms: Some(now - 60_000), ..Default::default() }, receiving: true };
        let st = status(Some(fine));
        assert_eq!(verdict(&st).as_deref(), Some("receiving"));
        let sig = st.get("signal").unwrap();
        assert_eq!(sig.get("last_hook_ms").and_then(Value::as_i64), Some(now - 60_000));
        assert_eq!(sig.get("silent_after_min").and_then(Value::as_i64), Some(5));
        assert!(sig.get("now_ms").and_then(Value::as_i64).is_some_and(|n| n >= now));
    }

    fn command(text: &str) -> ClaudeCommand {
        ClaudeRequest::decode(text).unwrap().unwrap().command
    }

    fn ok(v: Result<Value, CoreError>) -> Value {
        v.unwrap_or_else(|e| panic!("오류 응답: {e:?}"))
    }

    #[test]
    fn plan_has_eight_events_and_test_mode_arg_only_in_test() {
        assert_eq!(plan(RunMode::Production).events.len(), 8);
        assert!(!plan(RunMode::Production).test_mode_arg && plan(RunMode::Test).test_mode_arg);
    }

    #[test]
    fn unavailable_status_has_no_home() {
        let v = unavailable_status();
        assert_eq!(v.get("claude_home_found").and_then(Value::as_bool), Some(false));
        assert_eq!(v.get("state").and_then(Value::as_str), Some("unavailable"));
    }

    /// 상태 → 미리보기 → 연결 → 상태 → 해제 미리보기 → 해제 — 화면이 쓰는 순서 그대로, 가짜 홈에서.
    #[test]
    fn status_preview_install_remove_round_trip_on_a_fake_home() {
        let (svc, claude) = fake_service("round");
        let original = "{\n  \"env\": {\"SECRET_LIKE\": \"sk-ant-fake-canary-0123456789abcdef\"},\n  \"model\": \"x\"\n}\n";
        std::fs::write(claude.join("settings.json"), original).unwrap();

        let st = ok(run0(&svc, command(r#"{"v":1,"id":1,"cmd":"claude.hook_status"}"#)));
        assert_eq!(st.get("claude_home_found").and_then(Value::as_bool), Some(true));
        assert_eq!(st.get("state").and_then(Value::as_str), Some("not_installed"));

        let pv = ok(run0(&svc, command(r#"{"v":1,"id":2,"cmd":"claude.hook_preview","args":{"action":"install"}}"#)));
        let shown = json::to_string(&pv);
        assert!(!shown.contains("sk-ant-fake-canary"), "차이 응답에 사용자 설정의 다른 줄(비밀 모양 값)이 없다");
        assert!(!shown.contains("\"model\""), "차이 응답에는 우리가 더하는 줄만 있다");
        assert_eq!(pv.get("changes").and_then(Value::as_bool), Some(true));
        let token = pv.get("token").and_then(Value::as_str).unwrap().to_owned();

        let done = ok(run0(&svc, command(&format!(r#"{{"v":1,"id":3,"cmd":"claude.hook_install","args":{{"token":"{token}"}}}}"#))));
        assert_eq!(done.get("result").and_then(Value::as_str), Some("installed"));
        let st2 = ok(run0(&svc, command(r#"{"v":1,"id":4,"cmd":"claude.hook_status"}"#)));
        assert_eq!(st2.get("state").and_then(Value::as_str), Some("installed"));

        let pv2 = ok(run0(&svc, command(r#"{"v":1,"id":5,"cmd":"claude.hook_preview","args":{"action":"remove"}}"#)));
        assert_eq!(pv2.get("branch").and_then(Value::as_str), Some("byte_identical"));
        let token2 = pv2.get("token").and_then(Value::as_str).unwrap().to_owned();
        let gone = ok(run0(&svc, command(&format!(r#"{{"v":1,"id":6,"cmd":"claude.hook_remove","args":{{"token":"{token2}"}}}}"#))));
        assert_eq!(gone.get("result").and_then(Value::as_str), Some("byte_identical"));
        assert_eq!(std::fs::read(claude.join("settings.json")).unwrap(), original.as_bytes(), "해제 뒤 바이트 동일");
        let events: Vec<&str> = EVENTS.lock().unwrap().iter().map(|e| e.0).collect();
        assert!(events.contains(&"install") && events.contains(&"remove"), "{events:?}");
    }

    #[test]
    fn install_needs_a_live_token() {
        let (svc, _claude) = fake_service("token");
        let e = run0(&svc, command(r#"{"v":1,"id":1,"cmd":"claude.hook_install","args":{"token":"hk1-1"}}"#)).unwrap_err();
        assert_eq!(e.code.as_str(), "PREVIEW_EXPIRED");
    }
}
