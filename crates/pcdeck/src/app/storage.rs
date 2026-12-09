//! 저장공간 엔진의 앱 쪽 연결 (R3-T4) — 엔진(`pcdeck_core::storage::job::StorageService`)을 **하나만** 만들어 대시보드와
//! 나누고, 시작 순서·느린 예약·알림 말풍선을 잇는다.
//!
//! - 만들기([`init`]): 루트 해석 = 운영 모드 → 알려진 폴더 / 시험 모드 + `--storage-real-roots-readonly` → 실제 경로 읽기
//!   전용(C-1) / 시험 모드 + `--storage-test-tree=<폴더>` → 그 폴더 아래 가짜 프로필 주입 / 시험 모드 + 둘 다 없음 → 저장공간
//!   없음(`RootsError::ProductionRootsInTestMode` 문구가 그대로 화면 이유가 된다). 안전 모드에서는 만들지 않는다(시작
//!   순서의 복구·점검이 비정상 종료의 원인일 수 있다 — 작업 모드와 같은 규칙).
//! - 동기화 루트 원천: 운영·C-1 = 레지스트리, 주입 = `--storage-test-cloud-root` 하나 또는 없음(시험이 사용자의 실제
//!   OneDrive 를 시험 DB 에 등록하지 않게). 예외 하나 — 주입 + `--storage-cloud-test-folder`(AC-18, T-2 결재) = 레지스트리를
//!   원천으로 쓰되 클라우드 미리보기·적용은 그 시험 폴더 안만(`StorageConfig::limit_cloud_to_test_folder`), 스캔은 시험 트리만.
//! - 시작 순서(원장 복구 → 점검 → 클라우드 미측정 보충)는 그 일만 하고 끝나는 스레드 하나. 예약은 주 창 0.5초 틱이
//!   1분마다 [`on_tick`] 으로 `due` 를 묻고(메모리 비교), 때가 되면 그때만 스레드 하나 — **상시 스레드 0**.
//! - 엔진이 작업을 끝내거나 사건(새 알림 행)을 쌓으면 어느 스레드에서든 주 창에 `WM_APP_STORAGE` 를 게시한다 → [`on_message`]
//!   가 UI 스레드에서 사건을 꺼내 말풍선을 띄운다([저장공간 열기] — 대시보드 `#storage`).

use super::log;
use crate::args::Options;
use crate::notify::model::BubbleSource;
use pcdeck_core::error::CoreError;
use pcdeck_core::cloud::registry::{EnumError, RawSyncRoot, SyncRootRead, SyncRootSource, WinSyncRootSource};
use pcdeck_core::home::{DataHome, RunMode};
use pcdeck_core::storage::job::{StorageConfig, StorageEvent, StorageService};
use pcdeck_core::storage::pathguard::normalize;
use pcdeck_core::storage::roots::{InjectedLayout, StorageRoots};
use std::path::PathBuf;
use std::sync::atomic::{AtomicIsize, Ordering};
use std::sync::{Arc, Mutex, OnceLock};
use windows::Win32::Foundation::{LPARAM, WPARAM};
use windows::Win32::UI::WindowsAndMessaging::PostMessageW;

/// 1분(0.5초 틱 120번)마다 예약을 묻는다.
pub(super) const DUE_EVERY_TICKS: u64 = 120;

static SERVICE: OnceLock<StorageService> = OnceLock::new();
/// 엔진이 없는 이유 — 안전 모드는 값으로 들고 있다가 부를 때 지금 언어로 푼다(루트 해석 실패 이유는 시험 인자 오류라 영어 글자 그대로).
#[derive(Clone)]
enum Why {
    SafeMode,
    Text(String),
}

static UNAVAILABLE: Mutex<Option<Why>> = Mutex::new(None);
static MAIN_RAW: AtomicIsize = AtomicIsize::new(0);

/// 엔진(없으면 `None` — 안전 모드·루트 해석 실패).
pub fn service() -> Option<&'static StorageService> {
    SERVICE.get()
}

/// 엔진이 없는 이유를 응답 오류로 — 안전 모드·아직 준비 안 됨은 문구 키(응답 `message` 가 응답 언어로 풀린다), 루트 해석 실패 이유는
/// 시험 인자 오류라 영어 글자 그대로(`LOCAL_REFUSED`).
pub fn unavailable_error() -> CoreError {
    use pcdeck_core::error::ErrorCode;
    let why = UNAVAILABLE.lock().unwrap_or_else(std::sync::PoisonError::into_inner).clone();
    match why {
        None => CoreError::text(ErrorCode::LocalRefused, "native.storage.not_ready"),
        Some(Why::SafeMode) => CoreError::text(ErrorCode::LocalRefused, "native.storage.safe_mode"),
        Some(Why::Text(s)) => CoreError::with_message(ErrorCode::LocalRefused, s),
    }
}

fn set_unavailable(why: Why) {
    *UNAVAILABLE.lock().unwrap_or_else(std::sync::PoisonError::into_inner) = Some(why);
}

/// 주입 모드의 동기화 루트 원천 — 시험이 고른 폴더 하나(OneDrive 개인 계정 모양 — `verified`) 또는 없음.
struct InjectedSyncRoots(Option<PathBuf>);

impl SyncRootSource for InjectedSyncRoots {
    fn read(&self) -> Result<SyncRootRead, EnumError> {
        let roots = self
            .0
            .iter()
            .map(|p| RawSyncRoot { sync_root_id: "OneDrive!S-1-5-21-0-0-0-1001!Personal".into(), root_path: p.clone() })
            .collect();
        Ok(SyncRootRead { roots, unreadable: Vec::new() })
    }
}

/// 루트·원천을 고른다. 실패 = 화면에 보일 이유.
fn build_config(home: &DataHome, opts: &Options) -> Result<StorageConfig, String> {
    let mode = home.mode();
    let test_only = opts.storage_test_tree.is_some() || opts.storage_test_cloud_root.is_some() || opts.storage_cloud_test_folder.is_some();
    if mode == RunMode::Production && (test_only || opts.storage_real_roots_readonly) {
        return Err("--storage-* test arguments are only used in test mode (--test-mode + PCDECK_HOME)".into());
    }
    if let Some(tree) = &opts.storage_test_tree {
        if opts.storage_real_roots_readonly {
            return Err("--storage-test-tree and --storage-real-roots-readonly cannot be used together".into());
        }
        let layout = InjectedLayout::standard(tree);
        for p in [&layout.profile, &layout.local_app_data, &layout.temp, &layout.system_drive] {
            // 시험 트리 뼈대(폴더 만들기만 — 지우지 않는다). 루트 검사가 트리 위치를 다시 본다.
            let _ = std::fs::create_dir_all(p);
        }
        let roots = StorageRoots::injected(mode, &layout, home.root()).map_err(|e| e.to_string())?;
        let tree_n = normalize(tree).map_err(|_| "the test tree path is not valid".to_owned())?;
        let cloud = match &opts.storage_test_cloud_root {
            Some(c) => {
                let n = normalize(c).map_err(|_| "the test cloud root path is not valid".to_owned())?;
                if !n.is_within(&tree_n) {
                    return Err("--storage-test-cloud-root must be inside the test tree".into());
                }
                Some(n.to_path_buf())
            }
            None => None,
        };
        if let Some(f) = &opts.storage_cloud_test_folder {
            // AC-18(T-2, R3-D7 T7B-D1): 실제 레지스트리의 동기화 루트를 시험 DB 에 등록하되 cloud.preview·apply 는 이 시험 폴더
            // 안만(그 밖 = NOT_UNDER_ROOT), 스캔은 시험 트리 그대로. 폴더가 어느 동기화 루트 안도 아니면 시작 거부.
            if cloud.is_some() {
                return Err("--storage-cloud-test-folder and --storage-test-cloud-root cannot be used together".into());
            }
            let mut cfg = StorageConfig::new(home.clone(), roots, Arc::new(WinSyncRootSource));
            cfg.limit_cloud_to_test_folder(f)?;
            return Ok(cfg);
        }
        return Ok(StorageConfig::new(home.clone(), roots, Arc::new(InjectedSyncRoots(cloud))));
    }
    if test_only {
        return Err("--storage-test-cloud-root and --storage-cloud-test-folder go with --storage-test-tree".into());
    }
    let roots = StorageRoots::resolve_os(mode, opts.storage_real_roots_readonly, home.root()).map_err(|e| e.to_string())?;
    Ok(StorageConfig::new(home.clone(), roots, Arc::new(WinSyncRootSource)))
}

/// 시작 때 한 번(막대를 만든 뒤 — 알림 말풍선을 띄울 자리가 있게). `done_msg` = 주 창에 게시할 메시지.
pub fn init(home: &DataHome, opts: &Options, safe_mode: bool, main_raw: isize, done_msg: u32) {
    MAIN_RAW.store(main_raw, Ordering::SeqCst);
    if safe_mode {
        set_unavailable(Why::SafeMode);
        log("storage-engine skipped (safe_mode)");
        return;
    }
    let cfg = match build_config(home, opts) {
        Ok(c) => c,
        Err(why) => {
            log(&format!("storage-engine unavailable why={why:?}"));
            set_unavailable(Why::Text(why));
            return;
        }
    };
    let origin = cfg.roots.origin();
    let svc = StorageService::new(cfg);
    svc.set_notifier(move || {
        let raw = MAIN_RAW.load(Ordering::SeqCst);
        // SAFETY: 주 창 핸들 — 이미 없으면 게시가 실패할 뿐이다(어느 스레드에서나 안전한 호출).
        let _ = unsafe { PostMessageW(Some(crate::win::from_raw(raw)), done_msg, WPARAM(0), LPARAM(0)) };
    });
    if SERVICE.set(svc.clone()).is_err() {
        return;
    }
    log(&format!("storage-engine started origin={origin:?} (no standing thread - one thread per job)"));
    let started = svc.spawn_startup(pcdeck_core::now_ms(), |rep| {
        // 다른 스레드 — 기록만(경로 없음)
        log(&format!(
            "storage-startup recovery_skipped={} recovery={:?} recovery_error={:?} check={:?} check_deferred={} cloud_verified={} cloud_error={:?} recovery_ms={} check_ms={}",
            rep.recovery_skipped,
            rep.recovery,
            rep.recovery_error,
            rep.check.as_ref().map(|c| (c.mismatch_total(), c.detached_rows)),
            rep.check_deferred,
            rep.cloud_verified,
            rep.cloud_error,
            rep.recovery_ms,
            rep.check_ms
        ));
    });
    if let Err(e) = started {
        log(&format!("storage-startup-spawn-failed err={e}"));
    }
}

/// 주 창 틱(1분마다): 예약된 일이 있으면 그 일만 하는 스레드 하나.
pub(super) fn on_tick() {
    if let Some(svc) = service()
        && svc.due(pcdeck_core::now_ms())
    {
        let spawned = svc.spawn_due(pcdeck_core::now_ms());
        log(&format!("storage-due spawned={spawned}"));
    }
}

/// `WM_APP_STORAGE`(UI 스레드, 빌림 밖): 쌓인 사건 → 말풍선.
pub(super) fn on_message() {
    let Some(svc) = service() else { return };
    for ev in svc.drain_events() {
        match ev {
            StorageEvent::Alert { rule, alert_id } => {
                log(&format!("storage-alert rule={} id={alert_id}", rule.as_str()));
                crate::notify::flow::show_bubble(super::PendingBubble { id: alert_id, source: BubbleSource::Storage(rule), reminder: false });
            }
        }
    }
}

/// 시험 제어 `storage …`: `check`(예약 점검을 지금 — 실제 경로 그대로) · `system`(시스템 폴더 합계 느린 큐를 지금, R3-D8) ·
/// `status`.
pub(super) fn test_command(rest: &str) {
    let Some(svc) = service() else {
        return log(&format!("storage-command unavailable why={:?}", unavailable_error().message(pcdeck_core::i18n::current())));
    };
    match rest {
        "check" => {
            // 24시간 예약 점검과 같은 길(알림 행·말풍선 포함) — 예약 시각만 지금으로 당긴다
            let now = pcdeck_core::now_ms();
            svc.force_check_due(now);
            log(&format!("storage-check-forced spawned={}", svc.spawn_due(now)));
        }
        "system" => {
            // 24시간 시스템 폴더 합계 느린 큐와 같은 길(작업 잠금·배경 우선순위) — 예약 시각만 지금으로 당긴다
            let now = pcdeck_core::now_ms();
            svc.force_system_due(now);
            log(&format!("storage-system-forced spawned={}", svc.spawn_due(now)));
        }
        "status" => log(&format!(
            "storage-status {:?} schedule={:?} system_due={:?}",
            svc.status(),
            svc.schedule(),
            svc.system_refresh_due_at()
        )),
        _ => log("command-error storage check|system|status"),
    }
}
