//! IF-09 저장공간 명령 (03 §5.10 저장공간 행 + MASTERPLAN-R3 D-10 표, R3-T4) — 요청 해석. 처리는 [`handler`], 응답 모양은
//! [`payload`]. 같은 묶음으로 `quarantine.*`([`super::quarantine`])·`cloud.*`([`super::cloud`])도 여기서 가른다.
//!
//! | 명령 | 인자 | 응답 `ok` | 오류 |
//! |---|---|---|---|
//! | `storage.scan` | `scope`(`rules`/`folder`/`profile_large`), `root_path?`(folder 만) | `{scan_id}` | `BUSY`, `INVALID_REQUEST` |
//! | `storage.status` | 없음 | `{job, scan_id, bytes_seen, item_count, truncated, started_at_ms, …}` | — |
//! | `storage.cancel` | 없음 | `{was_running}` | — |
//! | `storage.items` | `scan_id`(없음·0 = 7일 변화만), `category?`, `offset`(기본 0), `limit`(1~500, 기본 100) | 분류 합계 7종 + 항목 + `disk_trend` | `INVALID_REQUEST` |
//! | `storage.preview` | `scan_id`, `item_ids[]` | 항목별 처분·합계·`needs_quarantine_root`·`token` | `BUSY`, `INVALID_REQUEST` |
//! | `storage.execute` | `token`, `risk_token?`(R12-T5 — 되돌릴 수 없는 항목이 있으면 필수) | `{scan_id}` | `PREVIEW_EXPIRED`, `BUSY`, `QUARANTINE_ROOT_REQUIRED`, `LOCAL_REFUSED`, `RISK_NOT_CONFIRMED` |
//! | `storage.confirm_risk` | `token`(미리보기 토큰 — 경고 창의 [실행] 만 부른다, R12-T5) | `{risk_token}` | `PREVIEW_EXPIRED`, `INVALID_REQUEST` |
//! | `storage.rule_add` | `path`, `category`(`work_folder`/`reacquirable`/`large_file`) | `{rule_id}` | `INVALID_REQUEST` |
//! | `storage.open_windirstat` | `path` | `{launched}` | `INVALID_REQUEST` |
//!
//! **이 명령들은 화면에서만 들어온다.** 실행·격리·비우기·온라인 전용은 화면이 받은 미리보기 토큰으로만 시작하고, 원격 메시지
//! 처리기(R5)에는 대응 경로가 없다(정리 경로 검사기의 "원격 처리기" 규칙과 같은 원칙). 봉투는
//! [`super::request::decode_envelope`] 와 같다.

pub mod handler;
pub mod payload;
pub mod windirstat;

use super::cloud::{self, CloudCommand};
use super::modes::{only_keys, opt_str, opt_u32};
use super::quarantine::{self, QuarantineCommand};
use super::request::{RequestError, envelope};
use crate::error::{CoreError, ErrorCode};
use crate::json::{Object, Value};
use crate::storage::preview::MAX_PREVIEW_ITEMS;
use crate::storage::types::{Category, ScanScope};
use std::path::PathBuf;

pub const ITEMS_LIMIT_DEFAULT: u32 = 100;
pub const ITEMS_LIMIT_MAX: u32 = 500;

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum StorageCommand {
    Scan { scope: ScanScope, root_path: Option<PathBuf> },
    Status,
    Cancel,
    /// `scan_id` 없음·0 = 7일 변화만(스캔 전 탭 머리 — T5)
    Items { scan_id: Option<i64>, category: Option<Category>, offset: u32, limit: u32 },
    Preview { scan_id: i64, item_ids: Vec<i64> },
    /// `risk_token` = R12-T5 위험 확인 토큰(되돌릴 수 없는 항목이 있으면 필수). 이 키가 있는 요청은 대시보드 다리 전용(`ipc::tools::gate`).
    Execute { token: String, risk_token: Option<String> },
    /// R12-T5 경고 창 [실행] — 미리보기 토큰의 되돌릴 수 없는 항목에 묶인 위험 확인 토큰을 받는다.
    ConfirmRisk { token: String },
    RuleAdd { path: PathBuf, category: Category },
    OpenWinDirStat { path: PathBuf },
}

impl StorageCommand {
    pub const NAMES: [&'static str; 9] = [
        "storage.scan",
        "storage.status",
        "storage.cancel",
        "storage.items",
        "storage.preview",
        "storage.execute",
        "storage.confirm_risk",
        "storage.rule_add",
        "storage.open_windirstat",
    ];

    pub fn name(&self) -> &'static str {
        match self {
            StorageCommand::Scan { .. } => "storage.scan",
            StorageCommand::Status => "storage.status",
            StorageCommand::Cancel => "storage.cancel",
            StorageCommand::Items { .. } => "storage.items",
            StorageCommand::Preview { .. } => "storage.preview",
            StorageCommand::Execute { .. } => "storage.execute",
            StorageCommand::ConfirmRisk { .. } => "storage.confirm_risk",
            StorageCommand::RuleAdd { .. } => "storage.rule_add",
            StorageCommand::OpenWinDirStat { .. } => "storage.open_windirstat",
        }
    }
}

/// 저장공간 묶음의 명령 하나.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum StorageAny {
    Storage(StorageCommand),
    Quarantine(QuarantineCommand),
    Cloud(CloudCommand),
}

impl StorageAny {
    pub fn name(&self) -> &'static str {
        match self {
            StorageAny::Storage(c) => c.name(),
            StorageAny::Quarantine(c) => c.name(),
            StorageAny::Cloud(c) => c.name(),
        }
    }

    /// 메모리만 읽어 바로 답할 수 있는 명령(화면 스레드에서 처리해도 되는 것 — 상태·취소).
    pub fn is_instant(&self) -> bool {
        matches!(self, StorageAny::Storage(StorageCommand::Status | StorageCommand::Cancel))
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct StorageRequest {
    pub id: i64,
    pub command: StorageAny,
}

/// 이 묶음의 명령 이름인가(`storage.`·`quarantine.`·`cloud.` 로 시작).
pub fn is_storage_family(cmd: &str) -> bool {
    cmd.starts_with("storage.") || cmd.starts_with("quarantine.") || cmd.starts_with("cloud.")
}

impl StorageRequest {
    /// 저장공간 묶음 명령 해석. 봉투가 틀리면 봉투 오류, 다른 묶음 명령이면 `Ok(None)`(호출자가 다른 해석기로),
    /// 이 묶음인데 모르는 명령·인자 오류면 `UNSUPPORTED_TYPE`·`INVALID_REQUEST`.
    pub fn decode(text: &str) -> Result<Option<StorageRequest>, RequestError> {
        let (id, cmd, args) = envelope(text)?;
        if !is_storage_family(&cmd) {
            return Ok(None);
        }
        let command = parse(&cmd, &args).map_err(|error| RequestError { id: Some(id), error })?;
        Ok(Some(StorageRequest { id, command }))
    }
}

fn parse(cmd: &str, args: &Object) -> Result<StorageAny, CoreError> {
    if let Some(c) = quarantine::parse(cmd, args)? {
        return Ok(StorageAny::Quarantine(c));
    }
    if let Some(c) = cloud::parse(cmd, args)? {
        return Ok(StorageAny::Cloud(c));
    }
    parse_storage(cmd, args).map(StorageAny::Storage)
}

/// 1 이상 정수 id.
pub(super) fn req_id(args: &Object, key: &str) -> Result<i64, CoreError> {
    match args.get(key).and_then(Value::as_i64) {
        Some(n) if n >= 1 => Ok(n),
        _ => Err(CoreError::invalid_msg(crate::i18n::Msg::new("request.int_min1").with("key", key.to_string()))),
    }
}

/// 1 이상 정수 id 배열(비어 있지 않음, 상한).
pub(super) fn req_ids(args: &Object, key: &str, max: usize) -> Result<Vec<i64>, CoreError> {
    let Some(Value::Array(list)) = args.get(key) else {
        return Err(CoreError::invalid_msg(crate::i18n::Msg::new("request.int_array").with("key", key.to_string())));
    };
    if list.is_empty() {
        return Err(CoreError::invalid_msg(crate::i18n::Msg::new("request.empty").with("key", key.to_string())));
    }
    if list.len() > max {
        return Err(CoreError::invalid_msg(crate::i18n::Msg::new("request.max_count").with("key", key.to_string()).with("max", max.to_string())));
    }
    list.iter()
        .map(|v| match v.as_i64() {
            Some(n) if n >= 1 => Ok(n),
            _ => Err(CoreError::invalid_msg(crate::i18n::Msg::new("request.values_int_min1").with("key", key.to_string()))),
        })
        .collect()
}

/// 비어 있지 않은 문자열.
pub(super) fn req_str(args: &Object, key: &str) -> Result<String, CoreError> {
    match opt_str(args, key)? {
        Some(s) if !s.is_empty() => Ok(s),
        _ => Err(CoreError::invalid_msg(crate::i18n::Msg::new("request.required").with("key", key.to_string()))),
    }
}

/// 경로 문자열(빈 값·NUL 거부 — 모양 검사는 처리기가 pathguard 로).
pub(super) fn req_path(args: &Object, key: &str) -> Result<PathBuf, CoreError> {
    let s = req_str(args, key)?;
    if s.contains('\0') {
        return Err(CoreError::invalid_msg(crate::i18n::Msg::new("request.shape").with("key", key.to_string())));
    }
    Ok(PathBuf::from(s))
}

fn parse_storage(cmd: &str, args: &Object) -> Result<StorageCommand, CoreError> {
    match cmd {
        "storage.scan" => {
            only_keys(args, &["scope", "root_path"])?;
            let scope = opt_str(args, "scope")?
                .and_then(|s| ScanScope::parse(&s))
                .ok_or_else(|| CoreError::invalid_text("request.scope_values"))?;
            let root_path = match opt_str(args, "root_path")? {
                None => None,
                Some(s) if s.is_empty() || s.contains('\0') => {
                    return Err(CoreError::invalid_text("request.root_path_shape"));
                }
                Some(s) => Some(PathBuf::from(s)),
            };
            Ok(StorageCommand::Scan { scope, root_path })
        }
        "storage.status" | "storage.cancel" => {
            only_keys(args, &[])?;
            Ok(if cmd == "storage.status" { StorageCommand::Status } else { StorageCommand::Cancel })
        }
        "storage.items" => {
            only_keys(args, &["scan_id", "category", "offset", "limit"])?;
            let category = match opt_str(args, "category")? {
                None => None,
                Some(s) => Some(Category::parse(&s).ok_or_else(|| CoreError::invalid_text("request.unknown_category"))?),
            };
            let offset = opt_u32(args, "offset", 0)?;
            let limit = opt_u32(args, "limit", ITEMS_LIMIT_DEFAULT)?;
            if !(1..=ITEMS_LIMIT_MAX).contains(&limit) {
                return Err(CoreError::invalid_text("request.limit_500"));
            }
            let scan_id = match args.get("scan_id") {
                None | Some(Value::Null) => None,
                Some(v) => match v.as_i64() {
                    Some(0) => None,
                    Some(n) if n >= 1 => Some(n),
                    _ => return Err(CoreError::invalid_text("request.scan_id_int")),
                },
            };
            Ok(StorageCommand::Items { scan_id, category, offset, limit })
        }
        "storage.preview" => {
            only_keys(args, &["scan_id", "item_ids"])?;
            Ok(StorageCommand::Preview { scan_id: req_id(args, "scan_id")?, item_ids: req_ids(args, "item_ids", MAX_PREVIEW_ITEMS)? })
        }
        "storage.execute" => {
            only_keys(args, &["token", "risk_token"])?;
            let risk_token = match args.get("risk_token") {
                None | Some(Value::Null) => None,
                Some(_) => Some(req_str(args, "risk_token")?),
            };
            Ok(StorageCommand::Execute { token: req_str(args, "token")?, risk_token })
        }
        "storage.confirm_risk" => {
            only_keys(args, &["token"])?;
            Ok(StorageCommand::ConfirmRisk { token: req_str(args, "token")? })
        }
        "storage.rule_add" => {
            only_keys(args, &["path", "category"])?;
            let category = opt_str(args, "category")?
                .and_then(|s| Category::parse(&s))
                .filter(|c| crate::storage::rules::USER_RULE_CATEGORIES.contains(c))
                .ok_or_else(|| CoreError::invalid_text("request.category_values"))?;
            Ok(StorageCommand::RuleAdd { path: req_path(args, "path")?, category })
        }
        "storage.open_windirstat" => {
            only_keys(args, &["path"])?;
            Ok(StorageCommand::OpenWinDirStat { path: req_path(args, "path")? })
        }
        _ => Err(CoreError::text(ErrorCode::UnsupportedType, "request.unsupported_cmd")),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn dec(text: &str) -> Result<Option<StorageRequest>, RequestError> {
        StorageRequest::decode(text)
    }

    #[test]
    fn other_families_pass_through() {
        assert_eq!(dec(r#"{"v":1,"id":1,"cmd":"overview.get"}"#).unwrap(), None);
        assert_eq!(dec(r#"{"v":1,"id":1,"cmd":"modes.list"}"#).unwrap(), None);
    }

    #[test]
    fn parses_every_storage_command() {
        let ok = |t: &str| dec(t).unwrap().unwrap().command;
        assert_eq!(
            ok(r#"{"v":1,"id":1,"cmd":"storage.scan","args":{"scope":"rules"}}"#),
            StorageAny::Storage(StorageCommand::Scan { scope: ScanScope::Rules, root_path: None })
        );
        assert_eq!(ok(r#"{"v":1,"id":1,"cmd":"storage.status"}"#), StorageAny::Storage(StorageCommand::Status));
        assert_eq!(ok(r#"{"v":1,"id":1,"cmd":"storage.cancel"}"#), StorageAny::Storage(StorageCommand::Cancel));
        assert_eq!(
            ok(r#"{"v":1,"id":1,"cmd":"storage.items","args":{"scan_id":3,"category":"unknown","limit":500}}"#),
            StorageAny::Storage(StorageCommand::Items { scan_id: Some(3), category: Some(Category::Unknown), offset: 0, limit: 500 })
        );
        assert_eq!(
            ok(r#"{"v":1,"id":1,"cmd":"storage.preview","args":{"scan_id":3,"item_ids":[1,2]}}"#),
            StorageAny::Storage(StorageCommand::Preview { scan_id: 3, item_ids: vec![1, 2] })
        );
        assert_eq!(
            ok(r#"{"v":1,"id":1,"cmd":"storage.execute","args":{"token":"sp1-5"}}"#),
            StorageAny::Storage(StorageCommand::Execute { token: "sp1-5".into(), risk_token: None })
        );
        assert_eq!(
            ok(r#"{"v":1,"id":1,"cmd":"storage.execute","args":{"token":"sp1-5","risk_token":"ab"}}"#),
            StorageAny::Storage(StorageCommand::Execute { token: "sp1-5".into(), risk_token: Some("ab".into()) })
        );
        assert_eq!(
            ok(r#"{"v":1,"id":1,"cmd":"storage.confirm_risk","args":{"token":"sp1-5"}}"#),
            StorageAny::Storage(StorageCommand::ConfirmRisk { token: "sp1-5".into() })
        );
        assert!(matches!(
            ok(r#"{"v":1,"id":1,"cmd":"storage.rule_add","args":{"path":"C:\\x","category":"large_file"}}"#),
            StorageAny::Storage(StorageCommand::RuleAdd { category: Category::LargeFile, .. })
        ));
        assert!(matches!(
            ok(r#"{"v":1,"id":1,"cmd":"storage.open_windirstat","args":{"path":"C:\\x"}}"#),
            StorageAny::Storage(StorageCommand::OpenWinDirStat { .. })
        ));
    }

    #[test]
    fn argument_rules() {
        for t in [
            r#"{"v":1,"id":1,"cmd":"storage.scan"}"#,
            r#"{"v":1,"id":1,"cmd":"storage.scan","args":{"scope":"all"}}"#,
            r#"{"v":1,"id":1,"cmd":"storage.scan","args":{"scope":"folder","root_path":""}}"#,
            r#"{"v":1,"id":1,"cmd":"storage.items","args":{"scan_id":1,"limit":501}}"#,
            r#"{"v":1,"id":1,"cmd":"storage.items","args":{"scan_id":-1}}"#,
            r#"{"v":1,"id":1,"cmd":"storage.items","args":{"scan_id":1,"category":"x"}}"#,
            r#"{"v":1,"id":1,"cmd":"storage.preview","args":{"scan_id":1,"item_ids":[]}}"#,
            r#"{"v":1,"id":1,"cmd":"storage.preview","args":{"scan_id":1,"item_ids":[0]}}"#,
            r#"{"v":1,"id":1,"cmd":"storage.execute","args":{}}"#,
            r#"{"v":1,"id":1,"cmd":"storage.execute","args":{"token":"t","trigger":"remote"}}"#,
            r#"{"v":1,"id":1,"cmd":"storage.execute","args":{"token":"t","risk_token":""}}"#,
            r#"{"v":1,"id":1,"cmd":"storage.confirm_risk","args":{}}"#,
            r#"{"v":1,"id":1,"cmd":"storage.confirm_risk","args":{"token":"t","keys":[]}}"#,
            r#"{"v":1,"id":1,"cmd":"storage.rule_add","args":{"path":"C:\\x","category":"regenerable"}}"#,
            r#"{"v":1,"id":1,"cmd":"storage.status","args":{"x":1}}"#,
        ] {
            let e = dec(t).unwrap_err();
            assert_eq!((e.id, e.error.code), (Some(1), ErrorCode::InvalidRequest), "{t}");
        }
        let e = dec(r#"{"v":1,"id":2,"cmd":"storage.delete_all"}"#).unwrap_err();
        assert_eq!(e.error.code, ErrorCode::UnsupportedType);
    }
}
