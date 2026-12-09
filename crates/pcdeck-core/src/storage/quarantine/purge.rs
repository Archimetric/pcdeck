//! 영구 비우기 (F-03.10, MASTERPLAN-R3 D-7·D-10 `quarantine.purge_preview`·`quarantine.purge`). 되돌릴 수 없다.
//!
//! 1. 미리보기: 고른 원장 행이 비울 수 있는지(`source_removed`, 또는 불완전한 사본이 남은 `failed`) + 보관함 드라이브 연결
//!    확인 → `{count, bytes, token}`(1회용, 10분).
//! 2. 실행: 토큰 + 확인 문구 [`PURGE_CONFIRM_TEXT`] 일치 → 모든 행에 비우기 의도(`note='purging'`) 커밋 → 토큰 소모 → 행마다
//!    증서(`PurgeProof`) → `purge_quarantined`(항목 폴더 = 격리본 + 사이드카) → `purged`.
//!
//! **시간 경과 자동 삭제는 없다** — 이 파일의 비우기는 사용자 확인 문구가 있을 때만 돈다(호출하는 곳은 IF-09 명령뿐).
//! `purge_quarantined` 호출자는 이 파일 하나다(D-9 ④).

use super::ledger::{self, LedgerRow, note};
use super::{QuarantineError, QuarantineOptions, fault, log_event};
use crate::storage::fault::FaultPoint;
use crate::storage::fsops::remove::{PURGE_CONFIRM_TEXT, PurgeProof, purge_quarantined};
use crate::storage::fsops::volume;
use crate::storage::preview::TokenBook;
use crate::storage::roots::StorageRoots;
use crate::storage::types::LedgerState;
use rusqlite::Connection;

/// 비우기 미리보기 토큰이 묶는 것.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PurgeGrant {
    pub ledger_ids: Vec<i64>,
}

/// 비우기 토큰 장부(메모리 — 작업 계층 T4 가 보관).
pub type PurgeBook = TokenBook<PurgeGrant>;

pub fn new_book() -> PurgeBook {
    TokenBook::new("qp")
}

/// 비우기 미리보기.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PurgePreview {
    pub count: u64,
    pub bytes: u64,
    pub token: String,
}

/// 비우기 결과.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct PurgeOutcome {
    pub purged: u64,
    /// 다 지우지 못했다(`purge_partial` — 다시 비우기 가능)
    pub partial: u64,
}

/// 비울 수 있는 행인가: `source_removed`(복원 의도 없음) 또는 불완전한 사본이 남은 `failed`.
pub fn purgeable(row: &LedgerRow) -> bool {
    match row.state {
        Some(LedgerState::SourceRemoved) => !row.note_is(note::RESTORING),
        // 복원은 끝났는데 보관함 쪽 사본 일부가 남은 행 — 그 남은 것을 비우는 길(차단 래치 탈출구)
        Some(LedgerState::Restored) => row.note_is(note::VAULT_COPY_LEFT) || row.note_is(note::PURGING) || row.note_is(note::PURGE_PARTIAL),
        Some(LedgerState::Failed) => {
            [note::PARTIAL_COPY, note::COPY_FAILED, note::HASH_MISMATCH, note::PURGE_PARTIAL, note::PURGING]
                .iter()
                .any(|c| row.note_is(c))
        }
        _ => false,
    }
}

fn attached(row: &LedgerRow) -> bool {
    row.volume_id().is_some_and(|v| volume::is_attached(&v))
}

pub fn purge_preview(conn: &Connection, book: &mut PurgeBook, ledger_ids: &[i64], now: i64) -> Result<PurgePreview, QuarantineError> {
    if ledger_ids.is_empty() {
        return Err(QuarantineError::State);
    }
    let mut bytes = 0u64;
    for &id in ledger_ids {
        let row = ledger::get(conn, id)?.ok_or(QuarantineError::NotFound)?;
        if !purgeable(&row) {
            return Err(QuarantineError::State);
        }
        if !attached(&row) {
            return Err(QuarantineError::VolumeDetached);
        }
        bytes += u64::try_from(row.size_bytes).unwrap_or(0);
    }
    let token = book.issue(PurgeGrant { ledger_ids: ledger_ids.to_vec() }, now);
    Ok(PurgePreview { count: ledger_ids.len() as u64, bytes, token })
}

/// 확인 문구 판정(F-03.10, R13 T-B4a). 사용자가 입력한 글자가 **그 언어(응답 `confirm_text` 를 낸 지금 언어)의 문구** 또는 **한국어 원문**과
/// 정확히 같으면 한국어 원문([`PURGE_CONFIRM_TEXT`] — 증서가 쓰는 글자)을 돌려준다. 위험 동작이라 대소문자·글자는 정확히 같아야 하고,
/// 공백만 정규화한다(앞뒤 공백 제거, 연속 공백 = 한 칸). 두 언어의 아무 문구나 받는 것이 아니다 — 영어 화면이면 영어 또는 한국어 원문.
pub fn accept_confirm_text(input: &str, lang: crate::i18n::Lang) -> Option<&'static str> {
    fn norm(s: &str) -> String {
        s.split_whitespace().collect::<Vec<_>>().join(" ")
    }
    let got = norm(input);
    let phrase = crate::i18n::table::resp_storage::PURGE_CONFIRM;
    (got == norm(phrase.get(lang)) || got == norm(PURGE_CONFIRM_TEXT)).then_some(PURGE_CONFIRM_TEXT)
}

/// 영구 비우기. 문구가 다르면 `ConfirmText`(토큰은 그대로 — 다시 입력 가능), 토큰이 없거나 지났으면 `PreviewExpired`.
/// 문구는 [`accept_confirm_text`] 로 지금 언어(`i18n::current`) 기준으로 본다.
pub fn purge(
    conn: &Connection,
    book: &mut PurgeBook,
    token: &str,
    confirm_text: &str,
    roots: &StorageRoots,
    opts: &QuarantineOptions<'_>,
    now: i64,
) -> Result<PurgeOutcome, QuarantineError> {
    if !roots.allows_os_changes() {
        return Err(QuarantineError::LocalRefused);
    }
    let grant = book.peek(token, now).cloned().ok_or(QuarantineError::PreviewExpired)?;
    let Some(confirm_text) = accept_confirm_text(confirm_text, crate::i18n::current()) else {
        return Err(QuarantineError::ConfirmText);
    };
    // 의도 먼저(모든 행) — 그 뒤 토큰 소모.
    let mut rows = Vec::new();
    {
        let tx = conn.unchecked_transaction()?;
        for &id in &grant.ledger_ids {
            let row = ledger::get(&tx, id)?.ok_or(QuarantineError::NotFound)?;
            if !purgeable(&row) {
                return Err(QuarantineError::State);
            }
            if !attached(&row) {
                return Err(QuarantineError::VolumeDetached);
            }
            ledger::set_note(&tx, id, Some(note::PURGING))?;
            rows.push(row);
        }
        tx.commit()?;
    }
    book.consume(token);
    let mut out = PurgeOutcome::default();
    for row in rows {
        fault(opts, FaultPoint::PurgeIntentCommitted(row.id))?;
        let item_dir = row.item_dir().ok_or(QuarantineError::State)?;
        if !super::r#move::exists_no_follow(&item_dir) {
            // 이미 없다(손으로 지움 등) — 지울 것이 없으니 마감만.
            finish(conn, &row, now)?;
            out.purged += 1;
            continue;
        }
        let proof = PurgeProof::confirmed(row.id, &item_dir, confirm_text, purgeable(&row))?;
        let rep = purge_quarantined(proof, &mut |k| !crate::storage::fault::hit(opts.fault, FaultPoint::DuringPurge(row.id, k)));
        if rep.stopped {
            return Err(QuarantineError::Interrupted);
        }
        fault(opts, FaultPoint::AfterPurgeOs(row.id))?;
        if rep.complete() || rep.root_missing {
            finish(conn, &row, now)?;
            out.purged += 1;
            log_event(conn, "purged", row.same_volume, row.id, now);
        } else {
            ledger::set_note(conn, row.id, Some(note::PURGE_PARTIAL))?;
            out.partial += 1;
        }
    }
    Ok(out)
}

/// 항목 폴더가 다 지워진 행의 마감.
pub(crate) fn finish(conn: &Connection, row: &LedgerRow, now: i64) -> rusqlite::Result<()> {
    if row.state == Some(LedgerState::Failed) {
        ledger::set_note(conn, row.id, Some(note::PARTIAL_COPY_PURGED))?;
    } else if row.state == Some(LedgerState::Restored) {
        ledger::set_note(conn, row.id, None)?;
    } else {
        ledger::set_purged(conn, row.id, now)?;
    }
    Ok(())
}
