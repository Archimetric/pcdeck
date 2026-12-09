//! R3-T4 — IF-09 저장공간·격리·클라우드 명령(사용자 진입점과 같은 해석기 + 처리기)과 F-03.18 단일 잠금(AC-65).
//!
//! 모든 파일 작업은 `%TEMP%\pcdeck-r3\<실행ID>\` 시험 트리 안(주입 루트, 보관함도 트리 안 `vault`). 이 시험은 아무것도
//! 지우거나 옮기지 않는다 — 지우기·옮기기는 시험 대상인 제품 기능(토큰 → 실행·복원·비우기)만 한다. 사용자의 실제 경로·실제
//! 보관함·OneDrive 를 건드리지 않는다(동기화 루트 원천 = 빈 주입).

#[path = "storage_scan_support.rs"]
mod support;

use pcdeck_core::cloud::registry::{EnumError, SyncRootRead, SyncRootSource};
use pcdeck_core::error::{CoreError, ErrorCode};
use pcdeck_core::ipc::storage::{StorageRequest, handler};
use pcdeck_core::json::Value;
use pcdeck_core::storage::job::{JobKind, StorageConfig, StorageService};
use pcdeck_core::storage::quarantine::vault::TEXT_REMOVABLE;
use pcdeck_core::storage::roots::StorageRoots;
use pcdeck_core::home::RunMode;
use std::path::Path;
use std::sync::Arc;
use std::time::{Duration, Instant};
use support::*;

struct NoRoots;

impl SyncRootSource for NoRoots {
    fn read(&self) -> Result<SyncRootRead, EnumError> {
        Ok(SyncRootRead::default())
    }
}

fn service(env: &Env) -> StorageService {
    StorageService::new(StorageConfig::new(env.home.clone(), env.roots(), Arc::new(NoRoots)))
}

fn json_str(s: &str) -> String {
    pcdeck_core::json::to_string(&Value::from(s))
}

/// 화면이 보내는 문자열 그대로 → 해석 → 처리.
fn call(svc: &StorageService, text: &str) -> Result<Value, CoreError> {
    let req = match StorageRequest::decode(text) {
        Ok(Some(r)) => r,
        Ok(None) => panic!("저장공간 명령이 아님: {text}"),
        Err(e) => return Err(e.error),
    };
    handler::handle(svc, req.command, now())
}

fn ok(svc: &StorageService, text: &str) -> Value {
    call(svc, text).unwrap_or_else(|e| panic!("{text} -> {e}"))
}

fn code(svc: &StorageService, text: &str) -> ErrorCode {
    match call(svc, text) {
        Ok(v) => panic!("오류여야 함: {text} -> {v:?}"),
        Err(e) => e.code,
    }
}

fn wait_idle(svc: &StorageService) {
    let t = Instant::now();
    while svc.running_job().is_some() {
        assert!(t.elapsed() < Duration::from_secs(60), "작업이 끝나지 않음");
        std::thread::sleep(Duration::from_millis(20));
    }
}

fn i(v: &Value, k: &str) -> i64 {
    v.get(k).and_then(Value::as_i64).unwrap_or_else(|| panic!("{k} 없음: {v:?}"))
}

fn items_of(svc: &StorageService, scan_id: i64) -> Vec<Value> {
    let v = ok(svc, &format!(r#"{{"v":1,"id":1,"cmd":"storage.items","args":{{"scan_id":{scan_id},"limit":500}}}}"#));
    v.get("items").and_then(Value::as_array).cloned().unwrap()
}

fn item_at<'a>(items: &'a [Value], p: &Path) -> &'a Value {
    let want = p.to_str().unwrap().to_lowercase();
    items
        .iter()
        .find(|x| x.get("display_path").and_then(Value::as_str).is_some_and(|s| s.to_lowercase() == want))
        .unwrap_or_else(|| panic!("항목 없음 {want}: {items:#?}"))
}

fn scan(svc: &StorageService, scope: &str) -> i64 {
    let v = ok(svc, &format!(r#"{{"v":1,"id":1,"cmd":"storage.scan","args":{{"scope":"{scope}"}}}}"#));
    let id = i(&v, "scan_id");
    wait_idle(svc);
    let st = ok(svc, r#"{"v":1,"id":2,"cmd":"storage.status"}"#);
    assert!(st.get("job").is_some_and(Value::is_null), "{st:?}");
    let last = st.get("last").unwrap();
    assert_eq!((i(last, "scan_id"), last.get("outcome").and_then(Value::as_str)), (id, Some("done")), "{st:?}");
    id
}

/// 보관함 = `<트리>\vault`. 이동식 판정이면 확인 없이 거부되고(문구 = 이동식 경고), 확인을 붙이면 받는다.
fn set_vault(svc: &StorageService, env: &Env) -> std::path::PathBuf {
    let root = env.tree.join("vault");
    let req = |confirm: bool| {
        format!(
            r#"{{"v":1,"id":1,"cmd":"config.set","args":{{"key":"quarantine_root","value":{}{}}}}}"#,
            json_str(root.to_str().unwrap()),
            if confirm { r#","confirm_removable":true"# } else { "" }
        )
    };
    // config.set 은 R1 묶음이다 — 해석은 core Request, 처리는 다리가 엔진의 set_quarantine_root 로 넘긴다
    let parsed = pcdeck_core::ipc::Request::decode(&req(false)).unwrap();
    let pcdeck_core::ipc::Command::ConfigSetQuarantineRoot { value, confirm_removable } = parsed.command else { panic!("{parsed:?}") };
    let entry = match svc.set_quarantine_root(&value, confirm_removable, now()) {
        Ok(e) => e,
        Err(e) => {
            assert_eq!((e.code, e.message_ko.as_str()), (ErrorCode::InvalidRequest, TEXT_REMOVABLE), "이동식 판정만 허용되는 거부");
            let p = pcdeck_core::ipc::Request::decode(&req(true)).unwrap();
            let pcdeck_core::ipc::Command::ConfigSetQuarantineRoot { value, confirm_removable } = p.command else { panic!() };
            svc.set_quarantine_root(&value, confirm_removable, now()).unwrap()
        }
    };
    assert!(matches!(entry.state, Some(pcdeck_core::settings::ApplyState::Applied { .. })), "저장공간 엔진이 ack: {entry:?}");
    root
}

/// IF-09 사용자 진입점 한 바퀴: 규칙 스캔 → 항목 → 미리보기 → 실행(직접 삭제·격리) → 결과 → 원장 목록 → 복원 → 비우기.
#[test]
fn screen_commands_full_round_trip() {
    let env = Env::new("ipc-round");
    let t = env.temp().to_path_buf();
    write(&t.join("old.tmp"), &[1u8; 700]);
    let proj = env.profile().join("proj");
    write(&proj.join("Cargo.toml"), b"[package]");
    write(&proj.join("target").join("debug").join("a.bin"), &[2u8; 900]);
    let proj2 = env.profile().join("proj2");
    write(&proj2.join("package.json"), b"{}");
    write(&proj2.join("node_modules").join("m.js"), &[3u8; 300]);
    age_tree(env.profile(), days_ago(40));
    let svc = service(&env);

    // 상태(작업 없음)·7일 변화만
    let st = ok(&svc, r#"{"v":1,"id":1,"cmd":"storage.status"}"#);
    assert!(st.get("job").unwrap().is_null() && st.get("windirstat_installed").is_some());
    let tr = ok(&svc, r#"{"v":1,"id":1,"cmd":"storage.items","args":{"scan_id":0}}"#);
    assert!(tr.get("disk_trend").is_some() && tr.get("items").is_none(), "{tr:?}");

    // 규칙 스캔: 임시 파일은 직접 삭제 + 미리 선택
    let rules_id = scan(&svc, "rules");
    let items = items_of(&svc, rules_id);
    let tmp = item_at(&items, &t.join("old.tmp"));
    assert_eq!(
        (tmp.get("proposed_action").and_then(Value::as_str), tmp.get("recommended").and_then(Value::as_bool), tmp.get("selectable").and_then(Value::as_bool)),
        (Some("delete_regenerable"), Some(true), Some(true))
    );
    let v = ok(&svc, &format!(r#"{{"v":1,"id":1,"cmd":"storage.items","args":{{"scan_id":{rules_id}}}}}"#));
    let totals = v.get("category_totals").and_then(Value::as_array).unwrap();
    assert_eq!(totals.len(), 7, "분류 합계 7종");
    // 미리보기 → 실행 → 결과
    let tmp_id = i(tmp, "id");
    let pv = ok(&svc, &format!(r#"{{"v":1,"id":1,"cmd":"storage.preview","args":{{"scan_id":{rules_id},"item_ids":[{tmp_id}]}}}}"#));
    assert_eq!(i(pv.get("totals").unwrap(), "irreversible_count"), 1);
    let token = pv.get("token").and_then(Value::as_str).unwrap().to_owned();
    let ex = ok(&svc, &format!(r#"{{"v":1,"id":1,"cmd":"storage.execute","args":{{"token":{}}}}}"#, json_str(&token)));
    assert_eq!(i(&ex, "scan_id"), rules_id);
    wait_idle(&svc);
    let after = items_of(&svc, rules_id);
    assert_eq!(item_at(&after, &t.join("old.tmp")).get("result").and_then(Value::as_str), Some("ok"));
    assert!(!t.join("old.tmp").exists(), "재생성물 직접 삭제(제품 기능)");
    let last = ok(&svc, r#"{"v":1,"id":1,"cmd":"storage.status"}"#);
    assert_eq!(i(last.get("last").unwrap().get("exec").unwrap(), "ok_count"), 1);
    // 같은 토큰 두 번 = 만료(1회용)
    assert_eq!(code(&svc, &format!(r#"{{"v":1,"id":1,"cmd":"storage.execute","args":{{"token":{}}}}}"#, json_str(&token))), ErrorCode::PreviewExpired);

    // 격리: profile_large 에서 빌드 폴더(④) — 보관함 없이는 미리보기 needs_quarantine_root, 실행 QUARANTINE_ROOT_REQUIRED
    let large_id = scan(&svc, "profile_large");
    let items = items_of(&svc, large_id);
    let target = item_at(&items, &proj.join("target"));
    assert_eq!(target.get("proposed_action").and_then(Value::as_str), Some("quarantine"));
    let target_id = i(target, "id");
    let nm_id = i(item_at(&items, &proj2.join("node_modules")), "id");
    let pv = ok(&svc, &format!(r#"{{"v":1,"id":1,"cmd":"storage.preview","args":{{"scan_id":{large_id},"item_ids":[{target_id}]}}}}"#));
    assert_eq!(pv.get("needs_quarantine_root").and_then(Value::as_bool), Some(true));
    let tok = pv.get("token").and_then(Value::as_str).unwrap().to_owned();
    assert_eq!(
        code(&svc, &format!(r#"{{"v":1,"id":1,"cmd":"storage.execute","args":{{"token":{}}}}}"#, json_str(&tok))),
        ErrorCode::QuarantineRootRequired
    );
    assert!(proj.join("target").exists());
    let vault_root = set_vault(&svc, &env);
    let roots = ok(&svc, r#"{"v":1,"id":1,"cmd":"quarantine.roots"}"#);
    assert_eq!(roots.get("current").unwrap().get("usable").and_then(Value::as_bool), Some(true), "{roots:?}");
    let pv = ok(&svc, &format!(r#"{{"v":1,"id":1,"cmd":"storage.preview","args":{{"scan_id":{large_id},"item_ids":[{target_id},{nm_id}]}}}}"#));
    assert_eq!(pv.get("needs_quarantine_root").and_then(Value::as_bool), Some(false));
    let tok = pv.get("token").and_then(Value::as_str).unwrap().to_owned();
    ok(&svc, &format!(r#"{{"v":1,"id":1,"cmd":"storage.execute","args":{{"token":{}}}}}"#, json_str(&tok)));
    wait_idle(&svc);
    let after = items_of(&svc, large_id);
    for p in [proj.join("target"), proj2.join("node_modules")] {
        let it = item_at(&after, &p);
        assert_eq!((it.get("result").and_then(Value::as_str), it.get("executed_action").and_then(Value::as_str)), (Some("ok"), Some("quarantined")), "{it:?}");
        assert!(!p.exists());
    }
    assert!(vault_root.exists());

    // 원장 목록 → 복원 하나 → 비우기 하나
    let list = ok(&svc, r#"{"v":1,"id":1,"cmd":"quarantine.list"}"#);
    let rows = list.get("rows").and_then(Value::as_array).unwrap();
    assert_eq!(rows.len(), 2);
    for r in rows {
        assert_eq!((r.get("volume_attached").and_then(Value::as_bool), r.get("restorable").and_then(Value::as_bool)), (Some(true), Some(true)), "{r:?}");
    }
    let lid = |p: &Path| -> i64 {
        let want = p.to_str().unwrap().to_lowercase();
        let r = rows.iter().find(|r| r.get("original_path").and_then(Value::as_str).is_some_and(|s| s.to_lowercase() == want)).unwrap();
        i(r, "ledger_id")
    };
    let (restore_id, purge_id) = (lid(&proj.join("target")), lid(&proj2.join("node_modules")));
    let rs = ok(&svc, &format!(r#"{{"v":1,"id":1,"cmd":"quarantine.restore","args":{{"ledger_id":{restore_id}}}}}"#));
    assert_eq!(rs.get("state").and_then(Value::as_str), Some("restored"), "{rs:?}");
    assert!(proj.join("target").join("debug").join("a.bin").exists(), "원위치로 복원");
    let pp = ok(&svc, &format!(r#"{{"v":1,"id":1,"cmd":"quarantine.purge_preview","args":{{"ledger_ids":[{purge_id}]}}}}"#));
    assert_eq!((i(&pp, "count"), i(&pp, "bytes")), (1, 300));
    let ptok = pp.get("token").and_then(Value::as_str).unwrap().to_owned();
    assert_eq!(
        code(&svc, &format!(r#"{{"v":1,"id":1,"cmd":"quarantine.purge","args":{{"token":{},"confirm_text":"삭제"}}}}"#, json_str(&ptok))),
        ErrorCode::InvalidRequest,
        "확인 문구 불일치"
    );
    let confirm = pp.get("confirm_text_ko").and_then(Value::as_str).unwrap().to_owned();
    let pg = ok(&svc, &format!(r#"{{"v":1,"id":1,"cmd":"quarantine.purge","args":{{"token":{},"confirm_text":{}}}}}"#, json_str(&ptok), json_str(&confirm)));
    assert_eq!(i(&pg, "purged"), 1);
    let ck = ok(&svc, r#"{"v":1,"id":1,"cmd":"quarantine.check"}"#);
    assert_eq!((i(&ck, "missing_file"), i(&ck, "missing_ledger"), i(&ck, "hash_mismatch")), (0, 0, 0), "{ck:?}");
    // 클라우드: 원천 0개 → 카드 없음
    let cr = ok(&svc, r#"{"v":1,"id":1,"cmd":"cloud.roots"}"#);
    assert_eq!(cr.get("roots").and_then(Value::as_array).map(Vec::len), Some(0));
    assert_eq!(code(&svc, r#"{"v":1,"id":1,"cmd":"cloud.preview","args":{"root_id":99,"path":"C:\\x"}}"#), ErrorCode::RootNotFound);
}

/// AC-65(D-13): 작업이 잡혀 있는 동안 두 번째 scan·execute·restore·purge·cloud.apply·check 는 전부 `BUSY` 이고 DB·파일 변화
/// 0. 나가는 화살표 3개 — ① 끝나면 ② 취소하면 ③ 프로세스가 끝나면(새 엔진 = 빈 잠금) — 모두 다음 요청이 받아진다.
#[test]
fn ac65_single_lock_busy_and_three_exits() {
    let env = Env::new("ipc-ac65");
    let t = env.temp().to_path_buf();
    write(&t.join("keep.tmp"), &[1u8; 10]);
    age_tree(&t, days_ago(9));
    let svc = service(&env);
    let first = scan(&svc, "rules");
    let tid = i(item_at(&items_of(&svc, first), &t.join("keep.tmp")), "id");
    let pv = ok(&svc, &format!(r#"{{"v":1,"id":1,"cmd":"storage.preview","args":{{"scan_id":{first},"item_ids":[{tid}]}}}}"#));
    let tok = pv.get("token").and_then(Value::as_str).unwrap().to_owned();
    let counts = |e: &Env| -> (i64, i64, i64) {
        let q = |sql: &str| -> i64 { e.db.conn().query_row(sql, [], |r| r.get(0)).unwrap() };
        (q("SELECT COUNT(*) FROM cleanup_scans"), q("SELECT COUNT(*) FROM cleanup_items WHERE executed_action IS NOT NULL"), q("SELECT COUNT(*) FROM quarantine_ledger"))
    };
    let busy_all = |svc: &StorageService| {
        for text in [
            r#"{"v":1,"id":1,"cmd":"storage.scan","args":{"scope":"rules"}}"#.to_owned(),
            format!(r#"{{"v":1,"id":1,"cmd":"storage.execute","args":{{"token":{}}}}}"#, json_str(&tok)),
            r#"{"v":1,"id":1,"cmd":"quarantine.restore","args":{"ledger_id":1}}"#.to_owned(),
            r#"{"v":1,"id":1,"cmd":"quarantine.purge","args":{"token":"qp1-1","confirm_text":"x"}}"#.to_owned(),
            r#"{"v":1,"id":1,"cmd":"cloud.apply","args":{"token":"cp1-1"}}"#.to_owned(),
            r#"{"v":1,"id":1,"cmd":"quarantine.check"}"#.to_owned(),
        ] {
            assert_eq!(code(svc, &text), ErrorCode::Busy, "{text}");
        }
    };
    let before = counts(&env);
    // 스캔이 진행 중(잠금 = 스캔)
    let guard = svc.try_begin(JobKind::Scan, now()).unwrap();
    let st = ok(&svc, r#"{"v":1,"id":1,"cmd":"storage.status"}"#);
    assert_eq!(st.get("job").and_then(Value::as_str), Some("scan"));
    busy_all(&svc);
    assert_eq!(counts(&env), before, "BUSY 동안 DB 변화 0");
    assert!(t.join("keep.tmp").exists(), "파일 변화 0");
    // ③ 프로세스가 끝남 = 메모리 잠금 — 새 엔진(다음 시작)은 같은 DB 에서 바로 받는다
    let restarted = service(&env);
    assert!(restarted.try_begin(JobKind::Check, now()).is_ok(), "다음 시작은 빈 잠금(디스크 래치 없음)");
    // ① 끝남
    drop(guard);
    assert!(svc.running_job().is_none());
    let g = svc.try_begin(JobKind::Check, now()).expect("끝난 뒤 받음");
    drop(g);
    // ② 취소: 실제 스캔(느린 트리) 중 취소 → 잠금이 풀리고 다음 요청이 받아진다
    let many = env.profile().join("many");
    for d in 0..400 {
        write(&many.join(format!("d{d}")).join("x.txt"), b"x");
    }
    let v = ok(&svc, r#"{"v":1,"id":1,"cmd":"storage.scan","args":{"scope":"profile_large"}}"#);
    let sid = i(&v, "scan_id");
    let c = ok(&svc, r#"{"v":1,"id":1,"cmd":"storage.cancel"}"#);
    assert!(c.get("was_running").and_then(Value::as_bool).is_some());
    wait_idle(&svc);
    let status: String = env.db.conn().query_row("SELECT status FROM cleanup_scans WHERE id = ?1", [sid], |r| r.get(0)).unwrap();
    assert!(status == "cancelled" || status == "done", "{status}");
    assert!(svc.try_begin(JobKind::Scan, now()).is_ok(), "취소 뒤 받음");
    // 패닉으로 끝난 작업도 잠금을 남기지 않는다(증서가 풀림과 함께 버려짐)
    let svc2 = svc.clone();
    let r = std::thread::spawn(move || {
        let _g = svc2.try_begin(JobKind::Restore, now()).unwrap();
        panic!("시험: 작업 중 패닉");
    })
    .join();
    assert!(r.is_err());
    assert!(svc.running_job().is_none(), "패닉 뒤에도 잠금 없음");
    // 토큰은 BUSY 동안 소모되지 않았다 — 지금은 실행된다
    ok(&svc, &format!(r#"{{"v":1,"id":1,"cmd":"storage.execute","args":{{"token":{}}}}}"#, json_str(&tok)));
    wait_idle(&svc);
    assert!(!t.join("keep.tmp").exists());
}

/// C-1 실제 읽기 전용 모드: 실행·복원·비우기·온라인 전용은 잠금을 잡아도 OS 호출 전에 `LOCAL_REFUSED`(파일을 읽지도 않는다 —
/// 이 시험은 스캔하지 않는다). 시작 순서는 복구를 건너뛴다.
#[test]
fn real_readonly_refuses_every_change_before_os() {
    let home = support_home("ipc-c1");
    let roots = StorageRoots::resolve_os(RunMode::Test, true, home.root()).unwrap();
    let svc = StorageService::new(StorageConfig::new(home, roots, Arc::new(NoRoots)));
    for text in [
        r#"{"v":1,"id":1,"cmd":"storage.execute","args":{"token":"sp1-1"}}"#,
        r#"{"v":1,"id":1,"cmd":"quarantine.restore","args":{"ledger_id":1}}"#,
        r#"{"v":1,"id":1,"cmd":"quarantine.purge","args":{"token":"qp1-1","confirm_text":"영구 삭제"}}"#,
        r#"{"v":1,"id":1,"cmd":"cloud.apply","args":{"token":"cp1-1"}}"#,
    ] {
        assert_eq!(code(&svc, text), ErrorCode::LocalRefused, "{text}");
        assert!(svc.running_job().is_none(), "거부 뒤 잠금 없음");
    }
    let rep = svc.startup(now());
    assert!(rep.recovery_skipped && rep.recovery.is_none(), "{rep:?}");
    let (next_check, _) = svc.schedule();
    assert!(next_check.is_some_and(|t| t > now()), "24시간 예약");
}

fn support_home(name: &str) -> pcdeck_core::home::DataHome {
    // storage_scan_support 의 Env 와 같은 시험 홈(PCDECK_HOME 시험 폴더) — 운영 DB 무접촉
    Env::new(name).home
}

/// 시작 순서: 중단된 실행 항목을 복구하고(원장 → 항목), 점검을 돌고, 24시간 예약을 건다. 예약 확인은 메모리 비교뿐.
#[test]
fn startup_recovers_then_checks_then_schedules() {
    let env = Env::new("ipc-start");
    env.db
        .conn()
        .execute_batch(
            "INSERT INTO cleanup_scans (started_at_ms, scope, status) VALUES (1, 'rules', 'done');
             INSERT INTO cleanup_items (scan_id, path, category, size_bytes, proposed_action, executed_action)
             VALUES (1, 'C:\\pcdeck-r3-none\\x', 'regenerable', 1, 'delete_regenerable', 'deleted');",
        )
        .unwrap();
    let svc = service(&env);
    assert!(!svc.due(now()), "시작 전에는 예약 없음");
    let rep = svc.startup(now());
    assert_eq!(rep.recovery.map(|r| r.items.interrupted_deletes), Some(1), "{rep:?}");
    let (r, d): (Option<String>, Option<String>) =
        env.db.conn().query_row("SELECT result, error_detail FROM cleanup_items WHERE id = 1", [], |r| Ok((r.get(0)?, r.get(1)?))).unwrap();
    assert_eq!((r.as_deref(), d.as_deref()), (Some("failed"), Some("interrupted")));
    assert!(rep.check.is_some());
    assert!(!svc.due(now()), "점검 직후 — 다음은 24시간 뒤");
    assert!(svc.due(now() + pcdeck_core::storage::job::CHECK_INTERVAL_MS + 1));
    // 잠금이 잡혀 있으면 예약 점검은 10분 뒤로(래치 아님)
    svc.force_check_due(now());
    let g = svc.try_begin(JobKind::Scan, now()).unwrap();
    let due = svc.run_due(now());
    assert!(due.check_deferred && due.check.is_none());
    let (next, _) = svc.schedule();
    assert!(next.is_some_and(|t| t > now() + 9 * 60_000 && t <= now() + pcdeck_core::storage::job::CHECK_RETRY_MS + 1_000));
    drop(g);
}

/// 사용자 규칙 추가(`quarantine_move`·`builtin=0` 만) — 같은 경로 두 번이면 같은 id, 분류·위치 거부.
#[test]
fn rule_add_only_quarantine_rules() {
    let env = Env::new("ipc-rule");
    let dir = env.profile().join("Downloads").join("iso");
    write(&dir.join("a.iso"), &[1u8; 5]);
    let svc = service(&env);
    let t = format!(r#"{{"v":1,"id":1,"cmd":"storage.rule_add","args":{{"path":{},"category":"large_file"}}}}"#, json_str(dir.to_str().unwrap()));
    let a = i(&ok(&svc, &t), "rule_id");
    assert_eq!(i(&ok(&svc, &t), "rule_id"), a, "중복 행 없음");
    let (kind, builtin): (String, i64) =
        env.db.conn().query_row("SELECT kind, builtin FROM cleanup_rules WHERE id = ?1", [a], |r| Ok((r.get(0)?, r.get(1)?))).unwrap();
    assert_eq!((kind.as_str(), builtin), ("quarantine_move", 0));
    let bad = format!(r#"{{"v":1,"id":1,"cmd":"storage.rule_add","args":{{"path":{},"category":"large_file"}}}}"#, json_str(env.layout.system_drive.join("Windows").join("x").to_str().unwrap()));
    assert_eq!(code(&svc, &bad), ErrorCode::InvalidRequest, "시스템 경로 안 거부");
    assert_eq!(code(&svc, r#"{"v":1,"id":1,"cmd":"storage.rule_add","args":{"path":"C:\\","category":"large_file"}}"#), ErrorCode::InvalidRequest);
    // 규칙 스캔이 그 폴더를 ②′ 로 잡는다
    let sid = scan(&svc, "rules");
    let it = item_at(&items_of(&svc, sid), &dir).clone();
    assert_eq!((it.get("category").and_then(Value::as_str), it.get("proposed_action").and_then(Value::as_str)), (Some("large_file"), Some("quarantine")));
}
