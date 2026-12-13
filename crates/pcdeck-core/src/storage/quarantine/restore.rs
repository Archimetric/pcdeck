//! 복원 (F-03.9, MASTERPLAN-R3 D-8). 덮어쓰지 않는다: 원위치가 비면 원위치, 차 있으면 `이름 (복원 1).확장자`(폴더는
//! `이름 (복원 1)`)… 순서로 빈 이름. 격리본을 **먼저 해시로 확인**하고(다르면 `restore_failed` `hash_mismatch`), 복원 의도
//! (`note='restoring'` + `restore_path`)를 커밋한 뒤 옮긴다. 같은 볼륨 = 이름 바꾸기, 다른 볼륨 = 같은 폴더의 임시 이름
//! (`<이름>.pcdeck-restoring`)으로 복사 → 복원본·격리본 해시 일치(증서) → 최종 이름을 원장에 커밋하고 임시 이름을 그 이름으로
//! 바꾸기(덮어쓰지 않음) → 격리본 제거(`remove_verified_duplicate`). 복사·해시가 끝나지 못한 사본은 임시 이름으로 남는다(지우지
//! 않음, `restore_partial`) — 원래 이름의 정상본처럼 보이지 않는다.
//!
//! 오류는 `event_log restore_failed`(`reason` 4종: `hash_mismatch`·`io_error`·`volume_detached`·`quarantine_file_missing`).
//! 원위치가 차 있어 새 이름으로 복원한 것은 실패가 아니다.

use super::ledger::{self, LedgerRow, note};
use super::{QuarantineError, QuarantineOptions, fault, log_event};
use crate::event_log::{self, Actor, EventKind, EventRecord, Level};
use crate::storage::fault::FaultPoint;
use crate::storage::fsops::r#move::{copy_moved, rename_into_place, rename_moved};
use crate::storage::fsops::read;
use crate::storage::fsops::remove::{self, VerifiedDuplicateProof, remove_verified_duplicate};
use crate::storage::fsops::{FsError, verbatim_path, volume};
use crate::storage::pathguard::{NormPath, PathRefusal, check_local_drive, check_no_surrogate_chain, normalize};
use crate::storage::roots::StorageRoots;
use crate::storage::types::LedgerState;
use rusqlite::Connection;
use std::path::{Path, PathBuf};

/// 새 이름 시도 상한.
const MAX_RENAME_TRIES: u32 = 99;

/// 복원 결과.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RestoreOutcome {
    pub ledger_id: i64,
    /// 실제로 복원한 경로(보통 모양)
    pub restore_path: String,
    /// 원위치가 차 있어 새 이름으로 복원했다
    pub renamed: bool,
    pub note: Option<&'static str>,
}

fn restore_failed(conn: &Connection, id: i64, reason: &str, now: i64) {
    let rec = EventRecord::new(EventKind::RestoreFailed, Level::Warn, Actor::User, now).detail("ledger_id", id).detail("reason", reason);
    let _ = event_log::write(conn, &rec);
}

/// 겹친 이름 뒤에 붙이는 표시 `(복원 n)` — 지금 언어(영어 `(restored n)`). 파일 이름이라 복원하는 순간의 언어로 정해진다.
fn restore_suffix(n: u32) -> String {
    crate::i18n::table::resp_storage::RESTORE_SUFFIX.now_with(&[("n", &n.to_string())])
}

/// `이름 (복원 n).확장자` — 폴더는 확장자를 나누지 않는다. 숨김 파일(`.env`)처럼 점으로 시작하는 이름은 통째로 줄기.
pub fn restore_name(name: &str, is_dir: bool, n: u32) -> String {
    let split = if is_dir { None } else { name.rfind('.').filter(|&i| i > 0) };
    match split {
        Some(i) => format!("{} {}{}", &name[..i], restore_suffix(n), &name[i..]),
        None => format!("{name} {}", restore_suffix(n)),
    }
}

/// 사슬의 한 단계가 따라가지 않고 본 진짜 폴더인가. 없으면 `Ok(false)`.
fn real_dir(step: &NormPath) -> Result<bool, QuarantineError> {
    match read::stat_no_follow(step.as_path()) {
        // 정션·심볼릭 링크·마운트 지점 — 그 너머는 글자로 보이는 곳이 아니다(허용 루트 밖일 수 있다)
        Ok(info) if info.is_name_surrogate() => Err(QuarantineError::Path(PathRefusal::NameSurrogate)),
        Ok(info) if !info.is_directory => Err(QuarantineError::Fs(FsError::Refused("parent_not_directory"))),
        Ok(_) => Ok(true),
        Err(e) if e.is_not_found() => Ok(false),
        Err(e) => Err(QuarantineError::Fs(e)),
    }
}

/// 복원 대상의 부모 폴더를 준비한다(R3-D3). 드라이브 루트 다음 조각부터 **위에서 한 단계씩** 따라가지 않고 열어 본다 —
/// 있는 단계는 이름 대리 재분석 지점이 아닌 진짜 폴더여야 하고(아니면 거부, 아무것도 만들지 않음), 처음 없는 단계부터는
/// 그 단계 하나를 만든 **직후** 다시 같은 검사를 한다. 검사하지 않은 경로를 통째로 만드는 `create_dir_all` 은 쓰지 않는다
/// (그것은 사슬 중간의 정션을 따라가 정션 너머에 폴더를 만든다 — T7a 결함 1).
fn prepare_parent(parent: &NormPath, roots: &StorageRoots) -> Result<(), QuarantineError> {
    check_local_drive(parent).map_err(QuarantineError::Path)?;
    if roots.is_excluded(parent) {
        // pcdeck 데이터·격리 보관함·`%TEMP%\claude` 안으로는 복원하지 않는다(원래 그곳에서 격리될 수 없었다)
        return Err(QuarantineError::Path(PathRefusal::Excluded));
    }
    let mut creating = false;
    for step in parent.chain() {
        if !creating && real_dir(&step)? {
            continue;
        }
        creating = true;
        let sv = verbatim_path(step.as_path())?;
        match std::fs::create_dir(&sv) {
            Ok(()) => {}
            // 그 사이 누가 만들었다 — 아래 검사가 진짜 폴더인지 본다
            Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => {}
            Err(e) => return Err(QuarantineError::Fs(FsError::os("CreateDirectoryW", i64::from(e.raw_os_error().unwrap_or(0))))),
        }
        if !real_dir(&step)? {
            return Err(QuarantineError::Path(PathRefusal::NotFound));
        }
    }
    Ok(())
}

/// 복원할 곳을 고른다: 부모를 한 단계씩 검사하며 준비하고([`prepare_parent`]) 부모 사슬 전체를 다시 확인한 뒤, 원래 이름이
/// 비었으면 그것, 아니면 `(복원 n)`.
fn choose_target(original: &NormPath, is_dir: bool, roots: &StorageRoots) -> Result<(NormPath, bool), QuarantineError> {
    let parent = original.parent().ok_or(QuarantineError::Path(PathRefusal::DriveRoot))?;
    prepare_parent(&parent, roots)?;
    check_no_surrogate_chain(&parent).map_err(QuarantineError::Path)?;
    let name = original.file_name();
    if read::find_by_name(parent.as_path(), name)?.is_none() {
        return Ok((original.clone(), false));
    }
    for n in 1..=MAX_RENAME_TRIES {
        let cand = restore_name(name, is_dir, n);
        if read::find_by_name(parent.as_path(), &cand)?.is_none() {
            return Ok((parent.join(&cand).map_err(QuarantineError::Path)?, true));
        }
    }
    Err(QuarantineError::Fs(FsError::Refused("no_free_name")))
}

/// 복원. `roots` 는 C-1 실제 읽기 모드 판정용(그 모드면 OS 호출 전에 `LocalRefused`).
pub fn restore(
    conn: &Connection,
    ledger_id: i64,
    roots: &StorageRoots,
    opts: &QuarantineOptions<'_>,
    now: i64,
) -> Result<RestoreOutcome, QuarantineError> {
    if !roots.allows_os_changes() {
        return Err(QuarantineError::LocalRefused);
    }
    let row = ledger::get(conn, ledger_id)?.ok_or(QuarantineError::NotFound)?;
    if row.state != Some(LedgerState::SourceRemoved) || row.note_is(note::RESTORING) || row.note_is(note::PURGING) {
        return Err(QuarantineError::State);
    }
    let vol = row.volume_id().ok_or(QuarantineError::State)?;
    if !volume::is_attached(&vol) {
        restore_failed(conn, row.id, "volume_detached", now);
        return Err(QuarantineError::VolumeDetached);
    }
    let payload = row.payload_path();
    let pinfo = match read::stat_no_follow(&payload) {
        Ok(i) => i,
        Err(e) if e.is_not_found() => {
            restore_failed(conn, row.id, "quarantine_file_missing", now);
            return Err(QuarantineError::QuarantineFileMissing);
        }
        Err(e) => {
            restore_failed(conn, row.id, "io_error", now);
            return Err(QuarantineError::Fs(e));
        }
    };
    let expected = row.content_hash.clone().ok_or(QuarantineError::State)?;
    match remove::hash_path(&payload, row.is_directory, &mut |_| true) {
        Ok(h) if h.hex == expected => {}
        Ok(_) => {
            restore_failed(conn, row.id, "hash_mismatch", now);
            return Err(QuarantineError::HashMismatch);
        }
        Err(e) => {
            restore_failed(conn, row.id, "io_error", now);
            return Err(QuarantineError::Fs(e));
        }
    }
    let original = normalize(Path::new(&row.original_path)).map_err(QuarantineError::Path)?;
    let (target, renamed) = match choose_target(&original, row.is_directory, roots) {
        Ok(t) => t,
        Err(e) => {
            restore_failed(conn, row.id, "io_error", now);
            return Err(e);
        }
    };
    let tvol = volume::volume_id_of_path(target.as_path()).ok().and_then(|v| volume::canonical_volume_id(&v));
    let same_volume = tvol.as_ref() == volume::canonical_volume_id(&vol).as_ref() && tvol.is_some();
    let by_rename = same_volume && !opts.force_copy;
    // 다른 볼륨 = 같은 폴더의 임시 이름으로 복사한다(해시가 맞은 뒤에만 최종 이름으로 바꾼다 — 끝나지 못한 사본이 원래 이름으로
    // 남아 정상본처럼 보이지 않게).
    let dest = if by_rename {
        target.clone()
    } else {
        match restoring_temp(&original) {
            Ok(t) => t,
            Err(e) => {
                restore_failed(conn, row.id, "io_error", now);
                return Err(e);
            }
        }
    };
    let ticket = ledger::begin_restore(conn, &row, dest.as_path(), pinfo.file_id)?;
    fault(opts, FaultPoint::RestoreIntentCommitted(row.id))?;
    if by_rename {
        let renamed_to = renamed.then(|| target.as_str().to_owned());
        if let Err(e) = rename_moved(&ticket) {
            ledger::clear_restore_intent(conn, row.id)?;
            restore_failed(conn, row.id, "io_error", now);
            return Err(QuarantineError::Fs(e));
        }
        fault(opts, FaultPoint::AfterRestoreOs(row.id))?;
        ledger::set_restored(conn, row.id, now, renamed_to.as_deref(), None)?;
        log_event(conn, "restored", true, row.id, now);
        return Ok(RestoreOutcome { ledger_id: row.id, restore_path: target.as_str().to_owned(), renamed, note: None });
    }
    match copy_moved(&ticket, &mut |k| !crate::storage::fault::hit(opts.fault, FaultPoint::DuringRestoreCopy(row.id, k))) {
        Ok(_) => {}
        Err(FsError::Cancelled) => return Err(QuarantineError::Interrupted),
        Err(e) => {
            ledger::set_note(conn, row.id, Some(note::RESTORE_PARTIAL))?;
            restore_failed(conn, row.id, "io_error", now);
            return Err(QuarantineError::Fs(e));
        }
    }
    // 복원본(임시 이름)·격리본 해시(원장 해시와도) 일치 확인 — 다르면 임시 이름 그대로 두고 표시.
    let proof = match VerifiedDuplicateProof::after_hash_match(
        row.id,
        &row.payload_path(),
        ticket.to(),
        row.is_directory,
        row.content_hash.as_deref(),
        &mut |_| true,
    ) {
        Ok((p, _)) => p,
        Err(e) => {
            ledger::set_note(conn, row.id, Some(note::RESTORE_PARTIAL))?;
            restore_failed(conn, row.id, "hash_mismatch", now);
            return Err(QuarantineError::Proof(e));
        }
    };
    let (target, renamed) = match place_restored(conn, &row, &ticket, &original, roots) {
        Ok(t) => t,
        Err(e) => {
            // 확인된 복원본은 임시 이름 그대로 남는다(지우지 않음) — 원장은 그 자리를 가리키고 다시 [복원] 할 수 있다.
            ledger::set_restore_path(conn, row.id, ticket.to())?;
            ledger::set_note(conn, row.id, Some(note::RESTORE_PARTIAL))?;
            restore_failed(conn, row.id, "io_error", now);
            return Err(e);
        }
    };
    fault(opts, FaultPoint::AfterRestoreOs(row.id))?;
    let renamed_to = renamed.then(|| target.as_str().to_owned());
    let rep = remove_verified_duplicate(proof, &mut |k| !crate::storage::fault::hit(opts.fault, FaultPoint::DuringRestoreCleanup(row.id, k)));
    if rep.stopped {
        return Err(QuarantineError::Interrupted);
    }
    let code = (!rep.complete()).then_some(note::VAULT_COPY_LEFT);
    ledger::set_restored(conn, row.id, now, renamed_to.as_deref(), code)?;
    log_event(conn, "restored", false, row.id, now);
    Ok(RestoreOutcome { ledger_id: row.id, restore_path: target.as_str().to_owned(), renamed, note: code })
}

/// 다른 볼륨 복원 확정: 지금 빈 최종 이름(원래 이름, 차 있으면 `(복원 n)`)을 다시 고르고, 그 자리를 원장에 **먼저** 커밋한 뒤
/// 임시 이름의 복원본을 그 이름으로 바꾼다(덮어쓰지 않음). 그사이 그 이름이 차면 다시 고른다(몇 번까지).
fn place_restored(
    conn: &Connection,
    row: &LedgerRow,
    ticket: &ledger::MoveTicket,
    original: &NormPath,
    roots: &StorageRoots,
) -> Result<(NormPath, bool), QuarantineError> {
    let mut last = FsError::Refused("no_free_name");
    for _ in 0..PLACE_TRIES {
        let (target, renamed) = choose_target(original, row.is_directory, roots)?;
        ledger::set_restore_path(conn, row.id, target.as_path())?;
        match rename_into_place(ticket, target.as_path()) {
            Ok(()) => return Ok((target, renamed)),
            Err(e) => last = e,
        }
    }
    Err(QuarantineError::Fs(last))
}

/// 다른 볼륨 복원의 임시 이름 표시(같은 폴더 안 `<이름>.pcdeck-restoring`, 겹치면 `-2`…). 끝나지 못한 복원 사본은 이 이름으로
/// 남는다 — 원래 이름의 정상본과 섞이지 않는다.
const RESTORING_MARK: &str = ".pcdeck-restoring";

/// 최종 이름으로 바꾸기 시도 횟수.
const PLACE_TRIES: u32 = 3;

fn restoring_name(name: &str, n: u32) -> String {
    if n == 1 { format!("{name}{RESTORING_MARK}") } else { format!("{name}{RESTORING_MARK}-{n}") }
}

/// 원래 경로의 폴더 안에서 비어 있는 임시 이름을 고른다(부모는 `choose_target` 이 이미 준비·검사했다).
fn restoring_temp(original: &NormPath) -> Result<NormPath, QuarantineError> {
    let parent = original.parent().ok_or(QuarantineError::Path(PathRefusal::DriveRoot))?;
    let name = original.file_name();
    for n in 1..=MAX_RENAME_TRIES {
        let cand = restoring_name(name, n);
        if read::find_by_name(parent.as_path(), &cand)?.is_none() {
            return parent.join(&cand).map_err(QuarantineError::Path);
        }
    }
    Err(QuarantineError::Fs(FsError::Refused("no_free_name")))
}

/// 원장의 복원 위치가 확정 전 임시 이름인가(원래 경로 자체는 아님).
fn is_restoring_temp(target: &Path, original: &str) -> bool {
    target.to_str() != Some(original) && target.file_name().and_then(|n| n.to_str()).is_some_and(|n| n.contains(RESTORING_MARK))
}

/// 재시작 복구(복원 의도가 남은 행). 반환 = 마감 뒤 상태.
pub fn resume_restore(conn: &Connection, row: &LedgerRow, opts: &QuarantineOptions<'_>, now: i64) -> Result<LedgerState, QuarantineError> {
    let Some(target) = row.restore_path.clone() else {
        ledger::clear_restore_intent(conn, row.id)?;
        return Ok(LedgerState::SourceRemoved);
    };
    let target = PathBuf::from(target);
    let payload_here = super::r#move::exists_no_follow(&row.payload_path());
    let target_here = super::r#move::exists_no_follow(&target);
    if is_restoring_temp(&target, &row.original_path) {
        // 다른 볼륨 복원이 최종 이름으로 바꾸기 전에 멈췄다 — 임시 이름의 사본은 확정하지 않고 그대로 둔다(지우지 않음).
        // 격리본이 남아 있으므로 다시 [복원] 하면 새 임시 이름으로 처음부터 한다.
        return match (payload_here, target_here) {
            (true, false) => {
                ledger::clear_restore_intent(conn, row.id)?;
                Ok(LedgerState::SourceRemoved)
            }
            (true, true) => {
                ledger::set_note(conn, row.id, Some(note::RESTORE_PARTIAL))?;
                Ok(LedgerState::SourceRemoved)
            }
            _ => {
                ledger::set_note(conn, row.id, Some(note::UNRESOLVED))?;
                Ok(LedgerState::SourceRemoved)
            }
        };
    }
    let renamed_to = (target.to_str() != Some(row.original_path.as_str())).then(|| target.to_string_lossy().into_owned());
    match (payload_here, target_here) {
        (true, false) => {
            ledger::clear_restore_intent(conn, row.id)?;
            Ok(LedgerState::SourceRemoved)
        }
        (false, true) => {
            let ok = remove::hash_path(&target, row.is_directory, &mut |_| true).is_ok_and(|h| Some(h.hex) == row.content_hash);
            if ok {
                ledger::set_restored(conn, row.id, now, renamed_to.as_deref(), None)?;
                Ok(LedgerState::Restored)
            } else {
                ledger::set_note(conn, row.id, Some(note::UNRESOLVED))?;
                Ok(LedgerState::SourceRemoved)
            }
        }
        (true, true) => {
            // 복원본이 완전한가(원장 해시) — 아니면 복사 중단: 지우지 않고 표시.
            let target_ok = remove::hash_path(&target, row.is_directory, &mut |_| true).is_ok_and(|h| Some(h.hex) == row.content_hash);
            if !target_ok {
                ledger::set_note(conn, row.id, Some(note::RESTORE_PARTIAL))?;
                return Ok(LedgerState::SourceRemoved);
            }
            // 복원본은 확인됨. 격리본이 온전하면 이어서 정리, 이미 일부 지워졌으면(정리 중 중단) 복원 완료 + 남은 사본 표시.
            match VerifiedDuplicateProof::after_hash_match(row.id, &row.payload_path(), &target, row.is_directory, row.content_hash.as_deref(), &mut |_| true) {
                Ok((proof, _)) => {
                    let rep = remove_verified_duplicate(proof, &mut |k| {
                        !crate::storage::fault::hit(opts.fault, FaultPoint::DuringRestoreCleanup(row.id, k))
                    });
                    if rep.stopped {
                        return Err(QuarantineError::Interrupted);
                    }
                    ledger::set_restored(conn, row.id, now, renamed_to.as_deref(), (!rep.complete()).then_some(note::VAULT_COPY_LEFT))?;
                }
                Err(_) => {
                    ledger::set_restored(conn, row.id, now, renamed_to.as_deref(), Some(note::VAULT_COPY_LEFT))?;
                }
            }
            Ok(LedgerState::Restored)
        }
        (false, false) => {
            ledger::set_note(conn, row.id, Some(note::UNRESOLVED))?;
            Ok(LedgerState::SourceRemoved)
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn restore_names() {
        assert_eq!(restore_name("보고서.docx", false, 1), "보고서 (복원 1).docx");
        assert_eq!(restore_name("a.tar.gz", false, 2), "a.tar (복원 2).gz");
        assert_eq!(restore_name(".env", false, 1), ".env (복원 1)");
        assert_eq!(restore_name("node_modules", true, 1), "node_modules (복원 1)");
        assert_eq!(restore_name("v1.2", true, 3), "v1.2 (복원 3)", "폴더는 확장자를 나누지 않는다");
    }
}
