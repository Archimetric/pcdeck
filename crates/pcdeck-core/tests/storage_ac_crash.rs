//! R3-T7a — 저장공간 수락 시험(3): **중단 반증** — MASTERPLAN-R3 D-8 상태 머신 표의 모든 경계 + 직접 삭제·복원·비우기·클라우드
//! 적용 경계에서 시험 훅이 엔진을 그 자리에서 멈추고(그 뒤 기록 0 — 프로세스가 죽은 것과 같은 DB·파일), **새 서비스(재시작)**가
//! 시작 순서(`StorageService::startup` — 원장 복구 → 점검 → 클라우드 보충)를 타고 나면 "반쯤 상태 0" 인지 본다.
//!
//! `storage_crash.rs`(엔진 수준)와 다른 점: ① 진입점이 IF-09(`storage.execute`·`quarantine.restore`·`quarantine.purge`·
//! `cloud.apply`) ② 실행 안의 격리 경계 전부(기존은 `AfterVerified` 하나) ③ 항목이 여러 개일 때 중간에서 끊김(앞 항목 `ok` 유지,
//! 뒤 항목 손대지 않음) ④ 복원·비우기의 여러 경계를 재시작 뒤 끝까지 이어 가기(막다른 길 없음) ⑤ 클라우드 적용 중단.
//! **실제 프로세스 재시작은 이번 범위 밖(T7b)** — "재시작" 은 같은 데이터 폴더·DB 로 새 `StorageService` 를 만들어 `startup` 을 부르는 것.
//!
//! 기존 `storage_crash.rs` 와의 경계 대조는 `tests/r3/T7A-COVERAGE.md` 의 "중단 경계 대조표" 참고.

#[path = "storage_ac_support.rs"]
mod ac;

use ac::*;
use pcdeck_core::cloud::fs::{ClientProbe, CloudFs, WinCloudFs};
use pcdeck_core::cloud::online_only::SETTABLE_MASK;
use pcdeck_core::storage::fault::{FaultHook, FaultPoint as F};
use pcdeck_core::storage::fsops::read::{HandleInfo, Visit, WalkEvent, WalkSummary};
use pcdeck_core::storage::fsops::{ATTR_PINNED, ATTR_UNPINNED, FsError};
use pcdeck_core::storage::job::StorageService;
use pcdeck_core::storage::quarantine::ledger::{LedgerRow, note};
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};

type Pred = fn(F) -> bool;

/// `pred` 에 해당하는 경계를 `n` 번째로 만났을 때 멈추는 훅.
fn nth_hook(pred: Pred, n: usize, fired: Arc<AtomicBool>) -> FaultHook {
    let c = AtomicUsize::new(0);
    Box::new(move |p| {
        if pred(p) && c.fetch_add(1, Ordering::SeqCst) + 1 == n {
            fired.store(true, Ordering::SeqCst);
            true
        } else {
            false
        }
    })
}

fn build_dir(env: &Env, proj: &str, kind: &str, files: usize) -> PathBuf {
    let p = env.profile().join(proj);
    write(&p.join("package.json"), b"{}");
    let d = p.join(kind);
    fill(&d.join("하위"), files);
    write(&d.join("루트 파일.txt"), "한글 내용".repeat(30).as_bytes());
    age_tree(&p, days_ago(40));
    d
}

/// 원본 하나의 처음 모습.
struct Orig {
    path: PathBuf,
    files: BTreeMap<String, String>,
    hash: String,
}

fn orig(p: &Path) -> Orig {
    Orig { path: p.to_path_buf(), files: file_set(p), hash: dir_hash(p) }
}

fn same_path(a: &str, b: &Path) -> bool {
    a.to_lowercase() == b.to_str().unwrap().to_lowercase()
}

fn all_ledger(env: &Env) -> Vec<LedgerRow> {
    let mut st = env.db.conn().prepare("SELECT id FROM quarantine_ledger ORDER BY id").unwrap();
    let ids: Vec<i64> = st.query_map([], |r| r.get(0)).unwrap().map(Result::unwrap).collect();
    ids.into_iter().map(|id| ledger_row(env, id)).collect()
}

fn dir_hash_if(p: &Path) -> Option<String> {
    p.exists().then(|| dir_hash(p))
}

/// "반쯤 상태 0": 재시작 복구가 끝난 뒤의 불변식. `ctx` = 어느 경계인지(실패 메시지용).
fn assert_no_half_state(env: &Env, origs: &[Orig], ctx: &str) {
    // (1) 의도만 있고 결과가 없는 실행 항목이 없다
    assert_eq!(count(env, "SELECT COUNT(*) FROM cleanup_items WHERE executed_action IS NOT NULL AND result IS NULL"), 0, "[{ctx}] 결과 없는 의도");
    let rows = all_ledger(env);
    for r in &rows {
        let st = r.state.map(|s| s.as_str()).unwrap_or("?");
        // (2) 진행 중 상태가 남지 않는다
        assert_ne!(st, "moving", "[{ctx}] moving 이 남음: {r:?}");
        assert!(r.note.as_deref() != Some(note::RESTORING) && r.note.as_deref() != Some(note::PURGING), "[{ctx}] 진행 중 메모가 남음: {r:?}");
        if st == "verified" {
            assert!(
                matches!(r.note.as_deref(), Some(note::SOURCE_REMOVE_PARTIAL | note::SOURCE_CHANGED)),
                "[{ctx}] verified 는 원본 일부 남음 표시가 있어야 한다: {r:?}"
            );
        }
    }
    // (3) 원본의 모든 파일이 원위치·보관함·복원 위치 중 적어도 한 곳에 같은 해시로 있다 (4) 장부가 말하는 상태가 실제와 맞다
    for o in origs {
        let mut places: Vec<(String, BTreeMap<String, String>)> = vec![("원위치".into(), file_set(&o.path))];
        for r in rows.iter().filter(|r| same_path(&r.original_path, &o.path)) {
            let st = r.state.map(|s| s.as_str()).unwrap_or("?");
            let payload = r.payload_path();
            if payload.exists() {
                places.push((format!("보관함(행 {} {st})", r.id), file_set(&payload)));
            }
            if let Some(rp) = &r.restore_path {
                places.push((format!("복원 위치(행 {})", r.id), file_set(Path::new(rp))));
            }
            match st {
                "source_removed" => assert_eq!(dir_hash_if(&payload).as_deref(), Some(o.hash.as_str()), "[{ctx}] source_removed 인데 보관함 사본이 온전하지 않음: {r:?}"),
                "verified" => assert_eq!(dir_hash_if(&payload).as_deref(), Some(o.hash.as_str()), "[{ctx}] verified 인데 보관함 사본이 온전하지 않음: {r:?}"),
                "restored" => {
                    let target = r.restore_path.clone().unwrap_or_else(|| r.original_path.clone());
                    assert_eq!(dir_hash_if(Path::new(&target)).as_deref(), Some(o.hash.as_str()), "[{ctx}] restored 인데 복원본이 온전하지 않음: {r:?}");
                }
                // (같은 원본을 나중에 다시 격리했다면 — 다른 행이 이미 가져갔으므로 — 원본이 없는 것이 정상)
                "failed"
                    if matches!(r.note.as_deref(), Some(note::INTERRUPTED_BEFORE_MOVE | note::PARTIAL_COPY | note::COPY_FAILED | note::MOVE_FAILED | note::HASH_MISMATCH))
                        && !rows.iter().any(|x| {
                            x.id != r.id
                                && same_path(&x.original_path, &o.path)
                                && matches!(x.state.map(|s| s.as_str()), Some("source_removed" | "verified" | "restored"))
                        }) =>
                {
                    assert_eq!(dir_hash_if(&o.path).as_deref(), Some(o.hash.as_str()), "[{ctx}] failed(이동 실패) 인데 원본이 온전하지 않음: {r:?}");
                }
                _ => {}
            }
        }
        for (rel, h) in &o.files {
            assert!(places.iter().any(|(_, m)| m.get(rel) == Some(h)), "[{ctx}] 원본 파일 `{rel}` 이 어느 곳에도 온전히 없음 — 손실! {places:#?}");
        }
    }
}

/// 재시작 한 번(새 서비스 + 시작 순서)과 멱등성(한 번 더 하면 원장·항목·파일이 그대로).
fn restart(env: &Env, cfg: Cfg) -> (StorageService, pcdeck_core::storage::job::StartupReport) {
    let svc = service_with(env, cfg);
    let rep = svc.startup(now());
    assert!(rep.recovery_error.is_none(), "{rep:?}");
    (svc, rep)
}

fn assert_idempotent(env: &Env, ctx: &str) {
    let before = (dump(env, "quarantine_ledger"), dump(env, "cleanup_items"), snapshot(&env.tree));
    let again = service(env);
    let rep = again.startup(now() + 1_000);
    assert!(rep.recovery_error.is_none());
    assert_eq!((dump(env, "quarantine_ledger"), dump(env, "cleanup_items"), snapshot(&env.tree)), before, "[{ctx}] 두 번째 시작은 아무것도 바꾸지 않는다");
}

/// 불일치 메모가 붙은 행 수 = `quarantine.check` 의 `noted` = (있으면) 알림 — 사람에게 보인다.
fn assert_visible(env: &Env, svc: &StorageService, ctx: &str) {
    let noted = all_ledger(env).iter().filter(|r| r.note.as_deref().is_some_and(|n| note::MISMATCH_NOTES.contains(&n))).count() as i64;
    let chk = ok(svc, &req0("quarantine.check"));
    assert_eq!(i(&chk, "noted"), noted, "[{ctx}] {chk:?}");
    if noted > 0 {
        assert!(count(env, "SELECT COUNT(*) FROM alerts WHERE rule_key = 'ledger_mismatch' AND severity = 'warn'") >= 1, "[{ctx}] 불일치는 알림으로 보인다");
    }
}

// =====================================================================================================================
// 실행(storage.execute) 안의 격리 경계 — D-8 표 전부
// =====================================================================================================================

/// 격리 두 개(`A` 먼저, `B` 나중)를 한 번에 실행하다 A 의 경계에서 끊긴다. 재시작 뒤: A 는 원본 보존 또는 해시 확인된 격리본,
/// B 는 손대지 않음(`failed`+`interrupted`), 장부·파일·항목 결과가 서로 맞는다.
#[test]
fn ac14_crash_every_quarantine_boundary_inside_a_two_item_execute() {
    let table: Vec<(&str, Pred, bool)> = vec![
        ("ExecRecorded(의도 커밋 직후)", |p| matches!(p, F::ExecRecorded), false),
        ("BeforeItemAction(첫 항목)", |p| matches!(p, F::BeforeItemAction(_)), false),
        ("LedgerMovingCommitted/이름 바꾸기", |p| matches!(p, F::LedgerMovingCommitted(_)), false),
        ("AfterSidecar/이름 바꾸기", |p| matches!(p, F::AfterSidecar(_)), false),
        ("AfterRenameOs/이름 바꾸기", |p| matches!(p, F::AfterRenameOs(_)), false),
        ("LedgerMovingCommitted/복사", |p| matches!(p, F::LedgerMovingCommitted(_)), true),
        ("AfterSidecar/복사", |p| matches!(p, F::AfterSidecar(_)), true),
        ("DuringCopy(2번째 파일 뒤)", |p| matches!(p, F::DuringCopy(_, 2)), true),
        ("AfterHash(해시 확인 뒤, verified 기록 전)", |p| matches!(p, F::AfterHash(_)), true),
        ("AfterVerified(verified 직후)", |p| matches!(p, F::AfterVerified(_)), true),
        ("DuringSourceRemove(원본 제거 중)", |p| matches!(p, F::DuringSourceRemove(_, 2)), true),
        ("AfterSourceRemoveOs(제거 뒤, 기록 전)", |p| matches!(p, F::AfterSourceRemoveOs(_)), true),
    ];
    for (name, pred, force_copy) in table {
        let env = Env::new("crash-q-exec");
        let a = build_dir(&env, "projA", "node_modules", 4);
        let b = build_dir(&env, "projB", "dist", 3);
        let origs = [orig(&a), orig(&b)];
        let fired = Arc::new(AtomicBool::new(false));
        let svc = service_with(&env, Cfg { force_copy, fault: Some(nth_hook(pred, 1, fired.clone())), ..Cfg::default() });
        set_vault(&svc, &env);
        let sid = scan(&svc, "profile_large");
        let its = items(&svc, sid);
        let (ia, ib) = (id_of(&its, &a), id_of(&its, &b));
        let tok = token_of(&preview(&svc, sid, &[ia, ib]));
        ok(&svc, &req("storage.execute", &format!(r#"{{"token":{}}}"#, js(&tok))));
        wait_idle(&svc);
        assert!(fired.load(Ordering::SeqCst), "[{name}] 경계에 닿지 못했다");
        let st = ok(&svc, &req0("storage.status"));
        assert_eq!(s(st.get("last").unwrap(), "outcome"), Some("interrupted"), "[{name}] {st:?}");
        assert!(svc.running_job().is_none(), "[{name}] 중단 뒤 잠금 없음");

        let (svc2, rep) = restart(&env, Cfg::default());
        assert!(rep.recovery.is_some(), "[{name}] {rep:?}");
        assert_no_half_state(&env, &origs, name);
        assert_visible(&env, &svc2, name);
        // B 는 손대지 않았다
        let rb = row(&env, sid, &b);
        assert_eq!((rb.result.as_deref(), rb.detail.as_deref()), (Some("failed"), Some("interrupted")), "[{name}] {rb:?}");
        assert_eq!(dir_hash(&b), origs[1].hash, "[{name}] B 원본 불변");
        // A: 결과가 장부와 맞는다
        let ra = row(&env, sid, &a);
        match ra.result.as_deref() {
            Some("ok") => {
                let lr = ledger_row(&env, ra.ledger.expect("ok 인데 ledger_id 없음"));
                assert_eq!(lr.state.map(|x| x.as_str()), Some("source_removed"), "[{name}] ok ⇒ source_removed");
                assert!(!a.exists(), "[{name}] ok ⇒ 원본 없음");
            }
            Some("failed") => {
                assert_eq!(ra.detail.as_deref(), Some("interrupted"), "[{name}] {ra:?}");
                let intact = dir_hash_if(&a).as_deref() == Some(origs[0].hash.as_str());
                let verified_partial = all_ledger(&env).iter().any(|r| same_path(&r.original_path, &a) && r.state.map(|x| x.as_str()) == Some("verified"));
                assert!(intact || verified_partial, "[{name}] failed ⇒ 원본이 온전하거나 verified(원본 일부 남음) 표시: {ra:?}");
            }
            other => panic!("[{name}] A 결과가 이상함: {other:?}"),
        }
        assert_idempotent(&env, name);
        println!("[crash-q-exec] {name}: A={:?}/{:?} ledger={:?}", ra.result, ra.detail, all_ledger(&env).iter().map(|r| (r.state.map(|x| x.as_str()), r.note.clone())).collect::<Vec<_>>());
    }
}

/// 재시작 뒤에도 막다른 길이 없다: 원본이 온전히 남은 경계(이동 전·복사 중단)는 다시 스캔해 같은 항목을 격리하면 `ok`.
#[test]
fn ac14_crash_before_move_boundaries_leave_no_dead_end_the_same_item_can_be_run_again() {
    for (name, pred, force_copy) in [
        ("LedgerMovingCommitted", (|p| matches!(p, F::LedgerMovingCommitted(_))) as Pred, false),
        ("AfterSidecar/복사", |p| matches!(p, F::AfterSidecar(_)), true),
        ("DuringCopy", |p| matches!(p, F::DuringCopy(_, 2)), true),
    ] {
        let env = Env::new("crash-q-rerun");
        let a = build_dir(&env, "projA", "node_modules", 4);
        let o = orig(&a);
        let fired = Arc::new(AtomicBool::new(false));
        let svc = service_with(&env, Cfg { force_copy, fault: Some(nth_hook(pred, 1, fired.clone())), ..Cfg::default() });
        set_vault(&svc, &env);
        let sid = scan(&svc, "profile_large");
        let _ = run(&svc, sid, &[id_of(&items(&svc, sid), &a)]);
        assert!(fired.load(Ordering::SeqCst));
        let (svc2, _) = restart(&env, Cfg { force_copy, ..Cfg::default() });
        assert_eq!(dir_hash(&a), o.hash, "[{name}] 원본 보존");
        assert_no_half_state(&env, std::slice::from_ref(&o), name);
        // 다시: 스캔 → 실행
        let lid = quarantine_one(&svc2, &env, &a);
        assert!(!a.exists());
        assert_eq!(dir_hash(&ledger_row(&env, lid).payload_path()), o.hash, "[{name}] 두 번째 시도는 온전히 격리");
        assert_no_half_state(&env, std::slice::from_ref(&o), &format!("{name} 재실행"));
        // 이전 시도의 부분 사본(있다면)은 지우지 않고 "원장 불일치" 로 보인다
        assert_visible(&env, &svc2, name);
    }
}

// =====================================================================================================================
// 직접 삭제 경계
// =====================================================================================================================

/// 직접 삭제 세 항목 중 두 번째에서 끊긴다(`ExecRecorded`·`BeforeItemAction`·`DuringRegenerableRemove`·`AfterItemOs`).
/// 재시작 뒤: 앞 항목 `ok`(지워짐), 끊긴 항목·뒤 항목 `failed`+`interrupted`, 뒤 항목 파일은 전부 그대로, 끊긴 항목은 반쯤 지워졌어도
/// 결과에 그대로 표시(재생성물이라 허용 — 숨기지 않음). 의도만 있고 결과 없는 행 0.
#[test]
fn ac47_crash_every_direct_delete_boundary_inside_a_three_item_execute() {
    let table: Vec<(&str, Pred, usize)> = vec![
        ("ExecRecorded", |p| matches!(p, F::ExecRecorded), 1),
        ("BeforeItemAction(2번째)", |p| matches!(p, F::BeforeItemAction(_)), 2),
        ("DuringRegenerableRemove(2번째 항목 첫 파일 뒤)", |p| matches!(p, F::DuringRegenerableRemove(_, 1)), 2),
        ("AfterItemOs(2번째 항목 OS 호출 뒤, 기록 전)", |p| matches!(p, F::AfterItemOs(_)), 2),
    ];
    for (name, pred, nth) in table {
        let env = Env::new("crash-del");
        let t = env.temp().to_path_buf();
        let dirs: Vec<PathBuf> = (1..=3)
            .map(|k| {
                let d = t.join(format!("항목-{k}"));
                fill(&d.join("하위"), 3);
                fill(&d, 2);
                age_tree(&d, days_ago(5));
                d
            })
            .collect();
        let before: Vec<_> = dirs.iter().map(|d| snapshot(d)).collect();
        let fired = Arc::new(AtomicBool::new(false));
        let svc = service_with(&env, Cfg { fault: Some(nth_hook(pred, nth, fired.clone())), ..Cfg::default() });
        let sid = scan(&svc, "rules");
        let its = items(&svc, sid);
        let ids: Vec<i64> = dirs.iter().map(|d| id_of(&its, d)).collect();
        let tok = token_of(&preview(&svc, sid, &ids));
        ok(&svc, &req("storage.execute", &format!(r#"{{"token":{}}}"#, js(&tok))));
        wait_idle(&svc);
        assert!(fired.load(Ordering::SeqCst), "[{name}] 경계에 닿지 못했다");
        assert_eq!(s(ok(&svc, &req0("storage.status")).get("last").unwrap(), "outcome"), Some("interrupted"), "[{name}]");
        assert!(svc.running_job().is_none());
        // 끊긴 순간의 DB: 의도 기록은 있고(= 실행 시작), 결과는 아직 없는 행이 남아 있다(복구가 마감할 대상)
        assert!(count(&env, "SELECT COUNT(*) FROM cleanup_items WHERE executed_action IS NOT NULL AND result IS NULL") >= 1, "[{name}] 의도 먼저");

        let (svc2, rep) = restart(&env, Cfg::default());
        assert!(rep.recovery.is_some_and(|r| r.items.interrupted_deletes >= 1), "[{name}] {rep:?}");
        assert_no_half_state(&env, &[], name);
        let r: Vec<_> = dirs.iter().map(|d| row(&env, sid, d)).collect();
        let first_deleted = nth > 1 && !matches!(name, n if n.starts_with("ExecRecorded"));
        if first_deleted {
            assert_eq!(r[0].result.as_deref(), Some("ok"), "[{name}] 끊기기 전에 끝난 첫 항목은 ok 로 남는다");
            assert!(!dirs[0].exists());
        }
        let start = usize::from(first_deleted);
        for k in start..3 {
            assert_eq!((r[k].result.as_deref(), r[k].detail.as_deref()), (Some("failed"), Some("interrupted")), "[{name}] 항목 {} {:?}", k + 1, r[k]);
        }
        // 끊긴 항목(2번째)은 반쯤 지워졌어도 되지만, 시작도 못 한 3번째는 전부 그대로
        assert_eq!(snapshot(&dirs[2]), before[2], "[{name}] 3번째 항목 불변");
        if matches!(name, n if n.starts_with("ExecRecorded") || n.starts_with("BeforeItemAction")) {
            assert_eq!(snapshot(&dirs[1]), before[1], "[{name}] 동작 전에 끊겼으면 2번째도 불변");
        }
        // 요약 사건(`cleanup_event`)은 끝난 실행에만 — 중단된 실행은 쓰지 않았다
        assert_eq!(count(&env, "SELECT COUNT(*) FROM event_log WHERE kind = 'cleanup_event'"), 0, "[{name}]");
        assert_visible(&env, &svc2, name);
        assert_idempotent(&env, name);
        // 막다른 길 없음: 다시 스캔하면 남은 항목이 다시 제안되고 지워진다
        // (반쯤 지워진 폴더는 지운 순간 수정 시각이 새로워져 3일간 선택 불가 — K-49 ② 의 정상 동작. 3일이 지난 것으로 본다.)
        let sid2 = scan(&svc2, "rules");
        let its2 = items(&svc2, sid2);
        for d in dirs.iter().filter(|d| d.exists()) {
            if b(at(&its2, d), "selectable") == Some(false) {
                println!("[crash-del] {name}: 반쯤 지워진 `{}` 는 최근 수정 때문에 3일간 선택 불가(정상) — 3일 뒤로 보고 다시 스캔", d.file_name().unwrap().to_string_lossy());
                age_tree(d, days_ago(5));
            }
        }
        let sid3 = scan(&svc2, "rules");
        let its3 = items(&svc2, sid3);
        let again: Vec<i64> = dirs.iter().filter(|d| d.exists()).map(|d| id_of(&its3, d)).collect();
        if !again.is_empty() {
            let last = run(&svc2, sid3, &again);
            assert_eq!(exec_counts(&last).0 as usize, again.len(), "[{name}] 다시 실행 {last:?}");
        }
        assert!(dirs.iter().all(|d| !d.exists()), "[{name}] 결국 전부 정리됨");
    }
}

// =====================================================================================================================
// 복원 경계
// =====================================================================================================================

/// 복원 도중 끊긴다 — 원위치가 비었을 때/점유됐을 때, 이름 바꾸기/복사 방식. 재시작 뒤 모든 파일이 어딘가에 온전히 있고, 복원이
/// 끝난 것으로 보이거나 `source_removed` 로 되돌아가 있어 다시 [복원] 하면 끝까지 간다.
#[test]
fn ac14_crash_every_restore_boundary_then_restart_then_restore_again() {
    let table: Vec<(&str, Pred, bool)> = vec![
        ("RestoreIntentCommitted/이름 바꾸기", |p| matches!(p, F::RestoreIntentCommitted(_)), false),
        ("AfterRestoreOs/이름 바꾸기", |p| matches!(p, F::AfterRestoreOs(_)), false),
        ("RestoreIntentCommitted/복사", |p| matches!(p, F::RestoreIntentCommitted(_)), true),
        ("DuringRestoreCopy(2번째 파일 뒤)", |p| matches!(p, F::DuringRestoreCopy(_, 2)), true),
        ("AfterRestoreOs/복사", |p| matches!(p, F::AfterRestoreOs(_)), true),
        ("DuringRestoreCleanup(격리본 제거 중)", |p| matches!(p, F::DuringRestoreCleanup(_, 2)), true),
    ];
    for occupied in [false, true] {
        for (name, pred, force_copy) in &table {
            let ctx = format!("{name} / 원위치 {}", if occupied { "점유" } else { "빔" });
            let env = Env::new("crash-restore");
            let a = build_dir(&env, "projA", "node_modules", 4);
            let o = orig(&a);
            let plain = service_with(&env, Cfg { force_copy: *force_copy, ..Cfg::default() });
            set_vault(&plain, &env);
            let lid = quarantine_one(&plain, &env, &a);
            if occupied {
                fill(&a, 1);
            }
            let occupant_before = occupied.then(|| snapshot(&a));
            let fired = Arc::new(AtomicBool::new(false));
            let crashy = service_with(&env, Cfg { force_copy: *force_copy, fault: Some(nth_hook(*pred, 1, fired.clone())), ..Cfg::default() });
            let r = restore(&crashy, lid);
            assert!(r.is_err() && fired.load(Ordering::SeqCst), "[{ctx}] 경계에서 멈춰야 함: {r:?}");
            assert!(crashy.running_job().is_none(), "[{ctx}] 중단 뒤 잠금 없음");

            let (svc2, _) = restart(&env, Cfg { force_copy: *force_copy, ..Cfg::default() });
            assert_no_half_state(&env, std::slice::from_ref(&o), &ctx);
            assert_visible(&env, &svc2, &ctx);
            if let Some(before) = &occupant_before {
                assert_eq!(&snapshot(&a), before, "[{ctx}] 점유자는 덮어쓰이지 않았다");
            }
            // 끝까지 간다: 아직 복원 전이면 다시 [복원]
            let st = ledger_row(&env, lid).state.map(|x| x.as_str());
            if st == Some("source_removed") {
                let r = restore(&svc2, lid);
                assert!(r.is_ok(), "[{ctx}] 재시작 뒤 다시 복원 가능해야 함: {r:?} {:?}", ledger_row(&env, lid));
            }
            let fin = ledger_row(&env, lid);
            assert_eq!(fin.state.map(|x| x.as_str()), Some("restored"), "[{ctx}] {fin:?}");
            let target = fin.restore_path.clone().unwrap_or_else(|| fin.original_path.clone());
            assert_eq!(dir_hash(Path::new(&target)), o.hash, "[{ctx}] 복원본 해시 = 격리 전");
            if occupied {
                assert!(target.contains("(복원"), "[{ctx}] 점유면 새 이름: {target}");
            }
            assert_no_half_state(&env, std::slice::from_ref(&o), &format!("{ctx} 완료 뒤"));
        }
    }
}

// =====================================================================================================================
// 영구 비우기 경계
// =====================================================================================================================

/// 영구 비우기 도중 끊긴다(한 행·두 행). 재시작 뒤: 비우기를 시작하지 않은 행의 격리본은 온전, 끊긴 행은 `purged`(다 지워졌고
/// 기록만 빠짐) 또는 `purge_partial`(표시) — `purged` 인데 격리본이 남은 행은 없다. 다시 비우면(확인 문구) 끝까지 간다.
#[test]
fn ac15_crash_every_purge_boundary_then_restart_then_purge_again() {
    let table: Vec<(&str, Pred)> = vec![
        ("PurgeIntentCommitted", |p| matches!(p, F::PurgeIntentCommitted(_))),
        ("DuringPurge(2번째 파일 뒤)", |p| matches!(p, F::DuringPurge(_, 2))),
        ("AfterPurgeOs(OS 호출 뒤, purged 기록 전)", |p| matches!(p, F::AfterPurgeOs(_))),
    ];
    for (name, pred) in table {
        let env = Env::new("crash-purge");
        let a = build_dir(&env, "projA", "node_modules", 4);
        let b = build_dir(&env, "projB", "dist", 3);
        let oa = orig(&a);
        let ob = orig(&b);
        let plain = service(&env);
        set_vault(&plain, &env);
        let sid = scan(&plain, "profile_large");
        let its = items(&plain, sid);
        assert_eq!(exec_counts(&run(&plain, sid, &[id_of(&its, &a), id_of(&its, &b)])).0, 2);
        let (la, lb) = (row(&env, sid, &a).ledger.unwrap(), row(&env, sid, &b).ledger.unwrap());
        let (pa, pb) = (ledger_row(&env, la).payload_path(), ledger_row(&env, lb).payload_path());

        let fired = Arc::new(AtomicBool::new(false));
        let crashy = service_with(&env, Cfg { fault: Some(nth_hook(pred, 1, fired.clone())), ..Cfg::default() });
        let pv = purge_preview(&crashy, &[la, lb]);
        let r = purge(&crashy, &pv, CONFIRM);
        assert!(r.is_err() && fired.load(Ordering::SeqCst), "[{name}] {r:?}");
        assert!(crashy.running_job().is_none());

        let (svc2, _) = restart(&env, Cfg::default());
        for (lid, p) in [(la, &pa), (lb, &pb)] {
            let r = ledger_row(&env, lid);
            let st = r.state.map(|x| x.as_str());
            assert!(matches!(st, Some("purged" | "source_removed")), "[{name}] 행 {lid}: {r:?}");
            if st == Some("purged") {
                assert!(!p.exists(), "[{name}] purged 인데 격리본이 남음");
            } else {
                assert_eq!(r.note.as_deref(), Some(note::PURGE_PARTIAL), "[{name}] 끝나지 못한 행은 표시: {r:?}");
            }
        }
        // 비우기를 시작도 못 한 둘째 행: 격리본 온전(첫째에서 끊긴 경우)
        if !matches!(name, n if n.starts_with("AfterPurgeOs")) {
            assert_eq!(dir_hash_if(&pb).as_deref(), Some(ob.hash.as_str()), "[{name}] 시작 못 한 행의 격리본 온전");
        }
        let _ = (&oa, &svc2);
        assert_visible(&env, &svc2, name);
        // 다시 비우기 → 끝까지
        let pending: Vec<i64> = [la, lb].into_iter().filter(|l| ledger_row(&env, *l).state.map(|x| x.as_str()) != Some("purged")).collect();
        if !pending.is_empty() {
            let pv = purge_preview(&svc2, &pending);
            assert_eq!(i(&purge(&svc2, &pv, CONFIRM).unwrap(), "purged"), pending.len() as i64, "[{name}]");
        }
        for (lid, p) in [(la, &pa), (lb, &pb)] {
            assert_eq!(ledger_row(&env, lid).state.map(|x| x.as_str()), Some("purged"), "[{name}]");
            assert!(!p.exists());
        }
        assert_idempotent(&env, name);
    }
}

// =====================================================================================================================
// 클라우드 적용 경계 (주입 속성 계층 — 실제 OneDrive 는 AC-18/T-2 에서 개발자 환경)
// =====================================================================================================================

/// 진짜 파일을 읽되 속성은 쓰지 않고 메모리에만 기록하는 클라우드 계층 + 적용 중 k번째 쓰기에서 패닉(프로세스가 죽은 것과 같은
/// 상태로 `cloud.apply` 가 빠져나감). 동기화 앱이 나중에 공간을 비우는 것은 `freed` 로 흉내 낸다.
struct CrashyCloud {
    real: WinCloudFs,
    overlay: Mutex<BTreeMap<String, u32>>,
    writes: AtomicUsize,
    panic_at: AtomicUsize,
    freed: AtomicBool,
}

impl CrashyCloud {
    fn new() -> Arc<CrashyCloud> {
        Arc::new(CrashyCloud {
            real: WinCloudFs,
            overlay: Mutex::new(BTreeMap::new()),
            writes: AtomicUsize::new(0),
            panic_at: AtomicUsize::new(0),
            freed: AtomicBool::new(false),
        })
    }
}

fn ckey(p: &Path) -> String {
    p.to_string_lossy().to_uppercase()
}

impl CloudFs for CrashyCloud {
    fn walk(&self, root: &Path, visit: &mut dyn FnMut(WalkEvent<'_>) -> Visit) -> Result<WalkSummary, FsError> {
        self.real.walk(root, visit)
    }

    fn stat(&self, path: &Path) -> Result<HandleInfo, FsError> {
        let mut info = self.real.stat(path)?;
        if let Some(a) = self.overlay.lock().unwrap().get(&ckey(path)) {
            info.attributes = (info.attributes & !(SETTABLE_MASK | ATTR_UNPINNED | ATTR_PINNED)) | a;
            if self.freed.load(Ordering::SeqCst) && a & ATTR_UNPINNED != 0 {
                info.allocation_size = 0;
            }
        }
        Ok(info)
    }

    fn set_attributes(&self, path: &Path, attributes: u32) -> Result<(), FsError> {
        let n = self.writes.fetch_add(1, Ordering::SeqCst) + 1;
        if n == self.panic_at.load(Ordering::SeqCst) {
            panic!("시험: 적용 중 프로세스가 끝난 것과 같은 중단 ({n}번째 쓰기)");
        }
        self.overlay.lock().unwrap().insert(ckey(path), attributes);
        Ok(())
    }
}

struct Running;

impl ClientProbe for Running {
    fn is_running(&self, _exe: &str) -> Result<bool, i64> {
        Ok(true)
    }
}

const PERSONAL: &str = "OneDrive!S-1-5-21-1-2-3-1001!Personal";

fn cloud_env(name: &str) -> (Env, PathBuf, Vec<PathBuf>) {
    let env = Env::new(name);
    let root = env.profile().join("OneDrive");
    let files: Vec<PathBuf> = (0..4).map(|k| root.join(format!("사진 {k}.bin"))).collect();
    for f in &files {
        write(f, &vec![b'c'; 8192]);
    }
    age_tree(&root, days_ago(40));
    (env, root, files)
}

fn cloud_cfg(root: &Path, cloud: &Arc<CrashyCloud>) -> Cfg {
    Cfg { sync: vec![(PERSONAL.to_owned(), root.to_path_buf())], cloud_fs: Some(cloud.clone()), probe: Some(Arc::new(Running)), ..Cfg::default() }
}

/// 클라우드 적용 도중(3번째 쓰기 순간) 끊기고 새 서비스가 시작 순서를 탄 뒤의 모습. 반환 = (환경, 계층, 재측정 값, 행 결과).
fn cloud_apply_crash_then_restart(name: &str) -> (Env, Arc<CrashyCloud>, i64, String) {
    let (env, root, files) = cloud_env(name);
    let cloud = CrashyCloud::new();
    cloud.panic_at.store(3, Ordering::SeqCst);
    let svc = service_with(&env, cloud_cfg(&root, &cloud));
    let roots = ok(&svc, &req0("cloud.roots"));
    let rid = i(&roots.get("roots").and_then(pcdeck_core::json::Value::as_array).unwrap()[0], "id");
    let pv = ok(&svc, &req("cloud.preview", &format!(r#"{{"root_id":{rid},"path":{}}}"#, jp(&root))));
    assert_eq!(i(&pv, "files_matched"), 4);
    let token = token_of(&pv);
    let r = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| call(&svc, &req("cloud.apply", &format!(r#"{{"token":{}}}"#, js(&token))))));
    assert!(r.is_err(), "3번째 쓰기에서 중단");
    assert!(svc.running_job().is_none(), "패닉 뒤에도 잠금 없음(AC-65 ③ 변형)");
    let (n, result, due): (i64, String, Option<i64>) = env
        .db
        .conn()
        .query_row("SELECT COUNT(*), MAX(result), MAX(verify_due_at_ms) FROM cloud_actions", [], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)))
        .unwrap();
    assert_eq!((n, result.as_str()), (1, "requested"), "기록 먼저");
    assert!(due.is_some(), "재측정 예약이 행에 이미 있다");
    assert_eq!(count(&env, "SELECT COUNT(*) FROM event_log WHERE kind = 'cloud_event'"), 0, "끝나지 못한 적용은 성공 사건을 쓰지 않았다");
    for f in &files {
        assert_eq!(std::fs::metadata(f).unwrap().len(), 8192, "파일 내용은 건드리지 않는다(속성뿐)");
    }
    // 재시작: 동기화 앱이 UNPINNED 로 표시된 파일의 공간을 비웠다 → 다음 시작이 잰다
    cloud.panic_at.store(0, Ordering::SeqCst);
    cloud.freed.store(true, Ordering::SeqCst);
    assert_eq!(cloud.overlay.lock().unwrap().len(), 2, "두 파일만 표시됨");
    let svc2 = service_with(&env, cloud_cfg(&root, &cloud));
    let rep = svc2.startup(now() + 6 * 60_000);
    assert!(rep.recovery_error.is_none() && rep.cloud_error.is_none(), "{rep:?}");
    assert_eq!(rep.cloud_verified, 1, "{rep:?}");
    let (verified_at, freed, res): (Option<i64>, Option<i64>, String) = env
        .db
        .conn()
        .query_row("SELECT verified_at_ms, verified_freed_bytes, result FROM cloud_actions", [], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)))
        .unwrap();
    assert!(verified_at.is_some() && res != "requested", "열린 채로 남지 않는다: {res}");
    // 멱등: `cloud.verify` 를 다시 불러도 같은 값
    let aid: i64 = env.db.conn().query_row("SELECT id FROM cloud_actions", [], |r| r.get(0)).unwrap();
    let v1 = ok(&svc2, &req("cloud.verify", &format!(r#"{{"action_id":{aid}}}"#)));
    let v2 = ok(&svc2, &req("cloud.verify", &format!(r#"{{"action_id":{aid}}}"#)));
    assert_eq!((i(&v1, "verified_freed_bytes"), s(&v1, "result")), (i(&v2, "verified_freed_bytes"), s(&v2, "result")));
    (env, cloud, freed.unwrap_or(-1), res)
}

/// 클라우드 적용 도중(3번째 파일을 쓰는 순간) 끊긴다: 기록을 먼저 했으므로 `cloud_actions` 행이 `requested` + 재측정 예약으로 남고,
/// 다음 시작이 그 행을 닫는다(영영 열린 행 없음). 잠금은 풀린다(패닉 포함). 파일 내용은 그대로(속성뿐).
#[test]
fn ac18_crash_in_the_middle_of_cloud_apply_leaves_a_row_the_next_start_closes() {
    let (_env, _cloud, freed, res) = cloud_apply_crash_then_restart("crash-cloud-apply");
    println!("[crash-cloud-apply] 재측정 결과: result={res} verified_freed_bytes={freed} (실제로는 2 파일 × 8192 B 가 UNPINNED)");
}

/// 결함 재현 3 — 적용 도중 끊긴 행은 `bytes_before` 가 NULL(마감 때 쓰는 값)이라 다음 시작의 재측정이 "적용 전 크기" 를 모른다:
/// `freed = 0 - 지금` = 0 → `no_effect`("효과 없음") 로 닫는다. 실제로는 표시한 두 파일의 공간이 비워졌는데도. 데이터 손실은 없지만
/// 화면이 거짓 "효과 없음"(F-03.14 "0 이면 효과 없음 표시")을 말한다. 고칠 곳: `insert_requested` 가 적용 전 크기를 먼저 재서 쓰거나,
/// 마감 없이 닫힌 행의 재측정을 `no_effect` 가 아니라 `failed`/"알 수 없음" 으로.
#[test]
fn ac18_defect_cloud_row_cut_mid_apply_is_closed_with_a_false_no_effect() {
    let (_env, _cloud, freed, res) = cloud_apply_crash_then_restart("defect-cloud-apply");
    assert!(freed > 0 && res != "no_effect", "표시한 두 파일(16384 B)이 비워졌는데 결과가 {res} / {freed}");
}


/// 실행(`storage.execute`) 안의 온라인 전용 항목: 적용이 끝난 직후·기록 전(`AfterItemOs`)에 끊기면 항목은 `failed`+`interrupted` 이고
/// `cloud_actions` 는 이미 `requested` + 예약 — 다음 시작이 재서 채운다.
#[test]
fn ac18_crash_after_cloud_item_os_call_inside_execute() {
    let (env, root, _files) = cloud_env("crash-cloud-exec");
    let cloud = CrashyCloud::new();
    let fired = Arc::new(AtomicBool::new(false));
    let mut cfg = cloud_cfg(&root, &cloud);
    cfg.fault = Some(nth_hook(|p| matches!(p, F::AfterItemOs(_)), 1, fired.clone()));
    let svc = service_with(&env, cfg);
    let sid = scan(&svc, "rules");
    let its = items(&svc, sid);
    let it = at(&its, &root);
    assert_eq!((s(it, "category"), s(it, "proposed_action"), b(it, "recommended")), (Some("cloud_local_copy"), Some("online_only"), Some(true)), "verified 루트 = 추천");
    let tok = token_of(&preview(&svc, sid, &[i(it, "id")]));
    ok(&svc, &req("storage.execute", &format!(r#"{{"token":{}}}"#, js(&tok))));
    wait_idle(&svc);
    assert!(fired.load(Ordering::SeqCst));
    assert_eq!(s(ok(&svc, &req0("storage.status")).get("last").unwrap(), "outcome"), Some("interrupted"));
    let mid = row(&env, sid, &root);
    assert_eq!((mid.executed.as_deref(), mid.result.as_deref()), (Some("online_only"), None), "의도 먼저");
    cloud.freed.store(true, Ordering::SeqCst);
    let svc2 = service_with(&env, cloud_cfg(&root, &cloud));
    let rep = svc2.startup(now() + 6 * 60_000);
    assert!(rep.recovery.is_some_and(|r| r.items.online_only_interrupted == 1), "{rep:?}");
    assert_eq!(rep.cloud_verified, 1, "{rep:?}");
    let after = row(&env, sid, &root);
    assert_eq!((after.result.as_deref(), after.detail.as_deref()), (Some("failed"), Some("interrupted")));
    let freed: i64 = env.db.conn().query_row("SELECT verified_freed_bytes FROM cloud_actions", [], |r| r.get(0)).unwrap();
    assert_eq!(freed, 4 * 8192, "적용이 끝난 뒤 끊겼으므로 전부 재어진다");
    assert_no_half_state(&env, &[], "cloud exec");
}

// =====================================================================================================================
// D-8 표의 "판정 불가" 줄 — 어떤 중단 훅으로도 만들 수 없는 모양을 DB 상태 편집으로 재현(파일은 지우지 않는다)
// =====================================================================================================================

/// D-8 표: `moving` + (원본 없음·격리본 있음·방식 = 복사) / `moving` + 둘 다 없음 / `verified` + 원본이 다른 내용으로 다시 생김 —
/// 재시작 복구는 자동으로 고치거나 지우지 않고 `unresolved`(원장 불일치로 보임) 또는 `source_remove_partial` 메모만 단다. 파일은 그대로.
#[test]
fn ac14_d8_undecidable_rows_are_shown_as_ledger_mismatch_and_never_auto_fixed() {
    let env = Env::new("crash-d8-undecidable");
    let svc = service_with(&env, Cfg { force_copy: true, ..Cfg::default() });
    set_vault(&svc, &env);
    let a = build_dir(&env, "projA", "node_modules", 3);
    let dir_b = build_dir(&env, "projB", "dist", 2);
    let c = build_dir(&env, "projC", "dist", 2);
    let sid = scan(&svc, "profile_large");
    let its = items(&svc, sid);
    assert_eq!(exec_counts(&run(&svc, sid, &[id_of(&its, &a), id_of(&its, &dir_b), id_of(&its, &c)])).0, 3);
    let (la, lb, lc) = (row(&env, sid, &a).ledger.unwrap(), row(&env, sid, &dir_b).ledger.unwrap(), row(&env, sid, &c).ledger.unwrap());
    let hash_c = ledger_row(&env, lc).content_hash.clone().unwrap();
    // lb: 격리본을 제품의 영구 비우기가 진짜로 지운 뒤(둘 다 없음) 장부를 이동 중으로 되돌린다
    let pv = purge_preview(&svc, &[lb]);
    assert_eq!(i(&purge(&svc, &pv, CONFIRM).unwrap(), "purged"), 1);
    env.db.conn().execute("UPDATE quarantine_ledger SET state = 'moving', purged_at_ms = NULL, note = NULL WHERE id = ?1", [lb]).unwrap();
    // la: 원본 없음 + 격리본 있음 + 방식 = 복사 → 누가 원본을 지웠는지 알 수 없다
    env.db.conn().execute("UPDATE quarantine_ledger SET state = 'moving' WHERE id = ?1", [la]).unwrap();
    // lc: verified 인데 원본 자리에 다른 내용이 다시 생겼다 → 지우지 않는다
    env.db.conn().execute("UPDATE quarantine_ledger SET state = 'verified' WHERE id = ?1", [lc]).unwrap();
    write(&c.join("새로 생긴 파일.txt"), b"a different content appeared at the original path");
    let before_files = snapshot(&env.tree);
    let (svc2, rep) = restart(&env, Cfg::default());
    let r = rep.recovery.expect("복구 실행");
    assert_eq!(r.ledger.unresolved, 2, "{r:?}");
    assert_eq!(r.ledger.left_verified, 1, "{r:?}");
    assert_eq!(snapshot(&env.tree), before_files, "복구는 파일을 건드리지 않았다(지움·복사 0)");
    let (ra, rb, rc) = (ledger_row(&env, la), ledger_row(&env, lb), ledger_row(&env, lc));
    assert_eq!((ra.state.map(|x| x.as_str()), ra.note.as_deref()), (Some("moving"), Some(note::UNRESOLVED)));
    assert_eq!((rb.state.map(|x| x.as_str()), rb.note.as_deref()), (Some("moving"), Some(note::UNRESOLVED)));
    assert_eq!((rc.state.map(|x| x.as_str()), rc.note.as_deref()), (Some("verified"), Some(note::SOURCE_REMOVE_PARTIAL)), "원본 일부 남음 표시 — [남은 원본 다시 정리]·[복원] 두 길");
    assert_eq!(rc.content_hash.as_deref(), Some(hash_c.as_str()));
    // 사람에게 보인다: 판정 불가 둘은 원장 불일치(알림), 목록에는 복원 불가(자동 수정 없음)
    let chk = ok(&svc2, &req0("quarantine.check"));
    assert_eq!(i(&chk, "noted"), 2, "{chk:?}");
    assert!(count(&env, "SELECT COUNT(*) FROM alerts WHERE rule_key = 'ledger_mismatch' AND severity = 'warn'") >= 1);
    for lid in [la, lb] {
        assert_eq!(b(&lrow_of(&svc2, lid), "restorable"), Some(false), "판정 불가 행은 복원 버튼 비활성");
    }
    assert_idempotent(&env, "D-8 판정 불가");
}

fn lrow_of(svc: &StorageService, lid: i64) -> pcdeck_core::json::Value {
    ledger_rows(svc).into_iter().find(|r| i(r, "ledger_id") == lid).unwrap()
}
