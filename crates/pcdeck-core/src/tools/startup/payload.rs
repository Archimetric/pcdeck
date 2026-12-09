//! 시작 프로그램 응답 모양(IF-09 `tools.startup.*`). 열거된 글자(이름·명령줄·게시자)는 **신뢰하지 않는 표시용 데이터**라 H-1 정규화
//! (`peers::text::normalize_display` — 제어·방향·제로폭·태그 글자 제거 → NFC → 앞뒤 공백, 이름·게시자 128바이트·명령줄 512바이트)를 거친
//! 글자만 싣는다. 지운 글자가 있으면 `altered:true`(화면 꼬리표 '표시할 수 없는 글자가 있었습니다'). 경로 원문은 명령줄 칸 말고는 싣지 않는다
//! (이 값은 응답으로만 가고 DB·`event_log` 에는 쓰지 않는다 — M-7 ③).
//!
//! `entries[]` = `{entry_id, name, command, publisher, publisher_status, location, location_text, state, state_text, switchable, locked,
//! lock_reason, lock_text, view_only_reason, view_only_text, can_open_location, memory_bytes, altered}`.
//! - `memory_bytes` = 메모리 칸(R13 T-C D-12, [`super::memory`]) — 숫자 또는 `null`(돌고 있지 않음·확인 못 함, 화면 "—")
//! - `publisher_status` = `known`·`unknown`·`network_or_removable`(M-9 ① — 그 파일을 열지 않았다)
//! - `view_only_reason` = `machine_scope`·`policy`·`run_once`·`format_unknown`(스위치 자리인데 형식을 모름) 또는 `null`

use super::enumerate::{Entry, SourceStatus};
use super::model::{COMMAND_MAX_BYTES, NAME_MAX_BYTES};
use super::service::{ListView, SetOutcome};
use crate::i18n::{self, Lang};
use crate::json::Value;
use crate::peers::text::normalize_display;

fn text(key: &str, lang: Lang) -> Value {
    Value::from(i18n::text_or_key(key, lang))
}

fn opt_text(key: Option<String>, lang: Lang) -> Value {
    key.map_or(Value::Null, |k| text(&k, lang))
}

/// 보기만 이유(스위치를 주지 않는 까닭 — 보호는 `lock_reason` 이 따로 보인다).
pub fn view_only_reason(e: &Entry) -> Option<&'static str> {
    e.location.view_only_reason().or_else(|| (!e.format_ok).then_some("format_unknown"))
}

/// 항목 하나. `memory` = 메모리 칸(커밋 바이트 — 돌고 있지 않거나 경로가 다르거나 표본이 없으면 `None` → `null`, 화면 "—").
pub fn entry_value(id: &str, e: &Entry, memory: Option<i64>, lang: Lang) -> Value {
    let name = normalize_display(&e.value_name, NAME_MAX_BYTES);
    let command = e.command.as_deref().map(|c| normalize_display(c, COMMAND_MAX_BYTES));
    let publisher = e.publisher.as_deref().map(|p| normalize_display(p, NAME_MAX_BYTES)).filter(|p| !p.is_empty());
    let altered = name.altered() || command.as_ref().is_some_and(|c| c.altered()) || publisher.as_ref().is_some_and(|p| p.altered());
    let publisher_status = if publisher.is_some() {
        "known"
    } else if e.remote_target {
        "network_or_removable"
    } else {
        "unknown"
    };
    let lock = e.verdict.reason().map(|r| r.code());
    let view_only = view_only_reason(e);
    Value::object([
        ("entry_id", Value::from(id)),
        ("name", Value::from(name.as_str())),
        ("command", command.as_ref().map_or(Value::Null, |c| Value::from(c.as_str()))),
        ("publisher", publisher.as_ref().map_or(Value::Null, |p| Value::from(p.as_str()))),
        ("publisher_status", Value::from(publisher_status)),
        ("publisher_text", if publisher.is_some() { Value::Null } else { text(&format!("tools.startup.publisher.{publisher_status}"), lang) }),
        ("location", Value::from(e.location.code())),
        ("location_text", text(&format!("tools.startup.location.{}", e.location.code()), lang)),
        ("state", Value::from(e.state.code())),
        ("state_text", text(&format!("tools.startup.state.{}", e.state.code()), lang)),
        ("switchable", Value::from(e.switchable())),
        ("locked", Value::from(lock.is_some())),
        ("lock_reason", lock.map_or(Value::Null, Value::from)),
        ("lock_text", opt_text(lock.map(|c| format!("tools.startup.lock.{c}")), lang)),
        ("view_only_reason", view_only.map_or(Value::Null, Value::from)),
        ("view_only_text", opt_text(view_only.map(|c| format!("tools.startup.view_only.{c}")), lang)),
        ("can_open_location", Value::from(e.program.is_some())),
        ("memory_bytes", memory.map_or(Value::Null, Value::from)),
        ("altered", Value::from(altered)),
        ("altered_text", if altered { text("tools.startup.altered", lang) } else { Value::Null }),
    ])
}

fn source_value(s: &SourceStatus, lang: Lang) -> Value {
    Value::object([
        ("location", Value::from(s.location.code())),
        ("available", Value::from(s.available)),
        ("reason", s.reason.map_or(Value::Null, Value::from)),
        ("reason_text", opt_text(s.reason.map(|r| format!("tools.startup.source.{r}")), lang)),
        ("count", Value::from(i64::try_from(s.count).unwrap_or(i64::MAX))),
    ])
}

/// `tools.startup.list` 응답.
pub fn list_value(v: &ListView, lang: Lang) -> Value {
    Value::object([
        ("preview_token", Value::from(v.preview_token.as_str())),
        ("expires_at_ms", Value::from(v.expires_at_ms)),
        (
            "entries",
            Value::Array(v.items.iter().enumerate().map(|(i, (id, e))| entry_value(id, e, v.memory.get(i).copied().flatten(), lang)).collect()),
        ),
        ("sources", Value::Array(v.sources.iter().map(|s| source_value(s, lang)).collect())),
    ])
}

/// `tools.startup.set`·`tools.startup.revert` 응답. 되돌리기는 `result`(`ok`/`not_applied`/`failed`) + `reason`(실행하지 않은 이유) +
/// `original_state`(원래 행이 된 상태 `reverted`/`revert_failed` — 스위치는 `null`).
pub fn outcome_value(o: &SetOutcome, lang: Lang) -> Value {
    Value::object([
        ("original_state", o.original_state.map_or(Value::Null, |s| Value::from(s.as_str()))),
        ("original_state_text", opt_text(o.original_state.map(|s| format!("tools.startup.original_state.{}", s.as_str())), lang)),
        ("changed", Value::from(!o.unchanged)),
        ("batch_id", o.batch_id.map_or(Value::Null, Value::from)),
        ("change_id", o.change_id.map_or(Value::Null, Value::from)),
        ("result", o.result.map_or(Value::Null, |r| Value::from(r.as_str()))),
        ("state", o.state.map_or(Value::Null, |s| Value::from(s.as_str()))),
        ("error_code", o.error_code.as_deref().map_or(Value::Null, Value::from)),
        ("reason", o.reason.map_or(Value::Null, Value::from)),
        ("reason_text", opt_text(o.reason.map(|r| format!("tools.startup.revert.{r}")), lang)),
        ("now_state", Value::from(o.now_state.code())),
    ])
}
