//! IF-09 요청·응답 타입과 막대 표시값·다시 그리기 신호.

use pcdeck_core::error::{CoreError, ErrorCode};
use pcdeck_core::ipc::{Command, Payload, Push, Request, Response};
use pcdeck_core::json::{self, Value};
use pcdeck_core::model::{BYTES_PER_GB, BarView, GaugeLevel, Overview, ProcessGroup, ProcessSnapshot, RedrawGate};
use pcdeck_core::protect::{self, ProcessIdentity, ProtectAction, ProtectReason, ProtectionContext, Verdict};

fn decode_err(text: &str) -> (Option<i64>, ErrorCode) {
    let e = Request::decode(text).unwrap_err();
    (e.id, e.error.code)
}

#[test]
fn request_roundtrip_for_every_command() {
    let cmds = vec![
        Command::OverviewGet,
        Command::OverviewSubscribe,
        Command::ProcessesTop { n: 5 },
        Command::ConfigGet { keys: None },
        Command::ConfigGet { keys: Some(vec!["capture_exclude".into()]) },
        Command::ConfigSet { key: "presentation_apps".into(), value: r#"["카카오톡.exe"]"#.into() },
        Command::DiagnosticsCapabilities,
        Command::SafeModeClear,
    ];
    for (i, command) in cmds.into_iter().enumerate() {
        let req = Request { id: i as i64, command };
        let text = req.to_json();
        assert_eq!(Request::decode(&text).unwrap(), req, "{text}");
    }
    assert_eq!(Command::NAMES.len(), 7);
}

#[test]
fn request_defaults_and_envelope() {
    let r = Request::decode(r#"{"v":1,"id":9,"cmd":"processes.top"}"#).unwrap();
    assert_eq!(r.command, Command::ProcessesTop { n: 5 });
    let r = Request::decode(r#"{"v":1,"id":9007199254740991,"cmd":"overview.get","args":{}}"#).unwrap();
    assert_eq!(r.id, 9_007_199_254_740_991);
}

#[test]
fn request_errors() {
    use ErrorCode::*;
    assert_eq!(decode_err("not json"), (None, InvalidRequest));
    assert_eq!(decode_err("[1]"), (None, InvalidRequest));
    assert_eq!(decode_err(r#"{"v":1,"cmd":"overview.get"}"#), (None, InvalidRequest));
    assert_eq!(decode_err(r#"{"v":1,"id":-1,"cmd":"overview.get"}"#), (None, InvalidRequest));
    assert_eq!(decode_err(r#"{"v":1,"id":9007199254740992,"cmd":"overview.get"}"#), (None, InvalidRequest));
    assert_eq!(decode_err(r#"{"v":1,"id":1.5,"cmd":"overview.get"}"#), (None, InvalidRequest));
    assert_eq!(decode_err(r#"{"v":2,"id":3,"cmd":"overview.get"}"#), (Some(3), UnsupportedVersion));
    assert_eq!(decode_err(r#"{"id":3,"cmd":"overview.get"}"#), (Some(3), UnsupportedVersion));
    assert_eq!(decode_err(r#"{"v":1,"id":3,"cmd":"modes.apply"}"#), (Some(3), UnsupportedType));
    assert_eq!(decode_err(r#"{"v":1,"id":3,"cmd":"optimize.apply","args":{}}"#), (Some(3), UnsupportedType));
    assert_eq!(decode_err(r#"{"v":1,"id":3,"cmd":7}"#), (Some(3), InvalidRequest));
    assert_eq!(decode_err(r#"{"v":1,"id":3,"cmd":"overview.get","extra":1}"#), (Some(3), InvalidRequest));
    assert_eq!(decode_err(r#"{"v":1,"id":3,"cmd":"overview.get","args":[]}"#), (Some(3), InvalidRequest));
    assert_eq!(decode_err(r#"{"v":1,"id":3,"cmd":"overview.get","args":{"x":1}}"#), (Some(3), InvalidRequest));
    assert_eq!(decode_err(r#"{"v":1,"id":3,"cmd":"processes.top","args":{"n":0}}"#), (Some(3), InvalidRequest));
    assert_eq!(decode_err(r#"{"v":1,"id":3,"cmd":"processes.top","args":{"n":51}}"#), (Some(3), InvalidRequest));
    assert_eq!(decode_err(r#"{"v":1,"id":3,"cmd":"processes.top","args":{"n":"5"}}"#), (Some(3), InvalidRequest));
    assert_eq!(decode_err(r#"{"v":1,"id":3,"cmd":"config.get","args":{"keys":["nope"]}}"#), (Some(3), InvalidRequest));
    assert_eq!(decode_err(r#"{"v":1,"id":3,"cmd":"config.set","args":{"key":"bar_show_disk","value":1}}"#), (Some(3), InvalidRequest));
    assert_eq!(decode_err(r#"{"v":1,"id":3,"id":4,"cmd":"overview.get"}"#), (None, InvalidRequest), "duplicate key");
    let deep = format!(r#"{{"v":1,"id":3,"cmd":"overview.get","args":{{"a":{}1{}}}}}"#, "[".repeat(10), "]".repeat(10));
    assert_eq!(decode_err(&deep).1, InvalidRequest);
    let huge = format!(r#"{{"v":1,"id":3,"cmd":"config.set","args":{{"key":"presentation_apps","value":"{}"}}}}"#, "a".repeat(300 * 1024));
    assert_eq!(decode_err(&huge), (None, InvalidRequest), "256 KiB 초과");
}

fn overview() -> Overview {
    Overview {
        ts_ms: 1,
        commit_used_bytes: 62,
        commit_limit_bytes: 100,
        avail_phys_min_5min_bytes: Some(700_000_000),
        disk_free_bytes: Some(170 * BYTES_PER_GB + 400 * 1024 * 1024), // 170.4 GB(2^30) -> 칩 170
        disk_total_bytes: Some(500 * BYTES_PER_GB),
        open_alert_count: 0,
    }
}

#[test]
fn responses_serialize_ok_or_error() {
    let ok = Response::ok(7, Payload::Overview(overview())).to_json();
    let v = json::parse(&ok).unwrap();
    assert_eq!(v.get("id").unwrap().as_i64(), Some(7));
    let data = v.get("ok").unwrap();
    assert_eq!(data.get("level").unwrap().as_str(), Some("normal"));
    assert_eq!(data.get("level_ko").unwrap().as_str(), Some("정상"));
    assert_eq!(data.get("commit_ratio").unwrap().as_f64(), Some(0.62));
    assert!(v.get("error").is_none());

    let err = Response::error(None, CoreError::new(ErrorCode::InvalidRequest)).to_json();
    let v = json::parse(&err).unwrap();
    assert!(v.get("id").unwrap().is_null());
    assert_eq!(v.get("error").unwrap().get("code").unwrap().as_str(), Some("INVALID_REQUEST"));
    assert!(v.get("ok").is_none());

    let push = Push::Overview(overview()).to_json();
    assert!(push.starts_with(r#"{"data":{"#) && push.contains(r#""event":"overview""#));
}

#[test]
fn processes_top_payload_and_ordering() {
    let g = |name: &str, c: Option<i64>| ProcessGroup {
        exe_name: name.into(),
        process_count: 1,
        commit_bytes: c,
        working_set_bytes: None,
        cpu_percent_avg: None,
    };
    let snap = ProcessSnapshot {
        ts_ms: 5,
        groups: vec![g("b.exe", Some(10)), g("a.exe", Some(10)), g("c.exe", None), g("d.exe", Some(99)), g("e.exe", Some(1)), g("f.exe", Some(2))],
        unreadable_count: 3,
    };
    let top: Vec<&str> = snap.top_by_commit(5).iter().map(|g| g.exe_name.as_str()).collect();
    assert_eq!(top, ["d.exe", "a.exe", "b.exe", "f.exe", "e.exe"]);
    let v = json::parse(&Response::ok(1, Payload::processes_top(&snap, 2)).to_json()).unwrap();
    let ok = v.get("ok").unwrap();
    assert_eq!(ok.get("groups").unwrap().as_array().unwrap().len(), 2);
    assert_eq!(ok.get("unreadable_count").unwrap().as_i64(), Some(3));
    assert!(ok.get("groups").unwrap().as_array().unwrap()[0].get("working_set_bytes").unwrap().is_null());
}

#[test]
fn gauge_levels_and_thresholds() {
    assert_eq!(GaugeLevel::from_ratio(Some(0.0)), GaugeLevel::Normal);
    assert_eq!(GaugeLevel::from_ratio(Some(0.6999)), GaugeLevel::Normal);
    assert_eq!(GaugeLevel::from_ratio(Some(0.70)), GaugeLevel::Caution);
    assert_eq!(GaugeLevel::from_ratio(Some(0.8499)), GaugeLevel::Caution);
    assert_eq!(GaugeLevel::from_ratio(Some(0.85)), GaugeLevel::Danger);
    assert_eq!(GaugeLevel::from_ratio(Some(1.3)), GaugeLevel::Danger);
    assert_eq!(GaugeLevel::from_ratio(None), GaugeLevel::Unknown);
    assert_eq!(GaugeLevel::from_ratio(Some(f64::NAN)), GaugeLevel::Unknown);
    assert_eq!(GaugeLevel::Danger.label_ko(), "위험");
    let mut o = overview();
    o.commit_limit_bytes = 0;
    assert_eq!(o.level(), GaugeLevel::Unknown);
}

#[test]
fn redraw_only_when_visible_value_changes() {
    let mut gate = RedrawGate::new();
    let mut o = overview();
    assert!(gate.offer(BarView::from_overview(&o, false, false)), "처음은 그린다");
    o.commit_used_bytes = 62; // 같은 값
    assert!(!gate.offer(BarView::from_overview(&o, false, false)));
    // 바이트가 바뀌어도 표시 퍼센트가 같으면 그리지 않는다
    let mut big = overview();
    big.commit_used_bytes = 62_001;
    big.commit_limit_bytes = 100_000;
    assert!(!gate.offer(BarView::from_overview(&big, false, false)));
    big.commit_used_bytes = 62_600; // 63%
    assert!(gate.offer(BarView::from_overview(&big, false, false)));
    assert!(gate.offer(BarView::from_overview(&big, true, false)), "디스크 칩이 나타남");
    assert!(gate.offer(BarView::from_overview(&big, true, true)), "발표 모드 표시");
    assert!(!gate.offer(BarView::from_overview(&big, true, true)));
    gate.invalidate();
    assert!(gate.offer(BarView::from_overview(&big, true, true)), "창을 다시 만들면 무조건 그린다");
    let view = BarView::from_overview(&big, true, false);
    assert_eq!(view.disk_chip_free_gb, Some(170));
    assert_eq!(view.commit_percent, Some(63));
}

/// R2-T1 에서 판정이 채워졌다 — 재료가 없는 기본 문맥은 여전히 전부 보호(fail-closed).
/// 판정 자체의 반증은 `tests/protect.rs`.
#[test]
fn protection_without_context_fails_closed() {
    let target = ProcessIdentity { pid: 4242, exe_name: "chrome.exe".into(), parent_pid: None, created_filetime: Some(1) };
    for action in [ProtectAction::Close, ProtectAction::TrimWorkingSet] {
        match protect::judge(&target, action, &ProtectionContext::default()) {
            Verdict::Protected(ProtectReason::JudgementFailed) => {}
            other => panic!("재료 없는 판정은 보호여야 함: {other:?}"),
        }
    }
}

#[test]
fn value_helpers() {
    let v = Value::object([("a", Value::from(1i64))]);
    assert_eq!(v.type_name(), "object");
    assert!(v.get("a").unwrap().as_str().is_none());
}

/// R1-T4: `safemode.clear` — 인자 없음(있으면 거부), 응답은 `was_active` + `bar_on_next_start`.
#[test]
fn safemode_clear_command_and_response() {
    let req = Request::decode(r#"{"v":1,"id":9,"cmd":"safemode.clear"}"#).unwrap();
    assert_eq!(req.command, Command::SafeModeClear);
    assert_eq!(Request::decode(r#"{"v":1,"id":9,"cmd":"safemode.clear","args":{}}"#).unwrap().command, Command::SafeModeClear);
    assert_eq!(decode_err(r#"{"v":1,"id":9,"cmd":"safemode.clear","args":{"force":true}}"#), (Some(9), ErrorCode::InvalidRequest));
    assert_eq!(decode_err(r#"{"v":1,"id":9,"cmd":"safemode.enter"}"#), (Some(9), ErrorCode::UnsupportedType));
    for was in [true, false] {
        let text = Response::ok(9, Payload::SafeModeCleared { was_active: was }).to_json();
        let v = json::parse(&text).unwrap();
        let ok = v.get("ok").unwrap();
        assert_eq!(ok.get("was_active").unwrap().as_bool(), Some(was), "{text}");
        assert_eq!(ok.get("bar_on_next_start").unwrap().as_bool(), Some(true));
    }
}

/// R1-T5: `diagnostics.capabilities` 응답에 실행 상태(안전 모드·수집기 통계·발표 모드)가 실린다.
#[test]
fn capabilities_payload_carries_runtime_status() {
    use pcdeck_core::collector::CollectorStats;
    use pcdeck_core::ipc::RuntimeStatus;
    use pcdeck_core::safemode::Status;

    let runtime = RuntimeStatus {
        safe_mode_this_run: true,
        safe_mode: Some(Status { active: true, since_ms: Some(1_000), expires_at_ms: Some(86_401_000), crashes_recorded: 0 }),
        collector: Some(CollectorStats { ticks: 12, samples_written: 3, last_tick_micros: 40_000, ..Default::default() }),
        presentation_active: true,
    };
    let payload = Payload::Capabilities { items: Vec::new(), self_sample: None, self_memory_limit_mib: 100, runtime };
    let text = Response::ok(3, payload).to_json();
    let v = json::parse(&text).unwrap();
    let rt = v.get("ok").unwrap().get("runtime").unwrap();
    assert_eq!(rt.get("safe_mode_this_run").unwrap().as_bool(), Some(true), "{text}");
    assert_eq!(rt.get("presentation_active").unwrap().as_bool(), Some(true));
    let safe = rt.get("safe_mode").unwrap();
    assert_eq!(safe.get("active").unwrap().as_bool(), Some(true));
    assert_eq!(safe.get("expires_at_ms").unwrap().as_i64(), Some(86_401_000));
    assert_eq!(safe.get("crashes_recorded").unwrap().as_i64(), Some(0));
    assert_eq!(rt.get("collector").unwrap().get("ticks").unwrap().as_i64(), Some(12));
    assert_eq!(rt.get("collector").unwrap().get("samples_written").unwrap().as_i64(), Some(3));

    // 수집기·판정 파일이 없으면 null (안전 모드·가짜 공급원)
    let none = Payload::Capabilities { items: Vec::new(), self_sample: None, self_memory_limit_mib: 100, runtime: RuntimeStatus::default() };
    let v = json::parse(&Response::ok(4, none).to_json()).unwrap();
    let rt = v.get("ok").unwrap().get("runtime").unwrap();
    assert!(matches!(rt.get("safe_mode"), Some(Value::Null)));
    assert!(matches!(rt.get("collector"), Some(Value::Null)));
    assert_eq!(rt.get("presentation_active").unwrap().as_bool(), Some(false));
}
