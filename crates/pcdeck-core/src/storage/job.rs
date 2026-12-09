//! F-03.18 단일 잠금 + 작업 스레드 + 시작 순서 + 느린 예약 (R3-T4, MASTERPLAN-R3 §0 "중복 시작"·D-6·D-8·D-11·D-13).
//!
//! **모든 변경·스캔·점검은 이 파일의 [`StorageService`] 에서만 시작한다.** 화면 명령(IF-09 `storage.*`·`quarantine.*`·
//! `cloud.*`, `ipc::storage`)·시작 순서·예약이 같은 잠금을 거친다:
//!
//! | 작업([`JobKind`]) | 어디서 | 스레드 |
//! |---|---|---|
//! | `scan` | `storage.scan` | 작업마다 만드는 스레드 1개 — 명령은 `{scan_id}` 를 바로 돌려준다 |
//! | `scan`(시스템 폴더 합계) | 24시간 예약(R3-D8 · R3-D2 — `scan::system`) | 예약 스레드(배경 우선순위), `scan_id` 없음 |
//! | `execute` | `storage.execute` | 작업마다 스레드 1개 — 명령은 `{scan_id}` 를 바로 돌려준다 |
//! | `restore`·`purge`·`cloud_apply` | `quarantine.restore`·`quarantine.purge`·`cloud.apply` | 부른 스레드(대시보드 작업 스레드 — UI 스레드 아님)에서 끝까지 |
//! | `check` | `quarantine.check` · 시작 순서 · 24시간 예약 | 부른 스레드 / 예약은 그때만 만드는 스레드 1개 |
//!
//! - 잠금은 **메모리 안에만** 있다(디스크 래치 없음 — 차단 래치 플레이북). 나가는 화살표 3개(AC-65): ① 작업이 끝나면
//!   ② [취소]하면(작업이 취소 신호를 보고 끝남) ③ 프로세스가 끝나면(다음 시작은 빈 잠금) — 잠금을 쥔 [`JobGuard`] 가
//!   버려질 때(정상 끝·오류·패닉 풀림) 풀린다. 잠금이 잡혀 있으면 두 번째 시작은 전부 `BUSY` 이고 파일·DB 를 건드리지 않는다.
//! - 미리보기 토큰(정리·비우기·클라우드)은 이 서비스의 메모리 장부에만 있다(1회용·10분 — `preview::TokenBook`).
//! - 시작 순서([`StorageService::startup`]): **원장 복구 → 원장 점검(+ 24시간 예약) → 클라우드 미측정 보충**. C-1 실제 읽기
//!   모드(`StorageRoots::allows_os_changes() == false`)면 복구는 건너뛴다(그 모드의 실행 경로는 OS 호출 전에 막혀 있어
//!   복구할 행이 생기지 않는다).
//! - 느린 예약: 상시 스레드를 만들지 않는다. 앱이 이미 도는 화면 타이머에서 [`StorageService::due`] 를 묻고(메모리 비교뿐),
//!   때가 되면 [`StorageService::spawn_due`] 가 그 일만 하고 사라지는 스레드 1개를 만든다(원장 점검 24시간·잠금이 잡혀
//!   있으면 10분 뒤 다시 — 래치 아님, 클라우드 재측정 = `verify_due_at_ms`, 시스템 폴더 합계 = 저장값 측정 + 24시간).
//! - 원격 경로 0: 이 서비스를 부르는 길은 화면 명령·시작·예약뿐이다. 실행·격리는 화면이 받은 미리보기 토큰으로만 시작한다.
//! - 문구·`event_log` 에 경로를 넣지 않는다(§0 텔레메트리) — 상태 값은 건수·바이트·id 만.

use crate::alerts::{EventRuleKey, store as alert_store};
use crate::cloud::fs::{ClientProbe, CloudFs};
use crate::cloud::online_only::{self, ApplyOutcome, ApplyRequest, VerifyOutcome};
use crate::cloud::registry::SyncRootSource;
use crate::cloud::roots::{self as cloud_roots, RootRow};
use crate::cloud::{CloudError, record as cloud_record};
use crate::db::Database;
use crate::error::{CoreError, ErrorCode};
use crate::i18n::Msg;
use crate::event_log::Actor;
use crate::home::DataHome;
use crate::settings::defs::QUARANTINE_ROOT_KEY;
use crate::settings::{ApplyState, SettingEntry, store as settings_store};
use crate::storage::exec::recycle::{self as recycle_exec, NoRecycle, OsRecycle, RecycleBackend};
use crate::storage::exec::{self, ExecDeps, ExecOutcome};
use crate::storage::risk::StorageRisk;
use std::collections::BTreeSet;
use crate::storage::fault::FaultHook;
use crate::storage::pathguard::{NormPath, normalize};
use crate::storage::preview::{self, Preview, PreviewBook, PreviewError, TokenBook};
use crate::storage::quarantine::check::{self, CheckOptions, CheckReport};
use crate::storage::quarantine::purge::{self, PurgeBook, PurgeOutcome, PurgePreview};
use crate::storage::quarantine::restore::{self, RestoreOutcome};
use crate::storage::quarantine::vault::{self, Vault, VaultRefusal};
use crate::storage::quarantine::{QuarantineError, QuarantineOptions, RETENTION_MS};
use crate::storage::roots::{RootsOrigin, StorageRoots};
use crate::storage::rules::{self, RuleContext};
use crate::storage::scan::thread::{Background, ExposureReport};
use crate::storage::scan::{self, CancelToken, Progress, ScanOutcome, ScanRequest, ScanStartError};
use crate::storage::types::{ProposedAction, ScanStatus};
use std::fmt;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Mutex, MutexGuard};

/// 원장 점검 주기(D-8 "24시간마다").
pub const CHECK_INTERVAL_MS: i64 = 24 * 3_600_000;
/// 점검 때 잠금이 잡혀 있으면 이만큼 뒤 다시(D-8 "10분 뒤 다시 — 래치 아님").
pub const CHECK_RETRY_MS: i64 = 10 * 60_000;

/// F-03.18 의 작업 종류(IF-09 `storage.status.job` 값).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum JobKind {
    Scan,
    Execute,
    Restore,
    Purge,
    CloudApply,
    Check,
}

impl JobKind {
    pub fn as_str(self) -> &'static str {
        match self {
            JobKind::Scan => "scan",
            JobKind::Execute => "execute",
            JobKind::Restore => "restore",
            JobKind::Purge => "purge",
            JobKind::CloudApply => "cloud_apply",
            JobKind::Check => "check",
        }
    }
}

/// 서비스 구성. 운영 = 앱이 운영 값으로, 시험 = 주입(루트·동기화 루트 원천·중단 훅).
pub struct StorageConfig {
    /// 이 실행의 데이터 폴더(작업 스레드가 자기 DB 연결을 연다)
    pub home: DataHome,
    /// 규칙·허용 루트(운영 = 알려진 폴더 / 시험 = 주입 / C-1 = 실제 읽기 전용). 보관함 폴더는 작업마다 더해 뺀다.
    pub roots: StorageRoots,
    /// 동기화 루트 원천(운영 = 레지스트리, 시험 = 주입 — 시험 트리 주입 모드에서 사용자의 실제 OneDrive 를 등록하지 않게)
    pub sync_source: Arc<dyn SyncRootSource + Send + Sync>,
    pub cloud_fs: Arc<dyn CloudFs + Send + Sync>,
    pub client_probe: Arc<dyn ClientProbe + Send + Sync>,
    /// 시험 주입 모드의 클라우드 대상 한정(AC-18·T-2, R3-D7 T7B-D1 — [`StorageConfig::limit_cloud_to_test_folder`]).
    /// `Some(폴더)` 면 `cloud.preview`·`cloud.apply` 는 이 폴더 안(같음 포함)만 받고 그 밖은 파일 시스템을 건드리기 전에
    /// `NOT_UNDER_ROOT`. 운영·C-1 = `None`.
    pub cloud_target_limit: Option<NormPath>,
    /// 격리·복원·비우기 선택(운영 = 기본값)
    pub retention_ms: i64,
    pub force_copy: bool,
    /// 시험 전용 중단 훅(운영 = 없음)
    pub fault: Option<Arc<FaultHook>>,
    /// [R12-T5] 휴지통 뒷단 — 운영 루트(`RootsOrigin::Production`)면 실제 셸 휴지통, 그 밖(시험 트리 주입·C-1 실제 읽기 전용)은
    /// 대상 없음([`NoRecycle`] — 사용자의 실제 휴지통을 질의도 비우기도 하지 않는다). 시험은 가짜 뒷단을 넣는다.
    pub recycle: Arc<dyn RecycleBackend>,
}

impl StorageConfig {
    /// 운영 값(레지스트리·실제 파일 시스템·프로세스 목록).
    pub fn new(home: DataHome, roots: StorageRoots, sync_source: Arc<dyn SyncRootSource + Send + Sync>) -> StorageConfig {
        let recycle: Arc<dyn RecycleBackend> =
            if roots.origin() == RootsOrigin::Production { Arc::new(OsRecycle) } else { Arc::new(NoRecycle) };
        StorageConfig {
            home,
            roots,
            sync_source,
            cloud_fs: Arc::new(crate::cloud::fs::WinCloudFs),
            client_probe: Arc::new(crate::cloud::fs::WinClientProbe),
            cloud_target_limit: None,
            retention_ms: RETENTION_MS,
            force_copy: false,
            fault: None,
            recycle,
        }
    }

    /// AC-18 시험 폴더 한정(시험 주입 모드 전용). 동기화 루트 원천(앱 = 실제 레지스트리)을 **한 번 읽어** 시험 폴더가 보이는
    /// 동기화 루트 하나의 안(루트 자신은 아님)인지 확인하고, 맞으면 `cloud.preview`·`cloud.apply` 대상을 그 폴더 안으로 한정한다.
    /// 아니면(원천 읽기 실패·어느 루트 안도 아님·루트 자신·경로 모양 오류) 화면 이유 문구 — 앱은 저장공간 시작을 거부한다.
    /// 주입 모드가 아니면 거부(운영·C-1 에는 시험 폴더가 없다). 스캔은 그대로 시험 트리만 걷는다(시험 트리 밖 동기화 루트는
    /// `rules` 걷기 대상에서 빠진다 — `scan::rules_targets`).
    pub fn limit_cloud_to_test_folder(&mut self, folder: &Path) -> Result<(), String> {
        if self.roots.origin() != RootsOrigin::Injected {
            return Err("--storage-cloud-test-folder is only for test tree injection mode".into());
        }
        let f = normalize(folder).map_err(|_| "the test folder path is not in a valid form".to_owned())?;
        let read = self.sync_source.read().map_err(|e| format!("could not read the sync root list ({}, {})", e.api, e.code))?;
        let inside = read.roots.iter().any(|r| {
            normalize(&r.root_path).is_ok_and(|root| f.is_within(&root) && f != root)
                && online_only::is_under_root(&r.root_path, f.as_path())
        });
        if !inside {
            return Err("--storage-cloud-test-folder must be a folder inside a sync root such as OneDrive (not the root itself)".into());
        }
        self.cloud_target_limit = Some(f);
        Ok(())
    }
}

impl fmt::Debug for StorageConfig {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("StorageConfig")
            .field("origin", &self.roots.origin())
            .field("cloud_target_limit", &self.cloud_target_limit.is_some())
            .field("retention_ms", &self.retention_ms)
            .field("force_copy", &self.force_copy)
            .field("fault", &self.fault.is_some())
            .finish()
    }
}

/// 실행 결과 요약(경로 없음 — `storage.status.last` 로 화면에 간다).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct ExecSummary {
    pub ok_count: u64,
    pub locked_count: u64,
    pub changed_count: u64,
    pub failed_count: u64,
    pub skipped_count: u64,
    pub refused_count: u64,
    pub bytes_total: u64,
    /// [R12-T5] 휴지통을 비운 뒤 다시 질의한 남은 크기 합(R12-T6 부터 `storage.status` 의 `last.exec.recycle_remaining_bytes` 로 화면에 싣는다)
    pub recycle_remaining_bytes: u64,
}

impl From<&ExecOutcome> for ExecSummary {
    fn from(o: &ExecOutcome) -> ExecSummary {
        ExecSummary {
            ok_count: o.ok_count,
            locked_count: o.locked_count,
            changed_count: o.changed_count,
            failed_count: o.failed_count,
            skipped_count: o.skipped_count,
            refused_count: o.refused_count,
            bytes_total: o.bytes_total,
            recycle_remaining_bytes: o.recycle_remaining_bytes,
        }
    }
}

/// 끝난 작업 하나(스캔·실행 — 비동기로 도는 두 작업의 결과를 화면이 `storage.status` 로 본다).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct LastJob {
    pub kind: JobKind,
    pub scan_id: Option<i64>,
    pub finished_at_ms: i64,
    /// `done`·`cancelled`·`failed`·`interrupted`·`refused`
    pub outcome: &'static str,
    /// 실행이면 건수 요약
    pub exec: Option<ExecSummary>,
    /// 실패면 짧은 문구(경로 없음) — 응답 `message`(지금 언어)·`message_ko`(한국어)
    pub message: Option<CoreError>,
}

/// `storage.status` 값.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct JobStatus {
    pub job: Option<JobKind>,
    pub scan_id: Option<i64>,
    pub bytes_seen: u64,
    pub entries_seen: u64,
    pub item_count: u64,
    pub truncated: bool,
    pub started_at_ms: Option<i64>,
    pub cancel_requested: bool,
    pub last: Option<LastJob>,
}

/// 화면이 보여 줄 사건(앱이 [`StorageService::drain_events`] 로 꺼내 말풍선을 띄운다).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum StorageEvent {
    /// 원장 점검이 새 알림 행을 만들었다(`alerts.id`)
    Alert { rule: EventRuleKey, alert_id: i64 },
}

/// 시작 순서 결과(경로 없음).
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct StartupReport {
    /// 원장 복구를 건너뜀(C-1 실제 읽기 모드)
    pub recovery_skipped: bool,
    pub recovery: Option<exec::recover::StartupRecovery>,
    pub recovery_error: Option<String>,
    pub check: Option<CheckReport>,
    pub check_deferred: bool,
    pub cloud_verified: usize,
    pub cloud_error: Option<String>,
    /// 원장 복구에 걸린 시간(ms, 진단 — R3-D7 O-2 측정)
    pub recovery_ms: u64,
    /// 시작 점검에 걸린 시간(ms, 진단)
    pub check_ms: u64,
}

/// 예약 실행 결과.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct DueReport {
    pub check: Option<CheckReport>,
    pub check_deferred: bool,
    pub cloud_verified: usize,
    /// 시스템 폴더 합계 느린 큐(R3-D8 · R3-D2)를 돌렸으면 그 결과
    pub system: Option<scan::system::RefreshOutcome>,
    /// 시스템 폴더 느린 큐 때 잠금이 잡혀 있어 10분 뒤로 미뤘다
    pub system_deferred: bool,
}

struct Running {
    seq: u64,
    kind: JobKind,
    started_at_ms: i64,
    scan_id: Option<i64>,
    cancel: CancelToken,
    progress: Arc<Progress>,
}

/// 원장 점검·클라우드 재측정 예약(메모리). 돌아가며 해시 커서·마지막 순환 시각은 DB(내부 설정 키 —
/// [`check_state`])에 있다.
#[derive(Clone, Copy, Debug, Default)]
struct Schedule {
    next_check_at_ms: Option<i64>,
    next_verify_at_ms: Option<i64>,
    /// 시스템 폴더 합계 다시 재기(R3-D8 · R3-D2) — 저장값의 측정 시각 + 24시간. 저장값이 없으면 `None`(첫 `rules` 스캔이 잰다).
    next_system_at_ms: Option<i64>,
}

/// 점검 한 번의 종류(R3-D7 O-1).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum CheckPass {
    /// 시작 순서 — 존재·크기 대조만(해시 0), 알림 있음, 커서·시계 그대로
    Startup,
    /// 24시간 예약 — 돌아가며 해시(하루 몫), 알림 있음, 커서 + 마지막 순환 시각 갱신
    Scheduled,
    /// 화면 `quarantine.check` — 돌아가며 해시 1회, 알림 없음(화면이 바로 보여 줌), 커서만 갱신
    Screen,
}

/// 클라우드 미리보기 토큰이 묶는 것.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CloudGrant {
    pub root_id: i64,
    pub path: PathBuf,
}

type Notifier = Box<dyn Fn() + Send + Sync>;

struct Shared {
    cfg: StorageConfig,
    running: Mutex<Option<Running>>,
    seq: AtomicU64,
    /// 빠른 조회용 연결(목록·미리보기·설정). 오래 걸리는 작업은 자기 연결을 연다.
    db: Mutex<Option<Database>>,
    previews: Mutex<PreviewBook>,
    /// [R12-T5] 되돌릴 수 없는 정리 항목의 위험 확인 토큰(1회용·5분, 자리 하나)
    risk: StorageRisk,
    purges: Mutex<PurgeBook>,
    clouds: Mutex<TokenBook<CloudGrant>>,
    last_scan: Mutex<Option<ScanOutcome>>,
    last_job: Mutex<Option<LastJob>>,
    schedule: Mutex<Schedule>,
    due_running: AtomicBool,
    events: Mutex<Vec<StorageEvent>>,
    notifier: Mutex<Option<Notifier>>,
}

fn lock<T>(m: &Mutex<T>) -> MutexGuard<'_, T> {
    m.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
}

fn busy_error(kind: JobKind) -> CoreError {
    use crate::i18n::table::resp_storage as rs;
    let what = match kind {
        JobKind::Scan => rs::JOB_SCAN,
        JobKind::Execute => rs::JOB_EXECUTE,
        JobKind::Restore => rs::JOB_RESTORE,
        JobKind::Purge => rs::JOB_PURGE,
        JobKind::CloudApply => rs::JOB_CLOUD_APPLY,
        JobKind::Check => rs::JOB_CHECK,
    };
    CoreError::localized(ErrorCode::Busy, Msg::new("storage.busy").with_key("what", what.key))
}

/// `INTERNAL` + 문구 표 키.
fn internal(key: &'static str) -> CoreError {
    CoreError::text(ErrorCode::Internal, key)
}

/// `INTERNAL` + 문구 표 키 + 원인 글자(`{e}`).
fn internal_with(key: &'static str, e: impl fmt::Display) -> CoreError {
    CoreError::localized(ErrorCode::Internal, Msg::new(key).with("e", e.to_string()))
}

fn db_error(e: impl fmt::Display) -> CoreError {
    internal_with("storage.record_rw_failed", e)
}

fn local_refused() -> CoreError {
    CoreError::text(ErrorCode::LocalRefused, "storage.read_only_mode")
}

/// 잠금 증서. 버려질 때 잠금이 풀린다(정상 끝·오류·패닉 풀림 — AC-65 화살표 ①②③). 다른 스레드로 옮길 수 있다.
pub struct JobGuard {
    shared: Arc<Shared>,
    seq: u64,
    kind: JobKind,
    cancel: CancelToken,
    progress: Arc<Progress>,
}

impl JobGuard {
    pub fn kind(&self) -> JobKind {
        self.kind
    }

    pub fn cancel_token(&self) -> &CancelToken {
        &self.cancel
    }

    fn set_scan_id(&self, id: i64) {
        if let Some(r) = lock(&self.shared.running).as_mut().filter(|r| r.seq == self.seq) {
            r.scan_id = Some(id);
        }
    }
}

impl Drop for JobGuard {
    fn drop(&mut self) {
        let mut r = lock(&self.shared.running);
        if r.as_ref().is_some_and(|x| x.seq == self.seq) {
            *r = None;
        }
    }
}

impl fmt::Debug for JobGuard {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("JobGuard").field("kind", &self.kind).field("seq", &self.seq).finish()
    }
}

/// 저장공간 엔진(앱에 하나). 복제본끼리 같은 상태를 나눈다.
#[derive(Clone)]
pub struct StorageService {
    shared: Arc<Shared>,
}

impl fmt::Debug for StorageService {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("StorageService").field("cfg", &self.shared.cfg).finish()
    }
}

impl StorageService {
    pub fn new(cfg: StorageConfig) -> StorageService {
        StorageService {
            shared: Arc::new(Shared {
                cfg,
                running: Mutex::new(None),
                seq: AtomicU64::new(0),
                db: Mutex::new(None),
                previews: Mutex::new(preview::new_book()),
                risk: StorageRisk::new(),
                purges: Mutex::new(purge::new_book()),
                clouds: Mutex::new(TokenBook::new("cp")),
                last_scan: Mutex::new(None),
                last_job: Mutex::new(None),
                schedule: Mutex::new(Schedule::default()),
                due_running: AtomicBool::new(false),
                events: Mutex::new(Vec::new()),
                notifier: Mutex::new(None),
            }),
        }
    }

    pub fn config(&self) -> &StorageConfig {
        &self.shared.cfg
    }

    pub fn roots(&self) -> &StorageRoots {
        &self.shared.cfg.roots
    }

    /// 작업이 끝나거나 사건이 쌓일 때 부를 함수(앱: 주 창에 메시지 게시 — 어느 스레드에서든 불린다).
    pub fn set_notifier(&self, f: impl Fn() + Send + Sync + 'static) {
        *lock(&self.shared.notifier) = Some(Box::new(f));
    }

    fn notify(&self) {
        if let Some(n) = lock(&self.shared.notifier).as_ref() {
            n();
        }
    }

    // ---------------- F-03.18 잠금 ----------------

    /// 잠금을 잡는다. 이미 다른 작업이 있으면 `BUSY`(파일·DB 변화 없음).
    pub fn try_begin(&self, kind: JobKind, now: i64) -> Result<JobGuard, CoreError> {
        let mut r = lock(&self.shared.running);
        if let Some(cur) = r.as_ref() {
            return Err(busy_error(cur.kind));
        }
        let seq = self.shared.seq.fetch_add(1, Ordering::SeqCst) + 1;
        let cancel = CancelToken::new();
        let progress = Arc::new(Progress::new());
        *r = Some(Running { seq, kind, started_at_ms: now, scan_id: None, cancel: cancel.clone(), progress: progress.clone() });
        Ok(JobGuard { shared: self.shared.clone(), seq, kind, cancel, progress })
    }

    /// 지금 잡혀 있는 작업(없으면 `None`).
    pub fn running_job(&self) -> Option<JobKind> {
        lock(&self.shared.running).as_ref().map(|r| r.kind)
    }

    /// `storage.cancel` — 진행 중인 작업에 취소 신호. 반환 = 작업이 있었는가.
    pub fn cancel(&self) -> bool {
        match lock(&self.shared.running).as_ref() {
            Some(r) => {
                r.cancel.cancel();
                true
            }
            None => false,
        }
    }

    /// `storage.status`.
    pub fn status(&self) -> JobStatus {
        let last = lock(&self.shared.last_job).clone();
        let r = lock(&self.shared.running);
        match r.as_ref() {
            Some(run) => {
                let p = run.progress.snapshot();
                JobStatus {
                    job: Some(run.kind),
                    scan_id: run.scan_id,
                    bytes_seen: p.bytes_seen,
                    entries_seen: p.entries_seen,
                    item_count: p.items_found,
                    truncated: p.truncated,
                    started_at_ms: Some(run.started_at_ms),
                    cancel_requested: run.cancel.is_cancelled(),
                    last,
                }
            }
            None => JobStatus {
                job: None,
                scan_id: None,
                bytes_seen: 0,
                entries_seen: 0,
                item_count: 0,
                truncated: false,
                started_at_ms: None,
                cancel_requested: false,
                last,
            },
        }
    }

    /// 마지막으로 끝난 스캔의 요약(분류 합계에 상한을 넘은 항목 몫 포함).
    pub fn last_scan(&self, scan_id: i64) -> Option<ScanOutcome> {
        lock(&self.shared.last_scan).clone().filter(|o| o.scan_id == scan_id)
    }

    fn set_last(&self, last: LastJob) {
        *lock(&self.shared.last_job) = Some(last);
    }

    // ---------------- DB ----------------

    /// 새 연결(오래 걸리는 작업용).
    pub fn open_db(&self) -> Result<Database, CoreError> {
        Database::open(&self.shared.cfg.home, crate::APP_VERSION, crate::now_ms()).map_err(db_error)
    }

    /// 빠른 조회용 공유 연결로 `f` 를 부른다(처음이면 연다).
    pub fn with_conn<R>(&self, f: impl FnOnce(&mut Database) -> R) -> Result<R, CoreError> {
        let mut g = lock(&self.shared.db);
        if g.is_none() {
            *g = Some(self.open_db()?);
        }
        match g.as_mut() {
            Some(db) => Ok(f(db)),
            None => Err(internal("storage.record_open_failed")),
        }
    }

    fn quarantine_options(&self) -> QuarantineOptions<'_> {
        let c = &self.shared.cfg;
        QuarantineOptions { fault: c.fault.as_deref(), force_copy: c.force_copy, retention_ms: c.retention_ms }
    }

    /// 동기화 루트 목록을 다시 읽어 `cloud_roots` 를 맞춘다(실패 = `capability_probe` 만 남기고 기존 행 그대로).
    pub fn refresh_cloud_roots(&self, conn: &rusqlite::Connection, now: i64) -> Result<Vec<RootRow>, CloudError> {
        cloud_roots::refresh(conn, &*self.shared.cfg.sync_source, now).map(|o| o.visible)
    }

    /// 이 작업이 쓸 루트: 구성 루트 + 보관함 폴더 제외(D-2 "항상 제외" — 설정 값이 해석되든 아니든 글자 경로도 뺀다).
    pub fn effective_roots(&self, conn: &rusqlite::Connection) -> StorageRoots {
        let mut roots = self.shared.cfg.roots.clone();
        if let Ok(e) = settings_store::entry(conn, QUARANTINE_ROOT_KEY)
            && !e.value.is_empty()
        {
            if let Some(p) = vault_display_path(&e.value) {
                roots.exclude(&p);
            }
        }
        roots
    }

    /// 규칙 판정 묶음(내장 행 동기화 + 사용자 규칙 + 등록 클라우드 루트 + 보관함 제외).
    pub fn rule_context(&self, conn: &rusqlite::Connection, now: i64) -> Result<RuleContext, CoreError> {
        let roots = self.effective_roots(conn);
        RuleContext::load(conn, roots, now).map_err(db_error)
    }

    /// 지금 쓸 수 있는 보관함: 설정 값이 있고, 저장공간 엔진이 **적용 확인(ack)** 했고, 금지 위치·분리가 아니다.
    pub fn current_vault(&self, conn: &rusqlite::Connection) -> Result<Vault, VaultRefusal> {
        let e = settings_store::entry(conn, QUARANTINE_ROOT_KEY).map_err(|_| VaultRefusal::Unset)?;
        if e.value.is_empty() {
            return Err(VaultRefusal::Unset);
        }
        if !matches!(e.state, Some(ApplyState::Applied { .. })) {
            // 저장만 되고 판정을 통과하지 못한 값(예: 이동식인데 확인 없음)은 쓰지 않는다
            return Err(VaultRefusal::RemovableNeedsConfirm);
        }
        let cloud = rules::load_cloud_roots(conn).unwrap_or_default();
        Vault::resolve(&e.value, &self.shared.cfg.roots, &cloud)
    }

    // ---------------- 보관함 위치(설정) ----------------

    /// `config.set quarantine_root`(IF-08 + D-10 `confirm_removable`): 금지 위치·분리·이동식 확인을 **저장 전에** 판정하고,
    /// 통과하면 저장 → 저장공간 엔진 ack(→ 응답 `state=applied`). 빈 값 = 보관함 해제(그대로 ack). 거부면 저장하지 않는다.
    pub fn set_quarantine_root(&self, value: &str, confirm_removable: bool, now: i64) -> Result<SettingEntry, CoreError> {
        let value = value.trim();
        let cloud = self.with_conn(|db| rules::load_cloud_roots(db.conn()).unwrap_or_default())?;
        let stored_value = if value.is_empty() {
            String::new()
        } else {
            let v = Vault::resolve(value, &self.shared.cfg.roots, &cloud).map_err(vault_refusal_error)?;
            vault::judge_removable(v.kind(), confirm_removable).map_err(vault_refusal_error)?;
            // 저장은 화면이 고른 모양 그대로(드라이브 문자 경로) — 해석은 쓸 때마다 다시 한다
            v.root().as_str().to_owned()
        };
        self.with_conn(|db| -> Result<SettingEntry, CoreError> {
            settings_store::set(db.conn(), QUARANTINE_ROOT_KEY, &stored_value, now).map_err(|e| e.to_core_error())?;
            vault::ack_root(db.conn_mut(), &self.shared.cfg.roots, &cloud, confirm_removable, now).map_err(|e| match e {
                vault::AckError::Refused(r) => vault_refusal_error(r),
                vault::AckError::Setting(s) => s.to_core_error(),
            })?;
            settings_store::entry(db.conn(), QUARANTINE_ROOT_KEY).map_err(|e| e.to_core_error())
        })?
    }

    // ---------------- 스캔 ----------------

    /// `storage.scan`: 잠금 → 요청 검사·`running` 행 → 스캔 스레드 1개(배경 모드·자리표시자 노출은 그 스레드에서) →
    /// `scan_id` 를 바로 돌려준다. 끝나면 잠금이 풀리고 결과는 `storage.items`·`storage.status.last`.
    pub fn scan(&self, req: ScanRequest, now: i64) -> Result<i64, CoreError> {
        let guard = self.try_begin(JobKind::Scan, now)?;
        let (ctx, ticket) = self.with_conn(|db| -> Result<_, CoreError> {
            let conn = db.conn();
            let _ = self.refresh_cloud_roots(conn, now);
            let ctx = self.rule_context(conn, now)?;
            let ticket = scan::begin(conn, &ctx, &req).map_err(|e| match e {
                ScanStartError::Request(r) => CoreError::invalid_text(r.text().key),
                ScanStartError::Db(d) => db_error(d),
            })?;
            Ok((ctx, ticket))
        })??;
        guard.set_scan_id(ticket.scan_id);
        let scan_id = ticket.scan_id;
        let svc = self.clone();
        let spawned = std::thread::Builder::new().name("pcdeck-storage-scan".into()).spawn(move || {
            let guard = guard;
            // [R12-T5] `rules` 스캔은 고정 드라이브마다 휴지통을 질의해 드라이브별 항목으로 싣는다(읽기만 — 이 스캔 스레드에서).
            let ctx = if ticket.scope == crate::storage::types::ScanScope::Rules {
                ctx.with_recycle_drives(recycle_exec::survey(&*svc.shared.cfg.recycle))
            } else {
                ctx
            };
            let last = match svc.open_db() {
                Ok(db) => {
                    let r = scan::execute(db.conn(), &ctx, &ticket, guard.cancel_token(), &guard.progress);
                    match r {
                        Ok(out) => {
                            record_scan_capabilities(db.conn(), &out, crate::now_ms());
                            // `rules` 스캔이 시스템 폴더 합계를 새로 저장했을 수 있다 — 느린 큐 시각을 다시 맞춘다(R3-D8)
                            svc.refresh_system_schedule(db.conn(), crate::now_ms());
                            let outcome = if out.status == ScanStatus::Cancelled { "cancelled" } else { "done" };
                            *lock(&svc.shared.last_scan) = Some(out);
                            LastJob { kind: JobKind::Scan, scan_id: Some(scan_id), finished_at_ms: crate::now_ms(), outcome, exec: None, message: None }
                        }
                        Err(e) => scan_failed(scan_id, &e.to_string()),
                    }
                }
                Err(e) => {
                    let _ = svc.with_conn(|db| scan::record::finish_scan(db.conn(), scan_id, ScanStatus::Failed, crate::now_ms(), 0, 0));
                    scan_failed(scan_id, &e.message_ko)
                }
            };
            svc.set_last(last);
            drop(guard);
            svc.notify();
        });
        if let Err(e) = spawned {
            // 스레드를 못 만들었으면 클로저(와 잠금)가 함께 버려졌다 — 행만 마감
            let _ = self.with_conn(|db| scan::record::finish_scan(db.conn(), scan_id, ScanStatus::Failed, now, 0, 0));
            return Err(internal_with("storage.scan_start_failed", e));
        }
        Ok(scan_id)
    }

    // ---------------- 정리 미리보기·실행 ----------------

    /// `storage.preview`. 작업 중이면 `BUSY`. 보관함이 없으면 오류가 아니라 `needs_quarantine_root`.
    pub fn preview(&self, scan_id: i64, item_ids: &[i64], now: i64) -> Result<(Preview, Option<VaultRefusal>), CoreError> {
        if let Some(k) = self.running_job() {
            return Err(busy_error(k));
        }
        self.with_conn(|db| {
            let conn = db.conn();
            let vault = self.current_vault(conn);
            let refusal = vault.as_ref().err().copied();
            let mut book = lock(&self.shared.previews);
            preview::preview_with(conn, vault.as_ref().ok(), &mut book, scan_id, item_ids, &*self.shared.cfg.recycle, now)
                .map(|p| (p, refusal))
                .map_err(|e| match e {
                    PreviewError::Invalid(why) => CoreError::invalid_msg(preview_refusal(why)),
                    PreviewError::Db(d) => db_error(d),
                })
        })?
    }

    /// `storage.execute`(위험 확인 토큰 없음) = [`Self::execute_with_risk`]`(token, None, now)`.
    pub fn execute(&self, token: &str, now: i64) -> Result<i64, CoreError> {
        self.execute_with_risk(token, None, now)
    }

    /// 미리보기 토큰이 묶은 항목 중 되돌릴 수 없는 항목(`delete_irreversible`) id.
    fn irreversible_ids(&self, conn: &rusqlite::Connection, item_ids: &[i64]) -> Result<BTreeSet<i64>, CoreError> {
        let mut out = BTreeSet::new();
        for &id in item_ids {
            if preview::item(conn, id).map_err(db_error)?.is_some_and(|i| i.proposed_action == Some(ProposedAction::DeleteIrreversible)) {
                out.insert(id);
            }
        }
        Ok(out)
    }

    /// [R12-T5] `storage.confirm_risk`(경고 창의 [실행] 만 부른다): 미리보기 토큰의 되돌릴 수 없는 항목 집합에 묶인 위험 확인 토큰
    /// (1회용·5분). 토큰이 없음·만료 = `PREVIEW_EXPIRED`, 되돌릴 수 없는 항목이 없음 = `INVALID_REQUEST`. 미리보기 토큰은 쓰지 않는다.
    pub fn confirm_risk(&self, token: &str, now: i64) -> Result<String, CoreError> {
        let grant = lock(&self.shared.previews)
            .peek(token, now)
            .cloned()
            .ok_or_else(|| CoreError::new(ErrorCode::PreviewExpired))?;
        let ids = self.with_conn(|db| self.irreversible_ids(db.conn(), &grant.item_ids))??;
        if ids.is_empty() {
            return Err(CoreError::invalid_text("storage.no_irreversible"));
        }
        self.shared.risk.issue(&ids, now).ok_or_else(|| internal("storage.risk_token_failed"))
    }

    /// `storage.execute`: 잠금 → 토큰·보관함·읽기 전용 모드 확인(OS 호출 전) → [R12-T5] 휴지통 재질의(늘었으면 `PREVIEW_EXPIRED`) →
    /// 되돌릴 수 없는 항목이 있으면 위험 확인 토큰 대조(없음·불일치 = `RISK_NOT_CONFIRMED`) → 실행 스레드 1개 → `scan_id` 를 바로
    /// 돌려준다. 미리보기 토큰은 의도를 커밋한 **뒤에** 소모된다(D-6 ①). 거부는 전부 파일·DB 변경 0.
    pub fn execute_with_risk(&self, token: &str, risk_token: Option<&str>, now: i64) -> Result<i64, CoreError> {
        let guard = self.try_begin(JobKind::Execute, now)?;
        if !self.shared.cfg.roots.allows_os_changes() {
            return Err(local_refused());
        }
        let grant = lock(&self.shared.previews)
            .peek(token, now)
            .cloned()
            .ok_or_else(|| CoreError::new(ErrorCode::PreviewExpired))?;
        let (ctx, vault, irreversible) = self.with_conn(|db| -> Result<_, CoreError> {
            let conn = db.conn();
            let ctx = self.rule_context(conn, now)?;
            let vault = self.current_vault(conn).ok();
            let mut needs_vault = false;
            for &id in &grant.item_ids {
                let it = preview::item(conn, id).map_err(db_error)?;
                if it.is_some_and(|i| i.proposed_action == Some(ProposedAction::Quarantine)) {
                    needs_vault = true;
                }
            }
            if needs_vault && vault.is_none() {
                return Err(CoreError::new(ErrorCode::QuarantineRootRequired));
            }
            let irreversible = self.irreversible_ids(conn, &grant.item_ids)?;
            Ok((ctx, vault, irreversible))
        })??;
        // 휴지통이 미리보기보다 늘었으면 위험 확인 토큰을 태우기 전에 거부한다(사용자는 미리보기부터 다시).
        if recycle_exec::recheck(&*self.shared.cfg.recycle, &grant.recycle).is_err() {
            return Err(CoreError::text(ErrorCode::PreviewExpired, "storage.recycle_changed"));
        }
        let risk = if irreversible.is_empty() {
            None
        } else {
            let t = risk_token.ok_or_else(|| CoreError::new(ErrorCode::RiskNotConfirmed))?;
            Some(self.shared.risk.take(t, &irreversible, now).map_err(|_| CoreError::new(ErrorCode::RiskNotConfirmed))?)
        };
        guard.set_scan_id(grant.scan_id);
        let scan_id = grant.scan_id;
        let token = token.to_owned();
        let svc = self.clone();
        let spawned = std::thread::Builder::new().name("pcdeck-storage-exec".into()).spawn(move || {
            let guard = guard;
            let last = match svc.open_db() {
                Ok(db) => {
                    let cfg = &svc.shared.cfg;
                    let deps = ExecDeps {
                        cloud_fs: &*cfg.cloud_fs,
                        cloud_probe: &*cfg.client_probe,
                        quarantine: svc.quarantine_options(),
                        cancel: Some(guard.cancel_token()),
                        recycle: &*cfg.recycle,
                    };
                    let mut consume = || {
                        lock(&svc.shared.previews).consume(&token);
                    };
                    let r = exec::execute(db.conn(), &ctx, vault.as_ref(), &grant, risk.as_ref(), &mut consume, &deps, crate::now_ms());
                    svc.refresh_verify_schedule(db.conn());
                    exec_last(scan_id, r)
                }
                Err(e) => LastJob {
                    kind: JobKind::Execute,
                    scan_id: Some(scan_id),
                    finished_at_ms: crate::now_ms(),
                    outcome: "failed",
                    exec: None,
                    message: Some(e),
                },
            };
            svc.set_last(last);
            drop(guard);
            svc.notify();
        });
        spawned.map_err(|e| internal_with("storage.exec_start_failed", e))?;
        Ok(scan_id)
    }

    // ---------------- 격리 보관함 ----------------

    /// `quarantine.restore` — 부른 스레드에서 끝까지(대시보드 작업 스레드).
    pub fn restore(&self, ledger_id: i64, now: i64) -> Result<RestoreOutcome, CoreError> {
        let _guard = self.try_begin(JobKind::Restore, now)?;
        if !self.shared.cfg.roots.allows_os_changes() {
            return Err(local_refused());
        }
        let db = self.open_db()?;
        restore::restore(db.conn(), ledger_id, &self.shared.cfg.roots, &self.quarantine_options(), now).map_err(quarantine_error)
    }

    /// `quarantine.purge_preview`(작업 중이어도 받는다 — 읽기만).
    pub fn purge_preview(&self, ledger_ids: &[i64], now: i64) -> Result<PurgePreview, CoreError> {
        self.with_conn(|db| {
            let mut book = lock(&self.shared.purges);
            purge::purge_preview(db.conn(), &mut book, ledger_ids, now).map_err(quarantine_error)
        })?
    }

    /// `quarantine.purge` — 확인 문구 일치 + 토큰. 부른 스레드에서 끝까지.
    pub fn purge(&self, token: &str, confirm_text: &str, now: i64) -> Result<PurgeOutcome, CoreError> {
        let _guard = self.try_begin(JobKind::Purge, now)?;
        if !self.shared.cfg.roots.allows_os_changes() {
            return Err(local_refused());
        }
        let db = self.open_db()?;
        let mut book = lock(&self.shared.purges);
        purge::purge(db.conn(), &mut book, token, confirm_text, &self.shared.cfg.roots, &self.quarantine_options(), now)
            .map_err(quarantine_error)
    }

    /// `quarantine.check`(화면) — 알림은 내지 않는다(화면이 결과를 바로 보여 준다). 예약·시작 점검은 [`Self::run_check`].
    pub fn check_now(&self, now: i64) -> Result<CheckReport, CoreError> {
        let guard = self.try_begin(JobKind::Check, now)?;
        let db = self.open_db()?;
        let r = self.run_check(&guard, db.conn(), CheckPass::Screen, now);
        drop(guard);
        r
    }

    /// 점검 본체(잠금을 쥔 채로). 시작·예약 점검이면 새 알림 행을 사건으로 쌓는다. 돌아가며 해시하는 점검(예약·화면)은
    /// DB 에 영속한 커서에서 이어 가고 끝나면 커서를 다시 쓴다(R3-D7 O-1 — 재시작해도 처음부터 다시 해시하지 않는다).
    fn run_check(&self, guard: &JobGuard, conn: &rusqlite::Connection, pass: CheckPass, now: i64) -> Result<CheckReport, CoreError> {
        debug_assert_eq!(guard.kind(), JobKind::Check);
        let vault = self.current_vault(conn).ok();
        let state = check_state::load(conn);
        let raise_alerts = pass != CheckPass::Screen;
        let before: Vec<Option<(i64, i64)>> =
            EventRuleKey::ALL.iter().map(|k| alert_store::last_created(conn, k.as_str()).ok().flatten()).collect();
        let opts = CheckOptions { cursor: state.cursor, raise_alerts, size_only: pass == CheckPass::Startup, ..CheckOptions::default() };
        let rep = check::check(conn, vault.as_ref(), opts, now).map_err(db_error)?;
        match pass {
            CheckPass::Startup => {}
            // 화면 [점검]은 순환 1회를 그대로 하지만 24시간 시계는 예약 점검 몫이다(커서만 이어 쓴다)
            CheckPass::Screen => check_state::save(conn, CheckState { cursor: rep.next_cursor, ..state }, now),
            CheckPass::Scheduled => check_state::save(conn, CheckState { cursor: rep.next_cursor, rotated_at_ms: Some(now) }, now),
        }
        if raise_alerts {
            let mut new_events = Vec::new();
            for (k, prev) in EventRuleKey::ALL.iter().zip(before) {
                let after = alert_store::last_created(conn, k.as_str()).ok().flatten();
                if let Some((id, _)) = after
                    && prev.is_none_or(|(p, _)| p != id)
                {
                    new_events.push(StorageEvent::Alert { rule: *k, alert_id: id });
                }
            }
            if !new_events.is_empty() {
                lock(&self.shared.events).extend(new_events);
            }
        }
        Ok(rep)
    }

    /// 앱이 꺼내 화면에 띄울 사건.
    pub fn drain_events(&self) -> Vec<StorageEvent> {
        std::mem::take(&mut *lock(&self.shared.events))
    }

    // ---------------- 클라우드 ----------------

    /// `cloud.roots` — 다시 읽고 보이는 루트 + 동기화 앱 실행 여부. 원천을 못 읽으면(`ENUM_FAILED`) 빈 목록(화면은 카드 없음).
    pub fn cloud_roots(&self, now: i64) -> Result<Vec<(RootRow, Option<bool>)>, CoreError> {
        let rows = self.with_conn(|db| match self.refresh_cloud_roots(db.conn(), now) {
            Ok(v) => Ok(v),
            Err(CloudError::EnumFailed(_)) => Ok(Vec::new()),
            Err(e) => Err(cloud_error(e)),
        })??;
        let probe = &*self.shared.cfg.client_probe;
        Ok(rows
            .into_iter()
            .map(|r| {
                let running = r.client_exe_name.as_deref().and_then(|exe| probe.is_running(exe).ok());
                (r, running)
            })
            .collect())
    }

    /// `cloud.preview` — 속성만 읽는다(내려받기 0). 토큰은 루트·경로를 묶는다.
    pub fn cloud_preview(&self, root_id: i64, path: &Path, now: i64) -> Result<(online_only::Preview, String), CoreError> {
        self.check_cloud_target_limit(path)?;
        let db = self.open_db()?;
        let cfg = &self.shared.cfg;
        let p = online_only::preview(db.conn(), &*cfg.cloud_fs, &*cfg.client_probe, root_id, path, &|| false, now)
            .map_err(cloud_error)?;
        let token = lock(&self.shared.clouds).issue(CloudGrant { root_id, path: p.target_path.clone() }, now);
        Ok((p, token))
    }

    /// `cloud.apply` — 잠금 → 읽기 전용 모드·시험 경계 → 적용(속성만, 부른 스레드에서) → 5분 뒤 재측정 예약.
    pub fn cloud_apply(&self, token: &str, confirm_experimental: bool, now: i64) -> Result<ApplyOutcome, CoreError> {
        let guard = self.try_begin(JobKind::CloudApply, now)?;
        let cfg = &self.shared.cfg;
        if !cfg.roots.allows_os_changes() {
            return Err(local_refused());
        }
        let grant = lock(&self.shared.clouds)
            .peek(token, now)
            .cloned()
            .ok_or_else(|| CoreError::new(ErrorCode::PreviewExpired))?;
        // 토큰이 묶은 경로도 한정을 다시 본다(토큰 장부는 이 서비스의 메모리뿐이지만 경계는 실행 직전에 한 번 더)
        self.check_cloud_target_limit(&grant.path)?;
        if cfg.roots.origin() == RootsOrigin::Injected && !self.injected_cloud_target_ok(&grant.path) {
            return Err(CoreError::text(ErrorCode::LocalRefused, "storage.cloud.test_outside_tree"));
        }
        let db = self.open_db()?;
        let cancel = guard.cancel_token().clone();
        let req = ApplyRequest { root_id: grant.root_id, path: &grant.path, confirm_experimental };
        let r = online_only::apply(db.conn(), &*cfg.cloud_fs, &*cfg.client_probe, req, Actor::User, &|| cancel.is_cancelled(), now);
        let keep_token = matches!(
            r,
            Err(CloudError::RootNotFound
                | CloudError::NotUnderRoot
                | CloudError::InvalidPath(_)
                | CloudError::ExperimentalNotConfirmed
                | CloudError::ClientNotRunning
                | CloudError::PlaceholderUnavailable)
        );
        if !keep_token {
            lock(&self.shared.clouds).consume(token);
        }
        self.refresh_verify_schedule(db.conn());
        drop(guard);
        r.map_err(cloud_error)
    }

    /// 주입 모드 적용 경계: 시험 트리 안 또는 AC-18 시험 폴더 안.
    fn injected_cloud_target_ok(&self, path: &Path) -> bool {
        let Ok(p) = normalize(path) else { return false };
        let cfg = &self.shared.cfg;
        cfg.roots.base_allowed().iter().any(|r| p.is_within(r)) || cfg.cloud_target_limit.as_ref().is_some_and(|r| p.is_within(r))
    }

    /// AC-18 시험 폴더 한정(R3-D7 T7B-D1): 한정이 있으면 그 폴더 밖은 파일 시스템을 건드리기 전에 `NOT_UNDER_ROOT`.
    fn check_cloud_target_limit(&self, path: &Path) -> Result<(), CoreError> {
        let Some(limit) = &self.shared.cfg.cloud_target_limit else { return Ok(()) };
        match normalize(path) {
            Ok(p) if p.is_within(limit) => Ok(()),
            _ => Err(cloud_error(CloudError::NotUnderRoot)),
        }
    }

    /// `cloud.verify` — 예약 시각 전이면 `Pending`, 아니면 재측정(이미 잰 행은 그 값).
    pub fn cloud_verify(&self, action_id: i64, now: i64) -> Result<VerifyOutcome, CoreError> {
        let db = self.open_db()?;
        let r = online_only::verify(db.conn(), &*self.shared.cfg.cloud_fs, action_id, Actor::User, now).map_err(cloud_error);
        self.refresh_verify_schedule(db.conn());
        r
    }

    fn refresh_verify_schedule(&self, conn: &rusqlite::Connection) {
        let next = cloud_record::next_verify_due(conn).ok().flatten();
        lock(&self.shared.schedule).next_verify_at_ms = next;
    }

    // ---------------- 시작 순서·예약 ----------------

    /// 시작 순서: 원장 복구 → 원장 점검(+ 24시간 예약) → 클라우드 미측정 보충. 부른 스레드에서 끝까지(앱은
    /// [`Self::spawn_startup`] 으로 스레드 하나에서 부른다). 잠금(`check`)을 쥔 채로 복구·점검을 한다.
    pub fn startup(&self, now: i64) -> StartupReport {
        let mut rep = StartupReport::default();
        let db = match self.open_db() {
            Ok(d) => d,
            Err(e) => {
                rep.recovery_error = Some(e.message_ko);
                return rep;
            }
        };
        let conn = db.conn();
        let _ = self.refresh_cloud_roots(conn, now);
        match self.try_begin(JobKind::Check, now) {
            Ok(guard) => {
                let t = std::time::Instant::now();
                if self.shared.cfg.roots.allows_os_changes() {
                    match exec::recover::recover_all(conn, &self.quarantine_options(), now) {
                        Ok(r) => rep.recovery = Some(r),
                        Err(e) => rep.recovery_error = Some(e.to_string()),
                    }
                } else {
                    rep.recovery_skipped = true;
                }
                rep.recovery_ms = u64::try_from(t.elapsed().as_millis()).unwrap_or(u64::MAX);
                let t = std::time::Instant::now();
                // 시작 점검 = 존재·크기 대조만(해시 0 — R3-D7 O-1). 돌아가며 하는 해시는 24시간 예약 점검 몫이고, 그 시계는
                // DB 에 영속한 마지막 순환 시각을 따른다(재시작이 잦아도 하루 한 번은 돈다).
                match self.run_check(&guard, conn, CheckPass::Startup, now) {
                    Ok(c) => rep.check = Some(c),
                    Err(e) => rep.recovery_error.get_or_insert(e.message_ko).push_str(" / check"),
                }
                rep.check_ms = u64::try_from(t.elapsed().as_millis()).unwrap_or(u64::MAX);
                let next = rotation_due_at(conn, now);
                lock(&self.shared.schedule).next_check_at_ms = Some(next);
            }
            Err(_) => {
                rep.check_deferred = true;
                lock(&self.shared.schedule).next_check_at_ms = Some(now.saturating_add(CHECK_RETRY_MS));
            }
        }
        match online_only::run_due(conn, &*self.shared.cfg.cloud_fs, now) {
            Ok(v) => rep.cloud_verified = v.iter().filter(|(_, r)| matches!(r, Ok(VerifyOutcome::Done { .. }))).count(),
            Err(e) => rep.cloud_error = Some(e.to_string()),
        }
        self.refresh_verify_schedule(conn);
        self.refresh_system_schedule(conn, now);
        rep
    }

    /// 시스템 폴더 합계 느린 큐 시각을 저장값에서 다시 맞춘다(R3-D8): 측정 + 24시간, 단 지금 + 10분보다 이르지 않게(시작 직후
    /// 걷기가 사용자 작업과 겹치지 않게 — 원장 점검과 같은 규칙). 저장값이 없으면 예약하지 않는다(첫 `rules` 스캔이 잰다).
    fn refresh_system_schedule(&self, conn: &rusqlite::Connection, now: i64) {
        let next = scan::system::load(conn).map(|s| s.refresh_due_at(now.saturating_add(CHECK_RETRY_MS)));
        lock(&self.shared.schedule).next_system_at_ms = next;
    }

    /// 시작 순서를 그 일만 하고 끝나는 스레드 하나에서. `done` 은 그 스레드에서 불린다.
    pub fn spawn_startup(&self, now: i64, done: impl FnOnce(StartupReport) + Send + 'static) -> std::io::Result<()> {
        let svc = self.clone();
        self.shared.due_running.store(true, Ordering::SeqCst);
        let r = std::thread::Builder::new().name("pcdeck-storage-start".into()).spawn(move || {
            let rep = svc.startup(now);
            svc.shared.due_running.store(false, Ordering::SeqCst);
            done(rep);
            svc.notify();
        });
        if r.is_err() {
            self.shared.due_running.store(false, Ordering::SeqCst);
        }
        r.map(|_| ())
    }

    /// 예약된 일이 있는가(메모리 비교뿐 — 화면 타이머가 자주 물어도 된다).
    pub fn due(&self, now: i64) -> bool {
        if self.shared.due_running.load(Ordering::SeqCst) {
            return false;
        }
        let s = *lock(&self.shared.schedule);
        s.next_check_at_ms.is_some_and(|t| t <= now)
            || s.next_verify_at_ms.is_some_and(|t| t <= now)
            || s.next_system_at_ms.is_some_and(|t| t <= now)
    }

    /// 예약된 일을 지금 한다(부른 스레드에서): 원장 점검(잠금이 잡혀 있으면 10분 뒤로) · 때가 된 클라우드 재측정.
    pub fn run_due(&self, now: i64) -> DueReport {
        let mut rep = DueReport::default();
        let s = *lock(&self.shared.schedule);
        let Ok(db) = self.open_db() else { return rep };
        let conn = db.conn();
        if s.next_check_at_ms.is_some_and(|t| t <= now) {
            match self.try_begin(JobKind::Check, now) {
                Ok(guard) => {
                    rep.check = self.run_check(&guard, conn, CheckPass::Scheduled, now).ok();
                    lock(&self.shared.schedule).next_check_at_ms = Some(now.saturating_add(CHECK_INTERVAL_MS));
                }
                Err(_) => {
                    rep.check_deferred = true;
                    lock(&self.shared.schedule).next_check_at_ms = Some(now.saturating_add(CHECK_RETRY_MS));
                }
            }
        }
        if s.next_verify_at_ms.is_some_and(|t| t <= now) {
            if let Ok(v) = online_only::run_due(conn, &*self.shared.cfg.cloud_fs, now) {
                rep.cloud_verified = v.iter().filter(|(_, r)| matches!(r, Ok(VerifyOutcome::Done { .. }))).count();
            }
            self.refresh_verify_schedule(conn);
            // 원천이 실패해 다음 예약을 못 읽었으면 같은 시각으로 바로 다시 돌지 않게 재시도 간격만큼 미룬다
            let mut sch = lock(&self.shared.schedule);
            if sch.next_verify_at_ms.is_some_and(|t| t <= now) {
                sch.next_verify_at_ms = Some(now.saturating_add(cloud_record::VERIFY_RETRY_MS));
            }
        }
        if s.next_system_at_ms.is_some_and(|t| t <= now) {
            self.run_system_refresh(conn, now, &mut rep);
        }
        rep
    }

    /// 시스템 폴더 합계 느린 큐(R3-D8 · R3-D2): 작업 잠금(`scan` — 화면에는 스캔 중으로 보이고 [취소]로 멈출 수 있다) 안에서,
    /// 이 스레드를 배경 우선순위로 두고(`scan::system::refresh`) `%WINDIR%`·Program Files 만 걸어 저장한다. 잠금이 잡혀 있거나
    /// 취소면 10분 뒤 다시, 걸었는데 저장하지 못했으면(대상 열거·DB 실패) 24시간 뒤 다시 — 실패가 계속될 때 10분마다 시스템
    /// 폴더를 다시 걷는 고리를 만들지 않는다(그동안 `rules` 스캔은 기존 저장값을 그대로 싣는다). 래치 아님 — 다음 시각이 늘 잡힌다.
    /// 저장되면 측정 + 24시간.
    fn run_system_refresh(&self, conn: &rusqlite::Connection, now: i64, rep: &mut DueReport) {
        let retry = now.saturating_add(CHECK_RETRY_MS);
        let guard = match self.try_begin(JobKind::Scan, now) {
            Ok(g) => g,
            Err(_) => {
                rep.system_deferred = true;
                lock(&self.shared.schedule).next_system_at_ms = Some(retry);
                return;
            }
        };
        let outcome = match self.rule_context(conn, now) {
            Ok(ctx) => scan::system::refresh(conn, &ctx, guard.cancel_token(), &guard.progress),
            Err(_) => scan::system::RefreshOutcome::NotSaved,
        };
        drop(guard);
        rep.system = Some(outcome);
        let next = match outcome {
            scan::system::RefreshOutcome::Saved { .. } => scan::system::load(conn).map(|s| s.refresh_due_at(retry)).or(Some(retry)),
            scan::system::RefreshOutcome::NoTargets => None,
            scan::system::RefreshOutcome::NotSaved => Some(now.saturating_add(scan::system::REFRESH_INTERVAL_MS)),
            scan::system::RefreshOutcome::Cancelled => Some(retry),
        };
        lock(&self.shared.schedule).next_system_at_ms = next;
    }

    /// [`Self::run_due`] 를 그 일만 하고 끝나는 스레드 하나에서(이미 돌고 있으면 만들지 않는다). 반환 = 만들었는가.
    pub fn spawn_due(&self, now: i64) -> bool {
        if self.shared.due_running.swap(true, Ordering::SeqCst) {
            return false;
        }
        let svc = self.clone();
        let r = std::thread::Builder::new().name("pcdeck-storage-due".into()).spawn(move || {
            let _ = svc.run_due(now);
            svc.shared.due_running.store(false, Ordering::SeqCst);
            svc.notify();
        });
        if r.is_err() {
            self.shared.due_running.store(false, Ordering::SeqCst);
            return false;
        }
        true
    }

    /// 다음 원장 점검을 지금으로 당긴다(시험 제어·진단 — 예약 경로 그대로 돌게).
    pub fn force_check_due(&self, now: i64) {
        lock(&self.shared.schedule).next_check_at_ms = Some(now);
    }

    /// 다음 예약 시각들(진단·시험).
    pub fn schedule(&self) -> (Option<i64>, Option<i64>) {
        let s = *lock(&self.shared.schedule);
        (s.next_check_at_ms, s.next_verify_at_ms)
    }

    /// 다음 시스템 폴더 합계 느린 큐 시각(진단·시험, R3-D8).
    pub fn system_refresh_due_at(&self) -> Option<i64> {
        lock(&self.shared.schedule).next_system_at_ms
    }

    /// 시스템 폴더 합계 느린 큐를 지금으로 당긴다(시험 제어·진단 — 예약 경로 그대로 돌게). 저장값이 없어도 당긴다.
    pub fn force_system_due(&self, now: i64) {
        lock(&self.shared.schedule).next_system_at_ms = Some(now);
    }
}

/// 원장 점검의 돌아가며 해시 상태.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
struct CheckState {
    /// 다음 순환이 이어 갈 원장 id(이 id 보다 큰 것부터, 0 = 처음부터)
    cursor: i64,
    /// 마지막 예약 순환 시각(없음 = 아직 시계를 시작하지 않음)
    rotated_at_ms: Option<i64>,
}

/// 원장 점검 상태의 영속(R3-D7 O-1). 자리 = 기존 `settings` 테이블의 내부 키 1개(`QUARANTINE_CHECK_STATE_KEY` — 스키마 변경 없음).
/// 읽기 실패·깨진 값 = 처음 상태(커서 0·시계 없음 — 보수 쪽: 처음부터 다시 해시할 뿐 건너뛰지 않는다). 쓰기 실패는 무시(다음
/// 순환이 같은 커서에서 다시 — 해시를 한 번 더 할 뿐).
mod check_state {
    use super::CheckState;
    use crate::settings::defs::{CONSUMER_STORAGE, QUARANTINE_CHECK_STATE_KEY, def};
    use rusqlite::{Connection, OptionalExtension, params};

    pub(super) fn parse(v: &str) -> Option<CheckState> {
        let (a, b) = v.split_once(':')?;
        let cursor = a.parse::<i64>().ok().filter(|c| *c >= 0)?;
        let at = b.parse::<i64>().ok().filter(|t| *t >= 0)?;
        Some(CheckState { cursor, rotated_at_ms: Some(at) })
    }

    pub(super) fn load(conn: &Connection) -> CheckState {
        let v: Option<String> = conn
            .query_row("SELECT value FROM settings WHERE setting_key = ?1", params![QUARANTINE_CHECK_STATE_KEY], |r| r.get(0))
            .optional()
            .ok()
            .flatten();
        v.as_deref().and_then(parse).unwrap_or_default()
    }

    pub(super) fn save(conn: &Connection, st: CheckState, now: i64) {
        let value = format!("{}:{}", st.cursor.max(0), st.rotated_at_ms.unwrap_or(now).max(0));
        if def(QUARANTINE_CHECK_STATE_KEY).is_none_or(|d| (d.validate)(&value).is_err()) {
            return;
        }
        let _ = conn.execute(
            "INSERT INTO settings (setting_key, value, updated_at_ms, consumer, applied_at_ms, applied_by)              VALUES (?1, ?2, ?3, ?4, ?3, ?4)              ON CONFLICT(setting_key) DO UPDATE SET value = excluded.value, updated_at_ms = excluded.updated_at_ms,              consumer = excluded.consumer, applied_at_ms = excluded.applied_at_ms, applied_by = excluded.applied_by",
            params![QUARANTINE_CHECK_STATE_KEY, value, now, CONSUMER_STORAGE],
        );
    }
}

/// 시작 뒤 다음 예약 순환 시각: 마지막 순환 + 24시간, 단 시작 직후 해시가 사용자 작업과 겹치지 않게 지금 + 10분보다 이르지
/// 않게. 시계가 없으면(첫 시작) 지금을 순환 시각으로 적고 24시간 뒤.
fn rotation_due_at(conn: &rusqlite::Connection, now: i64) -> i64 {
    let st = check_state::load(conn);
    match st.rotated_at_ms {
        Some(at) => at.saturating_add(CHECK_INTERVAL_MS).max(now.saturating_add(CHECK_RETRY_MS)),
        None => {
            check_state::save(conn, CheckState { cursor: st.cursor, rotated_at_ms: Some(now) }, now);
            now.saturating_add(CHECK_INTERVAL_MS)
        }
    }
}

/// 영속한 점검 상태(진단·시험): `(커서, 마지막 순환 시각)`.
pub fn persisted_check_state(conn: &rusqlite::Connection) -> (i64, Option<i64>) {
    let st = check_state::load(conn);
    (st.cursor, st.rotated_at_ms)
}

/// 설정 값(드라이브 문자 경로 또는 볼륨 GUID 경로)의 지금 표시 경로.
fn vault_display_path(value: &str) -> Option<PathBuf> {
    if value.starts_with("\\\\?\\Volume{") || value.starts_with("\\\\?\\volume{") {
        crate::storage::fsops::volume::from_volume_path(Path::new(value))
    } else {
        Some(PathBuf::from(value))
    }
}

fn scan_failed(scan_id: i64, why: &str) -> LastJob {
    let _ = why; // 경로가 섞일 수 있는 OS 문구는 화면에 싣지 않는다
    LastJob {
        kind: JobKind::Scan,
        scan_id: Some(scan_id),
        finished_at_ms: crate::now_ms(),
        outcome: "failed",
        exec: None,
        message: Some(internal("storage.last.scan_failed")),
    }
}

fn exec_last(scan_id: i64, r: Result<ExecOutcome, exec::ExecError>) -> LastJob {
    let (outcome, exec, message) = match r {
        Ok(o) => ("done", Some(ExecSummary::from(&o)), None),
        Err(exec::ExecError::Interrupted) => ("interrupted", None, Some(internal("storage.last.exec_interrupted"))),
        Err(exec::ExecError::PreviewExpired) => ("refused", None, Some(CoreError::new(ErrorCode::PreviewExpired))),
        Err(exec::ExecError::QuarantineRootRequired) => ("refused", None, Some(CoreError::new(ErrorCode::QuarantineRootRequired))),
        Err(exec::ExecError::LocalRefused) => ("refused", None, Some(local_refused())),
        Err(exec::ExecError::Invalid(why)) => {
            ("refused", None, Some(CoreError::invalid_msg(Msg::new("storage.last.exec_invalid").with("why", why.to_string()))))
        }
        Err(exec::ExecError::RiskNotConfirmed) => ("refused", None, Some(CoreError::new(ErrorCode::RiskNotConfirmed))),
        Err(exec::ExecError::Db(_)) => ("failed", None, Some(internal("storage.last.exec_db"))),
    };
    LastJob { kind: JobKind::Execute, scan_id: Some(scan_id), finished_at_ms: crate::now_ms(), outcome, exec, message }
}

/// 스캔 스레드의 노출 모드·배경 모드가 대체·실패였으면 `capability_probe`(D-11 — 호출자 T4 몫).
fn record_scan_capabilities(conn: &rusqlite::Connection, out: &ScanOutcome, now: i64) {
    match out.exposure {
        Some(ExposureReport::ProcessFallback(_)) => cloud_record::capability(conn, "scan_expose_thread", "unavailable", None, now),
        Some(ExposureReport::Failed(_)) => cloud_record::capability(conn, "scan_expose_placeholders", "error", None, now),
        _ => {}
    }
    if let Some(Background::Failed(code)) = out.background {
        cloud_record::capability(conn, "scan_background_mode", "error", Some(code), now);
    }
}

fn preview_refusal(why: &str) -> Msg {
    match why {
        "no_items" => Msg::new("storage.preview.no_items"),
        "too_many_items" => Msg::new("storage.preview.too_many"),
        "scan_not_done" => Msg::new("storage.preview.scan_not_done"),
        "duplicate_item" => Msg::new("storage.preview.duplicate"),
        "unknown_item" | "item_not_in_scan" => Msg::new("storage.preview.not_in_scan"),
        "already_executed" => Msg::new("storage.preview.already_executed"),
        "not_selectable" => Msg::new("storage.preview.not_selectable"),
        other => Msg::new("storage.preview.other").with("why", other.to_owned()),
    }
}

/// 보관함 판정 거부 → 응답 오류. 분리 = `VOLUME_DETACHED`, 그 밖 = `INVALID_REQUEST`(문구 = 판정 문구).
pub fn vault_refusal_error(r: VaultRefusal) -> CoreError {
    match r {
        VaultRefusal::Detached => CoreError::text(ErrorCode::VolumeDetached, r.text().key),
        _ => CoreError::invalid_text(r.text().key),
    }
}

/// 격리 계층 오류 → 응답 오류(D-10 표).
pub fn quarantine_error(e: QuarantineError) -> CoreError {
    match e {
        QuarantineError::VolumeDetached => CoreError::new(ErrorCode::VolumeDetached),
        QuarantineError::LocalRefused => local_refused(),
        QuarantineError::PreviewExpired => CoreError::new(ErrorCode::PreviewExpired),
        QuarantineError::ConfirmText => CoreError::invalid_msg(
            Msg::new("quarantine.err.confirm_text").with_key("phrase", crate::i18n::table::resp_storage::PURGE_CONFIRM.key),
        ),
        QuarantineError::NotFound => CoreError::invalid_text("storage.quarantine.record_not_found"),
        QuarantineError::State => CoreError::invalid_text("storage.quarantine.bad_state"),
        QuarantineError::QuarantineFileMissing => internal("quarantine.err.file_missing"),
        QuarantineError::HashMismatch => internal("quarantine.err.hash_mismatch"),
        QuarantineError::Interrupted => internal("quarantine.err.interrupted"),
        QuarantineError::Fs(f) if f.is_access_denied() => internal("quarantine.err.access_denied"),
        QuarantineError::Fs(_) | QuarantineError::Proof(_) | QuarantineError::Path(_) => internal("quarantine.err.fs_failed"),
        QuarantineError::Db(d) => db_error(d),
    }
}

/// 클라우드 오류 → 응답 오류(D-10 표 — `NOT_UNDER_ROOT`·`ROOT_NOT_FOUND`·`CLIENT_NOT_RUNNING`).
pub fn cloud_error(e: CloudError) -> CoreError {
    match e {
        CloudError::RootNotFound => CoreError::new(ErrorCode::RootNotFound),
        CloudError::NotUnderRoot => CoreError::new(ErrorCode::NotUnderRoot),
        CloudError::ClientNotRunning => CoreError::new(ErrorCode::ClientNotRunning),
        CloudError::ExperimentalNotConfirmed => {
            CoreError::invalid_text("storage.cloud.experimental")
        }
        CloudError::ActionNotFound => CoreError::invalid_text("storage.cloud.action_not_found"),
        CloudError::InvalidPath(_) => CoreError::invalid_text("storage.cloud.invalid_path"),
        CloudError::Cancelled => internal("cloud.err.cancelled"),
        CloudError::EnumFailed(_) => internal("cloud.err.enum_failed"),
        CloudError::PlaceholderUnavailable => internal("cloud.err.placeholder_unavailable"),
        CloudError::Fs(f) if f.is_access_denied() => internal("cloud.err.access_denied"),
        CloudError::Fs(_) => internal("cloud.err.fs_failed"),
        CloudError::Db(_) => internal("cloud.err.db_failed"),
    }
}
