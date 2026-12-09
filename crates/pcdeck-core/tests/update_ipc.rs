//! R6 S6 — 업데이트 명령이 실제 손잡이(주입 전송자 — 실제 인터넷 0)와 이어진 모양: 상태 응답·변경 내용의 LF·[지금 설치] 두 갈래(내려받기 시작 / 준비 파일로 바로)·
//! 설치기 시작 실패 상태·앱 시작 생성자(`start_app`)의 시험 입구와 시험 모드의 "운영 배포처로 가지 않음"·설치기 덧붙임 인자. 시험 홈은 `%TEMP%\pcdeck-core-tests\…`.

mod common;
mod update_support;

use pcdeck_core::ipc::update::{InstallView, Placement, StatusExtra, check_value, install_launch_value, install_value, status_value};
use pcdeck_core::json::Value;
use pcdeck_core::update::service::{CheckRequest, InstallRequest, Seam, ServiceOptions, UpdateHandle};
use pcdeck_core::update::state::State;
use pcdeck_core::update::version::Version;
use update_support::*;

const CURRENT: Version = Version(1, 2, 0);

fn here() -> InstallView {
    InstallView { installed: Some(CURRENT), placement: Placement::Here, restart_needed: false }
}

fn start(home: &pcdeck_core::home::DataHome, net: &FakeNet) -> UpdateHandle {
    let o = ServiceOptions { first_delay_ms: 3_600_000, interval_ms: 86_400_000, manual_gap_ms: 0, max_wait_ms: 200 };
    UpdateHandle::start_test_seam(
        home,
        true,
        Seam { transport: net.factory(), keys: keyring(), source: Some(source()), current: CURRENT, os_build: 26100, options: o },
        || {},
    )
    .unwrap()
}

fn settle(h: &UpdateHandle) {
    assert!(wait_until(10_000, || !matches!(h.status().state, State::Checking | State::Downloading)), "작업이 끝나지 않음");
}

fn get<'a>(v: &'a Value, k: &str) -> &'a Value {
    v.get(k).unwrap_or_else(|| panic!("키 {k} 없음: {v:?}"))
}

/// 확인 → 사용 가능(변경 내용에 LF) → [지금 설치] 내려받기 → 준비됨 → [지금 설치] 를 다시 누르면 `Ready`(다시 받지 않음) → 넘긴 뒤에는 `Busy` →
/// 설치기 시작 실패 상태(앱이 덮는다)와 응답 모양.
#[test]
fn status_replies_follow_the_whole_install_flow() {
    let home = common::test_home("update-ipc-flow");
    let net = FakeNet::default();
    let bytes = vec![0x4Du8; 200_000];
    let mut p = Payload::new("1.3.0", &bytes);
    p.notes_ko = "첫 줄\n둘째 줄 — 막대 깜박임을 고쳤습니다".to_owned();
    net.serve_list_via_redirects("1.3.0", signed(&p.text(), &test_key("test")));
    net.serve_installer(&p, Resp::Ok(bytes.clone()));
    let h = start(&home, &net);

    // 처음: 최신(확인 전) — 설치 단추 없음
    let st = status_value(&h.status(), &StatusExtra { launch_failed: false, view: here() });
    assert_eq!(get(&st, "state").as_str(), Some("idle"));
    assert_eq!(get(&st, "can_install").as_bool(), Some(false));
    assert!(get(&st, "last_check_ms").is_null() && get(&st, "offered").is_null());

    // 확인 → 사용 가능. 변경 내용은 LF 를 남긴 채(§4.2 4 v3)
    assert_eq!(h.check_now(), CheckRequest::Started);
    assert!(wait_until(10_000, || h.requests() > 0));
    settle(&h);
    let st = status_value(&h.status(), &StatusExtra { launch_failed: false, view: here() });
    assert_eq!(get(&st, "state").as_str(), Some("available"), "{st:?}");
    assert_eq!(get(&st, "offered").as_str(), Some("1.3.0"));
    assert_eq!(get(&st, "notes_ko").as_str(), Some("첫 줄\n둘째 줄 — 막대 깜박임을 고쳤습니다"), "LF 유지");
    assert_eq!(get(&st, "can_install").as_bool(), Some(true));
    assert_eq!(get(&st, "current").as_str(), Some("1.2.0"));
    assert!(!get(&st, "last_check_ms").is_null());

    // [지금 설치] → 내려받기 시작 → 준비됨
    let before = h.requests();
    let r = h.install("1.3.0");
    assert_eq!(r, InstallRequest::Started);
    assert_eq!(get(&install_value(r), "result").as_str(), Some("started"));
    assert!(wait_until(10_000, || h.requests() > before));
    settle(&h);
    let st = status_value(&h.status(), &StatusExtra { launch_failed: false, view: here() });
    assert_eq!(get(&st, "state").as_str(), Some("ready"), "{st:?}");
    assert_eq!(get(&st, "can_install").as_bool(), Some(true), "준비됐으면 [지금 설치] 로 설치기를 띄울 수 있다");

    // 준비된 파일이 있을 때 다시 누르면 다시 받지 않고 `Ready`(앱이 그 파일로 설치기를 띄운다)
    let installer_requests = net.call_count();
    let r = h.install("1.3.0");
    assert_eq!(r, InstallRequest::Ready);
    assert_eq!(get(&install_value(r), "result").as_str(), Some("launching"));
    assert_eq!(h.install("1.4.0"), InstallRequest::Busy, "다른 버전은 지금 건드리지 않는다");
    std::thread::sleep(std::time::Duration::from_millis(150));
    assert_eq!(net.call_count(), installer_requests, "다시 받지 않았다");

    // 앱이 준비 파일을 가져간 뒤: 같은 버전을 또 누르면 `Busy`(다시 내려받기 시작하지 않는다 — 앱이 쥔 파일로 다시 시작한다)
    let ready = h.take_ready().expect("준비 파일");
    assert_eq!(h.install("1.3.0"), InstallRequest::Busy);
    std::thread::sleep(std::time::Duration::from_millis(150));
    assert_eq!(net.call_count(), installer_requests, "넘긴 뒤에도 다시 받지 않는다");
    // 설치기 시작 실패 — 앱이 덮는 상태: failed + 사유, [지금 설치] 는 다시 누를 수 있다
    let st = status_value(&h.status(), &StatusExtra { launch_failed: true, view: here() });
    assert_eq!(get(&st, "state").as_str(), Some("failed"));
    assert_eq!(get(&st, "reason_ko").as_str(), Some("설치기를 시작하지 못했습니다"));
    assert_eq!(get(&st, "can_install").as_bool(), Some(true));
    assert_eq!(get(&install_launch_value(false), "result").as_str(), Some("launch_failed"));
    assert_eq!(get(&install_launch_value(true), "result").as_str(), Some("launching"));
    drop(ready);
    h.shutdown();
}

/// 끄면 요청 0 응답, 모르는 버전 → `not_offered`.
#[test]
fn off_and_not_offered_replies() {
    let home = common::test_home("update-ipc-off");
    let net = FakeNet::default();
    let p = Payload::new("1.3.0", b"x");
    net.serve_list(signed(&p.text(), &test_key("test")));
    let h = start(&home, &net);
    assert_eq!(get(&install_value(h.install("1.3.0")), "result").as_str(), Some("not_offered"));
    h.set_enabled(false);
    let c = check_value(h.check_now());
    assert_eq!(get(&c, "result").as_str(), Some("off"));
    assert_eq!(get(&c, "message_ko").as_str(), Some("업데이트 확인이 꺼져 있습니다"));
    assert_eq!(get(&install_value(h.install("1.3.0")), "result").as_str(), Some("off"));
    let st = status_value(&h.status(), &StatusExtra { launch_failed: false, view: here() });
    assert_eq!(get(&st, "enabled").as_bool(), Some(false));
    assert_eq!(net.call_count(), 0, "끄면 요청 0");
    h.shutdown();
}

/// 앱 시작 생성자 `start_app`(시험 모드): 시험 입구 폴더(`update-test\`)가 **없으면** 배포처 없음(요청 0 — 시험이 운영 배포처로 가지 않는다),
/// **있으면** 그 폴더의 파일을 "배포처" 로 삼아 서명(시험 키) → 확인 → 내려받기 → 준비까지 돈다. 설치기 덧붙임 인자는 입구 파일에서만 온다.
#[test]
fn start_app_in_test_mode_uses_the_entry_folder_or_no_source() {
    // 입구 없음 = 배포처 없음
    let home = common::test_home("update-ipc-app-none");
    let h = UpdateHandle::start_app(&home, true, || {}).unwrap();
    let st = h.status();
    assert!(!st.source_set && st.enabled, "{st:?}");
    assert_eq!(h.check_now(), CheckRequest::NoSource);
    assert_eq!(h.requests(), 0);
    assert!(pcdeck_core::update::installer_extra_args(&home).is_empty());
    h.shutdown();

    // 입구 있음 = 파일 전송자. 서명·설치 파일·덧붙임 인자는 모두 시험 하네스가 이 폴더에 둔다
    let home = common::test_home("update-ipc-app-seam");
    let dir = home.root().join("update-test");
    std::fs::create_dir_all(&dir).unwrap();
    let bytes = vec![0x5Au8; 120_000];
    let p = Payload::new("9.8.7", &bytes);
    std::fs::write(dir.join("update.json"), signed(&p.text(), &test_key("test"))).unwrap();
    std::fs::write(dir.join("pcdeck-setup-9.8.7.exe"), &bytes).unwrap();
    // 목록 `url` 의 마지막 이름과 같아야 한다 — Payload::new 의 url 은 `…/v9.8.7/pcdeck-setup-9.8.7.exe`, 시험 입구의 source 는 pcdeck-test/pcdeck-test
    let notified = std::sync::Arc::new(std::sync::atomic::AtomicUsize::new(0));
    let n = notified.clone();
    let h = UpdateHandle::start_app(&home, true, move || {
        n.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
    })
    .unwrap();
    assert!(h.status().source_set);
    assert!(wait_until(15_000, || h.status().state == State::Available), "첫 확인(시작 1초 뒤)이 새 버전을 찾음: {:?}", h.status());
    assert_eq!(h.status().offered, Some(Version(9, 8, 7)));
    assert!(notified.load(std::sync::atomic::Ordering::SeqCst) >= 1, "상태가 바뀌면 알림");
    assert_eq!(h.install("9.8.7"), InstallRequest::Started);
    assert!(wait_until(15_000, || h.status().state == State::Ready), "{:?}", h.status());
    let ready = h.take_ready().unwrap();
    assert_eq!(std::fs::read(ready.path()).unwrap(), bytes);
    drop(ready);
    // 입구 파일의 인자 — 없으면 0, 있으면 한 줄에 하나(빈 줄 제외), 너무 많거나 NUL 이 있으면 전부 버림
    assert!(pcdeck_core::update::installer_extra_args(&home).is_empty());
    std::fs::write(dir.join("installer-args.txt"), "/test-root\nC:\\시험 폴더\\a b\n\n/test-reg\nSoftware\\pcdeck-test-x\n").unwrap();
    assert_eq!(pcdeck_core::update::installer_extra_args(&home), ["/test-root", "C:\\시험 폴더\\a b", "/test-reg", "Software\\pcdeck-test-x"]);
    std::fs::write(dir.join("installer-args.txt"), (0..40).map(|i| format!("/a{i}\n")).collect::<String>()).unwrap();
    assert!(pcdeck_core::update::installer_extra_args(&home).is_empty(), "인자 17개 이상 = 버림");
    h.shutdown();
}
