//! IF-09 `tools.apps.*` (03 §5.10 "도구" 행 — `tools.apps.list`, `tools.apps.remove(package_ids[], preview_token, risk_token?)`,
//! `tools.apps.open_store(package_id)`, `[R12-T3]` `tools.apps.confirm_risk(package_ids[], preview_token)`). **대시보드 전용**: 막대·패널 쪽
//! 해석기는 `tools.*` 를 [`super::gate`] 로 엔진 전에 `LOCAL_REFUSED` 거부한다.
//!
//! | 명령 | 인자 | 응답 `ok` |
//! |---|---|---|
//! | `tools.apps.list` | 없음 | [`crate::tools::apps::payload::list_value`] — `{preview_token, expires_at_ms, apps[], removed[], running_checked, reverted_now, undo_text, close_text, warn_text, store_button_text}`. 목록 전에 돌고 있는 변경이 없으면 남은 `pending` 행을 확정한다(M-10) |
//! | `tools.apps.confirm_risk` | `package_ids`(문자열 배열 1~64) · `preview_token` | `{risk_token}` — 위험 경고 창 [실행] 만 부른다(요청한 앱 중 재설치 미확인 앱 집합에 묶인 1회용·5분, R9 `winset.confirm_risk` 와 같은 장치) |
//! | `tools.apps.remove` | `package_ids` · `preview_token` · `risk_token?` | [`crate::tools::apps::payload::remove_value`] — `{batch_id, items[{package_id, change_id, result, state, error_code, error_text, hresult}]}` |
//! | `tools.apps.open_store` | `package_id`(설치된 앱 또는 목록의 `removed[]`) | `{opened:true}` |
//!
//! 모르는 인자(`all_users` 포함 — 취소된 인자)·형식 위반은 `INVALID_REQUEST`. 이 해석기는 `tools.apps.` 로 시작하는 명령만 맡는다(그 밖은
//! `Ok(None)`) — 다리는 이 해석기를 이 PC 정보 해석기보다 **먼저** 불러야 한다.

use crate::error::{CoreError, ErrorCode};
use crate::i18n::Lang;
use crate::ipc::modes::only_keys;
use crate::ipc::request::{Args, RequestError, envelope};
use crate::json::{Object, Value};
use crate::tools::apps::AppsService;
use crate::tools::apps::backend::AppsBackend;
use crate::tools::apps::payload::{list_value, remove_value};
use crate::tools::apps::service::MAX_PER_REQUEST;
use crate::tools::startup::limits::{DbHandle, run_limited};
use rusqlite::Connection;
use std::sync::Arc;

const ID_MAX: usize = 64;

/// 해석이 끝난 명령.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum AppsCommand {
    List,
    ConfirmRisk { package_ids: Vec<String>, preview_token: String },
    Remove { package_ids: Vec<String>, preview_token: String, risk_token: Option<String> },
    OpenStore { package_id: String },
}

impl AppsCommand {
    pub const NAMES: [&'static str; 4] = ["tools.apps.list", "tools.apps.confirm_risk", "tools.apps.remove", "tools.apps.open_store"];

    pub fn name(&self) -> &'static str {
        match self {
            AppsCommand::List => "tools.apps.list",
            AppsCommand::ConfirmRisk { .. } => "tools.apps.confirm_risk",
            AppsCommand::Remove { .. } => "tools.apps.remove",
            AppsCommand::OpenStore { .. } => "tools.apps.open_store",
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct AppsRequest {
    pub id: i64,
    pub command: AppsCommand,
}

/// `tools.apps.` 로 시작하는 이름인가(대소문자 무시).
pub fn is_apps_family(cmd: &str) -> bool {
    const P: &[u8] = b"tools.apps.";
    cmd.as_bytes().get(..P.len()).is_some_and(|p| p.eq_ignore_ascii_case(P))
}

impl AppsRequest {
    pub fn decode(text: &str) -> Result<Option<AppsRequest>, RequestError> {
        let (id, cmd, args) = envelope(text)?;
        Self::from_args(id, &cmd, &args)
    }

    pub fn from_parts(id: i64, cmd: &str, args: Object) -> Result<Option<AppsRequest>, RequestError> {
        Self::from_args(id, cmd, &Args(args))
    }

    fn from_args(id: i64, cmd: &str, args: &Object) -> Result<Option<AppsRequest>, RequestError> {
        if !is_apps_family(cmd) {
            return Ok(None);
        }
        let command = parse(cmd, args).map_err(|error| RequestError { id: Some(id), error })?;
        Ok(Some(AppsRequest { id, command }))
    }
}

fn text(args: &Object, key: &str) -> Result<String, CoreError> {
    match args.get(key) {
        Some(Value::String(s)) if !s.is_empty() && s.len() <= ID_MAX => Ok(s.clone()),
        _ => Err(CoreError::invalid_msg(crate::i18n::Msg::new("request.short_string").with("key", key.to_string()))),
    }
}

fn ids(args: &Object) -> Result<Vec<String>, CoreError> {
    let bad = || CoreError::invalid_text("request.package_ids_shape");
    let arr = args.get("package_ids").and_then(Value::as_array).ok_or_else(bad)?;
    if arr.is_empty() || arr.len() > MAX_PER_REQUEST {
        return Err(bad());
    }
    arr.iter()
        .map(|v| match v {
            Value::String(s) if !s.is_empty() && s.len() <= ID_MAX => Ok(s.clone()),
            _ => Err(bad()),
        })
        .collect()
}

fn parse(cmd: &str, args: &Object) -> Result<AppsCommand, CoreError> {
    match cmd {
        "tools.apps.list" => {
            only_keys(args, &[])?;
            Ok(AppsCommand::List)
        }
        "tools.apps.confirm_risk" => {
            only_keys(args, &["package_ids", "preview_token"])?;
            Ok(AppsCommand::ConfirmRisk { package_ids: ids(args)?, preview_token: text(args, "preview_token")? })
        }
        "tools.apps.remove" => {
            only_keys(args, &["package_ids", "preview_token", "risk_token"])?;
            let risk_token = match args.get("risk_token") {
                None | Some(Value::Null) => None,
                Some(_) => Some(text(args, "risk_token")?),
            };
            Ok(AppsCommand::Remove { package_ids: ids(args)?, preview_token: text(args, "preview_token")?, risk_token })
        }
        "tools.apps.open_store" => {
            only_keys(args, &["package_id"])?;
            Ok(AppsCommand::OpenStore { package_id: text(args, "package_id")? })
        }
        _ => Err(CoreError::text(ErrorCode::UnsupportedType, "request.unsupported_cmd")),
    }
}

/// 명령 처리 — 부르는 스레드에서 열거·제거를 한다(시간 제한 없음 — 앱은 [`handle_limited`]).
pub fn handle<B: AppsBackend>(service: &AppsService<B>, conn: &Connection, command: AppsCommand, now_ms: i64, lang: Lang) -> Result<Value, CoreError> {
    match command {
        AppsCommand::List => {
            // 5분을 넘겨 '결과 모름' 으로 남은 행은 다음 열거에서 실제 상태로 확정한다(M-10). 돌고 있는 변경이 있으면 건너뛴다
            let _ = service.settle_unknown(conn, now_ms);
            Ok(list_value(&service.list(conn, now_ms)?, lang))
        }
        AppsCommand::ConfirmRisk { package_ids, preview_token } => {
            Ok(Value::object([("risk_token", Value::from(service.confirm_risk(&package_ids, &preview_token, now_ms)?))]))
        }
        AppsCommand::Remove { package_ids, preview_token, risk_token } => {
            Ok(remove_value(&service.remove(conn, &package_ids, &preview_token, risk_token.as_deref(), now_ms)?, lang))
        }
        AppsCommand::OpenStore { package_id } => {
            service.open_store(&package_id, now_ms)?;
            Ok(Value::object([("opened", Value::from(true))]))
        }
    }
}

/// 시간 제한을 둔 처리(불변식 8 · M-10) — 앱의 대시보드 작업이 부른다. 목록 10초·나머지 30초를 넘으면 `TOOLS_TIMEOUT`, 일은 끝까지 돌아
/// 기록을 확정한다(그동안 다른 변경은 서비스 잠금이 `BUSY`).
pub fn handle_limited<B, D>(service: Arc<AppsService<B>>, db: D, command: AppsCommand, now_ms: i64, lang: Lang) -> Result<Value, CoreError>
where
    B: AppsBackend + Send + Sync + 'static,
    D: DbHandle,
{
    let limits = service.limits();
    let limit = if command == AppsCommand::List { limits.list } else { limits.action };
    run_limited(limit, move || handle(&service, db.conn(), command, now_ms, lang))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn decode(s: &str) -> Result<Option<AppsRequest>, RequestError> {
        AppsRequest::decode(s)
    }

    #[test]
    fn parses_the_four_commands() {
        assert_eq!(decode(r#"{"v":1,"id":2,"cmd":"tools.apps.list"}"#).unwrap().unwrap().command, AppsCommand::List);
        let r = decode(r#"{"v":1,"id":2,"cmd":"tools.apps.remove","args":{"package_ids":["a","b"],"preview_token":"t"}}"#).unwrap().unwrap();
        assert_eq!(r.command, AppsCommand::Remove { package_ids: vec!["a".into(), "b".into()], preview_token: "t".into(), risk_token: None });
        let r = decode(r#"{"v":1,"id":2,"cmd":"tools.apps.remove","args":{"package_ids":["a"],"preview_token":"t","risk_token":"r"}}"#).unwrap().unwrap();
        assert_eq!(r.command, AppsCommand::Remove { package_ids: vec!["a".into()], preview_token: "t".into(), risk_token: Some("r".into()) });
        let r = decode(r#"{"v":1,"id":2,"cmd":"tools.apps.confirm_risk","args":{"package_ids":["a"],"preview_token":"t"}}"#).unwrap().unwrap();
        assert_eq!(r.command.name(), "tools.apps.confirm_risk");
        let r = decode(r#"{"v":1,"id":2,"cmd":"tools.apps.open_store","args":{"package_id":"a"}}"#).unwrap().unwrap();
        assert_eq!(r.command, AppsCommand::OpenStore { package_id: "a".into() });
        assert_eq!(decode(r#"{"v":1,"id":2,"cmd":"tools.startup.list"}"#).unwrap(), None);
    }

    #[test]
    fn all_users_and_bad_arguments_are_invalid() {
        for args in [
            r#"{"package_ids":["a"],"preview_token":"t","all_users":true}"#,
            r#"{"package_ids":[],"preview_token":"t"}"#,
            r#"{"package_ids":"a","preview_token":"t"}"#,
            r#"{"package_ids":[1],"preview_token":"t"}"#,
            r#"{"package_ids":[""],"preview_token":"t"}"#,
            r#"{"package_ids":["a"]}"#,
            r#"{"package_ids":["a"],"preview_token":"t","risk_token":5}"#,
            r#"{"package_ids":["a"],"preview_token":"t","family":"Microsoft.WindowsCalculator_8wekyb3d8bbwe"}"#,
        ] {
            let e = decode(&format!(r#"{{"v":1,"id":1,"cmd":"tools.apps.remove","args":{args}}}"#)).unwrap_err();
            assert_eq!(e.error.code, ErrorCode::InvalidRequest, "{args}");
        }
        let many: Vec<String> = (0..65).map(|i| format!("\"{i}\"")).collect();
        let e = decode(&format!(r#"{{"v":1,"id":1,"cmd":"tools.apps.remove","args":{{"package_ids":[{}],"preview_token":"t"}}}}"#, many.join(","))).unwrap_err();
        assert_eq!(e.error.code, ErrorCode::InvalidRequest, "65개");
        let e = decode(r#"{"v":1,"id":1,"cmd":"tools.apps.reinstall","args":{}}"#).unwrap_err();
        assert_eq!(e.error.code, ErrorCode::UnsupportedType, "내려받기 명령은 없다(F-00.19)");
    }
}
