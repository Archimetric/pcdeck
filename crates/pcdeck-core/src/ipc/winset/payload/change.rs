//! 변경 기록 한 행·문구 표 응답 (`payload` 의 나머지).

use super::{stored_value, text};
use crate::i18n::{self, Lang};
use crate::json::{Object, Value};
use crate::winset::catalog::Item;
use crate::winset::store::ChangeRow;
use crate::winset::types::{ChangeState, Grade, Origin};

/// 변경 기록 한 행. `item` 이 없으면(옛 카탈로그 버전의 키) 이름은 `null`, [되돌리기]는 없음.
pub fn change_value(row: &ChangeRow, origin: Option<Origin>, started_ms: Option<i64>, item: Option<&Item>, lang: Lang) -> Value {
    let dir = item.and_then(|i| i.direction(&row.direction));
    let revert_ok = matches!(row.state, ChangeState::Applied | ChangeState::RevertFailed)
        && matches!(origin, Some(Origin::Apply | Origin::Reapply))
        && !row.irreversible
        && dir.is_some_and(|d| d.revert.is_some());
    let risky_revert = dir.and_then(|d| d.revert).and_then(|r| item?.direction(r)).is_some_and(|d| d.grade == Grade::Risk);
    let mut o = Object::new();
    let mut put = |k: &str, v: Value| {
        o.insert(k.to_owned(), v);
    };
    put("id", Value::from(row.id));
    put("batch_id", Value::from(row.batch_id));
    put("origin", Value::from(origin.map(Origin::as_str)));
    put("batch_started_ms", Value::from(started_ms));
    put("key", Value::from(row.catalog_key.as_str()));
    put("name", item.map_or(Value::Null, |i| text(i.text.name_key, lang)));
    put("direction", Value::from(row.direction.as_str()));
    put("scope", Value::from(row.scope.as_str()));
    put("grade", Value::from(row.grade.as_str()));
    put("warned", Value::from(row.warned));
    put("irreversible", Value::from(row.irreversible));
    put("result", Value::from(row.result.as_str()));
    put("error_code", Value::from(row.error_code.clone()));
    put("state", Value::from(row.state.as_str()));
    put("applied_at_ms", Value::from(row.applied_at_ms));
    put("reverted_at_ms", Value::from(row.reverted_at_ms));
    put("revert_batch_id", Value::from(row.revert_batch_id));
    put("before", stored_value(row.before_json.as_deref()));
    put("after", stored_value(Some(&row.after_json)));
    put("verified", stored_value(row.verified_json.as_deref()));
    put("can_revert", Value::from(revert_ok));
    put("can_mark_done", Value::from(row.state == ChangeState::RevertFailed));
    put("risky_revert", Value::from(risky_revert));
    Value::Object(o)
}

/// `i18n.table` — 그 언어의 문구 표 전체와 판 번호.
pub fn table_value(lang: Lang) -> Value {
    let table: Object = i18n::entries().map(|e| (e.key.to_owned(), Value::from(e.get(lang)))).collect();
    Value::object([
        ("lang", Value::from(lang.as_str())),
        ("version", Value::from(i18n::TABLE_VERSION)),
        ("count", Value::from(i64::try_from(table.len()).unwrap_or(i64::MAX))),
        ("table", Value::Object(table)),
    ])
}
