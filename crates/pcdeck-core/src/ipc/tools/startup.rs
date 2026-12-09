//! IF-09 `tools.startup.*` (03 §5.10 "도구" 행 — `tools.startup.list/set(entry_id, enabled, preview_token)`, `tools.startup.open_location(entry_id)`,
//! `tools.startup.revert(change_id)` `[R12-T1b]`). **대시보드 전용**: 막대·패널 쪽 해석기는 `tools.*` 를 [`super::gate`] 로 엔진 전에
//! `LOCAL_REFUSED` 거부한다(새 명령도 `tools.` 묶음이라 자동으로 같다).
//!
//! | 명령 | 인자 | 응답 `ok` |
//! |---|---|---|
//! | `tools.startup.list` | 없음 | [`crate::tools::startup::payload::list_value`] — `{preview_token, expires_at_ms, entries[], sources[]}`. 목록 전에 돌고 있는 변경이 없으면 남은 `pending` 행을 확정한다(M-10 "다음 열거에서 확정"). 항목의 `memory_bytes`(R13 T-C D-12)는 앱이 넘긴 수집기 표본으로 채운다([`handle_limited_with_memory`]) |
//! | `tools.startup.set` | `entry_id`(문자열 ≤64) · `enabled`(참/거짓) · `preview_token`(문자열 ≤64) | [`crate::tools::startup::payload::outcome_value`] |
//! | `tools.startup.open_location` | `entry_id` | `{opened:true}` |
//! | `tools.startup.revert` | `change_id`(1 이상 정수 — 이 도구의 적용 행) | `outcome_value` — `result` `ok`/`not_applied`/`failed`, `reason`(실행하지 않은 이유), `original_state` `reverted`/`revert_failed` |
//!
//! 모르는 인자·형식 위반은 `INVALID_REQUEST`. 이 해석기는 `tools.startup.` 로 시작하는 명령만 맡는다(그 밖은 `Ok(None)`) — 다리는 이
//! 해석기를 [`super::ToolsRequest`](이 PC 정보) **보다 먼저** 불러야 한다(그쪽은 `tools.startup.*` 를 `UNSUPPORTED_TYPE` 으로 돌려준다).
//!
//! 시간 제한(불변식 8 · M-10): 앱은 [`handle_limited`] 를 부른다 — 목록 10초·나머지 30초를 넘으면 `TOOLS_TIMEOUT`, 일은 끝까지 돌아 기록을 확정한다.

use crate::error::CoreError;
use crate::i18n::Lang;
use crate::ipc::modes::only_keys;
use crate::ipc::request::{Args, RequestError, envelope};
use crate::json::{Object, Value};
use crate::model::ProcessSnapshot;
use crate::tools::startup::StartupService;
use crate::tools::startup::backend::StartupBackend;
use crate::tools::startup::limits::{DbHandle, run_limited};
use crate::tools::startup::payload::{list_value, outcome_value};
use rusqlite::Connection;
use std::sync::Arc;

const ID_MAX: usize = 64;

/// 해석이 끝난 명령.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum StartupCommand {
    List,
    Set { entry_id: String, enabled: bool, preview_token: String },
    OpenLocation { entry_id: String },
    Revert { change_id: i64 },
}

impl StartupCommand {
    pub const NAMES: [&'static str; 4] = ["tools.startup.list", "tools.startup.set", "tools.startup.open_location", "tools.startup.revert"];

    pub fn name(&self) -> &'static str {
        match self {
            StartupCommand::List => "tools.startup.list",
            StartupCommand::Set { .. } => "tools.startup.set",
            StartupCommand::OpenLocation { .. } => "tools.startup.open_location",
            StartupCommand::Revert { .. } => "tools.startup.revert",
        }
    }

    /// DB 를 쓰는 명령인가(다리가 DB 연결을 열지 고르는 데 쓴다). 목록도 남은 `pending` 행을 확정할 수 있어 쓴다.
    pub fn writes(&self) -> bool {
        matches!(self, StartupCommand::Set { .. } | StartupCommand::Revert { .. } | StartupCommand::List)
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct StartupRequest {
    pub id: i64,
    pub command: StartupCommand,
}

/// `tools.startup.` 로 시작하는 이름인가(대소문자 무시).
pub fn is_startup_family(cmd: &str) -> bool {
    const P: &[u8] = b"tools.startup.";
    cmd.as_bytes().get(..P.len()).is_some_and(|p| p.eq_ignore_ascii_case(P))
}

impl StartupRequest {
    pub fn decode(text: &str) -> Result<Option<StartupRequest>, RequestError> {
        let (id, cmd, args) = envelope(text)?;
        Self::from_args(id, &cmd, &args)
    }

    pub fn from_parts(id: i64, cmd: &str, args: Object) -> Result<Option<StartupRequest>, RequestError> {
        Self::from_args(id, cmd, &Args(args))
    }

    fn from_args(id: i64, cmd: &str, args: &Object) -> Result<Option<StartupRequest>, RequestError> {
        if !is_startup_family(cmd) {
            return Ok(None);
        }
        let command = parse(cmd, args).map_err(|error| RequestError { id: Some(id), error })?;
        Ok(Some(StartupRequest { id, command }))
    }
}

fn text(args: &Object, key: &str) -> Result<String, CoreError> {
    match args.get(key) {
        Some(Value::String(s)) if !s.is_empty() && s.len() <= ID_MAX => Ok(s.clone()),
        _ => Err(CoreError::invalid_msg(crate::i18n::Msg::new("request.short_string").with("key", key.to_string()))),
    }
}

fn parse(cmd: &str, args: &Object) -> Result<StartupCommand, CoreError> {
    match cmd {
        "tools.startup.list" => {
            only_keys(args, &[])?;
            Ok(StartupCommand::List)
        }
        "tools.startup.set" => {
            only_keys(args, &["entry_id", "enabled", "preview_token"])?;
            let enabled = args.get("enabled").and_then(Value::as_bool).ok_or_else(|| CoreError::invalid_text("request.enabled_bool"))?;
            Ok(StartupCommand::Set { entry_id: text(args, "entry_id")?, enabled, preview_token: text(args, "preview_token")? })
        }
        "tools.startup.open_location" => {
            only_keys(args, &["entry_id"])?;
            Ok(StartupCommand::OpenLocation { entry_id: text(args, "entry_id")? })
        }
        "tools.startup.revert" => {
            only_keys(args, &["change_id"])?;
            let change_id =
                args.get("change_id").and_then(Value::as_i64).filter(|n| *n >= 1).ok_or_else(|| CoreError::invalid_text("request.change_id_int"))?;
            Ok(StartupCommand::Revert { change_id })
        }
        _ => Err(CoreError::text(crate::error::ErrorCode::UnsupportedType, "request.unsupported_cmd")),
    }
}

/// 명령 처리 — 부르는 스레드에서 열거·쓰기를 한다(시간 제한 없음 — 앱은 [`handle_limited`]). `lang` = 응답 문구 언어.
pub fn handle<B: StartupBackend>(
    service: &StartupService<B>,
    conn: &Connection,
    command: StartupCommand,
    now_ms: i64,
    lang: Lang,
) -> Result<Value, CoreError> {
    handle_with_memory(service, conn, command, now_ms, lang, None)
}

/// [`handle`] + 목록의 메모리 칸(R13 T-C D-12). `procs` = 메모리 표시와 같은 수집기 표본(앱이 화면 스레드에서 떠서 넘긴다). `None` 이면 칸은 모두 `null`.
pub fn handle_with_memory<B: StartupBackend>(
    service: &StartupService<B>,
    conn: &Connection,
    command: StartupCommand,
    now_ms: i64,
    lang: Lang,
    procs: Option<&ProcessSnapshot>,
) -> Result<Value, CoreError> {
    match command {
        StartupCommand::List => {
            // 5분을 넘겨 '결과 모름' 으로 남은 행은 다음 열거에서 실제 값으로 확정한다(M-10). 돌고 있는 변경이 있으면 건너뛴다
            let _ = service.settle_unknown(conn, now_ms);
            let mut view = service.list(now_ms)?;
            if let Some(p) = procs {
                service.attach_memory(&mut view, p);
            }
            Ok(list_value(&view, lang))
        }
        StartupCommand::Set { entry_id, enabled, preview_token } => {
            Ok(outcome_value(&service.set(conn, &entry_id, enabled, &preview_token, now_ms)?, lang))
        }
        StartupCommand::OpenLocation { entry_id } => {
            service.open_location(&entry_id, now_ms)?;
            Ok(Value::object([("opened", Value::from(true))]))
        }
        StartupCommand::Revert { change_id } => Ok(outcome_value(&service.revert(conn, change_id, now_ms)?, lang)),
    }
}

/// 시간 제한을 둔 처리(불변식 8 · M-10) — 앱의 대시보드 작업이 부른다. 일은 새 스레드에서 자기 DB 손잡이(`db`)로 돌고, 이 함수는 목록이면
/// [`crate::tools::startup::Limits::list`](10초), 나머지는 [`crate::tools::startup::Limits::action`](30초)까지만 기다린다. 넘으면 `TOOLS_TIMEOUT`
/// — 일은 멈추지 않고 끝나면 기록을 확정한다(그동안 다른 변경은 서비스 잠금이 `BUSY`).
pub fn handle_limited<B, D>(service: Arc<StartupService<B>>, db: D, command: StartupCommand, now_ms: i64, lang: Lang) -> Result<Value, CoreError>
where
    B: StartupBackend + Send + Sync + 'static,
    D: DbHandle,
{
    handle_limited_with_memory(service, db, command, now_ms, lang, None)
}

/// [`handle_limited`] + 목록의 메모리 칸([`handle_with_memory`]).
pub fn handle_limited_with_memory<B, D>(
    service: Arc<StartupService<B>>,
    db: D,
    command: StartupCommand,
    now_ms: i64,
    lang: Lang,
    procs: Option<ProcessSnapshot>,
) -> Result<Value, CoreError>
where
    B: StartupBackend + Send + Sync + 'static,
    D: DbHandle,
{
    let limits = service.limits();
    let limit = if command == StartupCommand::List { limits.list } else { limits.action };
    run_limited(limit, move || handle_with_memory(&service, db.conn(), command, now_ms, lang, procs.as_ref()))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::error::ErrorCode;

    #[test]
    fn parses_the_three_commands() {
        let r = StartupRequest::decode(r#"{"v":1,"id":2,"cmd":"tools.startup.list"}"#).unwrap().unwrap();
        assert_eq!(r.command, StartupCommand::List);
        let r = StartupRequest::decode(r#"{"v":1,"id":2,"cmd":"tools.startup.set","args":{"entry_id":"a","enabled":false,"preview_token":"t"}}"#)
            .unwrap()
            .unwrap();
        assert_eq!(r.command, StartupCommand::Set { entry_id: "a".into(), enabled: false, preview_token: "t".into() });
        let r = StartupRequest::decode(r#"{"v":1,"id":2,"cmd":"tools.startup.open_location","args":{"entry_id":"a"}}"#).unwrap().unwrap();
        assert_eq!(r.command.name(), "tools.startup.open_location");
        let r = StartupRequest::decode(r#"{"v":1,"id":2,"cmd":"tools.startup.revert","args":{"change_id":41}}"#).unwrap().unwrap();
        assert_eq!(r.command, StartupCommand::Revert { change_id: 41 });
        assert_eq!(StartupRequest::decode(r#"{"v":1,"id":2,"cmd":"tools.pcinfo.get"}"#).unwrap(), None);
    }

    #[test]
    fn revert_takes_only_a_positive_integer_change_id() {
        for args in [r#"{}"#, r#"{"change_id":0}"#, r#"{"change_id":-3}"#, r#"{"change_id":1.5}"#, r#"{"change_id":"7"}"#, r#"{"change_id":7,"all":true}"#] {
            let e = StartupRequest::decode(&format!(r#"{{"v":1,"id":1,"cmd":"tools.startup.revert","args":{args}}}"#)).unwrap_err();
            assert_eq!(e.error.code, ErrorCode::InvalidRequest, "{args}");
        }
    }

    #[test]
    fn bad_arguments_are_invalid() {
        for args in [
            r#"{"entry_id":"a","enabled":"no","preview_token":"t"}"#,
            r#"{"entry_id":"","enabled":true,"preview_token":"t"}"#,
            r#"{"entry_id":"a","enabled":true}"#,
            r#"{"entry_id":"a","enabled":true,"preview_token":"t","path":"C:\\x"}"#,
            r#"{"entry_id":"a","enabled":true,"preview_token":"t","all_users":true}"#,
        ] {
            let e = StartupRequest::decode(&format!(r#"{{"v":1,"id":1,"cmd":"tools.startup.set","args":{args}}}"#)).unwrap_err();
            assert_eq!(e.error.code, ErrorCode::InvalidRequest, "{args}");
        }
        let e = StartupRequest::decode(r#"{"v":1,"id":1,"cmd":"tools.startup.delete","args":{}}"#).unwrap_err();
        assert_eq!(e.error.code, ErrorCode::UnsupportedType, "삭제 명령은 없다(F-31.3)");
    }
}
