//! 정리 미리보기 (F-03.4·F-03.6 확인 대화, MASTERPLAN-R3 D-10 `storage.preview`) + 1회용 토큰 장부.
//!
//! 항목마다 처분(직접 삭제 / 격리 이동 / 온라인 전용)·되돌리기 가능 여부·같은 볼륨 여부·경고 문구, 합계(항목 수·총 용량·
//! **되돌릴 수 없는 항목 수**·지금 늘어나는 공간)를 돌려준다. 같은 드라이브 격리 항목에는 "이 이동은 공간을 즉시 늘리지
//! 않습니다"(AC-11), 이동식 보관함에는 "이 드라이브를 분리하면 복원할 수 없습니다…", 클라우드에는 "변경 중인 파일은 내려가지
//! 않을 수 있습니다". 보관함이 없어도 오류가 아니다 — `needs_quarantine_root:true`(화면이 고르기로 이어감).
//!
//! 토큰([`TokenBook`])은 메모리에만 있다(1회용, 10분). 실행은 의도를 커밋한 **뒤에** 토큰을 소모한다(D-6 ①).
//! 미리보기는 파일을 바꾸지 않는다(볼륨 조회만).

use crate::storage::exec::recycle::{NoRecycle, RecycleBackend, RecycleSnap, snap_for};
use crate::storage::fsops::volume;
use crate::i18n::Text;
use crate::i18n::table::resp_storage as rs;
use crate::storage::quarantine::vault::Vault;
use crate::storage::types::{Category, ProposedAction, ScanStatus};
use rusqlite::{Connection, OptionalExtension, params};
use std::collections::BTreeSet;
use std::fmt;
use std::path::Path;

/// 토큰 유효 시간 10분(D-10).
pub const PREVIEW_TTL_MS: i64 = 10 * 60_000;
/// 장부에 남겨 두는 토큰 수 상한(오래된 것부터 버림).
const MAX_TOKENS: usize = 32;
/// 한 번에 미리볼 수 있는 항목 수(스캔 1회 행 상한과 같음).
pub const MAX_PREVIEW_ITEMS: usize = 50_000;

// 경고 문구 — 원본 = 문구 표 `resp_storage.rs`(`storage.warn.*`). `&str` 상수는 그 한국어(시험·03 대조 호환).
pub const TEXT_IRREVERSIBLE: &str = rs::WARN_IRREVERSIBLE.ko;
pub const TEXT_CLOUD_CHANGING: &str = rs::WARN_CLOUD_CHANGING.ko;
pub const TEXT_GIT_UNKNOWN: &str = rs::WARN_GIT_UNKNOWN.ko;
/// [R12-T5] 되돌릴 수 없는 항목(위험 I — F-24.6 ③ 첫 줄 "되돌릴 수 없습니다").
pub const TEXT_RISK_IRREVERSIBLE: &str = rs::WARN_RISK_IRREVERSIBLE.ko;
/// [R12-T5] 휴지통 항목(실행 직전 다시 확인 — M-8).
pub const TEXT_RECYCLE_RECHECK: &str = rs::WARN_RECYCLE_RECHECK.ko;

/// 1회용 토큰 장부(메모리).
#[derive(Debug)]
pub struct TokenBook<T> {
    prefix: &'static str,
    seq: u64,
    grants: Vec<(String, i64, T)>,
}

impl<T: Clone> TokenBook<T> {
    pub fn new(prefix: &'static str) -> TokenBook<T> {
        TokenBook { prefix, seq: 0, grants: Vec::new() }
    }

    /// 새 토큰. 지난 토큰은 이때 버린다.
    pub fn issue(&mut self, grant: T, now: i64) -> String {
        self.seq += 1;
        let token = format!("{}{}-{now}", self.prefix, self.seq);
        self.grants.retain(|(_, at, _)| now - at <= PREVIEW_TTL_MS);
        self.grants.push((token.clone(), now, grant));
        if self.grants.len() > MAX_TOKENS {
            self.grants.remove(0);
        }
        token
    }

    /// 살아 있는 토큰의 내용(지우지 않음). 없음·10분 지남·시계 뒤로 감 → `None`.
    pub fn peek(&self, token: &str, now: i64) -> Option<&T> {
        self.grants.iter().find(|(t, at, _)| t == token && now >= *at && now - at <= PREVIEW_TTL_MS).map(|(_, _, g)| g)
    }

    /// 토큰을 쓴다(1회용). 있었으면 `true`.
    pub fn consume(&mut self, token: &str) -> bool {
        let before = self.grants.len();
        self.grants.retain(|(t, _, _)| t != token);
        before != self.grants.len()
    }
}

/// 정리 미리보기 토큰이 묶는 것.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PreviewGrant {
    pub scan_id: i64,
    pub item_ids: Vec<i64>,
    /// [R12-T5] 휴지통 항목마다 미리보기 때 다시 질의한 크기·항목 수(실행 직전 이보다 늘었으면 `PREVIEW_EXPIRED` — M-8)
    pub recycle: Vec<RecycleSnap>,
}

pub type PreviewBook = TokenBook<PreviewGrant>;

pub fn new_book() -> PreviewBook {
    TokenBook::new("sp")
}

/// `cleanup_items` 한 행(실행·미리보기가 읽는 칸).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ItemRecord {
    pub id: i64,
    pub scan_id: i64,
    pub rule_id: Option<i64>,
    pub path: String,
    pub category: Option<Category>,
    pub size_bytes: i64,
    pub last_modified_at_ms: Option<i64>,
    pub proposed_action: Option<ProposedAction>,
    pub recommended: bool,
    pub executed_action: Option<String>,
    pub result: Option<String>,
}

pub fn item(conn: &Connection, id: i64) -> rusqlite::Result<Option<ItemRecord>> {
    conn.query_row(
        "SELECT id, scan_id, rule_id, path, category, size_bytes, last_modified_at_ms, proposed_action, recommended,
         executed_action, result FROM cleanup_items WHERE id = ?1",
        params![id],
        |r| {
            Ok(ItemRecord {
                id: r.get(0)?,
                scan_id: r.get(1)?,
                rule_id: r.get(2)?,
                path: r.get(3)?,
                category: Category::parse(&r.get::<_, String>(4)?),
                size_bytes: r.get(5)?,
                last_modified_at_ms: r.get(6)?,
                proposed_action: ProposedAction::parse(&r.get::<_, String>(7)?),
                recommended: r.get::<_, i64>(8)? == 1,
                executed_action: r.get(9)?,
                result: r.get(10)?,
            })
        },
    )
    .optional()
}

/// 미리보기 거부(IF-09 `INVALID_REQUEST` — 사유 코드).
#[derive(Debug)]
pub enum PreviewError {
    Invalid(&'static str),
    Db(rusqlite::Error),
}

impl fmt::Display for PreviewError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            PreviewError::Invalid(why) => write!(f, "preview refused ({why})"),
            PreviewError::Db(e) => write!(f, "preview DB error: {e}"),
        }
    }
}

impl std::error::Error for PreviewError {}

impl From<rusqlite::Error> for PreviewError {
    fn from(e: rusqlite::Error) -> Self {
        PreviewError::Db(e)
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PreviewItem {
    pub item_id: i64,
    pub disposition: ProposedAction,
    pub reversible: bool,
    /// 격리 항목의 같은 볼륨 여부(보관함 없음·온라인 전용·삭제는 `None`)
    pub same_volume: Option<bool>,
    pub size_bytes: u64,
    /// 경고 문구(응답 `warn`·`warn_ko`·`warn_codes`)
    pub warn: Vec<Text>,
    /// [R12-T7] 이 항목을 만든 규칙의 이름(`cleanup_rules.rule_key` — 규칙이 없는 항목은 `None`). 화면이 문구·파일 이름으로 규칙을 짐작하지 않게.
    pub rule_key: Option<String>,
    /// [R12-T7] 휴지통 항목만: 미리보기 때 다시 질의한 항목 수(그 밖은 `None`).
    pub item_count: Option<u64>,
}

/// 규칙 번호 → 규칙 이름(없으면 `None`).
pub fn rule_key_of(conn: &Connection, rule_id: Option<i64>) -> rusqlite::Result<Option<String>> {
    match rule_id {
        Some(id) => conn.query_row("SELECT rule_key FROM cleanup_rules WHERE id = ?1", params![id], |r| r.get(0)).optional(),
        None => Ok(None),
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct PreviewTotals {
    pub count: u64,
    pub bytes: u64,
    pub irreversible_count: u64,
    /// 실행 즉시 늘어나는 공간(직접 삭제 + 다른 볼륨 격리). 같은 볼륨 격리·온라인 전용은 0(온라인 전용은 재어서만 말한다)
    pub freed_now_bytes: u64,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Preview {
    pub scan_id: i64,
    pub items: Vec<PreviewItem>,
    pub totals: PreviewTotals,
    /// 격리 항목이 있는데 보관함이 없다(오류 아님 — 고르기 화면으로)
    pub needs_quarantine_root: bool,
    /// 보관함 전체 경고(이동식)
    pub vault_warn: Vec<Text>,
    pub token: String,
}

impl PreviewItem {
    /// 경고 문구의 한국어(시험·호환).
    pub fn warn_ko(&self) -> Vec<&'static str> {
        self.warn.iter().map(|t| t.ko).collect()
    }
}

impl Preview {
    /// 보관함 전체 경고의 한국어(시험·호환).
    pub fn vault_warn_ko(&self) -> Vec<&'static str> {
        self.vault_warn.iter().map(|t| t.ko).collect()
    }
}

fn same_volume(item_path: &str, vault: &Vault) -> Option<bool> {
    let v = volume::volume_id_of_path(Path::new(item_path)).ok()?;
    Some(volume::canonical_volume_id(&v).unwrap_or(v) == *vault.volume_id())
}

/// 미리보기를 만들고 토큰을 발급한다. `vault` = 지금 쓸 수 있는 보관함(없거나 금지·분리면 `None`). 휴지통 뒷단 없음 — 휴지통 항목이
/// 있으면 `not_selectable`([`preview_with`] 에 뒷단을 넘겨야 한다).
pub fn preview(
    conn: &Connection,
    vault: Option<&Vault>,
    book: &mut PreviewBook,
    scan_id: i64,
    item_ids: &[i64],
    now: i64,
) -> Result<Preview, PreviewError> {
    preview_with(conn, vault, book, scan_id, item_ids, &NoRecycle, now)
}

/// [`preview`] + 휴지통 뒷단(R12-T5): 휴지통 항목(경로 = 드라이브 루트)은 지금 다시 질의한 크기·항목 수를 보이고 토큰에 묶는다.
/// 고정 드라이브가 아니게 됐거나 질의가 실패하면 `not_selectable`(이동식·네트워크 드라이브는 대상 아님 — M-8).
pub fn preview_with(
    conn: &Connection,
    vault: Option<&Vault>,
    book: &mut PreviewBook,
    scan_id: i64,
    item_ids: &[i64],
    recycle: &dyn RecycleBackend,
    now: i64,
) -> Result<Preview, PreviewError> {
    let recycle_rule: Option<i64> = conn
        .query_row("SELECT id FROM cleanup_rules WHERE rule_key = 'recycle_bin_empty' AND builtin = 1", [], |r| r.get(0))
        .optional()?;
    let mut snaps: Vec<RecycleSnap> = Vec::new();
    if item_ids.is_empty() {
        return Err(PreviewError::Invalid("no_items"));
    }
    if item_ids.len() > MAX_PREVIEW_ITEMS {
        return Err(PreviewError::Invalid("too_many_items"));
    }
    let status: Option<String> =
        conn.query_row("SELECT status FROM cleanup_scans WHERE id = ?1", params![scan_id], |r| r.get(0)).optional()?;
    if status.as_deref().and_then(ScanStatus::parse) != Some(ScanStatus::Done) {
        return Err(PreviewError::Invalid("scan_not_done"));
    }
    let mut seen = BTreeSet::new();
    let mut items = Vec::with_capacity(item_ids.len());
    let mut totals = PreviewTotals::default();
    let mut needs_root = false;
    for &id in item_ids {
        if !seen.insert(id) {
            return Err(PreviewError::Invalid("duplicate_item"));
        }
        let it = item(conn, id)?.ok_or(PreviewError::Invalid("unknown_item"))?;
        if it.scan_id != scan_id {
            return Err(PreviewError::Invalid("item_not_in_scan"));
        }
        if it.executed_action.is_some() {
            return Err(PreviewError::Invalid("already_executed"));
        }
        let disposition = it.proposed_action.ok_or(PreviewError::Invalid("unknown_action"))?;
        let mut size = u64::try_from(it.size_bytes).unwrap_or(0);
        let mut warn: Vec<Text> = Vec::new();
        let mut item_count: Option<u64> = None;
        let (reversible, sv, freed) = match disposition {
            ProposedAction::InfoOnly => return Err(PreviewError::Invalid("not_selectable")),
            // [R12-T5] 되돌릴 수 없는 항목(위험 I) — 실행은 위험 확인 토큰이 따로 필요하다(`storage.confirm_risk`)
            ProposedAction::DeleteIrreversible => {
                if it.rule_id.is_some() && it.rule_id == recycle_rule {
                    let snap = snap_for(recycle, id, &it.path).map_err(|_| PreviewError::Invalid("not_selectable"))?;
                    size = snap.info.bytes;
                    item_count = Some(snap.info.items);
                    snaps.push(snap);
                    warn.push(rs::WARN_RECYCLE_RECHECK);
                }
                warn.insert(0, rs::WARN_RISK_IRREVERSIBLE);
                totals.irreversible_count += 1;
                (false, None, size)
            }
            ProposedAction::DeleteRegenerable => {
                warn.push(rs::WARN_IRREVERSIBLE);
                totals.irreversible_count += 1;
                (false, None, size)
            }
            ProposedAction::Quarantine => match vault {
                Some(v) => {
                    let sv = same_volume(&it.path, v);
                    if sv == Some(true) {
                        warn.push(rs::WARN_SAME_DRIVE);
                    }
                    if v.removable() {
                        warn.push(rs::WARN_REMOVABLE);
                    }
                    (true, sv, if sv == Some(false) { size } else { 0 })
                }
                None => {
                    needs_root = true;
                    (true, None, 0)
                }
            },
            ProposedAction::OnlineOnly => {
                warn.push(rs::WARN_CLOUD_CHANGING);
                (true, None, 0)
            }
        };
        if it.category == Some(Category::WorkFolder) {
            warn.push(rs::WARN_GIT_UNKNOWN);
        }
        totals.count += 1;
        totals.bytes += size;
        totals.freed_now_bytes += freed;
        let rule_key = rule_key_of(conn, it.rule_id)?;
        items.push(PreviewItem { item_id: id, disposition, reversible, same_volume: sv, size_bytes: size, warn, rule_key, item_count });
    }
    let vault_warn = match vault {
        Some(v) if v.removable() && items.iter().any(|i| i.disposition == ProposedAction::Quarantine) => vec![rs::WARN_REMOVABLE],
        _ => Vec::new(),
    };
    let token = book.issue(PreviewGrant { scan_id, item_ids: item_ids.to_vec(), recycle: snaps }, now);
    Ok(Preview { scan_id, items, totals, needs_quarantine_root: needs_root, vault_warn, token })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn token_book_one_shot_and_ttl() {
        let mut b: TokenBook<u8> = TokenBook::new("t");
        let a = b.issue(1, 1_000);
        assert_eq!(b.peek(&a, 1_000 + PREVIEW_TTL_MS), Some(&1));
        assert_eq!(b.peek(&a, 1_001 + PREVIEW_TTL_MS), None, "10분 지남");
        assert_eq!(b.peek(&a, 999), None, "시계 뒤로");
        assert!(b.consume(&a));
        assert_eq!(b.peek(&a, 1_000), None, "1회용");
        assert!(!b.consume(&a));
        let c = b.issue(2, 2_000);
        assert_ne!(a, c);
        for i in 0..40 {
            b.issue(3, 2_000 + i);
        }
        assert_eq!(b.peek(&c, 2_100), None, "상한 32 — 오래된 것부터 버림");
    }
}
