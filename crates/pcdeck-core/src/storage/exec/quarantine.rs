//! 격리 주문 (MASTERPLAN-R3 D-6, F-03.8). 경로 경계 → 재측정(스캔 값과 비교) → 규칙 재일치(분류·경과일·재분석 지점·
//! 클라우드·보호 폴더) → 잠금 탐침(하나라도 잠기면 항목 전체 `locked` — D-4 B 규칙) → `storage::quarantine::r#move`.

use super::revalidate::{self, MeasureFail};
use super::{ExecDeps, Interrupted, ItemOutcome};
use crate::storage::fsops::FsError;
use crate::storage::pathguard::NormPath;
use crate::storage::preview::ItemRecord;
use crate::storage::quarantine::ledger;
use crate::storage::quarantine::r#move::{MoveRequest, quarantine_item};
use crate::storage::quarantine::vault::Vault;
use crate::storage::quarantine::QuarantineError;
use crate::storage::rules::{BuiltinRule, ItemKind, RANK_SYSTEM, RuleContext, builtin_rule_fits, is_old_enough};
use crate::storage::scan::{ItemMeasure, OsLister};
use crate::storage::types::{Category, ErrorDetail, ItemResult};
use rusqlite::Connection;

/// 이 분류·측정값이 지금도 격리 대상인가(경과일).
fn still_due(ctx: &RuleContext, kind: ItemKind, m: &ItemMeasure) -> bool {
    match kind {
        ItemKind::Builtin(r) if r.rank() == RANK_SYSTEM => false,
        ItemKind::Builtin(BuiltinRule::UserTemp) => is_old_enough(m.newest_ms, ctx.now_ms, BuiltinRule::UserTemp.min_age_days()),
        ItemKind::Builtin(r) if r.per_file_age() => m.old_files > 0,
        ItemKind::Builtin(r) => is_old_enough(m.own_mtime_ms, ctx.now_ms, r.min_age_days()),
        ItemKind::User(i) => ctx.user_rules.get(i).is_some_and(|u| is_old_enough(m.own_mtime_ms, ctx.now_ms, u.min_age_days)),
        ItemKind::Cloud(_) | ItemKind::Unknown => false,
    }
}

#[allow(clippy::too_many_arguments)]
pub(super) fn run(
    conn: &Connection,
    ctx: &RuleContext,
    vault: &Vault,
    it: &ItemRecord,
    p: &NormPath,
    scan_root: Option<&NormPath>,
    deps: &ExecDeps<'_>,
    now: i64,
) -> Result<ItemOutcome, Interrupted> {
    if let Err(o) = revalidate::boundary(ctx, it, p, scan_root, Some(vault)) {
        return Ok(o);
    }
    let kind = ctx.kind_for_row(it.rule_id, it.category.unwrap_or(Category::Unknown), p);
    let (entry, m) = match revalidate::measure_now(ctx, p, kind) {
        Ok(x) => x,
        Err(MeasureFail::Gone) => return Ok(ItemOutcome::new(it.id, ItemResult::ChangedSincePreview, None)),
        Err(MeasureFail::Os) => return Ok(ItemOutcome::new(it.id, ItemResult::Failed, None)),
    };
    let per_file = matches!(kind, ItemKind::Builtin(r) if r.per_file_age());
    if !revalidate::same_as_scan(it, &m, per_file) {
        return Ok(ItemOutcome::new(it.id, ItemResult::ChangedSincePreview, None));
    }
    if m.link_inside || entry.is_name_surrogate() {
        return Ok(ItemOutcome::new(it.id, ItemResult::RefusedPath, Some(ErrorDetail::ReparseInside)));
    }
    if m.cloud_inside || entry.is_cloud_placeholder() {
        return Ok(ItemOutcome::new(it.id, ItemResult::RefusedPath, Some(ErrorDetail::CloudPlaceholder)));
    }
    if m.protected_inside {
        return Ok(ItemOutcome::new(it.id, ItemResult::RefusedPath, None));
    }
    // 규칙 재일치(R3-D6): 행이 내장 규칙을 말하면 그 규칙이 지금 이 경로에 실제로 맞아야 한다(스캔과 같은 판정). 행의
    // `rule_id` 만 믿지 않는다. 사용자 규칙·클라우드·규칙 없는 항목(폴더 스캔)은 위의 루트 안·금지 위치 검사만.
    // 결과 = `skipped`(지금 이 항목은 이 규칙의 대상이 아님 — 경과일 미달과 같은 칸), `error_detail` 은 D-6 어휘에 맞는
    // 코드가 없어 비운다.
    if let ItemKind::Builtin(r) = kind
        && !builtin_rule_fits(ctx, &OsLister, r, p, &entry)
    {
        return Ok(ItemOutcome::new(it.id, ItemResult::Skipped, None));
    }
    if !still_due(ctx, kind, &m) {
        return Ok(ItemOutcome::new(it.id, ItemResult::Skipped, None));
    }
    match revalidate::any_locked(p, entry.is_dir()) {
        Ok(true) => return Ok(ItemOutcome::new(it.id, ItemResult::Locked, None)),
        Ok(false) => {}
        Err(e) if e.is_access_denied() => return Ok(ItemOutcome::new(it.id, ItemResult::Failed, Some(ErrorDetail::AccessDenied))),
        Err(_) => return Ok(ItemOutcome::new(it.id, ItemResult::Failed, None)),
    }
    let req = MoveRequest { item_id: Some(it.id), source: p, size_bytes: it.size_bytes };
    let r = quarantine_item(conn, vault, req, &deps.quarantine, now);
    let ledger_id = || ledger::latest_for_item(conn, it.id).ok().flatten().map(|r| r.id);
    let mut o = match r {
        Ok(out) => {
            let mut o = ItemOutcome::new(it.id, ItemResult::Ok, None);
            o.ledger_id = Some(out.ledger_id);
            o.bytes = if out.same_volume { 0 } else { out.bytes };
            return Ok(o);
        }
        Err(QuarantineError::Interrupted) => return Err(Interrupted),
        Err(QuarantineError::Fs(e)) => fs_outcome(it.id, &e),
        Err(QuarantineError::HashMismatch) => ItemOutcome::new(it.id, ItemResult::ChangedSincePreview, None),
        Err(_) => ItemOutcome::new(it.id, ItemResult::Failed, None),
    };
    o.ledger_id = ledger_id();
    Ok(o)
}

fn fs_outcome(id: i64, e: &FsError) -> ItemOutcome {
    if e.is_sharing_violation() {
        ItemOutcome::new(id, ItemResult::Locked, None)
    } else if e.is_access_denied() {
        ItemOutcome::new(id, ItemResult::Failed, Some(ErrorDetail::AccessDenied))
    } else if e.is_not_found() || *e == FsError::Refused("source_changed") {
        ItemOutcome::new(id, ItemResult::ChangedSincePreview, None)
    } else if *e == FsError::Refused("reparse_inside") {
        ItemOutcome::new(id, ItemResult::RefusedPath, Some(ErrorDetail::ReparseInside))
    } else if *e == FsError::Refused("cloud_placeholder") {
        ItemOutcome::new(id, ItemResult::RefusedPath, Some(ErrorDetail::CloudPlaceholder))
    } else if *e == FsError::Refused("vault_overlap") {
        ItemOutcome::new(id, ItemResult::RefusedPath, None)
    } else {
        ItemOutcome::new(id, ItemResult::Failed, None)
    }
}
