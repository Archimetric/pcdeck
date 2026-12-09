//! 기본 앱 응답 모양(IF-09 `tools.apps.*`). 표시 이름·게시자는 **다른 프로그램이 정한 글자**라 H-1 정규화(`peers::text::normalize_display` —
//! 제어·방향·제로폭·태그 글자 제거 → NFC → 앞뒤 공백, 128바이트)를 거친 글자만 싣는다. 지운 글자가 있으면 `altered:true`. 패키지 전체 이름·
//! 설치 경로는 싣지 않는다(패밀리 이름은 기록 칸과 같은 값이라 싣는다 — 모양 검사를 통과한 ASCII).
//!
//! `apps[]` = `{package_id, name, publisher, family, version, size_bytes, size_text, verified, verified_text, grade, grade_text, unremovable,
//! unremovable_text, running, running_text, altered, altered_text}`
//! `removed[]` = `{package_id, change_id, family, can_open_store, verified, state, state_text}`

use super::model::NAME_MAX_BYTES;
use super::service::{ItemOutcome, ListView, RemoveReport};
use crate::i18n::{self, Lang};
use crate::json::Value;
use crate::peers::text::normalize_display;

fn text(key: &str, lang: Lang) -> Value {
    Value::from(i18n::text_or_key(key, lang))
}

fn when(cond: bool, key: &str, lang: Lang) -> Value {
    if cond { text(key, lang) } else { Value::Null }
}

/// 설치된 앱 하나.
pub fn app_value(id: &str, a: &super::service::AppEntry, lang: Lang) -> Value {
    let name = normalize_display(&a.display_name, NAME_MAX_BYTES);
    let publisher = normalize_display(&a.publisher, NAME_MAX_BYTES);
    let altered = name.altered() || publisher.altered();
    Value::object([
        ("package_id", Value::from(id)),
        ("name", Value::from(name.as_str())),
        ("publisher", Value::from(publisher.as_str())),
        ("family", Value::from(normalize_display(&a.family, NAME_MAX_BYTES).as_str())),
        ("version", Value::from(normalize_display(&a.version, 32).as_str())),
        ("size_bytes", a.size_bytes.map_or(Value::Null, |n| Value::from(i64::try_from(n).unwrap_or(i64::MAX)))),
        ("size_text", when(a.size_bytes.is_none(), "tools.apps.size_unknown", lang)),
        ("verified", Value::from(a.verified.is_some())),
        ("verified_text", text(if a.verified.is_some() { "tools.apps.verified.yes" } else { "tools.apps.verified.no" }, lang)),
        ("grade", Value::from(a.grade.code())),
        ("grade_text", text(&format!("tools.apps.grade.{}", a.grade.code()), lang)),
        ("unremovable", Value::from(a.unremovable)),
        ("unremovable_text", when(a.unremovable, "tools.apps.unremovable", lang)),
        ("running", Value::from(a.running)),
        ("running_text", when(a.running, "tools.apps.running", lang)),
        ("altered", Value::from(altered)),
        ("altered_text", when(altered, "tools.apps.altered", lang)),
    ])
}

/// 제거한 앱 하나.
pub fn removed_value(id: &str, r: &super::service::RemovedEntry, lang: Lang) -> Value {
    Value::object([
        ("package_id", Value::from(id)),
        ("change_id", Value::from(r.change_id)),
        ("family", Value::from(r.target_ref.as_str())),
        ("can_open_store", Value::from(r.family.is_some())),
        ("verified", Value::from(r.verified.is_some())),
        ("state", Value::from(r.state.as_str())),
        ("state_text", text(&format!("tools.apps.removed.{}", r.state.as_str()), lang)),
    ])
}

/// `tools.apps.list` 응답. `undo_text` = F-33.5 미리보기 문구(AC-83), `close_text` = D-2 의 한 줄, `warn_text` = 위험 경고 창의 항목 문구(AC-74).
pub fn list_value(v: &ListView, lang: Lang) -> Value {
    Value::object([
        ("preview_token", Value::from(v.preview_token.as_str())),
        ("expires_at_ms", Value::from(v.expires_at_ms)),
        ("apps", Value::Array(v.apps.iter().map(|(id, a)| app_value(id, a, lang)).collect())),
        ("removed", Value::Array(v.removed.iter().map(|(id, r)| removed_value(id, r, lang)).collect())),
        ("running_checked", Value::from(v.running_checked)),
        ("reverted_now", Value::from(i64::try_from(v.reverted_now).unwrap_or(i64::MAX))),
        ("undo_text", text("tools.apps.undo_note", lang)),
        ("close_text", text("tools.apps.close_note", lang)),
        ("warn_text", text("warn.tools.apps.remove", lang)),
        ("store_button_text", text("tools.apps.store_button", lang)),
    ])
}

fn item_value(o: &ItemOutcome, lang: Lang) -> Value {
    Value::object([
        ("package_id", Value::from(o.package_id.as_str())),
        ("change_id", Value::from(o.change_id)),
        ("result", Value::from(o.result.as_str())),
        ("state", Value::from(o.state.as_str())),
        ("error_code", o.error_code.map_or(Value::Null, Value::from)),
        ("error_text", o.error_code.map_or(Value::Null, |c| text(&format!("error.{}", c.to_ascii_lowercase()), lang))),
        ("hresult", o.hresult.as_deref().map_or(Value::Null, Value::from)),
    ])
}

/// `tools.apps.remove` 응답.
pub fn remove_value(r: &RemoveReport, lang: Lang) -> Value {
    Value::object([("batch_id", Value::from(r.batch_id)), ("items", Value::Array(r.items.iter().map(|o| item_value(o, lang)).collect()))])
}
