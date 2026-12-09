//! `winset.*`·`i18n.table` 인자 해석 — 모르는 키·허용 밖 값·형식 위반은 모두 `INVALID_REQUEST`(불변식 5). 카탈로그에 있는지(키·방향·숫자 범위)는
//! 엔진이 미리보기·적용 때 다시 검사한다 — 여기서는 모양만 본다.

use super::{HISTORY_LIMIT_DEFAULT, HISTORY_LIMIT_MAX, PREVIEW_ITEMS_MAX, REVERT_IDS_MAX, RevertTarget, RiskTarget, WinsetCommand};
use crate::error::{CoreError, ErrorCode};
use crate::i18n::Lang;
use crate::ipc::modes::only_keys;
use crate::json::{Object, Value};
use crate::winset::Selection;
use crate::winset::catalog::Category;

const KEY_MAX: usize = 64;
const DIRECTION_MAX: usize = 32;
const TOKEN_MAX: usize = 64;

fn text_arg(args: &Object, key: &str, max: usize) -> Result<Option<String>, CoreError> {
    match args.get(key) {
        None | Some(Value::Null) => Ok(None),
        Some(Value::String(s)) if !s.is_empty() && s.len() <= max => Ok(Some(s.clone())),
        Some(_) => Err(CoreError::invalid_msg(crate::i18n::Msg::new("request.short_string").with("key", key.to_string()))),
    }
}

fn required_text(args: &Object, key: &str, max: usize) -> Result<String, CoreError> {
    text_arg(args, key, max)?.ok_or_else(|| CoreError::invalid_msg(crate::i18n::Msg::new("request.required").with("key", key.to_string())))
}

fn positive_id(v: &Value, what: &str) -> Result<i64, CoreError> {
    v.as_i64().filter(|n| *n >= 1).ok_or_else(|| CoreError::invalid_msg(crate::i18n::Msg::new("request.int_min1_what").with("what", what.to_string())))
}

/// 양의 정수 id 목록(1~[`PREVIEW_ITEMS_MAX`]개, 같은 id 두 번 없음) — 되돌려짐 [다시 적용]·[무시].
fn id_list(args: &Object, key: &str) -> Result<Vec<i64>, CoreError> {
    let Some(Value::Array(list)) = args.get(key) else { return Err(CoreError::invalid_text("request.change_ids_array")) };
    if list.is_empty() || list.len() > PREVIEW_ITEMS_MAX {
        return Err(CoreError::invalid_text("request.change_ids_count"));
    }
    let ids: Vec<i64> = list.iter().map(|n| positive_id(n, key)).collect::<Result<_, _>>()?;
    let mut seen = std::collections::BTreeSet::new();
    if !ids.iter().all(|id| seen.insert(*id)) {
        return Err(CoreError::invalid_text("winset.err.same_row_twice"));
    }
    Ok(ids)
}

fn parse_selection(v: &Value) -> Result<Selection, CoreError> {
    let Value::Object(o) = v else { return Err(CoreError::invalid_text("request.items_each_object")) };
    only_keys(o, &["key", "direction", "number"])?;
    let number = match o.get("number") {
        None | Some(Value::Null) => None,
        Some(n) => Some(n.as_i64().ok_or_else(|| CoreError::invalid_text("request.number_int"))?),
    };
    Ok(Selection { key: required_text(o, "key", KEY_MAX)?, direction: required_text(o, "direction", DIRECTION_MAX)?, number })
}

fn parse_revert_target(args: &Object) -> Result<RevertTarget, CoreError> {
    let given = ["change_ids", "batch_id", "all"].iter().filter(|k| args.contains_key(**k)).count();
    if given != 1 {
        return Err(CoreError::invalid_text("request.change_ids_one_of"));
    }
    if let Some(v) = args.get("change_ids") {
        let Value::Array(list) = v else { return Err(CoreError::invalid_text("request.change_ids_array")) };
        if list.is_empty() || list.len() > REVERT_IDS_MAX {
            return Err(CoreError::invalid_text("request.change_ids_count"));
        }
        return Ok(RevertTarget::Changes(list.iter().map(|n| positive_id(n, "change_ids")).collect::<Result<_, _>>()?));
    }
    if let Some(v) = args.get("batch_id") {
        return Ok(RevertTarget::Batch(positive_id(v, "batch_id")?));
    }
    match args.get("all") {
        Some(Value::Bool(true)) => Ok(RevertTarget::All),
        _ => Err(CoreError::invalid_text("request.all_true_only")),
    }
}

pub(super) fn parse(cmd: &str, args: &Object) -> Result<WinsetCommand, CoreError> {
    match cmd {
        "winset.catalog" => only_keys(args, &[]).map(|()| WinsetCommand::Catalog),
        "winset.status" => {
            only_keys(args, &["category"])?;
            let category = text_arg(args, "category", 32)?
                .map(|c| Category::parse(&c).ok_or_else(|| CoreError::invalid_text("request.unknown_group")))
                .transpose()?;
            Ok(WinsetCommand::Status { category })
        }
        "winset.preview" => {
            only_keys(args, &["items", "reapply"])?;
            if args.contains_key("reapply") {
                // R13 T-C [다시 적용]: 되돌려진 행 id 들 — `items` 와 함께 줄 수 없다
                if args.contains_key("items") {
                    return Err(CoreError::invalid_text("request.items_array"));
                }
                return Ok(WinsetCommand::PreviewReapply { change_ids: id_list(args, "reapply")? });
            }
            let Some(Value::Array(list)) = args.get("items") else { return Err(CoreError::invalid_text("request.items_array")) };
            if list.is_empty() || list.len() > PREVIEW_ITEMS_MAX {
                return Err(CoreError::invalid_text("request.items_count"));
            }
            Ok(WinsetCommand::Preview { items: list.iter().map(parse_selection).collect::<Result<_, _>>()? })
        }
        "winset.confirm_risk" => {
            only_keys(args, &["preview_token", "revert", "keys"])?;
            let Some(Value::Array(list)) = args.get("keys") else { return Err(CoreError::invalid_text("request.keys_array")) };
            if list.is_empty() || list.len() > PREVIEW_ITEMS_MAX {
                return Err(CoreError::invalid_text("request.keys_count"));
            }
            let keys = list
                .iter()
                .map(|k| match k {
                    Value::String(s) if !s.is_empty() && s.len() <= KEY_MAX => Ok(s.clone()),
                    _ => Err(CoreError::invalid_text("request.keys_short_string")),
                })
                .collect::<Result<Vec<_>, _>>()?;
            let target = match (args.get("preview_token"), args.get("revert")) {
                (Some(_), None) => RiskTarget::Preview(required_text(args, "preview_token", TOKEN_MAX)?),
                (None, Some(Value::Object(r))) => {
                    only_keys(r, &["change_ids", "batch_id", "all"])?;
                    RiskTarget::Revert(parse_revert_target(r)?)
                }
                _ => return Err(CoreError::invalid_text("request.preview_or_revert")),
            };
            Ok(WinsetCommand::ConfirmRisk { target, keys })
        }
        "winset.apply" => {
            only_keys(args, &["preview_token", "risk_token", "restore_point"])?;
            match text_arg(args, "restore_point", 16)?.as_deref() {
                None | Some("skip") => {}
                Some(_) => return Err(CoreError::invalid_text("request.restore_point_unsupported")),
            }
            Ok(WinsetCommand::Apply {
                preview_token: required_text(args, "preview_token", TOKEN_MAX)?,
                risk_token: text_arg(args, "risk_token", TOKEN_MAX)?,
            })
        }
        "winset.history" => {
            only_keys(args, &["filter"])?;
            let empty = Object::new();
            let filter = match args.get("filter") {
                None | Some(Value::Null) => &empty,
                Some(Value::Object(f)) => f,
                Some(_) => return Err(CoreError::invalid_text("request.filter_object")),
            };
            only_keys(filter, &["limit", "revertible_only"])?;
            let limit = match filter.get("limit") {
                None => HISTORY_LIMIT_DEFAULT,
                Some(v) => v
                    .as_i64()
                    .and_then(|n| u32::try_from(n).ok())
                    .filter(|n| (1..=HISTORY_LIMIT_MAX).contains(n))
                    .ok_or_else(|| CoreError::invalid_text("request.limit_200_int"))?,
            };
            let revertible_only = match filter.get("revertible_only") {
                None => false,
                Some(Value::Bool(b)) => *b,
                Some(_) => return Err(CoreError::invalid_text("request.revertible_only_bool")),
            };
            Ok(WinsetCommand::History { limit, revertible_only })
        }
        "winset.revert" => {
            only_keys(args, &["change_ids", "batch_id", "all", "risk_token"])?;
            Ok(WinsetCommand::Revert { target: parse_revert_target(args)?, risk_token: text_arg(args, "risk_token", TOKEN_MAX)? })
        }
        "winset.mark_revert_done" => {
            only_keys(args, &["change_id"])?;
            let v = args.get("change_id").ok_or_else(|| CoreError::invalid_text("request.change_id_required"))?;
            Ok(WinsetCommand::MarkRevertDone { change_id: positive_id(v, "change_id")? })
        }
        "winset.drift_list" => only_keys(args, &[]).map(|()| WinsetCommand::DriftList),
        "winset.drift_dismiss" => {
            only_keys(args, &["change_ids"])?;
            Ok(WinsetCommand::DriftDismiss { change_ids: id_list(args, "change_ids")? })
        }
        "i18n.table" => {
            only_keys(args, &["lang"])?;
            let lang = text_arg(args, "lang", 8)?
                .map(|l| Lang::parse(&l).ok_or_else(|| CoreError::invalid_text("request.lang_values")))
                .transpose()?;
            Ok(WinsetCommand::I18nTable { lang })
        }
        _ => Err(CoreError::text(ErrorCode::UnsupportedType, "request.unsupported_cmd")),
    }
}
