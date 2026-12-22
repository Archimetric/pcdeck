//! IF-09 `optimize.*` (R2c-T2) — 해석·응답 모양, 그리고 F-18.9 "실행 경로는 화면 명령 하나" 의 정적 확인.

mod common;
mod modes_support;

use modes_support::{CloseBehavior, FakeJudge, World};
use pcdeck_core::db::Database;
use pcdeck_core::error::ErrorCode;
use pcdeck_core::ipc::optimize::{OptimizeCommand, OptimizeRequest};
use pcdeck_core::ipc::{ModeRequest, decode_any};
use pcdeck_core::json::{self, Value};
use pcdeck_core::modes::Engine;
use pcdeck_core::modes::optimize::{Step, handler, text};
use std::sync::Arc;
use std::time::Duration;

fn req(cmd: &str, args: &str) -> String {
    format!(r#"{{"v":1,"id":7,"cmd":"{cmd}","args":{args}}}"#)
}

fn decode(cmd: &str, args: &str) -> Result<OptimizeCommand, ErrorCode> {
    OptimizeRequest::decode(&req(cmd, args)).map(|r| r.command).map_err(|e| e.error.code)
}

#[test]
fn decode_accepts_the_ten_commands_and_rejects_bad_args() {
    assert_eq!(decode("optimize.preview", r#"{"step":"trim"}"#), Ok(OptimizeCommand::Preview { step: Step::Trim }));
    assert_eq!(decode("optimize.preview", r#"{"step":"close"}"#), Ok(OptimizeCommand::Preview { step: Step::Close }));
    assert_eq!(
        decode("optimize.apply", r#"{"step":"trim","preview_token":"ot1","confirm_meeting":true}"#),
        Ok(OptimizeCommand::Apply { step: Step::Trim, preview_token: Some("ot1".into()), confirm_meeting: true })
    );
    assert_eq!(decode("optimize.heavy_list", "{}"), Ok(OptimizeCommand::HeavyList));
    assert_eq!(decode("optimize.protected_list", "{}"), Ok(OptimizeCommand::ProtectedList));
    assert_eq!(decode("optimize.runs", "{}"), Ok(OptimizeCommand::Runs { limit: 20 }));
    let Ok(OptimizeCommand::HeavySave { items }) = decode("optimize.heavy_save", r#"{"items":[{"exe_name":"chrome.exe"}]}"#) else {
        panic!("heavy_save 해석 실패");
    };
    assert_eq!(items[0].item_type, pcdeck_core::modes::types::ItemType::CloseApp);

    let bad = ErrorCode::InvalidRequest;
    assert_eq!(decode("optimize.preview", r#"{"step":"both"}"#), Err(bad));
    assert_eq!(decode("optimize.preview", "{}"), Err(bad));
    assert_eq!(decode("optimize.apply", r#"{"step":"trim","trigger":"auto"}"#), Err(bad), "trigger 인자는 없다 — 자동 경로 불가");
    assert_eq!(decode("optimize.apply", r#"{"step":"close","confirm_meeting":true}"#), Err(bad));
    assert_eq!(decode("optimize.heavy_save", r#"{"items":[{"exe_name":"a.exe","item_type":"throttle_app"}]}"#), Err(bad));
    assert_eq!(decode("optimize.heavy_save", r#"{"items":[{"exe_name":"C:\\a.exe"}]}"#), Err(bad));
    assert_eq!(decode("optimize.runs", r#"{"limit":0}"#), Err(bad));
    assert_eq!(decode("optimize.nope", "{}"), Err(ErrorCode::UnsupportedType));
    // 작업 모드 입구로는 일괄 최적화 명령이 들어가지 않는다(다리가 따로 가른다)
    assert_eq!(ModeRequest::decode(&req("optimize.apply", r#"{"step":"trim"}"#)).unwrap_err().error.code, ErrorCode::UnsupportedType);
    assert_eq!(decode_any(&req("optimize.apply", r#"{"step":"trim"}"#)).unwrap_err().error.code, ErrorCode::UnsupportedType);
    // R-048 기준 상태 네 명령
    assert_eq!(decode("optimize.baseline_info", "{}"), Ok(OptimizeCommand::BaselineInfo));
    assert_eq!(decode("optimize.baseline_preview", "{}"), Ok(OptimizeCommand::BaselinePreview));
    assert_eq!(decode("optimize.baseline_save", "{}"), Ok(OptimizeCommand::BaselineSave { replace: false }));
    assert_eq!(decode("optimize.baseline_save", r#"{"replace":true}"#), Ok(OptimizeCommand::BaselineSave { replace: true }));
    assert_eq!(
        decode("optimize.baseline_apply", r#"{"preview_token":"ob1","names":["a.exe"]}"#),
        Ok(OptimizeCommand::BaselineApply { preview_token: Some("ob1".into()), names: vec!["a.exe".into()] })
    );
    let eleven = format!(r#"{{"names":[{}]}}"#, vec!["\"a.exe\""; 11].join(","));
    for args in ["{}", r#"{"names":[]}"#, r#"{"names":"a.exe"}"#, r#"{"names":[1]}"#, r#"{"names":["C:\\a.exe"]}"#, r#"{"names":["a.exe"],"trigger":"auto"}"#, &eleven] {
        assert_eq!(decode("optimize.baseline_apply", args), Err(bad), "{args}");
    }
    assert_eq!(decode("optimize.baseline_info", r#"{"x":1}"#), Err(bad));
    assert_eq!(OptimizeCommand::NAMES.len(), 10);
}

/// R-048: 기준 저장 → 새 프로그램 → 미리보기 → 실행의 응답 모양.
#[test]
fn baseline_round_trip() {
    let world = Arc::new(World::new());
    world.spawn("base.exe", CloseBehavior::Obey);
    let e = engine("opt-ipc-baseline", world.clone());
    assert_eq!(ok(&call(&e, "optimize.baseline_info", "{}")).get("baseline"), Some(&Value::Null));
    let err = call(&e, "optimize.baseline_preview", "{}");
    assert_eq!(err.get("error").and_then(|e| e.get("code")).and_then(Value::as_str), Some("INVALID_REQUEST"));
    let s = call(&e, "optimize.baseline_save", "{}");
    assert_eq!(ok(&s).get("baseline").and_then(|b| b.get("name_count")).and_then(Value::as_i64), Some(1));
    world.spawn("new.exe", CloseBehavior::Obey);
    let p = call(&e, "optimize.baseline_preview", "{}");
    let p = ok(&p);
    let items = p.get("items").and_then(Value::as_array).unwrap();
    assert_eq!(items.iter().filter_map(|i| i.get("exe_name").and_then(Value::as_str)).collect::<Vec<_>>(), ["new.exe"]);
    assert_eq!(p.get("row_warning_ko").and_then(Value::as_str), Some(text::ROW_WARNING));
    let tok = p.get("preview_token").and_then(Value::as_str).unwrap().to_owned();
    let a = call(&e, "optimize.baseline_apply", &format!(r#"{{"preview_token":"{tok}","names":["new.exe"]}}"#));
    let a = ok(&a);
    assert_eq!(a.get("close").and_then(|c| c.get("state")).and_then(Value::as_str), Some("active"));
    assert_eq!(a.get("trim").and_then(|t| t.get("result")).and_then(|r| r.get("state")).and_then(Value::as_str), Some("completed"));
    assert_eq!((world.count("new.exe"), world.count("base.exe")), (0, 1));
}

fn engine(name: &str, world: Arc<World>) -> Engine {
    let db = Database::open(&common::test_home(name), "0.2.0-test", pcdeck_core::now_ms()).unwrap();
    Engine::new(db, world, Arc::new(FakeJudge::default())).with_optimize_settle(Duration::ZERO)
}

/// 요청 한 건 → 응답(요청·응답 원문은 `--nocapture` 로 볼 수 있다 — 화면 Task 의 예시 JSON).
fn call(e: &Engine, cmd: &str, args: &str) -> Value {
    let text = req(cmd, args);
    let reply = handler::handle_text(e, &text);
    println!(">> {text}\n<< {reply}");
    json::parse(&reply).unwrap()
}

fn ok<'a>(v: &'a Value) -> &'a Value {
    v.get("ok").unwrap_or_else(|| panic!("ok 아님: {}", json::to_string(v)))
}

/// 화면 명령 한 바퀴: ① 미리보기 → 실행, ② 목록 저장 → 미리보기 → 실행, 보호 목록, 기록.
#[test]
fn handle_text_round_trip_with_the_03_phrases() {
    let world = Arc::new(World::new());
    world.spawn("bg.exe", CloseBehavior::Obey);
    world.spawn("heavy.exe", CloseBehavior::Obey);
    let e = engine("opt-ipc", world.clone());

    let p = call(&e, "optimize.preview", r#"{"step":"trim"}"#);
    let p = ok(&p);
    assert_eq!(p.get("notice_ko").and_then(Value::as_str), Some(text::TRIM_NOTICE));
    assert_eq!(p.get("target_count").and_then(Value::as_i64), Some(2));
    assert_eq!(p.get("meeting_warning"), Some(&Value::Bool(false)));
    let tok = p.get("preview_token").and_then(Value::as_str).unwrap().to_owned();
    let a = call(&e, "optimize.apply", &format!(r#"{{"step":"trim","preview_token":"{tok}"}}"#));
    let a = ok(&a);
    assert_eq!(a.get("state").and_then(Value::as_str), Some("completed"));
    assert_eq!(a.get("step").and_then(Value::as_str), Some("trim"));
    assert!(a.get("recheck_due_at_ms").and_then(Value::as_i64).is_some());

    let c = call(&e, "optimize.preview", r#"{"step":"close"}"#);
    assert_eq!(ok(&c).get("empty"), Some(&Value::Bool(true)));
    assert_eq!(ok(&c).get("empty_ko").and_then(Value::as_str), Some(text::EMPTY_LIST));
    let err = call(&e, "optimize.apply", r#"{"step":"close"}"#);
    assert_eq!(err.get("error").and_then(|e| e.get("code")).and_then(Value::as_str), Some("PREVIEW_EXPIRED"));

    let l = call(&e, "optimize.heavy_list", "{}");
    let cands = ok(&l).get("candidates").and_then(Value::as_array).unwrap();
    assert!(cands.iter().all(|c| c.get("checked") == Some(&Value::Bool(false)) && c.get("in_list") == Some(&Value::Bool(false))));
    ok(&call(&e, "optimize.heavy_save", r#"{"items":[{"exe_name":"heavy.exe"}]}"#));
    let l = call(&e, "optimize.heavy_list", "{}");
    let heavy = ok(&l).get("candidates").and_then(Value::as_array).unwrap().iter().find(|c| c.get("exe_name").and_then(Value::as_str) == Some("heavy.exe")).unwrap().clone();
    assert_eq!(heavy.get("in_list"), Some(&Value::Bool(true)));
    let c = call(&e, "optimize.preview", r#"{"step":"close"}"#);
    let tok = ok(&c).get("preview_token").and_then(Value::as_str).unwrap().to_owned();
    assert_eq!(ok(&c).get("row_warning_ko").and_then(Value::as_str), Some(text::ROW_WARNING));
    let a = call(&e, "optimize.apply", &format!(r#"{{"step":"close","preview_token":"{tok}"}}"#));
    assert_eq!(ok(&a).get("state").and_then(Value::as_str), Some("active"));
    assert_eq!(world.count("heavy.exe"), 0);

    let pl = call(&e, "optimize.protected_list", "{}");
    assert_eq!(ok(&pl).get("notice_ko").and_then(Value::as_str), Some(text::PROTECTED_NOTICE));
    assert_eq!(ok(&pl).get("builtin").and_then(Value::as_array).map(Vec::len), Some(5));
    let r = call(&e, "optimize.runs", r#"{"limit":5}"#);
    let steps: Vec<&str> = ok(&r).get("runs").and_then(Value::as_array).unwrap().iter().filter_map(|x| x.get("step").and_then(Value::as_str)).collect();
    assert_eq!(steps, vec!["close", "trim"]);
    // R2c-T4 A1: 실행 기록 응답이 전체 물리 메모리를 직접 싣는다(대시보드가 미리보기 응답에서 빌리지 않도록)
    assert_eq!(ok(&r).get("total_phys_bytes").and_then(Value::as_i64), Some(16 << 30));
}

// ---------------------------------------------------------------- F-18.9 정적 확인

/// 소스에서 이름이 `needle(` 로 불리는 곳(정의·문서 주석·이 시험 폴더 제외).
fn call_sites(src: &str, needle: &str) -> usize {
    src.lines()
        .filter(|l| {
            let t = l.trim_start();
            !t.starts_with("//") && !t.starts_with("pub fn") && !t.starts_with("fn ")
        })
        .filter(|l| l.contains(&format!("{needle}(")))
        .count()
}

fn rust_files(dir: &std::path::Path, out: &mut Vec<std::path::PathBuf>) {
    for e in std::fs::read_dir(dir).unwrap() {
        let p = e.unwrap().path();
        if p.is_dir() {
            if p.file_name().is_some_and(|n| n != "target" && n != "tests") {
                rust_files(&p, out);
            }
        } else if p.extension().is_some_and(|x| x == "rs") {
            out.push(p);
        }
    }
}

/// 일괄 최적화 실행 함수(`optimize_apply_trim`·`optimize_apply_close`)를 부르는 제품 코드는 IF-09 처리기 한 곳뿐이다 —
/// 자동 적용·트리거·알림·원격 처리기에서 부르는 코드 0(F-18.9). 음성 대조군: 다른 파일에 호출 한 줄을 넣으면 걸린다.
#[test]
fn only_the_screen_command_handler_calls_the_optimize_apply_functions() {
    let crates = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("..");
    let mut files = Vec::new();
    rust_files(&crates, &mut files);
    let mut hits = Vec::new();
    for f in &files {
        let src = std::fs::read_to_string(f).unwrap();
        for needle in ["optimize_apply_trim", "optimize_apply_close", "optimize_apply_baseline", "optimize_baseline_save"] {
            if call_sites(&src, needle) > 0 {
                hits.push(format!("{}:{needle}", f.file_name().unwrap().to_string_lossy()));
            }
        }
    }
    hits.sort();
    assert_eq!(
        hits,
        vec![
            "handler.rs:optimize_apply_baseline",
            "handler.rs:optimize_apply_close",
            "handler.rs:optimize_apply_trim",
            "handler.rs:optimize_baseline_save"
        ],
        "{hits:?}"
    );
    // 음성 대조군
    let injected = "fn on_pressure(e: &Engine) {\n    let _ = e.optimize_apply_trim(&Requester::auto(), None, true);\n}\n";
    assert_eq!(call_sites(injected, "optimize_apply_trim"), 1);
}

/// AC-59 원격 쪽 — **원격 메시지 처리기는 아직 없다(R5)**. 그래서 "원격 경로 부재" 를 정적으로 고정한다(R2c-T4):
/// ① 공용 해석기 `decode_any`(원격 처리기가 쓰게 될 입구)는 `optimize.*` 를 하나도 풀지 않는다(UNSUPPORTED_TYPE).
/// ② 일괄 최적화 해석기·처리기(`OptimizeRequest::decode`·`optimize::handler::handle`)를 부르는 제품 파일은 화면 다리
///    3곳(대시보드 다리 — 실행 거부, 시험 제어 — 실행 거부, 막대 작업 큐)과 core 처리기 자신뿐이다. 새 파일(예: 원격
///    처리기)이 부르면 이 시험이 걸린다. 음성 대조군 포함.
/// **R5b 재시험**: 원격 처리기가 생기면 실제 연결 기기가 `optimize.apply`·`mode_apply_request(kind=optimize)` 를 보내
/// `UNSUPPORTED_TYPE` 인지 시험 클라이언트로 다시 본다(03 AC-59 원문).
#[test]
fn remote_path_to_optimize_is_absent() {
    use pcdeck_core::ipc::decode_any;
    for name in OptimizeCommand::NAMES {
        let text = format!(r#"{{"v":1,"id":5,"cmd":"{name}","args":{{"step":"trim"}}}}"#);
        let e = decode_any(&text).expect_err(name);
        assert_eq!(e.error.code, pcdeck_core::error::ErrorCode::UnsupportedType, "{name}");
    }
    let crates = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("..");
    let mut files = Vec::new();
    rust_files(&crates, &mut files);
    let entry = |src: &str| {
        src.lines().any(|l| {
            let t = l.trim_start();
            !t.starts_with("//") && (l.contains("OptimizeRequest::decode(") || l.contains("optimize_handler::handle(") || l.contains("optimize::handler::handle("))
        })
    };
    let mut hits: Vec<String> = files
        .iter()
        .filter(|f| entry(&std::fs::read_to_string(f).unwrap()))
        .map(|f| f.file_name().unwrap().to_string_lossy().into_owned())
        .collect();
    hits.sort();
    assert_eq!(hits, vec!["bridge.rs", "handler.rs", "test_control.rs", "worker.rs"], "{hits:?}");
    // 원격 처리기 자리(R5 예정 이름)에 아직 파일이 없다 — 생기면 위 목록 검사와 R5b 재시험이 함께 돈다
    for dir in ["pcdeck-core/src/remote", "pcdeck-core/src/pairing", "pcdeck/src/remote", "pcdeck/src/pairing", "pcdeck/src/devices"] {
        assert!(!crates.join(dir).exists(), "{dir} 가 생겼다 — R5b 재시험 대상");
    }
    // 음성 대조군: 원격 처리기 모양의 코드가 일괄 최적화 해석기를 부르면 걸린다
    assert!(entry("fn on_remote(text: &str) {\n    let r = OptimizeRequest::decode(text);\n}\n"));
    assert!(!entry("// OptimizeRequest::decode( 는 화면에서만\n"));
}
