//! IF-09 클라우드 온라인 전용 명령 (MASTERPLAN-R3 D-10 `cloud.*`·D-11, IF-05, R3-T4) — 요청 해석. 처리는
//! [`super::storage::handler`].
//!
//! | 명령 | 인자 | 응답 `ok` | 오류 |
//! |---|---|---|---|
//! | `cloud.roots` | 없음 | `[{id, provider_key, display_name, display_path, trust_level, client_running}]`(0개면 빈 배열) | — |
//! | `cloud.preview` | `root_id`, `path` | `{files_matched, bytes_local, skipped_pinned, client_running, experimental, token}` | `NOT_UNDER_ROOT`, `ROOT_NOT_FOUND` |
//! | `cloud.apply` | `token`, `confirm_experimental?`(기본 false) | `{action_id}` | `PREVIEW_EXPIRED`, `CLIENT_NOT_RUNNING`, `BUSY` |
//! | `cloud.verify` | `action_id` | `{verified_freed_bytes, result}` | — |

use super::modes::{only_keys, opt_bool};
use super::storage::{req_id, req_path, req_str};
use crate::error::{CoreError, ErrorCode};
use crate::json::Object;
use std::path::PathBuf;

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum CloudCommand {
    Roots,
    Preview { root_id: i64, path: PathBuf },
    Apply { token: String, confirm_experimental: bool },
    Verify { action_id: i64 },
}

impl CloudCommand {
    pub const NAMES: [&'static str; 4] = ["cloud.roots", "cloud.preview", "cloud.apply", "cloud.verify"];

    pub fn name(&self) -> &'static str {
        match self {
            CloudCommand::Roots => "cloud.roots",
            CloudCommand::Preview { .. } => "cloud.preview",
            CloudCommand::Apply { .. } => "cloud.apply",
            CloudCommand::Verify { .. } => "cloud.verify",
        }
    }
}

/// `cloud.*` 이면 해석 결과, 다른 이름이면 `Ok(None)`.
pub(super) fn parse(cmd: &str, args: &Object) -> Result<Option<CloudCommand>, CoreError> {
    if !cmd.starts_with("cloud.") {
        return Ok(None);
    }
    let c = match cmd {
        "cloud.roots" => {
            only_keys(args, &[])?;
            CloudCommand::Roots
        }
        "cloud.preview" => {
            only_keys(args, &["root_id", "path"])?;
            CloudCommand::Preview { root_id: req_id(args, "root_id")?, path: req_path(args, "path")? }
        }
        "cloud.apply" => {
            only_keys(args, &["token", "confirm_experimental"])?;
            CloudCommand::Apply { token: req_str(args, "token")?, confirm_experimental: opt_bool(args, "confirm_experimental", false)? }
        }
        "cloud.verify" => {
            only_keys(args, &["action_id"])?;
            CloudCommand::Verify { action_id: req_id(args, "action_id")? }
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
            StorageAny::Cloud(c) => c,
            other => panic!("{other:?}"),
        };
        assert_eq!(ok(r#"{"v":1,"id":1,"cmd":"cloud.roots"}"#), CloudCommand::Roots);
        assert_eq!(
            ok(r#"{"v":1,"id":1,"cmd":"cloud.apply","args":{"token":"cp1-1"}}"#),
            CloudCommand::Apply { token: "cp1-1".into(), confirm_experimental: false }
        );
        assert_eq!(
            ok(r#"{"v":1,"id":1,"cmd":"cloud.apply","args":{"token":"cp1-1","confirm_experimental":true}}"#),
            CloudCommand::Apply { token: "cp1-1".into(), confirm_experimental: true }
        );
        assert_eq!(ok(r#"{"v":1,"id":1,"cmd":"cloud.verify","args":{"action_id":9}}"#), CloudCommand::Verify { action_id: 9 });
        assert!(matches!(ok(r#"{"v":1,"id":1,"cmd":"cloud.preview","args":{"root_id":1,"path":"C:\\a"}}"#), CloudCommand::Preview { root_id: 1, .. }));
        for t in [
            r#"{"v":1,"id":1,"cmd":"cloud.preview","args":{"root_id":1}}"#,
            r#"{"v":1,"id":1,"cmd":"cloud.apply","args":{"token":"x","confirm_experimental":"yes"}}"#,
            r#"{"v":1,"id":1,"cmd":"cloud.verify","args":{"action_id":-1}}"#,
        ] {
            assert_eq!(StorageRequest::decode(t).unwrap_err().error.code, ErrorCode::InvalidRequest, "{t}");
        }
    }
}
