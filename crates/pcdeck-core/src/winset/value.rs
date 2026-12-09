//! 변경 값 규약 (03 §4.1 "변경 값" 행) — `before_json`·`after_json`·`verified_json` 의 모양.
//!
//! - 위치 하나의 값: `{"absent":true}`(값이 없었음) · `{"dword":N}` · `{"qword":N}`(u64 비트를 i64 로 — 왕복 정확) · `{"sz":"…"}`.
//!   NULL(컬럼) = 읽지 못함.
//! - 한 행(항목의 한 몫)에 동작이 하나면 위의 객체 하나, 여럿이면 카탈로그 순서의 배열.
//! - **기록 가능한 값만 담는다**(F-24.18 — 경로·계정 이름 금지): 없음·DWORD·QWORD 는 숫자라 그대로, SZ 는 **그 동작의 카탈로그
//!   연산에 있는 문자열과 같을 때만**. 그 밖의 값(임의 문자열·다른 형식)은 [`recordable`] 이 거부하고 엔진은 그 행을 실행하지
//!   않는다(되돌릴 값을 안전하게 남길 수 없으면 바꾸지 않는다). 되돌리기 때도 같은 검사로 저장된 전 값을 다시 확인한다(T6).
//! - `user_api` 동작(R9-T5, SPEC-R9 §5): `{"spi":N}` · `{"spi_flags":N}` · `{"shell":0|1}` — 이름은 그 하위 동작이 정하고
//!   ([`crate::winset::catalog::UserOp::json_name`]) 값은 그 하위 동작의 문서 범위 안 숫자만 기록한다. 엔진 안에서는 `Dword(N)` 으로 다룬다.

use super::backend::RegValue;
use super::catalog::{Action, Op, RegData, Target};
use crate::json::{self, Number, Object, Value};

/// 위치 하나의 값(없음 포함).
pub type Slot = Option<RegValue>;

pub fn reg_from_data(d: RegData) -> RegValue {
    match d {
        RegData::Dword(v) => RegValue::Dword(v),
        RegData::Qword(v) => RegValue::Qword(v),
        RegData::Sz(s) => RegValue::Sz(s.to_owned()),
    }
}

/// 그 동작의 카탈로그 연산 어딘가에 있는 SZ 문자열인가.
fn catalog_has_sz(action: &Action, s: &str) -> bool {
    action.ops.iter().any(|(_, op)| matches!(op, Op::Set(RegData::Sz(c)) if *c == s))
}

/// 이 동작의 값으로 기록해도 되는가(위 규칙). `user_api` 동작은 그 하위 동작의 문서 범위 안 숫자 하나뿐(없음·문자열 없음).
pub fn recordable(action: &Action, slot: &Slot) -> bool {
    if let Target::UserApi(op) = action.target {
        return matches!(slot, Some(RegValue::Dword(n)) if op.valid(*n));
    }
    match slot {
        None | Some(RegValue::Dword(_)) | Some(RegValue::Qword(_)) => true,
        Some(RegValue::Sz(s)) => catalog_has_sz(action, s),
        Some(RegValue::Other { .. }) => false,
    }
}

fn slot_to_value(action: &Action, slot: &Slot) -> Option<Value> {
    let mut o = Object::new();
    if let Target::UserApi(op) = action.target {
        let Some(RegValue::Dword(n)) = slot else { return None };
        o.insert(op.json_name().to_owned(), Value::from(*n));
        return Some(Value::Object(o));
    }
    match slot {
        None => o.insert("absent".to_owned(), Value::Bool(true)),
        Some(RegValue::Dword(v)) => o.insert("dword".to_owned(), Value::from(*v)),
        // u64 → i64 비트 그대로(2^63 이상은 음수로 보관 — 되읽을 때 다시 u64 로)
        Some(RegValue::Qword(v)) => o.insert("qword".to_owned(), Value::Number(Number::from_i64(*v as i64))),
        Some(RegValue::Sz(s)) => o.insert("sz".to_owned(), Value::from(s.as_str())),
        Some(RegValue::Other { .. }) => return None,
    };
    Some(Value::Object(o))
}

fn value_to_slot(action: &Action, v: &Value) -> Option<Slot> {
    let o = v.as_object()?;
    if o.len() != 1 {
        return None;
    }
    let (k, val) = o.iter().next()?;
    if let Target::UserApi(op) = action.target {
        // 그 하위 동작의 이름만 받는다(`spi` 자리에 `shell` 같은 엇갈린 이름 = 변조로 본다)
        if k.as_str() != op.json_name() {
            return None;
        }
        let n = u32::try_from(val.as_i64()?).ok()?;
        return Some(Some(RegValue::Dword(n)));
    }
    match k.as_str() {
        "absent" if val.as_bool() == Some(true) => Some(None),
        "dword" => u32::try_from(val.as_i64()?).ok().map(|n| Some(RegValue::Dword(n))),
        "qword" => val.as_i64().map(|n| Some(RegValue::Qword(n as u64))),
        "sz" => val.as_str().map(|s| Some(RegValue::Sz(s.to_owned()))),
        _ => None,
    }
}

/// 한 행의 값들 → JSON 문자열. 기록할 수 없는 값이 하나라도 있으면 `None`.
pub fn encode(actions: &[&Action], slots: &[Slot]) -> Option<String> {
    if actions.len() != slots.len() || slots.is_empty() {
        return None;
    }
    let mut parts = Vec::with_capacity(slots.len());
    for (a, s) in actions.iter().zip(slots) {
        if !recordable(a, s) {
            return None;
        }
        parts.push(slot_to_value(a, s)?);
    }
    let v = if parts.len() == 1 { parts.remove(0) } else { Value::Array(parts) };
    Some(json::to_string(&v))
}

/// JSON 문자열 → 한 행의 값들. 모양이 틀리거나 동작 수와 다르거나 기록 규칙 밖 값이면 `None`.
pub fn decode(actions: &[&Action], text: &str) -> Option<Vec<Slot>> {
    let v = json::parse(text).ok()?;
    let slots: Vec<Slot> = if actions.len() == 1 {
        vec![value_to_slot(actions[0], &v)?]
    } else {
        let arr = v.as_array()?;
        if arr.len() != actions.len() {
            return None;
        }
        actions.iter().zip(arr).map(|(a, x)| value_to_slot(a, x)).collect::<Option<Vec<_>>>()?
    };
    if slots.len() != actions.len() || !actions.iter().zip(&slots).all(|(a, s)| recordable(a, s)) {
        return None;
    }
    Some(slots)
}

/// 그 방향에서 그 동작이 만들 값. `SetNumber` 는 `number` 가 있어야 하고 DWORD 범위여야 한다.
pub fn target_slot(action: &Action, direction: &str, number: Option<i64>) -> Option<Slot> {
    match action.op_for(direction)? {
        Op::Set(d) => Some(Some(reg_from_data(d))),
        Op::Delete => Some(None),
        Op::SetNumber => u32::try_from(number?).ok().map(|n| Some(RegValue::Dword(n))),
    }
}
