//! IF-09 메모리 명령 (원장 R-042 — 03 §5.10 "메모리" 행) — Claude Code 세션 묶음 보기. **대시보드 전용**(F-00.18): 막대·패널·시험 제어
//! 쪽 해석기에서 `memory.*` 가 들어오면 [`super::tools::gate`] 가 엔진 전에 `LOCAL_REFUSED` 로 거부한다(접두어로 판정 — 앞으로 생길 이름 포함).
//! 기기 간 메시지 처리기에는 이 이름이 없다.
//!
//! | 명령 | 인자 | 응답 `ok` |
//! |---|---|---|
//! | `memory.claude_sessions` | 없음 | 아래 모양 ([`crate::collector::sessions::ClaudeSessions::to_value`]) |
//!
//! ```text
//! {
//!   ts_ms: i64,                          // 읽은 시각(Unix ms)
//!   masked: bool,                        // 발표 모드 — 참이면 모든 name·label 이 "●●●"(숫자는 그대로)
//!   claude_process_count: i64,           // claude.exe 전체 수(안쪽 claude.exe 포함)
//!   sessions: [{                         // 시작 시각 오래된 순(모르면 뒤), 같으면 pid 순
//!     pid: u32,
//!     started_ms: i64|null,              // 생성 시각(Unix ms)
//!     commit_bytes: i64|null,            // 본체 커밋 차지(개인 메모리). 읽을 수 없으면 null
//!     total_commit_bytes: i64,           // 본체(null=0) + 자손 합
//!     descendant_count: i64,             // 귀속된 자손 수(읽을 수 없는 것 포함, 끝난 것 제외)
//!     descendant_commit_bytes: i64,
//!     descendant_unreadable_count: i64,
//!     unverified_child_count: i64,       // 부모로 적혔지만 생성 시각을 비교할 수 없어 귀속하지 않은 수
//!     nested_claude_count: i64,          // 이 세션 안에서 뜬 claude.exe(따로 세션을 만들지 않음)
//!     kinds: [{ name: string, source: "label"|"exe", process_count: i64, commit_bytes: i64, unreadable_count: i64 }]
//!                                        // 커밋 큰 순, 같으면 label 먼저·이름 순. source=label = MCP 서버 등 이름 조각, exe = 실행 파일 이름(소문자)
//!   }],
//!   duplicates: [{ label: string, process_count: i64, session_count: i64, total_commit_bytes: i64 }]
//!                                        // 같은 이름 조각이 2개 이상 세션에 따로 떠 있는 것. 합계 큰 순, 같으면 이름 순
//! }
//! ```
//!
//! 읽기 전용이다 — 종료·작업 집합 줄이기·설정 변경 없음, 관리자 권한 없음. 명령줄 원문은 응답·오류·DB·로그 어디에도 없다(이름 조각만 —
//! `collector/sessions/label.rs`). 응답 값은 DB·`event_log` 에 쓰지 않는다(이 처리기는 DB 손잡이를 받지 않는다). 프로세스 목록 자체를 못 읽으면
//! `INTERNAL`("프로세스 목록을 읽지 못했습니다"). 모르는 `memory.*` 는 `UNSUPPORTED_TYPE`, 인자가 있으면 `INVALID_REQUEST`.

use super::modes::only_keys;
use super::request::{Args, RequestError, envelope};
use crate::collector::sessions;
use crate::error::{CoreError, ErrorCode};
use crate::json::{Object, Value};

/// 프로세스 목록을 못 읽었을 때의 문구(경로·값 없음).
pub const READ_FAILED: &str = crate::i18n::table::resp_request::MEMORY_READ_FAILED.ko;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum MemoryCommand {
    ClaudeSessions,
}

impl MemoryCommand {
    pub const NAMES: [&'static str; 1] = ["memory.claude_sessions"];

    pub fn name(&self) -> &'static str {
        match self {
            MemoryCommand::ClaudeSessions => "memory.claude_sessions",
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct MemoryRequest {
    pub id: i64,
    pub command: MemoryCommand,
}

/// `memory.` 로 시작하는 명령 이름인가(대소문자 무시 — 문지기가 닫는 쪽으로 판정하도록).
pub fn is_memory_family(cmd: &str) -> bool {
    cmd.as_bytes().get(..7).is_some_and(|p| p.eq_ignore_ascii_case(b"memory."))
}

impl MemoryRequest {
    /// 다른 묶음이면 `Ok(None)`, `memory.` 인데 모르는 명령·인자 오류면 `UNSUPPORTED_TYPE`·`INVALID_REQUEST`.
    pub fn decode(text: &str) -> Result<Option<MemoryRequest>, RequestError> {
        let (id, cmd, args) = envelope(text)?;
        Self::from_args(id, &cmd, &args)
    }

    /// 다리가 봉투를 한 번만 풀고 넘기는 길(`tools` 와 같다).
    pub fn from_parts(id: i64, cmd: &str, args: Object) -> Result<Option<MemoryRequest>, RequestError> {
        Self::from_args(id, cmd, &Args(args))
    }

    fn from_args(id: i64, cmd: &str, args: &Object) -> Result<Option<MemoryRequest>, RequestError> {
        if !is_memory_family(cmd) {
            return Ok(None);
        }
        let command = parse(cmd, args).map_err(|error| RequestError { id: Some(id), error })?;
        Ok(Some(MemoryRequest { id, command }))
    }
}

fn parse(cmd: &str, args: &Object) -> Result<MemoryCommand, CoreError> {
    let command = match cmd {
        "memory.claude_sessions" => MemoryCommand::ClaudeSessions,
        _ => return Err(CoreError::text(ErrorCode::UnsupportedType, "request.unsupported_cmd")),
    };
    only_keys(args, &[])?;
    Ok(command)
}

/// 명령 처리 — 부르는 스레드에서 이 PC 를 읽는다(대시보드 작업 스레드). `masked` = 발표 모드가 켜져 있는가(모르면 참).
pub fn handle(command: MemoryCommand, masked: bool) -> Result<Value, CoreError> {
    match command {
        MemoryCommand::ClaudeSessions => sessions::snapshot_now()
            .map(|s| s.to_value(masked))
            .map_err(|_| CoreError::text(ErrorCode::Internal, crate::i18n::table::resp_request::MEMORY_READ_FAILED.key)),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_the_one_command_and_rejects_others_and_arguments() {
        let r = MemoryRequest::decode(r#"{"v":1,"id":3,"cmd":"memory.claude_sessions"}"#).unwrap().unwrap();
        assert_eq!((r.id, r.command.name()), (3, MemoryCommand::NAMES[0]));
        assert!(MemoryRequest::decode(r#"{"v":1,"id":3,"cmd":"memory.claude_sessions","args":{}}"#).unwrap().is_some());
        assert_eq!(MemoryRequest::decode(r#"{"v":1,"id":1,"cmd":"modes.list"}"#).unwrap(), None);
        for cmd in ["memory.anything", "memory.claude_sessions.x", "MEMORY.CLAUDE_SESSIONS", "memory.", "memory.trim", "memory.kill"] {
            let e = MemoryRequest::decode(&format!(r#"{{"v":1,"id":1,"cmd":"{cmd}"}}"#)).unwrap_err();
            assert_eq!((e.id, e.error.code), (Some(1), ErrorCode::UnsupportedType), "{cmd}");
        }
        let e = MemoryRequest::decode(r#"{"v":1,"id":2,"cmd":"memory.claude_sessions","args":{"pid":4}}"#).unwrap_err();
        assert_eq!((e.id, e.error.code), (Some(2), ErrorCode::InvalidRequest));
    }

    #[test]
    fn family_is_by_prefix_ignoring_case() {
        for yes in ["memory.claude_sessions", "memory.", "MEMORY.x", "Memory.Trim"] {
            assert!(is_memory_family(yes), "{yes}");
        }
        for no in ["memory", "memoryx.a", "mem.a", "tools.memory.x", "", "메모리.a"] {
            assert!(!is_memory_family(no), "{no}");
        }
    }

    /// 이 PC 읽기만 — 모양과 발표 모드 가림.
    #[test]
    fn handle_reads_this_pc_and_masks_in_presentation() {
        let v = handle(MemoryCommand::ClaudeSessions, false).unwrap();
        assert_eq!(v.get("masked").and_then(Value::as_bool), Some(false));
        assert!(v.get("sessions").and_then(Value::as_array).is_some());
        let v = handle(MemoryCommand::ClaudeSessions, true).unwrap();
        assert_eq!(v.get("masked").and_then(Value::as_bool), Some(true));
        for s in v.get("sessions").unwrap().as_array().unwrap() {
            for k in s.get("kinds").unwrap().as_array().unwrap() {
                assert_eq!(k.get("name").and_then(Value::as_str), Some(sessions::MASK));
            }
        }
    }
}
