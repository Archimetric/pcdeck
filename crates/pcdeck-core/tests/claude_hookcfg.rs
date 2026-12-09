//! R4-T3 설정 병합·원복 — MASTERPLAN-R4 §4 게이트 2 의 병합·원복 반증(정상 경로 쪽).
//!
//! 가짜 홈에서만 돈다(`claude_hookcfg_support.rs` 머리말). 실패 주입·깨진 입력·가드·정적 검사는 `claude_hookcfg_faults.rs`.

#[path = "claude_hookcfg_support.rs"]
mod support;
mod common;

use pcdeck_core::claude::hookcfg::doc::Doc;
use pcdeck_core::claude::hookcfg::engine::{self, RemoveBranch};
use pcdeck_core::claude::hookcfg::scan;
use pcdeck_core::claude::hookcfg::service::{HookAction, HookError};
use pcdeck_core::claude::hookcfg::{HookPlan, ident};
use pcdeck_core::claude::state::HookEvent;
use pcdeck_core::error::ErrorCode;
use pcdeck_core::ipc::claude::{ClaudeRequest, handle};
use pcdeck_core::json::Value;
use support::*;

fn plan_events() -> Vec<&'static str> {
    HookEvent::ALL.iter().map(|e| e.as_str()).collect()
}

/// S-9 13 변형: 병합(8 이벤트·내용 동치·미끼 보존·`onFailure` 없음·임시 파일 없음·되돌림 기록 있음) → 멱등 → 병합 직후 원복 =
/// **바이트 동일**(S-9 에서 재직렬화로 실패하던 v12 포함).
#[test]
fn thirteen_variants_merge_then_byte_identical_restore() {
    let mut table = Vec::new();
    for name in VARIANTS {
        let orig = fixture(name);
        let env = Env::with_settings(name, &orig);
        let svc = env.svc();
        assert_eq!(svc.status().state, "not_installed", "{name}");
        let out = install(&svc, false, T0).unwrap();
        assert_eq!(out.result, "installed", "{name}");
        let merged = env.read();
        let v = parse(&merged);
        let st = svc.status();
        assert_eq!((st.state, st.inspect.installed.clone()), ("installed", plan_events()), "{name}");
        assert_eq!(count_command(&v, EXE), 8, "{name}");
        let pick = |h: &Value| ident::classify_handler(h, EXE) == ident::Who::Ours;
        assert_eq!(ident::canonical(&parse(&orig), &pick), ident::canonical(&v, &pick), "{name}: 우리 것 외 내용 동치");
        assert_eq!(count_command(&v, "echo pcdeck-hook"), count_command(&parse(&orig), "echo pcdeck-hook"), "{name}: 미끼");
        assert!(!String::from_utf8_lossy(&merged).contains("onFailure"), "{name}");
        assert_eq!(merged.starts_with(b"\xEF\xBB\xBF"), orig.starts_with(b"\xEF\xBB\xBF"), "{name}: BOM 보존");
        let crlf = |b: &[u8]| String::from_utf8_lossy(b).contains("\r\n");
        assert_eq!(crlf(&merged), crlf(&orig), "{name}: 줄바꿈 보존");
        if crlf(&orig) {
            assert!(!String::from_utf8_lossy(&merged).replace("\r\n", "").contains('\n'), "{name}: 섞인 LF 없음");
        }
        assert!(!env.temp_file().exists(), "{name}: 교체 뒤 임시 파일 남지 않음");
        assert_eq!(env.records().len(), 1, "{name}: 되돌림 기록");
        assert!(svc.status().byte_restore_ready, "{name}");
        // 멱등: 다시 미리보기하면 바뀔 것이 없고 토큰도 없다.
        let again = svc.preview(HookAction::Install, false, T0 + 1).unwrap();
        assert!(!again.changes && again.token.is_none() && again.added.is_empty(), "{name}");
        let out = remove(&svc, false, T0 + 2).unwrap();
        assert_eq!(out.result, "byte_identical", "{name}");
        assert_eq!(env.read(), orig, "{name}: 원복 바이트 동일");
        assert!(!env.temp_file().exists(), "{name}");
        assert_eq!(svc.status().state, "not_installed", "{name}");
        table.push(format!("{name}: 병합 8/8 · 내용 동치 · 멱등 · 원복 바이트 동일"));
    }
    println!("{}", table.join("\n"));
    assert_eq!(table.len(), 13);
}

/// 기존 훅 7종 사본(구조만 본뜬 가짜): 연결 직후 7종 모두 남음(각 이벤트의 원래 묶음이 그대로 앞에) → 해제 바이트 동일.
#[test]
fn seven_existing_hooks_preserved() {
    let orig = fixture("h7_seven_events");
    let ov = parse(&orig);
    let user_events: Vec<String> = ov.get("hooks").unwrap().as_object().unwrap().keys().cloned().collect();
    assert_eq!(user_events.len(), 7);
    let env = Env::with_settings("h7", &orig);
    let svc = env.svc();
    install(&svc, false, T0).unwrap();
    let nv = parse(&env.read());
    let mut kept = 0;
    for ev in &user_events {
        let before = ov.get("hooks").unwrap().get(ev).unwrap().as_array().unwrap();
        let after = nv.get("hooks").unwrap().get(ev).unwrap().as_array().unwrap();
        if after.len() >= before.len() && after[..before.len()] == before[..] {
            kept += 1;
        }
    }
    assert_eq!(kept, 7, "기존 훅 7/7 보존");
    // 이미 사용자 훅이 있는 이벤트(SessionStart·UserPromptSubmit·PreToolUse·Notification·Stop)는 배열 끝에 덧붙고,
    // 없던 이벤트(PermissionRequest·StopFailure·SessionEnd)는 hooks 끝에 새 키로.
    let keys: Vec<&String> = nv.get("hooks").unwrap().as_object().unwrap().keys().collect();
    assert_eq!(keys.len(), 10);
    assert_eq!(remove(&svc, false, T0 + 1).unwrap().result, "byte_identical");
    assert_eq!(env.read(), orig);
}

/// 병합 뒤 사용자가 다른 키를 고침 → 해제는 내용 동치 갈래로 그 수정을 보존하고 우리 것만 뺀다(13 변형 + 7종).
#[test]
fn user_edit_after_install_is_preserved_on_remove() {
    for name in VARIANTS.iter().copied().chain(["h7_seven_events"]) {
        let orig = fixture(name);
        let env = Env::with_settings(&format!("edit-{name}"), &orig);
        let svc = env.svc();
        install(&svc, false, T0).unwrap();
        let edited = user_adds_root_key(&env.read());
        std::fs::write(env.settings(), &edited).unwrap();
        assert!(!svc.status().byte_restore_ready, "{name}: 해시가 달라 바이트 동일 갈래 아님");
        let p = svc.preview(HookAction::Remove, false, T0 + 1).unwrap();
        assert_eq!(p.branch, Some(RemoveBranch::ContentEquivalent), "{name}");
        let out = remove(&svc, false, T0 + 1).unwrap();
        assert_eq!((out.result, out.removed_handlers), ("content_equivalent", 8), "{name}");
        let got = parse(&env.read());
        let want = parse(&user_adds_root_key(&orig));
        assert_eq!(got, want, "{name}: 원본 + 사용자 수정 = 결과(내용)");
        assert_eq!(count_command(&got, EXE), 0, "{name}");
    }
}

/// 두 번 설치해도 중복 없음 — 엔진 단에서도(이미 있는 이벤트는 건너뜀).
#[test]
fn double_install_has_no_duplicates() {
    let orig = fixture("h7_seven_events");
    let env = Env::with_settings("double", &orig);
    let svc = env.svc();
    install(&svc, false, T0).unwrap();
    let once = env.read();
    let calc = engine::install(Some(&once), EXE, &HookPlan::r4_default(), false).unwrap();
    assert!(!calc.changes() && calc.added.is_empty() && calc.already.len() == 8);
    let p = svc.preview(HookAction::Install, false, T0 + 1).unwrap();
    assert!(p.token.is_none());
    assert_eq!(env.read(), once);
    let st = svc.status();
    assert_eq!((st.inspect.duplicated, count_command(&parse(&once), EXE)), (0, 8));
}

/// 우리 조각 일부(Stop)를 사용자가 손으로 지움 → 상태 `partial` → 해제는 남은 우리 것만 빼고 사용자 Stop 훅 보존.
/// 다시 연결하면 Stop 만 더한다.
#[test]
fn partial_manual_delete_then_remove_and_reinstall() {
    let orig = fixture("h7_seven_events");
    let env = Env::with_settings("partial", &orig);
    let svc = env.svc();
    install(&svc, false, T0).unwrap();
    // 사용자가 편집기에서 Stop 배열의 마지막 묶음(우리 것)과 그 앞 쉼표를 지운 흉내
    let text = String::from_utf8(env.read()).unwrap();
    let root = scan::scan(&text).unwrap();
    let stop = root.get("hooks").unwrap().get("Stop").unwrap().items().unwrap();
    assert_eq!(stop.len(), 2);
    let cut_from = stop[0].span().1;
    let cut_to = stop[1].span().1;
    let hand_edited = format!("{}{}", &text[..cut_from], &text[cut_to..]);
    std::fs::write(env.settings(), &hand_edited).unwrap();
    let st = svc.status();
    assert_eq!((st.state, st.inspect.missing.clone()), ("partial", vec!["Stop"]));
    // 다시 연결: Stop 만 더함
    let p = svc.preview(HookAction::Install, false, T0 + 1).unwrap();
    assert_eq!(p.added, vec!["Stop"]);
    // 해제(연결하지 않은 채): 남은 7개만 빼고 내용 동치
    let out = remove(&svc, false, T0 + 2).unwrap();
    assert_eq!((out.result, out.removed_handlers), ("content_equivalent", 7));
    assert_eq!(parse(&env.read()), parse(&orig));
    // 재연결 → 해제는 다시 바이트 동일(새 기록 기준)
    let before = env.read();
    install(&svc, false, T0 + 3).unwrap();
    assert_eq!(remove(&svc, false, T0 + 4).unwrap().result, "byte_identical");
    assert_eq!(env.read(), before);
}

/// 설정 파일이 없을 때: 뼈대 `{}` 를 만든 뒤 병합. 해제는 뼈대로 돌아간다(파일 삭제 기능 없음 — 제품 원칙).
#[test]
fn absent_settings_file_gets_skeleton() {
    let env = Env::new("absent", true);
    let svc = env.svc();
    assert_eq!((svc.status().settings_found, svc.status().state), (false, "not_installed"));
    let p = svc.preview(HookAction::Install, false, T0).unwrap();
    assert!(p.original_absent && p.changes);
    let none = svc.preview(HookAction::Remove, false, T0).unwrap();
    assert!(!none.changes && none.token.is_none());
    install(&svc, false, T0).unwrap();
    assert_eq!(count_command(&parse(&env.read()), EXE), 8);
    assert_eq!(remove(&svc, false, T0 + 1).unwrap().result, "byte_identical");
    assert_eq!(env.read(), engine::SKELETON.as_bytes());
}

/// 이전 위치 항목·미끼·`disableAllHooks`: 기본 연결은 이전 항목을 그대로 두고, 사용자가 고르면(remove_legacy) 그것만 뺀다.
/// 미끼 2종(`echo pcdeck-hook`, 셸 문자열)은 어느 경우에도 남는다. `disableAllHooks:true` 여도 설치는 하고 상태로 알린다.
#[test]
fn legacy_entries_and_baits() {
    let orig = fixture("l01_legacy_and_bait");
    let env = Env::with_settings("legacy", &orig);
    let svc = env.svc();
    let st = svc.status();
    assert_eq!((st.inspect.legacy, st.inspect.disable_all_hooks, st.disable_all_hooks_effective), (2, Some(true), true));
    let p = svc.preview(HookAction::Install, false, T0).unwrap();
    assert_eq!((p.legacy_found, p.legacy_removed), (2, 0));
    let out = install(&svc, false, T0).unwrap();
    assert!(out.disable_all_hooks_effective);
    let v = parse(&env.read());
    assert_eq!((count_command(&v, LEGACY), count_command(&v, "echo pcdeck-hook")), (2, 1));
    assert_eq!(remove(&svc, false, T0 + 1).unwrap().result, "byte_identical");
    assert_eq!(env.read(), orig);

    let p = svc.preview(HookAction::Install, true, T0 + 2).unwrap();
    assert_eq!(p.legacy_removed, 2);
    assert!(p.hunks.iter().any(|h| h.op == "del" && h.text.contains("old-install")), "미리보기에 빼는 이전 항목");
    install(&svc, true, T0 + 2).unwrap();
    let v = parse(&env.read());
    assert_eq!(count_command(&v, LEGACY), 0);
    assert_eq!(count_command(&v, "echo pcdeck-hook"), 1);
    assert_eq!(count_command(&v, "\"C:\\fake\\pcdeck-hook.exe\" --event SessionEnd"), 1, "셸 문자열 미끼");
    // 바이트 동일 해제는 연결 전체를 되돌린다(이전 항목 제거 층 포함 — 원본 H0 로)
    assert_eq!(remove(&svc, false, T0 + 3).unwrap().result, "byte_identical");
    assert_eq!(env.read(), orig);
}

/// 미리보기 차이에는 우리 조각만 — 사용자 파일의 다른 값(env 의 한글 값·권한 규칙)은 응답에 없다.
#[test]
fn preview_hunks_carry_only_our_fragments() {
    let orig = fixture("v01_canonical_lf_2sp");
    let env = Env::with_settings("hunks", &orig);
    let svc = env.svc();
    let p = svc.preview(HookAction::Install, false, T0).unwrap();
    assert!(p.hunks.iter().all(|h| h.op == "add"));
    let all: String = p.hunks.iter().map(|h| h.text.as_str()).collect();
    for secret_like in ["한글 값 보존", "DEMO_FLAG", "Bash(curl:*)", "validate-bash", "localhost:8080"] {
        assert!(!all.contains(secret_like), "{secret_like}");
    }
    assert!(all.contains("pcdeck-hook.exe") && all.contains("--event"));
    let v = pcdeck_core::ipc::claude::preview_value(&p);
    let s = pcdeck_core::json::to_string(&v);
    assert!(!s.contains("한글 값 보존") && !s.contains("DEMO_FLAG"));
}

/// 토큰: 1회용 · 동작에 묶임 · 10분 · 미리보기 뒤 파일이 바뀌면 거부(I-H6 첫째 확인).
#[test]
fn token_rules() {
    let orig = fixture("v03_indent4");
    let env = Env::with_settings("token", &orig);
    let svc = env.svc();
    let mut log = Log::default();
    let tok = svc.preview(HookAction::Install, false, T0).unwrap().token.unwrap();
    assert_eq!(svc.remove(&tok, T0, &mut log.f()).unwrap_err(), HookError::TokenAction);
    assert_eq!(svc.install(&tok, T0 + 10 * 60_000 + 1, &mut log.f()).unwrap_err(), HookError::TokenInvalid, "10분 지남");
    svc.install(&tok, T0 + 1, &mut log.f()).unwrap();
    assert_eq!(svc.install(&tok, T0 + 2, &mut log.f()).unwrap_err(), HookError::TokenInvalid, "1회용");
    let rtok = svc.preview(HookAction::Remove, false, T0 + 3).unwrap().token.unwrap();
    let changed = user_adds_root_key(&env.read());
    std::fs::write(env.settings(), &changed).unwrap();
    let e = svc.remove(&rtok, T0 + 4, &mut log.f()).unwrap_err();
    assert_eq!(e, HookError::Changed);
    assert_eq!(e.to_core().code, ErrorCode::PreviewExpired);
    assert_eq!(env.read(), changed, "쓰기 0");
    assert_eq!(svc.remove(&rtok, T0 + 5, &mut log.f()).unwrap_err(), HookError::TokenInvalid, "바뀜 거부 뒤 토큰 소모");
    assert_eq!(log.events(), vec!["install"]);
}

/// IF-09 진입점(문자열 → 해석 → 처리 → 응답) + `event_log` `claude_hook_config` 기록.
#[test]
fn ipc_end_to_end_with_event_log() {
    let orig = fixture("v02_crlf");
    let env = Env::with_settings("ipc", &orig);
    let svc = env.svc();
    let db = common::open_test_db("hookcfg-ipc");
    let call = |text: &str| {
        let req = ClaudeRequest::decode(text).unwrap().unwrap();
        handle(&svc, Some(db.conn()), req.command, T0)
    };
    let st = call(r#"{"v":1,"id":1,"cmd":"claude.hook_status"}"#).unwrap();
    assert_eq!(st.get("state").and_then(Value::as_str), Some("not_installed"));
    assert_eq!(st.get("hook_exe").and_then(Value::as_str), Some(EXE));
    let p = call(r#"{"v":1,"id":2,"cmd":"claude.hook_preview","args":{"action":"install"}}"#).unwrap();
    let tok = p.get("token").and_then(Value::as_str).unwrap().to_owned();
    let r = call(&format!(r#"{{"v":1,"id":3,"cmd":"claude.hook_install","args":{{"token":"{tok}"}}}}"#)).unwrap();
    assert_eq!(r.get("result").and_then(Value::as_str), Some("installed"));
    let e = call(&format!(r#"{{"v":1,"id":4,"cmd":"claude.hook_install","args":{{"token":"{tok}"}}}}"#)).unwrap_err();
    assert_eq!(e.code, ErrorCode::PreviewExpired);
    let st = call(r#"{"v":1,"id":5,"cmd":"claude.hook_status"}"#).unwrap();
    assert_eq!(st.get("state").and_then(Value::as_str), Some("installed"));
    let p = call(r#"{"v":1,"id":6,"cmd":"claude.hook_preview","args":{"action":"remove"}}"#).unwrap();
    assert_eq!(p.get("branch").and_then(Value::as_str), Some("byte_identical"));
    let tok = p.get("token").and_then(Value::as_str).unwrap().to_owned();
    let r = call(&format!(r#"{{"v":1,"id":7,"cmd":"claude.hook_remove","args":{{"token":"{tok}"}}}}"#)).unwrap();
    assert_eq!(r.get("result").and_then(Value::as_str), Some("byte_identical"));
    assert_eq!(env.read(), orig);
    let mut stmt = db.conn().prepare("SELECT level, detail_json FROM event_log WHERE kind='claude_hook_config' ORDER BY id").unwrap();
    let rows: Vec<(String, String)> = stmt.query_map([], |r| Ok((r.get(0)?, r.get(1)?))).unwrap().map(Result::unwrap).collect();
    assert_eq!(rows, vec![("info".to_owned(), r#"{"event":"install"}"#.to_owned()), ("info".to_owned(), r#"{"event":"remove"}"#.to_owned())]);
}

/// 축소안(F-04.5): `PreToolUse` 없는 계획으로 연결 → 7 이벤트. 그 뒤 기본 계획으로 해제해도 우리 것은 전부 빠진다.
#[test]
fn reduced_plan_without_pre_tool_use() {
    let orig = fixture("v09_no_hooks_key");
    let env = Env::with_settings("reduced", &orig);
    let svc = pcdeck_core::claude::hookcfg::HookService::new(env.config(HookPlan::r4_default().without_pre_tool_use())).unwrap();
    install(&svc, false, T0).unwrap();
    let v = parse(&env.read());
    assert_eq!(count_command(&v, EXE), 7);
    assert!(v.get("hooks").unwrap().get("PreToolUse").is_none());
    assert_eq!(remove(&env.svc(), false, T0 + 1).unwrap().result, "byte_identical");
    assert_eq!(env.read(), orig);
}

/// 시험 모드 설치는 `args` 앞에 `--test-mode` — 중계기가 `PCDECK_HOME` 시험 폴더를 따른다.
#[test]
fn test_mode_arg_in_fragment() {
    let env = Env::with_settings("testarg", b"{}\n");
    let svc = pcdeck_core::claude::hookcfg::HookService::new(env.config(HookPlan::r4_default().with_test_mode_arg(true))).unwrap();
    install(&svc, false, T0).unwrap();
    let v = parse(&env.read());
    let first = v.get("hooks").unwrap().get("Stop").unwrap().as_array().unwrap()[0].get("hooks").unwrap().as_array().unwrap()[0].clone();
    let args: Vec<&str> = first.get("args").unwrap().as_array().unwrap().iter().map(|a| a.as_str().unwrap()).collect();
    assert_eq!(args, vec!["--test-mode", "--event", "Stop"]);
    assert_eq!(first.get("type").and_then(Value::as_str), Some("command"));
    assert_eq!(first.get("timeout").and_then(Value::as_i64), Some(5));
    assert!(first.get("onFailure").is_none());
    let pr = v.get("hooks").unwrap().get("PermissionRequest").unwrap().as_array().unwrap()[0].get("hooks").unwrap().as_array().unwrap()[0].clone();
    assert_eq!(pr.get("async").and_then(Value::as_bool), Some(true));
    assert!(Doc::load(&env.read()).is_ok());
}
