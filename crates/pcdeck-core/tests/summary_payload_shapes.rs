//! R6 S2 — `summary.*` 응답 모양 고정(R3-D10 유형 스윕 — `history_payload_shapes.rs` 와 같은 방식, 파일만 다르다).
//!
//! 실제 요약 만들기(`summary::build`)·미리보기 보관(`PreviewStore`)·응답 함수(`ipc::summary::preview_value`·`export_value`)로 응답을 만들어
//! 모양(키·값 종류)을 뽑고 `tests/r6/s2_payload_shapes.json` 과 같은지 본다. 화면 자기 시험(`tests/r6/s2_summary_unit.js`)의 가짜 브리지는 매 응답을
//! 이 모양과 대조한다. 응답을 바꿨으면 `PCDECK_UPDATE_SHAPES=1` 로 이 시험을 돌려 파일을 다시 쓴다(사람이 차이를 확인).
//!
//! 모양 = 객체 → 키별 모양, 배열 → 첫 원소의 모양, 수 → "number", 글자 → "string", 참거짓 → "bool", null → null(이 칸은 값이 없을 수 있어 종류를
//! 따지지 않음 — 취소 응답의 `file_name`).

mod common;

use pcdeck_core::ipc::summary::{export_value, preview_value};
use pcdeck_core::json::{self, Object, Value};
use pcdeck_core::summary::alias::Alias;
use pcdeck_core::summary::build;
use pcdeck_core::summary::store::PreviewStore;
use std::path::PathBuf;

const NOW: i64 = 1_795_134_600_000;

fn fixture_path() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("..").join("..").join("tests").join("r6").join("s2_payload_shapes.json")
}

fn shape(v: &Value) -> Value {
    match v {
        Value::Null => Value::Null,
        Value::Bool(_) => Value::from("bool"),
        Value::Number(_) => Value::from("number"),
        Value::String(_) => Value::from("string"),
        Value::Array(a) => Value::Array(a.first().map(shape).into_iter().collect()),
        Value::Object(o) => Value::Object(o.iter().map(|(k, x)| (k.clone(), shape(x))).collect()),
    }
}

fn shapes() -> Value {
    let db = common::open_test_db("summary-shapes");
    let report = build(db.conn(), &Alias::parse("pc1").unwrap(), NOW).unwrap();
    let text = report.text().to_owned();
    let store = PreviewStore::new();
    let token = store.put("pc1", report.into_bytes(), NOW).unwrap();
    let preview = shape(&preview_value(&text, &token));
    let saved = shape(&export_value(Some(("pcdeck-summary-pc1-20261120.json", 1234))));
    let canceled = shape(&export_value(None));
    let mut o = Object::new();
    o.insert(
        "_about".into(),
        Value::from(
            "summary.* 응답 모양(R6 S2) — crates/pcdeck-core/tests/summary_payload_shapes.rs 가 실제 응답 함수로 만든다. 손으로 고치지 말고 PCDECK_UPDATE_SHAPES=1 로 그 시험을 돌린다. 화면 자기 시험(tests/r6/s2_summary_unit.js)의 가짜 응답은 이 모양을 따라야 한다.",
        ),
    );
    o.insert("summary.preview".into(), Value::Array(vec![preview]));
    o.insert("summary.export".into(), Value::Array(vec![saved, canceled]));
    Value::Object(o)
}

#[test]
fn summary_payload_shapes_match_fixture() {
    let want = json::to_string_pretty(&shapes()).replace("\r\n", "\n") + "\n";
    let path = fixture_path();
    if std::env::var("PCDECK_UPDATE_SHAPES").ok().as_deref() == Some("1") {
        std::fs::write(&path, &want).unwrap();
        return;
    }
    let have = std::fs::read_to_string(&path).unwrap_or_default().replace("\r\n", "\n");
    assert_eq!(have, want, "tests/r6/s2_payload_shapes.json 이 실제 응답 모양과 다르다 — PCDECK_UPDATE_SHAPES=1 로 다시 써라");
}
