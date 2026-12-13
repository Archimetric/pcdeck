//! 정리 실행 (F-03.6·F-03.7·F-00.13, MASTERPLAN-R3 D-6) — 미리보기 토큰 하나로 묶인 항목을 **한 개씩 순서대로**.
//!
//! 1. 의도 기록: 토큰의 항목에 `selected=1`·`executed_action`(의도)·`result=NULL` 을 한 트랜잭션으로 커밋 → **그 뒤** 토큰
//!    소모(R2 정정과 같음).
//! 2. 항목마다: 경로 재검사(pathguard) → 재검증(크기·최근 수정 시각·재분석 지점 — 미리보기 뒤 바뀌었으면
//!    `changed_since_preview`) → 규칙 재일치(경과일·`.git`·클라우드) → 잠금 탐침 → 동작 → 결과 커밋.
//! 3. 재시작 복구는 [`recover`] — `executed_action` 이 있고 `result` 가 NULL 이면 중단.
//! 4. 결과 요약 `event_log cleanup_event`(건수·바이트만).
//!
//! | 모듈 | 내용 |
//! |---|---|
//! | [`record`] | 의도·결과 쓰기, 결과 요약 |
//! | [`revalidate`] | 경로 재검사·재측정 비교·잠금 탐침 |
//! | [`regenerable`] | 직접 삭제 주문 — `remove_regenerable` 의 유일한 호출자(D-9 ④) |
//! | [`quarantine`] | 격리 주문 → `storage::quarantine::r#move` |
//! | [`recover`] | 시작 시 복구(원장 먼저, 그다음 항목) |
//! | [`recycle`] | 휴지통 실행기(R12-T5 — 셸 API, 드라이브별·재질의·NULL 금지) |
//!
//! C-1 실제 읽기 모드(`StorageRoots::allows_os_changes() == false`)면 OS 호출 전에 `LocalRefused`(기록도 하지 않음).
//!
//! [R12-T5] 되돌릴 수 없는 항목(`proposed_action='delete_irreversible'` — 내 계정 충돌 덤프·휴지통)은 위험 확인 증서
//! ([`crate::storage::risk::RiskProof`])가 그 항목을 덮을 때만 실행한다. 없으면 의도를 기록하기 **전에** `RiskNotConfirmed`(변경 0).
//! 휴지통 항목이 있으면 의도 기록 전에 드라이브마다 다시 질의해 미리보기보다 늘었으면 `PreviewExpired`(변경 0 — M-8).

pub mod quarantine;
pub mod record;
pub mod recover;
pub mod recycle;
pub mod regenerable;
pub mod revalidate;

use crate::cloud::fs::{ClientProbe, CloudFs, WinClientProbe, WinCloudFs};
use crate::cloud::online_only::{self, ApplyRequest};
use crate::cloud::CloudError;
use crate::event_log::Actor;
use crate::storage::fault::{FaultPoint, hit};
use crate::storage::pathguard::{NormPath, normalize};
use crate::storage::preview::{self, ItemRecord, PreviewBook, PreviewGrant};
use crate::storage::quarantine::QuarantineOptions;
use crate::storage::quarantine::vault::Vault;
use crate::storage::risk::RiskProof;
use crate::storage::rules::{BuiltinRule, ItemKind, RuleContext};
use crate::storage::scan::CancelToken;
use crate::storage::types::{Category, CloudActionResult, CloudTrust, ErrorDetail, ExecutedAction, ItemResult, ProposedAction};
use recycle::{OsRecycle, RecycleBackend};
use rusqlite::Connection;
use std::fmt;
use std::path::Path;

static WIN_CLOUD_FS: WinCloudFs = WinCloudFs;
static WIN_CLIENT_PROBE: WinClientProbe = WinClientProbe;
static OS_RECYCLE: OsRecycle = OsRecycle;

/// 실행이 쓰는 주입점.
#[derive(Clone, Copy)]
pub struct ExecDeps<'a> {
    pub cloud_fs: &'a dyn CloudFs,
    pub cloud_probe: &'a dyn ClientProbe,
    pub quarantine: QuarantineOptions<'a>,
    pub cancel: Option<&'a CancelToken>,
    /// [R12-T5] 휴지통 뒷단(운영 앱 = 실제, 그 밖 = 대상 없음, 시험 = 가짜)
    pub recycle: &'a dyn RecycleBackend,
}

impl ExecDeps<'_> {
    /// 운영 값(실제 OS, 훅 없음).
    pub fn os() -> ExecDeps<'static> {
        ExecDeps {
            cloud_fs: &WIN_CLOUD_FS,
            cloud_probe: &WIN_CLIENT_PROBE,
            quarantine: QuarantineOptions::default(),
            cancel: None,
            recycle: &OS_RECYCLE,
        }
    }
}

/// 실행 거부·중단.
#[derive(Debug)]
pub enum ExecError {
    /// 토큰 없음·만료·사용됨(`PREVIEW_EXPIRED`)
    PreviewExpired,
    /// 격리 항목이 있는데 보관함이 없다·금지 위치·분리(`QUARANTINE_ROOT_REQUIRED`)
    QuarantineRootRequired,
    /// C-1 실제 읽기 모드(`LOCAL_REFUSED`)
    LocalRefused,
    /// 토큰의 항목이 지금은 실행할 수 없다(이미 실행됨 등 — `INVALID_REQUEST`)
    Invalid(&'static str),
    /// [R12-T5] 되돌릴 수 없는 항목인데 위험 확인 증서가 그 항목을 덮지 않는다(`RISK_NOT_CONFIRMED`) — 변경 0
    RiskNotConfirmed,
    /// 시험 중단 훅(그 순간 상태 그대로 — 재시작 복구가 마감)
    Interrupted,
    Db(rusqlite::Error),
}

impl fmt::Display for ExecError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            ExecError::PreviewExpired => f.write_str("preview expired"),
            ExecError::QuarantineRootRequired => f.write_str("quarantine vault location not chosen"),
            ExecError::LocalRefused => f.write_str("read-only measuring mode does not change files"),
            ExecError::Invalid(why) => write!(f, "execution refused ({why})"),
            ExecError::RiskNotConfirmed => f.write_str("irreversible items were not confirmed in the warning dialog"),
            ExecError::Interrupted => f.write_str("interrupted"),
            ExecError::Db(e) => write!(f, "execution record failed: {e}"),
        }
    }
}

impl std::error::Error for ExecError {}

impl From<rusqlite::Error> for ExecError {
    fn from(e: rusqlite::Error) -> Self {
        ExecError::Db(e)
    }
}

/// 항목 하나의 결과.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ItemOutcome {
    pub item_id: i64,
    pub result: ItemResult,
    pub error_detail: Option<ErrorDetail>,
    pub ledger_id: Option<i64>,
    /// 실제로 비우거나 옮긴 바이트
    pub bytes: u64,
    /// [R12-T5] 휴지통 항목: 비운 뒤 다시 질의한 그 드라이브 휴지통의 남은 크기(다시 질의하지 못했으면 `None`). 그 밖 항목은 `None`.
    pub remaining_bytes: Option<u64>,
}

impl ItemOutcome {
    pub(crate) fn new(item_id: i64, result: ItemResult, error_detail: Option<ErrorDetail>) -> ItemOutcome {
        ItemOutcome { item_id, result, error_detail, ledger_id: None, bytes: 0, remaining_bytes: None }
    }
}

/// 실행 결과 요약(경로 없음).
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct ExecOutcome {
    pub scan_id: i64,
    pub ok_count: u64,
    pub locked_count: u64,
    pub changed_count: u64,
    pub failed_count: u64,
    pub skipped_count: u64,
    pub refused_count: u64,
    pub bytes_total: u64,
    /// [R12-T5] 휴지통 항목을 비운 뒤 다시 질의한 남은 크기 합(휴지통 항목이 없으면 0)
    pub recycle_remaining_bytes: u64,
    pub items: Vec<ItemOutcome>,
}

impl ExecOutcome {
    fn add(&mut self, o: ItemOutcome) {
        self.recycle_remaining_bytes += o.remaining_bytes.unwrap_or(0);
        match o.result {
            ItemResult::Ok => {
                self.ok_count += 1;
                self.bytes_total += o.bytes;
            }
            ItemResult::Locked => self.locked_count += 1,
            ItemResult::ChangedSincePreview => self.changed_count += 1,
            ItemResult::Failed => self.failed_count += 1,
            ItemResult::Skipped => self.skipped_count += 1,
            ItemResult::RefusedPath => self.refused_count += 1,
        }
        self.items.push(o);
    }
}

/// 항목 처리 중 시험 중단.
pub(crate) struct Interrupted;

pub(crate) fn fault(deps: &ExecDeps<'_>, p: FaultPoint) -> Result<(), Interrupted> {
    if hit(deps.quarantine.fault, p) { Err(Interrupted) } else { Ok(()) }
}

fn intent_of(a: ProposedAction) -> Option<ExecutedAction> {
    match a {
        // [R12-T5] 되돌릴 수 없는 삭제도 의도는 `deleted` — 위험 확인 증서·`risk_confirmed=1` 이 따로 막는다
        ProposedAction::DeleteRegenerable | ProposedAction::DeleteIrreversible => Some(ExecutedAction::Deleted),
        ProposedAction::Quarantine => Some(ExecutedAction::Quarantined),
        ProposedAction::OnlineOnly => Some(ExecutedAction::OnlineOnly),
        ProposedAction::InfoOnly => None,
    }
}

/// 토큰으로 실행: 토큰 확인 → [`execute`] → 의도 커밋 뒤 토큰 소모. 위험 확인 증서 없음(되돌릴 수 없는 항목이 있으면
/// `RiskNotConfirmed`) — 증서와 함께 실행하려면 [`execute_token_confirmed`].
pub fn execute_token(
    conn: &Connection,
    ctx: &RuleContext,
    vault: Option<&Vault>,
    book: &mut PreviewBook,
    token: &str,
    deps: &ExecDeps<'_>,
    now: i64,
) -> Result<ExecOutcome, ExecError> {
    execute_token_confirmed(conn, ctx, vault, book, token, None, deps, now)
}

/// [`execute_token`] + 위험 확인 증서(`storage::risk::StorageRisk::take` 가 만든 것).
#[allow(clippy::too_many_arguments)]
pub fn execute_token_confirmed(
    conn: &Connection,
    ctx: &RuleContext,
    vault: Option<&Vault>,
    book: &mut PreviewBook,
    token: &str,
    risk: Option<&RiskProof>,
    deps: &ExecDeps<'_>,
    now: i64,
) -> Result<ExecOutcome, ExecError> {
    let grant = book.peek(token, now).cloned().ok_or(ExecError::PreviewExpired)?;
    execute(conn, ctx, vault, &grant, risk, &mut || {
        book.consume(token);
    }, deps, now)
}

/// 실행. `on_recorded` = 의도를 커밋한 직후 한 번 불린다(토큰 소모 자리). `risk` = 위험 확인 증서(되돌릴 수 없는 항목에 필수).
#[allow(clippy::too_many_arguments)]
pub fn execute(
    conn: &Connection,
    ctx: &RuleContext,
    vault: Option<&Vault>,
    grant: &PreviewGrant,
    risk: Option<&RiskProof>,
    on_recorded: &mut dyn FnMut(),
    deps: &ExecDeps<'_>,
    now: i64,
) -> Result<ExecOutcome, ExecError> {
    if !ctx.roots.allows_os_changes() {
        return Err(ExecError::LocalRefused);
    }
    let mut items: Vec<(ItemRecord, ExecutedAction)> = Vec::with_capacity(grant.item_ids.len());
    for &id in &grant.item_ids {
        let it = preview::item(conn, id)?.ok_or(ExecError::Invalid("unknown_item"))?;
        if it.scan_id != grant.scan_id || it.executed_action.is_some() {
            return Err(ExecError::Invalid("already_executed"));
        }
        let intent = it.proposed_action.and_then(intent_of).ok_or(ExecError::Invalid("not_selectable"))?;
        items.push((it, intent));
    }
    // [R12-T5] 되돌릴 수 없는 항목 = 위험 확인 증서가 덮어야 한다(F-00.17). 의도 기록 전 — 변경 0.
    if items
        .iter()
        .any(|(it, _)| it.proposed_action == Some(ProposedAction::DeleteIrreversible) && !risk.is_some_and(|r| r.covers(it.id)))
    {
        return Err(ExecError::RiskNotConfirmed);
    }
    if vault.is_none() && items.iter().any(|(_, a)| *a == ExecutedAction::Quarantined) {
        return Err(ExecError::QuarantineRootRequired);
    }
    // [R12-T5] 휴지통 항목: 미리본 드라이브를 다시 질의해 늘었으면 아무것도 하지 않는다(M-8 — 비우기 호출 0).
    if recycle::recheck(deps.recycle, &grant.recycle).is_err() {
        return Err(ExecError::PreviewExpired);
    }
    record::record_intent(conn, &items, now)?;
    on_recorded();
    let mut out = ExecOutcome { scan_id: grant.scan_id, ..ExecOutcome::default() };
    if fault(deps, FaultPoint::ExecRecorded).is_err() {
        return Err(ExecError::Interrupted);
    }
    let scan_root = record::scan_root(conn, grant.scan_id)?;
    let mut cancelled = false;
    for (it, intent) in &items {
        if fault(deps, FaultPoint::BeforeItemAction(it.id)).is_err() {
            return Err(ExecError::Interrupted);
        }
        // 취소는 항목 사이에서만 본다(항목 도중에 멈추면 격리 복사의 부분 사본이 남는다). 취소 뒤 항목은 손대지 않고
        // `skipped` 로 결과 칸을 채운다 — 의도만 있고 결과가 없는 행(재시작 복구 대상)을 남기지 않는다.
        cancelled = cancelled || deps.cancel.is_some_and(CancelToken::is_cancelled);
        if cancelled {
            let o = ItemOutcome::new(it.id, ItemResult::Skipped, None);
            record::record_result(conn, &o, now)?;
            out.add(o);
            continue;
        }
        let o = match run_item(conn, ctx, vault, grant, it, *intent, scan_root.as_ref(), deps, now) {
            Ok(o) => o,
            Err(Interrupted) => return Err(ExecError::Interrupted),
        };
        record::record_result(conn, &o, now)?;
        out.add(o);
    }
    record::log_summary(conn, &out, now);
    Ok(out)
}

#[allow(clippy::too_many_arguments)]
fn run_item(
    conn: &Connection,
    ctx: &RuleContext,
    vault: Option<&Vault>,
    grant: &PreviewGrant,
    it: &ItemRecord,
    intent: ExecutedAction,
    scan_root: Option<&NormPath>,
    deps: &ExecDeps<'_>,
    now: i64,
) -> Result<ItemOutcome, Interrupted> {
    // [R12-T5] 휴지통 항목(행의 규칙 = `recycle_bin_empty`)은 파일 시스템 경로가 아니다(경로 = 드라이브 루트) — 셸 실행기로만.
    let recycle_rule = ctx.rule_ids.get(&BuiltinRule::RecycleBinEmpty).copied();
    if intent == ExecutedAction::Deleted && it.rule_id.is_some() && it.rule_id == recycle_rule {
        let snap = grant.recycle.iter().find(|s| s.item_id == it.id);
        return recycle::run(it, snap, deps);
    }
    let p = match normalize(Path::new(&it.path)) {
        Ok(p) => p,
        Err(r) => return Ok(ItemOutcome::new(it.id, ItemResult::RefusedPath, r.error_detail())),
    };
    match intent {
        ExecutedAction::Deleted => {
            let irreversible = it.proposed_action == Some(ProposedAction::DeleteIrreversible);
            regenerable::run(ctx, it, &p, scan_root, vault, irreversible, deps)
        }
        ExecutedAction::Quarantined => match vault {
            Some(v) => quarantine::run(conn, ctx, v, it, &p, scan_root, deps, now),
            None => Ok(ItemOutcome::new(it.id, ItemResult::Skipped, None)),
        },
        ExecutedAction::OnlineOnly => online_only_item(conn, ctx, it, &p, deps, now),
    }
}

/// 온라인 전용 항목(클라우드 루트 1개 = 항목 1개): `verified` 루트만(실험적은 `cloud.apply` 의 두 번째 확인으로만 — 여기서는
/// 건너뜀). 동작은 R3-T2 `cloud::online_only::apply`(속성만, 삭제·이동 0). 효과는 5분 뒤 재측정으로만 말하므로 바이트는 0.
fn online_only_item(
    conn: &Connection,
    ctx: &RuleContext,
    it: &ItemRecord,
    p: &NormPath,
    deps: &ExecDeps<'_>,
    now: i64,
) -> Result<ItemOutcome, Interrupted> {
    let kind = ctx.kind_for_row(it.rule_id, it.category.unwrap_or(Category::Unknown), p);
    let root = match kind {
        ItemKind::Cloud(i) => ctx.cloud_roots.get(i),
        _ => None,
    };
    let Some(root) = root else { return Ok(ItemOutcome::new(it.id, ItemResult::RefusedPath, None)) };
    if root.trust != CloudTrust::Verified {
        return Ok(ItemOutcome::new(it.id, ItemResult::Skipped, None));
    }
    let cancel = deps.cancel;
    let r = online_only::apply(
        conn,
        deps.cloud_fs,
        deps.cloud_probe,
        ApplyRequest { root_id: root.id, path: p.as_path(), confirm_experimental: false },
        Actor::User,
        &|| cancel.is_some_and(CancelToken::is_cancelled),
        now,
    );
    fault(deps, FaultPoint::AfterItemOs(it.id))?;
    Ok(match r {
        Ok(o) if o.result != CloudActionResult::Failed => ItemOutcome::new(it.id, ItemResult::Ok, None),
        Ok(_) => ItemOutcome::new(it.id, ItemResult::Failed, None),
        Err(CloudError::ClientNotRunning) | Err(CloudError::Cancelled) => ItemOutcome::new(it.id, ItemResult::Skipped, None),
        Err(CloudError::NotUnderRoot) | Err(CloudError::InvalidPath(_)) => {
            ItemOutcome::new(it.id, ItemResult::RefusedPath, Some(ErrorDetail::ReparseInside))
        }
        Err(_) => ItemOutcome::new(it.id, ItemResult::Failed, None),
    })
}
