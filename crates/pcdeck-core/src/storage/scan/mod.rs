//! 저장공간 스캔 — 읽기 전용 (F-03.1·F-03.2·F-03.21, MASTERPLAN-R3 D-3·D-4).
//!
//! | 모듈 | 내용 |
//! |---|---|
//! | [`lister`] | 열거 계층(운영 = `fsops::read`, 시험 = 가짜 계층) |
//! | [`engine`] | 분할 걷기 — 스캔·직접 삭제 증서·실행 전 재측정이 같은 코드로 잰다 |
//! | [`finalize`] | 항목 → `cleanup_items` 행(처분·미리 선택·설명·스캔 시점 거부 사유) |
//! | [`record`] | `cleanup_scans`·`cleanup_items` 쓰기(2,000행 묶음) |
//! | [`cancel`] | 취소 신호·진행 값(메모리 안에만) |
//! | [`thread`] | 스캔 스레드 준비 — 배경 처리 모드 + 자리표시자 노출 |
//! | [`system`] | 시스템 폴더 합계의 마지막 측정값(R3-D8 · R3-D2 — `rules` 는 저장값을 싣고 24시간 느린 큐가 다시 잰다) |
//!
//! 범위 3종(`cleanup_scans.scope`):
//! - `rules`(R3-D1, 2026-11-12 — U-34 실측에서 프로필 전체 보행이 227초로 예산 120초를 넘어 좁힘): 고정 규칙 경로만 —
//!   시스템 드라이브 루트의 §3.4.1 C 파일·폴더, `%WINDIR%`·Program Files(①, 크기만), `%TEMP%` 최상위 항목, 캐시 4종,
//!   브라우저 캐시, 모델 폴더 3곳, 사용자 규칙 폴더(②′), 등록된 클라우드 루트(②). 프로필 나머지는 걷지 않으므로
//!   "알 수 없음" 행이 없다. `%WINDIR%`·Program Files 합계는 저장값이 있으면 걷지 않고 그 값을 싣는다([`system`], R3-D8).
//! - `profile_large`: 프로필 전체를 걷는다. 프로필 어디에나 있을 수 있는 `dev_build_outputs`·`git_work_folder`·
//!   `large_files_profile` 항목은 **이 범위에서만** 행이 된다(격리 제안). `rules` 의 고정 규칙 경로(캐시 4종·브라우저 캐시·
//!   `%TEMP%` 바로 아래·모델 폴더) 항목도 그 규칙의 분류로 행이 된다(R3-D8 안 B 앞부분). 그 밖에 바로 아래 폴더 상위 N(=30,
//!   위 항목·큰 파일 몫을 뺀 크기, 크기만) — 그중 크기 상위 3개 "알 수 없음" 폴더는 그 바로 아래 폴더 상위 N 으로 한 단계 더
//!   내려 싣는다(R3-D8 안 A) — 과 큰 파일 상위 N. 앱 데이터 폴더(프로필\`AppData` 의 `Local`·`Roaming`·`LocalLow`)는 크기와
//!   관계없이 두 단계(`AppData\Local\<앱>` 과 그 바로 아래)까지 상위 N + 나머지 행으로 펼친다(E3 ⓓ-2, 분류는 그대로 — 크기만).
//! - `folder`: 사용자가 고른 폴더 하나 — 그 폴더 자신이 규칙에 맞으면(클라우드 루트 안·사용자 규칙·A 규칙 경로·`.git`)
//!   항목 하나, 아니면 바로 아래 항목 단위로 같은 분류.
//!
//! 스캔은 파일 내용을 열지 않는다. 취소되면 항목을 쓰지 않고 스캔 행만 `cancelled` 로 마감한다(덜 잰 크기를 보여 주지 않음).

pub mod cancel;
pub mod engine;
pub mod finalize;
pub mod lister;
pub mod record;
pub mod system;
pub mod thread;

pub use cancel::{CancelToken, Progress, ProgressSnapshot};
pub use engine::{ItemMeasure, ancestor_has_git, find_entry, measure_item};
pub use finalize::ItemRow;
pub use lister::{Lister, OsLister};

use crate::storage::pathguard::{NormPath, PathRefusal, check_local_drive, check_no_surrogate_chain, normalize};
use crate::storage::rules::{self, BuiltinRule, ItemKind, RANK_SYSTEM, RuleContext};
use crate::storage::types::{Category, ProposedAction, ScanScope, ScanStatus};
use engine::{Engine, FindError, LargeCollect, Owner, walk_path_as_item, walk_path_as_item_checked, walk_system_drive};
use rusqlite::Connection;
use std::fmt;
use std::path::PathBuf;
use std::sync::atomic::Ordering;
use std::time::Instant;

/// 스캔 1회 `cleanup_items` 상한(D-3). 넘으면 남은 것은 분류 합계에만 더하고 "일부만 표시" 를 진행 값에 싣는다.
pub const ITEM_ROW_CAP: usize = 50_000;
/// `profile_large` 상위 N(D-3 확정, 03 정정 목록).
pub const TOP_N: usize = 30;
/// `profile_large` 에서 한 단계 더 내려 보여 줄 "알 수 없음" 폴더 수(R3-D8 안 A — CTO 결정 2026-11-15).
pub const EXPAND_UNKNOWN: usize = 3;
/// `profile_large` 에서 앱 데이터 폴더(프로필\`AppData` 바로 아래 [`APP_DATA_DIRS`])를 크기와 관계없이 몇 단계까지 펼쳐 보이나
/// (E3 ⓓ-2 — 04-metrics 2026-11-16 정정, 제품 결정 "펼치기 + 기준 변경"). 2 = `AppData\Local\<앱>` 과 그 바로 아래.
pub const APP_DATA_DEPTH: u8 = 2;
/// 프로필 바로 아래 앱 데이터 부모 폴더 이름.
pub const APP_DATA_PARENT: &str = "AppData";
/// 앱 데이터 폴더 이름(대소문자 무시).
pub const APP_DATA_DIRS: [&str; 3] = ["Local", "Roaming", "LocalLow"];

/// 프로필 바로 아래 `AppData` 인가(이름만 — 대소문자 무시).
pub(crate) fn is_app_data_parent(p: &std::path::Path) -> bool {
    p.file_name().and_then(|n| n.to_str()).is_some_and(|n| n.eq_ignore_ascii_case(APP_DATA_PARENT))
}

/// `AppData` 바로 아래 앱 데이터 폴더 이름인가(대소문자 무시).
pub(crate) fn is_app_data_dir_name(name: &str) -> bool {
    APP_DATA_DIRS.iter().any(|d| d.eq_ignore_ascii_case(name))
}

/// 상한 값(시험이 작은 값으로 상한 동작을 확인할 때만 바꾼다).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ScanLimits {
    pub item_cap: usize,
    pub top_n: usize,
}

impl Default for ScanLimits {
    fn default() -> ScanLimits {
        ScanLimits { item_cap: ITEM_ROW_CAP, top_n: TOP_N }
    }
}

/// `storage.scan` 입력.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ScanRequest {
    pub scope: ScanScope,
    pub root_path: Option<PathBuf>,
}

/// 요청 거부(IF-09 `INVALID_REQUEST`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ScanRequestError {
    RootPathRequired,
    RootPathNotAllowed,
    Path(PathRefusal),
    InsideSystem,
    NotADirectory,
    /// 열거만으로 내려받는 클라우드 폴더
    CloudPlaceholderRoot,
}

impl ScanRequestError {
    pub fn message_ko(self) -> &'static str {
        self.text().ko
    }

    /// 사람용 문구(문구 표 `resp_storage.rs`).
    pub fn text(self) -> crate::i18n::Text {
        use crate::i18n::table::resp_storage as rs;
        match self {
            ScanRequestError::RootPathRequired => rs::SR_ROOT_REQUIRED,
            ScanRequestError::RootPathNotAllowed => rs::SR_ROOT_NOT_ALLOWED,
            ScanRequestError::Path(PathRefusal::NetworkDrive) => rs::SR_NETWORK,
            ScanRequestError::Path(PathRefusal::NameSurrogate) => rs::SR_LINK,
            ScanRequestError::Path(PathRefusal::Excluded) => rs::SR_EXCLUDED,
            ScanRequestError::Path(PathRefusal::DriveRoot) => rs::SR_DRIVE_ROOT,
            ScanRequestError::Path(PathRefusal::NotFound) => rs::SR_NOT_FOUND,
            ScanRequestError::Path(_) => rs::SR_PATH,
            ScanRequestError::InsideSystem => rs::SR_SYSTEM,
            ScanRequestError::NotADirectory => rs::SR_NOT_DIR,
            ScanRequestError::CloudPlaceholderRoot => rs::SR_CLOUD_PLACEHOLDER,
        }
    }
}

impl fmt::Display for ScanRequestError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.message_ko())
    }
}

impl std::error::Error for ScanRequestError {}

#[derive(Debug)]
pub enum ScanStartError {
    Request(ScanRequestError),
    Db(rusqlite::Error),
}

impl fmt::Display for ScanStartError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            ScanStartError::Request(e) => write!(f, "{e}"),
            ScanStartError::Db(e) => write!(f, "scan record failed: {e}"),
        }
    }
}

impl std::error::Error for ScanStartError {}

impl From<rusqlite::Error> for ScanStartError {
    fn from(e: rusqlite::Error) -> ScanStartError {
        ScanStartError::Db(e)
    }
}

/// [`begin`] 이 돌려주는 표 — [`execute`] 에 넘긴다.
#[derive(Clone, Debug)]
pub struct ScanTicket {
    pub scan_id: i64,
    pub scope: ScanScope,
    root: Option<NormPath>,
}

/// 스캔 결과 요약(경로 없음 — 로그·이벤트에 그대로 실어도 된다).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ScanOutcome {
    pub scan_id: i64,
    pub status: ScanStatus,
    pub rows_written: usize,
    /// 찾은 항목 수(상한을 넘어 쓰지 않은 것 포함)
    pub items_found: u64,
    pub truncated: bool,
    pub bytes_seen: u64,
    /// 분류별 바이트([`Category::ALL`] 순서) — 쓴 행 + 상한을 넘은 항목
    pub category_bytes: [u64; 7],
    pub entries_seen: u64,
    pub dir_errors: u64,
    pub surrogates_not_followed: u64,
    pub unattributed_bytes: u64,
    pub exposure: Option<thread::ExposureReport>,
    pub background: Option<thread::Background>,
    pub elapsed_ms: u64,
    /// 시스템 폴더 합계를 걸었나·저장값을 실었나(R3-D8)
    pub system_sizes: system::SystemSizesUse,
}

/// 요청 검사(OS 읽기만). `folder` 는 고른 폴더를 정규화해 돌려준다.
pub fn validate(ctx: &RuleContext, lister: &dyn Lister, req: &ScanRequest) -> Result<Option<NormPath>, ScanRequestError> {
    match req.scope {
        ScanScope::Rules | ScanScope::ProfileLarge => {
            if req.root_path.is_some() {
                return Err(ScanRequestError::RootPathNotAllowed);
            }
            Ok(None)
        }
        ScanScope::Folder => {
            let raw = req.root_path.as_ref().ok_or(ScanRequestError::RootPathRequired)?;
            let p = normalize(raw).map_err(ScanRequestError::Path)?;
            if p.is_drive_root() {
                return Err(ScanRequestError::Path(PathRefusal::DriveRoot));
            }
            check_local_drive(&p).map_err(ScanRequestError::Path)?;
            if ctx.roots.is_excluded(&p) {
                return Err(ScanRequestError::Path(PathRefusal::Excluded));
            }
            let mut cur = Some(p.clone());
            while let Some(a) = cur {
                if matches!(ctx.targets().exact(a.key()), Some(ItemKind::Builtin(r)) if r.rank() == RANK_SYSTEM) {
                    return Err(ScanRequestError::InsideSystem);
                }
                cur = a.parent();
            }
            check_no_surrogate_chain(&p).map_err(ScanRequestError::Path)?;
            let parent = p.parent().ok_or(ScanRequestError::Path(PathRefusal::DriveRoot))?;
            let (entry, _) = find_entry(lister, &parent, p.file_name()).map_err(|e| match e {
                FindError::NotFound => ScanRequestError::Path(PathRefusal::NotFound),
                FindError::Os(c) => ScanRequestError::Path(PathRefusal::Os(c)),
            })?;
            if !entry.is_dir() {
                return Err(ScanRequestError::NotADirectory);
            }
            if entry.is_name_surrogate() {
                return Err(ScanRequestError::Path(PathRefusal::NameSurrogate));
            }
            if entry.has_recall_attrs() {
                return Err(ScanRequestError::CloudPlaceholderRoot);
            }
            Ok(Some(p))
        }
    }
}

/// 요청을 검사하고 `cleanup_scans` 에 `running` 행을 넣는다(IF-09 `storage.scan` 이 `{scan_id}` 를 바로 돌려줄 수 있게).
pub fn begin(conn: &Connection, ctx: &RuleContext, req: &ScanRequest) -> Result<ScanTicket, ScanStartError> {
    let root = validate(ctx, &OsLister, req).map_err(ScanStartError::Request)?;
    let scan_id = record::insert_scan(conn, req.scope, root.as_ref().map(NormPath::as_str), ctx.now_ms)?;
    Ok(ScanTicket { scan_id, scope: req.scope, root })
}

/// 스캔을 끝까지 한다 — **이 함수를 부른 스레드**를 배경 모드로 두고 자리표시자를 노출한 뒤 걷고, 끝나면 되돌린다.
/// 스캔 스레드(작업마다 만드는 스레드 1개 — R3-T4 `job.rs`)에서 부른다.
pub fn execute(
    conn: &Connection,
    ctx: &RuleContext,
    ticket: &ScanTicket,
    cancel: &CancelToken,
    progress: &Progress,
) -> rusqlite::Result<ScanOutcome> {
    let setup = thread::ThreadSetup::enter();
    let mut out = execute_with(conn, ctx, &OsLister, ticket, ScanLimits::default(), cancel, progress)?;
    out.exposure = Some(setup.exposure());
    out.background = Some(setup.background());
    drop(setup);
    Ok(out)
}

/// [`begin`] + [`execute`].
pub fn run(
    conn: &Connection,
    ctx: &RuleContext,
    req: &ScanRequest,
    cancel: &CancelToken,
    progress: &Progress,
) -> Result<ScanOutcome, ScanStartError> {
    let ticket = begin(conn, ctx, req)?;
    Ok(execute(conn, ctx, &ticket, cancel, progress)?)
}

/// 열거 계층·상한을 주입하는 판(시험의 가짜 열거 계층·작은 상한). 스레드 준비는 하지 않는다.
pub fn execute_with(
    conn: &Connection,
    ctx: &RuleContext,
    lister: &dyn Lister,
    ticket: &ScanTicket,
    limits: ScanLimits,
    cancel: &CancelToken,
    progress: &Progress,
) -> rusqlite::Result<ScanOutcome> {
    let started = Instant::now();
    progress.scan_id.store(ticket.scan_id, Ordering::Relaxed);
    let mut eng = Engine::new(ctx, lister, Some(cancel), Some(progress), limits.item_cap);
    let mut sys = RulesSystem::none();
    match ticket.scope {
        ScanScope::Rules => {
            let stored = system::load(conn);
            sys = walk_rules_scope(ctx, &mut eng, stored.as_ref());
        }
        ScanScope::Folder => {
            if let Some(root) = &ticket.root {
                walk_folder_scope(ctx, &mut eng, root);
            }
        }
        ScanScope::ProfileLarge => {
            eng.large = Some(LargeCollect::new(limits.top_n));
            eng.walk_bucketized(ctx.roots.profile());
        }
    }
    let mut out = ScanOutcome {
        scan_id: ticket.scan_id,
        status: ScanStatus::Done,
        rows_written: 0,
        items_found: eng.items.len() as u64 + eng.overflow_items,
        truncated: eng.truncated,
        bytes_seen: eng.bytes_seen,
        category_bytes: eng.overflow_bytes,
        entries_seen: eng.entries_seen,
        dir_errors: eng.dir_errors,
        surrogates_not_followed: eng.surrogates_not_followed,
        unattributed_bytes: eng.unattributed_bytes,
        exposure: None,
        background: None,
        elapsed_ms: 0,
        system_sizes: sys.used,
    };
    if eng.cancelled {
        out.status = ScanStatus::Cancelled;
        out.category_bytes = [0; 7];
        record::finish_scan(conn, ticket.scan_id, ScanStatus::Cancelled, ctx.now_ms_after(started), eng.bytes_seen, 0)?;
        out.elapsed_ms = started.elapsed().as_millis() as u64;
        return Ok(out);
    }
    let rows = match ticket.scope {
        ScanScope::ProfileLarge => {
            let rows = large_rows(ctx, &mut eng, limits.item_cap);
            // 행 상한으로 버린 항목 몫은 분류 합계에만(상한 규칙 그대로)
            out.items_found = eng.items.len() as u64 + eng.overflow_items;
            out.truncated = eng.truncated;
            out.category_bytes = eng.overflow_bytes;
            rows
        }
        _ => {
            let note = !sys.stored_items.is_empty();
            eng.items
                .iter()
                .enumerate()
                .filter(|(_, it)| keep_item(it))
                .map(|(i, it)| {
                    let mut r = finalize::finalize(ctx, it);
                    if note && sys.stored_items.contains(&i) {
                        system::push_stored_note(&mut r.explanation, sys.stored_age_hours);
                    }
                    r
                })
                .collect::<Vec<_>>()
        }
    };
    for r in &rows {
        let i = Category::ALL.iter().position(|c| *c == r.category).unwrap_or(6);
        out.category_bytes[i] += u64::try_from(r.size_bytes).unwrap_or(0);
    }
    let result = record::insert_items(conn, ticket.scan_id, &rows);
    let written = match result {
        Ok(n) => n,
        Err(e) => {
            let _ = record::finish_scan(conn, ticket.scan_id, ScanStatus::Failed, ctx.now_ms_after(started), eng.bytes_seen, 0);
            return Err(e);
        }
    };
    record::finish_scan(conn, ticket.scan_id, ScanStatus::Done, ctx.now_ms_after(started), eng.bytes_seen, written as u64)?;
    // 시스템 폴더를 걸었으면 그 값을 저장한다(끝까지 간 스캔만 — 취소는 위에서 돌아갔다). 다음 `rules` 스캔은 걷지 않는다.
    if let Some(m) = &sys.measured {
        out.system_sizes = system::SystemSizesUse::Measured { saved: system::save(conn, m, ctx.now_ms_after(started)) };
    }
    out.rows_written = written;
    progress.items_found.store(written as u64, Ordering::Relaxed);
    out.elapsed_ms = started.elapsed().as_millis() as u64;
    Ok(out)
}

/// 빈 "알 수 없음" 묶음은 쓰지 않는다(크기 0·표식 없음).
fn keep_item(it: &engine::ItemAcc) -> bool {
    !(it.kind == ItemKind::Unknown && it.m.bytes == 0 && !it.m.link_inside && !it.m.cloud_inside)
}

/// `rules` 범위에서 걷는 대상 하나.
#[derive(Clone, Debug)]
struct RulesTarget {
    path: NormPath,
    how: RulesWalk,
}

#[derive(Clone, Debug)]
enum RulesWalk {
    /// `%TEMP%` — 폴더 자신은 항목이 아니고 바로 아래 항목 하나하나가 `user_temp` 항목.
    TempChildren,
    /// 경로 자신이 항목 하나.
    Item(ItemKind),
    /// [R12-T5] 폴더 바로 아래 파일 중 그 규칙 이름 패턴에 맞는 것 하나하나가 항목(썸네일 캐시·내 계정 충돌 덤프 — L-5).
    DirectFiles(BuiltinRule),
}

impl RulesTarget {
    fn rank(&self) -> u8 {
        match self.how {
            RulesWalk::TempChildren => ItemKind::Builtin(BuiltinRule::UserTemp).rank(),
            RulesWalk::Item(k) => k.rank(),
            RulesWalk::DirectFiles(r) => r.rank(),
        }
    }
}

/// 조각 여러 개를 붙인다(조각 검사에 걸리면 `None` — 그런 규칙 경로는 없는 것으로).
fn join_all(base: &NormPath, segs: &[&str]) -> Option<NormPath> {
    segs.iter().try_fold(base.clone(), |acc, s| acc.join(s).ok())
}

/// R3-D1(2026-11-12 U-34 실측 — 프로필 전체 보행 227초, 예산 120초): `rules` 는 **고정 규칙 경로 + 등록된 클라우드 루트
/// (+ 사용자 규칙 폴더)만** 걷는다. 프로필 어디에나 있을 수 있는 `dev_build_outputs`·`git_work_folder`·
/// `large_files_profile` 은 `profile_large` 몫이다(이 범위에서 걷는 폴더 안에서 분류 순서상 떨어져 나오는 경우 — 예: 모델
/// 폴더 안 `.git` — 만 예외로 나온다. 재검증이 같은 엔진으로 재므로 이 범위만 따로 끄지 않는다).
///
/// 대상끼리 겹치면(예: `%TEMP%` 안에 등록된 클라우드 루트) 바깥 대상만 걷는다 — 안쪽은 엔진이 분류 순서대로 떼어 내거나
/// 바깥 항목에 넣으므로 같은 바이트를 두 번 세지 않는다(F-03.21).
fn rules_targets(ctx: &RuleContext, lister: &dyn Lister) -> Vec<RulesTarget> {
    let roots = &ctx.roots;
    let sys = roots.system();
    let mut out: Vec<RulesTarget> = Vec::new();
    let mut push = |path: Option<NormPath>, how: RulesWalk| {
        if let Some(path) = path {
            out.push(RulesTarget { path, how });
        }
    };
    let system = ItemKind::Builtin(BuiltinRule::WindowsSystemDirs);
    push(sys.windows_dir.clone(), RulesWalk::Item(system));
    for pf in &sys.program_files {
        push(Some(pf.clone()), RulesWalk::Item(system));
    }
    if roots.user_temp_valid() {
        push(Some(roots.temp().clone()), RulesWalk::TempChildren);
    }
    let local = roots.local_app_data();
    for (segs, rule) in [
        (&["npm-cache"][..], BuiltinRule::NpmCache),
        (&["pip", "Cache"][..], BuiltinRule::PipCache),
        (&["Yarn", "Cache"][..], BuiltinRule::YarnCache),
        (&["NuGet", "v3-cache"][..], BuiltinRule::NugetHttpCache),
    ] {
        push(join_all(local, segs), RulesWalk::Item(ItemKind::Builtin(rule)));
    }
    // [R12-T5] 썸네일 캐시(D-7)·내 계정 충돌 덤프(D-6) — 폴더가 없으면 항목 0
    push(join_all(local, &["Microsoft", "Windows", "Explorer"]), RulesWalk::DirectFiles(BuiltinRule::Thumbcache));
    push(join_all(local, &["CrashDumps"]), RulesWalk::DirectFiles(BuiltinRule::CrashdumpsUser));
    // 브라우저 캐시: `User Data\<프로필>\{Cache,Code Cache,GPUCache}` — 프로필 폴더 이름은 열거로 찾는다.
    let mut entries = Vec::new();
    let mut sub = Vec::new();
    for segs in [&["Google", "Chrome", "User Data"][..], &["Microsoft", "Edge", "User Data"][..]] {
        let Some(user_data) = join_all(local, segs) else { continue };
        entries.clear();
        if lister.list(user_data.as_path(), &mut entries).is_err() {
            continue;
        }
        for prof in entries.iter().filter(|e| e.is_dir() && !e.is_name_surrogate() && !e.has_recall_attrs()) {
            let Some(prof_path) = prof.name.to_str().and_then(|n| user_data.join(n).ok()) else { continue };
            sub.clear();
            if lister.list(prof_path.as_path(), &mut sub).is_err() {
                continue;
            }
            for c in sub.iter().filter(|e| e.is_dir()) {
                let lower = rules::lower_name(c);
                if rules::CHROMIUM_CACHE_DIRS.contains(&lower.as_str())
                    && let Some(p) = c.name.to_str().and_then(|n| prof_path.join(n).ok())
                {
                    push(Some(p), RulesWalk::Item(ItemKind::Builtin(BuiltinRule::ChromiumCache)));
                }
            }
        }
    }
    let profile = roots.profile();
    for segs in [&[".ollama", "models"][..], &[".cache", "huggingface"][..], &[".lmstudio", "models"][..]] {
        push(join_all(profile, segs), RulesWalk::Item(ItemKind::Builtin(BuiltinRule::ReacquirableModels)));
    }
    for (i, u) in ctx.user_rules.iter().enumerate() {
        push(Some(u.path.clone()), RulesWalk::Item(ItemKind::User(i)));
    }
    // 시험 주입 모드에서는 시험 트리(기본 허용 루트) 밖의 등록 동기화 루트를 걷지 않는다(R3-D7 T7B-D1 — AC-18 시험은 실제
    // 레지스트리의 OneDrive 를 시험 DB 에 등록하지만 스캔은 시험 트리 그대로. 사용자의 OneDrive 전체 열거 금지).
    let injected = roots.origin() == crate::storage::roots::RootsOrigin::Injected;
    let tree = roots.base_allowed();
    for (i, c) in ctx.cloud_roots.iter().enumerate() {
        if injected && !tree.iter().any(|t| c.path.is_within(t)) {
            continue;
        }
        push(Some(c.path.clone()), RulesWalk::Item(ItemKind::Cloud(i)));
    }
    // 같은 경로면 순위가 앞선 것 하나, 다른 대상 안이면 뺀다(바깥 대상의 걷기가 맡는다), 항상 제외 안이면 뺀다.
    out.sort_by_key(RulesTarget::rank);
    let keep: Vec<bool> = out
        .iter()
        .enumerate()
        .map(|(i, t)| {
            !roots.is_excluded(&t.path)
                && !out.iter().enumerate().any(|(j, u)| {
                    j != i && t.path.is_within(&u.path) && (t.path != u.path || j < i)
                })
        })
        .collect();
    out.into_iter().zip(keep).filter_map(|(t, k)| k.then_some(t)).collect()
}

/// `rules` 걷기에서 시스템 폴더 합계를 어떻게 얻었나(R3-D8).
struct RulesSystem {
    used: system::SystemSizesUse,
    /// 저장값으로 실은 항목 번호(행 문구에 "n시간 전에 잰 값")
    stored_items: Vec<usize>,
    stored_age_hours: i64,
    /// 걸어서 잰 값(스캔이 끝까지 가면 저장)
    measured: Option<system::SystemSizes>,
}

impl RulesSystem {
    fn none() -> RulesSystem {
        RulesSystem { used: system::SystemSizesUse::NotApplicable, stored_items: Vec::new(), stored_age_hours: 0, measured: None }
    }
}

/// `stored` = 시스템 폴더 합계 저장값. 지금 시스템 대상 목록과 같은 대상의 값이면 그 폴더들을 걷지 않고 값을 싣는다(나이는
/// 따지지 않는다 — 다시 재는 것은 24시간 느린 큐 몫이고, `rules` 스캔 시간은 저장값이 있는 한 시스템 폴더 크기와 무관하다).
/// 값이 없거나 대상이 바뀌었으면 지금처럼 걷고 잰 값을 돌려준다(호출자가 스캔 끝에 저장).
fn walk_rules_scope(ctx: &RuleContext, eng: &mut Engine<'_>, stored: Option<&system::SystemSizes>) -> RulesSystem {
    let mut out = RulesSystem::none();
    if let Some(drive) = &ctx.roots.system().system_drive {
        walk_system_drive(eng, drive);
    }
    let targets = rules_targets(ctx, eng_lister(eng));
    let sys_paths: Vec<NormPath> = targets.iter().filter(|t| system::is_system_target(t)).map(|t| t.path.clone()).collect();
    let use_stored = stored.filter(|s| !sys_paths.is_empty() && s.covers(&sys_paths));
    let mut measured: Option<Vec<system::SystemSize>> = None;
    if let Some(s) = use_stored {
        out.used = system::SystemSizesUse::Stored { measured_at_ms: s.measured_at_ms };
        out.stored_age_hours = s.age_hours(ctx.now_ms);
    } else if !sys_paths.is_empty() {
        out.used = system::SystemSizesUse::Measured { saved: false };
        measured = Some(Vec::with_capacity(sys_paths.len()));
    }
    for t in targets {
        if eng.cancelled {
            return out;
        }
        match t.how {
            RulesWalk::TempChildren => eng.walk_loose(&t.path),
            RulesWalk::Item(kind) if system::is_system_target(&t) => match use_stored {
                Some(s) => {
                    if let Some(e) = s.get(&t.path).filter(|e| e.present)
                        && let Owner::Item(i) = eng.push_stored(t.path.to_path_buf(), kind, e.bytes, e.newest_ms)
                    {
                        out.stored_items.push(i as usize);
                    }
                }
                None => {
                    let walk = walk_path_as_item_checked(eng, &t.path, kind);
                    let entry = system::entry_of(eng, walk, &t.path);
                    measured = match (measured, entry) {
                        (Some(mut v), Some(e)) => {
                            v.push(e);
                            Some(v)
                        }
                        // 대상 하나라도 값을 모르면(열거 실패·상한) 이번 판은 저장하지 않는다
                        _ => None,
                    };
                }
            },
            RulesWalk::Item(kind) => walk_path_as_item(eng, &t.path, kind),
            RulesWalk::DirectFiles(rule) => engine::walk_direct_files(eng, &t.path, rule),
        }
    }
    // [R12-T5] 휴지통 — 고정 드라이브마다 셸 질의 값(스캔 스레드가 `RuleContext::recycle_drives` 에 실었다), 드라이브별 항목 하나
    for d in &ctx.recycle_drives {
        if eng.cancelled {
            return out;
        }
        engine::push_recycle_drive(eng, &d.root, d.info.bytes, d.info.items);
    }
    out.measured = measured.map(|entries| system::SystemSizes { measured_at_ms: ctx.now_ms, entries });
    out
}

/// 고른 폴더 자신이 무엇인가: 클라우드 루트(또는 그 안)·사용자 규칙 폴더(또는 그 안)·규칙 경로·`.git` 작업 폴더면 항목
/// 하나, 아니면 바로 아래 단위 묶음.
fn walk_folder_scope(ctx: &RuleContext, eng: &mut Engine<'_>, root: &NormPath) {
    let t = ctx.targets();
    let mut cur = Some(root.clone());
    while let Some(a) = cur {
        if let Some(k @ (ItemKind::Cloud(_) | ItemKind::User(_))) = t.exact(a.key()) {
            walk_path_as_item(eng, root, k);
            return;
        }
        cur = a.parent();
    }
    let Some(parent) = root.parent() else { return };
    let Ok((entry, manifests)) = find_entry(eng_lister(eng), &parent, root.file_name()) else {
        eng.dir_errors += 1;
        return;
    };
    let under_profile = t.under_profile_key(root.key());
    let name_lower = root.file_name().to_lowercase();
    if let Some(k) = t.match_entry(parent.key(), root.key(), &name_lower, true, 0, manifests, under_profile) {
        eng.walk_as_item(root, &entry, k);
        return;
    }
    if under_profile && eng_lister(eng).exists_no_follow(&root.as_path().join(".git")) {
        eng.walk_as_item(root, &entry, ItemKind::Builtin(BuiltinRule::GitWorkFolder));
        return;
    }
    eng.walk_bucketized(root);
}

fn eng_lister<'a>(eng: &Engine<'a>) -> &'a dyn Lister {
    eng.lister()
}

/// 프로필 어디에나 있을 수 있어 `profile_large` 에서만 분류하는 규칙(R3-D1).
pub const PROFILE_WIDE_RULES: [BuiltinRule; 3] =
    [BuiltinRule::DevBuildOutputs, BuiltinRule::GitWorkFolder, BuiltinRule::LargeFilesProfile];

fn is_profile_wide(kind: ItemKind) -> bool {
    matches!(kind, ItemKind::Builtin(r) if PROFILE_WIDE_RULES.contains(&r))
}

/// `rules` 의 고정 규칙 경로 규칙(캐시 4종·브라우저 캐시·`%TEMP%` 바로 아래·모델 폴더) — `profile_large` 에서도 항목으로 떼어
/// 그 규칙의 분류로 싣는다(R3-D8 안 B 앞부분, CTO 결정 2026-11-15). 앱 데이터 새 분류는 하지 않는다.
pub const PROFILE_SPLIT_RULES: [BuiltinRule; 7] = [
    BuiltinRule::UserTemp,
    BuiltinRule::NpmCache,
    BuiltinRule::PipCache,
    BuiltinRule::YarnCache,
    BuiltinRule::NugetHttpCache,
    BuiltinRule::ChromiumCache,
    BuiltinRule::ReacquirableModels,
];

/// `profile_large` 에서 항목 행이 되는 규칙인가(R3-D1 의 3종 + R3-D8 의 고정 규칙 경로 7종).
fn is_large_row_item(kind: ItemKind) -> bool {
    is_profile_wide(kind) || matches!(kind, ItemKind::Builtin(r) if PROFILE_SPLIT_RULES.contains(&r))
}

/// `profile_large` 행(R3-D1 · R3-D8):
/// 1. 항목 행 — 프로필 전체의 `dev_build_outputs`·`git_work_folder`·`large_files_profile` 항목(격리 제안) + 고정 규칙 경로
///    항목([`PROFILE_SPLIT_RULES`] — `rules` 와 같은 처분·크기, 처분은 `finalize`).
/// 2. 바로 아래 폴더 상위 N — 크기 = 그 폴더 합계 − 그 안 1 의 행 크기 − 3 의 큰 파일 몫(크기만). 폴더 자신이 1 의 항목이면 빼고.
///    그중 크기 상위 [`EXPAND_UNKNOWN`] 개 "알 수 없음" 폴더는 그 바로 아래 폴더 상위 N 행(같은 방식으로 뺀 크기) + 나머지
///    행(그 폴더 크기 − 아래 행 합 — 바로 아래 파일·상위 N 밖 폴더 몫)으로 바꾼다(R3-D8 안 A — 같은 걷기의 누계, 추가 열거 0).
///    프로필\`AppData` 는 크기·순위와 관계없이 싣고 펼치며, 그 아래 앱 데이터 폴더(`Local`·`Roaming`·`LocalLow`)는 상위 N 과
///    관계없이 남겨 [`APP_DATA_DEPTH`] 단계까지 [`DeepRows`] 로 펼친다(E3 ⓓ-2).
/// 3. 큰 파일 상위 N — 1 의 항목에 속한 파일은 빼고(이미 그 항목 크기에 들어 있다).
///
/// 1·2·3 의 바이트는 겹치지 않는다(분류 합계가 두 번 세지 않게 — F-03.21). 폴더에서 빼는 몫은 1 의 **행 크기**다 — 캐시
/// 규칙(파일마다 경과일)의 행 크기는 경과일을 넘은 파일 합이라, 아직 새 캐시 파일은 그 폴더 행에 남는다(빠지지도 두 번 세지도
/// 않는다). 행 상한(`cap`): 2·3 의 요약 행을 먼저 두고 남는 자리에 1 을 큰 순서로 — 넘은 항목 행의 바이트는 분류 합계에만 더하고
/// `truncated`(상한 규칙 그대로).
fn large_rows(ctx: &RuleContext, eng: &mut Engine<'_>, cap: usize) -> Vec<ItemRow> {
    let Some(mut large) = eng.large.take() else { return Vec::new() };
    let emitted = |i: usize| eng.items.get(i).is_some_and(|it| is_large_row_item(it.kind));
    let in_emitted = |item: Option<u32>| item.is_some_and(|i| emitted(i as usize));
    let mut item_rows: Vec<(usize, ItemRow)> =
        (0..eng.items.len()).filter(|&i| emitted(i)).map(|i| (i, finalize::finalize(ctx, &eng.items[i]))).collect();
    let files: Vec<engine::FileCand> = std::mem::take(&mut large.files)
        .into_sorted_vec()
        .into_iter()
        .map(|r| r.0)
        .filter(|f| !in_emitted(f.owner_item))
        .collect();
    let mut sub1 = vec![0u64; large.depth1.len()];
    let mut sub2 = vec![0u64; large.depth2.len()];
    let mut subd = vec![0u64; large.deep.len()];
    let mut carve = |loc: engine::Loc, bytes: u64| {
        if let Some(d) = loc.d1.and_then(|i| sub1.get_mut(i as usize)) {
            *d += bytes;
        }
        if let Some(d) = loc.d2.and_then(|i| sub2.get_mut(i as usize)) {
            *d += bytes;
        }
        for i in large.deep_chain(loc.deep) {
            if let Some(d) = subd.get_mut(i as usize) {
                *d += bytes;
            }
        }
    };
    for f in &files {
        carve(f.loc, f.size);
    }
    for (i, r) in &item_rows {
        carve(large.loc(*i), u64::try_from(r.size_bytes).unwrap_or(0));
    }
    let kind_of = |self_item: Option<u32>| self_item.and_then(|s| eng.items.get(s as usize)).map_or(ItemKind::Unknown, |it| it.kind);
    let folder_row = |path: &std::path::Path, self_item: Option<u32>, size: u64, newest: i64, text: crate::i18n::Text| {
        let kind = kind_of(self_item);
        ItemRow {
            rule_id: ctx.rule_id_of(kind),
            path: path.to_string_lossy().into_owned(),
            category: ctx.category_of(kind),
            size_bytes: i64::try_from(size).unwrap_or(i64::MAX),
            last_modified_at_ms: Some(newest),
            proposed_action: ProposedAction::InfoOnly,
            recommended: false,
            explanation: crate::storage::explain::Explain::of(text),
            error_detail: None,
        }
    };
    let mut folders: Vec<(usize, u64)> = large
        .depth1
        .iter()
        .enumerate()
        .filter(|(_, d)| !in_emitted(d.self_item))
        .map(|(i, d)| (i, d.total.saturating_sub(sub1[i])))
        .collect();
    folders.sort_by(|a, b| b.1.cmp(&a.1));
    folders.truncate(large.n);
    // 앱 데이터 부모(프로필\AppData)는 크기와 관계없이(상위 N 밖이어도) 싣고 펼친다(E3 ⓓ-2)
    let app_parent = folders
        .iter()
        .map(|(i, _)| *i)
        .chain(large.depth1.iter().enumerate().filter(|(_, d)| !in_emitted(d.self_item)).map(|(i, _)| i))
        .find(|i| is_app_data_parent(&large.depth1[*i].path));
    if let Some(a) = app_parent
        && !folders.iter().any(|(i, _)| *i == a)
    {
        let size = large.depth1[a].total.saturating_sub(sub1[a]);
        if size > 0 {
            folders.push((a, size));
        }
    }
    let mut expand: Vec<usize> = folders
        .iter()
        .filter(|(i, size)| *size > 0 && kind_of(large.depth1[*i].self_item) == ItemKind::Unknown)
        .take(EXPAND_UNKNOWN)
        .map(|(i, _)| *i)
        .collect();
    if let Some(a) = app_parent
        && !expand.contains(&a)
        && folders.iter().any(|(i, s)| *i == a && *s > 0)
    {
        expand.push(a);
    }
    // 앱 데이터 펼침 노드의 자식 목록(같은 걷기의 누계 — 추가 열거 0)
    let mut kids_of_app: Vec<Vec<u32>> = vec![Vec::new(); large.depth2.len()];
    let mut kids_of_deep: Vec<Vec<u32>> = vec![Vec::new(); large.deep.len()];
    for (k, node) in large.deep.iter().enumerate() {
        match node.parent {
            engine::DeepParent::Depth2(p) => kids_of_app.get_mut(p as usize).map(|v| v.push(k as u32)),
            engine::DeepParent::Deep(p) => kids_of_deep.get_mut(p as usize).map(|v| v.push(k as u32)),
        };
    }
    let deep_cx = DeepRows { nodes: &large.deep, kids: &kids_of_deep, sub: &subd, emitted: &in_emitted, n: large.n };
    let mut summary: Vec<ItemRow> = Vec::new();
    for (i, size) in folders {
        let d = &large.depth1[i];
        if !expand.contains(&i) {
            summary.push(folder_row(&d.path, d.self_item, size, d.newest_ms, crate::i18n::table::resp_storage::EX_LARGE_FOLDER));
            continue;
        }
        let mut kids: Vec<(usize, u64)> = large
            .depth2
            .iter()
            .enumerate()
            .filter(|(_, k)| k.parent as usize == i && !in_emitted(k.self_item))
            .map(|(j, k)| (j, k.total.saturating_sub(sub2[j])))
            .filter(|(_, s)| *s > 0)
            .collect();
        kids.sort_by(|a, b| b.1.cmp(&a.1));
        // 앱 데이터 폴더(Local·Roaming·LocalLow)는 상위 N 과 관계없이 남긴다
        let mut others = 0usize;
        kids.retain(|(j, _)| {
            if large.depth2[*j].app_data {
                return true;
            }
            others += 1;
            others <= large.n
        });
        let kids_sum: u64 = kids.iter().map(|(_, s)| *s).sum();
        for (j, ks) in &kids {
            let k = &large.depth2[*j];
            if k.app_data {
                let mut specs = Vec::new();
                deep_cx.emit(&kids_of_app[*j], &k.path, k.self_item, *ks, k.newest_ms, &mut specs);
                summary.extend(specs.into_iter().map(|s| folder_row(s.path, s.self_item, s.size, s.newest_ms, s.text)));
            } else {
                summary.push(folder_row(&k.path, k.self_item, *ks, k.newest_ms, crate::i18n::table::resp_storage::EX_LARGE_FOLDER));
            }
        }
        let rest = size.saturating_sub(kids_sum);
        if rest > 0 || kids.is_empty() {
            summary.push(folder_row(&d.path, d.self_item, rest, d.newest_ms, crate::i18n::table::resp_storage::EX_LARGE_FOLDER_REST));
        }
    }
    for f in files {
        let kind = f.owner_kind.map_or(ItemKind::Unknown, |k| k.kind());
        summary.push(ItemRow {
            rule_id: None,
            path: f.path.to_string_lossy().into_owned(),
            category: ctx.category_of(kind),
            size_bytes: i64::try_from(f.size).unwrap_or(i64::MAX),
            last_modified_at_ms: Some(f.mtime),
            proposed_action: ProposedAction::InfoOnly,
            recommended: false,
            explanation: crate::storage::explain::Explain::of(crate::i18n::table::resp_storage::EX_LARGE_FILE_INSIDE),
            error_detail: None,
        });
    }
    // 행 상한: 요약 행 먼저, 남는 자리에 항목 행을 큰 순서로. 넘은 행은 분류 합계에만. 앱 데이터 펼치기로 요약 행이 늘어(최대
    // 3 × (N + N × (N + 1) + 1)) 상한 자체를 넘는 경우에도 상한을 지킨다 — 작은 요약 행부터 분류 합계로만 옮긴다.
    if summary.len() > cap {
        summary.sort_by(|a, b| b.size_bytes.cmp(&a.size_bytes));
        for r in summary.drain(cap..) {
            let c = Category::ALL.iter().position(|c| *c == r.category).unwrap_or(6);
            eng.overflow_bytes[c] += u64::try_from(r.size_bytes).unwrap_or(0);
        }
        eng.mark_truncated();
    }
    let room = cap.saturating_sub(summary.len());
    if item_rows.len() > room {
        item_rows.sort_by(|a, b| b.1.size_bytes.cmp(&a.1.size_bytes));
        for (_, r) in item_rows.drain(room..) {
            let c = Category::ALL.iter().position(|c| *c == r.category).unwrap_or(6);
            eng.overflow_bytes[c] += u64::try_from(r.size_bytes).unwrap_or(0);
        }
        eng.mark_truncated();
    }
    let mut rows: Vec<ItemRow> = item_rows.into_iter().map(|(_, r)| r).collect();
    rows.extend(summary);
    rows
}

/// 앱 데이터 펼침 행 하나(경로·크기만 — [`large_rows`] 가 `ItemRow` 로 바꾼다).
struct DeepSpec<'a> {
    path: &'a std::path::Path,
    self_item: Option<u32>,
    size: u64,
    newest_ms: i64,
    text: crate::i18n::Text,
}

/// 앱 데이터 폴더 펼치기(E3 ⓓ-2): 한 폴더(`remaining` = 그 폴더 누계 − 그 안에서 떼어 낸 항목·큰 파일 몫)를 자식 펼침 노드 상위
/// N 행(같은 방식으로 뺀 크기, 0 은 행 없음, 자기 자신이 행이 된 항목 폴더는 빼고) + 나머지 행(바로 아래 파일·상위 N 밖·뺀 항목
/// 폴더의 남은 몫)으로 바꾼다. 자식도 자식이 있으면 같은 방식으로 내려간다([`APP_DATA_DEPTH`] 단계까지만 노드가 있다). 자식이 없으면
/// 그 폴더 한 행. 낸 행 합 = `remaining`(두 번 세지도 잃지도 않는다). 분류는 바꾸지 않는다 — 크기만(정리 대상 아님).
struct DeepRows<'a> {
    nodes: &'a [engine::DeepNode],
    kids: &'a [Vec<u32>],
    sub: &'a [u64],
    emitted: &'a dyn Fn(Option<u32>) -> bool,
    n: usize,
}

impl<'a> DeepRows<'a> {
    fn emit(&self, children: &[u32], path: &'a std::path::Path, self_item: Option<u32>, remaining: u64, newest_ms: i64, out: &mut Vec<DeepSpec<'a>>) {
        let mut kids: Vec<(usize, u64)> = children
            .iter()
            .map(|c| *c as usize)
            .filter(|c| self.nodes.get(*c).is_some_and(|n| !(self.emitted)(n.self_item)))
            .map(|c| (c, self.nodes[c].total.saturating_sub(self.sub.get(c).copied().unwrap_or(0))))
            .filter(|(_, s)| *s > 0)
            .collect();
        kids.sort_by(|a, b| b.1.cmp(&a.1));
        kids.truncate(self.n);
        if kids.is_empty() {
            if remaining > 0 {
                out.push(DeepSpec { path, self_item, size: remaining, newest_ms, text: crate::i18n::table::resp_storage::EX_APP_DATA_FOLDER });
            }
            return;
        }
        let mut sum = 0u64;
        for (c, s) in kids {
            let node = &self.nodes[c];
            sum += s;
            let grand = self.kids.get(c).map_or(&[][..], Vec::as_slice);
            self.emit(grand, &node.path, node.self_item, s, node.newest_ms, out);
        }
        let rest = remaining.saturating_sub(sum);
        if rest > 0 {
            out.push(DeepSpec { path, self_item, size: rest, newest_ms, text: crate::i18n::table::resp_storage::EX_APP_DATA_REST });
        }
    }
}

/// 실행 전 재측정이 못 한 이유.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum MeasureError {
    NotFound,
    Os(i64),
    Cancelled,
}

/// 이미 있는 항목을 스캔과 같은 규칙으로 다시 잰다(R3-T3 재검증 F-03.6 — 크기·최근 수정 시각·재분석 지점·클라우드·
/// `.git` 을 스캔 값과 비교). `kind` 는 행에서 [`RuleContext::kind_for_row`] 로 얻는다.
pub fn measure_existing(
    ctx: &RuleContext,
    path: &NormPath,
    kind: ItemKind,
    cancel: Option<&CancelToken>,
) -> Result<ItemMeasure, MeasureError> {
    measure_existing_with(ctx, &OsLister, path, kind, cancel)
}

pub fn measure_existing_with(
    ctx: &RuleContext,
    lister: &dyn Lister,
    path: &NormPath,
    kind: ItemKind,
    cancel: Option<&CancelToken>,
) -> Result<ItemMeasure, MeasureError> {
    let parent = path.parent().ok_or(MeasureError::NotFound)?;
    let (entry, _) = find_entry(lister, &parent, path.file_name()).map_err(|e| match e {
        FindError::NotFound => MeasureError::NotFound,
        FindError::Os(c) => MeasureError::Os(c),
    })?;
    measure_item(ctx, lister, path, &entry, kind, cancel).map_err(|_| MeasureError::Cancelled)
}

impl RuleContext {
    /// 스캔 마감 시각(시작 시각 + 걸린 시간 — 스캔 중 시계를 다시 읽지 않고 같은 기준으로).
    fn now_ms_after(&self, started: Instant) -> i64 {
        self.now_ms.saturating_add(i64::try_from(started.elapsed().as_millis()).unwrap_or(i64::MAX))
    }
}
