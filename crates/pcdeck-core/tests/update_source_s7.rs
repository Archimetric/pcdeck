//! R6 S7 — 배포처 상수가 채워진 뒤(`futurelabinvest/pcdeck-app`, 제품 결정 2026-11-20)에도 **시험 모드·시험 실행은 운영 배포처로 요청을
//! 보내지 않는다**는 보장. S4 의 `update_service.rs::production_build_without_source_…` 는 상수가 채워지면 스스로 건너뛰므로(실제 인터넷
//! 금지), 그 자리를 이 시험이 시험 모드 시작 경로(`UpdateHandle::start_app` — 앱 `dashboard/update_job.rs` 가 부르는 것)로 메운다.
//! 운영 생성자(`start_system`)는 여기서 부르지 않는다(그 경로는 실제 GitHub 로 갈 수 있다 — 실제 TLS 경로는 S8 에서 CTO 가 1회).

mod common;

use pcdeck_core::update::fetch;
use pcdeck_core::update::service::{CheckRequest, InstallRequest, UpdateHandle};
use pcdeck_core::update::source::{self, OWNER, REPO};
use pcdeck_core::update::state::State;

#[test]
fn release_source_constants_are_filled() {
    let s = source::configured().expect("S7: 배포처 상수가 채워져 있다");
    assert_eq!((OWNER, REPO), ("futurelabinvest", "pcdeck-app"));
    assert_eq!(s.list_path(), "/futurelabinvest/pcdeck-app/releases/latest/download/update.json");
    assert_eq!(s.download_prefix(), "https://github.com/futurelabinvest/pcdeck-app/releases/download/");
}

#[test]
fn test_mode_start_makes_no_request_even_with_source_constants() {
    assert!(source::configured().is_some(), "이 시험은 상수가 채워진 빌드에서 의미가 있다");
    let home = common::test_home("update-s7-testmode");
    // 시험 홈에는 시험 입구 폴더(update-test\)가 없다 → 시험 모드 = 배포처 없음으로 시작해야 한다
    let h = UpdateHandle::start_app(&home, true, || {}).unwrap();
    assert_eq!(h.check_now(), CheckRequest::NoSource, "시험 모드는 운영 배포처를 쓰지 않는다");
    assert_eq!(h.install("9.9.9"), InstallRequest::Off);
    std::thread::sleep(std::time::Duration::from_millis(300));
    let st = h.status();
    assert!(st.enabled && !st.source_set && st.state == State::Idle, "{st:?}");
    assert_eq!(h.requests(), 0);
    assert_eq!(fetch::transports_created(), 0, "운영 전송자 미생성");
    assert_eq!(fetch::sessions_opened(), 0, "WinHTTP 세션 0");
    h.shutdown();
}
