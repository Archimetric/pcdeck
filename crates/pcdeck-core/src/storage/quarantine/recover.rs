//! 시작 시 원장 복구 (03 §4.4, MASTERPLAN-R3 D-8 상태 머신 표). **자동으로 지우지 않는다** — 마감은 원본 보존 쪽이거나,
//! 해시가 같은 사본의 한쪽을 이어서 정리하는 것(증서)뿐이고, 판정이 안 되면 `unresolved` 메모로 "원장 불일치" 에 보인다.
//!
//! | 중단 지점(행) | 판정 | 마감 |
//! |---|---|---|
//! | `moving`, 격리본 없음·원본 있음 | 이동 전 중단 | `failed` + `interrupted_before_move`(원본 그대로) |
//! | `moving`, 원본 없음·격리본 있음, 사이드카 방식 ≠ 복사 | 이름 바꾸기 완료 | 격리본 해시 → `source_removed` |
//! | 〃, 격리본 해시 실패 | 격리본 확인 불가 | 덮어쓰지 않는 이름 바꾸기로 원래 자리에 되돌림 → `failed` + `move_failed`(못 하면 `unresolved`) |
//! | `moving`, 원본·격리본 둘 다, 방식 = 이름 바꾸기 | 이름 바꾸기 완료(원위치에 새 것이 생김) | 격리본 해시 → `source_removed` |
//! | `moving`, 원본·격리본 둘 다, 방식 ≠ 이름 바꾸기 | 복사 중단 | `failed` + `partial_copy`(부분 사본 지우지 않음) |
//! | `moving`, 원본 없음·격리본 있음, 방식 = 복사 | 판정 불가(원본을 누가 지움) | `unresolved` |
//! | `moving`, 둘 다 없음 | 판정 불가 | `unresolved` |
//! | `verified`, 원본 없음 | 원본 제거 완료(기록 전 중단) | `source_removed` |
//! | `verified`, 원본 있음, 해시 = 원장 | 원본 제거 전 | 원본 제거 이어서 → `source_removed` |
//! | `verified`, 원본 있음, 해시 ≠ 원장 | 원본 일부 제거(폴더)·원본 바뀜(파일) | `verified` 유지 + `source_remove_partial`/`source_changed` |
//! | `verified` + `source_remove_partial`/`source_changed`, 원본 있음 | 이미 판정함 | 다시 해시하지 않고 그대로(사용자의 [남은 원본 다시 정리]·[복원]) |
//! | `source_removed` + `restoring` | 복원 중단 | `restore::resume_restore` 표 |
//! | `purging` | 비우기 중단 | 항목 폴더 없음 → `purged`(불완전 사본이면 `partial_copy_purged`), 있음 → `purge_partial` |
//! | 보관함 볼륨 분리 | 볼 수 없음 | 손대지 않음(다음 시작에 다시) |

use super::ledger::{self, LedgerRow, note};
use super::sidecar::{self, Method};
use super::{QuarantineError, QuarantineOptions};
use crate::storage::fsops::r#move::undo_rename;
use crate::storage::fsops::{read, volume};
use crate::storage::types::LedgerState;
use rusqlite::Connection;
use std::path::PathBuf;

/// 복구 결과(건수).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct RecoverReport {
    pub failed_before_move: u64,
    pub finished_rename: u64,
    /// 이름 바꾸기 뒤 격리본 해시가 실패해 원래 자리로 되돌림(`failed` + `move_failed`)
    pub rename_undone: u64,
    pub partial_copy: u64,
    pub resumed_removal: u64,
    pub left_verified: u64,
    pub restore_cleared: u64,
    pub restored: u64,
    pub purged: u64,
    pub purge_partial: u64,
    pub unresolved: u64,
    pub skipped_detached: u64,
}

fn exists(p: &std::path::Path) -> bool {
    super::r#move::exists_no_follow(p)
}

/// 원장의 중단 행을 모두 마감한다(시작 순서: 원장 복구 → 실행 항목 복구 — `exec::recover`).
pub fn recover(conn: &Connection, opts: &QuarantineOptions<'_>, now: i64) -> Result<RecoverReport, QuarantineError> {
    let mut rep = RecoverReport::default();
    let rows = ledger::in_states(conn, &[LedgerState::Moving, LedgerState::Verified, LedgerState::SourceRemoved, LedgerState::Failed, LedgerState::Restored])?;
    for row in rows {
        let interesting = matches!(row.state, Some(LedgerState::Moving | LedgerState::Verified))
            || row.note_is(note::RESTORING)
            || row.note_is(note::PURGING);
        if !interesting {
            continue;
        }
        if !row.volume_id().is_some_and(|v| volume::is_attached(&v)) {
            rep.skipped_detached += 1;
            continue;
        }
        recover_row(conn, &row, opts, now, &mut rep)?;
    }
    Ok(rep)
}

fn recover_row(conn: &Connection, row: &LedgerRow, opts: &QuarantineOptions<'_>, now: i64, rep: &mut RecoverReport) -> Result<(), QuarantineError> {
    if row.note_is(note::PURGING) {
        let gone = row.item_dir().is_none_or(|d| !exists(&d));
        if gone {
            super::purge::finish(conn, row, now)?;
            rep.purged += 1;
        } else {
            ledger::set_note(conn, row.id, Some(note::PURGE_PARTIAL))?;
            rep.purge_partial += 1;
        }
        return Ok(());
    }
    match row.state {
        Some(LedgerState::Moving) => {
            let original = PathBuf::from(&row.original_path);
            let payload = row.payload_path();
            let method = row.item_dir().and_then(|d| sidecar::read(&d)).and_then(|s| s.method);
            match (exists(&original), exists(&payload)) {
                (true, false) => {
                    ledger::set_failed(conn, row.id, note::INTERRUPTED_BEFORE_MOVE)?;
                    rep.failed_before_move += 1;
                }
                (orig, true) if method == Some(Method::Rename) || (!orig && method != Some(Method::Copy)) => {
                    match super::r#move::hash_after_rename(&payload, row.is_directory, row.id, opts) {
                        Ok(h) => {
                            ledger::set_source_removed(conn, row.id, Some((&h.hex, h.kind, h.bytes)), None)?;
                            rep.finished_rename += 1;
                        }
                        // 격리본을 확인하지 못했다 — 원래 자리가 비어 있으면 덮어쓰지 않는 이름 바꾸기로 되돌린다(원본 그대로 =
                        // `failed` + `move_failed`). 되돌리지 못하면(원위치가 차 있음·다른 볼륨 등) 지우지 않고 `unresolved`.
                        Err(_) if !orig && undo_rename_on_recover(conn, row, &payload) => {
                            ledger::set_failed(conn, row.id, note::MOVE_FAILED)?;
                            rep.rename_undone += 1;
                        }
                        Err(_) => {
                            ledger::set_note(conn, row.id, Some(note::UNRESOLVED))?;
                            rep.unresolved += 1;
                        }
                    }
                }
                (true, true) => {
                    ledger::set_failed(conn, row.id, note::PARTIAL_COPY)?;
                    rep.partial_copy += 1;
                }
                _ => {
                    ledger::set_note(conn, row.id, Some(note::UNRESOLVED))?;
                    rep.unresolved += 1;
                }
            }
        }
        Some(LedgerState::Verified) => {
            if !exists(&PathBuf::from(&row.original_path)) {
                ledger::set_source_removed(conn, row.id, None, None)?;
                rep.resumed_removal += 1;
            } else if row.note_is(note::SOURCE_REMOVE_PARTIAL) || row.note_is(note::SOURCE_CHANGED) {
                // 이미 판정을 마친 행(해시가 원장과 달랐다) — 시작 점검은 다시 해시하지 않는다(R3-D7 O-1 "해시 0"). 나가는 길은
                // 사용자의 [남은 원본 다시 정리]·[복원].
                rep.left_verified += 1;
            } else {
                match super::r#move::resume_source_removal(conn, row, opts)? {
                    LedgerState::SourceRemoved => rep.resumed_removal += 1,
                    _ => rep.left_verified += 1,
                }
            }
        }
        Some(LedgerState::SourceRemoved) if row.note_is(note::RESTORING) => match super::restore::resume_restore(conn, row, opts, now)? {
            LedgerState::Restored => rep.restored += 1,
            _ => {
                if ledger::get(conn, row.id)?.is_some_and(|r| r.note_is(note::UNRESOLVED) || r.note_is(note::RESTORE_PARTIAL)) {
                    rep.unresolved += 1;
                } else {
                    rep.restore_cleared += 1;
                }
            }
        },
        _ => {}
    }
    Ok(())
}

/// `moving` 행의 이름 바꾸기를 되돌린다(격리본 → 원래 자리, 덮어쓰지 않음). 성공하면 `true`.
fn undo_rename_on_recover(conn: &Connection, row: &LedgerRow, payload: &std::path::Path) -> bool {
    let Ok(info) = read::stat_no_follow(payload) else { return false };
    match ledger::undo_move_ticket(conn, row, info.file_id) {
        Ok(t) => undo_rename(&t).is_ok(),
        Err(_) => false,
    }
}
