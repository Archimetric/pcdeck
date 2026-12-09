//! event_log 쓰기 — 행위자 필수, 어휘·level·actor·detail 규칙.

mod common;

use pcdeck_core::event_log::{self, Actor, EventKind, EventLogError, EventRecord, Level};
use pcdeck_core::json::Value;
use pcdeck_core::model::{CapabilityStatus, ProbeResult};

#[test]
fn glitch_marker_is_written_with_actor_and_sorted_detail() {
    let db = common::open_test_db("ev-glitch");
    let rec = EventRecord::new(EventKind::GlitchMarker, Level::Info, Actor::User, 77)
        .detail("source", "hotkey")
        .detail("symptom", "unspecified")
        .detail("zoom_running", 0i64);
    let id = event_log::write(db.conn(), &rec).unwrap();
    let (ts, kind, actor, detail): (i64, String, String, String) = db
        .conn()
        .query_row("SELECT ts_ms, kind, actor, detail_json FROM event_log WHERE id=?1", [id], |r| {
            Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?))
        })
        .unwrap();
    assert_eq!((ts, kind.as_str(), actor.as_str()), (77, "glitch_marker", "user"));
    assert_eq!(detail, r#"{"source":"hotkey","symptom":"unspecified","zoom_running":0}"#);
}

#[test]
fn no_detail_is_null() {
    let db = common::open_test_db("ev-null");
    let id = event_log::write(
        db.conn(),
        &EventRecord::new(EventKind::FirstRun, Level::Info, Actor::System, 1)
            .detail("app_version", "0.1.0")
            .detail("os_build", "10.0.26200"),
    )
    .unwrap();
    assert!(id > 0);
    let id2 = event_log::write(db.conn(), &EventRecord::new(EventKind::DiagExport, Level::Info, Actor::User, 2)).unwrap();
    let d: Option<String> =
        db.conn().query_row("SELECT detail_json FROM event_log WHERE id=?1", [id2], |r| r.get(0)).unwrap();
    assert_eq!(d, None);
}

#[test]
fn rule_violations_are_rejected_before_writing() {
    let db = common::open_test_db("ev-reject");
    let c = db.conn();
    let cases: Vec<(EventRecord, &str)> = vec![
        (EventRecord::new(EventKind::GlitchMarker, Level::Warn, Actor::User, 1), "level"),
        (EventRecord::new(EventKind::GlitchMarker, Level::Info, Actor::Auto, 1), "actor"),
        (EventRecord::new(EventKind::RemoteRequest, Level::Info, Actor::Remote, 1), "remote 기기 없음"),
        (EventRecord::new(EventKind::GlitchMarker, Level::Info, Actor::User, 1).detail("path", "x"), "모르는 키"),
        (
            EventRecord::new(EventKind::InternalError, Level::Error, Actor::System, 1).detail("module", r"C:\Users\x"),
            "경로 값",
        ),
        (
            EventRecord::new(EventKind::InternalError, Level::Error, Actor::System, 1).detail("module", "수집기"),
            "한글 값",
        ),
        (
            EventRecord::new(EventKind::InternalError, Level::Error, Actor::System, 1).detail("module", "a b"),
            "공백 값",
        ),
        (
            EventRecord::new(EventKind::InternalError, Level::Error, Actor::System, 1)
                .detail("code", Value::Array(vec![])),
            "중첩 값",
        ),
        (
            EventRecord::new(EventKind::InternalError, Level::Error, Actor::System, 1).detail("code", true),
            "불리언 값",
        ),
        (
            EventRecord::new(EventKind::InternalError, Level::Error, Actor::System, 1).detail("module", "x".repeat(65)),
            "긴 값",
        ),
        (
            EventRecord::new(EventKind::WakeResult, Level::Info, Actor::User, 1).subject("device: x"),
            "subject 공백",
        ),
    ];
    for (rec, why) in cases {
        let r = event_log::write(c, &rec);
        assert!(r.is_err(), "{why} 는 거부해야 함");
        assert!(!matches!(r, Err(EventLogError::Sqlite(_))), "{why}: DB 가 아니라 규칙이 막아야 함");
    }
    let n: i64 = c.query_row("SELECT count(*) FROM event_log", [], |r| r.get(0)).unwrap();
    assert_eq!(n, 0);
}

#[test]
fn every_kind_name_is_unique_and_parses() {
    let mut names: Vec<&str> = EventKind::ALL.iter().map(|k| k.as_str()).collect();
    for k in EventKind::ALL {
        assert_eq!(EventKind::parse(k.as_str()), Some(k));
        assert!(!k.spec().levels.is_empty() && !k.spec().actors.is_empty());
    }
    names.sort_unstable();
    names.dedup();
    assert_eq!(names.len(), EventKind::ALL.len());
    assert_eq!(EventKind::parse("made_up_kind"), None);
}

#[test]
fn capability_probe_record() {
    let db = common::open_test_db("ev-cap");
    let ok = CapabilityStatus { capability: "pdh_page_input".into(), result: ProbeResult::Ok, code: None };
    let bad = CapabilityStatus { capability: "pdh_gpu_util".into(), result: ProbeResult::Unavailable, code: Some(-2147481648) };
    event_log::write(db.conn(), &ok.to_event(1).unwrap()).unwrap();
    event_log::write(db.conn(), &bad.to_event(2).unwrap()).unwrap();
    let (level, detail): (String, String) = db
        .conn()
        .query_row("SELECT level, detail_json FROM event_log WHERE ts_ms=2", [], |r| Ok((r.get(0)?, r.get(1)?)))
        .unwrap();
    assert_eq!(level, "warn");
    assert_eq!(detail, r#"{"capability":"pdh_gpu_util","code":-2147481648,"result":"unavailable"}"#);
    let bad_name = CapabilityStatus { capability: "PDH 카운터".into(), result: ProbeResult::Error, code: None };
    assert!(bad_name.to_event(3).is_none());
}

/// R6 S6: `first_run` 은 설치 뒤 처음 시작할 때 **1회** — 이미 있으면 쓰지 않는다(두 번 시작해도 1행). 값은 `app_version`·`os_build`(못 읽으면 키 없음).
#[test]
fn first_run_is_written_once() {
    let db = common::open_test_db("ev-first-run");
    let c = db.conn();
    let count = || -> i64 { c.query_row("SELECT count(*) FROM event_log WHERE kind = 'first_run'", [], |r| r.get(0)).unwrap() };
    assert_eq!(count(), 0);
    assert!(event_log::record_first_run(c, "0.1.0", Some("26200"), 1_000).unwrap(), "처음은 쓴다");
    assert_eq!(count(), 1);
    // 두 번째 시작(다른 시각·다른 값)도 쓰지 않는다 — 처음 행이 그대로
    assert!(!event_log::record_first_run(c, "0.2.0", Some("26300"), 2_000).unwrap());
    assert_eq!(count(), 1);
    let (ts, level, actor, detail): (i64, String, String, String) =
        c.query_row("SELECT ts_ms, level, actor, detail_json FROM event_log WHERE kind = 'first_run'", [], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?))).unwrap();
    assert_eq!((ts, level.as_str(), actor.as_str()), (1_000, "info", "system"));
    assert_eq!(detail, r#"{"app_version":"0.1.0","os_build":"26200"}"#);
}

#[test]
fn first_run_without_os_build_drops_the_key_and_rejects_bad_shapes() {
    let db = common::open_test_db("ev-first-run-2");
    let c = db.conn();
    assert!(event_log::record_first_run(c, "0.1.0", None, 5).unwrap());
    let detail: String = c.query_row("SELECT detail_json FROM event_log WHERE kind = 'first_run'", [], |r| r.get(0)).unwrap();
    assert_eq!(detail, r#"{"app_version":"0.1.0"}"#);
    // 식별자 모양이 아닌 값(경로·한글·공백)은 쓰지 않는다 — 행 수가 늘지 않는다
    let db = common::open_test_db("ev-first-run-3");
    for bad in [r"C:\Users\x", "한글", "a b", ""] {
        assert!(event_log::record_first_run(db.conn(), bad, None, 5).is_err(), "{bad:?}");
    }
    assert!(event_log::record_first_run(db.conn(), "0.1.0", Some(r"C:\x"), 5).is_err());
    let n: i64 = db.conn().query_row("SELECT count(*) FROM event_log", [], |r| r.get(0)).unwrap();
    assert_eq!(n, 0);
}
