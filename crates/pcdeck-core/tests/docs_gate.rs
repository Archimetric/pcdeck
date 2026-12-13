//! R13 T-P — `docs.*` 대시보드 전용 문지기. 막대·패널·시험 제어 쪽의 모든 텍스트 해석기가 `docs.get` 을 명령으로 알아보기 전에 `LOCAL_REFUSED` 로
//! 거부하고, 대시보드 해석기(`DocsRequest`)만 받는다. 기기 간 메시지 종류에도 없다. 파일·DB 를 만들지 않는다.

use pcdeck_core::error::ErrorCode;
use pcdeck_core::ipc::docs::{DocId, DocsCommand, DocsRequest};
use pcdeck_core::ipc::request::{Request, RequestError};
use pcdeck_core::ipc::tools::{self, Bridge};
use pcdeck_core::ipc::widgets::{MediaWidgetRequest, WidgetRequest, decode_widget_any};
use pcdeck_core::ipc::{ModeRequest, OptimizeRequest, decode_any};
use pcdeck_core::peers::types::MsgType;

const REFUSED_TEXTS: [&str; 5] = [
    r#"{"v":1,"id":71,"cmd":"docs.get","args":{"doc":"terms"}}"#,
    r#"{"v":1,"id":72,"cmd":"docs.get"}"#,
    r#"{"v":1,"id":73,"cmd":"Docs.Get","args":{"doc":"notices"}}"#,
    r#"{"v":1,"id":74,"cmd":"docs.anything_later"}"#,
    r#"{"v":1,"id":75,"cmd":"docs.get","args":{"doc":"license"}}"#,
];

fn assert_refused(what: &str, id: i64, r: Result<(), RequestError>) {
    let e = r.unwrap_err();
    assert_eq!((e.error.code, e.id), (ErrorCode::LocalRefused, Some(id)), "{what}");
    assert_eq!(e.error.message_ko, tools::REFUSED_MESSAGE, "{what}");
}

#[test]
fn bar_and_panel_side_refuses_every_docs_command() {
    for (text, id) in REFUSED_TEXTS.iter().zip(71..) {
        assert_refused("check_text", id, tools::check_text(Bridge::BarPanel, text));
        assert!(tools::check_text(Bridge::Dashboard, text).is_ok(), "{text}");
        assert_refused("ModeRequest::decode", id, ModeRequest::decode(text).map(drop));
        assert_refused("OptimizeRequest::decode", id, OptimizeRequest::decode(text).map(drop));
        assert_refused("decode_any", id, decode_any(text).map(drop));
        assert_refused("Request::decode", id, Request::decode(text).map(drop));
        assert_refused("WidgetRequest::decode", id, WidgetRequest::decode(text).map(drop));
        assert_refused("MediaWidgetRequest::decode", id, MediaWidgetRequest::decode(text).map(drop));
        assert_refused("decode_widget_any", id, decode_widget_any(text).map(drop));
    }
}

#[test]
fn dashboard_parser_accepts_the_command() {
    let r = DocsRequest::decode(REFUSED_TEXTS[0]).unwrap().unwrap();
    assert_eq!((r.id, r.command), (71, DocsCommand::Get { doc: DocId::Terms }));
    assert_eq!(DocsCommand::NAMES, ["docs.get"]);
}

#[test]
fn peers_message_types_have_no_docs_path() {
    for kind in MsgType::ALL {
        let k = kind.as_str().to_ascii_lowercase();
        assert!(!k.starts_with("docs"), "{k}");
    }
    assert_eq!(MsgType::parse("docs.get"), None);
}
