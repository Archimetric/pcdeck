//! IF-09 Claude 연결 명령 (03 §5.10 Claude 행 + MASTERPLAN-R4 D-8, R4-T3) — 요청 해석·처리·응답 모양.
//! 처리 대상은 [`crate::claude::hookcfg::HookService`]. 이 파일은 파일에 직접 접근하지 않는다.
//!
//! | 명령 | 인자 | 응답 `ok` | 오류 |
//! |---|---|---|---|
//! | `claude.hook_status` | 없음 | `{claude_home_found, settings_found, state, problem_code, problem_ko, events_installed, events_missing, planned_events, legacy_count, duplicated_events, disable_all_hooks:{user, managed, effective}, allow_managed_hooks_only:{user, managed}, managed_read, temp_left, hook_exe, hook_exe_found, byte_restore_ready, signal:{verdict, last_hook_ms, silent_since_ms, silent_after_min, now_ms}\|null}` | — |
//! | `claude.hook_preview` | `action`(`install`/`remove`), `remove_legacy?`(기본 false) | `{action, changes, original_absent, added[], already[], legacy_found, legacy_removed, removed_handlers, branch, hunks:[{op, line, text}], disable_all_hooks_user, token}`(바뀔 것이 없으면 `token:null`) | `INVALID_REQUEST`(홈 없음·깨진 JSON 등 — 손대지 않음) |
//! | `claude.hook_install` | `token` | `{result:"installed"/"already", added[], legacy_removed, record, disable_all_hooks_effective}` | `PREVIEW_EXPIRED`(토큰·파일 바뀜), `INVALID_REQUEST`, `INTERNAL` |
//! | `claude.hook_remove` | `token` | `{result:"byte_identical"/"content_equivalent"/"nothing_to_remove", removed_handlers, record, disable_all_hooks_effective}` | 위와 같음 |
//!
//! `signal.verdict` = `not_connected`·`not_receiving`·`no_signal_yet`·`receiving`·`silent`(규칙 = [`crate::claude::signals`] 머리말,
//! D-5 "연결했지만 신호 없음"). 시각은 Unix ms, `now_ms` 는 판정 시각(화면의 "N분 전" 기준).
//!
//! 차이(`hunks`)에는 **우리가 넣거나 빼는 글만** 싣는다 — 사용자 설정의 다른 줄(비밀이 있을 수 있는 `env` 등)은 응답에
//! 없다. 연결·해제는 `claude.hook_preview` 가 준 1회용 토큰(10분)으로만 들어간다(D-5 동의).
//! **이 명령들은 화면에서만 들어온다** — 원격 메시지 처리기(R5)에는 대응 경로가 없다.

use super::modes::{only_keys, opt_bool, opt_str};
use super::request::{RequestError, envelope};
use crate::claude::hookcfg::service::{HookAction, HookPreview, HookService, HookStatus, WriteOutcome};
use crate::claude::signals::{SILENT_AFTER_MS, SignalReport};
use crate::error::{CoreError, ErrorCode};
use crate::event_log::{self, Actor, EventKind, EventRecord, Level};
use crate::json::{Object, Value};
use rusqlite::Connection;

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ClaudeCommand {
    HookStatus,
    HookPreview { action: HookAction, remove_legacy: bool },
    HookInstall { token: String },
    HookRemove { token: String },
}

impl ClaudeCommand {
    pub const NAMES: [&'static str; 4] = ["claude.hook_status", "claude.hook_preview", "claude.hook_install", "claude.hook_remove"];

    pub fn name(&self) -> &'static str {
        match self {
            ClaudeCommand::HookStatus => "claude.hook_status",
            ClaudeCommand::HookPreview { .. } => "claude.hook_preview",
            ClaudeCommand::HookInstall { .. } => "claude.hook_install",
            ClaudeCommand::HookRemove { .. } => "claude.hook_remove",
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ClaudeRequest {
    pub id: i64,
    pub command: ClaudeCommand,
}

/// 이 묶음의 명령 이름인가(`claude.` 로 시작).
pub fn is_claude_family(cmd: &str) -> bool {
    cmd.starts_with("claude.")
}

impl ClaudeRequest {
    /// 다른 묶음 명령이면 `Ok(None)`(호출자가 다른 해석기로), 이 묶음인데 모르는 명령·인자 오류면 `UNSUPPORTED_TYPE`·
    /// `INVALID_REQUEST`. (`claude.sessions` 는 이 회차 범위 밖 — `UNSUPPORTED_TYPE`.)
    pub fn decode(text: &str) -> Result<Option<ClaudeRequest>, RequestError> {
        let (id, cmd, args) = envelope(text)?;
        if !is_claude_family(&cmd) {
            return Ok(None);
        }
        let command = parse(&cmd, &args).map_err(|error| RequestError { id: Some(id), error })?;
        Ok(Some(ClaudeRequest { id, command }))
    }
}

fn token(args: &Object) -> Result<String, CoreError> {
    match opt_str(args, "token")? {
        Some(t) if !t.is_empty() && t.len() <= 128 => Ok(t),
        _ => Err(CoreError::invalid_text("request.token_required")),
    }
}

fn parse(cmd: &str, args: &Object) -> Result<ClaudeCommand, CoreError> {
    match cmd {
        "claude.hook_status" => {
            only_keys(args, &[])?;
            Ok(ClaudeCommand::HookStatus)
        }
        "claude.hook_preview" => {
            only_keys(args, &["action", "remove_legacy"])?;
            let action = opt_str(args, "action")?
                .and_then(|s| HookAction::parse(&s))
                .ok_or_else(|| CoreError::invalid_text("request.hooks_action"))?;
            Ok(ClaudeCommand::HookPreview { action, remove_legacy: opt_bool(args, "remove_legacy", false)? })
        }
        "claude.hook_install" => {
            only_keys(args, &["token"])?;
            Ok(ClaudeCommand::HookInstall { token: token(args)? })
        }
        "claude.hook_remove" => {
            only_keys(args, &["token"])?;
            Ok(ClaudeCommand::HookRemove { token: token(args)? })
        }
        _ => Err(CoreError::text(ErrorCode::UnsupportedType, "request.unsupported_cmd")),
    }
}

/// 명령 하나를 처리한다. `conn` = `event_log` 를 쓸 DB(`None` 이면 기록 생략 — 안전 모드 등). 화면 스레드에서 부르지
/// 않는다(설정 파일 읽기·쓰기·해시).
pub fn handle(svc: &HookService, conn: Option<&Connection>, command: ClaudeCommand, now: i64) -> Result<Value, CoreError> {
    let mut log = |event: &'static str, level: Level| {
        if let Some(c) = conn {
            let rec = EventRecord::new(EventKind::ClaudeHookConfig, level, Actor::User, now).detail("event", event);
            let _ = event_log::write(c, &rec);
        }
    };
    match command {
        // 이 처리기에는 수신기가 없다(코어 단독 — 시험) → 신호 판정 없음(`signal:null`). 앱은 `dashboard::claude_job` 이
        // 화면 스레드에서 읽은 사실과 수신기 상태로 [`status_value`] 에 판정을 넣는다.
        ClaudeCommand::HookStatus => Ok(status_value(&svc.status(), None)),
        ClaudeCommand::HookPreview { action, remove_legacy } => {
            svc.preview(action, remove_legacy, now).map(|p| preview_value(&p)).map_err(|e| e.to_core())
        }
        ClaudeCommand::HookInstall { token } => svc.install(&token, now, &mut log).map(|o| outcome_value(&o)).map_err(|e| e.to_core()),
        ClaudeCommand::HookRemove { token } => svc.remove(&token, now, &mut log).map(|o| outcome_value(&o)).map_err(|e| e.to_core()),
    }
}

/// 연결 상태가 "연결됨" 계열(우리 항목이 하나라도 있음)인가 — 신호 판정의 `connected`.
pub fn status_connected(s: &HookStatus) -> bool {
    matches!(s.state, "installed" | "partial")
}

/// `claude.hook_status.signal` — 마지막 훅 신호 시각과 "연결했지만 신호 없음" 판정(R4-T5a, D-5·D-8).
pub fn signal_value(r: &SignalReport) -> Value {
    Value::object([
        ("verdict", Value::from(r.verdict.as_str())),
        ("last_hook_ms", Value::from(r.last_hook_ms)),
        ("silent_since_ms", Value::from(r.silent_since_ms)),
        ("silent_after_min", Value::from(SILENT_AFTER_MS / 60_000)),
        ("now_ms", Value::from(r.now_ms)),
    ])
}

fn strs(v: &[&'static str]) -> Value {
    Value::Array(v.iter().map(|s| Value::from(*s)).collect())
}

fn n(v: usize) -> Value {
    Value::from(i64::try_from(v).unwrap_or(i64::MAX))
}

/// `claude.hook_status`. `signal` = 신호 판정(없으면 `signal:null` — 수신기·DB 를 모르는 호출자).
pub fn status_value(s: &HookStatus, signal: Option<&SignalReport>) -> Value {
    Value::object([
        ("signal", signal.map_or(Value::Null, signal_value)),
        ("claude_home_found", Value::from(s.claude_home_found)),
        ("settings_found", Value::from(s.settings_found)),
        ("state", Value::from(s.state)),
        ("problem_code", Value::from(s.problem.as_ref().map(|p| p.0))),
        ("problem", Value::from(s.problem.as_ref().map(|p| p.1.message(crate::i18n::current())))),
        ("problem_ko", Value::from(s.problem.as_ref().map(|p| p.1.message_ko.clone()))),
        ("events_installed", strs(&s.inspect.installed)),
        ("events_missing", strs(&s.inspect.missing)),
        ("planned_events", strs(&s.planned_events)),
        ("legacy_count", n(s.inspect.legacy)),
        ("duplicated_events", n(s.inspect.duplicated)),
        (
            "disable_all_hooks",
            Value::object([
                ("user", Value::from(s.inspect.disable_all_hooks)),
                ("managed", Value::from(s.managed.disable_all_hooks)),
                ("effective", Value::from(s.disable_all_hooks_effective)),
            ]),
        ),
        (
            "allow_managed_hooks_only",
            Value::object([
                ("user", Value::from(s.inspect.allow_managed_hooks_only)),
                ("managed", Value::from(s.managed.allow_managed_hooks_only)),
            ]),
        ),
        ("managed_read", Value::from(s.managed.read)),
        ("temp_left", Value::from(s.temp_left)),
        ("hook_exe", Value::from(s.hook_exe.as_str())),
        ("hook_exe_found", Value::from(s.hook_exe_found)),
        ("byte_restore_ready", Value::from(s.byte_restore_ready)),
    ])
}

/// `claude.hook_preview`.
pub fn preview_value(p: &HookPreview) -> Value {
    let hunks = p
        .hunks
        .iter()
        .map(|h| Value::object([("op", Value::from(h.op)), ("line", n(h.line)), ("text", Value::from(h.text.as_str()))]))
        .collect::<Vec<_>>();
    Value::object([
        ("action", Value::from(p.action.as_str())),
        ("changes", Value::from(p.changes)),
        ("original_absent", Value::from(p.original_absent)),
        ("added", strs(&p.added)),
        ("already", strs(&p.already)),
        ("legacy_found", n(p.legacy_found)),
        ("legacy_removed", n(p.legacy_removed)),
        ("removed_handlers", n(p.removed_handlers)),
        ("branch", Value::from(p.branch.map(|b| b.as_str()))),
        ("hunks", Value::Array(hunks)),
        ("disable_all_hooks_user", Value::from(p.inspect.disable_all_hooks)),
        ("token", Value::from(p.token.clone())),
    ])
}

/// `claude.hook_install`·`claude.hook_remove`.
pub fn outcome_value(o: &WriteOutcome) -> Value {
    Value::object([
        ("action", Value::from(o.action.as_str())),
        ("result", Value::from(o.result)),
        ("added", strs(&o.added)),
        ("removed_handlers", n(o.removed_handlers)),
        ("legacy_removed", n(o.legacy_removed)),
        ("record", Value::from(o.record.clone())),
        ("disable_all_hooks_effective", Value::from(o.disable_all_hooks_effective)),
    ])
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use super::*;

    fn dec(t: &str) -> Result<Option<ClaudeRequest>, RequestError> {
        ClaudeRequest::decode(t)
    }

    #[test]
    fn parses_commands_and_rejects_bad_args() {
        assert_eq!(dec(r#"{"v":1,"id":1,"cmd":"overview.get"}"#).unwrap(), None);
        let ok = |t: &str| dec(t).unwrap().unwrap().command;
        assert_eq!(ok(r#"{"v":1,"id":1,"cmd":"claude.hook_status"}"#), ClaudeCommand::HookStatus);
        assert_eq!(
            ok(r#"{"v":1,"id":1,"cmd":"claude.hook_preview","args":{"action":"remove","remove_legacy":true}}"#),
            ClaudeCommand::HookPreview { action: HookAction::Remove, remove_legacy: true }
        );
        assert_eq!(
            ok(r#"{"v":1,"id":1,"cmd":"claude.hook_install","args":{"token":"hk1-5"}}"#),
            ClaudeCommand::HookInstall { token: "hk1-5".into() }
        );
        assert_eq!(ok(r#"{"v":1,"id":1,"cmd":"claude.hook_remove","args":{"token":"hk2-5"}}"#), ClaudeCommand::HookRemove {
            token: "hk2-5".into()
        });
        for t in [
            r#"{"v":1,"id":1,"cmd":"claude.hook_status","args":{"x":1}}"#,
            r#"{"v":1,"id":1,"cmd":"claude.hook_preview"}"#,
            r#"{"v":1,"id":1,"cmd":"claude.hook_preview","args":{"action":"merge"}}"#,
            r#"{"v":1,"id":1,"cmd":"claude.hook_preview","args":{"action":"install","remove_legacy":"yes"}}"#,
            r#"{"v":1,"id":1,"cmd":"claude.hook_install","args":{}}"#,
            r#"{"v":1,"id":1,"cmd":"claude.hook_install","args":{"token":""}}"#,
            r#"{"v":1,"id":1,"cmd":"claude.hook_remove","args":{"token":"t","force":true}}"#,
        ] {
            let e = dec(t).unwrap_err();
            assert_eq!((e.id, e.error.code), (Some(1), ErrorCode::InvalidRequest), "{t}");
        }
        assert_eq!(dec(r#"{"v":1,"id":1,"cmd":"claude.hook_write_raw"}"#).unwrap_err().error.code, ErrorCode::UnsupportedType);
    }
}
