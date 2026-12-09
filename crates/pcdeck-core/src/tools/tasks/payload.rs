//! 예약 작업 응답 모양(IF-09 `tools.tasks.*`). 작업 이름·폴더·만든 이·설명·동작의 실행 파일·인자는 **다른 프로그램(일부는 다른 계정)이 정한
//! 글자**라 H-1 정규화(`peers::text::normalize_display` — 제어·방향·제로폭·태그 글자 제거 → NFC → 앞뒤 공백, 이름 128·설명/명령줄 512바이트)를
//! 거친 글자만 싣는다. 지운 글자가 있으면 `altered:true`. 만든 이가 `$(@` 로 시작하면 풀지 않고 `author:null`·`author_resource:true`(H-1 ②).
//! 작업 전체 경로·XML 은 싣지 않는다(폴더·이름은 따로 정규화해 싣는다).
//!
//! `tasks[]` = `{task_id, name, folder, author, author_resource, description, state, state_text, enabled, last_run_ms, next_run_ms, last_result,
//! hidden, hidden_text, mine, other_account, other_account_text, locked, lock_reason, lock_text, view_only_reason, view_only_text, buttons[],
//! delete_allowed, delete_block, delete_block_text, altered, altered_text}`

use super::model::{Action, NAME_MAX_BYTES, Owner, TEXT_MAX_BYTES, author_display};
use super::revert::{PreviewResult, RevertPreview};
use super::service::{ActionOutcome, ListView, TaskEntry};
use crate::i18n::{self, Lang};
use crate::json::Value;
use crate::peers::text::normalize_display;
use crate::protect::static_judge::StaticReason;
use crate::winset::types::ChangeState;

/// 잠금 이유 문구 — 시작 프로그램과 같은 문구 키(`tools.startup.lock.<코드>` — 같은 보호 판정 함수의 같은 이유 코드).
fn lock_text_key(r: StaticReason) -> String {
    format!("tools.startup.lock.{}", r.code())
}

fn text(key: &str, lang: Lang) -> Value {
    Value::from(i18n::text_or_key(key, lang))
}

fn when(cond: bool, key: &str, lang: Lang) -> Value {
    if cond { text(key, lang) } else { Value::Null }
}

fn opt_i64(v: Option<i64>) -> Value {
    v.map_or(Value::Null, Value::from)
}

/// 작업 하나.
pub fn task_value(id: &str, e: &TaskEntry, lang: Lang) -> Value {
    let t = &e.task;
    let v = &e.verdict;
    let name = normalize_display(&t.name, NAME_MAX_BYTES);
    let folder = normalize_display(t.folder(), NAME_MAX_BYTES);
    let def = t.def.as_ref();
    let (author_raw, author_resource) = def.map_or((None, false), |d| author_display(&d.author));
    let author = author_raw.map(|a| normalize_display(a, NAME_MAX_BYTES));
    let description = def.map(|d| author_display(&d.description)).and_then(|(d, _)| d).map(|d| normalize_display(d, TEXT_MAX_BYTES));
    let altered = name.altered() || folder.altered() || author.as_ref().is_some_and(|a| a.altered()) || description.as_ref().is_some_and(|d| d.altered());
    let hidden = def.is_some_and(|d| d.hidden);
    let other = v.owner == Owner::OtherAccount;
    let lock = v.locked();
    let buttons = e.buttons();
    Value::object([
        ("task_id", Value::from(id)),
        ("name", Value::from(name.as_str())),
        ("folder", Value::from(folder.as_str())),
        ("author", author.as_ref().map_or(Value::Null, |a| Value::from(a.as_str()))),
        ("author_resource", Value::from(author_resource)),
        ("author_resource_text", when(author_resource, "tools.tasks.author_resource", lang)),
        ("description", description.as_ref().map_or(Value::Null, |d| Value::from(d.as_str()))),
        ("state", Value::from(t.state.code())),
        ("state_text", text(&format!("tools.tasks.state.{}", t.state.code()), lang)),
        ("enabled", Value::from(t.enabled)),
        ("last_run_ms", opt_i64(t.last_run_ms)),
        ("next_run_ms", opt_i64(t.next_run_ms)),
        ("last_result", t.last_result.map_or(Value::Null, |r| Value::from(format!("0x{:08X}", r as u32)))),
        ("hidden", Value::from(hidden)),
        ("hidden_text", when(hidden, "tools.tasks.hidden", lang)),
        ("mine", Value::from(v.owner == Owner::Mine)),
        ("other_account", Value::from(other)),
        ("other_account_text", when(other, "tools.tasks.other_account", lang)),
        ("locked", Value::from(lock.is_some())),
        ("lock_reason", lock.map_or(Value::Null, |r| Value::from(r.code()))),
        ("lock_text", lock.map_or(Value::Null, |r| text(&lock_text_key(r), lang))),
        ("view_only_reason", v.view_only.map_or(Value::Null, |w| Value::from(w.code()))),
        ("view_only_text", v.view_only.map_or(Value::Null, |w| text(&format!("tools.tasks.view_only.{}", w.code()), lang))),
        ("buttons", Value::Array(buttons.iter().map(|b| Value::from(*b)).collect())),
        ("delete_allowed", Value::from(v.delete_allowed())),
        ("delete_block", v.delete_block.map_or(Value::Null, |b| Value::from(b.code()))),
        ("delete_block_text", when(v.actionable() && !v.delete_allowed(), "tools.tasks.delete_blocked", lang)),
        ("altered", Value::from(altered)),
        ("altered_text", when(altered, "tools.tasks.altered", lang)),
    ])
}

/// `tools.tasks.list` 응답.
pub fn list_value(v: &ListView, lang: Lang) -> Value {
    let count = v.vault_files.to_string();
    Value::object([
        ("preview_token", Value::from(v.preview_token.as_str())),
        ("expires_at_ms", Value::from(v.expires_at_ms)),
        ("tasks", Value::Array(v.tasks.iter().map(|(id, e)| task_value(id, e, lang)).collect())),
        (
            "deleted",
            Value::Array(
                v.deleted
                    .iter()
                    .map(|d| {
                        Value::object([
                            ("change_id", Value::from(d.change_id)),
                            ("name", Value::from(d.target_ref.as_str())),
                            ("state", Value::from(d.state.as_str())),
                        ])
                    })
                    .collect(),
            ),
        ),
        ("truncated", Value::from(v.truncated)),
        ("folders_failed", Value::from(i64::try_from(v.folders_failed).unwrap_or(i64::MAX))),
        ("unseen_note", text("tools.tasks.unseen_note", lang)),
        ("vault_files", Value::from(i64::try_from(v.vault_files).unwrap_or(i64::MAX))),
        ("vault_text", Value::from(i18n::format("tools.tasks.vault_note", lang, &[("n", &count)]))),
    ])
}

fn state_text(s: Option<ChangeState>, lang: Lang) -> Value {
    s.map_or(Value::Null, |s| text(&format!("tools.tasks.original_state.{}", s.as_str()), lang))
}

/// `tools.tasks.action`·`tools.tasks.revert` 응답(기본 앱·시작 프로그램과 같은 칸).
pub fn outcome_value(o: &ActionOutcome, lang: Lang) -> Value {
    let code = o.error_code.as_deref();
    Value::object([
        ("unchanged", Value::from(o.unchanged)),
        ("batch_id", opt_i64(o.batch_id)),
        ("change_id", opt_i64(o.change_id)),
        ("result", o.result.map_or(Value::Null, |r| Value::from(r.as_str()))),
        ("state", o.state.map_or(Value::Null, |s| Value::from(s.as_str()))),
        ("error_code", code.map_or(Value::Null, Value::from)),
        ("error_text", code.filter(|c| crate::error::ErrorCode::parse(c).is_some()).map_or(Value::Null, |c| text(&format!("error.{}", c.to_ascii_lowercase()), lang))),
        ("reason", o.reason.map_or(Value::Null, Value::from)),
        ("reason_text", o.reason.map_or(Value::Null, |r| text(&format!("tools.tasks.reason.{r}"), lang))),
        ("original_state", o.original_state.map_or(Value::Null, |s| Value::from(s.as_str()))),
        ("original_state_text", state_text(o.original_state, lang)),
        ("now_state", o.now_state.map_or(Value::Null, |s| Value::from(s.code()))),
        ("now_enabled", o.now_enabled.map_or(Value::Null, Value::from)),
    ])
}

fn action_value(a: &Action) -> Value {
    match a {
        Action::Exec { path, arguments, .. } => {
            let p = normalize_display(path, TEXT_MAX_BYTES);
            let args = normalize_display(arguments, TEXT_MAX_BYTES);
            let altered = p.altered() || args.altered();
            Value::object([
                ("kind", Value::from("exec")),
                ("path", Value::from(p.as_str())),
                ("arguments", Value::from(args.as_str())),
                ("altered", Value::from(altered)),
            ])
        }
        Action::Other(n) => Value::object([("kind", Value::from("other")), ("type", Value::from(i64::from(*n)))]),
    }
}

fn preview_value(p: &RevertPreview, lang: Lang) -> Value {
    let name = normalize_display(&p.name, NAME_MAX_BYTES);
    Value::object([
        ("change_id", Value::from(p.change_id)),
        ("preview_token", Value::from(p.preview_token.as_str())),
        ("expires_at_ms", Value::from(p.expires_at_ms)),
        ("name", Value::from(name.as_str())),
        ("name_altered", Value::from(name.altered())),
        ("actions", Value::Array(p.actions.iter().map(action_value).collect())),
        ("confirm_text", text("tools.tasks.revert_confirm", lang)),
    ])
}

/// `tools.tasks.revert_preview` 응답: `{ready:true, preview:{…}, outcome:null}` 또는 `{ready:false, preview:null, outcome:{…}}`(검사에서 거부 — 기록함).
pub fn preview_result_value(r: &PreviewResult, lang: Lang) -> Value {
    match r {
        PreviewResult::Ready(p) => Value::object([("ready", Value::from(true)), ("preview", preview_value(p, lang)), ("outcome", Value::Null)]),
        PreviewResult::Refused(o) => Value::object([("ready", Value::from(false)), ("preview", Value::Null), ("outcome", outcome_value(o, lang))]),
    }
}
