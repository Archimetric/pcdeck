//! `winset.drift_list` 응답의 한 행 (R13 T-C, F-37.2). 값은 변경 값 규약 JSON 그대로 — 위치·경로 없음.

use super::{risk_reasons, stored_value, text};
use crate::i18n::Lang;
use crate::json::{Object, Value};
use crate::winset::catalog::Item;
use crate::winset::store::drift::DriftRow;

/// 되돌려진 행 하나. `item` 이 없으면(옛 카탈로그의 키) 이름은 `null` 이고 [다시 적용] 할 수 없다(`can_reapply=false`).
pub fn drift_value(row: &DriftRow, item: Option<&Item>, lang: Lang) -> Value {
    let dir = item.and_then(|i| i.direction(&row.direction));
    let mut o = Object::new();
    let mut put = |k: &str, v: Value| {
        o.insert(k.to_owned(), v);
    };
    put("id", Value::from(row.id));
    put("key", Value::from(row.catalog_key.as_str()));
    put("name", item.map_or(Value::Null, |i| text(i.text.name_key, lang)));
    put("direction", Value::from(row.direction.as_str()));
    put("scope", Value::from(row.scope.as_str()));
    put("grade", Value::from(row.grade.as_str()));
    put("risk_reasons", dir.map_or(Value::Null, |d| risk_reasons(d.risk_reasons)));
    put("detected_at_ms", Value::from(row.detected_at_ms));
    put("after", stored_value(Some(&row.after_json)));
    put("can_reapply", Value::from(dir.is_some()));
    Value::Object(o)
}
