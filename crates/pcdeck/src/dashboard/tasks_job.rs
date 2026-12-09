//! 대시보드 "도구 → 예약 작업"(R12-T2 — `tools.tasks.*`, 코어 `ipc/tools/tasks.rs`·`tools/tasks/**`, 03 §5.10 "도구" 행)이 닿는 곳.
//! `apps_job.rs`(R12-T3)·`startup_job.rs`(R12-T1b)와 같은 모양이다.
//!
//! ## 손잡이
//! 앱이 쥐는 예약 작업 서비스는 여기 하나다([`startup`] — `app/startup.rs` 가 시작 프로그램·기본 앱 다음, Windows 설정보다 먼저 부른다). 서비스
//! 하나(목록 식별자·미리보기 토큰·되돌리기 미리보기 자리)를 `Arc` 로 들고, 작업마다 자기 DB 연결을 연다. 변경 잠금은 **도구 공용**
//! (`app/startup.rs` 가 만든 `ToolsLock` 하나를 세 도구가 나눠 쓴다 — 한 도구가 바꾸는 동안 다른 도구의 변경은 `BUSY`). 이 묶음은 **대시보드
//! 다리에만** 있다(F-00.18 — 막대·패널 해석기는 `tools.*` 를 `LOCAL_REFUSED` 로 거부, 코어 `ipc::tools::gate`).
//!
//! ## 길
//! 모든 `tools.tasks.*` 는 대시보드 작업 스레드(`jobs.rs`) → [`run`] → 코어 `handle_limited`(일은 새 스레드, 그 스레드는 COM 호출을 코어의
//! 전용 MTA 작업 스레드로 보낸다 — 화면·막대 스레드에서 COM 0, 응답은 목록 10초·동작 30초까지, 불변식 8 · M-10).
//!
//! ## 시작 순서
//! ① 서비스를 만든다 ② 화면 명령을 받기 전에 `recover_pending` 을 한 번(F-24.8 — 중단된 동작의 행을 실제 작업 상태로 확정). 시작 때 하는 일은
//! 작업 열거(읽기) + DB 기록뿐이다. 확정할 `pending` 행이 없으면 열거도 하지 않는다(COM 스레드도 뜨지 않는다).
//!
//! ## 시험 모드 (RG5 — 시험이 개발자 계정의 예약 작업을 만들거나 끄거나 지우지 않는다)
//! 시험 모드(`--test-mode` + `PCDECK_HOME`)는 **실제 뒷단을 만들지 않는다.** 시험 기능 `test-winset` 빌드는 메모리 가짜 뒷단을, 기능이 없는
//! 빌드는 아무것도 읽지도 바꾸지도 않는 뒷단([`AppTasksBackend::Inert`])을 쓴다. 운영 결과물에는 가짜 뒷단이 컴파일되지 않는다(`cfg`).

use crate::app;
use pcdeck_core::db::Database;
use pcdeck_core::error::{CoreError, ErrorCode};
use pcdeck_core::home::{DataHome, RunMode};
use pcdeck_core::i18n;
use pcdeck_core::ipc::tools::tasks::{TasksCommand, handle_limited};
use pcdeck_core::json::Value;
use pcdeck_core::tools::lock::ToolsLock;
use pcdeck_core::tools::startup::Limits;
use pcdeck_core::tools::tasks::TasksService;
use pcdeck_core::tools::tasks::backend::{BackendError, Enumerated, RegisterOutcome, StopOutcome, TasksBackend};
use pcdeck_core::tools::tasks::backend_win::WinTasksBackend;
use pcdeck_core::tools::tasks::model::{RawTask, TaskDef};
use std::sync::{Arc, Mutex, PoisonError};

/// 앱이 쓰는 예약 작업 뒷단 — 실행 모드가 정한다.
pub enum AppTasksBackend {
    /// 운영: 지금 사용자의 실제 뒷단(작업 스케줄러 COM — 코어 `backend_win.rs`).
    Real(WinTasksBackend),
    /// 시험 모드(시험 기능 없음): 아무것도 읽지도 바꾸지도 않는다(OS 호출 0).
    #[cfg_attr(feature = "test-winset", allow(dead_code))]
    Inert,
    /// 시험 모드(시험 기능 빌드): 메모리 가짜 뒷단.
    #[cfg(any(test, feature = "test-winset"))]
    Fake(pcdeck_core::tools::tasks::backend_fake::FakeTasksBackend),
}

/// `Inert` 가 돌려주는 오류 번호(ERROR_ACCESS_DENIED 와 같은 값 — 실제 OS 를 부르지 않았다는 표시일 뿐이다).
const INERT_OS_ERROR: u32 = 5;

macro_rules! route {
    ($self:ident, $b:ident => $call:expr, $inert:expr) => {
        match $self {
            AppTasksBackend::Real($b) => $call,
            AppTasksBackend::Inert => $inert,
            #[cfg(any(test, feature = "test-winset"))]
            AppTasksBackend::Fake($b) => $call,
        }
    };
}

impl TasksBackend for AppTasksBackend {
    fn enumerate(&self) -> Result<Enumerated, BackendError> {
        route!(self, b => b.enumerate(), Err(BackendError::Os(INERT_OS_ERROR)))
    }

    fn task(&self, path: &str) -> Result<Option<RawTask>, BackendError> {
        route!(self, b => b.task(path), Err(BackendError::Os(INERT_OS_ERROR)))
    }

    fn run(&self, path: &str) -> Result<(), BackendError> {
        route!(self, b => b.run(path), Err(BackendError::Os(INERT_OS_ERROR)))
    }

    fn stop(&self, path: &str) -> Result<StopOutcome, BackendError> {
        route!(self, b => b.stop(path), Err(BackendError::Os(INERT_OS_ERROR)))
    }

    fn set_enabled(&self, path: &str, enabled: bool) -> Result<(), BackendError> {
        route!(self, b => b.set_enabled(path, enabled), Err(BackendError::Os(INERT_OS_ERROR)))
    }

    fn xml(&self, path: &str) -> Result<String, BackendError> {
        route!(self, b => b.xml(path), Err(BackendError::Os(INERT_OS_ERROR)))
    }

    fn validate_only(&self, path: &str, xml: &str, logon: i32) -> Result<(), BackendError> {
        route!(self, b => b.validate_only(path, xml, logon), Err(BackendError::Os(INERT_OS_ERROR)))
    }

    fn delete(&self, path: &str) -> Result<(), BackendError> {
        route!(self, b => b.delete(path), Err(BackendError::Os(INERT_OS_ERROR)))
    }

    fn parse_definition(&self, xml: &str) -> Result<TaskDef, BackendError> {
        route!(self, b => b.parse_definition(xml), Err(BackendError::Os(INERT_OS_ERROR)))
    }

    fn register_checked(&self, path: &str, xml: &str, logon: i32, expected: &TaskDef) -> Result<RegisterOutcome, BackendError> {
        route!(self, b => b.register_checked(path, xml, logon, expected), Err(BackendError::Os(INERT_OS_ERROR)))
    }

    fn sid_matches_me(&self, sid: &str) -> Option<bool> {
        route!(self, b => b.sid_matches_me(sid), None)
    }

    fn my_names(&self) -> Vec<String> {
        route!(self, b => b.my_names(), Vec::new())
    }

    fn expand(&self, text: &str) -> Option<String> {
        route!(self, b => b.expand(text), None)
    }

    fn self_exe(&self) -> Option<String> {
        route!(self, b => b.self_exe(), None)
    }

    fn user_terms(&self) -> Vec<String> {
        route!(self, b => b.user_terms(), Vec::new())
    }

    fn long_path(&self, path: &str) -> Option<String> {
        route!(self, b => b.long_path(path), None)
    }
}

struct Installed {
    service: Arc<TasksService<AppTasksBackend>>,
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
fn test_mode_backend() -> AppTasksBackend {
    AppTasksBackend::Fake(pcdeck_core::tools::tasks::backend_fake::FakeTasksBackend::new())
}

#[cfg(not(any(test, feature = "test-winset")))]
fn test_mode_backend() -> AppTasksBackend {
    AppTasksBackend::Inert
}

/// 실행 모드에 맞는 뒷단. **시험 모드에서는 어떤 경우에도 `Real` 이 아니다.**
fn build_backend(mode: RunMode) -> AppTasksBackend {
    match mode {
        RunMode::Production => AppTasksBackend::Real(WinTasksBackend::new()),
        RunMode::Test => test_mode_backend(),
    }
}

/// 시작 때 한 번(`app/startup.rs`, 기본 앱 다음·Windows 설정보다 먼저): 서비스를 만들고 중단된 동작의 행을 확정한다(F-24.8).
/// `lock` = 도구 공용 잠금(시작 프로그램·기본 앱 서비스와 같은 것).
pub fn startup(home: &DataHome, lock: &ToolsLock) {
    let service = TasksService::with_lock(build_backend(home.mode()), home.tasks_vault_dir(), Limits::default(), lock.clone());
    let now = pcdeck_core::now_ms();
    match Database::open(home, pcdeck_core::APP_VERSION, now) {
        Ok(db) => match service.recover_pending(db.conn(), now) {
            Ok(r) => app::log(&format!(
                "tasks-tools ready mode={:?} recover ok={} not_applied={} left_pending={} batches_closed={}",
                home.mode(),
                r.ok,
                r.not_applied,
                r.left_pending,
                r.batches_closed
            )),
            Err(e) => app::log(&format!("tasks-tools-recover-failed code={}", e.code.as_str())),
        },
        Err(e) => app::log(&format!("tasks-tools-recover-db-open-failed {}", short(&e.to_string()))),
    }
    set_installed(Some(Installed { service: Arc::new(service), home: home.clone() }));
}

/// 서비스가 만들어졌는가(없으면 `tools.tasks.*` 는 `LOCAL_REFUSED`).
pub fn available() -> bool {
    installed().is_some()
}

/// 서비스가 없을 때의 오류(문구 표 키 — 응답 `message` 가 응답 언어로 풀린다).
pub fn unavailable() -> CoreError {
    CoreError::text(ErrorCode::LocalRefused, "host.tasks_unavailable")
}

/// 작업 스레드에서: 자기 DB 연결을 열어 시간 제한 처리에 넘긴다. 응답 언어 = 지금 언어.
pub fn run(command: TasksCommand) -> Result<Value, CoreError> {
    let Some(inst) = installed() else { return Err(unavailable()) };
    let now = pcdeck_core::now_ms();
    let db = match Database::open(&inst.home, pcdeck_core::APP_VERSION, now) {
        Ok(db) => db,
        Err(e) => {
            app::log(&format!("tasks-tools db-open-failed {}", short(&e.to_string())));
            return Err(CoreError::new(ErrorCode::Internal));
        }
    };
    let name = command.name();
    let result = handle_limited(Arc::clone(&inst.service), db, command, now, i18n::current());
    // 로그에는 명령 이름과 결과 코드만(작업 이름·경로·명령줄 없음 — M-7 ③)
    match &result {
        Ok(_) => app::log(&format!("tasks-tools cmd={name} ok")),
        Err(e) => app::log(&format!("tasks-tools cmd={name} error={}", e.code.as_str())),
    }
    result
}

fn short(s: &str) -> String {
    s.chars().take(60).filter(|c| !c.is_control()).collect()
}

/// 시험: 서비스 자리를 이 뒷단·데이터 폴더로 채운다(`None` 이면 비운다). 시험끼리는 [`test_lock`] 으로 줄 세운다.
#[cfg(test)]
pub(super) fn install_for_test(backend: Option<AppTasksBackend>, home: &DataHome) {
    set_installed(backend.map(|b| Installed { service: Arc::new(TasksService::new(b, home.tasks_vault_dir())), home: home.clone() }));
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
        assert!(!matches!(build_backend(RunMode::Test), AppTasksBackend::Real(_)), "시험 모드에 실제 뒷단이 만들어졌다");
        assert!(matches!(build_backend(RunMode::Production), AppTasksBackend::Real(_)));
    }

    /// 시험 기능이 없는 빌드의 시험 모드 = 모든 접근을 거부하는 뒷단(OS 호출 0).
    #[test]
    fn inert_backend_refuses_every_access() {
        let b = AppTasksBackend::Inert;
        let e = BackendError::Os(INERT_OS_ERROR);
        assert_eq!(b.enumerate().err(), Some(e));
        assert_eq!(b.task(r"\x").err(), Some(e));
        assert_eq!(b.run(r"\x").err(), Some(e));
        assert_eq!(b.stop(r"\x").err(), Some(e));
        assert_eq!(b.set_enabled(r"\x", false).err(), Some(e));
        assert_eq!(b.xml(r"\x").err(), Some(e));
        assert_eq!(b.validate_only(r"\x", "<x/>", 3).err(), Some(e));
        assert_eq!(b.delete(r"\x").err(), Some(e));
        assert_eq!(b.parse_definition("<x/>").err(), Some(e));
        assert_eq!(b.register_checked(r"\x", "<x/>", 3, &TaskDef::default()).err(), Some(e));
        assert_eq!((b.sid_matches_me("S-1-5-18"), b.my_names(), b.expand("%x%"), b.self_exe(), b.user_terms()), (None, Vec::new(), None, None, Vec::new()));
        assert_eq!(b.long_path(r"C:\PROGRA~1\x.exe"), None);
    }

    #[test]
    fn missing_service_is_a_local_refusal_not_a_panic() {
        let _g = test_lock();
        set_installed(None);
        assert!(!available());
        assert_eq!(run(TasksCommand::List).unwrap_err().code, ErrorCode::LocalRefused);
    }

    /// 앱 연결(R12-T2): 시작 때 세 도구 서비스가 같은 도구 공용 잠금을 받는다(시험 모드 — 가짜 뒷단).
    #[test]
    fn the_three_tool_services_share_one_lock() {
        // 잠금 순서 = 시작 프로그램 → 앱 → 예약 작업(bridge/tools_tests.rs 와 같게). 순서가 엇갈리면 병렬 시험이 서로 기다리며 멈춘다(R-042 시험 중 발견)
        let _g2 = super::super::startup_job::test_lock();
        let _g3 = super::super::apps_job::test_lock();
        let _g = test_lock();
        let root = crate::test_dir::fresh_path("pcdeck-bin-unit-tasks", "shared-lock");
        crate::test_dir::own(&root);
        std::fs::create_dir_all(&root).unwrap();
        let home = DataHome::resolve(
            RunMode::Test,
            &pcdeck_core::home::MapEnv::default().with(pcdeck_core::home::ENV_HOME, root.as_os_str()),
            pcdeck_core::home::ProtectedRoots { production: std::env::temp_dir().join("pcdeck-bin-unit-fake-prod"), others: Vec::new(), broad: Vec::new() },
        )
        .unwrap();
        let lock = ToolsLock::new();
        super::super::startup_job::startup(&home, &lock);
        super::super::apps_job::startup(&home, &lock);
        startup(&home, &lock);
        let mine = installed().map(|i| i.service.tools_lock().clone()).unwrap();
        assert!(mine.same_as(&lock));
        assert!(super::super::startup_job::installed_lock().unwrap().same_as(&lock));
        assert!(super::super::apps_job::installed_lock().unwrap().same_as(&lock));
        set_installed(None);
        super::super::startup_job::install_for_test(None, &home);
        super::super::apps_job::install_for_test(None, &home);
    }
}
