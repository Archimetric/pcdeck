//! 직접 삭제 주문 (§3.4.1 A, MASTERPLAN-R3 D-6·D-7). `fsops::remove::remove_regenerable` 의 **유일한 호출자**(D-9 ④).
//!
//! 순서: 경로 경계 → 증서(`rules::prove_regenerable` — A 상수 일치·경과일·`.git`·클라우드·재분석 지점·승인 스위치, DB 규칙
//! 행은 보지 않음) → 증서가 잰 값과 스캔 값 비교(다르면 `changed_since_preview`) → 잠금 탐침(`user_temp` 는 하나라도 잠기면
//! 항목 전체 `locked` — K-49 ③, 캐시는 잠긴 파일만 남김) → 삭제 → 결과.
//!
//! 결과 칸(D-6 ⑥): 다 지움 = `ok`, 캐시에서 잠긴 파일만 남김 = `ok` + `partial_locked`, 아무것도 못 지우고 잠김 = `locked`,
//! 권한 = `failed` + `access_denied`(F-00.7 — 다음 항목으로), 대상이 증서와 달라짐 = `changed_since_preview`.

use super::revalidate::{self, MeasureFail};
use super::{ExecDeps, Interrupted, ItemOutcome, fault};
use crate::storage::fault::{FaultPoint, hit};
use crate::storage::fsops::remove::{RemoveReport, remove_regenerable};
use crate::storage::pathguard::NormPath;
use crate::storage::preview::ItemRecord;
use crate::storage::quarantine::vault::Vault;
use crate::storage::rules::{BuiltinRule, ItemKind, RuleContext, prove_regenerable};
use crate::storage::types::{Category, ErrorDetail, ItemResult, RuleKind};

fn changed(id: i64) -> ItemOutcome {
    ItemOutcome::new(id, ItemResult::ChangedSincePreview, None)
}

/// `irreversible` = 행의 처분이 `delete_irreversible`(R12-T5 — 위험 확인 증서는 `exec::execute` 가 이미 확인). 증서의 규칙 종류가 행의
/// 처분과 맞아야 지운다: `delete_regenerable` 행은 `regenerable_delete` 규칙만, `delete_irreversible` 행은 `irreversible_delete` 규칙만
/// (DB 를 고쳐 처분만 바꾼 행이 위험 확인 없이 덤프를 지우거나, 위험 경로로 다른 규칙을 지우는 길을 막는다 — D-5 와 같은 원칙).
pub(super) fn run(
    ctx: &RuleContext,
    it: &ItemRecord,
    p: &NormPath,
    scan_root: Option<&NormPath>,
    vault: Option<&Vault>,
    irreversible: bool,
    deps: &ExecDeps<'_>,
) -> Result<ItemOutcome, Interrupted> {
    if let Err(o) = revalidate::boundary(ctx, it, p, scan_root, vault) {
        return Ok(o);
    }
    let proof = match prove_regenerable(ctx, p.as_path()) {
        Ok(pr) => {
            let want = if irreversible { RuleKind::IrreversibleDelete } else { RuleKind::RegenerableDelete };
            if pr.rule().table_kind() != want {
                return Ok(ItemOutcome::new(it.id, ItemResult::RefusedPath, None));
            }
            if !revalidate::same_as_scan(it, pr.measure(), pr.per_file_age()) {
                return Ok(changed(it.id));
            }
            pr
        }
        Err(refusal) => {
            // 바뀌어서 거부된 것이면 `changed_since_preview`, 아니면 거부 사유 그대로.
            let kind = ctx.kind_for_row(it.rule_id, it.category.unwrap_or(Category::Unknown), p);
            let per_file = matches!(kind, ItemKind::Builtin(r) if r.per_file_age());
            return Ok(match revalidate::measure_now(ctx, p, kind) {
                Err(MeasureFail::Gone) => changed(it.id),
                Ok((_, m)) if !revalidate::same_as_scan(it, &m, per_file) => changed(it.id),
                _ => ItemOutcome::new(it.id, refusal.item_result(), refusal.error_detail()),
            });
        }
    };
    if proof.rule() == BuiltinRule::UserTemp {
        match revalidate::any_locked(proof.path(), proof.is_directory()) {
            Ok(true) => return Ok(ItemOutcome::new(it.id, ItemResult::Locked, None)),
            Ok(false) => {}
            Err(e) if e.is_access_denied() => return Ok(ItemOutcome::new(it.id, ItemResult::Failed, Some(ErrorDetail::AccessDenied))),
            Err(_) => return Ok(ItemOutcome::new(it.id, ItemResult::Failed, None)),
        }
    }
    let per_file = proof.per_file_age();
    let id = it.id;
    let hook = deps.quarantine.fault;
    let rep = remove_regenerable(proof, &mut |k| !hit(hook, FaultPoint::DuringRegenerableRemove(id, k)));
    if rep.stopped {
        return Err(Interrupted);
    }
    fault(deps, FaultPoint::AfterItemOs(id))?;
    let (result, detail) = map_report(&rep, per_file);
    let mut o = ItemOutcome::new(id, result, detail);
    o.bytes = rep.bytes_removed;
    Ok(o)
}

/// 삭제 결과 → 결과 칸.
pub(crate) fn map_report(rep: &RemoveReport, per_file: bool) -> (ItemResult, Option<ErrorDetail>) {
    if rep.root_mismatch || rep.root_missing {
        return (ItemResult::ChangedSincePreview, None);
    }
    let removed_any = rep.files_removed > 0 || rep.dirs_removed > 0;
    let done = if per_file { rep.locked == 0 && rep.access_denied == 0 && rep.refused == 0 && rep.other_errors == 0 } else { rep.complete() };
    if done {
        return (ItemResult::Ok, None);
    }
    if rep.refused > 0 && !removed_any {
        return (ItemResult::RefusedPath, Some(ErrorDetail::ReparseInside));
    }
    if rep.locked > 0 {
        return if removed_any { (ItemResult::Ok, Some(ErrorDetail::PartialLocked)) } else { (ItemResult::Locked, None) };
    }
    if rep.access_denied > 0 {
        return (if removed_any { ItemResult::Ok } else { ItemResult::Failed }, Some(ErrorDetail::AccessDenied));
    }
    if rep.refused > 0 {
        return (ItemResult::Ok, Some(ErrorDetail::ReparseInside));
    }
    if rep.other_errors > 0 && !removed_any {
        return (ItemResult::Failed, None);
    }
    // 규칙상 남긴 파일(삭제 중 새로 바뀜)·비어 있지 않은 폴더 — 지운 만큼은 지웠다
    (ItemResult::Ok, None)
}
