//! `quarantine_ledger` 행과 상태 전이 (03 §4.4, MASTERPLAN-R3 D-8). 전이는 `WHERE state = …` 로 걸어 이미 다른 상태인
//! 행을 덮어쓰지 않는다(반환 = 바뀐 행이 있었나).
//!
//! 상태: `moving` → (`verified` →) `source_removed` → `restored` | `purged`, 그리고 `moving` → `failed`. 복원·비우기는
//! 상태 칸에 중간 값이 없어서 **의도를 `note` 에 먼저 커밋**한다(`restoring`·`purging`) — 재시작 복구가 그 표시로 판정한다.
//!
//! [`MoveTicket`] = 이동·복사 OS 호출(`fsops/move.rs`)이 받는 표. 필드가 비공개라 이 파일의 세 함수
//! ([`begin_move`]·[`begin_restore`]·[`undo_move_ticket`])만 만든다 — 모두 원장 기록이 **커밋된 뒤에** 표를 돌려준다(기록 먼저).

use super::QuarantineError;
use crate::storage::fsops::read::FileId;
use crate::storage::fsops::volume::VolumeId;
use crate::storage::types::{HashKind, LedgerState};
use rusqlite::{Connection, OptionalExtension, params};
use std::path::{Path, PathBuf};

/// `note` 칸의 짧은 코드(경로 없음). 어휘를 늘리면 03 정정 목록(D-15).
pub mod note {
    /// `moving` 에서 끝났고 원본은 그대로(이동 전 중단)
    pub const INTERRUPTED_BEFORE_MOVE: &str = "interrupted_before_move";
    /// 다른 볼륨 복사가 끝나지 못했다 — 불완전한 사본이 보관함에 남아 있다(지우지 않음)
    pub const PARTIAL_COPY: &str = "partial_copy";
    /// 복사가 오류로 멈췄다(같은 처리 — 불완전한 사본)
    pub const COPY_FAILED: &str = "copy_failed";
    /// 복사본 해시가 원본과 달랐다(사본은 남김)
    pub const HASH_MISMATCH: &str = "hash_mismatch";
    /// 이름 바꾸기가 OS 오류로 실패(원본 그대로)
    pub const MOVE_FAILED: &str = "move_failed";
    /// 원본 일부가 남아 있다(`verified` 유지) — [남은 원본 다시 정리]·[복원]
    pub const SOURCE_REMOVE_PARTIAL: &str = "source_remove_partial";
    /// `verified` 뒤 원본 내용이 바뀌었다(지우지 않음) — 원장 불일치로 보인다
    pub const SOURCE_CHANGED: &str = "source_changed";
    /// 같은 볼륨 이름 바꾸기 뒤 보관함의 대상이 원래 원본과 다른 파일이었다
    pub const MOVED_OBJECT_CHANGED: &str = "moved_object_changed";
    /// 복원 의도 커밋됨(재시작 복구 판정용)
    pub const RESTORING: &str = "restoring";
    /// 복원 사본이 끝나지 못했다
    pub const RESTORE_PARTIAL: &str = "restore_partial";
    /// 복원은 끝났는데 보관함 쪽 사본 일부가 남았다
    pub const VAULT_COPY_LEFT: &str = "vault_copy_left";
    /// 비우기 의도 커밋됨
    pub const PURGING: &str = "purging";
    /// 비우기가 끝나지 못했다 — 다시 비우기(확인 문구) 가능
    pub const PURGE_PARTIAL: &str = "purge_partial";
    /// 불완전한 사본을 사용자가 비웠다(원본은 처음부터 그대로)
    pub const PARTIAL_COPY_PURGED: &str = "partial_copy_purged";
    /// 판정 불가(원본·격리본 둘 다 없음 등) — 자동 수정·삭제 없음
    pub const UNRESOLVED: &str = "unresolved";

    /// "원장 불일치" 상세에 올라가는 메모.
    pub const MISMATCH_NOTES: [&str; 9] =
        [PARTIAL_COPY, COPY_FAILED, HASH_MISMATCH, SOURCE_CHANGED, MOVED_OBJECT_CHANGED, RESTORE_PARTIAL, VAULT_COPY_LEFT, PURGE_PARTIAL, UNRESOLVED];
}

/// 원장 한 행.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct LedgerRow {
    pub id: i64,
    pub item_id: Option<i64>,
    pub original_path: String,
    /// 볼륨 GUID 경로(`\\?\Volume{…}\…\payload\<이름>`)
    pub quarantine_path: String,
    pub is_directory: bool,
    pub size_bytes: i64,
    pub content_hash: Option<String>,
    pub hash_kind: Option<HashKind>,
    pub same_volume: bool,
    pub quarantine_volume_id: Option<String>,
    /// 모르는 값(손으로 고친 DB)은 `None` — 아무 전이도 하지 않는다.
    pub state: Option<LedgerState>,
    pub moved_at_ms: i64,
    pub retention_until_ms: Option<i64>,
    pub restored_at_ms: Option<i64>,
    pub restore_path: Option<String>,
    pub purged_at_ms: Option<i64>,
    pub note: Option<String>,
}

impl LedgerRow {
    pub fn payload_path(&self) -> PathBuf {
        PathBuf::from(&self.quarantine_path)
    }

    /// `<보관함>\<YYYYMMDD>\<id>` — 격리본(`payload\<이름>`)의 두 단계 위.
    pub fn item_dir(&self) -> Option<PathBuf> {
        Path::new(&self.quarantine_path).parent()?.parent().map(Path::to_path_buf)
    }

    pub fn volume_id(&self) -> Option<VolumeId> {
        self.quarantine_volume_id.as_deref().and_then(VolumeId::parse)
    }

    pub fn note_is(&self, code: &str) -> bool {
        self.note.as_deref() == Some(code)
    }
}

const COLS: &str = "id, item_id, original_path, quarantine_path, is_directory, size_bytes, content_hash, hash_kind, same_volume,
    quarantine_volume_id, state, moved_at_ms, retention_until_ms, restored_at_ms, restore_path, purged_at_ms, note";

fn from_row(r: &rusqlite::Row<'_>) -> rusqlite::Result<LedgerRow> {
    Ok(LedgerRow {
        id: r.get(0)?,
        item_id: r.get(1)?,
        original_path: r.get(2)?,
        quarantine_path: r.get(3)?,
        is_directory: r.get::<_, i64>(4)? == 1,
        size_bytes: r.get(5)?,
        content_hash: r.get(6)?,
        hash_kind: r.get::<_, Option<String>>(7)?.as_deref().and_then(HashKind::parse),
        same_volume: r.get::<_, i64>(8)? == 1,
        quarantine_volume_id: r.get(9)?,
        state: LedgerState::parse(&r.get::<_, String>(10)?),
        moved_at_ms: r.get(11)?,
        retention_until_ms: r.get(12)?,
        restored_at_ms: r.get(13)?,
        restore_path: r.get(14)?,
        purged_at_ms: r.get(15)?,
        note: r.get(16)?,
    })
}

pub fn get(conn: &Connection, id: i64) -> rusqlite::Result<Option<LedgerRow>> {
    conn.query_row(&format!("SELECT {COLS} FROM quarantine_ledger WHERE id = ?1"), params![id], from_row).optional()
}

/// 항목 하나의 가장 최근 원장 행(실행 재시작 복구용).
pub fn latest_for_item(conn: &Connection, item_id: i64) -> rusqlite::Result<Option<LedgerRow>> {
    conn.query_row(
        &format!("SELECT {COLS} FROM quarantine_ledger WHERE item_id = ?1 ORDER BY id DESC LIMIT 1"),
        params![item_id],
        from_row,
    )
    .optional()
}

/// 상태가 `states` 중 하나인 행 전부(id 순).
pub fn in_states(conn: &Connection, states: &[LedgerState]) -> rusqlite::Result<Vec<LedgerRow>> {
    let list = states.iter().map(|s| format!("'{}'", s.as_str())).collect::<Vec<_>>().join(", ");
    let mut st = conn.prepare(&format!("SELECT {COLS} FROM quarantine_ledger WHERE state IN ({list}) ORDER BY id"))?;
    let rows = st.query_map([], from_row)?;
    rows.collect()
}

/// 목록(최근 것부터).
pub fn page(conn: &Connection, offset: i64, limit: i64) -> rusqlite::Result<Vec<LedgerRow>> {
    let mut st = conn.prepare(&format!("SELECT {COLS} FROM quarantine_ledger ORDER BY id DESC LIMIT ?1 OFFSET ?2"))?;
    let rows = st.query_map(params![limit.clamp(0, 500), offset.max(0)], from_row)?;
    rows.collect()
}

/// 모든 원장 id(점검의 "파일은 있는데 장부 없음" 판정용).
pub fn all_ids(conn: &Connection) -> rusqlite::Result<std::collections::BTreeSet<i64>> {
    let mut st = conn.prepare("SELECT id FROM quarantine_ledger")?;
    let rows = st.query_map([], |r| r.get::<_, i64>(0))?;
    rows.collect()
}

// ---------------------------------------------------------------- 표

/// 이동 방향.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Direction {
    /// 원위치 → 보관함
    IntoVault,
    /// 보관함 → 복원 위치
    OutOfVault,
}

/// 원장 기록을 커밋했다는 표 — `fsops/move.rs` 의 이동·복사가 받는다.
#[derive(Debug)]
pub struct MoveTicket {
    ledger_id: i64,
    from: PathBuf,
    to: PathBuf,
    from_id: FileId,
    is_dir: bool,
    direction: Direction,
}

impl MoveTicket {
    pub fn ledger_id(&self) -> i64 {
        self.ledger_id
    }
    pub fn from(&self) -> &Path {
        &self.from
    }
    pub fn to(&self) -> &Path {
        &self.to
    }
    pub fn from_id(&self) -> FileId {
        self.from_id
    }
    pub fn is_dir(&self) -> bool {
        self.is_dir
    }
    pub fn direction(&self) -> Direction {
        self.direction
    }
}

/// 새 격리 행의 입력.
#[derive(Clone, Debug)]
pub struct NewEntry<'a> {
    pub item_id: Option<i64>,
    /// 정규화한 원래 경로(`X:\…`)
    pub original: &'a Path,
    pub original_id: FileId,
    pub is_directory: bool,
    pub size_bytes: i64,
    pub same_volume: bool,
    /// 보관함 루트의 볼륨 GUID 모양(`\\?\Volume{…}\…`)
    pub vault_volume_root: &'a Path,
    pub volume_id: &'a VolumeId,
    pub moved_at_ms: i64,
    pub retention_until_ms: i64,
    /// 원래 이름(격리본 `payload\<이름>`)
    pub name: &'a str,
}

/// UTC 날짜 `YYYYMMDD`(보관함 하위 폴더 이름).
pub fn date_folder(ms: i64) -> String {
    // 그레고리력 변환(Howard Hinnant civil_from_days)
    let days = ms.div_euclid(86_400_000);
    let z = days + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z - era * 146_097;
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let y = yoe + era * 400;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = doy - (153 * mp + 2) / 5 + 1;
    let m = if mp < 10 { mp + 3 } else { mp - 9 };
    let y = if m <= 2 { y + 1 } else { y };
    format!("{y:04}{m:02}{d:02}")
}

/// `moving` 행을 넣고(같은 트랜잭션에서 id 로 격리 경로를 정해 갱신) **커밋한 뒤** 표를 돌려준다(F-03.8 ①).
pub fn begin_move(conn: &Connection, e: &NewEntry<'_>) -> Result<(LedgerRow, MoveTicket), QuarantineError> {
    let tx = conn.unchecked_transaction()?;
    let original = e.original.to_str().ok_or(QuarantineError::Fs(crate::storage::fsops::FsError::BadPath("not_unicode")))?;
    let kind = if e.is_directory { HashKind::DirManifestSha256 } else { HashKind::FileSha256 };
    tx.execute(
        "INSERT INTO quarantine_ledger (item_id, original_path, quarantine_path, is_directory, size_bytes, content_hash, hash_kind,
         same_volume, quarantine_volume_id, state, moved_at_ms, retention_until_ms)
         VALUES (?1, ?2, '', ?3, ?4, NULL, ?5, ?6, ?7, 'moving', ?8, ?9)",
        params![
            e.item_id,
            original,
            i64::from(e.is_directory),
            e.size_bytes,
            kind.as_str(),
            i64::from(e.same_volume),
            e.volume_id.as_str(),
            e.moved_at_ms,
            e.retention_until_ms
        ],
    )?;
    let id = tx.last_insert_rowid();
    let payload = e.vault_volume_root.join(date_folder(e.moved_at_ms)).join(id.to_string()).join("payload").join(e.name);
    let qp = payload.to_str().ok_or(QuarantineError::Fs(crate::storage::fsops::FsError::BadPath("not_unicode")))?.to_owned();
    tx.execute("UPDATE quarantine_ledger SET quarantine_path = ?2 WHERE id = ?1", params![id, qp])?;
    tx.commit()?;
    let row = get(conn, id)?.ok_or(QuarantineError::NotFound)?;
    let ticket = MoveTicket {
        ledger_id: id,
        from: e.original.to_path_buf(),
        to: payload,
        from_id: e.original_id,
        is_dir: e.is_directory,
        direction: Direction::IntoVault,
    };
    Ok((row, ticket))
}

/// 복원 의도(`note='restoring'`, `restore_path` = 갈 곳)를 **커밋한 뒤** 표를 돌려준다. 상태는 `source_removed` 그대로.
pub fn begin_restore(conn: &Connection, row: &LedgerRow, target: &Path, payload_id: FileId) -> Result<MoveTicket, QuarantineError> {
    let t = target.to_str().ok_or(QuarantineError::Fs(crate::storage::fsops::FsError::BadPath("not_unicode")))?;
    let n = conn.execute(
        "UPDATE quarantine_ledger SET note = ?2, restore_path = ?3 WHERE id = ?1 AND state = 'source_removed'",
        params![row.id, note::RESTORING, t],
    )?;
    if n != 1 {
        return Err(QuarantineError::State);
    }
    Ok(MoveTicket {
        ledger_id: row.id,
        from: row.payload_path(),
        to: target.to_path_buf(),
        from_id: payload_id,
        is_dir: row.is_directory,
        direction: Direction::OutOfVault,
    })
}

/// 재시작 복구가 이름 바꾸기를 되돌릴 때의 표(원래 자리 ← 격리본). 행이 **지금도** `moving` 일 때만 — 기록은 이미 커밋돼
/// 있다(`begin_move`). `payload_id` = 지금 격리본의 파일 ID.
pub fn undo_move_ticket(conn: &Connection, row: &LedgerRow, payload_id: FileId) -> Result<MoveTicket, QuarantineError> {
    let now = get(conn, row.id)?.ok_or(QuarantineError::NotFound)?;
    if now.state != Some(LedgerState::Moving) {
        return Err(QuarantineError::State);
    }
    Ok(MoveTicket {
        ledger_id: row.id,
        from: PathBuf::from(&now.original_path),
        to: now.payload_path(),
        from_id: payload_id,
        is_dir: now.is_directory,
        direction: Direction::IntoVault,
    })
}

/// 복원 중(`restoring`) 행의 갈 곳을 바꾼다 — 다른 볼륨 복원이 임시 이름의 복원본을 최종 이름으로 바꾸기 **전에** 커밋한다.
pub fn set_restore_path(conn: &Connection, id: i64, target: &Path) -> Result<bool, QuarantineError> {
    let t = target.to_str().ok_or(QuarantineError::Fs(crate::storage::fsops::FsError::BadPath("not_unicode")))?;
    Ok(conn.execute(
        "UPDATE quarantine_ledger SET restore_path = ?2 WHERE id = ?1 AND state = 'source_removed' AND note = ?3",
        params![id, t, note::RESTORING],
    )? == 1)
}

// ---------------------------------------------------------------- 전이

pub fn set_failed(conn: &Connection, id: i64, code: &str) -> rusqlite::Result<bool> {
    Ok(conn.execute("UPDATE quarantine_ledger SET state = 'failed', note = ?2 WHERE id = ?1 AND state = 'moving'", params![id, code])?
        == 1)
}

pub fn set_verified(conn: &Connection, id: i64, hex: &str, kind: HashKind, bytes: u64) -> rusqlite::Result<bool> {
    Ok(conn.execute(
        "UPDATE quarantine_ledger SET state = 'verified', content_hash = ?2, hash_kind = ?3, size_bytes = ?4, note = NULL
         WHERE id = ?1 AND state = 'moving'",
        params![id, hex, kind.as_str(), i64::try_from(bytes).unwrap_or(i64::MAX)],
    )? == 1)
}

/// `moving`(같은 볼륨 — 해시 함께) 또는 `verified` → `source_removed`. `hash` 가 `None` 이면 이미 적힌 해시를 둔다.
pub fn set_source_removed(conn: &Connection, id: i64, hash: Option<(&str, HashKind, u64)>, code: Option<&str>) -> rusqlite::Result<bool> {
    let n = match hash {
        Some((hex, kind, bytes)) => conn.execute(
            "UPDATE quarantine_ledger SET state = 'source_removed', content_hash = ?2, hash_kind = ?3, size_bytes = ?4, note = ?5
             WHERE id = ?1 AND state IN ('moving', 'verified')",
            params![id, hex, kind.as_str(), i64::try_from(bytes).unwrap_or(i64::MAX), code],
        )?,
        None => conn.execute(
            "UPDATE quarantine_ledger SET state = 'source_removed', note = ?2 WHERE id = ?1 AND state IN ('moving', 'verified')",
            params![id, code],
        )?,
    };
    Ok(n == 1)
}

/// 메모만 바꾼다(상태 그대로). `None` = 지움.
pub fn set_note(conn: &Connection, id: i64, code: Option<&str>) -> rusqlite::Result<bool> {
    Ok(conn.execute("UPDATE quarantine_ledger SET note = ?2 WHERE id = ?1", params![id, code])? == 1)
}

/// 복원 의도를 거둔다(아무것도 옮기지 않은 경우).
pub fn clear_restore_intent(conn: &Connection, id: i64) -> rusqlite::Result<bool> {
    Ok(conn.execute(
        "UPDATE quarantine_ledger SET note = NULL, restore_path = NULL WHERE id = ?1 AND state = 'source_removed'",
        params![id],
    )? == 1)
}

/// `source_removed` → `restored`. `restore_path` = 원위치가 아닌 새 이름일 때만(원위치면 NULL — 03 §4.3 칸 뜻).
pub fn set_restored(conn: &Connection, id: i64, at_ms: i64, renamed_to: Option<&str>, code: Option<&str>) -> rusqlite::Result<bool> {
    Ok(conn.execute(
        "UPDATE quarantine_ledger SET state = 'restored', restored_at_ms = ?2, restore_path = ?3, note = ?4
         WHERE id = ?1 AND state = 'source_removed'",
        params![id, at_ms, renamed_to, code],
    )? == 1)
}

/// `source_removed` → `purged`.
pub fn set_purged(conn: &Connection, id: i64, at_ms: i64) -> rusqlite::Result<bool> {
    Ok(conn.execute(
        "UPDATE quarantine_ledger SET state = 'purged', purged_at_ms = ?2, note = NULL WHERE id = ?1 AND state = 'source_removed'",
        params![id, at_ms],
    )? == 1)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn date_folder_utc() {
        assert_eq!(date_folder(0), "19700101");
        assert_eq!(date_folder(951_782_400_000), "20000229");
        assert_eq!(date_folder(1_762_905_600_000 + 3_600_000), "20251112");
        assert_eq!(date_folder(-86_400_000), "19691231");
    }
}
