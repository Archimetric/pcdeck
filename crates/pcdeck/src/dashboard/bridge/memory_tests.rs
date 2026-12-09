//! 다리의 메모리 명령 (R-042 — `memory.claude_sessions`) — 막대·패널 해석기보다 먼저 가르는 순서, 발표 모드 읽기(화면 스레드, 작업에 실림),
//! 모르는 `memory.*`·인자 거부, 실제 조회기로 한 바퀴(이 PC 읽기만 — Claude Code 가 없어도 모양만 본다).

use super::*;
use pcdeck_core::json::{self, Value};

/// 모드 엔진·R1 명령을 부르면 안 되는 호스트 + 발표 모드 값(`None` = 재정의하지 않은 호스트).
struct Present(Option<bool>);

impl Host for Present {
    fn mode_engine(&mut self) -> Result<Arc<Engine>, CoreError> {
        panic!("메모리 시험은 모드 엔진을 부르지 않는다")
    }
    fn overview(&mut self) -> Result<Overview, CoreError> {
        panic!("메모리 시험은 R1 명령을 부르지 않는다")
    }
    fn processes_top(&mut self, _: usize) -> Result<Payload, CoreError> {
        panic!("메모리 시험은 R1 명령을 부르지 않는다")
    }
    fn config_get(&mut self, _: Option<&[String]>) -> Result<Vec<SettingEntry>, CoreError> {
        panic!("메모리 시험은 R1 명령을 부르지 않는다")
    }
    fn config_set(&mut self, _: &str, _: &str) -> Result<SettingEntry, CoreError> {
        panic!("메모리 시험은 R1 명령을 부르지 않는다")
    }
    fn diagnostics(&mut self) -> Result<Payload, CoreError> {
        panic!("메모리 시험은 R1 명령을 부르지 않는다")
    }
    fn safemode_clear(&mut self) -> Result<bool, CoreError> {
        panic!("메모리 시험은 R1 명령을 부르지 않는다")
    }
    fn subscribe_overview(&mut self) {
        panic!("메모리 시험은 R1 명령을 부르지 않는다")
    }
    fn presentation_active(&mut self) -> bool {
        self.0.unwrap_or(true)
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

#[test]
fn claude_sessions_goes_to_the_worker_with_the_presentation_value() {
    for shown in [false, true] {
        match route(&text(31, "memory.claude_sessions", ""), &mut Present(Some(!shown))) {
            Routed::Mode(job) => {
                assert_eq!((job.id(), job.command_name()), (31, "memory.claude_sessions"));
                assert!(matches!(job.command, JobCommand::Memory(MemoryCommand::ClaudeSessions, m) if m == !shown));
            }
            _ => panic!("작업 스레드로 가야 한다"),
        }
    }
    // 재정의하지 않은 호스트 = 가리는 쪽
    let Routed::Mode(job) = route(&text(32, "memory.claude_sessions", ""), &mut Present(None)) else { panic!("작업") };
    assert!(matches!(job.command, JobCommand::Memory(_, true)));
}

#[test]
fn unknown_memory_commands_and_arguments_are_rejected_in_the_bridge() {
    for cmd in ["memory.anything", "memory.trim", "memory.kill", "MEMORY.CLAUDE_SESSIONS", "memory."] {
        let Routed::Reply(out) = route(&text(1, cmd, ""), &mut Present(Some(false))) else { panic!("{cmd}: 작업이 되면 안 된다") };
        assert_eq!(code_of(&out), "UNSUPPORTED_TYPE", "{cmd}");
    }
    let Routed::Reply(out) = route(&text(2, "memory.claude_sessions", r#"{"pid":4}"#), &mut Present(Some(false))) else { panic!("인자 거부") };
    assert_eq!(code_of(&out), "INVALID_REQUEST");
    assert_eq!(parsed(&out).get("id").and_then(Value::as_i64), Some(2));
}

/// 실제 조회기로 한 바퀴(이 PC 읽기만): 응답 모양, 발표 모드면 이름이 모두 가려짐.
#[test]
fn claude_sessions_through_the_bridge_on_this_pc() {
    let shown = parsed(&handle(&text(41, "memory.claude_sessions", ""), &mut Present(Some(false))));
    let ok = shown.get("ok").unwrap_or_else(|| panic!("{shown:?}"));
    for key in ["ts_ms", "masked", "claude_process_count", "sessions", "duplicates"] {
        assert!(ok.get(key).is_some(), "{key}");
    }
    assert_eq!(ok.get("masked").and_then(Value::as_bool), Some(false));
    for s in ok.get("sessions").and_then(Value::as_array).unwrap() {
        for key in [
            "pid", "started_ms", "commit_bytes", "total_commit_bytes", "descendant_count", "descendant_commit_bytes", "descendant_unreadable_count",
            "unverified_child_count", "nested_claude_count", "kinds",
        ] {
            assert!(s.get(key).is_some(), "{key}");
        }
    }
    let hidden = parsed(&handle(&text(42, "memory.claude_sessions", ""), &mut Present(Some(true))));
    let ok = hidden.get("ok").unwrap();
    assert_eq!(ok.get("masked").and_then(Value::as_bool), Some(true));
    for d in ok.get("duplicates").and_then(Value::as_array).unwrap() {
        assert_eq!(d.get("label").and_then(Value::as_str), Some("●●●"));
    }
}
