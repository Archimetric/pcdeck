//! R7 S7 — `history.*` 응답 모양 고정(R3-D10 유형 스윕 — `storage_payload_shapes.rs` 와 같은 방식, 파일만 다르다).
//!
//! 실제 질의(`history::series::query`)·응답 함수(`ipc::history::series_value`·`export_value`)로 응답을 만들어 모양(키·값 종류)을 뽑고
//! `tests/r7/s7_payload_shapes.json` 과 같은지 본다. 화면 자기 시험(`tests/r7/s7_history_unit.js`)의 가짜 브리지는 매 응답을 이 모양과
//! 대조한다. 응답을 바꿨으면 `PCDECK_UPDATE_SHAPES=1` 로 이 시험을 돌려 파일을 다시 쓴다(사람이 차이를 확인).
//!
//! 모양 = 객체 → 키별 모양, 배열 → 첫 원소의 모양, 수 → "number", 글자 → "string", 참거짓 → "bool", null → null(이 칸은 값이 없을 수
//! 있어 종류를 따지지 않음). 값이 없을 수 있는 칸(`end_ms`·`total_phys_bytes`·`disk_total_bytes`)은 null 로 고정한다.

mod common;

use pcdeck_core::event_log::{self, Actor, EventKind, EventRecord, Level};
use pcdeck_core::history::export::ExportOutcome;
use pcdeck_core::history::{Range, series};
use pcdeck_core::ipc::history::{export_value, series_value};
use pcdeck_core::json::{self, Object, Value};
use rusqlite::params;
use std::path::PathBuf;

const MIN: i64 = 60_000;
const NOW: i64 = 1_763_510_400_000 + 7 * MIN;

fn fixture_path() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("..").join("..").join("tests").join("r7").join("s7_payload_shapes.json")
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

fn null_at(v: &mut Value, path: &[&str]) {
    match (v, path) {
        (Value::Object(o), [last]) => {
            o.insert((*last).to_owned(), Value::Null);
        }
        (Value::Object(o), [first, rest @ ..]) => {
            if let Some(x) = o.get_mut(*first) {
                null_at(x, rest);
            }
        }
        (Value::Array(a), _) => {
            if let Some(x) = a.first_mut() {
                null_at(x, path);
            }
        }
        _ => {}
    }
}

fn shapes() -> Value {
    let db = common::open_test_db("history-shapes");
    let c = db.conn();
    for i in 0..20 {
        c.execute(
            "INSERT INTO resource_samples (ts_ms, commit_used_bytes, commit_limit_bytes, avail_phys_bytes, total_phys_bytes, cpu_percent, \
             disk_free_bytes, disk_total_bytes) VALUES (?1, 5, 10, 4, 16, 3.5, 9, 10)",
            params![NOW - 600 * MIN + i * 30 * MIN],
        )
        .unwrap();
    }
    c.execute(
        "INSERT INTO mode_runs (preset_name, trigger_source, state, started_at_ms, applied_at_ms, reverted_at_ms) VALUES ('수업', 'manual', 'reverted', ?1, ?1, ?2)",
        params![NOW - 300 * MIN, NOW - 200 * MIN],
    )
    .unwrap();
    let rec = EventRecord::new(EventKind::GlitchMarker, Level::Info, Actor::User, NOW - 100 * MIN).detail("symptom", Value::from("audio"));
    event_log::write(c, &rec).unwrap();
    let s = series::query(c, Range::Day, &[], NOW, false).unwrap();
    assert!(!s.gaps.is_empty() && !s.runs.is_empty() && !s.glitches.is_empty() && s.metrics.iter().all(|m| !m.points.is_empty()));
    let mut ser = shape(&series_value(&s));
    for p in [&["total_phys_bytes"][..], &["disk_total_bytes"], &["runs", "end_ms"]] {
        null_at(&mut ser, p);
    }
    let saved = shape(&export_value(Some(&ExportOutcome { file_name: "a.csv".into(), sample_rows: 1, event_rows: 0, truncated: false })));
    let canceled = shape(&export_value(None));
    let mut o = Object::new();
    o.insert("_about".into(), Value::from(
        "history.* 응답 모양(R7 S7) — crates/pcdeck-core/tests/history_payload_shapes.rs 가 실제 질의·응답 함수로 만든다. 손으로 고치지 말고 PCDECK_UPDATE_SHAPES=1 로 그 시험을 돌린다. 화면 자기 시험(tests/r7/s7_history_unit.js)의 가짜 응답은 이 모양을 따라야 한다.",
    ));
    o.insert("history.series".into(), Value::Array(vec![ser]));
    o.insert("history.export_csv".into(), Value::Array(vec![saved, canceled]));
    Value::Object(o)
}

#[test]
fn history_payload_shapes_match_fixture() {
    let want = json::to_string_pretty(&shapes()).replace("\r\n", "\n") + "\n";
    let path = fixture_path();
    if std::env::var("PCDECK_UPDATE_SHAPES").ok().as_deref() == Some("1") {
        std::fs::write(&path, &want).unwrap();
        return;
    }
    let have = std::fs::read_to_string(&path).unwrap_or_default().replace("\r\n", "\n");
    assert_eq!(have, want, "tests/r7/s7_payload_shapes.json 이 실제 응답 모양과 다르다 — PCDECK_UPDATE_SHAPES=1 로 다시 써라");
}
