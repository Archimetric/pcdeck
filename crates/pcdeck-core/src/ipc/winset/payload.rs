//! IF-09 `winset.*`·`i18n.table` 응답 값 만들기. 문구는 현재 언어로 풀고(`lang`), **레지스트리 위치·경로는 어디에도 싣지 않는다**
//! (IF-12 — 카탈로그 `actions` 는 코드 안에만 있다). 값(`current`·`target`·`before`·`after`·`verified`)은 변경 값 규약(03 §4.1)의
//! JSON 그대로(`{"dword":1}` 등 — 위치 없음).

mod change;
mod drift;

pub use change::{change_value, table_value};
pub use drift::drift_value;

use crate::i18n::{self, Lang};
use crate::json::{self, Value};
use crate::winset::backend::SystemInfo;
use crate::winset::catalog::{Direction, Item, ValueSpec};
use crate::winset::status::{ItemStatus, conditions_met, ignored_here};
use crate::winset::types::{ChangeResult, RiskReasons};
use crate::winset::{BatchOutcome, Preview, PreviewItem, PreviewRow};

fn text(key: &str, lang: Lang) -> Value {
    Value::from(i18n::text_or_key(key, lang))
}

fn opt_text(key: Option<&str>, lang: Lang) -> Value {
    key.map_or(Value::Null, |k| text(k, lang))
}

fn strings(list: &[&str]) -> Value {
    Value::Array(list.iter().map(|s| Value::from(*s)).collect())
}

/// 변경 값 JSON 글자 → 값(없거나 읽지 못하면 `null`).
fn stored_value(text: Option<&str>) -> Value {
    text.and_then(|t| json::parse(t).ok()).unwrap_or(Value::Null)
}

fn risk_reasons(r: RiskReasons) -> Value {
    Value::from(r.as_db())
}

fn direction_value(d: &Direction, lang: Lang) -> Value {
    Value::object([
        ("name", Value::from(d.name)),
        ("grade", Value::from(d.grade.as_str())),
        ("risk_reasons", risk_reasons(d.risk_reasons)),
        ("irreversible", Value::from(d.irreversible)),
        ("warn", opt_text(d.warn_key, lang)),
        ("revert_to", Value::from(d.revert)),
    ])
}

fn value_spec(v: &ValueSpec) -> Value {
    match v {
        ValueSpec::Switch => Value::object([("kind", Value::from("switch"))]),
        ValueSpec::Enum { values } => Value::object([("kind", Value::from("enum")), ("values", strings(values))]),
        ValueSpec::Number { min, max, step, unit } => Value::object([
            ("kind", Value::from("number")),
            ("min", Value::from(*min)),
            ("max", Value::from(*max)),
            ("step", Value::from(*step)),
            ("unit", Value::from(*unit)),
        ]),
    }
}

/// `winset.catalog` 의 항목 하나 — 값 없음. `available` = 나타나는 조건에 맞고 Windows 가 무시하는 판이 아님(F-24.12).
pub fn catalog_item(item: &Item, sys: &SystemInfo, lang: Lang) -> Value {
    let miss = conditions_met(&item.conditions, sys).err().map(|m| format!("condition_{}", m.as_str()));
    let unavailable = miss.or_else(|| ignored_here(item, sys).then(|| "ignored_here".to_owned()));
    Value::object([
        ("key", Value::from(item.key)),
        ("category", Value::from(item.category.as_str())),
        ("tags", Value::Array(item.tags.iter().map(|t| Value::object([("key", Value::from(*t)), ("text", text(t, lang))])).collect())),
        ("scope", Value::from(item.scope.as_str())),
        ("name", text(item.text.name_key, lang)),
        ("desc", text(item.text.desc_key, lang)),
        ("loss", opt_text(item.text.loss_key, lang)),
        ("revert", text(item.text.revert_key, lang)),
        ("directions", Value::Array(item.directions.iter().map(|d| direction_value(d, lang)).collect())),
        ("applied_direction", Value::from(item.read.applied_direction)),
        ("value", value_spec(&item.value)),
        ("apply_effect", Value::from(item.apply_effect.as_str())),
        ("apply_effect_text", text(&format!("winset.effect.{}", item.apply_effect.as_str()), lang)),
        (
            "policy_notice",
            Value::object([("flag", Value::from(item.policy_managed_notice.flag)), ("apps", strings(item.policy_managed_notice.apps))]),
        ),
        (
            "recommended",
            Value::object([
                ("flag", Value::from(item.recommended.flag)),
                ("reason", if item.recommended.flag { text(item.recommended.reason_key, lang) } else { Value::Null }),
            ]),
        ),
        (
            "evidence",
            Value::object([
                ("title", Value::from(item.evidence_ref.title)),
                ("url", Value::from(item.evidence_ref.url)),
                ("checked", Value::from(item.evidence_ref.checked)),
            ]),
        ),
        ("available", Value::from(unavailable.is_none())),
        ("unavailable_reason", Value::from(unavailable.clone())),
        ("unavailable_text", unavailable.map_or(Value::Null, |u| text(&format!("winset.blocked.{u}"), lang))),
    ])
}

pub fn status_value(list: &[ItemStatus]) -> Value {
    let rows = list.iter().map(|s| {
        Value::object([
            ("key", Value::from(s.key)),
            ("state", Value::from(s.state.as_str())),
            ("current_direction", Value::from(s.current_direction)),
            ("machine_unread", Value::from(s.machine_unread)),
            ("condition_miss", Value::from(s.condition_miss.map(|m| m.as_str()))),
        ])
    });
    Value::object([("statuses", Value::Array(rows.collect()))])
}

fn preview_row(item: &PreviewItem, row: &PreviewRow, lang: Lang) -> Value {
    let blocked = row.blocked.as_ref().map(|b| b.code());
    Value::object([
        ("key", Value::from(item.key)),
        ("direction", Value::from(item.direction)),
        ("scope", Value::from(row.scope.as_str())),
        ("grade", Value::from(item.grade.as_str())),
        ("risk_reasons", risk_reasons(item.risk_reasons)),
        ("irreversible", Value::from(item.irreversible)),
        ("name", text(item.name_key, lang)),
        ("loss", opt_text(item.loss_key, lang)),
        ("warn", opt_text(item.warn_key, lang)),
        ("revert", match item.revert_key {
            Some(k) => text(k, lang),
            None => text("winset.preview.not_revertible", lang),
        }),
        ("revertible", Value::from(item.revert_key.is_some())),
        ("apply_effect", Value::from(item.apply_effect.as_str())),
        ("apply_effect_text", text(&format!("winset.effect.{}", item.apply_effect.as_str()), lang)),
        ("policy_notice", Value::from(item.policy_notice.flag)),
        ("policy_notice_apps", strings(item.policy_notice.apps)),
        ("evidence_title", Value::from(item.evidence_title)),
        ("current", stored_value(row.current_json.as_deref())),
        ("target", stored_value(Some(&row.target_json))),
        ("blocked", Value::from(blocked.clone())),
        ("blocked_text", blocked.map_or(Value::Null, |b| text(&format!("winset.blocked.{b}"), lang))),
    ])
}

/// `winset.preview` — R9 는 관리자 동작이 없어 `needs_elevation`·`restore_point_offer` 가 늘 거짓이다(PC 전체 몫 행은 `blocked`).
pub fn preview_value(p: &Preview, token: &str, expires_at_ms: i64, lang: Lang) -> Value {
    let rows: Vec<Value> = p.items.iter().flat_map(|it| it.rows.iter().map(move |r| preview_row(it, r, lang))).collect();
    let risk_items: Vec<Value> = p
        .risk_picks
        .iter()
        .filter_map(|pick| p.items.iter().find(|i| i.key == pick.key && i.direction == pick.direction))
        .map(|i| {
            Value::object([
                ("key", Value::from(i.key)),
                ("direction", Value::from(i.direction)),
                ("risk_reasons", risk_reasons(i.risk_reasons)),
                ("irreversible", Value::from(i.irreversible)),
                ("name", text(i.name_key, lang)),
                ("warn", opt_text(i.warn_key, lang)),
            ])
        })
        .collect();
    Value::object([
        ("rows", Value::Array(rows)),
        ("risk_items", Value::Array(risk_items)),
        ("has_irreversible", Value::from(p.has_irreversible)),
        ("irreversible_first_line", if p.has_irreversible { text("winset.warn.irreversible_first_line", lang) } else { Value::Null }),
        ("needs_elevation", Value::from(false)),
        ("restore_point_offer", Value::from(false)),
        ("preview_token", Value::from(token)),
        ("expires_at_ms", Value::from(expires_at_ms)),
    ])
}

/// 적용·되돌리기 결과. `counts` 는 행 결과별 개수(`protected` 는 `skipped` 에 합친다 — 03 응답 모양에 칸이 없다).
pub fn batch_value(b: &BatchOutcome, lang: Lang) -> Value {
    let n = |f: &dyn Fn(ChangeResult) -> bool| i64::try_from(b.rows.iter().filter(|r| f(r.result)).count()).unwrap_or(i64::MAX);
    let counts = Value::object([
        ("ok", Value::from(n(&|r| r == ChangeResult::Ok))),
        ("not_applied", Value::from(n(&|r| r == ChangeResult::NotApplied))),
        ("unsupported_here", Value::from(n(&|r| r == ChangeResult::UnsupportedHere))),
        ("failed", Value::from(n(&|r| r == ChangeResult::Failed))),
        ("skipped", Value::from(n(&|r| matches!(r, ChangeResult::Skipped | ChangeResult::Protected)))),
        ("declined", Value::from(n(&|r| r == ChangeResult::Declined))),
    ]);
    let rows = b.rows.iter().map(|r| {
        Value::object([
            ("change_id", Value::from(r.change_id)),
            ("key", Value::from(r.key)),
            ("direction", Value::from(r.direction)),
            ("scope", Value::from(r.scope.as_str())),
            ("grade", Value::from(r.grade.as_str())),
            ("result", Value::from(r.result.as_str())),
            ("state", Value::from(r.state.as_str())),
            ("error_code", Value::from(r.error_code.clone())),
        ])
    });
    let line = i18n::format(
        "winset.result_line",
        lang,
        &[
            ("ok", &b.counts.ok_count.to_string()),
            ("not_applied", &b.counts.not_applied_count.to_string()),
            ("failed", &b.counts.failed_count.to_string()),
            ("skipped", &b.counts.skipped_count.to_string()),
        ],
    );
    Value::object([
        ("batch_id", Value::from(b.batch_id)),
        ("counts", counts),
        ("rows", Value::Array(rows.collect())),
        ("result_line", Value::from(line)),
    ])
}
