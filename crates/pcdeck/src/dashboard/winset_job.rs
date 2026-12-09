//! 대시보드 "Windows 설정"(R9-T4 — `winset.*`·`i18n.table`, 코어 `ipc/winset.rs`, 03 §5.10 "Windows 설정"·"언어" 행)이 닿는 곳.
//!
//! ## 손잡이
//! 앱이 쥐는 Windows 설정 서비스는 여기 하나다([`startup`] — `app/startup.rs` 가 앱 상태를 만든 직후 부른다). 엔진 하나 + 미리보기 토큰 자리 하나
//! (코어 `WinsetService`)이고, 위험 확인 토큰·`BUSY` 잠금은 엔진 안에 있다. 이 묶음은 **대시보드 다리에만** 있다(F-00.18 — 패널·기기 간
//! 처리기·작업 모드·예약 경로에는 대응 경로가 없고 요청자를 나타내는 인자도 없다. 엔진은 늘 `actor='user'`).
//!
//! ## 길
//! | 명령 | 어디서 |
//! |---|---|
//! | `i18n.table` | 화면 스레드에서 바로(메모리 표만 읽는다 — DB·엔진 없음. 엔진이 없어도 표는 준다) |
//! | 그 밖의 `winset.*` | 대시보드 작업 스레드(`jobs.rs`, 동시 4개) — 레지스트리 읽기·쓰기와 DB 쓰기가 있어 화면 스레드에서 돌리지 않는다. 자기 DB 연결(`Database::open`)을 연다. 적용·되돌리기가 겹치면 엔진이 `BUSY` 로 거부한다(F-24.16) |
//!
//! ## 시작 순서 (SPEC-R9 T4, 코어 보고의 연결 5가지)
//! ① 다리가 기존 묶음 해석 전에 `WinsetRequest::from_parts` 로 가른다(`bridge.rs`) ② 여기서 엔진을 만든다 ③ 엔진을 만든 직후·화면 명령을 받기 전에
//! `recover_pending` 을 한 번(F-24.8 — 중단된 묶음을 실제 값으로 확정) ④ 시작 때와 `config.set ui_language` 뒤에 `i18n::setting::refresh_current`
//! (`host.rs`) ⑤ 처리기에 지금 언어(`i18n::current()`)를 넘긴다.
//!
//! ## 시험 모드 (RG5 확장 — 시험이 이 PC 의 실제 Windows 설정을 건드리지 않는다)
//! 시험 모드(`--test-mode` + `PCDECK_HOME`)는 **실제 레지스트리 뒷단을 만들지 않는다.** 시험 기능 `test-winset` 빌드는 메모리 레지스트리(가짜 뒷단)와
//! 내장 카탈로그를, 기능이 없는 빌드는 아무것도 읽지도 쓰지도 않는 뒷단([`AppBackend::Inert`])과 빈 카탈로그를 쓴다. 운영 결과물에는 가짜 뒷단이
//! 컴파일되지 않는다(`cfg`).

use crate::app;
use pcdeck_core::db::Database;
use pcdeck_core::error::{CoreError, ErrorCode};
use pcdeck_core::home::{DataHome, RunMode};
use pcdeck_core::i18n;
use pcdeck_core::ipc::winset::service::WinsetService;
use pcdeck_core::ipc::winset::WinsetCommand;
use pcdeck_core::json::Value;
use pcdeck_core::winset::backend::{Arch, Backend, BackendError, Edition, RegLocation, RegValue, SystemInfo};
use pcdeck_core::winset::backend_win::WinBackend;
use pcdeck_core::winset::catalog::check::Issue;
use pcdeck_core::winset::catalog::UserOp;
use pcdeck_core::winset::Engine;
use std::sync::{Arc, Mutex, PoisonError};

/// 앱이 쓰는 뒷단 — 실행 모드가 정한다.
pub enum AppBackend {
    /// 운영: 현재 사용자 레지스트리(HKCU) 실제 뒷단.
    Real(WinBackend),
    /// 시험 모드(시험 기능 없음): 아무것도 읽지도 쓰지도 않는다. 빈 카탈로그와 함께 쓰므로 어떤 키도 `INVALID_REQUEST` 다.
    /// (시험 기능 빌드는 가짜 뒷단을 쓰므로 만들어지지 않는다 — 단위 시험은 두 갈래 모두 본다)
    #[cfg_attr(feature = "test-winset", allow(dead_code))]
    Inert,
    /// 시험 모드(시험 기능 빌드): 메모리 안 레지스트리.
    #[cfg(any(test, feature = "test-winset"))]
    Fake(pcdeck_core::winset::backend_fake::FakeBackend),
}

/// `Inert` 가 읽기·쓰기에 돌려주는 오류 번호(ERROR_ACCESS_DENIED 와 같은 값 — 실제 OS 를 부르지 않았다는 표시일 뿐이다).
const INERT_OS_ERROR: u32 = 5;

impl Backend for AppBackend {
    fn reg_read(&self, loc: &RegLocation) -> Result<Option<RegValue>, BackendError> {
        match self {
            AppBackend::Real(b) => b.reg_read(loc),
            AppBackend::Inert => Err(BackendError::Os(INERT_OS_ERROR)),
            #[cfg(any(test, feature = "test-winset"))]
            AppBackend::Fake(b) => b.reg_read(loc),
        }
    }

    fn reg_set(&self, loc: &RegLocation, value: &RegValue) -> Result<(), BackendError> {
        match self {
            AppBackend::Real(b) => b.reg_set(loc, value),
            AppBackend::Inert => Err(BackendError::Os(INERT_OS_ERROR)),
            #[cfg(any(test, feature = "test-winset"))]
            AppBackend::Fake(b) => b.reg_set(loc, value),
        }
    }

    fn reg_delete(&self, loc: &RegLocation) -> Result<(), BackendError> {
        match self {
            AppBackend::Real(b) => b.reg_delete(loc),
            AppBackend::Inert => Err(BackendError::Os(INERT_OS_ERROR)),
            #[cfg(any(test, feature = "test-winset"))]
            AppBackend::Fake(b) => b.reg_delete(loc),
        }
    }

    fn system_info(&self) -> SystemInfo {
        match self {
            AppBackend::Real(b) => b.system_info(),
            AppBackend::Inert => SystemInfo { os_build: 0, edition: Edition::Unknown, laptop: None, memory_bytes: None, gpu_vendor: None, arch: Arch::Other },
            #[cfg(any(test, feature = "test-winset"))]
            AppBackend::Fake(b) => b.system_info(),
        }
    }

    // [R9-T5] user_api·설정 변경 방송 전달 — 빠지면 운영 앱에서 user_api 항목이 `읽지 못함`, 방송이 늘 실패로 남는다.
    fn user_get(&self, op: UserOp) -> Result<u32, BackendError> {
        match self {
            AppBackend::Real(b) => b.user_get(op),
            AppBackend::Inert => Err(BackendError::Os(INERT_OS_ERROR)),
            #[cfg(any(test, feature = "test-winset"))]
            AppBackend::Fake(b) => b.user_get(op),
        }
    }

    fn user_set(&self, op: UserOp, value: u32) -> Result<(), BackendError> {
        match self {
            AppBackend::Real(b) => b.user_set(op, value),
            AppBackend::Inert => Err(BackendError::Os(INERT_OS_ERROR)),
            #[cfg(any(test, feature = "test-winset"))]
            AppBackend::Fake(b) => b.user_set(op, value),
        }
    }

    fn broadcast_setting_change(&self) -> Result<(), BackendError> {
        match self {
            AppBackend::Real(b) => b.broadcast_setting_change(),
            AppBackend::Inert => Err(BackendError::Os(INERT_OS_ERROR)),
            #[cfg(any(test, feature = "test-winset"))]
            AppBackend::Fake(b) => b.broadcast_setting_change(),
        }
    }
}

struct Installed {
    service: WinsetService<AppBackend>,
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

/// 시험 모드의 엔진 — 위 머리말. 가짜 뒷단은 시험 기능 빌드에만 있다.
#[cfg(any(test, feature = "test-winset"))]
fn test_mode_engine() -> Result<Engine<AppBackend>, Vec<Issue>> {
    Engine::new(AppBackend::Fake(pcdeck_core::winset::backend_fake::FakeBackend::new()))
}

#[cfg(not(any(test, feature = "test-winset")))]
fn test_mode_engine() -> Result<Engine<AppBackend>, Vec<Issue>> {
    inert_engine()
}

/// 아무것도 읽지 않는 뒷단 + 빈 카탈로그(시험 기능이 없는 빌드의 시험 모드).
#[cfg_attr(feature = "test-winset", allow(dead_code))]
fn inert_engine() -> Result<Engine<AppBackend>, Vec<Issue>> {
    Engine::with_catalog(AppBackend::Inert, &[], pcdeck_core::winset::items::CATALOG_VERSION)
}

/// 실행 모드에 맞는 엔진. **시험 모드에서는 어떤 경우에도 `Real` 이 아니다.**
fn build_engine(mode: RunMode) -> Result<Engine<AppBackend>, Vec<Issue>> {
    match mode {
        RunMode::Production => Engine::new(AppBackend::Real(WinBackend)),
        RunMode::Test => test_mode_engine(),
    }
}

/// 시작 때 한 번(`app/startup.rs`, 앱 상태를 만든 직후): 화면 언어를 정하고(F-36.1) 엔진을 만들어 중단된 묶음을 확정한다(F-24.8).
pub fn startup(home: &DataHome) {
    refresh_language();
    let engine = match build_engine(home.mode()) {
        Ok(e) => e,
        Err(issues) => {
            // 카탈로그가 정적 검사를 통과하지 못한 빌드 — 화면 명령은 LOCAL_REFUSED. 항목 키·검사 이름만 남긴다(경로 없음)
            app::log(&format!("winset-engine-refused issues={}", issues.len()));
            return;
        }
    };
    let now = pcdeck_core::now_ms();
    match Database::open(home, pcdeck_core::APP_VERSION, now) {
        Ok(db) => match engine.recover_pending(db.conn(), now) {
            Ok(r) => app::log(&format!(
                "winset-engine ready mode={:?} items={} recover ok={} not_applied={} skipped={} batches_closed={}",
                home.mode(),
                engine.catalog().len(),
                r.ok,
                r.not_applied,
                r.skipped,
                r.batches_closed
            )),
            Err(e) => app::log(&format!("winset-recover-failed code={}", e.code.as_str())),
        },
        Err(e) => app::log(&format!("winset-recover-db-open-failed {}", short(&e.to_string()))),
    }
    set_installed(Some(Installed { service: WinsetService::new(engine), home: home.clone() }));
}

/// 저장된 `ui_language` 를 읽어 프로세스의 지금 언어를 바꾸고 ack 한다(시작 때와 `config.set ui_language` 뒤). 실패해도 지금 언어는 그대로다.
pub fn refresh_language() -> bool {
    let now = pcdeck_core::now_ms();
    let got = app::with(|a| i18n::setting::refresh_current(a.db.conn_mut(), i18n::os_ui_language_id(), now));
    match got {
        Some(Ok((lang, _))) => {
            app::log(&format!("ui-language lang={}", lang.as_str()));
            true
        }
        Some(Err(e)) => {
            app::log(&format!("ui-language-refresh-failed {}", short(&e.to_string())));
            false
        }
        None => false,
    }
}

/// 서비스가 만들어졌는가(없으면 `winset.*` 는 `LOCAL_REFUSED`).
pub fn available() -> bool {
    installed().is_some()
}

/// 서비스가 없을 때의 오류(문구 표 키 — 응답 `message` 가 응답 언어로 풀린다).
pub fn unavailable() -> CoreError {
    CoreError::text(ErrorCode::LocalRefused, "host.winset_unavailable")
}

/// 작업 스레드에서: 자기 DB 연결을 열어 서비스에 넘긴다. 응답 언어 = 지금 언어.
pub fn run(command: WinsetCommand) -> Result<Value, CoreError> {
    let Some(inst) = installed() else { return Err(unavailable()) };
    let now = pcdeck_core::now_ms();
    let db = match Database::open(&inst.home, pcdeck_core::APP_VERSION, now) {
        Ok(db) => db,
        Err(e) => {
            app::log(&format!("winset db-open-failed {}", short(&e.to_string())));
            return Err(CoreError::new(ErrorCode::Internal));
        }
    };
    let name = command.name();
    let result = inst.service.handle(db.conn(), command, now, i18n::current());
    // 로그에는 명령 이름과 결과 코드만(항목 키·값·경로 없음)
    match &result {
        Ok(_) => app::log(&format!("winset cmd={name} ok")),
        Err(e) => app::log(&format!("winset cmd={name} error={}", e.code.as_str())),
    }
    result
}

/// 되돌려짐 점검 한 회차(R13 T-C, F-37.2) — 앱의 점검 예약(`app::drift`)이 **자기 일 스레드**에서 부른다(화면·막대 스레드 아님).
/// 화면 명령과 같은 엔진을 쓰므로 적용·되돌리기가 도는 동안이면 `BUSY`(예약이 1분 뒤 다시 부른다). 설정 `settings_drift_watch` 가 0 이면
/// 레지스트리를 읽지 않고 `Ok(None)`. 1회 시간 상한 2초(`DRIFT_BUDGET_MS` — 항목마다 읽기 전에 잰다). 서비스가 없으면 `Ok(None)`.
/// 기록에는 수만 남긴다(항목 키·값 없음).
pub fn check_drift(cursor: Option<String>) -> Result<Option<pcdeck_core::winset::DriftReport>, CoreError> {
    let Some(inst) = installed() else { return Ok(None) };
    let now = pcdeck_core::now_ms();
    let db = Database::open(&inst.home, pcdeck_core::APP_VERSION, now).map_err(|e| {
        app::log(&format!("winset-drift db-open-failed {}", short(&e.to_string())));
        CoreError::new(ErrorCode::Internal)
    })?;
    if !pcdeck_core::winset::drift::watch_enabled(db.conn()) {
        return Ok(None);
    }
    let started = std::time::Instant::now();
    let budget = std::time::Duration::from_millis(pcdeck_core::winset::drift::DRIFT_BUDGET_MS);
    let mut out_of_time = || started.elapsed() >= budget;
    inst.service.engine().check_drift(db.conn(), now, cursor.as_deref(), &mut out_of_time).map(Some)
}

/// 시험 모드(시험 기능 `test-winset` 빌드·앱 단위 시험)의 엔진·데이터 폴더를 빌려 준다 — 시험 명령 `drift inject`(`winset_inject.rs`)만 쓴다.
/// 가짜 뒷단이 아닌 엔진이면 부르는 쪽이 `AppBackend::Fake` 를 못 찾아 아무것도 하지 않는다. 시험 기능이 없는 빌드(운영 포함)에는 이 함수가 없다.
#[cfg(any(test, feature = "test-winset"))]
pub(super) fn with_test_engine<R>(f: impl FnOnce(&Engine<AppBackend>, &DataHome) -> R) -> Option<R> {
    let inst = installed()?;
    Some(f(inst.service.engine(), &inst.home))
}

/// 오류 글자는 기록에 한 줄·짧게(제어 문자 없이).
fn short(s: &str) -> String {
    s.chars().take(60).filter(|c| !c.is_control()).collect()
}

/// 시험: 서비스 자리를 이 엔진·데이터 폴더로 채운다(`None` 이면 비운다). 시험끼리는 [`test_lock`] 으로 줄 세운다.
#[cfg(test)]
pub(super) fn install_for_test(engine: Option<Engine<AppBackend>>, home: &DataHome) {
    set_installed(engine.map(|e| Installed { service: WinsetService::new(e), home: home.clone() }));
}

#[cfg(test)]
pub(super) fn test_lock() -> std::sync::MutexGuard<'static, ()> {
    static LOCK: Mutex<()> = Mutex::new(());
    LOCK.lock().unwrap_or_else(PoisonError::into_inner)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// 시험 모드의 엔진은 어떤 빌드에서도 실제 뒷단이 아니다.
    #[test]
    fn test_mode_never_builds_the_real_backend() {
        let e = build_engine(RunMode::Test).expect("시험 모드 엔진");
        assert!(!matches!(e.backend(), AppBackend::Real(_)), "시험 모드에 실제 레지스트리 뒷단이 만들어졌다");
        let p = build_engine(RunMode::Production).expect("운영 엔진 — 내장 카탈로그는 정적 검사를 통과");
        assert!(matches!(p.backend(), AppBackend::Real(_)));
    }

    /// 시험 기능이 없는 빌드의 시험 모드 = 빈 카탈로그 + 읽기·쓰기 모두 거부하는 뒷단(OS 호출 0).
    #[test]
    fn inert_engine_has_no_items_and_refuses_every_registry_access() {
        let e = inert_engine().expect("빈 카탈로그");
        assert!(e.catalog().is_empty());
        let loc = RegLocation { root: pcdeck_core::winset::backend::RegRoot::CurrentUser, path: "Software\\pcdeck-inert", name: "X" };
        assert_eq!(e.backend().reg_read(&loc), Err(BackendError::Os(INERT_OS_ERROR)));
        assert_eq!(e.backend().reg_set(&loc, &RegValue::Dword(1)), Err(BackendError::Os(INERT_OS_ERROR)));
        assert_eq!(e.backend().reg_delete(&loc), Err(BackendError::Os(INERT_OS_ERROR)));
        assert_eq!(e.backend().system_info().os_build, 0, "조건 판정 입력도 OS 에서 읽지 않는다");
    }

    #[test]
    fn missing_service_is_a_local_refusal_not_a_panic() {
        let _g = test_lock();
        set_installed(None);
        assert!(!available());
        let e = run(WinsetCommand::Catalog).unwrap_err();
        assert_eq!(e.code, ErrorCode::LocalRefused);
    }
}
