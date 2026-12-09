//! IF-09 모드 명령 (03 §5.10 `modes.*`) — 해석·처리·응답 JSON. 엔진은 가짜 세계 위.

mod common;
mod modes_support;

use modes_support::{CloseBehavior, FakeJudge, World};
use pcdeck_core::db::Database;
use pcdeck_core::ipc::{AnyRequest, ModeCommand, decode_any};
use pcdeck_core::json::{self, Value};
use pcdeck_core::modes::Engine;
use pcdeck_core::modes::handler::handle_text;
use std::sync::Arc;

fn rig(name: &str) -> (Engine, Arc<World>) {
    let world = Arc::new(World::new());
    world.spawn("alpha.exe", CloseBehavior::Obey);
    world.spawn("explorer.exe", CloseBehavior::Obey);
    let judge = Arc::new(FakeJudge::with_names(&["explorer.exe"]));
    let db = Database::open(&common::test_home(name), "0.2.0-test", 1).unwrap();
    (Engine::new(db, world.clone(), judge), world)
}

fn call(e: &Engine, id: i64, cmd: &str, args: &str) -> Value {
    let text = format!(r#"{{"v":1,"id":{id},"cmd":"{cmd}","args":{args}}}"#);
    let out = json::parse(&handle_text(e, &text)).unwrap();
    assert_eq!(out.get("id").and_then(Value::as_i64), Some(id), "{out:?}");
    out
}

fn ok(v: &Value) -> &Value {
    v.get("ok").unwrap_or_else(|| panic!("ok 가 아님: {v:?}"))
}

fn err_code(v: &Value) -> &str {
    v.get("error").and_then(|e| e.get("code")).and_then(Value::as_str).unwrap_or_else(|| panic!("error 가 아님: {v:?}"))
}

#[test]
fn decode_any_routes_mode_and_core_commands() {
    for name in ModeCommand::NAMES {
        let args = match name {
            "modes.save" => r#"{"preset":{"name":"x"}}"#,
            "modes.delete" => r#"{"id":1}"#,
            "modes.preview" | "modes.countdown_cancel" => r#"{"preset_id":1}"#,
            "modes.apply" => r#"{"preset_id":1,"preview_token":"t"}"#,
            "modes.revert" | "modes.keep" | "modes.mark_done" => r#"{"run_id":1}"#,
            "modes.relaunch" => r#"{"action_id":1}"#,
            _ => "{}",
        };
        let text = format!(r#"{{"v":1,"id":3,"cmd":"{name}","args":{args}}}"#);
        match decode_any(&text) {
            Ok(AnyRequest::Mode(r)) => assert_eq!(r.command.name(), name),
            other => panic!("{name}: {other:?}"),
        }
    }
    assert!(matches!(decode_any(r#"{"v":1,"id":1,"cmd":"overview.get"}"#), Ok(AnyRequest::Core(_))));
    let bad = decode_any(r#"{"v":1,"id":9,"cmd":"modes.explode"}"#).unwrap_err();
    assert_eq!((bad.id, bad.error.code.as_str()), (Some(9), "UNSUPPORTED_TYPE"));
    let bad = decode_any(r#"{"v":1,"id":9,"cmd":"modes.apply","args":{"preset_id":1,"trigger":"remote"}}"#).unwrap_err();
    assert_eq!(bad.error.code.as_str(), "INVALID_REQUEST", "화면 명령으로 remote 를 만들 수 없다");
    let bad = decode_any(r#"{"v":1,"id":9,"cmd":"modes.revert","args":{"run_id":1,"x":2}}"#).unwrap_err();
    assert_eq!(bad.error.code.as_str(), "INVALID_REQUEST", "모르는 키 거부");
    let bad = decode_any(r#"{"v":1,"id":9,"cmd":"modes.save","args":{"preset":{"name":"x","items":[{"item_type":"close_app","exe_name":"C:\\x\\a.exe"}]}}}"#).unwrap_err();
    assert_eq!(bad.error.code.as_str(), "INVALID_REQUEST", "경로는 exe_name 이 아니다");
}

#[test]
fn save_list_preview_apply_runs_revert_over_json() {
    let (e, world) = rig("modes-ipc");
    // AC-09: 보호 항목 저장 거부 + 이유, 행 없음
    let r = call(&e, 1, "modes.save", r#"{"preset":{"name":"수업","kind":"class","items":[{"item_type":"close_app","exe_name":"explorer.exe"}]}}"#);
    assert_eq!(err_code(&r), "INVALID_REQUEST");
    assert!(r.get("error").unwrap().get("message_ko").unwrap().as_str().unwrap().contains("explorer.exe"));
    assert_eq!(ok(&call(&e, 2, "modes.list", "{}")).get("presets").unwrap().as_array().unwrap().len(), 0);

    let r = call(&e, 3, "modes.save", r#"{"preset":{"name":"수업","kind":"class","keep_awake":true,"items":[{"item_type":"close_app","exe_name":"alpha.exe"}]}}"#);
    let id = ok(&r).get("id").unwrap().as_i64().unwrap();
    let list = call(&e, 4, "modes.list", "{}");
    let p = &ok(&list).get("presets").unwrap().as_array().unwrap()[0];
    assert_eq!(p.get("items").unwrap().as_array().unwrap()[0].get("restore_policy").unwrap().as_str(), Some("relaunch"));

    let cands = call(&e, 5, "modes.candidates", r#"{"limit":10}"#);
    for c in ok(&cands).get("candidates").unwrap().as_array().unwrap() {
        assert_eq!(c.get("checked"), Some(&Value::Bool(false)), "F-02.1 미리 체크 없음");
        if c.get("exe_name").unwrap().as_str() == Some("explorer.exe") {
            assert!(c.get("protected").unwrap().as_str().is_some());
        }
    }

    // 미리보기 없이 수동 적용 → PREVIEW_EXPIRED
    assert_eq!(err_code(&call(&e, 6, "modes.apply", &format!(r#"{{"preset_id":{id}}}"#))), "PREVIEW_EXPIRED");
    let pv = call(&e, 7, "modes.preview", &format!(r#"{{"preset_id":{id}}}"#));
    let pv = ok(&pv);
    let plan = pv.get("plan").unwrap();
    assert_eq!(plan.get("close_count").unwrap().as_i64(), Some(1));
    assert_eq!(plan.get("keep_awake"), Some(&Value::Bool(true)));
    assert_eq!(plan.get("power").unwrap().get("state").unwrap().as_str(), Some("not_requested"));
    assert!(pv.get("warnings").unwrap().as_array().unwrap().iter().any(|w| w.as_str().unwrap().contains("저장하지 않은")));
    let token = pv.get("preview_token").unwrap().as_str().unwrap().to_owned();

    let ap = call(&e, 8, "modes.apply", &format!(r#"{{"preset_id":{id},"preview_token":"{token}"}}"#));
    let ap = ok(&ap);
    assert_eq!(ap.get("state").unwrap().as_str(), Some("active"));
    assert_eq!(ap.get("summary").unwrap().get("text_ko").unwrap().as_str(), Some("성공 2 · 거부 0 · 실패 0 · 건너뜀 0"));
    let run_id = ap.get("run_id").unwrap().as_i64().unwrap();
    assert_eq!(world.count("alpha.exe"), 0);

    let runs = call(&e, 9, "modes.runs", r#"{"limit":5}"#);
    let runs = ok(&runs);
    assert_eq!(runs.get("runs").unwrap().as_array().unwrap()[0].get("state").unwrap().as_str(), Some("active"));
    assert_eq!(runs.get("recovery").unwrap().as_array().unwrap().len(), 0);
    assert_eq!(runs.get("busy_run"), Some(&Value::Null));

    let rv = call(&e, 10, "modes.revert", &format!(r#"{{"run_id":{run_id}}}"#));
    let rv = ok(&rv);
    assert_eq!(rv.get("state").unwrap().as_str(), Some("reverted"));
    assert!(rv.get("summary").unwrap().get("restore_note").unwrap().as_str().unwrap().contains("각 프로그램에 따라"));
    let rv2 = call(&e, 11, "modes.revert", &format!(r#"{{"run_id":{run_id}}}"#));
    assert_eq!(ok(&rv2).get("already"), Some(&Value::Bool(true)), "AC-07");
    assert_eq!(world.count("alpha.exe"), 1);

    assert_eq!(err_code(&call(&e, 12, "modes.revert", r#"{"run_id":999}"#)), "INVALID_REQUEST");
    assert_eq!(err_code(&call(&e, 13, "modes.keep", &format!(r#"{{"run_id":{run_id}}}"#))), "INVALID_REQUEST");
    assert_eq!(ok(&call(&e, 14, "modes.recovery", "{}")).get("recovery").unwrap().as_array().unwrap().len(), 0);
    assert_eq!(ok(&call(&e, 15, "modes.delete", &format!(r#"{{"id":{id}}}"#))).get("existed"), Some(&Value::Bool(true)));
}

/// R2-T3c: `modes.power_plans`(읽기만 — 이 가짜 PC 는 계획 2개 → 고를 수 있음) 와 요약 JSON 의 `asked` 칸.
#[test]
fn power_plans_and_asked_count_over_json() {
    let (e, world) = rig("modes-ipc-t3c");
    assert!(matches!(
        decode_any(r#"{"v":1,"id":1,"cmd":"modes.power_plans"}"#).unwrap(),
        AnyRequest::Mode(m) if m.command == ModeCommand::PowerPlans
    ));
    let pp = call(&e, 2, "modes.power_plans", "{}");
    let pp = ok(&pp);
    assert_eq!(pp.get("selectable"), Some(&Value::Bool(true)));
    assert_eq!(pp.get("message_ko"), Some(&Value::Null));
    let plans = pp.get("plans").unwrap().as_array().unwrap();
    assert_eq!(plans.len(), 2);
    assert_eq!(plans.iter().filter(|p| p.get("active") == Some(&Value::Bool(true))).count(), 1);
    assert!(plans.iter().all(|p| p.get("guid").unwrap().as_str().is_some() && p.get("name").is_some()));
    assert_eq!(err_code(&call(&e, 3, "modes.power_plans", r#"{"all":true}"#)), "INVALID_REQUEST");

    // 물어보기 항목 하나 + 다시 실행 항목 하나 → 되돌리기 요약 asked = 1
    world.spawn("delta.exe", CloseBehavior::Obey);
    let saved = call(&e, 4, "modes.save", r#"{"preset":{"name":"묻기","items":[{"item_type":"close_app","exe_name":"alpha.exe"},{"item_type":"close_app","exe_name":"delta.exe","restore_policy":"ask"}]}}"#);
    let id = ok(&saved).get("id").unwrap().as_i64().unwrap();
    let ap = call(&e, 5, "modes.apply", &format!(r#"{{"preset_id":{id},"trigger":"auto"}}"#));
    let run_id = ok(&ap).get("run_id").unwrap().as_i64().unwrap();
    assert_eq!(ok(&ap).get("summary").unwrap().get("asked").unwrap().as_i64(), Some(0));
    let rv = call(&e, 6, "modes.revert", &format!(r#"{{"run_id":{run_id}}}"#));
    let s = ok(&rv).get("summary").unwrap();
    assert_eq!((s.get("success").unwrap().as_i64(), s.get("asked").unwrap().as_i64()), (Some(1), Some(1)));
    assert_eq!(s.get("text_ko").unwrap().as_str(), Some("성공 1 · 거부 0 · 실패 0 · 건너뜀 0 · 물어봄 1"));
    assert_eq!(s.get("ask_user").unwrap().as_array().unwrap().len(), 1);
}
