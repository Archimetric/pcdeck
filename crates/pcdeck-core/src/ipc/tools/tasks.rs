//! IF-09 `tools.tasks.*` (03 §5.10 "도구" 행 — `tools.tasks.list`, `tools.tasks.action(task_id, action, preview_token, risk_token?)`,
//! `[R12-T2]` `tools.tasks.revert_preview(change_id)`·`tools.tasks.revert(change_id, preview_token?)`). **대시보드 전용**: 막대·패널 쪽 해석기는
//! `tools.*` 를 [`super::gate`] 로 엔진 전에 `LOCAL_REFUSED` 거부한다.
//!
//! | 명령 | 인자 | 응답 `ok` |
//! |---|---|---|
//! | `tools.tasks.list` | 없음 | [`crate::tools::tasks::payload::list_value`] — `{preview_token, expires_at_ms, tasks[], deleted[], truncated, folders_failed, unseen_note, vault_files, vault_text}`. 목록 전에 돌고 있는 변경이 없으면 남은 `pending` 행을 확정한다(M-10) |
//! | `tools.tasks.action` | `task_id` · `action`(`run`·`stop`·`enable`·`disable`·`delete`) · `preview_token` · `risk_token?`(예약 작업 동작은 모두 주의 등급이라 받지 않는다 — `null` 만) | [`crate::tools::tasks::payload::outcome_value`] |
//! | `tools.tasks.revert_preview` | `change_id`(삭제 행) | [`crate::tools::tasks::payload::preview_result_value`] — `{ready, preview{change_id, preview_token, expires_at_ms, name, actions[], confirm_text}, outcome}` |
//! | `tools.tasks.revert` | `change_id` · `preview_token?`(삭제 행이면 꼭, 켜기·끄기 행이면 없이) | `outcome_value` — `result`·`reason`·`original_state` |
//!
//! 모르는 인자(`elevated_read` 포함 — 취소된 인자)·형식 위반은 `INVALID_REQUEST`. 이 해석기는 `tools.tasks.` 로 시작하는 명령만 맡는다(그 밖은
//! `Ok(None)`) — 다리는 이 해석기를 이 PC 정보 해석기보다 **먼저** 불러야 한다.

use crate::error::{CoreError, ErrorCode};
use crate::i18n::Lang;
use crate::ipc::modes::only_keys;
use crate::ipc::request::{Args, RequestError, envelope};
use crate::json::{Object, Value};
use crate::tools::startup::limits::{DbHandle, run_limited};
use crate::tools::tasks::backend::TasksBackend;
use crate::tools::tasks::payload::{list_value, outcome_value, preview_result_value};
use crate::tools::tasks::{TaskAction, TasksService};
use rusqlite::Connection;
use std::sync::Arc;

const ID_MAX: usize = 64;

/// 해석이 끝난 명령.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum TasksCommand {
    List,
    Action { task_id: String, action: TaskAction, preview_token: String },
    RevertPreview { change_id: i64 },
    Revert { change_id: i64, preview_token: Option<String> },
}

impl TasksCommand {
    pub const NAMES: [&'static str; 4] = ["tools.tasks.list", "tools.tasks.action", "tools.tasks.revert_preview", "tools.tasks.revert"];

    pub fn name(&self) -> &'static str {
        match self {
            TasksCommand::List => "tools.tasks.list",
            TasksCommand::Action { .. } => "tools.tasks.action",
            TasksCommand::RevertPreview { .. } => "tools.tasks.revert_preview",
            TasksCommand::Revert { .. } => "tools.tasks.revert",
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct TasksRequest {
    pub id: i64,
    pub command: TasksCommand,
}

/// `tools.tasks.` 로 시작하는 이름인가(대소문자 무시).
pub fn is_tasks_family(cmd: &str) -> bool {
    const P: &[u8] = b"tools.tasks.";
    cmd.as_bytes().get(..P.len()).is_some_and(|p| p.eq_ignore_ascii_case(P))
}

impl TasksRequest {
    pub fn decode(text: &str) -> Result<Option<TasksRequest>, RequestError> {
        let (id, cmd, args) = envelope(text)?;
        Self::from_args(id, &cmd, &args)
    }

    pub fn from_parts(id: i64, cmd: &str, args: Object) -> Result<Option<TasksRequest>, RequestError> {
        Self::from_args(id, cmd, &Args(args))
    }

    fn from_args(id: i64, cmd: &str, args: &Object) -> Result<Option<TasksRequest>, RequestError> {
        if !is_tasks_family(cmd) {
            return Ok(None);
        }
        let command = parse(cmd, args).map_err(|error| RequestError { id: Some(id), error })?;
        Ok(Some(TasksRequest { id, command }))
    }
}

fn text(args: &Object, key: &str) -> Result<String, CoreError> {
    match args.get(key) {
        Some(Value::String(s)) if !s.is_empty() && s.len() <= ID_MAX => Ok(s.clone()),
        _ => Err(CoreError::invalid_msg(crate::i18n::Msg::new("request.short_string").with("key", key.to_string()))),
    }
}

fn change_id(args: &Object) -> Result<i64, CoreError> {
    args.get("change_id").and_then(Value::as_i64).filter(|n| *n >= 1).ok_or_else(|| CoreError::invalid_text("request.change_id_int"))
}

fn parse(cmd: &str, args: &Object) -> Result<TasksCommand, CoreError> {
    match cmd {
        "tools.tasks.list" => {
            only_keys(args, &[])?;
            Ok(TasksCommand::List)
        }
        "tools.tasks.action" => {
            only_keys(args, &["task_id", "action", "preview_token", "risk_token"])?;
            if !matches!(args.get("risk_token"), None | Some(Value::Null)) {
                return Err(CoreError::invalid_text("request.tasks_no_risk_token"));
            }
            let action = args.get("action").and_then(Value::as_str).and_then(TaskAction::parse).ok_or_else(|| {
                CoreError::invalid_text("request.tasks_action_values")
            })?;
            Ok(TasksCommand::Action { task_id: text(args, "task_id")?, action, preview_token: text(args, "preview_token")? })
        }
        "tools.tasks.revert_preview" => {
            only_keys(args, &["change_id"])?;
            Ok(TasksCommand::RevertPreview { change_id: change_id(args)? })
        }
        "tools.tasks.revert" => {
            only_keys(args, &["change_id", "preview_token"])?;
            let preview_token = match args.get("preview_token") {
                None | Some(Value::Null) => None,
                Some(_) => Some(text(args, "preview_token")?),
            };
            Ok(TasksCommand::Revert { change_id: change_id(args)?, preview_token })
        }
        _ => Err(CoreError::text(ErrorCode::UnsupportedType, "request.unsupported_cmd")),
    }
}

/// 명령 처리 — 부르는 스레드에서 한다(시간 제한 없음 — 앱은 [`handle_limited`]).
pub fn handle<B: TasksBackend>(service: &TasksService<B>, conn: &Connection, command: TasksCommand, now_ms: i64, lang: Lang) -> Result<Value, CoreError> {
    match command {
        TasksCommand::List => {
            // 5분을 넘겨 '결과 모름' 으로 남은 행은 다음 열거에서 실제 상태로 확정한다(M-10). 돌고 있는 변경이 있으면 건너뛴다
            let _ = service.settle_unknown(conn, now_ms);
            Ok(list_value(&service.list(conn, now_ms)?, lang))
        }
        TasksCommand::Action { task_id, action, preview_token } => Ok(outcome_value(&service.action(conn, &task_id, action, &preview_token, now_ms)?, lang)),
        TasksCommand::RevertPreview { change_id } => Ok(preview_result_value(&service.revert_preview(conn, change_id, now_ms)?, lang)),
        TasksCommand::Revert { change_id, preview_token } => Ok(outcome_value(&service.revert(conn, change_id, preview_token.as_deref(), now_ms)?, lang)),
    }
}

/// 시간 제한을 둔 처리(불변식 8 · M-10) — 목록 10초·나머지 30초를 넘으면 `TOOLS_TIMEOUT`, 일은 끝까지 돌아 기록을 확정한다(그동안 다른 변경은
/// 도구 공용 잠금이 `BUSY`).
pub fn handle_limited<B, D>(service: Arc<TasksService<B>>, db: D, command: TasksCommand, now_ms: i64, lang: Lang) -> Result<Value, CoreError>
where
    B: TasksBackend + Send + Sync + 'static,
    D: DbHandle,
{
    let limits = service.limits();
    let limit = if command == TasksCommand::List { limits.list } else { limits.action };
    run_limited(limit, move || handle(&service, db.conn(), command, now_ms, lang))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn decode(s: &str) -> Result<Option<TasksRequest>, RequestError> {
        TasksRequest::decode(s)
    }

    #[test]
    fn parses_the_four_commands() {
        assert_eq!(decode(r#"{"v":1,"id":2,"cmd":"tools.tasks.list"}"#).unwrap().unwrap().command, TasksCommand::List);
        let r = decode(r#"{"v":1,"id":2,"cmd":"tools.tasks.action","args":{"task_id":"a","action":"disable","preview_token":"t"}}"#).unwrap().unwrap();
        assert_eq!(r.command, TasksCommand::Action { task_id: "a".into(), action: TaskAction::Disable, preview_token: "t".into() });
        let r = decode(r#"{"v":1,"id":2,"cmd":"tools.tasks.action","args":{"task_id":"a","action":"run","preview_token":"t","risk_token":null}}"#).unwrap().unwrap();
        assert_eq!(r.command.name(), "tools.tasks.action");
        let r = decode(r#"{"v":1,"id":2,"cmd":"tools.tasks.revert_preview","args":{"change_id":9}}"#).unwrap().unwrap();
        assert_eq!(r.command, TasksCommand::RevertPreview { change_id: 9 });
        let r = decode(r#"{"v":1,"id":2,"cmd":"tools.tasks.revert","args":{"change_id":9,"preview_token":"p"}}"#).unwrap().unwrap();
        assert_eq!(r.command, TasksCommand::Revert { change_id: 9, preview_token: Some("p".into()) });
        let r = decode(r#"{"v":1,"id":2,"cmd":"tools.tasks.revert","args":{"change_id":9}}"#).unwrap().unwrap();
        assert_eq!(r.command, TasksCommand::Revert { change_id: 9, preview_token: None });
        assert_eq!(decode(r#"{"v":1,"id":2,"cmd":"tools.apps.list"}"#).unwrap(), None);
    }

    #[test]
    fn bad_arguments_are_invalid() {
        for (cmd, args) in [
            ("tools.tasks.list", r#"{"elevated_read":true}"#),
            ("tools.tasks.action", r#"{"task_id":"a","action":"runex","preview_token":"t"}"#),
            ("tools.tasks.action", r#"{"task_id":"a","action":"run","preview_token":"t","risk_token":"r"}"#),
            ("tools.tasks.action", r#"{"task_id":"a","action":"run"}"#),
            ("tools.tasks.action", r#"{"task_id":"","action":"run","preview_token":"t"}"#),
            ("tools.tasks.action", r#"{"task_id":"a","action":"run","preview_token":"t","path":"\\Mine"}"#),
            ("tools.tasks.revert", r#"{"change_id":0}"#),
            ("tools.tasks.revert", r#"{"change_id":"3"}"#),
            ("tools.tasks.revert", r#"{"change_id":3,"preview_token":5}"#),
            ("tools.tasks.revert_preview", r#"{"change_id":3,"x":1}"#),
        ] {
            let e = decode(&format!(r#"{{"v":1,"id":1,"cmd":"{cmd}","args":{args}}}"#)).unwrap_err();
            assert_eq!(e.error.code, ErrorCode::InvalidRequest, "{cmd} {args}");
        }
        let e = decode(r#"{"v":1,"id":1,"cmd":"tools.tasks.create","args":{}}"#).unwrap_err();
        assert_eq!(e.error.code, ErrorCode::UnsupportedType, "작업 만들기·편집 명령은 없다(§8)");
    }
}
