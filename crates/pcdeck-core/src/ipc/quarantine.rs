//! IF-09 격리 보관함 명령 (MASTERPLAN-R3 D-10 `quarantine.*`, R3-T4) — 요청 해석. 처리는 [`super::storage::handler`].
//!
//! | 명령 | 인자 | 응답 `ok` | 오류 |
//! |---|---|---|---|
//! | `quarantine.roots` | 없음 | 후보 드라이브 + 현재 `quarantine_root` | — |
//! | `quarantine.list` | `offset`(기본 0), `limit`(1~500, 기본 50) | 원장 행 + `volume_attached`·`purge_candidate`·`restorable` | — |
//! | `quarantine.restore` | `ledger_id` | `{state, restore_path}` | `BUSY`, `VOLUME_DETACHED` |
//! | `quarantine.purge_preview` | `ledger_ids[]` | `{count, bytes, token}` | `VOLUME_DETACHED` |
//! | `quarantine.purge` | `token`, `confirm_text` | `{purged}` | `PREVIEW_EXPIRED`, `INVALID_REQUEST`(문구 불일치) |
//! | `quarantine.check` | 없음 | 점검 결과 건수 | `BUSY` |

use super::modes::{only_keys, opt_str, opt_u32};
use super::storage::{req_id, req_ids, req_str};
use crate::error::{CoreError, ErrorCode};
use crate::json::Object;

pub const LIST_LIMIT_DEFAULT: u32 = 50;
pub const LIST_LIMIT_MAX: u32 = 500;
/// 한 번에 비울 수 있는 원장 행 수.
pub const PURGE_IDS_MAX: usize = 5_000;

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum QuarantineCommand {
    Roots,
    List { offset: u32, limit: u32 },
    Restore { ledger_id: i64 },
    PurgePreview { ledger_ids: Vec<i64> },
    Purge { token: String, confirm_text: String },
    Check,
}

impl QuarantineCommand {
    pub const NAMES: [&'static str; 6] =
        ["quarantine.roots", "quarantine.list", "quarantine.restore", "quarantine.purge_preview", "quarantine.purge", "quarantine.check"];

    pub fn name(&self) -> &'static str {
        match self {
            QuarantineCommand::Roots => "quarantine.roots",
            QuarantineCommand::List { .. } => "quarantine.list",
            QuarantineCommand::Restore { .. } => "quarantine.restore",
            QuarantineCommand::PurgePreview { .. } => "quarantine.purge_preview",
            QuarantineCommand::Purge { .. } => "quarantine.purge",
            QuarantineCommand::Check => "quarantine.check",
        }
    }
}

/// `quarantine.*` 이면 해석 결과, 다른 이름이면 `Ok(None)`.
pub(super) fn parse(cmd: &str, args: &Object) -> Result<Option<QuarantineCommand>, CoreError> {
    if !cmd.starts_with("quarantine.") {
        return Ok(None);
    }
    let c = match cmd {
        "quarantine.roots" | "quarantine.check" => {
            only_keys(args, &[])?;
            if cmd == "quarantine.roots" { QuarantineCommand::Roots } else { QuarantineCommand::Check }
        }
        "quarantine.list" => {
            only_keys(args, &["offset", "limit"])?;
            let offset = opt_u32(args, "offset", 0)?;
            let limit = opt_u32(args, "limit", LIST_LIMIT_DEFAULT)?;
            if !(1..=LIST_LIMIT_MAX).contains(&limit) {
                return Err(CoreError::invalid_text("request.limit_500"));
            }
            QuarantineCommand::List { offset, limit }
        }
        "quarantine.restore" => {
            only_keys(args, &["ledger_id"])?;
            QuarantineCommand::Restore { ledger_id: req_id(args, "ledger_id")? }
        }
        "quarantine.purge_preview" => {
            only_keys(args, &["ledger_ids"])?;
            QuarantineCommand::PurgePreview { ledger_ids: req_ids(args, "ledger_ids", PURGE_IDS_MAX)? }
        }
        "quarantine.purge" => {
            only_keys(args, &["token", "confirm_text"])?;
            // 문구는 비어 있어도 해석은 통과시킨다 — 불일치 판정은 처리기(D-7 PurgeProof)가 한 곳에서
            let confirm_text = opt_str(args, "confirm_text")?.ok_or_else(|| CoreError::invalid_text("request.confirm_text_required"))?;
            QuarantineCommand::Purge { token: req_str(args, "token")?, confirm_text }
        }
        _ => return Err(CoreError::text(ErrorCode::UnsupportedType, "request.unsupported_cmd")),
    };
    Ok(Some(c))
}

#[cfg(test)]
mod tests {
    use super::super::storage::{StorageAny, StorageRequest};
    use super::*;

    #[test]
    fn parses_and_refuses() {
        let ok = |t: &str| match StorageRequest::decode(t).unwrap().unwrap().command {
            StorageAny::Quarantine(c) => c,
            other => panic!("{other:?}"),
        };
        assert_eq!(ok(r#"{"v":1,"id":1,"cmd":"quarantine.roots"}"#), QuarantineCommand::Roots);
        assert_eq!(ok(r#"{"v":1,"id":1,"cmd":"quarantine.list"}"#), QuarantineCommand::List { offset: 0, limit: 50 });
        assert_eq!(ok(r#"{"v":1,"id":1,"cmd":"quarantine.restore","args":{"ledger_id":4}}"#), QuarantineCommand::Restore { ledger_id: 4 });
        assert_eq!(
            ok(r#"{"v":1,"id":1,"cmd":"quarantine.purge_preview","args":{"ledger_ids":[4,5]}}"#),
            QuarantineCommand::PurgePreview { ledger_ids: vec![4, 5] }
        );
        assert_eq!(
            ok(r#"{"v":1,"id":1,"cmd":"quarantine.purge","args":{"token":"qp1-1","confirm_text":"영구 삭제"}}"#),
            QuarantineCommand::Purge { token: "qp1-1".into(), confirm_text: "영구 삭제".into() }
        );
        assert_eq!(ok(r#"{"v":1,"id":1,"cmd":"quarantine.check"}"#), QuarantineCommand::Check);
        for t in [
            r#"{"v":1,"id":1,"cmd":"quarantine.restore"}"#,
            r#"{"v":1,"id":1,"cmd":"quarantine.purge","args":{"token":"x"}}"#,
            r#"{"v":1,"id":1,"cmd":"quarantine.list","args":{"limit":0}}"#,
            r#"{"v":1,"id":1,"cmd":"quarantine.check","args":{"auto_fix":true}}"#,
        ] {
            assert_eq!(StorageRequest::decode(t).unwrap_err().error.code, ErrorCode::InvalidRequest, "{t}");
        }
        assert_eq!(
            StorageRequest::decode(r#"{"v":1,"id":1,"cmd":"quarantine.empty_all"}"#).unwrap_err().error.code,
            ErrorCode::UnsupportedType
        );
    }
}
