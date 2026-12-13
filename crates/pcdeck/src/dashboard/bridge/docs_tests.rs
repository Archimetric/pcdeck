//! 다리의 문서 명령 (R13 T-P — `docs.get`) — 막대·패널 해석기보다 먼저 가르는 순서, 화면 스레드에서 바로 답함(작업표 없음), 모르는 `docs.*`·인자 거부,
//! 모든 문서가 한·영으로 응답에 실림. 이 PC·네트워크·DB 를 읽지 않는다(앱에 담긴 글).

use super::*;
use pcdeck_core::json::{self, Value};

/// 어떤 명령도 부르면 안 되는 호스트 — `docs.*` 는 호스트를 거치지 않는다.
struct Nothing;

impl Host for Nothing {
    fn mode_engine(&mut self) -> Result<Arc<Engine>, CoreError> {
        panic!("문서 시험은 모드 엔진을 부르지 않는다")
    }
    fn overview(&mut self) -> Result<Overview, CoreError> {
        panic!("문서 시험은 R1 명령을 부르지 않는다")
    }
    fn processes_top(&mut self, _: usize) -> Result<Payload, CoreError> {
        panic!("문서 시험은 R1 명령을 부르지 않는다")
    }
    fn config_get(&mut self, _: Option<&[String]>) -> Result<Vec<SettingEntry>, CoreError> {
        panic!("문서 시험은 R1 명령을 부르지 않는다")
    }
    fn config_set(&mut self, _: &str, _: &str) -> Result<SettingEntry, CoreError> {
        panic!("문서 시험은 R1 명령을 부르지 않는다")
    }
    fn diagnostics(&mut self) -> Result<Payload, CoreError> {
        panic!("문서 시험은 R1 명령을 부르지 않는다")
    }
    fn safemode_clear(&mut self) -> Result<bool, CoreError> {
        panic!("문서 시험은 R1 명령을 부르지 않는다")
    }
    fn subscribe_overview(&mut self) {
        panic!("문서 시험은 R1 명령을 부르지 않는다")
    }
}

fn text(id: i64, cmd: &str, args: &str) -> String {
    if args.is_empty() {
        format!(r#"{{"v":1,"id":{id},"cmd":"{cmd}"}}"#)
    } else {
        format!(r#"{{"v":1,"id":{id},"cmd":"{cmd}","args":{args}}}"#)
    }
}

fn parsed(out: &str) -> Value {
    json::parse(out).unwrap_or_else(|e| panic!("JSON 아님: {out} ({e:?})"))
}

fn code_of(out: &str) -> String {
    parsed(out).get("error").and_then(|e| e.get("code")).and_then(Value::as_str).unwrap_or("").to_owned()
}

/// 다섯 문서(면책·개인정보·이용 조건·오픈소스 고지·라이선스) 모두 화면 스레드에서 바로 답한다(작업표 없음) — 응답 `{doc, lang, text}`.
#[test]
fn every_document_replies_immediately() {
    for doc in ["disclaimer", "privacy", "terms", "notices", "license"] {
        let args = format!(r#"{{"doc":"{doc}"}}"#);
        let Routed::Reply(out) = route(&text(11, "docs.get", &args), &mut Nothing) else { panic!("{doc}: 작업표가 되면 안 된다") };
        let v = parsed(&out);
        assert_eq!(v.get("id").and_then(Value::as_i64), Some(11), "{doc}");
        let ok = v.get("ok").unwrap_or_else(|| panic!("{doc}: {out:.200}"));
        assert_eq!(ok.get("doc").and_then(Value::as_str), Some(doc));
        assert!(matches!(ok.get("lang").and_then(Value::as_str), Some("ko" | "en")), "{doc}");
        assert!(ok.get("text").and_then(Value::as_str).is_some_and(|t| t.len() > 1000), "{doc}: 글이 비었다");
    }
}

#[test]
fn unknown_docs_commands_and_arguments_are_rejected_in_the_bridge() {
    for cmd in ["docs.anything", "docs.list", "DOCS.GET", "docs."] {
        let Routed::Reply(out) = route(&text(1, cmd, r#"{"doc":"terms"}"#), &mut Nothing) else { panic!("{cmd}: 작업이 되면 안 된다") };
        assert_eq!(code_of(&out), "UNSUPPORTED_TYPE", "{cmd}");
    }
    for args in ["", "{}", r#"{"doc":"other"}"#, r#"{"doc":7}"#, r#"{"doc":"terms","x":1}"#] {
        let Routed::Reply(out) = route(&text(2, "docs.get", args), &mut Nothing) else { panic!("{args}: 인자 거부") };
        assert_eq!(code_of(&out), "INVALID_REQUEST", "{args}");
        assert_eq!(parsed(&out).get("id").and_then(Value::as_i64), Some(2));
    }
}

/// 오류 응답은 문구 표의 글(키)로 풀린다 — 키 이름이 그대로 보이지 않는다.
#[test]
fn bad_document_name_message_comes_from_the_table() {
    let Routed::Reply(out) = route(&text(3, "docs.get", r#"{"doc":"other"}"#), &mut Nothing) else { panic!("거부") };
    let msg = parsed(&out).get("error").and_then(|e| e.get("message_ko")).and_then(Value::as_str).unwrap_or("").to_owned();
    assert!(msg.contains("disclaimer") && msg.contains("license") && !msg.contains("request.doc_values"), "{msg}");
}
