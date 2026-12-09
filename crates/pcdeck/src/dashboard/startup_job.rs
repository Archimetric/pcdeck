//! 대시보드 "도구 → 시작 프로그램"(R12-T1b — `tools.startup.*`, 코어 `ipc/tools/startup.rs`·`tools/startup/**`, 03 §5.10 "도구" 행)이 닿는 곳.
//!
//! ## 손잡이
//! 앱이 쥐는 시작 프로그램 서비스는 여기 하나다([`startup`] — `app/startup.rs` 가 앱 상태를 만든 직후, Windows 설정보다 **먼저** 부른다).
//! 서비스 하나(목록 식별자·미리보기 토큰 자리·변경 잠금)를 `Arc` 로 들고, 작업마다 자기 DB 연결을 연다(R9 `winset_job.rs` 와 같은 방식).
//! 이 묶음은 **대시보드 다리에만** 있다(F-00.18 — 막대·패널 해석기는 `tools.*` 를 `LOCAL_REFUSED` 로 거부, 코어 `ipc::tools::gate`).
//!
//! ## 길
//! 모든 `tools.startup.*` 는 대시보드 작업 스레드(`jobs.rs`) → [`run`] → 코어 `handle_limited`(일은 새 스레드, 응답은 목록 10초·동작 30초까지 —
//! 넘으면 `TOOLS_TIMEOUT`, 일은 끝까지 돌아 기록을 확정한다, 불변식 8 · M-10). 화면 스레드에서 레지스트리·파일·DB 를 만지지 않는다.
//!
//! ## 시작 순서
//! ① 서비스를 만든다 ② 화면 명령을 받기 전에 `recover_pending` 을 한 번(F-24.8 — 중단된 시작 프로그램 변경을 실제 값으로 확정) ③ 그 다음
//! Windows 설정 엔진의 재확정(`winset_job::startup`). 두 재확정은 서로의 행을 보지 않으므로(코어 `winset::store::WINSET_ROWS`) 순서가 결과를
//! 바꾸지 않지만 시작 프로그램을 먼저 둔다(CTO 결정 2).
//!
//! ## 시험 모드 (RG5 — 시험이 개발자 계정의 실제 시작 항목을 바꾸지 않는다)
//! 시험 모드(`--test-mode` + `PCDECK_HOME`)는 **실제 뒷단을 만들지 않는다.** 시험 기능 `test-winset` 빌드는 메모리 가짜 뒷단을, 기능이 없는
//! 빌드는 아무것도 읽지도 쓰지도 않는 뒷단([`AppStartupBackend::Inert`])을 쓴다. 운영 결과물에는 가짜 뒷단이 컴파일되지 않는다(`cfg`).
//! 가짜 뒷단에는 캡처용 가짜 항목 여섯 개가 심겨 있다(R13 T-P — `startup_demo.rs`, 같은 `cfg`).

use crate::app;
use pcdeck_core::db::Database;
use pcdeck_core::error::{CoreError, ErrorCode};
use pcdeck_core::home::{DataHome, RunMode};
use pcdeck_core::i18n;
use pcdeck_core::ipc::tools::startup::{StartupCommand, handle_limited_with_memory};
use pcdeck_core::json::Value;
use pcdeck_core::model::ProcessSnapshot;
use pcdeck_core::tools::lock::ToolsLock;
use pcdeck_core::tools::startup::backend::{BackendError, Shortcut, StartupBackend};
use pcdeck_core::tools::startup::{Limits, StartupService};
use pcdeck_core::tools::startup::backend_win::WinStartupBackend;
use pcdeck_core::tools::startup::model::{ApprovedSlot, DriveKind, Location, RawValue, UserSlot};
use std::sync::{Arc, Mutex, PoisonError};

/// 앱이 쓰는 시작 프로그램 뒷단 — 실행 모드가 정한다.
pub enum AppStartupBackend {
    /// 운영: 현재 사용자의 실제 뒷단(쓰기는 HKCU `StartupApproved` 두 자리뿐 — 코어 `backend.rs`).
    Real(WinStartupBackend),
    /// 시험 모드(시험 기능 없음): 아무것도 읽지도 쓰지도 않는다(OS 호출 0).
    #[cfg_attr(feature = "test-winset", allow(dead_code))]
    Inert,
    /// 시험 모드(시험 기능 빌드): 메모리 가짜 뒷단.
    #[cfg(any(test, feature = "test-winset"))]
    Fake(pcdeck_core::tools::startup::backend_fake::FakeStartupBackend),
}

/// `Inert` 가 읽기·쓰기에 돌려주는 오류 번호(ERROR_ACCESS_DENIED 와 같은 값 — 실제 OS 를 부르지 않았다는 표시일 뿐이다).
const INERT_OS_ERROR: u32 = 5;

/// 세 갈래에 같은 호출을 넘긴다(`Inert` 는 `$inert`).
macro_rules! route {
    ($self:ident, $b:ident => $call:expr, $inert:expr) => {
        match $self {
            AppStartupBackend::Real($b) => $call,
            AppStartupBackend::Inert => $inert,
            #[cfg(any(test, feature = "test-winset"))]
            AppStartupBackend::Fake($b) => $call,
        }
    };
}

impl StartupBackend for AppStartupBackend {
    fn run_values(&self, location: Location) -> Result<Vec<(String, RawValue)>, BackendError> {
        route!(self, b => b.run_values(location), Err(BackendError::Os(INERT_OS_ERROR)))
    }

    fn approved_values(&self, slot: ApprovedSlot) -> Result<Vec<(String, RawValue)>, BackendError> {
        route!(self, b => b.approved_values(slot), Err(BackendError::Os(INERT_OS_ERROR)))
    }

    fn write_approved(&self, slot: UserSlot, name: &str, data: &[u8]) -> Result<(), BackendError> {
        route!(self, b => b.write_approved(slot, name, data), Err(BackendError::Os(INERT_OS_ERROR)))
    }

    fn folder_path(&self, location: Location) -> Option<String> {
        route!(self, b => b.folder_path(location), None)
    }

    fn folder_files(&self, folder: &str) -> Result<Vec<String>, BackendError> {
        route!(self, b => b.folder_files(folder), Err(BackendError::Os(INERT_OS_ERROR)))
    }

    fn read_shortcut(&self, path: &str) -> Result<Shortcut, BackendError> {
        route!(self, b => b.read_shortcut(path), Err(BackendError::Os(INERT_OS_ERROR)))
    }

    fn expand(&self, text: &str) -> Option<String> {
        route!(self, b => b.expand(text), None)
    }

    fn drive_kind(&self, root: &str) -> DriveKind {
        route!(self, b => b.drive_kind(root), DriveKind::Unknown)
    }

    fn is_file(&self, path: &str) -> bool {
        route!(self, b => b.is_file(path), false)
    }

    fn company_name(&self, path: &str) -> Option<String> {
        route!(self, b => b.company_name(path), None)
    }

    fn search_dirs(&self) -> Vec<String> {
        route!(self, b => b.search_dirs(), Vec::new())
    }

    fn open_folder_select(&self, path: &str) -> Result<(), BackendError> {
        route!(self, b => b.open_folder_select(path), Err(BackendError::Os(INERT_OS_ERROR)))
    }

    fn user_terms(&self) -> Vec<String> {
        route!(self, b => b.user_terms(), Vec::new())
    }

    fn self_exe(&self) -> Option<String> {
        route!(self, b => b.self_exe(), None)
    }

    fn long_path(&self, path: &str) -> Option<String> {
        route!(self, b => b.long_path(path), None)
    }

    // [R13 T-C] 메모리 칸의 경로 대조 — `Inert` 는 OS 를 부르지 않고 빈 목록(메모리 칸은 모두 "—")
    fn running_image_paths(&self, file_name: &str) -> Vec<String> {
        route!(self, b => b.running_image_paths(file_name), Vec::new())
    }
}

struct Installed {
    service: Arc<StartupService<AppStartupBackend>>,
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

/// 시험 모드의 뒷단 — 위 머리말. 가짜 뒷단은 시험 기능 빌드에만 있다.
#[cfg(any(test, feature = "test-winset"))]
fn test_mode_backend() -> AppStartupBackend {
    let fake = pcdeck_core::tools::startup::backend_fake::FakeStartupBackend::new();
    // R13 T-P: 캡처용 가짜 항목(돌고 있는 것·안 도는 것 섞어서 — 메모리 칸이 "N GB"·"—" 둘 다 보이게). 메모리 안 가짜에만 심는다
    super::startup_demo::seed(&fake);
    AppStartupBackend::Fake(fake)
}

#[cfg(not(any(test, feature = "test-winset")))]
fn test_mode_backend() -> AppStartupBackend {
    AppStartupBackend::Inert
}

/// 실행 모드에 맞는 뒷단. **시험 모드에서는 어떤 경우에도 `Real` 이 아니다.**
fn build_backend(mode: RunMode) -> AppStartupBackend {
    match mode {
        RunMode::Production => AppStartupBackend::Real(WinStartupBackend),
        RunMode::Test => test_mode_backend(),
    }
}

/// 시작 때 한 번(`app/startup.rs`, 앱 상태를 만든 직후·Windows 설정보다 먼저): 서비스를 만들고 중단된 시작 프로그램 변경을 확정한다(F-24.8).
/// `lock` = 도구 공용 잠금(R12-T2 — 기본 앱·예약 작업 서비스와 같은 것).
pub fn startup(home: &DataHome, lock: &ToolsLock) {
    let service = StartupService::with_lock(build_backend(home.mode()), Limits::default(), lock.clone());
    let now = pcdeck_core::now_ms();
    match Database::open(home, pcdeck_core::APP_VERSION, now) {
        Ok(db) => match service.recover_pending(db.conn(), now) {
            Ok(r) => app::log(&format!(
                "startup-tools ready mode={:?} recover ok={} not_applied={} batches_closed={}",
                home.mode(),
                r.ok,
                r.not_applied,
                r.batches_closed
            )),
            Err(e) => app::log(&format!("startup-tools-recover-failed code={}", e.code.as_str())),
        },
        Err(e) => app::log(&format!("startup-tools-recover-db-open-failed {}", short(&e.to_string()))),
    }
    set_installed(Some(Installed { service: Arc::new(service), home: home.clone() }));
}

/// 서비스가 만들어졌는가(없으면 `tools.startup.*` 는 `LOCAL_REFUSED`).
pub fn available() -> bool {
    installed().is_some()
}

/// 서비스가 없을 때의 오류(문구 표 키 — 응답 `message` 가 응답 언어로 풀린다).
pub fn unavailable() -> CoreError {
    CoreError::text(ErrorCode::LocalRefused, "host.startup_unavailable")
}

/// 작업 스레드에서: 자기 DB 연결을 열어 시간 제한 처리에 넘긴다(연결은 일 스레드로 옮겨 간다). 응답 언어 = 지금 언어.
/// `procs` = 목록의 메모리 칸 원본(다리가 화면 스레드에서 뜬 메모리 표시와 같은 표본 — R13 T-C D-12), 없으면 칸은 모두 `null`.
pub fn run(command: StartupCommand, procs: Option<ProcessSnapshot>) -> Result<Value, CoreError> {
    let Some(inst) = installed() else { return Err(unavailable()) };
    let now = pcdeck_core::now_ms();
    let db = match Database::open(&inst.home, pcdeck_core::APP_VERSION, now) {
        Ok(db) => db,
        Err(e) => {
            app::log(&format!("startup-tools db-open-failed {}", short(&e.to_string())));
            return Err(CoreError::new(ErrorCode::Internal));
        }
    };
    let name = command.name();
    let result = handle_limited_with_memory(Arc::clone(&inst.service), db, command, now, i18n::current(), procs);
    // 로그에는 명령 이름과 결과 코드만(항목 이름·명령줄·경로 없음 — M-7 ③)
    match &result {
        Ok(_) => app::log(&format!("startup-tools cmd={name} ok")),
        Err(e) => app::log(&format!("startup-tools cmd={name} error={}", e.code.as_str())),
    }
    result
}

/// 오류 글자는 기록에 한 줄·짧게(제어 문자 없이).
fn short(s: &str) -> String {
    s.chars().take(60).filter(|c| !c.is_control()).collect()
}

/// 시험: 서비스 자리를 이 뒷단·데이터 폴더로 채운다(`None` 이면 비운다). 시험끼리는 [`test_lock`] 으로 줄 세운다.
#[cfg(test)]
pub(super) fn install_for_test(backend: Option<AppStartupBackend>, home: &DataHome) {
    set_installed(backend.map(|b| Installed { service: Arc::new(StartupService::new(b)), home: home.clone() }));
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
        assert!(!matches!(build_backend(RunMode::Test), AppStartupBackend::Real(_)), "시험 모드에 실제 뒷단이 만들어졌다");
        assert!(matches!(build_backend(RunMode::Production), AppStartupBackend::Real(_)));
    }

    /// 시험 기능이 없는 빌드의 시험 모드 = 읽기·쓰기 모두 거부하는 뒷단(OS 호출 0).
    #[test]
    fn inert_backend_refuses_every_access() {
        let b = AppStartupBackend::Inert;
        assert_eq!(b.run_values(Location::HkcuRun), Err(BackendError::Os(INERT_OS_ERROR)));
        assert_eq!(b.approved_values(ApprovedSlot::HkcuRun), Err(BackendError::Os(INERT_OS_ERROR)));
        assert_eq!(b.write_approved(UserSlot::Run, "x", &[2, 0, 0, 0]), Err(BackendError::Os(INERT_OS_ERROR)));
        assert_eq!(b.open_folder_select(r"C:\x.exe"), Err(BackendError::Os(INERT_OS_ERROR)));
        assert_eq!((b.folder_path(Location::UserFolder), b.self_exe(), b.drive_kind("C:\\")), (None, None, DriveKind::Unknown));
    }

    #[test]
    fn missing_service_is_a_local_refusal_not_a_panic() {
        let _g = test_lock();
        set_installed(None);
        assert!(!available());
        assert_eq!(run(StartupCommand::List, None).unwrap_err().code, ErrorCode::LocalRefused);
    }
}
