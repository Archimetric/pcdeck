//! 기본 앱 제거의 Windows 접근 경계(trait) — 실제 뒷단([`super::backend_win::WinAppsBackend`])과 가짜 뒷단(시험 빌드 전용 `backend_fake`).
//!
//! **바꾸는 함수는 하나뿐**: [`AppsBackend::remove_package`] — 인자는 패키지 전체 이름 하나이고 옵션을 받지 않는다(불변식 5 — 모든 사용자
//! 제거 옵션을 넘길 길이 trait 에 없다). 실제 뒷단은 옵션 없는 `RemovePackageAsync(String)` 만 부른다(지금 사용자 몫만 — #7).
//! [`AppsBackend::launch_uri`] 는 Store 화면을 여는 것뿐이고(앱을 내려받지 않는다 — F-00.19) 부르는 쪽이 고정 형식으로 만든 링크만 넘긴다.
//!
//! **파일을 여는 함수**([`AppsBackend::folder_size`])는 부르는 쪽이 경로가 고정 드라이브임을 먼저 확인한 뒤에만 부른다(불변식 10 / M-9).

pub use crate::tools::startup::backend::BackendError;
use super::model::RawPackage;
use crate::tools::startup::model::DriveKind;
use std::time::Duration;

/// [`AppsBackend::remove_package`] 가 한 패키지의 끝을 기다리는 최대 길이(실제 뒷단 — 넘으면 [`RemoveOutcome::Unknown`]). 서비스는 제거하는
/// 동안 도구 공용 잠금의 생존 표시를 패키지마다 이 길이(+여유)로 다시 적는다(R12-T8 · 구현 검토 R12I-L4 — 5분 낡음 기준으로 넘겨지지 않게).
pub const REMOVE_WAIT: Duration = Duration::from_secs(30 * 60);

/// 제거 호출의 끝.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum RemoveOutcome {
    /// 비동기 작업이 `Completed` 로 끝났다(그래도 결과는 다시 열거해 확정한다 — F-24.9)
    Completed,
    /// `Error`·`Canceled` 로 끝났거나 호출 자체가 실패 — HRESULT(u32)
    Failed(u32),
    /// 정한 시간 안에 끝을 알지 못했다 — 기록은 `pending`(결과 모름)으로 두고 다음 목록·시작 때 확정한다(M-10)
    Unknown,
}

/// 기본 앱 뒷단.
pub trait AppsBackend {
    /// 지금 사용자의 패키지 전부(`PackageManager.FindPackagesForUser("")` — 빈 문자열 = 지금 사용자, #6). 거르지 않은 원래 목록.
    fn packages(&self) -> Result<Vec<RawPackage>, BackendError>;

    /// 지금 돌고 있는 프로세스들의 패키지 전체 이름(프로세스 열거 + `OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION)` + `GetPackageFullName`).
    /// 열 수 없는 프로세스(접근 거부 등)·패키지 없는 프로세스는 건너뛴다. 열거 자체가 실패하면 `Err`(부르는 쪽은 제거하지 않는다 — D-2 fail-closed).
    fn running_package_full_names(&self) -> Result<Vec<String>, BackendError>;

    /// 패키지 하나를 지금 사용자 몫에서 제거하고 끝날 때까지 기다린다(`RemovePackageAsync(fullName)` — 옵션 없음, 취소 없음 #7). 유일한 변경.
    fn remove_package(&self, full_name: &str) -> RemoveOutcome;

    /// 링크를 기본 앱으로 연다(`Windows.System.Launcher.LaunchUriAsync` — 데스크톱 앱에서 부를 수 있다고 문서가 적는다). `Ok(false)` = 열 앱이 없음.
    fn launch_uri(&self, uri: &str) -> Result<bool, BackendError>;

    /// 드라이브 종류(`GetDriveTypeW`, 인자 = `X:\`).
    fn drive_kind(&self, root: &str) -> DriveKind;

    /// 설치 폴더 크기(바이트) — 재분석 지점은 따라가지 않고, 읽지 못하면 `None`. 고정 드라이브 경로만 넘어온다.
    fn folder_size(&self, path: &str) -> Option<u64>;

    /// `target_ref` 가림에 쓰는 사용자 이름 조각들(F-24.18 — 로컬 값만).
    fn user_terms(&self) -> Vec<String>;
}
