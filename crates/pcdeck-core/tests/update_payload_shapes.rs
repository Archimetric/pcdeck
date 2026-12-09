//! R6 S6 — `update.*` 응답 모양 고정(R3-D10 유형 스윕 — `summary_payload_shapes.rs` 와 같은 방식, 파일만 다르다).
//!
//! 실제 응답 함수(`ipc::update::status_value`·`check_value`·`install_value`·`restart_value`)로 응답을 만들어 모양(키·값 종류)을 뽑고
//! `tests/r6/s6_payload_shapes.json` 과 같은지 본다. 화면 자기 시험(`tests/r6/s6_update_unit.js`)의 가짜 브리지는 매 응답을 이 모양과 대조한다.
//! 응답을 바꿨으면 `PCDECK_UPDATE_SHAPES=1` 로 이 시험을 돌려 파일을 다시 쓴다(사람이 차이를 확인).
//!
//! 모양 = 객체 → 키별 모양, 배열 → 첫 원소의 모양, 수 → "number", 글자 → "string", 참거짓 → "bool", null → null(이 칸은 값이 없을 수 있어 종류를 따지지 않음).

use pcdeck_core::ipc::update::{InstallView, Placement, StatusExtra, check_value, install_launch_value, install_value, restart_value, status_value};
use pcdeck_core::json::{self, Object, Value};
use pcdeck_core::update::service::{CheckRequest, InstallRequest};
use pcdeck_core::update::state::{Problem, Reason, State, UpdateStatus};
use pcdeck_core::update::version::Version;
use std::path::PathBuf;

fn fixture_path() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("..").join("..").join("tests").join("r6").join("s6_payload_shapes.json")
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

fn status(state: State, offered: Option<Version>, problem: Option<Problem>) -> UpdateStatus {
    UpdateStatus {
        enabled: true,
        source_set: true,
        state,
        current: Version(0, 1, 0),
        offered,
        notes_ko: offered.map(|_| "첫 줄\n둘째 줄".to_owned()),
        last_check_ms: Some(1_795_134_600_000),
        problem,
        notice_ko: None,
    }
}

fn shapes() -> Value {
    let here = InstallView { installed: Some(Version(0, 1, 0)), placement: Placement::Here, restart_needed: false };
    let none = InstallView { installed: None, placement: Placement::NoInfo, restart_needed: false };
    let x = |view: InstallView| StatusExtra { launch_failed: false, view };
    let statuses = vec![
        shape(&status_value(&status(State::Available, Some(Version(0, 2, 0)), None), &x(here))),
        shape(&status_value(&status(State::Idle, None, None), &x(none))),
        shape(&status_value(&status(State::Failed, None, Some(Problem::Rejected(Reason::Network))), &x(here))),
    ];
    let checks = vec![shape(&check_value(CheckRequest::Started)), shape(&check_value(CheckRequest::TooSoon))];
    let installs = vec![
        shape(&install_value(InstallRequest::Started)),
        shape(&install_value(InstallRequest::NotOffered)),
        shape(&install_launch_value(false)),
    ];
    let restarts = vec![shape(&restart_value(true)), shape(&restart_value(false))];
    let mut o = Object::new();
    o.insert(
        "_about".into(),
        Value::from(
            "update.* 응답 모양(R6 S6) — crates/pcdeck-core/tests/update_payload_shapes.rs 가 실제 응답 함수로 만든다. 손으로 고치지 말고 PCDECK_UPDATE_SHAPES=1 로 그 시험을 돌린다. 화면 자기 시험(tests/r6/s6_update_unit.js)의 가짜 응답은 이 모양을 따라야 한다.",
        ),
    );
    o.insert("update.status".into(), Value::Array(statuses));
    o.insert("update.check".into(), Value::Array(checks));
    o.insert("update.install".into(), Value::Array(installs));
    o.insert("update.restart".into(), Value::Array(restarts));
    Value::Object(o)
}

#[test]
fn update_payload_shapes_match_fixture() {
    let want = json::to_string_pretty(&shapes()).replace("\r\n", "\n") + "\n";
    let path = fixture_path();
    if std::env::var("PCDECK_UPDATE_SHAPES").ok().as_deref() == Some("1") {
        std::fs::write(&path, &want).unwrap();
        return;
    }
    let have = std::fs::read_to_string(&path).unwrap_or_default().replace("\r\n", "\n");
    assert_eq!(have, want, "tests/r6/s6_payload_shapes.json 이 실제 응답 모양과 다르다 — PCDECK_UPDATE_SHAPES=1 로 다시 써라");
}
