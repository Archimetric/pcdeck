//! 삭제 호출의 **유일한 위치** (MASTERPLAN-R3 §0 "삭제 호출 위치", D-6 ④, D-7, D-9 ①).
//!
//! 공개 함수는 셋뿐이고 각자 증서를 **소유권으로** 받는다(복제·돌려쓰기 불가):
//!
//! | 함수 | 증서 | 증서를 만드는 곳(정리 경로 검사기 ④) | 지우는 것 |
//! |---|---|---|---|
//! | [`remove_regenerable`] | [`RegenerableProof`] | `storage/rules.rs` 의 `prove_regenerable` | §3.4.1 A 규칙 항목 안의 경과일 넘은 파일(+ 비게 된 폴더) |
//! | [`remove_verified_duplicate`] | [`VerifiedDuplicateProof`] | `quarantine/{move,restore}.rs` 가 [`VerifiedDuplicateProof::after_hash_match`] 로 | 해시가 같음을 확인한 사본의 한쪽(격리 뒤 원본 / 복원 뒤 격리본) |
//! | [`purge_quarantined`] | [`PurgeProof`] | `quarantine/purge.rs` 가 [`PurgeProof::confirmed`] 로 | 격리 항목 폴더 하나(사용자가 확인 문구를 입력한 것) |
//!
//! 지우는 방법(D-6 ④): 우리가 직접 걷는다(반복 스택, 재귀 없음). 파일·폴더마다 **따라가지 않고**(`FILE_FLAG_OPEN_REPARSE_POINT`)
//! `DELETE` 접근으로 열어 그 핸들에서 ① 이름 대리 재분석 지점·클라우드 자리표시자가 아님 ② 최종 경로가 증서의 항목 안
//! (`GetFinalPathNameByHandleW` — 미리보기 뒤 정션이 바뀌어 다른 곳을 가리키면 거부) ③ 규칙(경과일·해시 시각 뒤에 바뀌지
//! 않음)을 확인한 뒤 같은 핸들로 처분 표시를 한다. 폴더는 들어가기 전에 매번 따라가지 않고 열어 이름 대리가 아님을 다시
//! 본다. 비어 있지 않은 폴더는 지우지 않는다(`ERROR_DIR_NOT_EMPTY` → 남김). 재귀 삭제 함수·셸 삭제·휴지통 API 는 쓰지 않는다.
//!
//! 공식 문서 대조(learn.microsoft.com, 2026-11-12 — 보고 evidence 표):
//! - `SetFileInformationByHandle(FileDispositionInfoEx)` + `FILE_DISPOSITION_INFO_EX.Flags` = `DELETE`(0x1) | `POSIX_SEMANTICS`(0x2)
//!   | `IGNORE_READONLY_ATTRIBUTE`(0x10) (값: ntddk `FILE_DISPOSITION_INFORMATION_EX`). 핸들에 `DELETE` 접근 필요. POSIX
//!   = 핸들을 닫는 즉시 이름이 사라진다(다른 프로그램이 이미 연 핸들은 계속 읽고 쓸 수 있다) — 그래서 부모 폴더가 바로
//!   비어 지울 수 있다. 문서가 이 플래그들의 최소 빌드를 적지 않으므로 **실행 중 판정**: `ERROR_INVALID_PARAMETER`·
//!   `ERROR_NOT_SUPPORTED`·`ERROR_INVALID_FUNCTION`(FAT·exFAT·옛 빌드)이면 `FileDispositionInfo`(`DeleteFile=TRUE`, 닫을 때 삭제)로
//!   대신하고, 읽기 전용이면 `attrs.rs` 로 그 속성만 끈다(MASTERPLAN-R3 §5 대체 경로 — 같은 파일 안).
//! - `FILE_DISPOSITION_INFO.DeleteFile`: `FILE_FLAG_DELETE_ON_CLOSE` 로 연 핸들에는 효과 없음 — 그 플래그는 쓰지 않는다.
//! - `STATUS_CANNOT_DELETE`(→ `ERROR_ACCESS_DENIED`) = 읽기 전용이거나 매핑된 보기가 있음.

use super::hash;
use super::read::{self, FileId, HandleInfo};
use super::{
    ERROR_DIR_NOT_EMPTY, ERROR_INVALID_FUNCTION, ERROR_INVALID_PARAMETER, ERROR_NOT_SUPPORTED, FsError, attrs, open_no_follow,
};
use crate::collector::os::OwnedHandle;
use crate::storage::rules::RegenerableProof;
use crate::storage::types::HashKind;
use std::fmt;
use std::path::{Path, PathBuf};
use windows::Win32::Foundation::HANDLE;
use windows::Win32::Storage::FileSystem::{
    FILE_DISPOSITION_FLAG_DELETE, FILE_DISPOSITION_FLAG_IGNORE_READONLY_ATTRIBUTE, FILE_DISPOSITION_FLAG_POSIX_SEMANTICS,
    FILE_DISPOSITION_INFO, FILE_DISPOSITION_INFO_EX, FILE_DISPOSITION_INFO_EX_FLAGS, FILE_READ_ATTRIBUTES, FILE_WRITE_ATTRIBUTES, FileDispositionInfo,
    FileDispositionInfoEx, SetFileInformationByHandle,
};

const DELETE_ACCESS: u32 = 0x0001_0000;

/// 영구 비우기 확인 문구의 한국어 원문(F-03.10). 증서는 이 글자로만 만든다 — 사용자가 입력한 글자(지금 언어 또는 한국어)는 비우기 입구
/// (`quarantine::purge::accept_confirm_text`)가 이 원문으로 바꿔 넘긴다. 원본 = 문구 표 `quarantine.purge_confirm`.
pub const PURGE_CONFIRM_TEXT: &str = crate::i18n::table::resp_storage::PURGE_CONFIRM.ko;

// ---------------------------------------------------------------- 증서 2종 (RegenerableProof 는 rules.rs)

/// 증서를 만들지 못한 이유(짧은 코드 — 경로 없음).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ProofError {
    /// 두 사본의 해시가 다르다(또는 원장에 적힌 해시와 다르다)
    HashMismatch,
    /// 해시를 계산할 수 없었다(재분석 지점·자리표시자·OS 오류)
    Hash(FsError),
    /// 확인 문구가 다르다
    ConfirmText,
    /// 원장 상태가 비우기 대상이 아니다
    State,
    /// 항목 폴더 모양이 `<보관함>\<YYYYMMDD>\<ledger_id>` 가 아니다
    ItemDirShape,
}

impl fmt::Display for ProofError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            ProofError::HashMismatch => f.write_str("proof refused (hash_mismatch)"),
            ProofError::Hash(e) => write!(f, "proof refused (hash: {e})"),
            ProofError::ConfirmText => f.write_str("proof refused (confirm_text)"),
            ProofError::State => f.write_str("proof refused (state)"),
            ProofError::ItemDirShape => f.write_str("proof refused (item_dir_shape)"),
        }
    }
}

impl std::error::Error for ProofError {}

/// 해시 계산 결과(증서와 함께 돌려준다 — 원장 `content_hash`·`size_bytes` 에 쓴다).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct HashRecord {
    pub kind: HashKind,
    /// SHA-256 소문자 16진
    pub hex: String,
    /// 해시가 읽은 바이트 수(폴더 = 파일 합계)
    pub bytes: u64,
}

/// 경로 하나의 해시(파일 = SHA-256, 폴더 = 목록 해시). 재분석 지점·자리표시자는 거부(내려받지 않음 — fsops::hash).
pub(crate) fn hash_path(path: &Path, is_dir: bool, progress: hash::Progress<'_>) -> Result<HashRecord, FsError> {
    if is_dir {
        let m = hash::dir_manifest(path, progress)?;
        Ok(HashRecord { kind: HashKind::DirManifestSha256, hex: hash::hex(&m.sha256), bytes: m.bytes })
    } else {
        let d = hash::hash_file(path, progress)?;
        Ok(HashRecord { kind: HashKind::FileSha256, hex: hash::hex(&d.sha256), bytes: d.size })
    }
}

/// 해시가 같은 사본의 한쪽을 지워도 된다는 증서. 만드는 길은 [`VerifiedDuplicateProof::after_hash_match`] 하나 — 지울 쪽과
/// 남길 쪽을 **이 함수가 직접** 해시해 같을 때만(그리고 원장 해시가 있으면 그것과도 같을 때만) 만든다.
#[must_use = "증서는 remove_verified_duplicate 에 넘겨야 의미가 있다"]
pub struct VerifiedDuplicateProof {
    ledger_id: i64,
    target: PathBuf,
    target_id: FileId,
    is_dir: bool,
    /// 해시를 시작한 시각 — 이 뒤에 수정된 파일은 지우지 않는다(해시 뒤 바뀐 내용 보호)
    hashed_at_ms: i64,
}

impl fmt::Debug for VerifiedDuplicateProof {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("VerifiedDuplicateProof").field("ledger_id", &self.ledger_id).field("is_dir", &self.is_dir).finish()
    }
}

impl VerifiedDuplicateProof {
    /// `keep`(남길 사본)과 `remove_target`(지울 사본)을 해시해 같으면 증서를 만든다. `expected` 가 있으면 그것과도 같아야
    /// 한다(원장 `content_hash`). 지울 쪽의 파일 ID 를 묶는다. 경로는 `\\?\` 로 바꿀 수 있는 모양(보통 경로·볼륨 GUID 경로).
    pub(crate) fn after_hash_match(
        ledger_id: i64,
        remove_target: &Path,
        keep: &Path,
        is_dir: bool,
        expected: Option<&str>,
        progress: hash::Progress<'_>,
    ) -> Result<(VerifiedDuplicateProof, HashRecord), ProofError> {
        let hashed_at_ms = crate::now_ms();
        let kept = hash_path(keep, is_dir, &mut *progress).map_err(ProofError::Hash)?;
        let target = hash_path(remove_target, is_dir, &mut *progress).map_err(ProofError::Hash)?;
        if kept.hex != target.hex || kept.kind != target.kind || expected.is_some_and(|e| e != kept.hex) {
            return Err(ProofError::HashMismatch);
        }
        let info = read::stat_no_follow(remove_target).map_err(ProofError::Hash)?;
        if info.is_name_surrogate() || info.is_directory != is_dir {
            return Err(ProofError::Hash(FsError::Refused("target_changed")));
        }
        Ok((
            VerifiedDuplicateProof { ledger_id, target: remove_target.to_path_buf(), target_id: info.file_id, is_dir, hashed_at_ms },
            kept,
        ))
    }

    pub fn ledger_id(&self) -> i64 {
        self.ledger_id
    }

    pub fn hashed_at_ms(&self) -> i64 {
        self.hashed_at_ms
    }
}

/// 격리 항목 폴더 하나를 영구 삭제해도 된다는 증서. 만드는 길은 [`PurgeProof::confirmed`] 하나(확인 문구 일치 + 원장 상태
/// + 항목 폴더 모양). 미리보기 토큰 검사는 그 호출자(`quarantine/purge.rs`)가 먼저 한다.
#[must_use = "증서는 purge_quarantined 에 넘겨야 의미가 있다"]
pub struct PurgeProof {
    ledger_id: i64,
    item_dir: PathBuf,
    item_dir_id: FileId,
}

impl fmt::Debug for PurgeProof {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("PurgeProof").field("ledger_id", &self.ledger_id).finish()
    }
}

impl PurgeProof {
    /// `confirm_text` 가 [`PURGE_CONFIRM_TEXT`] 와 같고, `state_allows_purge`(호출자가 원장 행에서 판정 — `source_removed`
    /// 또는 불완전한 사본이 남은 `failed`)가 참이고, `item_dir` 의 마지막 두 조각이 `<YYYYMMDD>\<ledger_id>` 이며 이름 대리
    /// 재분석 지점이 아닌 폴더일 때만.
    pub(crate) fn confirmed(
        ledger_id: i64,
        item_dir: &Path,
        confirm_text: &str,
        state_allows_purge: bool,
    ) -> Result<PurgeProof, ProofError> {
        if confirm_text != PURGE_CONFIRM_TEXT {
            return Err(ProofError::ConfirmText);
        }
        if !state_allows_purge {
            return Err(ProofError::State);
        }
        let name_ok = item_dir.file_name().and_then(|n| n.to_str()) == Some(ledger_id.to_string().as_str());
        let date_ok = item_dir
            .parent()
            .and_then(|p| p.file_name())
            .and_then(|n| n.to_str())
            .is_some_and(|d| d.len() == 8 && d.bytes().all(|b| b.is_ascii_digit()));
        if !name_ok || !date_ok {
            return Err(ProofError::ItemDirShape);
        }
        let info = read::stat_no_follow(item_dir).map_err(ProofError::Hash)?;
        if info.is_name_surrogate() || !info.is_directory {
            return Err(ProofError::ItemDirShape);
        }
        Ok(PurgeProof { ledger_id, item_dir: item_dir.to_path_buf(), item_dir_id: info.file_id })
    }

    pub fn ledger_id(&self) -> i64 {
        self.ledger_id
    }
}

// ---------------------------------------------------------------- 결과

/// 지우기 결과(경로 없음 — 건수만).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct RemoveReport {
    pub files_removed: u64,
    pub dirs_removed: u64,
    /// 지운 파일의 논리 크기 합
    pub bytes_removed: u64,
    /// 다른 프로그램이 열어 두어(공유 위반) 남긴 파일
    pub locked: u64,
    /// 규칙상 남긴 파일(경과일 미달·해시 뒤 수정됨)
    pub kept: u64,
    /// 이름 대리 재분석 지점·클라우드 자리표시자·최종 경로가 항목 밖이라 손대지 않은 것
    pub refused: u64,
    pub access_denied: u64,
    pub other_errors: u64,
    /// 비어 있지 않아 남긴 폴더
    pub dirs_kept: u64,
    /// 항목 자신(루트)을 지웠다
    pub root_removed: bool,
    /// 시작 전 대상이 증서와 다르거나(파일 ID·종류) 사라져 아무것도 하지 않았다
    pub root_mismatch: bool,
    pub root_missing: bool,
    /// 진행 콜백이 멈췄다(취소·시험 중단)
    pub stopped: bool,
    /// 처분 플래그 대체 경로(`FileDispositionInfo`)를 쓴 횟수
    pub fallback_used: u64,
}

impl RemoveReport {
    /// 남은 것이 하나도 없다(루트까지 지웠다).
    pub fn complete(&self) -> bool {
        self.root_removed
    }
}

/// 진행 콜백 — 지금까지 지운 파일 수를 받고 `false` 면 멈춘다.
pub type Step<'a> = &'a mut dyn FnMut(u64) -> bool;

// ---------------------------------------------------------------- 공개 함수 3개

/// 재생성물 직접 삭제(§3.4.1 A). 파일마다 증서의 경과일 판정([`RegenerableProof::file_old_enough`])을 다시 보고 넘은 것만
/// 지운다. 캐시 규칙(파일마다 경과일)은 항목 폴더 자체는 남기고(도구가 다시 쓴다), `user_temp` 항목은 비면 폴더까지 지운다.
pub fn remove_regenerable(proof: RegenerableProof, step: Step<'_>) -> RemoveReport {
    let keep_root = proof.per_file_age();
    let target = proof.path().as_path().to_path_buf();
    remove_tree(&target, proof.file_id(), proof.is_directory(), keep_root, &|info: &HandleInfo| proof.file_old_enough(info.last_write_ms), step)
}

/// 해시가 같음을 확인한 사본의 한쪽을 지운다. 해시를 시작한 시각 뒤에 수정·생성되었거나 이름이 바뀐(옮겨 들어온) 파일은
/// 지우지 않는다 — 수정 시각만 보면 이동·복사가 보존한 옛 수정 시각 때문에 해시 뒤 들어온 파일(보관함 사본에 없음)까지
/// 지운다. 남으면 부분 제거(호출자가 `source_remove_partial` 로 표시).
pub fn remove_verified_duplicate(proof: VerifiedDuplicateProof, step: Step<'_>) -> RemoveReport {
    let cutoff = proof.hashed_at_ms;
    remove_tree(&proof.target, proof.target_id, proof.is_dir, false, &|info: &HandleInfo| unchanged_since(info, cutoff), step)
}

/// 해시 시작 시각(`cutoff`) 뒤로 수정·속성/이름 변경·생성이 하나도 없는가.
fn unchanged_since(info: &HandleInfo, cutoff: i64) -> bool {
    info.last_write_ms <= cutoff && info.change_ms <= cutoff && info.creation_ms <= cutoff
}

/// 격리 항목 폴더 하나(`payload\…` + 사이드카)를 영구 삭제한다. 되돌릴 수 없다(F-03.10).
pub fn purge_quarantined(proof: PurgeProof, step: Step<'_>) -> RemoveReport {
    remove_tree(&proof.item_dir, proof.item_dir_id, true, false, &|_: &HandleInfo| true, step)
}

// ---------------------------------------------------------------- 걷기·처분

enum FileOutcome {
    Removed(u64, bool),
    Locked,
    Kept,
    Refused,
    Gone,
    Denied,
    Error,
}

fn lower(s: &str) -> String {
    s.to_lowercase()
}

/// 최종 경로가 `prefix` 자신이거나 그 안인가(소문자 비교).
fn within(final_lower: &str, prefix: &str) -> bool {
    final_lower == prefix || (final_lower.starts_with(prefix) && final_lower.as_bytes().get(prefix.len()) == Some(&b'\\'))
}

fn remove_tree(
    root: &Path,
    root_id: FileId,
    root_is_dir: bool,
    keep_root: bool,
    deletable: &dyn Fn(&HandleInfo) -> bool,
    step: Step<'_>,
) -> RemoveReport {
    let mut r = RemoveReport::default();
    // 루트를 따라가지 않고 열어 증서의 대상과 같은지 본다.
    let root_h = match open_no_follow(root, DELETE_ACCESS | FILE_READ_ATTRIBUTES.0) {
        Ok(h) => h,
        Err(e) if e.is_not_found() => {
            r.root_missing = true;
            return r;
        }
        Err(e) if e.is_sharing_violation() => {
            r.locked += 1;
            return r;
        }
        Err(e) if e.is_access_denied() => {
            r.access_denied += 1;
            return r;
        }
        Err(_) => {
            r.other_errors += 1;
            return r;
        }
    };
    let info = match read::info_by_handle(root_h.0) {
        Ok(i) => i,
        Err(_) => {
            r.other_errors += 1;
            return r;
        }
    };
    if info.file_id != root_id || info.is_directory != root_is_dir || info.is_name_surrogate() || info.is_cloud_placeholder() {
        r.root_mismatch = true;
        return r;
    }
    let prefix = match read::final_path_guid(root_h.0) {
        Ok(p) => lower(&p),
        Err(_) => {
            r.other_errors += 1;
            return r;
        }
    };
    if !root_is_dir {
        drop(root_h);
        // 다시 연 것이 증서의 그 파일인지 파일 ID 로 한 번 더 본다(닫고 다시 여는 틈에 같은 이름으로 바뀌어 들어온 파일 거부).
        match delete_file(root, &prefix, deletable, Some(root_id)) {
            FileOutcome::Removed(bytes, fb) => {
                r.files_removed += 1;
                r.bytes_removed += bytes;
                r.fallback_used += u64::from(fb);
                r.root_removed = true;
                if !step(r.files_removed) {
                    r.stopped = true;
                }
            }
            other => tally(&mut r, other),
        }
        return r;
    }
    drop(root_h);
    // 폴더: (경로, 펼쳤나) 스택 — 펼친 폴더는 자식을 다 처리한 뒤 비었으면 지운다.
    let mut stack: Vec<(PathBuf, bool)> = vec![(root.to_path_buf(), false)];
    while let Some((dir, expanded)) = stack.pop() {
        let is_root = stack.is_empty() && dir.as_path() == root;
        if expanded {
            if is_root && keep_root {
                continue;
            }
            match delete_dir(&dir, &prefix) {
                Ok(true) => {
                    r.dirs_removed += 1;
                    if is_root {
                        r.root_removed = true;
                    }
                }
                Ok(false) => r.dirs_kept += 1,
                Err(o) => tally(&mut r, o),
            }
            continue;
        }
        // 들어가기 전에 다시 따라가지 않고 열어 본다(미리보기 뒤 정션 교체 반증). 루트는 증서의 파일 ID 와도 같아야 한다.
        match read::stat_no_follow(&dir) {
            Ok(i) if i.is_name_surrogate() || i.is_cloud_placeholder() => {
                r.refused += 1;
                continue;
            }
            Ok(i) if !i.is_directory => {
                r.refused += 1;
                continue;
            }
            Ok(i) if is_root && i.file_id != root_id => {
                r.root_mismatch = true;
                return r;
            }
            Ok(_) => {}
            Err(e) if e.is_not_found() => continue,
            Err(_) => {
                r.other_errors += 1;
                continue;
            }
        }
        stack.push((dir.clone(), true));
        let mut children: Vec<read::DirEntry> = Vec::new();
        let listed = read::list_dir(&dir, &mut |e| {
            children.push(e);
            std::ops::ControlFlow::Continue(())
        });
        if listed.is_err() {
            r.other_errors += 1;
            continue;
        }
        for e in children {
            let child = dir.join(&e.name);
            if e.is_name_surrogate() || e.is_cloud_placeholder() {
                r.refused += 1;
                continue;
            }
            if e.is_dir() {
                stack.push((child, false));
                continue;
            }
            match delete_file(&child, &prefix, deletable, None) {
                FileOutcome::Removed(bytes, fb) => {
                    r.files_removed += 1;
                    r.bytes_removed += bytes;
                    r.fallback_used += u64::from(fb);
                    if !step(r.files_removed) {
                        r.stopped = true;
                        return r;
                    }
                }
                other => tally(&mut r, other),
            }
        }
    }
    r
}

fn tally(r: &mut RemoveReport, o: FileOutcome) {
    match o {
        FileOutcome::Removed(..) | FileOutcome::Gone => {}
        FileOutcome::Locked => r.locked += 1,
        FileOutcome::Kept => r.kept += 1,
        FileOutcome::Refused => r.refused += 1,
        FileOutcome::Denied => r.access_denied += 1,
        FileOutcome::Error => r.other_errors += 1,
    }
}

fn open_err(e: &FsError) -> FileOutcome {
    if e.is_sharing_violation() {
        FileOutcome::Locked
    } else if e.is_not_found() {
        FileOutcome::Gone
    } else if e.is_access_denied() {
        FileOutcome::Denied
    } else {
        FileOutcome::Error
    }
}

/// 파일 하나: 따라가지 않고 열고 → 확인 → 같은 핸들로 처분. `expected` 가 있으면(증서의 대상 파일 자신) 연 파일의 ID 가
/// 그것과 같아야 한다 — 다르면 손대지 않는다(`Refused`).
fn delete_file(path: &Path, prefix: &str, deletable: &dyn Fn(&HandleInfo) -> bool, expected: Option<FileId>) -> FileOutcome {
    let h = match open_no_follow(path, DELETE_ACCESS | FILE_READ_ATTRIBUTES.0) {
        Ok(h) => h,
        Err(e) => return open_err(&e),
    };
    let info = match read::info_by_handle(h.0) {
        Ok(i) => i,
        Err(_) => return FileOutcome::Error,
    };
    if info.is_name_surrogate() || info.is_cloud_placeholder() || info.is_directory {
        return FileOutcome::Refused;
    }
    if expected.is_some_and(|id| id != info.file_id) {
        return FileOutcome::Refused;
    }
    match read::final_path_guid(h.0) {
        Ok(fp) if within(&lower(&fp), prefix) => {}
        Ok(_) => return FileOutcome::Refused,
        Err(_) => return FileOutcome::Error,
    }
    if !deletable(&info) {
        return FileOutcome::Kept;
    }
    match dispose(&h, path, info.attributes) {
        Ok(fb) => FileOutcome::Removed(info.end_of_file, fb),
        Err(e) => open_err(&e),
    }
}

/// 빈 폴더 하나. `Ok(false)` = 비어 있지 않아 남김.
fn delete_dir(path: &Path, prefix: &str) -> Result<bool, FileOutcome> {
    let h = match open_no_follow(path, DELETE_ACCESS | FILE_READ_ATTRIBUTES.0) {
        Ok(h) => h,
        Err(e) => {
            return match open_err(&e) {
                FileOutcome::Gone => Ok(false),
                o => Err(o),
            };
        }
    };
    let info = read::info_by_handle(h.0).map_err(|_| FileOutcome::Error)?;
    if info.is_name_surrogate() || !info.is_directory {
        return Err(FileOutcome::Refused);
    }
    match read::final_path_guid(h.0) {
        Ok(fp) if within(&lower(&fp), prefix) => {}
        Ok(_) => return Err(FileOutcome::Refused),
        Err(_) => return Err(FileOutcome::Error),
    }
    match dispose(&h, path, info.attributes) {
        Ok(_) => Ok(true),
        Err(e) if e.code() == Some(ERROR_DIR_NOT_EMPTY) => Ok(false),
        Err(e) => Err(open_err(&e)),
    }
}

fn set_info<T>(h: HANDLE, class: windows::Win32::Storage::FileSystem::FILE_INFO_BY_HANDLE_CLASS, v: &T, api: &'static str) -> Result<(), FsError> {
    let size = u32::try_from(std::mem::size_of::<T>()).map_err(|_| FsError::os(api, 0))?;
    // SAFETY: h 는 DELETE 접근으로 연 유효한 핸들, v 는 class 가 요구하는 구조체 T 의 읽기 가능한 값, size 는 그 크기.
    unsafe { SetFileInformationByHandle(h, class, (v as *const T).cast(), size) }.map_err(|e| FsError::from_win(api, &e))
}

/// 처분 표시. 반환 = 대체 경로를 썼나.
fn dispose(h: &OwnedHandle, path: &Path, attributes: u32) -> Result<bool, FsError> {
    let ex = FILE_DISPOSITION_INFO_EX {
        Flags: FILE_DISPOSITION_INFO_EX_FLAGS(
            FILE_DISPOSITION_FLAG_DELETE.0 | FILE_DISPOSITION_FLAG_POSIX_SEMANTICS.0 | FILE_DISPOSITION_FLAG_IGNORE_READONLY_ATTRIBUTE.0,
        ),
    };
    match set_info(h.0, FileDispositionInfoEx, &ex, "SetFileInformationByHandle(FileDispositionInfoEx)") {
        Ok(()) => Ok(false),
        Err(e) if matches!(e.code(), Some(ERROR_INVALID_PARAMETER | ERROR_NOT_SUPPORTED | ERROR_INVALID_FUNCTION)) => {
            // 대체 경로: 읽기 전용만 끄고(attrs.rs) 고전 처분(닫을 때 삭제).
            if attributes & super::ATTR_READONLY != 0 {
                let wa = open_no_follow(path, FILE_WRITE_ATTRIBUTES.0 | FILE_READ_ATTRIBUTES.0)?;
                attrs::clear_readonly(wa.0, attributes)?;
            }
            set_info(h.0, FileDispositionInfo, &FILE_DISPOSITION_INFO { DeleteFile: true }, "SetFileInformationByHandle(FileDispositionInfo)")?;
            Ok(true)
        }
        Err(e) => Err(e),
    }
}

/// 시험 전용: `path` 에 고전 처분(닫을 때 삭제)을 건 핸들을 돌려준다. 쥐고 있는 동안 다른 열기는 삭제 대기로 접근 거부다.
/// D-9 ① 삭제 호출을 이 파일 밖에 두지 않으려고 여기에 둔다(R-045 G3 `any_locked` 시험). 시험 트리 안 파일에만 쓴다.
#[cfg(test)]
pub(crate) fn hold_delete_pending_for_test(path: &Path) -> OwnedHandle {
    let h = open_no_follow(path, DELETE_ACCESS | FILE_READ_ATTRIBUTES.0).unwrap();
    set_info(h.0, FileDispositionInfo, &FILE_DISPOSITION_INFO { DeleteFile: true }, "SetFileInformationByHandle(FileDispositionInfo)").unwrap();
    h
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn within_is_segment_wise() {
        assert!(within(r"\\?\volume{x}\a\b", r"\\?\volume{x}\a"));
        assert!(within(r"\\?\volume{x}\a", r"\\?\volume{x}\a"));
        assert!(!within(r"\\?\volume{x}\ab", r"\\?\volume{x}\a"), "접두 글자만 같은 형제");
        assert!(!within(r"\\?\volume{y}\a\b", r"\\?\volume{x}\a"));
    }

    /// D-7 증서 돌려쓰기 반증: A 의 증서는 A 만 지운다 — 같은 파일 ID 묶기라 다른 대상(B)에 쓰면 아무것도 하지 않는다.
    /// 시험 트리(`%TEMP%\pcdeck-r3\t3u-…`) 안, 주입 루트.
    #[test]
    fn proof_is_bound_to_its_target() {
        use crate::home::RunMode;
        use crate::storage::roots::{InjectedLayout, StorageRoots};
        use crate::storage::rules::{DAY_MS, RuleContext, prove_regenerable};
        let run = crate::test_dir::fresh_path("pcdeck-r3", "t3u");
        crate::test_dir::own(&run); // 이 시험 묶음이 끝날 때 정리(R-018)
        let tree = run.join("bind");
        let layout = InjectedLayout::standard(&tree);
        let old = crate::now_ms() - 5 * DAY_MS;
        for name in ["a", "b"] {
            let d = layout.temp.join(name);
            std::fs::create_dir_all(&d).unwrap();
            std::fs::write(d.join("x.tmp"), b"x").unwrap();
            for p in [d.join("x.tmp"), d.clone()] {
                let h = open_no_follow(&p, FILE_WRITE_ATTRIBUTES.0 | FILE_READ_ATTRIBUTES.0).unwrap();
                attrs::set_last_write(h.0, old).unwrap();
            }
        }
        std::fs::create_dir_all(&layout.system_drive).unwrap();
        let roots = StorageRoots::injected(RunMode::Test, &layout, &tree.join("home")).unwrap();
        let ctx = RuleContext::new(roots, vec![], vec![], std::collections::BTreeMap::new(), crate::now_ms());
        let a = layout.temp.join("a");
        let b = layout.temp.join("b");
        let proof_a = prove_regenerable(&ctx, &a).unwrap();
        let wrong = remove_tree(&b, proof_a.file_id(), true, false, &|_| true, &mut |_| true);
        assert!(wrong.root_mismatch && wrong.files_removed == 0, "{wrong:?}");
        assert!(b.join("x.tmp").exists());
        let rep = remove_regenerable(proof_a, &mut |_| true);
        assert!(rep.complete(), "{rep:?}");
        assert!(!a.exists() && b.join("x.tmp").exists(), "A 증서는 A 만");
    }

    /// 지적 28: 파일 하나를 지울 때 다시 연 파일의 ID 가 증서의 ID 와 다르면(닫고 다시 여는 틈에 같은 이름으로 바뀌어 들어옴)
    /// 지우지 않는다. 시험 트리(`%TEMP%\pcdeck-r3\t3id-…`) 안.
    #[test]
    fn delete_file_refuses_a_different_file_under_the_proven_name() {
        let run = crate::test_dir::fresh_path("pcdeck-r3", "t3id");
        crate::test_dir::own(&run); // 이 시험 묶음이 끝날 때 정리(R-018)
        std::fs::create_dir_all(&run).unwrap();
        let proven = run.join("proven.bin");
        let other = run.join("other.bin");
        std::fs::write(&proven, b"proven").unwrap();
        std::fs::write(&other, b"other").unwrap();
        let proven_id = read::stat_no_follow(&proven).unwrap().file_id;
        let h = open_no_follow(&other, FILE_READ_ATTRIBUTES.0).unwrap();
        let prefix = lower(&read::final_path_guid(h.0).unwrap());
        drop(h);
        let o = delete_file(&other, &prefix, &|_| true, Some(proven_id));
        assert!(matches!(o, FileOutcome::Refused), "증서와 다른 파일 ID = 거부");
        assert!(other.exists(), "다른 파일은 남는다");
        let h = open_no_follow(&proven, FILE_READ_ATTRIBUTES.0).unwrap();
        let prefix = lower(&read::final_path_guid(h.0).unwrap());
        drop(h);
        let o = delete_file(&proven, &prefix, &|_| true, Some(proven_id));
        assert!(matches!(o, FileOutcome::Removed(6, _)), "같은 ID 면 지운다");
        assert!(!proven.exists());
    }

    /// 지적 6: 해시 시작 시각 뒤의 수정·변경(이름 바꾸기 포함)·생성 중 하나라도 있으면 검증된 사본 삭제 대상이 아니다.
    #[test]
    fn unchanged_since_checks_write_change_and_creation_times() {
        let base = HandleInfo {
            attributes: 0,
            reparse_tag: 0,
            allocation_size: 0,
            end_of_file: 0,
            is_directory: false,
            number_of_links: 1,
            last_write_ms: 100,
            change_ms: 100,
            creation_ms: 100,
            file_id: FileId { volume_serial: 1, id: [0; 16], source: read::FileIdSource::FileIdInfo },
        };
        assert!(unchanged_since(&base, 100));
        assert!(!unchanged_since(&HandleInfo { last_write_ms: 101, ..base }, 100), "해시 뒤 수정");
        assert!(!unchanged_since(&HandleInfo { change_ms: 101, ..base }, 100), "해시 뒤 이름 바꾸기로 옮겨 들어옴(수정 시각 보존)");
        assert!(!unchanged_since(&HandleInfo { creation_ms: 101, ..base }, 100), "해시 뒤 복사로 새로 생김(수정 시각 보존)");
        // ChangeTime 을 주지 않는 파일 시스템(0 → 아주 이른 값)은 나머지 둘로만 판정
        assert!(unchanged_since(&HandleInfo { change_ms: crate::storage::fsops::filetime_to_unix_ms(0), ..base }, 100));
    }

    #[test]
    fn disposition_flag_values_match_ntddk() {
        // ntddk FILE_DISPOSITION_INFORMATION_EX 표: DELETE 0x1 · POSIX 0x2 · IGNORE_READONLY 0x10
        assert_eq!(FILE_DISPOSITION_FLAG_DELETE.0, 0x1);
        assert_eq!(FILE_DISPOSITION_FLAG_POSIX_SEMANTICS.0, 0x2);
        assert_eq!(FILE_DISPOSITION_FLAG_IGNORE_READONLY_ATTRIBUTE.0, 0x10);
        assert_eq!(FileDispositionInfoEx.0, 21);
        assert_eq!(FileDispositionInfo.0, 4);
        assert_eq!(hash::SHA256_LEN, 32);
    }
}
