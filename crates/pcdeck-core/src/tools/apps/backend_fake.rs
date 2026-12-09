//! 기본 앱 가짜 뒷단(시험 빌드·`test-winset` 기능에만) — 메모리 패키지 목록·실행 중 패키지·제거 결과 주입, 그리고 **모든 제거·링크 실행
//! 호출을 기록**한다(시험이 "제거 호출 0" 을 확인한다). 실제 패키지·프로세스·Store 는 건드리지 않는다(RG5).

use super::backend::{AppsBackend, BackendError, RemoveOutcome};
use super::model::{RawPackage, SignatureKind};
use crate::tools::startup::model::DriveKind;
use std::collections::BTreeMap;
use std::sync::{Arc, Mutex, PoisonError};
use std::time::Duration;

#[derive(Default)]
struct State {
    packages: Vec<RawPackage>,
    running: Vec<String>,
    running_fails: bool,
    list_fails: bool,
    /// 전체 이름 → 주입한 제거 결과(없으면 `Completed` 이고 목록에서 빠진다)
    outcomes: BTreeMap<String, RemoveOutcome>,
    /// 제거가 `Completed` 인데 목록에 남게 할 이름(`not_applied` 시험)
    sticky: Vec<String>,
    removals: Vec<String>,
    launches: Vec<String>,
    launch_result: Option<Result<bool, BackendError>>,
    sizes: BTreeMap<String, u64>,
    size_calls: Vec<String>,
    drives: BTreeMap<String, DriveKind>,
    remove_delay: Option<Duration>,
    /// 제거 호출 중에 실행 중으로 바뀌게 할 이름(검사–제거 사이 시험용 아님 — 두 번째 검사 시험용)
    start_running_after_check: Vec<String>,
    running_checks: usize,
}

/// 가짜 뒷단(복제본끼리 상태를 나눈다).
#[derive(Clone, Default)]
pub struct FakeAppsBackend {
    s: Arc<Mutex<State>>,
}

fn guard(m: &Mutex<State>) -> std::sync::MutexGuard<'_, State> {
    m.lock().unwrap_or_else(PoisonError::into_inner)
}

/// 시험용 패키지 하나(Store 서명·주 패키지). `name` = 패키지 이름, 게시자 ID 는 고정 13자.
pub fn store_package(name: &str, display: &str) -> RawPackage {
    package(name, display, SignatureKind::Store)
}

/// 서명 종류를 정한 시험용 패키지.
pub fn package(name: &str, display: &str, signature: SignatureKind) -> RawPackage {
    RawPackage {
        full_name: format!("{name}_1.2.3.0_x64__8wekyb3d8bbwe"),
        family_name: format!("{name}_8wekyb3d8bbwe"),
        version: "1.2.3.0".to_owned(),
        display_name: display.to_owned(),
        publisher: "Vendor".to_owned(),
        is_framework: false,
        is_resource: false,
        is_bundle: false,
        signature,
        installed_path: Some(format!(r"C:\Program Files\WindowsApps\{name}_1.2.3.0_x64__8wekyb3d8bbwe")),
    }
}

impl FakeAppsBackend {
    pub fn new() -> FakeAppsBackend {
        let f = FakeAppsBackend::default();
        f.set_drive("C:\\", DriveKind::Fixed);
        f
    }

    pub fn add(&self, p: RawPackage) {
        guard(&self.s).packages.push(p);
    }

    pub fn packages_now(&self) -> Vec<RawPackage> {
        guard(&self.s).packages.clone()
    }

    pub fn remove_from_list(&self, full_name: &str) {
        guard(&self.s).packages.retain(|p| p.full_name != full_name);
    }

    pub fn set_running(&self, full_names: &[&str]) {
        guard(&self.s).running = full_names.iter().map(|s| (*s).to_owned()).collect();
    }

    pub fn set_running_fails(&self, fails: bool) {
        guard(&self.s).running_fails = fails;
    }

    pub fn set_list_fails(&self, fails: bool) {
        guard(&self.s).list_fails = fails;
    }

    pub fn set_outcome(&self, full_name: &str, o: RemoveOutcome) {
        guard(&self.s).outcomes.insert(full_name.to_owned(), o);
    }

    pub fn set_sticky(&self, full_name: &str) {
        guard(&self.s).sticky.push(full_name.to_owned());
    }

    pub fn set_launch_result(&self, r: Result<bool, BackendError>) {
        guard(&self.s).launch_result = Some(r);
    }

    pub fn set_size(&self, path: &str, bytes: u64) {
        guard(&self.s).sizes.insert(path.to_owned(), bytes);
    }

    pub fn set_drive(&self, root: &str, kind: DriveKind) {
        guard(&self.s).drives.insert(root.to_ascii_uppercase(), kind);
    }

    pub fn set_remove_delay(&self, d: Duration) {
        guard(&self.s).remove_delay = Some(d);
    }

    /// 첫 번째 실행 중 검사(요청 전체) 뒤에 이 패키지가 실행 중으로 바뀐다(제거 직전 두 번째 검사가 잡는지).
    pub fn start_running_after_first_check(&self, full_name: &str) {
        guard(&self.s).start_running_after_check.push(full_name.to_owned());
    }

    /// 제거 호출 기록(전체 이름).
    pub fn removals(&self) -> Vec<String> {
        guard(&self.s).removals.clone()
    }

    /// 링크 실행 기록.
    pub fn launches(&self) -> Vec<String> {
        guard(&self.s).launches.clone()
    }

    /// 크기를 읽으려 연 경로 기록.
    pub fn size_calls(&self) -> Vec<String> {
        guard(&self.s).size_calls.clone()
    }
}

impl AppsBackend for FakeAppsBackend {
    fn packages(&self) -> Result<Vec<RawPackage>, BackendError> {
        let s = guard(&self.s);
        if s.list_fails {
            return Err(BackendError::Os(0x8000_4005));
        }
        Ok(s.packages.clone())
    }

    fn running_package_full_names(&self) -> Result<Vec<String>, BackendError> {
        let mut s = guard(&self.s);
        if s.running_fails {
            return Err(BackendError::Os(5));
        }
        let out = s.running.clone();
        s.running_checks += 1;
        if s.running_checks == 1 {
            let more = std::mem::take(&mut s.start_running_after_check);
            s.running.extend(more);
        }
        Ok(out)
    }

    fn remove_package(&self, full_name: &str) -> RemoveOutcome {
        let delay = {
            let mut s = guard(&self.s);
            s.removals.push(full_name.to_owned());
            s.remove_delay
        };
        if let Some(d) = delay {
            std::thread::sleep(d);
        }
        let mut s = guard(&self.s);
        let outcome = s.outcomes.get(full_name).copied().unwrap_or(RemoveOutcome::Completed);
        if outcome == RemoveOutcome::Completed && !s.sticky.iter().any(|n| n == full_name) {
            s.packages.retain(|p| p.full_name != full_name);
        }
        outcome
    }

    fn launch_uri(&self, uri: &str) -> Result<bool, BackendError> {
        let mut s = guard(&self.s);
        s.launches.push(uri.to_owned());
        s.launch_result.unwrap_or(Ok(true))
    }

    fn drive_kind(&self, root: &str) -> DriveKind {
        guard(&self.s).drives.get(&root.to_ascii_uppercase()).copied().unwrap_or(DriveKind::Unknown)
    }

    fn folder_size(&self, path: &str) -> Option<u64> {
        let mut s = guard(&self.s);
        s.size_calls.push(path.to_owned());
        s.sizes.get(path).copied()
    }

    fn user_terms(&self) -> Vec<String> {
        vec!["tester".to_owned()]
    }
}
