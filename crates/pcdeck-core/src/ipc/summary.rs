//! IF-09 요약 내보내기 명령 (03 §5.10 "요약 내보내기" 행, F-17) — 대시보드 홈 "나의 기록" 카드의 [요약 내보내기]만 쓴다. 처리 대상은
//! [`crate::summary`]. 이 파일은 파일·DB 에 직접 닿지 않는다(해석과 응답 모양만).
//!
//! | 명령 | 인자 | 응답 `ok` | 오류 |
//! |---|---|---|---|
//! | `summary.preview` | `alias?`(글자·숫자·`-`·`_`·공백 1~24자, 없거나 비면 `pc1`) | [`preview_value`] `{json, token}` — `json` 은 저장될 파일의 **전체 내용**, `token` 은 1회용·5분 만료 | `INVALID_REQUEST`(별칭)·`LOCAL_REFUSED`·`INTERNAL` |
//! | `summary.export` | `token`(`summary.preview` 가 준 것) | [`export_value`] `{saved, canceled, file_name, size_bytes}` — **경로 없음, 파일 이름만** | `PREVIEW_EXPIRED`(없음·만료·이미 씀)·`INVALID_REQUEST`(데이터 폴더 안)·`BUSY`(대화상자가 이미 열림)·`INTERNAL`·`LOCAL_REFUSED` |
//!
//! **이 명령들은 화면에서만 들어온다** — 기기 간 메시지 처리기·패널에는 대응 경로가 없다(`peers::types::MsgType` 는 닫힌 열거형이고 이 이름이
//! 없다. 코어 `decode_any` 도 모르는 명령으로 거절한다). 저장 위치는 인자로 받지 않는다 — 사용자가 표준 저장 대화상자에서만 고른다.

use super::modes::only_keys;
use super::request::{Args, RequestError, envelope};
use crate::error::{CoreError, ErrorCode};
use crate::json::{Object, Value};
use crate::summary::alias::Alias;
use crate::summary::store::TOKEN_LEN;

/// 화면·오류 문구 (03 `[R6 S2 화면]` 원문 — 시험이 03 과 대조한다).
/// 원본 = 문구 표 `resp_history.rs`, 여기는 그 한국어(앱 크레이트 호환 — T-B4b 에서 키로).
pub mod text {
    use crate::i18n::table::resp_history as t;

    /// 별칭 규칙 위반
    pub const ALIAS_RULE: &str = t::ALIAS_RULE.ko;
    /// 앱이 DB 를 읽을 수 없는 실행(안전 모드·시작 전)
    pub const UNAVAILABLE: &str = t::SUMMARY_UNAVAILABLE.ko;
    /// 요약을 읽지 못함
    pub const READ_FAILED: &str = t::SUMMARY_READ_FAILED.ko;
    /// 토큰이 없다·만료됐다·이미 썼다
    pub const TOKEN_GONE: &str = t::TOKEN_GONE.ko;
    /// 표준 저장 대화상자 제목
    pub const DIALOG_TITLE: &str = t::DIALOG_TITLE.ko;
    /// 표준 저장 대화상자 형식 칸
    pub const FILTER_NAME: &str = t::FILTER_NAME.ko;
    pub use crate::ipc::history::text::DIALOG_BUSY;
    pub use crate::history::export::text::{INSIDE_DATA_FOLDER, WRITE_FAILED};
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum SummaryCommand {
    Preview { alias: Alias },
    Export { token: String },
}

impl SummaryCommand {
    pub const NAMES: [&'static str; 2] = ["summary.preview", "summary.export"];

    pub fn name(&self) -> &'static str {
        match self {
            SummaryCommand::Preview { .. } => "summary.preview",
            SummaryCommand::Export { .. } => "summary.export",
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SummaryRequest {
    pub id: i64,
    pub command: SummaryCommand,
}

/// 이 묶음의 명령 이름인가(`summary.` 로 시작).
pub fn is_summary_family(cmd: &str) -> bool {
    cmd.starts_with("summary.")
}

impl SummaryRequest {
    /// 다른 묶음이면 `Ok(None)`, 이 묶음인데 모르는 명령·인자 오류면 `UNSUPPORTED_TYPE`·`INVALID_REQUEST`.
    pub fn decode(text: &str) -> Result<Option<SummaryRequest>, RequestError> {
        let (id, cmd, args) = envelope(text)?;
        Self::from_args(id, &cmd, &args)
    }

    /// 다리가 봉투를 한 번만 풀고 명령 이름으로 묶음을 고른 뒤 넘기는 길.
    pub fn from_parts(id: i64, cmd: &str, args: Object) -> Result<Option<SummaryRequest>, RequestError> {
        let args = Args(args);
        Self::from_args(id, cmd, &args)
    }

    fn from_args(id: i64, cmd: &str, args: &Object) -> Result<Option<SummaryRequest>, RequestError> {
        if !is_summary_family(cmd) {
            return Ok(None);
        }
        let command = parse(cmd, args).map_err(|error| RequestError { id: Some(id), error })?;
        Ok(Some(SummaryRequest { id, command }))
    }
}

fn parse(cmd: &str, args: &Object) -> Result<SummaryCommand, CoreError> {
    match cmd {
        "summary.preview" => {
            only_keys(args, &["alias"])?;
            let alias = match args.get("alias") {
                None | Some(Value::Null) => Alias::default_alias(),
                Some(Value::String(s)) => Alias::parse(s).map_err(|_| CoreError::invalid_text(crate::i18n::table::resp_history::ALIAS_RULE.key))?,
                Some(_) => return Err(CoreError::invalid_text("request.alias_string")),
            };
            Ok(SummaryCommand::Preview { alias })
        }
        "summary.export" => {
            only_keys(args, &["token"])?;
            match args.get("token") {
                Some(Value::String(t)) if t.len() == TOKEN_LEN && t.bytes().all(|b| b.is_ascii_hexdigit()) => {
                    Ok(SummaryCommand::Export { token: t.clone() })
                }
                Some(_) => Err(CoreError::invalid_text("request.summary_token")),
                None => Err(CoreError::invalid_text("request.token_required")),
            }
        }
        _ => Err(CoreError::text(ErrorCode::UnsupportedType, "request.unsupported_cmd")),
    }
}

/// `summary.preview` 응답 — 파일 전체 내용과 1회용 토큰.
pub fn preview_value(json: &str, token: &str) -> Value {
    Value::object([("json", Value::from(json)), ("token", Value::from(token))])
}

/// `summary.export` 응답. `None` = 사용자가 대화상자를 취소함.
pub fn export_value(saved: Option<(&str, usize)>) -> Value {
    match saved {
        Some((file_name, size)) => Value::object([
            ("saved", Value::from(true)),
            ("canceled", Value::from(false)),
            ("file_name", Value::from(file_name)),
            ("size_bytes", Value::from(i64::try_from(size).unwrap_or(i64::MAX))),
        ]),
        None => Value::object([
            ("saved", Value::from(false)),
            ("canceled", Value::from(true)),
            ("file_name", Value::Null),
            ("size_bytes", Value::from(0i64)),
        ]),
    }
}

/// 토큰이 없다·만료됐다·이미 썼다 → `PREVIEW_EXPIRED`(다시 미리보기).
pub fn token_gone() -> CoreError {
    CoreError::text(ErrorCode::PreviewExpired, crate::i18n::table::resp_history::TOKEN_GONE.key)
}

/// 요약을 읽지 못함 → `INTERNAL`.
pub fn read_error() -> CoreError {
    CoreError::text(ErrorCode::Internal, crate::i18n::table::resp_history::SUMMARY_READ_FAILED.key)
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use super::*;

    fn dec(t: &str) -> Result<Option<SummaryRequest>, RequestError> {
        SummaryRequest::decode(t)
    }

    const TOKEN: &str = "0123456789abcdef0123456789abcdef";

    #[test]
    fn parses_commands_and_rejects_bad_args() {
        assert_eq!(dec(r#"{"v":1,"id":1,"cmd":"history.series","args":{"range":"7d"}}"#).unwrap(), None);
        let ok = |t: &str| dec(t).unwrap().unwrap().command;
        assert_eq!(
            ok(r#"{"v":1,"id":1,"cmd":"summary.preview","args":{"alias":"  내 PC  "}}"#),
            SummaryCommand::Preview { alias: Alias::parse("내 PC").unwrap() }
        );
        assert_eq!(ok(r#"{"v":1,"id":1,"cmd":"summary.preview"}"#), SummaryCommand::Preview { alias: Alias::default_alias() });
        assert_eq!(ok(r#"{"v":1,"id":1,"cmd":"summary.preview","args":{"alias":""}}"#), SummaryCommand::Preview { alias: Alias::default_alias() });
        assert_eq!(
            ok(&format!(r#"{{"v":1,"id":2,"cmd":"summary.export","args":{{"token":"{TOKEN}"}}}}"#)),
            SummaryCommand::Export { token: TOKEN.to_owned() }
        );
        for t in [
            r#"{"v":1,"id":1,"cmd":"summary.preview","args":{"alias":"a/b"}}"#,
            r#"{"v":1,"id":1,"cmd":"summary.preview","args":{"alias":"xxxxxxxxxxxxxxxxxxxxxxxxx"}}"#,
            r#"{"v":1,"id":1,"cmd":"summary.preview","args":{"alias":5}}"#,
            r#"{"v":1,"id":1,"cmd":"summary.preview","args":{"alias":"a","x":1}}"#,
            r#"{"v":1,"id":1,"cmd":"summary.export"}"#,
            r#"{"v":1,"id":1,"cmd":"summary.export","args":{"token":"short"}}"#,
            r#"{"v":1,"id":1,"cmd":"summary.export","args":{"token":"zzzz456789abcdef0123456789abcdef"}}"#,
            r#"{"v":1,"id":1,"cmd":"summary.export","args":{"token":7}}"#,
        ] {
            let e = dec(t).unwrap_err();
            assert_eq!((e.id, e.error.code), (Some(1), ErrorCode::InvalidRequest), "{t}");
        }
        assert_eq!(dec(r#"{"v":1,"id":1,"cmd":"summary.delete"}"#).unwrap_err().error.code, ErrorCode::UnsupportedType);
    }

    #[test]
    fn page_cannot_choose_the_save_path() {
        // 경로 인자는 계약에 없다 — 저장 위치는 사용자가 대화상자에서만 고른다
        for t in [
            format!(r#"{{"v":1,"id":3,"cmd":"summary.export","args":{{"token":"{TOKEN}","path":"C:\\x.json"}}}}"#),
            format!(r#"{{"v":1,"id":3,"cmd":"summary.export","args":{{"token":"{TOKEN}","file":"x"}}}}"#),
        ] {
            assert_eq!(dec(&t).unwrap_err().error.code, ErrorCode::InvalidRequest);
        }
    }

    #[test]
    fn the_core_decoder_and_the_peer_message_table_do_not_know_these_commands() {
        // 기기 간 경로: 메시지 종류는 닫힌 열거형이고 요약 명령 이름이 없다
        for name in SummaryCommand::NAMES {
            assert!(crate::peers::types::MsgType::parse(name).is_none(), "{name}");
        }
        // 막대·패널 쪽 해석기(`decode_any`)는 모르는 명령으로 거절한다
        for name in SummaryCommand::NAMES {
            let e = super::super::decode_any(&format!(r#"{{"v":1,"id":1,"cmd":"{name}"}}"#)).unwrap_err();
            assert_eq!(e.error.code, ErrorCode::UnsupportedType, "{name}");
        }
    }

    #[test]
    fn replies_carry_a_file_name_and_never_a_path() {
        let v = export_value(Some(("pcdeck-summary-pc1-20261120.json", 1234)));
        assert_eq!(v.get("file_name").and_then(Value::as_str), Some("pcdeck-summary-pc1-20261120.json"));
        assert_eq!(v.get("size_bytes").and_then(Value::as_i64), Some(1234));
        let c = export_value(None);
        assert_eq!((c.get("saved").and_then(Value::as_bool), c.get("canceled").and_then(Value::as_bool)), (Some(false), Some(true)));
        assert!(c.get("file_name").is_some_and(Value::is_null));
        assert_eq!(preview_value("{}", TOKEN).as_object().map(|o| o.len()), Some(2));
    }
}
