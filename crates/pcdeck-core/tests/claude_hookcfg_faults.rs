//! R4-T3 설정 병합·원복 — §4 게이트 2 의 반증(실패 쪽): 깨진 입력·UTF-16·읽기 전용·심볼릭 링크 → 쓰기 0, 쓰기 도중 중단
//! (임시 파일 단계·교체 단계, 같은 프로세스 + **실제 프로세스 종료**) → 원본 또는 병합본 중 하나, 교체 직전 외부 수정 → 중단,
//! 쓴 뒤 검증 실패 → 즉시 복구, 시험 가드(실제 `~/.claude` 겹침 거부), 음성 대조군(부분 문자열 식별 → 미끼 삭제 검출),
//! 파일 입출력 지점 정적 검사.

#[path = "claude_hookcfg_support.rs"]
mod support;

use pcdeck_core::claude::hookcfg::edit;
use pcdeck_core::claude::hookcfg::engine::{self, EngineError};
use pcdeck_core::claude::hookcfg::service::{HookAction, HookError, HookFault, HookService};
use pcdeck_core::claude::hookcfg::{ClaudeHome, ClaudeHomeError, HookPlan, RealClaudeRoots, doc::Doc, scan};
use pcdeck_core::event_log::Level;
use pcdeck_core::home::{MapEnv, ProcessEnv, RunMode};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use support::*;

const BROKEN: [(&str, &str); 11] = [
    ("b01_trailing_comma", "syntax"),
    ("b02_comment", "syntax"),
    ("b03_duplicate_key", "duplicate_key"),
    ("b04_truncated", "syntax"),
    ("b05_utf16le_bom", "utf16"),
    ("b06_cp949", "not_utf8"),
    ("b07_root_array", "root_not_object"),
    ("b08_hooks_array", "hooks_not_object"),
    ("b09_event_object", "event_not_array"),
    ("b10_utf16le_nobom", "utf16"),
    ("b11_single_quotes", "syntax"),
];

/// 깨진 JSON·끝 쉼표·주석·중복 키·UTF-16·cp949·모양 다름 → 미리보기에서 거부, 파일·임시 파일·기록 쓰기 0.
/// 상태는 `unreadable` 로 이유를 보이고(모양 오류 b08·b09 는 파일 자체는 JSON 이라 상태는 읽힘), IF-09 오류는 `INVALID_REQUEST`.
#[test]
fn broken_inputs_are_refused_without_any_write() {
    for (name, code) in BROKEN {
        let orig = fixture(name);
        let env = Env::with_settings(name, &orig);
        let svc = env.svc();
        let e = svc.preview(HookAction::Install, false, T0).unwrap_err();
        assert_eq!(e.code(), code, "{name}");
        assert_eq!(e.to_core().code, pcdeck_core::error::ErrorCode::InvalidRequest, "{name}");
        // 해제 미리보기: JSON 자체가 깨졌으면 거부, 모양만 다르면(우리 것이 있을 수 없음) "뺄 것 없음"·토큰 없음
        match svc.preview(HookAction::Remove, false, T0) {
            Err(e2) => assert!(matches!(e2, HookError::Doc(_)), "{name}: {e2:?}"),
            Ok(p) => {
                assert!(matches!(code, "hooks_not_object" | "event_not_array"), "{name}");
                assert!(!p.changes && p.token.is_none(), "{name}");
            }
        }
        assert_eq!(env.read(), orig, "{name}: 파일 무변경");
        assert!(!env.temp_file().exists(), "{name}: 임시 파일 0");
        assert!(env.records().is_empty(), "{name}: 기록 0");
        let st = svc.status();
        if matches!(code, "hooks_not_object" | "event_not_array") {
            assert_eq!(st.state, "not_installed", "{name}");
        } else {
            assert_eq!((st.state, st.problem.as_ref().map(|p| p.0)), ("unreadable", Some(code)), "{name}");
        }
    }
}

/// 읽기 전용 → 거부·쓰기 0. 심볼릭 링크 → 거부·링크 대상 무변경(만들 권한이 없으면 미시험으로 출력).
#[test]
fn readonly_and_symlink_are_refused() {
    let orig = fixture("v01_canonical_lf_2sp");
    let env = Env::with_settings("readonly", &orig);
    let mut perm = std::fs::metadata(env.settings()).unwrap().permissions();
    perm.set_readonly(true);
    std::fs::set_permissions(env.settings(), perm).unwrap();
    let svc = env.svc();
    assert_eq!(svc.preview(HookAction::Install, false, T0).unwrap_err(), HookError::Unsafe("readonly"));
    assert_eq!(svc.status().state, "unreadable");
    assert_eq!(env.read(), orig);
    assert!(!env.temp_file().exists());

    let env = Env::new("symlink", true);
    let real_target = env.root.join("elsewhere.json");
    std::fs::write(&real_target, &orig).unwrap();
    match std::os::windows::fs::symlink_file(&real_target, env.settings()) {
        Err(e) => println!("심볼릭 링크 시험 미실행 — 만들 권한 없음(os error {:?})", e.raw_os_error()),
        Ok(()) => {
            let svc = env.svc();
            assert_eq!(svc.preview(HookAction::Install, false, T0).unwrap_err(), HookError::Unsafe("reparse"));
            assert_eq!(std::fs::read(&real_target).unwrap(), orig);
            println!("심볼릭 링크 시험 실행 — 거부·대상 무변경");
        }
    }
}

fn faulty(env: &Env, at: HookFault) -> HookService {
    env.svc_with_fault(Box::new(move |f| f == at))
}

/// 쓰기 도중 중단(같은 프로세스 — 그 자리에서 빠져나와 이후 기록 0): 대상은 늘 원본 또는 병합본 중 하나, 구문 OK.
/// 중단 뒤 새 서비스(재시작 흉내)로 상태·해제가 정상.
#[test]
fn interrupted_writes_leave_original_or_merged_never_half() {
    let orig = fixture("v02_crlf");
    let merged = engine::install(Some(&orig), EXE, &HookPlan::r4_default(), false).unwrap().new;
    for (at, want_merged, temp_left) in [
        (HookFault::AfterUndoRecord, false, false),
        (HookFault::TempPartial, false, true),
        (HookFault::BeforeRecheck, false, true),
        (HookFault::BeforeReplace, false, true),
        (HookFault::AfterReplace, true, false),
    ] {
        let env = Env::with_settings(&format!("int-{at:?}"), &orig);
        let svc = faulty(&env, at);
        assert_eq!(install(&svc, false, T0).unwrap_err(), HookError::Interrupted(at), "{at:?}");
        let now = env.read();
        assert_eq!(now, if want_merged { merged.clone() } else { orig.clone() }, "{at:?}");
        assert!(Doc::load(&now).is_ok(), "{at:?}");
        assert_eq!(env.temp_file().exists(), temp_left, "{at:?}");
        assert_eq!(env.records().len(), 1, "{at:?}: 되돌림 기록은 쓰기 전에 있다(I-H1)");
        // 재시작
        let fresh = env.svc();
        let st = fresh.status();
        assert_eq!(st.temp_left, temp_left, "{at:?}");
        if want_merged {
            assert_eq!((st.state, st.byte_restore_ready), ("installed", true), "{at:?}");
            assert_eq!(remove(&fresh, false, T0 + 1).unwrap().result, "byte_identical", "{at:?}");
        } else {
            assert_eq!(st.state, "not_installed", "{at:?}");
            install(&fresh, false, T0 + 1).unwrap();
            assert!(!env.temp_file().exists(), "{at:?}: 남았던 임시 파일은 다음 교체로 소비");
            assert_eq!(remove(&fresh, false, T0 + 2).unwrap().result, "byte_identical", "{at:?}");
        }
        assert_eq!(env.read(), orig, "{at:?}");
    }
}

/// 쓴 뒤 다시 읽은 결과가 다름(주입) → 메모리의 원본으로 즉시 복구 + `verify_failed`·`restored_from_backup` 기록.
#[test]
fn verify_failure_restores_original_immediately() {
    for name in ["v06_utf8_bom", "v12_noncanonical_numbers"] {
        let orig = fixture(name);
        let env = Env::with_settings(&format!("verify-{name}"), &orig);
        let svc = faulty(&env, HookFault::CorruptReadback);
        let tok = svc.preview(HookAction::Install, false, T0).unwrap().token.unwrap();
        let mut log = Log::default();
        assert_eq!(svc.install(&tok, T0, &mut log.f()).unwrap_err(), HookError::VerifyFailed { restored: true }, "{name}");
        assert_eq!(env.read(), orig, "{name}");
        assert_eq!(log.0, vec![("verify_failed", Level::Warn), ("restored_from_backup", Level::Warn)], "{name}");
    }
    // 원본이 없던 경우: 복구는 뼈대로
    let env = Env::new("verify-absent", true);
    let svc = faulty(&env, HookFault::CorruptReadback);
    let tok = svc.preview(HookAction::Install, false, T0).unwrap().token.unwrap();
    let mut log = Log::default();
    assert_eq!(svc.install(&tok, T0, &mut log.f()).unwrap_err(), HookError::VerifyFailed { restored: true });
    assert_eq!(env.read(), engine::SKELETON.as_bytes());
}

/// 교체 직전 외부 수정(I-H6 둘째 확인): 임시 파일을 쓴 뒤 다른 프로세스가 대상을 바꿈 → 중단, 그 수정이 그대로 남음.
#[test]
fn external_change_just_before_replace_aborts() {
    let orig = fixture("v04_tab_indent");
    let env = Env::with_settings("external", &orig);
    let target = env.settings();
    let mut changed = orig.clone();
    changed.extend_from_slice(b"\n");
    let changed2 = changed.clone();
    let svc = env.svc_with_fault(Box::new(move |f| {
        if f == HookFault::BeforeRecheck {
            std::fs::write(&target, &changed2).unwrap();
        }
        false
    }));
    assert_eq!(install(&svc, false, T0).unwrap_err(), HookError::Changed);
    assert_eq!(env.read(), changed);
    // 다시 미리보기하면 진행된다
    let ok = env.svc();
    install(&ok, false, T0 + 1).unwrap();
    assert_eq!(remove(&ok, false, T0 + 2).unwrap().result, "byte_identical");
    assert_eq!(env.read(), changed);
}

/// 해제 쪽 중단도 같은 규칙: 원본(병합본) 또는 해제본 중 하나.
#[test]
fn interrupted_remove_leaves_one_of_two() {
    let orig = fixture("h7_seven_events");
    for at in [HookFault::TempPartial, HookFault::AfterReplace] {
        let env = Env::with_settings(&format!("rm-{at:?}"), &orig);
        install(&env.svc(), false, T0).unwrap();
        let merged = env.read();
        let svc = faulty(&env, at);
        assert_eq!(remove(&svc, false, T0 + 1).unwrap_err(), HookError::Interrupted(at));
        let now = env.read();
        assert!(now == merged || now == orig, "{at:?}");
        assert!(Doc::load(&now).is_ok());
    }
}

/// 실제 프로세스 종료: 자식(이 시험 실행 파일 자신)이 교체 직전·직후에 `process::exit` 로 끝난다(제품 코드에 종료 호출 없음 —
/// 주입 훅 안에서 시험 바이너리가 끝남). 부모는 끝날 때까지 기다린 뒤 파일이 원본 또는 병합본인지 본다.
#[test]
fn real_process_exit_mid_write() {
    let orig = fixture("v03_indent4");
    let merged = engine::install(Some(&orig), EXE, &HookPlan::r4_default(), false).unwrap().new;
    for (point, want_merged) in [("before_replace", false), ("after_replace", true), ("temp_partial", false)] {
        let env = Env::with_settings(&format!("crash-{point}"), &orig);
        let status = std::process::Command::new(std::env::current_exe().unwrap())
            .args(["--exact", "crash_child", "--ignored", "--nocapture", "--test-threads", "1"])
            .env("PCDECK_T3_CRASH_DIR", &env.root)
            .env("PCDECK_T3_CRASH_AT", point)
            .stdout(std::process::Stdio::null())
            .stderr(std::process::Stdio::null())
            .status()
            .unwrap();
        assert_eq!(status.code(), Some(91), "{point}: 자식이 주입 지점에서 끝남");
        let now = env.read();
        assert_eq!(now, if want_merged { merged.clone() } else { orig.clone() }, "{point}");
        assert!(Doc::load(&now).is_ok());
        let fresh = env.svc();
        if want_merged {
            assert_eq!(remove(&fresh, false, T0 + 1).unwrap().result, "byte_identical");
        } else {
            install(&fresh, false, T0 + 1).unwrap();
            assert_eq!(remove(&fresh, false, T0 + 2).unwrap().result, "byte_identical");
        }
        assert_eq!(env.read(), orig, "{point}");
    }
}

/// 위 시험의 자식 쪽 — 환경 변수가 없으면 아무것도 하지 않는다.
#[test]
#[ignore = "real_process_exit_mid_write 가 자식으로만 실행"]
fn crash_child() {
    let (Some(dir), Some(at)) = (std::env::var_os("PCDECK_T3_CRASH_DIR"), std::env::var("PCDECK_T3_CRASH_AT").ok()) else {
        return;
    };
    let env = Env { root: PathBuf::from(&dir), claude: PathBuf::from(&dir).join("claude-home"), data: PathBuf::from(&dir).join("data") };
    let partial_seen = Arc::new(AtomicBool::new(false));
    let seen = partial_seen.clone();
    let at2 = at.clone();
    let svc = env.svc_with_fault(Box::new(move |f| match (at2.as_str(), f) {
        ("before_replace", HookFault::BeforeReplace) | ("after_replace", HookFault::AfterReplace) => std::process::exit(91),
        ("temp_partial", HookFault::TempPartial) => {
            seen.store(true, Ordering::SeqCst);
            true
        }
        _ => false,
    }));
    let r = install(&svc, false, T0);
    if partial_seen.load(Ordering::SeqCst) {
        // 임시 파일 절반을 쓴 직후 — 정리 없이 프로세스가 끝난다
        assert!(r.is_err());
        std::process::exit(91);
    }
    std::process::exit(1);
}

/// 시험 가드: `--claude-home` 이 실제 `~/.claude`(같음·안쪽·조상) 또는 `CLAUDE_CONFIG_DIR` 과 겹치면 시작 거부.
/// 시험 모드에서 명시 홈 없음·운영 모드에서 명시 홈 있음도 거부. 되돌림 기록 폴더가 실제 홈과 겹쳐도 거부.
/// 실제 경로는 문자열로만 다룬다(이 시험은 실제 폴더를 열거나 목록을 보지 않는다).
#[test]
fn guard_refuses_real_claude_home() {
    let real = RealClaudeRoots::from_os(&ProcessEnv).unwrap();
    let rc = real.profile_claude.clone();
    let profile = rc.parent().unwrap().to_path_buf();
    for bad in [rc.clone(), rc.join("x"), rc.join("projects").join("y"), profile.clone()] {
        let e = ClaudeHome::resolve(RunMode::Test, Some(&bad), &ProcessEnv, real.clone()).unwrap_err();
        assert_eq!(e, ClaudeHomeError::OverlapsReal);
        assert!(e.to_string().contains("To fix"));
    }
    let fake_cfg = RealClaudeRoots { profile_claude: rc.clone(), config_dir: Some(PathBuf::from(r"Q:\cfg-claude")) };
    assert_eq!(
        ClaudeHome::resolve(RunMode::Test, Some(Path::new(r"Q:\cfg-claude\a")), &ProcessEnv, fake_cfg).unwrap_err(),
        ClaudeHomeError::OverlapsReal
    );
    assert_eq!(ClaudeHome::resolve(RunMode::Test, None, &ProcessEnv, real.clone()).unwrap_err(), ClaudeHomeError::TestWithoutExplicit);
    let env = Env::new("guard", true);
    assert_eq!(
        ClaudeHome::resolve(RunMode::Production, Some(&env.claude), &MapEnv::default(), real.clone()).unwrap_err(),
        ClaudeHomeError::ExplicitInProduction
    );
    let mut cfg = env.config(HookPlan::r4_default());
    cfg.data_dir = rc.join("pcdeck-data");
    assert!(matches!(HookService::new(cfg), Err(HookError::Guard(ClaudeHomeError::OverlapsReal))));
    let svc = env.svc();
    let home = svc.config().home.clone();
    assert_eq!(home.guard(&rc.join("settings.json")), Err(ClaudeHomeError::OutsideHome));
    // 모든 시험 서비스의 대상 경로는 가짜 홈 안
    assert!(home.settings_path().starts_with(std::env::temp_dir()));
}

/// Claude 폴더가 없으면 기능 없음(F-04.1): 상태 `unavailable`, 미리보기 거부, 폴더·파일을 만들지 않는다.
#[test]
fn no_claude_home_means_no_feature() {
    let env = Env::new("nohome", false);
    let svc = env.svc();
    let st = svc.status();
    assert_eq!((st.claude_home_found, st.state), (false, "unavailable"));
    assert_eq!(svc.preview(HookAction::Install, false, T0).unwrap_err(), HookError::NoClaudeHome);
    assert!(!env.claude.exists());
    assert!(env.records().is_empty());
}

/// 중계기 경로 검사: 절대 경로 + 파일 이름 `pcdeck-hook.exe` 만.
#[test]
fn hook_exe_must_be_absolute_pcdeck_hook() {
    let env = Env::new("exe", true);
    for bad in [r"pcdeck-hook.exe", r"C:\x\pcdeck-hook.cmd", r"C:\x\other.exe", r"C:\x\pcdeck-hook.exe\"] {
        let mut cfg = env.config(HookPlan::r4_default());
        cfg.hook_exe = PathBuf::from(bad);
        assert!(matches!(HookService::new(cfg), Err(HookError::BadExe)), "{bad}");
    }
}

/// 음성 대조군: "우리 것" 식별을 부분 문자열(`pcdeck-hook` 포함)로 바꾸면 미끼(`echo pcdeck-hook`, 셸 문자열, 이전 위치)까지
/// 지워지고, 내용 동치 검사가 그것을 잡는다. 정확 일치 식별은 통과.
#[test]
fn negative_control_substring_identification_is_caught() {
    for name in ["v01_canonical_lf_2sp", "l01_legacy_and_bait", "h7_seven_events"] {
        let orig = fixture(name);
        let merged = engine::install(Some(&orig), EXE, &HookPlan::r4_default(), false).unwrap().new;
        let doc = Doc::load(&merged).unwrap();
        let substring = |c: &str| c.contains("pcdeck-hook");
        let plan = edit::plan_remove(&doc.text, &doc.root, &substring).unwrap();
        let bad = doc.bytes_of(&edit::apply(&doc.text, &plan.edits).unwrap());
        assert_eq!(engine::verify_remove(&merged, &bad, EXE, false), Err(EngineError::Verify("content_changed")), "{name}");
        let exact = |c: &str| c == EXE;
        let plan = edit::plan_remove(&doc.text, &doc.root, &exact).unwrap();
        let good = doc.bytes_of(&edit::apply(&doc.text, &plan.edits).unwrap());
        assert_eq!(engine::verify_remove(&merged, &good, EXE, false), Ok(()), "{name}");
    }
    // 병합 쪽 대조군: 우리 조각에 onFailure 를 넣은 결과는 검사가 잡는다.
    let orig = fixture("v01_canonical_lf_2sp");
    let merged = engine::install(Some(&orig), EXE, &HookPlan::r4_default(), false).unwrap().new;
    let text = String::from_utf8(merged).unwrap();
    let injected = text.replacen("\"timeout\": 5", "\"timeout\": 5, \"onFailure\": \"block\"", 1);
    assert_ne!(injected, text);
    assert_eq!(
        engine::verify_install(&orig, injected.as_bytes(), EXE, &HookPlan::r4_default(), false),
        Err(EngineError::Verify("on_failure_present"))
    );
    assert!(engine::handlers_with_on_failure(&Doc::load(injected.as_bytes()).unwrap().value, EXE) == 1);
}

/// 정적 검사: `hookcfg/` 의 파일 열기·목록·교체·폴더 만들기 호출은 `fileio.rs` 에만 있고(정확한 건수), `ipc/claude.rs` 에는 0.
/// 음성 대조군: 다른 파일에 열기 호출을 하나 넣은 글은 걸린다.
#[test]
fn hookcfg_file_io_only_in_fileio() {
    const PATTERNS: [&str; 12] = [
        "File::open(",
        "File::create(",
        "OpenOptions::new(",
        "fs::read(",
        "fs::write(",
        "read_to_string(",
        "CreateFileW(",
        "ReplaceFileW(",
        "read_dir(",
        "create_dir",
        "symlink_metadata(",
        "fs::metadata(",
    ];
    fn count(text: &str) -> usize {
        text.lines()
            .take_while(|l| !l.trim_start().starts_with("#[cfg(test)]"))
            .map(|l| match l.find("//") {
                Some(i) => &l[..i],
                None => l,
            })
            .map(|l| PATTERNS.iter().filter(|p| l.contains(*p)).count())
            .sum()
    }
    let src = Path::new(env!("CARGO_MANIFEST_DIR")).join("src");
    let dir = src.join("claude").join("hookcfg");
    let mut found = std::collections::BTreeMap::new();
    for e in std::fs::read_dir(&dir).unwrap() {
        let p = e.unwrap().path();
        if p.extension().is_some_and(|x| x == "rs") {
            let n = count(&std::fs::read_to_string(&p).unwrap());
            if n > 0 {
                found.insert(p.file_name().unwrap().to_string_lossy().into_owned(), n);
            }
        }
    }
    let want: std::collections::BTreeMap<String, usize> = [("fileio.rs".to_owned(), 7)].into();
    assert_eq!(found, want, "열기 지점: stat·read_capped·create_new·write_temp·replace·ensure_dir·list_names");
    assert_eq!(count(&std::fs::read_to_string(src.join("ipc").join("claude.rs")).unwrap()), 0);
    assert_eq!(count("fn sneaky() { let _ = std::fs::read_to_string(\"x\"); }\n"), 1, "대조군");
    assert_eq!(count("// std::fs::read_to_string(\"x\")\n"), 0, "주석은 세지 않음");
}

/// 스캐너가 쓰는 위치가 원문 그대로인지(공개 API 로 한 번 더): 13 변형 모두 루트 위치 = BOM 뒤 전체(앞뒤 공백 제외).
#[test]
fn scanner_spans_cover_every_variant() {
    for name in VARIANTS {
        let d = Doc::load(&fixture(name)).unwrap();
        let (s, e) = d.root.span();
        assert_eq!(d.text[s..e].trim(), d.text.trim(), "{name}");
        assert_eq!(scan::scan(&d.text).unwrap(), d.root);
    }
}
