//! 격리 이동 (F-03.8, MASTERPLAN-R3 D-8). 순서는 언제나 **기록 먼저**:
//!
//! 1. `moving` 행 커밋(`ledger::begin_move` — 격리 경로 = `<보관함 볼륨 GUID 경로>\<YYYYMMDD>\<ledger_id>\payload\<이름>`)
//! 2. 항목 폴더 + 사이드카(이동 전)
//! 3. 같은 볼륨 = 원자적 이름 바꾸기 → 격리본 해시 → `source_removed`(해시가 실패하면 덮어쓰지 않는 이름 바꾸기로 원래
//!    자리에 되돌리고 `failed` + `move_failed` — 되돌리지 못할 때만 `moving` + `unresolved`)
//!    다른 볼륨(또는 시험 주입 복사 방식) = 덮어쓰지 않는 복사 → 두 사본을 해시해 같으면 `verified`(증서
//!    `VerifiedDuplicateProof`) → 확인된 원본 제거(`remove_verified_duplicate`) → `source_removed`
//!
//! 어느 경계에서 멈춰도 원본은 남거나(이동 전·복사 중) 격리본이 해시로 확인된 뒤에만 사라진다. 실패한 복사의 부분 사본은
//! **지우지 않는다**(`failed` + `partial_copy`/`copy_failed` — "원장 불일치" 상세의 "불완전한 사본", 사용자가 비우기로 정리).
//!
//! 이 파일의 `remove_verified_duplicate` 호출은 격리 뒤 원본 제거(이어하기·[남은 원본 다시 정리] 포함)뿐이다(D-9 ④).

use super::ledger::{self, LedgerRow, NewEntry, note};
use super::sidecar::{self, Method, Sidecar};
use super::vault::Vault;
use super::{QuarantineError, QuarantineOptions, fault, log_event};
use crate::storage::fault::FaultPoint;
use crate::storage::fsops::r#move::{copy_moved, rename_moved, undo_rename};
use crate::storage::fsops::read::{self, Visit, WalkEvent};
use crate::storage::fsops::remove::{self, ProofError, VerifiedDuplicateProof, remove_verified_duplicate};
use crate::storage::fsops::{FsError, verbatim_path, volume};
use crate::storage::pathguard::NormPath;
use crate::storage::types::LedgerState;
use rusqlite::Connection;
use std::path::{Path, PathBuf};

/// 격리 요청.
#[derive(Clone, Copy, Debug)]
pub struct MoveRequest<'a> {
    /// `cleanup_items.id`(실행에서 온 것) — 원장 `item_id`
    pub item_id: Option<i64>,
    /// 정규화하고 경계를 통과한 원본
    pub source: &'a NormPath,
    /// 스캔이 잰 크기(원장 첫 값 — 해시 뒤 실제 바이트로 바뀐다)
    pub size_bytes: i64,
}

/// 격리 결과.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct MoveOutcome {
    pub ledger_id: i64,
    pub state: LedgerState,
    pub same_volume: bool,
    pub method: Method,
    /// 해시가 읽은 바이트(옮긴 양)
    pub bytes: u64,
    pub note: Option<&'static str>,
}

fn sidecar_of(row: &LedgerRow, method: Method, hash: Option<&str>) -> Sidecar {
    Sidecar {
        ledger_id: row.id,
        original_path: row.original_path.clone(),
        moved_at_ms: row.moved_at_ms,
        hash_kind: row.hash_kind.map_or_else(String::new, |k| k.as_str().to_owned()),
        content_hash: hash.map(str::to_owned),
        volume_id: row.quarantine_volume_id.clone().unwrap_or_default(),
        method: Some(method),
        is_directory: row.is_directory,
    }
}

/// 항목 하나를 격리한다. 잠금 탐침·재검증은 호출자(`exec`)가 먼저 한다.
pub fn quarantine_item(
    conn: &Connection,
    vault: &Vault,
    req: MoveRequest<'_>,
    opts: &QuarantineOptions<'_>,
    now: i64,
) -> Result<MoveOutcome, QuarantineError> {
    let src = req.source;
    if vault.root().is_within(src) || src.is_within(vault.root()) {
        return Err(QuarantineError::Fs(FsError::Refused("vault_overlap")));
    }
    let info = read::stat_no_follow(src.as_path())?;
    if info.is_name_surrogate() {
        return Err(QuarantineError::Fs(FsError::Refused("reparse_inside")));
    }
    if info.is_cloud_placeholder() {
        return Err(QuarantineError::Fs(FsError::Refused("cloud_placeholder")));
    }
    let src_vol = volume::volume_id_of_path(src.as_path())?;
    let same_volume = volume::canonical_volume_id(&src_vol).unwrap_or(src_vol) == *vault.volume_id();
    let method = if same_volume && !opts.force_copy { Method::Rename } else { Method::Copy };
    let entry = NewEntry {
        item_id: req.item_id,
        original: src.as_path(),
        original_id: info.file_id,
        is_directory: info.is_directory,
        size_bytes: req.size_bytes,
        same_volume,
        vault_volume_root: vault.volume_root(),
        volume_id: vault.volume_id(),
        moved_at_ms: now,
        retention_until_ms: now.saturating_add(opts.retention_ms),
        name: src.file_name(),
    };
    let (row, ticket) = ledger::begin_move(conn, &entry)?;
    let id = row.id;
    fault(opts, FaultPoint::LedgerMovingCommitted(id))?;
    let item_dir = row.item_dir().ok_or(QuarantineError::State)?;
    let prepared = verbatim_path(&item_dir.join("payload"))
        .and_then(|p| std::fs::create_dir_all(&p).map_err(|e| FsError::os("CreateDirectoryW", i64::from(e.raw_os_error().unwrap_or(0)))))
        .map_err(QuarantineError::Fs)
        .and_then(|()| sidecar::write_new(&item_dir, &sidecar_of(&row, method, None)));
    if let Err(e) = prepared {
        ledger::set_failed(conn, id, note::MOVE_FAILED)?;
        return Err(e);
    }
    fault(opts, FaultPoint::AfterSidecar(id))?;
    let payload = row.payload_path();
    match method {
        Method::Rename => {
            let renamed = match rename_moved(&ticket) {
                Ok(r) => r,
                Err(e) => {
                    ledger::set_failed(conn, id, note::MOVE_FAILED)?;
                    return Err(QuarantineError::Fs(e));
                }
            };
            fault(opts, FaultPoint::AfterRenameOs(id))?;
            let hash = match hash_after_rename(&payload, row.is_directory, id, opts) {
                Ok(h) => h,
                Err(e) => {
                    // 격리본을 확인하지 못했다 — 원본을 제자리로 되돌린다(덮어쓰지 않음, 같은 볼륨). 되돌리지 못하면(그사이
                    // 원위치에 무엇이 생김 등) 격리본은 보관함에 그대로 두고 `unresolved` 로 보인다.
                    if undo_rename(&ticket).is_ok() {
                        ledger::set_failed(conn, id, note::MOVE_FAILED)?;
                    } else {
                        let _ = ledger::set_note(conn, id, Some(note::UNRESOLVED));
                    }
                    return Err(QuarantineError::Fs(e));
                }
            };
            let code = (!renamed.same_object).then_some(note::MOVED_OBJECT_CHANGED);
            ledger::set_source_removed(conn, id, Some((&hash.hex, hash.kind, hash.bytes)), code)?;
            let _ = sidecar::update(&item_dir, &sidecar_of(&row, method, Some(&hash.hex)));
            log_event(conn, "moved", same_volume, id, now);
            Ok(MoveOutcome { ledger_id: id, state: LedgerState::SourceRemoved, same_volume, method, bytes: hash.bytes, note: code })
        }
        Method::Copy => {
            let copied = copy_moved(&ticket, &mut |k| !crate::storage::fault::hit(opts.fault, FaultPoint::DuringCopy(id, k)));
            match copied {
                Ok(_) => {}
                Err(FsError::Cancelled) => return Err(QuarantineError::Interrupted),
                Err(e) => {
                    ledger::set_failed(conn, id, note::COPY_FAILED)?;
                    return Err(QuarantineError::Fs(e));
                }
            }
            let (proof, hash) =
                match VerifiedDuplicateProof::after_hash_match(id, src.as_path(), &payload, row.is_directory, None, &mut |_| true) {
                    Ok(x) => x,
                    Err(ProofError::HashMismatch) => {
                        ledger::set_failed(conn, id, note::HASH_MISMATCH)?;
                        return Err(QuarantineError::HashMismatch);
                    }
                    Err(e) => {
                        ledger::set_failed(conn, id, note::COPY_FAILED)?;
                        return Err(QuarantineError::Proof(e));
                    }
                };
            fault(opts, FaultPoint::AfterHash(id))?;
            ledger::set_verified(conn, id, &hash.hex, hash.kind, hash.bytes)?;
            let _ = sidecar::update(&item_dir, &sidecar_of(&row, method, Some(&hash.hex)));
            fault(opts, FaultPoint::AfterVerified(id))?;
            let state = finish_source_removal(conn, id, proof, opts)?;
            log_event(conn, "moved", same_volume, id, now);
            let note = (state == LedgerState::Verified).then_some(note::SOURCE_REMOVE_PARTIAL);
            Ok(MoveOutcome { ledger_id: id, state, same_volume, method, bytes: hash.bytes, note })
        }
    }
}

/// 같은 볼륨 이름 바꾸기 뒤 격리본 해시(격리 이동·재시작 복구 공용). 시험 훅 `HashAfterRename` 이 참이면 읽기 오류(접근 거부)로
/// 실패한 것으로 한다.
pub(crate) fn hash_after_rename(
    payload: &Path,
    is_dir: bool,
    id: i64,
    opts: &QuarantineOptions<'_>,
) -> Result<remove::HashRecord, FsError> {
    if crate::storage::fault::hit(opts.fault, FaultPoint::HashAfterRename(id)) {
        return Err(FsError::os("ReadFile", crate::storage::fsops::ERROR_ACCESS_DENIED));
    }
    remove::hash_path(payload, is_dir, &mut |_| true)
}

/// 확인된 원본 제거 → `source_removed`(다 지움) 또는 `verified` + `source_remove_partial`(남음).
fn finish_source_removal(
    conn: &Connection,
    id: i64,
    proof: VerifiedDuplicateProof,
    opts: &QuarantineOptions<'_>,
) -> Result<LedgerState, QuarantineError> {
    let rep = remove_verified_duplicate(proof, &mut |k| !crate::storage::fault::hit(opts.fault, FaultPoint::DuringSourceRemove(id, k)));
    if rep.stopped {
        return Err(QuarantineError::Interrupted);
    }
    fault(opts, FaultPoint::AfterSourceRemoveOs(id))?;
    if rep.complete() {
        ledger::set_source_removed(conn, id, None, None)?;
        Ok(LedgerState::SourceRemoved)
    } else {
        ledger::set_note(conn, id, Some(note::SOURCE_REMOVE_PARTIAL))?;
        Ok(LedgerState::Verified)
    }
}

/// 재시작 복구(D-8 "verified, 원본 그대로"): 원본과 격리본을 다시 해시해 원장 해시와 같으면 원본 제거를 이어 한다. 다르면
/// 지우지 않고 메모만(폴더 = 일부 제거 중단 `source_remove_partial`, 파일 = 내용 바뀜 `source_changed`).
pub fn resume_source_removal(conn: &Connection, row: &LedgerRow, opts: &QuarantineOptions<'_>) -> Result<LedgerState, QuarantineError> {
    if row.state != Some(LedgerState::Verified) {
        return Err(QuarantineError::State);
    }
    let original = PathBuf::from(&row.original_path);
    match VerifiedDuplicateProof::after_hash_match(
        row.id,
        &original,
        &row.payload_path(),
        row.is_directory,
        row.content_hash.as_deref(),
        &mut |_| true,
    ) {
        Ok((proof, _)) => finish_source_removal(conn, row.id, proof, opts),
        Err(_) => {
            let code = if row.is_directory { note::SOURCE_REMOVE_PARTIAL } else { note::SOURCE_CHANGED };
            ledger::set_note(conn, row.id, Some(code))?;
            Ok(LedgerState::Verified)
        }
    }
}

/// [남은 원본 다시 정리](D-8 `source_remove_partial` 의 나가는 길): 원본 쪽에 남은 **파일마다** 보관함의 같은 상대 경로
/// 파일과 해시가 같을 때만 그 파일을 지운다(다르거나 보관함에 없으면 남긴다). 남은 파일이 없으면 `source_removed`.
/// 빈 폴더는 남을 수 있다(증서는 파일 단위로만 만든다 — 보고 건수).
pub fn retry_source_removal(conn: &Connection, ledger_id: i64, opts: &QuarantineOptions<'_>) -> Result<RetryReport, QuarantineError> {
    let row = ledger::get(conn, ledger_id)?.ok_or(QuarantineError::NotFound)?;
    if row.state != Some(LedgerState::Verified) {
        return Err(QuarantineError::State);
    }
    let original = PathBuf::from(&row.original_path);
    let payload = row.payload_path();
    let mut rep = RetryReport::default();
    if !row.is_directory {
        return match resume_source_removal(conn, &row, opts)? {
            LedgerState::SourceRemoved => {
                rep.removed = 1;
                rep.state = LedgerState::SourceRemoved;
                Ok(rep)
            }
            s => {
                rep.kept = 1;
                rep.state = s;
                Ok(rep)
            }
        };
    }
    let mut files: Vec<PathBuf> = Vec::new();
    match read::walk(&original, &mut |ev| {
        if let WalkEvent::Entry { path, entry, .. } = ev {
            if entry.is_name_surrogate() || entry.is_cloud_placeholder() {
                return Visit::Skip;
            }
            if !entry.is_dir() {
                files.push(path.to_path_buf());
            }
        }
        Visit::Descend
    }) {
        Ok(_) => {}
        Err(e) if e.is_not_found() => {}
        Err(e) => return Err(QuarantineError::Fs(e)),
    }
    for f in files {
        let Ok(rel) = f.strip_prefix(&original) else { continue };
        let counterpart: PathBuf = payload.join(rel);
        match VerifiedDuplicateProof::after_hash_match(row.id, &f, &counterpart, false, None, &mut |_| true) {
            Ok((proof, _)) => {
                let r = remove_verified_duplicate(proof, &mut |_| true);
                if r.complete() { rep.removed += 1 } else { rep.kept += 1 }
            }
            Err(_) => rep.kept += 1,
        }
    }
    rep.state = if rep.kept == 0 {
        ledger::set_source_removed(conn, row.id, None, None)?;
        LedgerState::SourceRemoved
    } else {
        LedgerState::Verified
    };
    Ok(rep)
}

/// [남은 원본 다시 정리] 결과.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct RetryReport {
    pub removed: u64,
    pub kept: u64,
    pub state: LedgerState,
}

impl Default for RetryReport {
    fn default() -> Self {
        RetryReport { removed: 0, kept: 0, state: LedgerState::Verified }
    }
}

/// 원본이 있는가(재시작 복구 판정용 — 따라가지 않고 본다).
pub(crate) fn exists_no_follow(p: &Path) -> bool {
    read::stat_no_follow(p).is_ok()
}
