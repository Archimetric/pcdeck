//! R-045 G2 — 격리·복원에서 원본을 잃거나 불완전한 사본이 정상본처럼 보이는 경로가 없음을 반증한다.
//!
//! 1. 같은 볼륨 격리: 이름 바꾸기 **뒤** 격리본 해시가 실패하면(읽기 금지 파일·입출력 오류) 원본을 덮어쓰지 않는 이름 바꾸기로
//!    원래 자리에 되돌리고 `failed` + `move_failed` — 격리 이동과 재시작 복구 둘 다(시험 훅 `HashAfterRename` = 해시 실패 주입).
//!    원래 자리에 그사이 무엇이 생겼으면 아무것도 덮어쓰지 않고 `unresolved`.
//! 2. 다른 볼륨 복원: 복사가 끝나지 못하면 원래 이름이 비어 있다(불완전한 사본은 임시 이름) — 다시 [복원] 하면 원래 이름으로 간다.
//! 3. 시작 복구: 이미 `source_changed`/`source_remove_partial` 로 판정한 `verified` 행은 다시 해시하지 않는다(시작 점검 "해시 0").
//!
//! 모든 파일 작업은 `Env` 시험 트리(%TEMP% 아래 실행별 폴더) 안에서만 하고, 끝나면 `Env` 가드가 정리한다.

#[path = "storage_exec_support.rs"]
mod xs;

use pcdeck_core::storage::exec::recover::recover_all;
use pcdeck_core::storage::fault::{FaultHook, FaultPoint};
use pcdeck_core::storage::pathguard::normalize;
use pcdeck_core::storage::quarantine::ledger::note;
use pcdeck_core::storage::quarantine::r#move::{MoveRequest, quarantine_item};
use pcdeck_core::storage::quarantine::{QuarantineError, QuarantineOptions, restore};
use pcdeck_core::storage::types::LedgerState;
use std::path::{Path, PathBuf};
use xs::support::{Env, now, write};
use xs::*;

struct Case {
    env: Env,
    v: pcdeck_core::storage::quarantine::vault::Vault,
    src: PathBuf,
    hash: String,
}

/// 폴더 하나(파일 4개)를 원본으로.
fn dir_case(name: &str) -> Case {
    let env = Env::new(name);
    let v = vault(&env);
    let src = env.profile().join("격리할 폴더");
    fill(&src, 4);
    let hash = dir_hash(&src);
    Case { env, v, src, hash }
}

/// 파일 하나를 원본으로.
fn file_case(name: &str) -> Case {
    let env = Env::new(name);
    let v = vault(&env);
    let src = env.profile().join("보고서.txt");
    write(&src, "보고서 내용 ".repeat(200).as_bytes());
    let hash = file_hash(&src);
    Case { env, v, src, hash }
}

fn move_src(c: &Case, o: &QuarantineOptions<'_>) -> Result<pcdeck_core::storage::quarantine::r#move::MoveOutcome, QuarantineError> {
    let n = normalize(&c.src).unwrap();
    quarantine_item(c.env.db.conn(), &c.v, MoveRequest { item_id: None, source: &n, size_bytes: 1 }, o, now())
}

fn st(c: &Case) -> (Option<LedgerState>, Option<String>) {
    let r = ledger_row(&c.env, 1);
    (r.state, r.note)
}

fn hash_of(p: &Path, is_dir: bool) -> String {
    if is_dir { dir_hash(p) } else { file_hash(p) }
}

/// 해시 실패만 주입하는 훅(중단 없음).
fn hash_fails() -> FaultHook {
    Box::new(|p| p == FaultPoint::HashAfterRename(1))
}

// =====================================================================================================================
// 1. 이름 바꾸기 뒤 해시 실패
// =====================================================================================================================

#[test]
fn hash_failure_right_after_rename_puts_the_original_back() {
    for is_dir in [true, false] {
        let c = if is_dir { dir_case("undo-rename-dir") } else { file_case("undo-rename-file") };
        let hook = hash_fails();
        let r = move_src(&c, &opts(Some(&hook), false));
        match &r {
            Err(QuarantineError::Fs(e)) => assert!(e.is_access_denied(), "{e:?}"),
            other => panic!("해시 실패는 오류로 보고한다: {other:?}"),
        }
        assert_eq!(st(&c), (Some(LedgerState::Failed), Some(note::MOVE_FAILED.into())), "되돌린 뒤 = 이동 실패(원본 그대로)");
        assert_eq!(hash_of(&c.src, is_dir), c.hash, "원본이 원래 자리에 처음 그대로");
        assert!(!exists(&ledger_row(&c.env, 1).payload_path()), "보관함에 남은 것 없음");
        // 같은 원본을 다시 격리할 수 있다(막다른 길 없음)
        let again = move_src(&c, &QuarantineOptions::default()).expect("다시 격리");
        assert_eq!(again.state, LedgerState::SourceRemoved);
        assert_eq!(hash_of(&ledger_row(&c.env, again.ledger_id).payload_path(), is_dir), c.hash);
    }
}

#[test]
fn restart_after_rename_with_failing_hash_puts_the_original_back() {
    let c = dir_case("undo-rename-recover");
    let stop = stop_at(FaultPoint::AfterRenameOs(1));
    assert!(matches!(move_src(&c, &opts(Some(&stop), false)), Err(QuarantineError::Interrupted)));
    assert!(!exists(&c.src), "이름 바꾸기는 끝났다");
    let hook = hash_fails();
    let rep = recover_all(c.env.db.conn(), &opts(Some(&hook), false), now()).unwrap();
    assert_eq!(rep.ledger.rename_undone, 1, "{rep:?}");
    assert_eq!(rep.ledger.unresolved, 0, "{rep:?}");
    assert_eq!(st(&c), (Some(LedgerState::Failed), Some(note::MOVE_FAILED.into())));
    assert_eq!(dir_hash(&c.src), c.hash, "원본이 원래 자리에 처음 그대로");
    assert!(!exists(&ledger_row(&c.env, 1).payload_path()));
}

#[test]
fn restart_with_failing_hash_never_overwrites_a_new_item_at_the_original_path() {
    let c = dir_case("undo-rename-occupied");
    let stop = stop_at(FaultPoint::AfterRenameOs(1));
    assert!(matches!(move_src(&c, &opts(Some(&stop), false)), Err(QuarantineError::Interrupted)));
    // 원래 자리에 다른 것이 새로 생겼다
    fill(&c.src, 1);
    let occupant = dir_hash(&c.src);
    let hook = hash_fails();
    let rep = recover_all(c.env.db.conn(), &opts(Some(&hook), false), now()).unwrap();
    assert_eq!((rep.ledger.rename_undone, rep.ledger.unresolved), (0, 1), "{rep:?}");
    assert_eq!(st(&c), (Some(LedgerState::Moving), Some(note::UNRESOLVED.into())), "판정 불가 — 원장 불일치로 보인다");
    assert_eq!(dir_hash(&c.src), occupant, "새로 생긴 것은 덮어쓰지 않는다");
    assert_eq!(dir_hash(&ledger_row(&c.env, 1).payload_path()), c.hash, "격리본은 보관함에 온전히 남는다");
}

// =====================================================================================================================
// 2. 다른 볼륨 복원이 끝나지 못함
// =====================================================================================================================

#[test]
fn interrupted_cross_volume_restore_leaves_the_original_name_empty_then_restores_there() {
    for is_dir in [true, false] {
        let c = if is_dir { dir_case("restore-cut-dir") } else { file_case("restore-cut-file") };
        let moved = move_src(&c, &opts(None, true)).unwrap();
        assert_eq!(moved.state, LedgerState::SourceRemoved);
        let k = if is_dir { 2 } else { 1 };
        let stop = stop_at(FaultPoint::DuringRestoreCopy(1, k));
        let r = restore::restore(c.env.db.conn(), 1, &c.env.roots(), &opts(Some(&stop), true), now());
        assert!(matches!(r, Err(QuarantineError::Interrupted)), "{r:?}");
        assert!(!exists(&c.src), "끝나지 못한 복원 사본이 원래 이름으로 남지 않는다");
        recover_all(c.env.db.conn(), &QuarantineOptions::default(), now()).unwrap();
        assert_eq!(st(&c), (Some(LedgerState::SourceRemoved), Some(note::RESTORE_PARTIAL.into())), "표시");
        assert!(!exists(&c.src), "복구 뒤에도 원래 이름은 비어 있다");
        assert_eq!(hash_of(&ledger_row(&c.env, 1).payload_path(), is_dir), c.hash, "격리본 온전");
        // 다시 [복원] → 원래 이름으로(새 이름 `(복원 1)` 이 아니라)
        let out = restore::restore(c.env.db.conn(), 1, &c.env.roots(), &opts(None, true), now()).expect("다시 복원");
        assert!(!out.renamed, "{out:?}");
        assert_eq!(Path::new(&out.restore_path), c.src.as_path());
        assert_eq!(hash_of(&c.src, is_dir), c.hash, "복원본 = 격리 전");
        let row = ledger_row(&c.env, 1);
        assert_eq!((row.state, row.restore_path.as_deref()), (Some(LedgerState::Restored), None), "{row:?}");
    }
}

#[test]
fn cross_volume_restore_into_an_occupied_place_still_uses_a_new_name() {
    let c = dir_case("restore-copy-occupied");
    move_src(&c, &opts(None, true)).unwrap();
    fill(&c.src, 1);
    let occupant = dir_hash(&c.src);
    let out = restore::restore(c.env.db.conn(), 1, &c.env.roots(), &opts(None, true), now()).unwrap();
    assert!(out.renamed, "{out:?}");
    assert!(out.restore_path.contains("(복원 1)"), "{out:?}");
    assert_eq!(dir_hash(Path::new(&out.restore_path)), c.hash);
    assert_eq!(dir_hash(&c.src), occupant, "점유자는 그대로");
    let row = ledger_row(&c.env, 1);
    assert_eq!(row.restore_path.as_deref(), Some(out.restore_path.as_str()));
    assert!(!exists(&row.payload_path()), "격리본 정리");
}

// =====================================================================================================================
// 3. 판정을 마친 verified 행은 시작마다 다시 해시하지 않는다
// =====================================================================================================================

#[test]
fn startup_does_not_rehash_a_verified_row_already_marked_source_changed() {
    let c = file_case("verified-no-rehash");
    let stop = stop_at(FaultPoint::AfterVerified(1));
    assert!(matches!(move_src(&c, &opts(Some(&stop), true)), Err(QuarantineError::Interrupted)));
    let original_bytes = std::fs::read(&c.src).unwrap();
    // 원본이 바뀌었다 → 첫 시작이 해시로 판정해 표시만 한다
    write(&c.src, b"changed after verify");
    let rep = recover_all(c.env.db.conn(), &QuarantineOptions::default(), now()).unwrap();
    assert_eq!(rep.ledger.left_verified, 1, "{rep:?}");
    assert_eq!(st(&c), (Some(LedgerState::Verified), Some(note::SOURCE_CHANGED.into())));
    // 원본이 다시 같은 내용이 되어도, 다음 시작은 해시하지 않으므로 지우지 않는다 — 나가는 길은 사용자의 [남은 원본 다시 정리]
    write(&c.src, &original_bytes);
    let rep = recover_all(c.env.db.conn(), &QuarantineOptions::default(), now()).unwrap();
    assert_eq!((rep.ledger.left_verified, rep.ledger.resumed_removal), (1, 0), "{rep:?}");
    assert_eq!(st(&c), (Some(LedgerState::Verified), Some(note::SOURCE_CHANGED.into())));
    assert_eq!(file_hash(&c.src), c.hash, "원본 그대로");
    let retry = pcdeck_core::storage::quarantine::r#move::retry_source_removal(c.env.db.conn(), 1, &QuarantineOptions::default()).unwrap();
    assert_eq!(retry.state, LedgerState::SourceRemoved);
    assert!(!exists(&c.src));
}

#[test]
fn startup_does_not_rehash_a_verified_row_already_marked_source_remove_partial() {
    let c = dir_case("verified-partial-no-rehash");
    let stop = stop_at(FaultPoint::DuringSourceRemove(1, 2));
    assert!(matches!(move_src(&c, &opts(Some(&stop), true)), Err(QuarantineError::Interrupted)));
    recover_all(c.env.db.conn(), &QuarantineOptions::default(), now()).unwrap();
    assert_eq!(st(&c), (Some(LedgerState::Verified), Some(note::SOURCE_REMOVE_PARTIAL.into())));
    let before = dump_files(&c.src);
    let rep = recover_all(c.env.db.conn(), &QuarantineOptions::default(), now()).unwrap();
    assert_eq!((rep.ledger.left_verified, rep.ledger.resumed_removal), (1, 0), "{rep:?}");
    assert_eq!(st(&c), (Some(LedgerState::Verified), Some(note::SOURCE_REMOVE_PARTIAL.into())));
    assert_eq!(dump_files(&c.src), before, "남은 원본 그대로");
    assert_eq!(dir_hash(&ledger_row(&c.env, 1).payload_path()), c.hash, "격리본 온전");
}

/// 폴더 안 파일 이름 → 해시(정렬).
fn dump_files(dir: &Path) -> Vec<(String, String)> {
    let mut v: Vec<(String, String)> = std::fs::read_dir(dir)
        .unwrap()
        .map(|e| e.unwrap().path())
        .filter(|p| p.is_file())
        .map(|p| (p.file_name().unwrap().to_string_lossy().into_owned(), file_hash(&p)))
        .collect();
    v.sort();
    v
}
