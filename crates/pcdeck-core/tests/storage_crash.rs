//! R3-T3 — 중단 반증(§8.4 "격리 이동 중단" + 직접 삭제·복원·비우기 경계, MASTERPLAN-R3 D-8 상태 머신 표). 각 경계에서
//! 시험 훅이 엔진을 그 자리에서 멈추고(그 뒤 기록 0 — 프로세스가 죽은 것과 같은 DB·파일), 같은 DB 로 재시작 복구
//! (`exec::recover::recover_all`)를 탄 뒤 "반쯤 상태 0" 을 본다: 원본이 그대로이거나, 해시로 확인된 격리본이 있거나, 판정 불가는
//! "원장 불일치" 메모 — 장부 없는 삭제·원본 손실 0. 실제 프로세스 재시작은 T7(IF-09 진입점) 몫.

#[path = "storage_exec_support.rs"]
mod xs;

use pcdeck_core::storage::exec::recover::recover_all;
use pcdeck_core::storage::exec::{ExecError, execute_token};
use pcdeck_core::storage::fault::FaultPoint;
use pcdeck_core::storage::fsops::remove::PURGE_CONFIRM_TEXT;
use pcdeck_core::storage::pathguard::normalize;
use pcdeck_core::storage::preview;
use pcdeck_core::storage::quarantine::ledger::note;
use pcdeck_core::storage::quarantine::r#move::{MoveRequest, quarantine_item};
use pcdeck_core::storage::quarantine::{QuarantineError, QuarantineOptions, purge, restore};
use pcdeck_core::storage::types::LedgerState;
use std::path::{Path, PathBuf};
use xs::support::{Env, age_tree, days_ago, now, write};
use xs::*;

struct Case {
    env: Env,
    v: pcdeck_core::storage::quarantine::vault::Vault,
    src: PathBuf,
    hash: String,
}

/// 폴더 하나(파일 4개)를 원본으로.
fn case(name: &str) -> Case {
    let env = Env::new(name);
    let v = vault(&env);
    let src = env.profile().join("격리할 폴더");
    fill(&src, 4);
    let hash = dir_hash(&src);
    Case { env, v, src, hash }
}

/// 원장 id 1 의 이 경계에서 멈춘 격리.
fn interrupted_move(c: &Case, p: FaultPoint, force_copy: bool) {
    let hook = stop_at(p);
    let n = normalize(&c.src).unwrap();
    let r = quarantine_item(c.env.db.conn(), &c.v, MoveRequest { item_id: None, source: &n, size_bytes: 1 }, &opts(Some(&hook), force_copy), now());
    assert!(matches!(r, Err(QuarantineError::Interrupted)), "{p:?}: {r:?}");
}

fn recover(c: &Case) {
    recover_all(c.env.db.conn(), &QuarantineOptions::default(), now()).unwrap();
}

fn payload(c: &Case) -> PathBuf {
    ledger_row(&c.env, 1).payload_path()
}

fn st(c: &Case) -> (Option<LedgerState>, Option<String>) {
    let r = ledger_row(&c.env, 1);
    (r.state, r.note)
}

/// 원본이 처음 그대로.
fn original_intact(c: &Case) {
    assert_eq!(dir_hash(&c.src), c.hash, "원본 보존");
}

/// 격리본이 원본과 같은 해시로 보관함에 있고 원본은 없다.
fn safely_in_vault(c: &Case) {
    assert!(!exists(&c.src));
    assert_eq!(dir_hash(&payload(c)), c.hash);
    assert_eq!(ledger_row(&c.env, 1).content_hash.as_deref(), Some(c.hash.as_str()));
}

#[test]
fn moving_committed_or_sidecar_then_crash_keeps_original() {
    for (i, p) in [FaultPoint::LedgerMovingCommitted(1), FaultPoint::AfterSidecar(1)].into_iter().enumerate() {
        for force_copy in [false, true] {
            let c = case(&format!("crash-before-{i}-{force_copy}"));
            interrupted_move(&c, p, force_copy);
            recover(&c);
            assert_eq!(st(&c), (Some(LedgerState::Failed), Some(note::INTERRUPTED_BEFORE_MOVE.into())), "{p:?}");
            original_intact(&c);
        }
    }
}

#[test]
fn same_volume_rename_done_then_crash_finishes_to_source_removed() {
    let c = case("crash-after-rename");
    interrupted_move(&c, FaultPoint::AfterRenameOs(1), false);
    assert_eq!(st(&c).0, Some(LedgerState::Moving));
    recover(&c);
    assert_eq!(st(&c), (Some(LedgerState::SourceRemoved), None));
    safely_in_vault(&c);
}

#[test]
fn copy_interrupted_leaves_partial_copy_and_original() {
    for p in [FaultPoint::DuringCopy(1, 2), FaultPoint::AfterHash(1)] {
        let c = case(&format!("crash-copy-{p:?}").replace(['(', ')', ',', ' '], "_"));
        interrupted_move(&c, p, true);
        recover(&c);
        assert_eq!(st(&c), (Some(LedgerState::Failed), Some(note::PARTIAL_COPY.into())), "{p:?}");
        original_intact(&c);
        assert!(exists(&payload(&c)), "부분 사본은 지우지 않는다");
        // 불일치 상세에 보이고, 사용자가 비우기(확인 문구)로 정리할 수 있다
        let rep = pcdeck_core::storage::quarantine::check::check(c.env.db.conn(), Some(&c.v), Default::default(), now()).unwrap();
        assert_eq!(rep.noted, 1);
        let mut book = purge::new_book();
        let pv = purge::purge_preview(c.env.db.conn(), &mut book, &[1], now()).unwrap();
        purge::purge(c.env.db.conn(), &mut book, &pv.token, PURGE_CONFIRM_TEXT, &c.env.roots(), &QuarantineOptions::default(), now()).unwrap();
        assert!(!exists(&payload(&c)));
        assert_eq!(st(&c), (Some(LedgerState::Failed), Some(note::PARTIAL_COPY_PURGED.into())));
        original_intact(&c);
    }
}

#[test]
fn verified_then_crash_resumes_source_removal() {
    for p in [FaultPoint::AfterVerified(1), FaultPoint::AfterSourceRemoveOs(1)] {
        let c = case(&format!("crash-verified-{}", matches!(p, FaultPoint::AfterVerified(_))));
        interrupted_move(&c, p, true);
        recover(&c);
        assert_eq!(st(&c), (Some(LedgerState::SourceRemoved), None), "{p:?}");
        safely_in_vault(&c);
    }
}

#[test]
fn source_removal_partial_stays_verified_with_exit() {
    let c = case("crash-source-partial");
    interrupted_move(&c, FaultPoint::DuringSourceRemove(1, 2), true);
    recover(&c);
    assert_eq!(st(&c), (Some(LedgerState::Verified), Some(note::SOURCE_REMOVE_PARTIAL.into())));
    assert_eq!(dir_hash(&payload(&c)), c.hash, "격리본 온전");
    assert!(exists(&c.src), "원본 일부 남음(지우지 않고 표시)");
    // 나가는 길 1: [남은 원본 다시 정리]
    let rep = pcdeck_core::storage::quarantine::r#move::retry_source_removal(c.env.db.conn(), 1, &QuarantineOptions::default()).unwrap();
    assert_eq!(rep.state, LedgerState::SourceRemoved);
    assert_eq!(rep.kept, 0);
}

#[test]
fn restore_boundaries_never_lose_data() {
    // (경계, 복사 방식) → 복구 뒤 기대 상태
    let cases = [
        (FaultPoint::RestoreIntentCommitted(1), false, LedgerState::SourceRemoved),
        (FaultPoint::AfterRestoreOs(1), false, LedgerState::Restored),
        (FaultPoint::DuringRestoreCopy(1, 2), true, LedgerState::SourceRemoved),
        (FaultPoint::AfterRestoreOs(1), true, LedgerState::Restored),
        (FaultPoint::DuringRestoreCleanup(1, 2), true, LedgerState::Restored),
    ];
    for (i, (p, force_copy, want)) in cases.into_iter().enumerate() {
        let c = case(&format!("crash-restore-{i}"));
        let n = normalize(&c.src).unwrap();
        quarantine_item(c.env.db.conn(), &c.v, MoveRequest { item_id: None, source: &n, size_bytes: 1 }, &opts(None, force_copy), now()).unwrap();
        let hook = stop_at(p);
        let r = restore::restore(c.env.db.conn(), 1, &c.env.roots(), &opts(Some(&hook), force_copy), now());
        assert!(matches!(r, Err(QuarantineError::Interrupted)), "{p:?}");
        recover(&c);
        let (s, n) = st(&c);
        assert_eq!(s, Some(want), "{p:?} note={n:?}");
        match want {
            LedgerState::Restored => original_intact(&c),
            _ => assert_eq!(dir_hash(&payload(&c)), c.hash, "{p:?}: 격리본 온전"),
        }
        if p == FaultPoint::DuringRestoreCopy(1, 2) {
            assert_eq!(n.as_deref(), Some(note::RESTORE_PARTIAL), "불완전한 복원 사본 — 표시");
        }
    }
}

#[test]
fn purge_boundaries() {
    for (i, p) in [FaultPoint::PurgeIntentCommitted(1), FaultPoint::DuringPurge(1, 2), FaultPoint::AfterPurgeOs(1)].into_iter().enumerate() {
        let c = case(&format!("crash-purge-{i}"));
        let n = normalize(&c.src).unwrap();
        quarantine_item(c.env.db.conn(), &c.v, MoveRequest { item_id: None, source: &n, size_bytes: 1 }, &QuarantineOptions::default(), now()).unwrap();
        let mut book = purge::new_book();
        let pv = purge::purge_preview(c.env.db.conn(), &mut book, &[1], now()).unwrap();
        let hook = stop_at(p);
        let r = purge::purge(c.env.db.conn(), &mut book, &pv.token, PURGE_CONFIRM_TEXT, &c.env.roots(), &opts(Some(&hook), false), now());
        assert!(matches!(r, Err(QuarantineError::Interrupted)));
        recover(&c);
        let (s, n) = st(&c);
        if matches!(p, FaultPoint::AfterPurgeOs(_)) {
            assert_eq!(s, Some(LedgerState::Purged));
        } else {
            assert_eq!((s, n.as_deref()), (Some(LedgerState::SourceRemoved), Some(note::PURGE_PARTIAL)), "{p:?}");
            // 다시 비우기(확인 문구) 가능 — 막다른 길 없음
            let pv = purge::purge_preview(c.env.db.conn(), &mut book, &[1], now()).unwrap();
            purge::purge(c.env.db.conn(), &mut book, &pv.token, PURGE_CONFIRM_TEXT, &c.env.roots(), &QuarantineOptions::default(), now()).unwrap();
            assert_eq!(st(&c).0, Some(LedgerState::Purged));
        }
    }
}

/// 실행(D-6) 경계: 의도 기록 직후·항목 동작 직전·직접 삭제 중·OS 호출 뒤 기록 전 → 복구 = `failed` + `interrupted`
/// (격리 항목은 원장 상태대로), 원본 손실 0.
#[test]
fn exec_boundaries_recover_to_interrupted() {
    for (i, p) in [FaultPoint::ExecRecorded, FaultPoint::BeforeItemAction(1), FaultPoint::DuringRegenerableRemove(1, 1), FaultPoint::AfterItemOs(1)]
        .into_iter()
        .enumerate()
    {
        let env = Env::new(&format!("crash-exec-{i}"));
        let t = env.temp().join("old-dir");
        fill(&t, 3);
        age_tree(&t, days_ago(5));
        let ctx = env.ctx();
        let scan = scan_rules(&env, &ctx);
        let id = item_id(&env, scan, &t);
        assert_eq!(id, 1, "시험은 항목 id 1 을 가정");
        let mut book = preview::new_book();
        let pv = preview_items(&env, None, &mut book, scan, &[id]);
        let hook = stop_at(p);
        let r = execute_token(env.db.conn(), &ctx, None, &mut book, &pv.token, &deps(Some(&hook), false), now());
        assert!(matches!(r, Err(ExecError::Interrupted)), "{p:?}");
        assert!(book.peek(&pv.token, now()).is_none(), "의도 커밋 뒤 토큰 소모");
        let (res, _, _, act) = item_result(&env, id);
        assert_eq!((res, act.as_deref()), (None, Some("deleted")), "의도 먼저, 결과 없음");
        recover_all(env.db.conn(), &QuarantineOptions::default(), now()).unwrap();
        let (res, det, _, _) = item_result(&env, id);
        assert_eq!((res.as_deref(), det.as_deref()), (Some("failed"), Some("interrupted")), "{p:?}");
        if matches!(p, FaultPoint::ExecRecorded | FaultPoint::BeforeItemAction(_)) {
            assert!(exists(&t.join("파일-0.bin")) && exists(&t.join("파일-2.bin")), "{p:?}: 동작 전 — 그대로");
        }
    }
}

/// 실행 중 격리 항목이 `verified` 뒤에 끊기면: 원장 복구가 원본 제거를 이어 하고 항목은 `ok`(+ ledger_id).
#[test]
fn exec_quarantine_interrupted_after_verified_recovers_ok() {
    let env = Env::new("crash-exec-q");
    let proj = env.profile().join("proj");
    write(&proj.join("Cargo.toml"), b"[package]");
    fill(&proj.join("target").join("debug"), 3);
    age_tree(&proj, days_ago(40));
    let ctx = env.ctx();
    let scan = scan_large(&env, &ctx);
    let target = proj.join("target");
    let h = dir_hash(&target);
    let id = item_id(&env, scan, &target);
    let v = vault(&env);
    let mut book = preview::new_book();
    let pv = preview_items(&env, Some(&v), &mut book, scan, &[id]);
    let hook = stop_at(FaultPoint::AfterVerified(1));
    let r = execute_token(env.db.conn(), &ctx, Some(&v), &mut book, &pv.token, &deps(Some(&hook), true), now());
    assert!(matches!(r, Err(ExecError::Interrupted)));
    assert!(exists(&target), "verified 시점 — 원본 아직 있음");
    let rec = recover_all(env.db.conn(), &QuarantineOptions::default(), now()).unwrap();
    assert_eq!((rec.ledger.resumed_removal, rec.items.quarantine_ok), (1, 1), "{rec:?}");
    let (res, _, lid, _) = item_result(&env, id);
    assert_eq!((res.as_deref(), lid), (Some("ok"), Some(1)));
    assert!(!exists(&target));
    assert_eq!(dir_hash(&ledger_row(&env, 1).payload_path()), h);
    let _ = Path::new("");
}
