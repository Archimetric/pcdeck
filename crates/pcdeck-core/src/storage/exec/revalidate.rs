//! 실행 직전 재검사 (F-03.6·F-03.7, MASTERPLAN-R3 D-6 ②①③④).
//!
//! - 경로 경계: 정규화한 경로가 허용 루트(프로필·`%TEMP%`·사용자가 고른 폴더) 안, 항상 제외(pcdeck 데이터·`%TEMP%\claude`·
//!   **격리 보관함**) 밖, 로컬 드라이브, 드라이브 루트부터 대상까지 이름 대리 재분석 지점 없음. 등록된 클라우드 루트 안·
//!   시스템 경로 안은 거부(지우거나 옮기지 않는다 — §0 "클라우드 안").
//! - 재측정: 항목 자신은 부모 전체를 열거하지 않고 이름으로 찾는다(`fsops::read::find_by_name` — R3-T1 권고), 재는 것은 스캔과
//!   같은 엔진(`scan::measure_item`). 크기·최근 수정 시각이 스캔 값과 다르거나 사라졌으면 `changed_since_preview`(§8.4 —
//!   수정·삭제·정션 교체).
//! - 잠금 탐침: 지울·옮길 파일을 `DELETE` 접근 + 공유 전부 허용으로 열어 보고 바로 닫는다(`fsops::read::probe_delete_lock`).

use super::ItemOutcome;
use crate::storage::fsops::FsError;
use crate::storage::fsops::read::{self, DirEntry, LockProbe, Visit, WalkEvent};
use crate::storage::pathguard::{Boundary, NormPath, PathRefusal, guard_norm};
use crate::storage::preview::ItemRecord;
use crate::storage::quarantine::vault::Vault;
use crate::storage::rules::{ItemKind, RANK_SYSTEM, RuleContext};
use crate::storage::scan::{ItemMeasure, OsLister, measure_item};
use crate::storage::types::{ErrorDetail, ItemResult};

/// 경로 경계 재검사. 거부면 그 결과.
pub(crate) fn boundary(ctx: &RuleContext, it: &ItemRecord, p: &NormPath, scan_root: Option<&NormPath>, vault: Option<&Vault>) -> Result<(), ItemOutcome> {
    let mut allowed = ctx.roots.base_allowed();
    if let Some(r) = scan_root {
        allowed.push(r.clone());
    }
    let mut excluded: Vec<NormPath> = ctx.roots.excluded().to_vec();
    if let Some(v) = vault {
        excluded.push(v.root().clone());
        if v.root().is_within(p) {
            return Err(ItemOutcome::new(it.id, ItemResult::RefusedPath, None));
        }
    }
    if p.is_drive_root() {
        return Err(ItemOutcome::new(it.id, ItemResult::RefusedPath, None));
    }
    // 클라우드 루트·시스템 경로 안(조상 포함)은 지우거나 옮기지 않는다.
    if ctx.cloud_roots.iter().any(|c| p.is_within(&c.path)) {
        return Err(ItemOutcome::new(it.id, ItemResult::RefusedPath, Some(ErrorDetail::CloudPlaceholder)));
    }
    let mut cur = Some(p.clone());
    while let Some(a) = cur {
        if matches!(ctx.targets().exact(a.key()), Some(ItemKind::Builtin(r)) if r.rank() == RANK_SYSTEM) {
            return Err(ItemOutcome::new(it.id, ItemResult::RefusedPath, None));
        }
        cur = a.parent();
    }
    match guard_norm(p, &Boundary { allowed: &allowed, excluded: &excluded }) {
        Ok(()) => Ok(()),
        Err(PathRefusal::NotFound) => Err(ItemOutcome::new(it.id, ItemResult::ChangedSincePreview, None)),
        Err(r) => Err(ItemOutcome::new(it.id, r.item_result(), r.error_detail())),
    }
}

/// 재측정 실패.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum MeasureFail {
    Gone,
    Os,
}

/// 항목을 다시 잰다(이름으로 찾기 + 스캔과 같은 엔진).
pub(crate) fn measure_now(ctx: &RuleContext, p: &NormPath, kind: ItemKind) -> Result<(DirEntry, ItemMeasure), MeasureFail> {
    let parent = p.parent().ok_or(MeasureFail::Gone)?;
    let entry = match read::find_by_name(parent.as_path(), p.file_name()) {
        Ok(Some(e)) => e,
        Ok(None) => return Err(MeasureFail::Gone),
        Err(e) if e.is_not_found() => return Err(MeasureFail::Gone),
        Err(_) => return Err(MeasureFail::Os),
    };
    let m = measure_item(ctx, &OsLister, p, &entry, kind, None).map_err(|_| MeasureFail::Os)?;
    Ok((entry, m))
}

/// 스캔 값과 같은가 — 크기(캐시 규칙은 경과일 넘은 파일 합계 — 스캔이 그 값을 `size_bytes` 에 적었다)·최근 수정 시각.
pub(crate) fn same_as_scan(it: &ItemRecord, m: &ItemMeasure, per_file_age: bool) -> bool {
    let size = if per_file_age { m.old_bytes } else { m.bytes };
    i64::try_from(size).ok() == Some(it.size_bytes) && it.last_modified_at_ms == Some(m.newest_ms)
}

/// 항목 안(파일이면 그 파일)에 잠긴 파일이 하나라도 있는가. 이름 대리 재분석 지점에는 들어가지 않는다.
pub(crate) fn any_locked(p: &NormPath, is_dir: bool) -> Result<bool, FsError> {
    if !is_dir {
        return Ok(read::probe_delete_lock(p.as_path())? == LockProbe::Locked);
    }
    let mut locked = false;
    let mut err: Option<FsError> = None;
    read::walk(p.as_path(), &mut |ev| match ev {
        WalkEvent::Entry { path, entry, .. } => {
            if entry.is_name_surrogate() || entry.is_cloud_placeholder() {
                return Visit::Skip;
            }
            if entry.is_dir() {
                return Visit::Descend;
            }
            match read::probe_delete_lock(path) {
                Ok(LockProbe::Locked) => {
                    locked = true;
                    Visit::Stop
                }
                Ok(_) => Visit::Skip,
                Err(e) => {
                    err = Some(e);
                    Visit::Stop
                }
            }
        }
        WalkEvent::DirError { .. } => Visit::Descend,
    })?;
    if locked {
        return Ok(true);
    }
    match err {
        Some(e) if e.is_access_denied() => Ok(false), // 열어 볼 권한이 없는 파일 — 동작이 access_denied 로 남긴다
        Some(e) => Err(e),
        None => Ok(false),
    }
}
