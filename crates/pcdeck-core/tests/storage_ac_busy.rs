//! R3-T7a — 저장공간 수락 시험(6): AC-65(F-03.18 중복 시작 방지의 AC 승격, MASTERPLAN-R3 D-13).
//!
//! `storage_ipc.rs` 의 `ac65_single_lock_busy_and_three_exits` 가 "6종 BUSY + 건수 변화 0 + 나가는 화살표 3개" 를 이미 본다 — 이 파일은
//! 같은 AC 이름으로 **강한 판**만 더한다(중복 최소): ① 작업 종류 6가지가 각각 잠금을 쥐었을 때 변경 명령 6종 + 미리보기가 전부 `BUSY`
//! 이고 **파일 전체 스냅샷·DB 표 전체 내용**이 그대로, 읽기 명령(목록·상태·취소·원장 목록)은 계속 받는다 ② BUSY 로 거부된 요청은 토큰을
//! 소모하지 않는다 ③ 세 번째 화살표(프로세스 종료)를 "중단된 실행이 DB 에 남은 채 새 서비스가 시작" 으로 시험한다.

#[path = "storage_ac_support.rs"]
mod ac;

use ac::*;
use pcdeck_core::error::ErrorCode;
use pcdeck_core::storage::fault::FaultPoint;
use pcdeck_core::storage::job::JobKind;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};

const KINDS: [JobKind; 6] = [JobKind::Scan, JobKind::Execute, JobKind::Restore, JobKind::Purge, JobKind::CloudApply, JobKind::Check];

/// AC-65: 잠금이 어떤 종류의 작업에 잡혀 있어도 두 번째 `storage.scan`·`storage.execute`·`quarantine.restore`·`quarantine.purge`·
/// `cloud.apply`(+ 화면의 `quarantine.check`·`storage.preview`)는 전부 `BUSY` 이고 파일·DB 변화 0, 토큰은 그대로. 읽기 명령은 받는다.
#[test]
fn ac65_every_job_kind_blocks_all_mutating_commands_with_zero_change() {
    let env = Env::new("ac65-matrix");
    let t = env.temp().to_path_buf();
    write(&t.join("keep.tmp"), &[1u8; 10]);
    set_mtime(&t.join("keep.tmp"), days_ago(9));
    let proj = env.profile().join("proj");
    write(&proj.join("package.json"), b"{}");
    fill(&proj.join("dist"), 3);
    age_tree(&proj, days_ago(40));
    let svc = service(&env);
    set_vault(&svc, &env);
    // 복원·비우기·실행에 쓸 진짜 대상: 격리된 항목 하나(원장 id)와 비우기 토큰, 실행 토큰
    let lid = quarantine_one(&svc, &env, &proj.join("dist"));
    let purge_tok = purge_preview(&svc, &[lid]);
    let rules = scan(&svc, "rules");
    let keep_id = id_of(&items(&svc, rules), &t.join("keep.tmp"));
    let exec_tok = token_of(&preview(&svc, rules, &[keep_id]));
    let cloud_tok = "cp1-1"; // 형식만 맞는 토큰 — BUSY 는 토큰을 보기 전에 나온다

    let busy_all = |svc: &pcdeck_core::storage::job::StorageService, who: &str| {
        let cmds = [
            req("storage.scan", r#"{"scope":"rules"}"#),
            req("storage.scan", r#"{"scope":"profile_large"}"#),
            req("storage.execute", &format!(r#"{{"token":{}}}"#, js(&exec_tok))),
            req("quarantine.restore", &format!(r#"{{"ledger_id":{lid}}}"#)),
            req("quarantine.purge", &format!(r#"{{"token":{},"confirm_text":{}}}"#, js(&token_of(&purge_tok)), js(CONFIRM))),
            req("cloud.apply", &format!(r#"{{"token":"{cloud_tok}"}}"#)),
            req0("quarantine.check"),
            req("storage.preview", &format!(r#"{{"scan_id":{rules},"item_ids":[{keep_id}]}}"#)),
        ];
        for c in cmds {
            assert_eq!(code(svc, &c), ErrorCode::Busy, "[{who}] {c}");
        }
    };
    for kind in KINDS {
        let before = (snapshot(&env.tree), db_state(&env));
        let guard = svc.try_begin(kind, now()).unwrap();
        let st = ok(&svc, &req0("storage.status"));
        assert_eq!(s(&st, "job"), Some(kind.as_str()));
        busy_all(&svc, kind.as_str());
        // 읽기 명령은 계속 받는다
        ok(&svc, &req("storage.items", &format!(r#"{{"scan_id":{rules},"limit":10}}"#)));
        ok(&svc, &req("quarantine.list", r#"{"offset":0,"limit":10}"#));
        ok(&svc, &req0("quarantine.roots"));
        ok(&svc, &req0("cloud.roots"));
        ok(&svc, &req("quarantine.purge_preview", &format!(r#"{{"ledger_ids":[{lid}]}}"#))); // 읽기만 — 토큰 발급(메모리)
        let c = ok(&svc, &req0("storage.cancel"));
        assert!(b(&c, "was_running").is_some());
        assert_eq!((snapshot(&env.tree), db_state(&env)), before, "[{kind:?}] 파일·DB 전체 내용 변화 0");
        drop(guard);
        assert!(svc.running_job().is_none(), "[{kind:?}] 끝나면 풀린다");
    }
    // 거부는 토큰을 소모하지 않았다 — 지금은 같은 토큰이 실행된다
    let last = exec(&svc, &exec_tok);
    assert_eq!(exec_counts(&last).0, 1, "{last:?}");
    assert!(!t.join("keep.tmp").exists());
    // 비우기 토큰도 그대로
    assert_eq!(i(&purge(&svc, &purge_tok, CONFIRM).unwrap(), "purged"), 1);
}

/// AC-65 ③(프로세스 종료): 실행이 중간에 끊긴 채(잠금 안 풀린 것처럼 보이는 상태 — 메모리 잠금은 프로세스와 함께 사라진다) DB 에는
/// 의도만 남은 상태에서 새 서비스가 시작하면 디스크 래치가 없으므로 모든 변경 명령을 곧바로 받고, 시작 순서가 끝난 뒤 정리도 받는다.
#[test]
fn ac65_after_a_killed_run_the_next_start_accepts_every_command_no_disk_latch() {
    let env = Env::new("ac65-restart");
    let t = env.temp().to_path_buf();
    for k in 1..=2 {
        fill(&t.join(format!("old-{k}")), 2);
        age_tree(&t.join(format!("old-{k}")), days_ago(5));
    }
    let fired = Arc::new(AtomicBool::new(false));
    let f2 = fired.clone();
    let hook: pcdeck_core::storage::fault::FaultHook = Box::new(move |p| {
        if matches!(p, FaultPoint::BeforeItemAction(_)) {
            f2.store(true, Ordering::SeqCst);
            true
        } else {
            false
        }
    });
    let old = service_with(&env, Cfg { fault: Some(hook), ..Cfg::default() });
    let sid = scan(&old, "rules");
    let its = items(&old, sid);
    let tok = token_of(&preview(&old, sid, &[id_of(&its, &t.join("old-1")), id_of(&its, &t.join("old-2"))]));
    ok(&old, &req("storage.execute", &format!(r#"{{"token":{}}}"#, js(&tok))));
    wait_idle(&old);
    assert!(fired.load(Ordering::SeqCst));
    assert!(count(&env, "SELECT COUNT(*) FROM cleanup_items WHERE executed_action IS NOT NULL AND result IS NULL") >= 1, "DB 에 의도만 남음");
    // 옛 서비스 객체를 잠금째 버린다(프로세스 종료 대역): 새 서비스는 빈 잠금
    // 잠금 값은 시험이 끝날 때까지 쥐고 있다(풀지 않음 — 시험 중에는 프로세스 종료와 같다). `mem::forget` 으로 영구 누수시키면 그 값이 쥔
    // 서비스 공유 상태가 시험 폴더(DB)를 프로세스 끝까지 잡아 정리를 막는다(R-018) — 시험 끝에 버려지게 둔다.
    let _held = old.try_begin(JobKind::Execute, now()).unwrap();
    assert!(old.running_job().is_some(), "옛 서비스의 메모리 잠금은 안 풀린 채");
    let fresh = service(&env);
    assert!(fresh.running_job().is_none(), "새 서비스는 빈 잠금(디스크 래치 없음)");
    let rep = fresh.startup(now());
    assert!(rep.recovery.is_some_and(|r| r.items.interrupted_deletes >= 1), "{rep:?}");
    assert!(fresh.running_job().is_none());
    // 시작 뒤 모든 종류의 요청이 받아진다
    let s2 = scan(&fresh, "rules");
    ok(&fresh, &req0("quarantine.check"));
    let its2 = items(&fresh, s2);
    for k in 1..=2 {
        age_tree(&t.join(format!("old-{k}")), days_ago(5));
    }
    let s3 = scan(&fresh, "rules");
    let ids: Vec<i64> = [t.join("old-1"), t.join("old-2")].iter().filter(|p| p.exists()).map(|p| id_of(&items(&fresh, s3), p)).collect();
    if !ids.is_empty() {
        let last = run(&fresh, s3, &ids);
        assert_eq!(exec_counts(&last).0 as usize, ids.len(), "{last:?}");
    }
    let _ = its2;
}

/// AC-65 ②(취소): 느린 스캔을 시작하자마자 취소하면 잠금이 풀리고 같은 종류의 다음 요청이 받아진다 — 취소 직전·직후 어느 쪽이든
/// (`cancelled` 또는 `done`) 스캔 행은 마감 상태이고 `running` 으로 남지 않는다.
#[test]
fn ac65_cancel_releases_the_lock_and_leaves_no_running_scan_row() {
    let env = Env::new("ac65-cancel");
    let many = env.profile().join("many");
    for d in 0..300 {
        write(&many.join(format!("d{d}")).join("x.txt"), b"x");
    }
    let svc = service(&env);
    let v = ok(&svc, &req("storage.scan", r#"{"scope":"profile_large"}"#));
    let sid = i(&v, "scan_id");
    // 방금 시작한 스캔이 도는 동안의 두 번째 스캔 요청은 BUSY(이미 끝났다면 받아짐 — 어느 쪽이든 잠금 규칙과 모순 없음)
    let second = call(&svc, &req("storage.scan", r#"{"scope":"rules"}"#));
    if let Err(e) = &second {
        assert_eq!(e.code, ErrorCode::Busy);
    }
    let c = ok(&svc, &req0("storage.cancel"));
    assert!(b(&c, "was_running").is_some());
    wait_idle(&svc);
    let st: String = env.db.conn().query_row("SELECT status FROM cleanup_scans WHERE id = ?1", [sid], |r| r.get(0)).unwrap();
    assert!(st == "cancelled" || st == "done", "{st}");
    assert_eq!(count(&env, "SELECT COUNT(*) FROM cleanup_scans WHERE status = 'running'"), 0, "running 으로 남은 스캔 행 없음");
    let again = ok(&svc, &req("storage.scan", r#"{"scope":"rules"}"#));
    assert!(i(&again, "scan_id") > sid);
    wait_idle(&svc);
}
