//! IF-09 문서 명령 (R13 T-P — R-028 Q6 "앱 안에서 면책·개인정보·이용 조건·오픈소스 고지 열기"). **대시보드 전용**(F-00.18): 막대·패널·시험
//! 제어 쪽 해석기에서 `docs.*` 가 들어오면 [`super::tools::gate`] 가 엔진 전에 `LOCAL_REFUSED` 로 거부한다(접두어로 판정 — 앞으로 생길 이름 포함).
//! 기기 간 메시지 처리기에는 이 이름이 없다.
//!
//! | 명령 | 인자 | 응답 `ok` |
//! |---|---|---|
//! | `docs.get` | `doc` = `disclaimer`·`privacy`·`terms`·`notices`·`license` 중 하나 | `{ doc, lang, text }` |
//!
//! `text` = 앱 실행 파일에 담긴 글을 **지금 화면 언어 판**의 일반 글(마크다운 표기를 뺀 글, 줄바꿈은 LF)로 준 것이다. `lang` = 그 글의 언어(`ko`·`en`).
//! `notices`(오픈소스 고지)는 언어와 무관한 한 벌이라 `lang` 이 지금 화면 언어와 달라도 같은 글이다. `license` 는 소스 위치 안내(지금 화면 언어 판)
//! + 빈 줄 + 저장소 루트 `LICENSE`(GPL-3.0 원문, 변환 없이 그대로 — 줄바꿈 LF)이고 `lang` 은 그 안내의 언어다. 글은 앱에 든 것뿐이다 — 네트워크·파일·DB 를
//! 읽지 않는다(그래서 이 모듈은 해석만 하고, 글을 담은 곳은 앱의 `dashboard/docs_view.rs`). 인자가 없거나 `doc` 이 모르는 값이면 `INVALID_REQUEST`,
//! 모르는 `docs.*` 는 `UNSUPPORTED_TYPE`.

use super::modes::only_keys;
use super::request::{Args, RequestError, envelope};
use crate::error::{CoreError, ErrorCode};
use crate::json::{Object, Value};

/// 고를 수 있는 문서.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DocId {
    /// 면책 고지
    Disclaimer,
    /// 개인정보 안내
    Privacy,
    /// 이용 조건
    Terms,
    /// 오픈소스 고지(`THIRD_PARTY_NOTICES`)
    Notices,
    /// 라이선스 원문(저장소 루트 `LICENSE` — GPL-3.0) + 소스 위치 안내
    License,
}

impl DocId {
    pub const ALL: [DocId; 5] = [DocId::Disclaimer, DocId::Privacy, DocId::Terms, DocId::Notices, DocId::License];

    /// 인자·응답에 쓰는 이름.
    pub fn as_str(self) -> &'static str {
        match self {
            DocId::Disclaimer => "disclaimer",
            DocId::Privacy => "privacy",
            DocId::Terms => "terms",
            DocId::Notices => "notices",
            DocId::License => "license",
        }
    }

    pub fn parse(s: &str) -> Option<DocId> {
        DocId::ALL.into_iter().find(|d| d.as_str() == s)
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DocsCommand {
    Get { doc: DocId },
}

impl DocsCommand {
    pub const NAMES: [&'static str; 1] = ["docs.get"];

    pub fn name(&self) -> &'static str {
        match self {
            DocsCommand::Get { .. } => "docs.get",
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct DocsRequest {
    pub id: i64,
    pub command: DocsCommand,
}

/// `docs.` 로 시작하는 명령 이름인가(대소문자 무시 — 문지기가 닫는 쪽으로 판정하도록).
pub fn is_docs_family(cmd: &str) -> bool {
    cmd.as_bytes().get(..5).is_some_and(|p| p.eq_ignore_ascii_case(b"docs."))
}

impl DocsRequest {
    /// 다른 묶음이면 `Ok(None)`, `docs.` 인데 모르는 명령·인자 오류면 `UNSUPPORTED_TYPE`·`INVALID_REQUEST`.
    pub fn decode(text: &str) -> Result<Option<DocsRequest>, RequestError> {
        let (id, cmd, args) = envelope(text)?;
        Self::from_args(id, &cmd, &args)
    }

    /// 다리가 봉투를 한 번만 풀고 넘기는 길(`memory` 와 같다).
    pub fn from_parts(id: i64, cmd: &str, args: Object) -> Result<Option<DocsRequest>, RequestError> {
        Self::from_args(id, cmd, &Args(args))
    }

    fn from_args(id: i64, cmd: &str, args: &Object) -> Result<Option<DocsRequest>, RequestError> {
        if !is_docs_family(cmd) {
            return Ok(None);
        }
        let command = parse(cmd, args).map_err(|error| RequestError { id: Some(id), error })?;
        Ok(Some(DocsRequest { id, command }))
    }
}

fn parse(cmd: &str, args: &Object) -> Result<DocsCommand, CoreError> {
    match cmd {
        "docs.get" => {
            only_keys(args, &["doc"])?;
            let doc = match args.get("doc") {
                Some(Value::String(s)) => DocId::parse(s).ok_or_else(|| CoreError::invalid_text("request.doc_values"))?,
                Some(_) => return Err(CoreError::invalid_msg(crate::i18n::Msg::new("request.string").with("key", "doc".to_string()))),
                None => return Err(CoreError::invalid_msg(crate::i18n::Msg::new("request.required").with("key", "doc".to_string()))),
            };
            Ok(DocsCommand::Get { doc })
        }
        _ => Err(CoreError::text(ErrorCode::UnsupportedType, "request.unsupported_cmd")),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn text(args: &str) -> String {
        if args.is_empty() { r#"{"v":1,"id":5,"cmd":"docs.get"}"#.to_owned() } else { format!(r#"{{"v":1,"id":5,"cmd":"docs.get","args":{args}}}"#) }
    }

    #[test]
    fn parses_each_document_name() {
        for d in DocId::ALL {
            let r = DocsRequest::decode(&text(&format!(r#"{{"doc":"{}"}}"#, d.as_str()))).unwrap().unwrap();
            assert_eq!((r.id, r.command), (5, DocsCommand::Get { doc: d }));
            assert_eq!(DocId::parse(d.as_str()), Some(d));
        }
        assert_eq!(DocsCommand::NAMES, ["docs.get"]);
        assert_eq!(DocsRequest::decode(r#"{"v":1,"id":1,"cmd":"modes.list"}"#).unwrap(), None);
    }

    /// R-044: 문서 이름은 정확히 다섯(라이선스 포함) — 이름 목록이 오류 문구(`request.doc_values`)·화면 단추와 어긋나지 않게 고정한다.
    #[test]
    fn document_names_are_the_five_including_license() {
        assert_eq!(DocId::ALL.map(DocId::as_str), ["disclaimer", "privacy", "terms", "notices", "license"]);
        assert_eq!(DocId::parse("license"), Some(DocId::License));
        let r = DocsRequest::decode(&text(r#"{"doc":"license"}"#)).unwrap().unwrap();
        assert_eq!(r.command, DocsCommand::Get { doc: DocId::License });
        for bad in ["License", "LICENSE", "licence", "license ", "licenses"] {
            assert_eq!(DocId::parse(bad), None, "{bad:?}");
        }
    }

    #[test]
    fn rejects_bad_arguments_and_unknown_commands() {
        for args in ["", "{}", r#"{"doc":"other"}"#, r#"{"doc":3}"#, r#"{"doc":"terms","x":1}"#, r#"{"doc":"Terms"}"#] {
            let e = DocsRequest::decode(&text(args)).unwrap_err();
            assert_eq!((e.id, e.error.code), (Some(5), ErrorCode::InvalidRequest), "{args}");
        }
        for cmd in ["docs.anything", "docs.get.x", "docs.", "DOCS.LIST"] {
            let e = DocsRequest::decode(&format!(r#"{{"v":1,"id":1,"cmd":"{cmd}"}}"#)).unwrap_err();
            assert_eq!((e.id, e.error.code), (Some(1), ErrorCode::UnsupportedType), "{cmd}");
        }
        // 대소문자만 다른 `docs.get` 도 이 묶음이다(문지기와 같은 판정) — 모르는 이름이라 거부
        assert!(DocsRequest::decode(r#"{"v":1,"id":1,"cmd":"DOCS.GET","args":{"doc":"terms"}}"#).is_err());
    }

    #[test]
    fn family_is_by_prefix_ignoring_case() {
        for yes in ["docs.get", "docs.", "DOCS.x", "Docs.Get"] {
            assert!(is_docs_family(yes), "{yes}");
        }
        for no in ["docs", "docsx.a", "doc.get", "tools.docs.x", "", "문서.a"] {
            assert!(!is_docs_family(no), "{no}");
        }
    }
}
