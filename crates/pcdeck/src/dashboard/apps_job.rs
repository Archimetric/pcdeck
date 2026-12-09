//! 대시보드 "도구 → 기본 앱"(R12-T3 — `tools.apps.*`, 코어 `ipc/tools/apps.rs`·`tools/apps/**`, 03 §5.10 "도구" 행)이 닿는 곳.
//! `startup_job.rs`(R12-T1b)와 같은 모양이다.
//!
//! ## 손잡이
//! 앱이 쥐는 기본 앱 서비스는 여기 하나다([`startup`] — `app/startup.rs` 가 시작 프로그램 다음, Windows 설정보다 먼저 부른다). 서비스 하나
//! (목록 식별자·미리보기 토큰·위험 확인 토큰 자리·변경 잠금)를 `Arc` 로 들고, 작업마다 자기 DB 연결을 연다. 이 묶음은 **대시보드 다리에만**
//! 있다(F-00.18 — 막대·패널 해석기는 `tools.*` 를 `LOCAL_REFUSED` 로 거부, 코어 `ipc::tools::gate`).
//!
//! ## 길
//! 모든 `tools.apps.*` 는 대시보드 작업 스레드(`jobs.rs`) → [`run`] → 코어 `handle_limited`(일은 새 스레드 — 거기서 COM 을 MTA 로 초기화해
//! WinRT 를 부른다, 응답은 목록 10초·동작 30초까지 — 넘으면 `TOOLS_TIMEOUT`, 일은 끝까지 돌아 기록을 확정한다, 불변식 8 · M-10).
//!
//! ## 시작 순서
//! ① 서비스를 만든다 ② 화면 명령을 받기 전에 `recover_pending` 을 한 번(F-24.8 — 중단된 제거의 행을 실제 패키지 목록으로 확정). 시작 때 하는
//! 일은 패키지 열거(읽기) + DB 기록뿐이고 제거는 하지 않는다. 확정할 `pending` 행이 없으면 열거도 하지 않는다.
//!
//! ## 시험 모드 (RG5 — 시험이 개발자 계정의 실제 앱을 제거하지 않는다)
//! 시험 모드(`--test-mode` + `PCDECK_HOME`)는 **실제 뒷단을 만들지 않는다.** 시험 기능 `test-winset` 빌드는 메모리 가짜 뒷단을, 기능이 없는
//! 빌드는 아무것도 읽지도 바꾸지도 않는 뒷단([`AppAppsBackend::Inert`])을 쓴다. 운영 결과물에는 가짜 뒷단이 컴파일되지 않는다(`cfg`).

use crate::app;
use pcdeck_core::db::Database;
use pcdeck_core::error::{CoreError, ErrorCode};
use pcdeck_core::home::{DataHome, RunMode};
use pcdeck_core::i18n;
use pcdeck_core::ipc::tools::apps::{AppsCommand, handle_limited};
use pcdeck_core::json::Value;
use pcdeck_core::tools::apps::AppsService;
use pcdeck_core::tools::apps::backend::{AppsBackend, BackendError, RemoveOutcome};
use pcdeck_core::tools::apps::backend_win::WinAppsBackend;
use pcdeck_core::tools::apps::model::RawPackage;
use pcdeck_core::tools::lock::ToolsLock;
use pcdeck_core::tools::startup::Limits;
use pcdeck_core::tools::startup::model::DriveKind;
use std::sync::{Arc, Mutex, PoisonError};

/// 앱이 쓰는 기본 앱 뒷단 — 실행 모드가 정한다.
pub enum AppAppsBackend {
    /// 운영: 지금 사용자의 실제 뒷단(바꾸는 호출은 옵션 없는 제거 하나 — 코어 `backend.rs`).
    Real(WinAppsBackend),
    /// 시험 모드(시험 기능 없음): 아무것도 읽지도 바꾸지도 않는다(OS 호출 0).
    #[cfg_attr(feature = "test-winset", allow(dead_code))]
    Inert,
    /// 시험 모드(시험 기능 빌드): 메모리 가짜 뒷단.
    #[cfg(any(test, feature = "test-winset"))]
    Fake(pcdeck_core::tools::apps::backend_fake::FakeAppsBackend),
}

/// `Inert` 가 돌려주는 오류 번호(ERROR_ACCESS_DENIED 와 같은 값 — 실제 OS 를 부르지 않았다는 표시일 뿐이다).
const INERT_OS_ERROR: u32 = 5;

macro_rules! route {
    ($self:ident, $b:ident => $call:expr, $inert:expr) => {
        match $self {
            AppAppsBackend::Real($b) => $call,
            AppAppsBackend::Inert => $inert,
            #[cfg(any(test, feature = "test-winset"))]
            AppAppsBackend::Fake($b) => $call,
        }
    };
}

impl AppsBackend for AppAppsBackend {
    fn packages(&self) -> Result<Vec<RawPackage>, BackendError> {
        route!(self, b => b.packages(), Err(BackendError::Os(INERT_OS_ERROR)))
    }

    fn running_package_full_names(&self) -> Result<Vec<String>, BackendError> {
        route!(self, b => b.running_package_full_names(), Err(BackendError::Os(INERT_OS_ERROR)))
    }

    fn remove_package(&self, full_name: &str) -> RemoveOutcome {
        route!(self, b => b.remove_package(full_name), RemoveOutcome::Failed(INERT_OS_ERROR))
    }

    fn launch_uri(&self, uri: &str) -> Result<bool, BackendError> {
        route!(self, b => b.launch_uri(uri), Err(BackendError::Os(INERT_OS_ERROR)))
    }

    fn drive_kind(&self, root: &str) -> DriveKind {
        route!(self, b => b.drive_kind(root), DriveKind::Unknown)
    }

    fn folder_size(&self, path: &str) -> Option<u64> {
        route!(self, b => b.folder_size(path), None)
    }

    fn user_terms(&self) -> Vec<String> {
        route!(self, b => b.user_terms(), Vec::new())
    }
}

struct Installed {
    service: Arc<AppsService<AppAppsBackend>>,
    home: DataHome,
}

/// 서비스 자리(앱에 하나). 시작 때 한 번 채우고 끝까지 둔다 — 시험만 비우고 다시 채운다(`install_for_test`).
static INSTALLED: Mutex<Option<Arc<Installed>>> = Mutex::new(None);

fn installed() -> Option<Arc<Installed>> {
    INSTALLED.lock().unwrap_or_else(PoisonError::into_inner).clone()
}

fn set_installed(value: Option<Installed>) {
    *INSTALLED.lock().unwrap_or_else(PoisonError::into_inner) = value.map(Arc::new);
}

#[cfg(any(test, feature = "test-winset"))]
fn test_mode_backend() -> AppAppsBackend {
    AppAppsBackend::Fake(pcdeck_core::tools::apps::backend_fake::FakeAppsBackend::new())
}

#[cfg(not(any(test, feature = "test-winset")))]
fn test_mode_backend() -> AppAppsBackend {
    AppAppsBackend::Inert
}

/// 실행 모드에 맞는 뒷단. **시험 모드에서는 어떤 경우에도 `Real` 이 아니다.**
fn build_backend(mode: RunMode) -> AppAppsBackend {
    match mode {
        RunMode::Production => AppAppsBackend::Real(WinAppsBackend),
        RunMode::Test => test_mode_backend(),
    }
}

/// 시작 때 한 번(`app/startup.rs`, 시작 프로그램 다음·Windows 설정보다 먼저): 서비스를 만들고 중단된 제거의 행을 확정한다(F-24.8).
/// `lock` = 도구 공용 잠금(R12-T2 — 시작 프로그램·예약 작업 서비스와 같은 것).
pub fn startup(home: &DataHome, lock: &ToolsLock) {
    let service = AppsService::with_lock(build_backend(home.mode()), Limits::default(), lock.clone());
    let now = pcdeck_core::now_ms();
    match Database::open(home, pcdeck_core::APP_VERSION, now) {
        Ok(db) => match service.recover_pending(db.conn(), now) {
            Ok(r) => app::log(&format!(
                "apps-tools ready mode={:?} recover ok={} not_applied={} left_pending={} batches_closed={}",
                home.mode(),
                r.ok,
                r.not_applied,
                r.left_pending,
                r.batches_closed
            )),
            Err(e) => app::log(&format!("apps-tools-recover-failed code={}", e.code.as_str())),
        },
        Err(e) => app::log(&format!("apps-tools-recover-db-open-failed {}", short(&e.to_string()))),
    }
    set_installed(Some(Installed { service: Arc::new(service), home: home.clone() }));
}

/// 서비스가 만들어졌는가(없으면 `tools.apps.*` 는 `LOCAL_REFUSED`).
pub fn available() -> bool {
    installed().is_some()
}

/// 서비스가 없을 때의 오류(문구 표 키 — 응답 `message` 가 응답 언어로 풀린다).
pub fn unavailable() -> CoreError {
    CoreError::text(ErrorCode::LocalRefused, "host.apps_unavailable")
}

/// 작업 스레드에서: 자기 DB 연결을 열어 시간 제한 처리에 넘긴다. 응답 언어 = 지금 언어.
pub fn run(command: AppsCommand) -> Result<Value, CoreError> {
    let Some(inst) = installed() else { return Err(unavailable()) };
    let now = pcdeck_core::now_ms();
    let db = match Database::open(&inst.home, pcdeck_core::APP_VERSION, now) {
        Ok(db) => db,
        Err(e) => {
            app::log(&format!("apps-tools db-open-failed {}", short(&e.to_string())));
            return Err(CoreError::new(ErrorCode::Internal));
        }
    };
    let name = command.name();
    let result = handle_limited(Arc::clone(&inst.service), db, command, now, i18n::current());
    // 로그에는 명령 이름과 결과 코드만(앱 이름·패밀리 이름·경로 없음 — M-7 ③)
    match &result {
        Ok(_) => app::log(&format!("apps-tools cmd={name} ok")),
        Err(e) => app::log(&format!("apps-tools cmd={name} error={}", e.code.as_str())),
    }
    result
}

fn short(s: &str) -> String {
    s.chars().take(60).filter(|c| !c.is_control()).collect()
}

/// 시험: 서비스 자리를 이 뒷단·데이터 폴더로 채운다(`None` 이면 비운다). 시험끼리는 [`test_lock`] 으로 줄 세운다.
#[cfg(test)]
pub(super) fn install_for_test(backend: Option<AppAppsBackend>, home: &DataHome) {
    set_installed(backend.map(|b| Installed { service: Arc::new(AppsService::new(b)), home: home.clone() }));
}

/// 시험: 지금 자리의 서비스가 쓰는 도구 공용 잠금(세 도구가 같은 잠금인지 — `tasks_job` 시험).
#[cfg(test)]
pub(super) fn installed_lock() -> Option<ToolsLock> {
    installed().map(|i| i.service.tools_lock().clone())
}

#[cfg(test)]
pub(super) fn test_lock() -> std::sync::MutexGuard<'static, ()> {
    static LOCK: Mutex<()> = Mutex::new(());
    LOCK.lock().unwrap_or_else(PoisonError::into_inner)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// 시험 모드의 뒷단은 어떤 빌드에서도 실제 뒷단이 아니다.
    #[test]
    fn test_mode_never_builds_the_real_backend() {
        assert!(!matches!(build_backend(RunMode::Test), AppAppsBackend::Real(_)), "시험 모드에 실제 뒷단이 만들어졌다");
        assert!(matches!(build_backend(RunMode::Production), AppAppsBackend::Real(_)));
    }

    /// 시험 기능이 없는 빌드의 시험 모드 = 모든 접근을 거부하는 뒷단(OS 호출 0).
    #[test]
    fn inert_backend_refuses_every_access() {
        let b = AppAppsBackend::Inert;
        assert_eq!(b.packages(), Err(BackendError::Os(INERT_OS_ERROR)));
        assert_eq!(b.running_package_full_names(), Err(BackendError::Os(INERT_OS_ERROR)));
        assert_eq!(b.remove_package("Vendor.App_1.0.0.0_x64__8wekyb3d8bbwe"), RemoveOutcome::Failed(INERT_OS_ERROR));
        assert_eq!(b.launch_uri("ms-windows-store://pdp/?PFN=Vendor.App_8wekyb3d8bbwe"), Err(BackendError::Os(INERT_OS_ERROR)));
        assert_eq!((b.drive_kind("C:\\"), b.folder_size(r"C:\x"), b.user_terms()), (DriveKind::Unknown, None, Vec::new()));
    }

    #[test]
    fn missing_service_is_a_local_refusal_not_a_panic() {
        let _g = test_lock();
        set_installed(None);
        assert!(!available());
        assert_eq!(run(AppsCommand::List).unwrap_err().code, ErrorCode::LocalRefused);
    }
}
