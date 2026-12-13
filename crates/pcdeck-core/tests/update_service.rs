//! R6 S4 — 업데이트 작업 스레드 (SPEC-R6 §4.3·§4.4·§4.6, AC-32·AC-29 조건). 시험 데이터 폴더 + 주입 전송자만(실제 인터넷 0, 실제
//! `%LOCALAPPDATA%\pcdeck` 무접촉 — 시험 홈은 `%TEMP%\pcdeck-core-tests\…`, 끝나면 정리).
//!
//! 보는 것: 끄면·배포처 없으면 요청 0(주입 전송자 호출 0·전송자 미생성·운영 WinHTTP 세션 0) · 첫 확인 지연·[지금 확인] 10초 ·
//! 거부마다 설치 단계 0 + `update_rejected` 1행(같은 사유·버전 24시간 1행) · 같은 사유 3번 연속 안내 · 검증 통과 최고 버전 기억 ·
//! 주입 전송자로 받기·검증·내려받기 왕복(핸들 쥔 준비 파일) · 해시 불일치·설치 파일 크기 초과 · 설정 키 등록·ack.

mod common;
mod update_support;

use pcdeck_core::db::Database;
use pcdeck_core::home::DataHome;
use pcdeck_core::settings::store;
use pcdeck_core::update::files;
use pcdeck_core::update::service::{CheckRequest, InstallRequest, Seam, ServiceOptions, UpdateHandle};
use pcdeck_core::update::source::Host;
use pcdeck_core::update::state::{Problem, Reason, State, text};
use pcdeck_core::update::version::Version;
use rusqlite::params;
use std::io::Write;
use update_support::*;

const CURRENT: Version = Version(1, 2, 0);

fn opts() -> ServiceOptions {
    // 첫 확인·주기는 길게(시험이 [지금 확인] 으로 부른다), 수동 간격 0
    ServiceOptions { first_delay_ms: 3_600_000, interval_ms: 86_400_000, manual_gap_ms: 0, max_wait_ms: 200 }
}

fn seam(net: &FakeNet, options: ServiceOptions) -> Seam {
    Seam { transport: net.factory(), keys: keyring(), source: Some(source()), current: CURRENT, os_build: 26100, options }
}

fn start(home: &DataHome, enabled: bool, net: &FakeNet) -> UpdateHandle {
    UpdateHandle::start_test_seam(home, enabled, seam(net, opts()), || {}).unwrap()
}

fn settle(h: &UpdateHandle) -> pcdeck_core::update::state::UpdateStatus {
    assert!(wait_until(10_000, || !matches!(h.status().state, State::Checking | State::Downloading)), "작업이 끝나지 않음");
    h.status()
}

/// [지금 확인] → 작업이 시작돼(요청 수 증가) 끝날 때까지.
fn check(h: &UpdateHandle) -> pcdeck_core::update::state::UpdateStatus {
    let before = h.requests();
    assert_eq!(h.check_now(), CheckRequest::Started);
    assert!(wait_until(10_000, || h.requests() > before), "확인이 시작되지 않음");
    settle(h)
}

/// [지금 설치] → 내려받기가 시작돼 끝날 때까지.
fn install(h: &UpdateHandle, v: &str) -> pcdeck_core::update::state::UpdateStatus {
    let before = h.requests();
    assert_eq!(h.install(v), InstallRequest::Started);
    assert!(wait_until(10_000, || h.requests() > before), "내려받기가 시작되지 않음");
    settle(h)
}

/// `update_rejected` 행(사유, 버전 — 키 없음 = "").
fn rejections(home: &DataHome) -> Vec<(String, String)> {
    let db = Database::open(home, "0.1.0-test", 1_000).unwrap();
    let mut st = db
        .conn()
        .prepare(
            "SELECT json_extract(detail_json,'$.reason'), COALESCE(json_extract(detail_json,'$.offered_version'),'') \
             FROM event_log WHERE kind = 'update_rejected' ORDER BY id",
        )
        .unwrap();
    st.query_map([], |r| Ok((r.get(0)?, r.get(1)?))).unwrap().map(Result::unwrap).collect()
}

fn highest(home: &DataHome) -> Option<String> {
    let db = Database::open(home, "0.1.0-test", 1_000).unwrap();
    db.conn()
        .query_row("SELECT value FROM settings WHERE setting_key = 'update_highest_verified'", [], |r| r.get(0))
        .ok()
}

fn update_files(home: &DataHome) -> Vec<String> {
    let dir = home.root().join(files::UPDATES_DIR);
    match std::fs::read_dir(dir) {
        Ok(rd) => rd.flatten().map(|e| e.file_name().to_string_lossy().into_owned()).collect(),
        Err(_) => Vec::new(),
    }
}

fn installer_bytes(n: usize) -> Vec<u8> {
    let mut x: u32 = 0x1234_5678;
    (0..n)
        .map(|_| {
            x ^= x << 13;
            x ^= x >> 17;
            x ^= x << 5;
            (x & 0xFF) as u8
        })
        .collect()
}

// ---------------------------------------------------------------- 끔·배포처 없음 = 요청 0

#[test]
fn off_means_zero_requests_and_no_transport() {
    let home = common::test_home("update-off");
    let net = FakeNet::default();
    let p = Payload::new("1.3.0", b"x");
    net.serve_list(signed(&p.text(), &test_key("test")));
    // 짧은 첫 지연으로 시작해도 꺼져 있으면 아무것도 하지 않는다
    let fast = ServiceOptions { first_delay_ms: 20, interval_ms: 40, manual_gap_ms: 0, max_wait_ms: 20 };
    let h = UpdateHandle::start_test_seam(&home, false, seam(&net, fast), || {}).unwrap();
    std::thread::sleep(std::time::Duration::from_millis(300));
    assert_eq!(h.check_now(), CheckRequest::Off);
    assert_eq!(h.install("1.3.0"), InstallRequest::Off);
    std::thread::sleep(std::time::Duration::from_millis(100));
    assert_eq!((net.call_count(), net.created(), h.requests()), (0, 0, 0), "주입 전송자 호출 0 · 전송자 미생성 · 요청 0");
    let st = h.status();
    assert!(!st.enabled && st.source_set && st.state == State::Idle);
    // 켰다가 첫 확인 전에 다시 끄면 여전히 0
    h.set_enabled(true);
    h.set_enabled(false);
    std::thread::sleep(std::time::Duration::from_millis(200));
    assert_eq!((net.call_count(), net.created()), (0, 0));
    // 켜 두면 첫 지연 뒤 확인이 돈다(대조: 위 0 이 "시계가 안 돌아서" 가 아님)
    h.set_enabled(true);
    assert!(wait_until(5_000, || net.call_count() >= 1), "켜면 첫 지연 뒤 요청");
    assert_eq!(net.created(), 1, "전송자는 처음 요청할 때 한 번 만든다");
    h.shutdown();
}

#[test]
fn production_build_without_source_makes_no_request_and_no_winhttp() {
    // S7 이 배포처 상수를 채우기 전에만 이 시험이 실제 운영 생성자를 부른다(채운 뒤에는 실제 GitHub 로 갈 수 있으므로 부르지 않는다).
    if pcdeck_core::update::source::configured().is_some() {
        eprintln!("배포처 상수가 있는 빌드 — 운영 생성자 시험 건너뜀(실제 인터넷 금지)");
        return;
    }
    let home = common::test_home("update-nosource");
    let h = UpdateHandle::start_system(&home, true, || {}).unwrap();
    assert_eq!(h.check_now(), CheckRequest::NoSource);
    assert_eq!(h.install("9.9.9"), InstallRequest::Off);
    std::thread::sleep(std::time::Duration::from_millis(200));
    let st = h.status();
    assert!(st.enabled && !st.source_set && st.state == State::Idle);
    assert_eq!(h.requests(), 0);
    assert_eq!(pcdeck_core::update::fetch::transports_created(), 0, "운영 전송자 미생성");
    assert_eq!(pcdeck_core::update::fetch::sessions_opened(), 0, "WinHTTP 세션 0");
    h.shutdown();
}

#[test]
fn schedule_first_delay_and_manual_gap() {
    let home = common::test_home("update-schedule");
    let net = FakeNet::default();
    net.serve_list(signed(&Payload::new("1.2.0", b"x").text(), &test_key("test"))); // 같은 버전 = 최신
    let o = ServiceOptions { first_delay_ms: 300, interval_ms: 86_400_000, manual_gap_ms: 400, max_wait_ms: 50 };
    let h = UpdateHandle::start_test_seam(&home, true, seam(&net, o), || {}).unwrap();
    std::thread::sleep(std::time::Duration::from_millis(100));
    assert_eq!(net.call_count(), 0, "첫 지연 전 요청 0");
    assert!(wait_until(5_000, || net.call_count() == 1), "첫 지연 뒤 1회");
    let st = settle(&h);
    assert_eq!(st.state, State::Idle, "같은 버전 = 최신");
    assert_eq!(rejections(&home), Vec::<(String, String)>::new(), "같은 버전은 거부 기록 없음(§4.3)");
    assert_eq!(h.check_now(), CheckRequest::Started);
    assert_eq!(h.check_now(), CheckRequest::TooSoon, "누른 뒤 간격 안의 다시 누름 거부 `[R-16]`");
    assert!(wait_until(5_000, || net.call_count() == 2));
    std::thread::sleep(std::time::Duration::from_millis(450));
    assert_eq!(h.check_now(), CheckRequest::Started, "간격 뒤에는 다시");
    assert!(wait_until(5_000, || net.call_count() == 3));
    h.shutdown();
    // 운영 값(§4.4): 2분 · 24시간 · 10초
    let d = ServiceOptions::default();
    assert_eq!((d.first_delay_ms, d.interval_ms, d.manual_gap_ms), (120_000, 86_400_000, 10_000));
}

// ---------------------------------------------------------------- 왕복

#[test]
fn round_trip_check_download_verify_and_hold_handle() {
    let home = common::test_home("update-roundtrip");
    let net = FakeNet::default();
    let bytes = installer_bytes(300_000);
    let p = Payload::new("1.3.0", &bytes);
    net.serve_list_via_redirects("1.3.0", signed(&p.text(), &test_key("test")));
    net.serve_installer(&p, Resp::Ok(bytes.clone()));
    let h = start(&home, true, &net);
    let st = check(&h);
    assert_eq!(st.state, State::Available, "{st:?}");
    assert_eq!(st.offered, Some(Version(1, 3, 0)));
    assert_eq!(st.notes_ko.as_deref(), Some("고친 것: 막대 깜박임"));
    assert!(update_files(&home).is_empty(), "확인만으로는 설치 파일 0");
    assert!(net.calls().iter().all(|(_, p)| !p.contains("pcdeck-setup-")), "누르기 전 설치 파일 요청 0");
    assert_eq!(highest(&home).as_deref(), Some("1.3.0"), "검증 통과 최고 버전 기억");
    assert_eq!(h.install("1.2.9"), InstallRequest::NotOffered);
    let st = install(&h, "1.3.0");
    assert_eq!(st.state, State::Ready, "{st:?}");
    let ready = h.take_ready().expect("준비 파일");
    assert!(h.take_ready().is_none(), "한 번만 넘긴다");
    assert_eq!(ready.version(), Version(1, 3, 0));
    assert_eq!(ready.path().file_name().unwrap().to_str().unwrap(), "pcdeck-setup-1.3.0.exe");
    assert_eq!(ready.path().parent().unwrap(), home.root().join("updates"));
    assert_eq!(std::fs::read(ready.path()).unwrap(), bytes, "공유 READ — 읽기는 된다, 내용 = 받은 바이트");
    assert_eq!(update_files(&home), vec!["pcdeck-setup-1.3.0.exe".to_owned()], ".part 남지 않음");
    // 쥔 핸들 = 쓰기·삭제(이름 바꾸기) 열기 거부(공유 위반 32)
    let w = std::fs::OpenOptions::new().write(true).open(ready.path());
    assert_eq!(w.err().and_then(|e| e.raw_os_error()), Some(32), "쓰기 열기 거부");
    use std::os::windows::fs::OpenOptionsExt;
    let d = std::fs::OpenOptions::new().access_mode(0x0001_0000).share_mode(7).open(ready.path());
    assert_eq!(d.err().and_then(|e| e.raw_os_error()), Some(32), "삭제·이름 바꾸기 열기 거부");
    let hops: Vec<Host> = net.calls().iter().map(|c| c.0).collect();
    assert_eq!(hops, vec![Host::GitHub, Host::GitHub, Host::ReleaseAssets, Host::GitHub, Host::ReleaseAssets]);
    assert!(rejections(&home).is_empty());
    // R-045 #25: 작업 스레드가 건너뛸 확인을 "started" 로 받지 않는다 — 넘긴 준비 파일이 있는 동안은 Busy(수동 간격도 쓰지 않음).
    assert_eq!(h.check_now(), CheckRequest::Busy, "준비 파일을 넘긴 뒤 [지금 확인] 은 바쁨");
    std::thread::sleep(std::time::Duration::from_millis(200));
    assert_eq!(net.call_count(), 5, "준비 파일이 있었던 동안 확인 요청 0(설치 대기)");
    drop(ready);
    h.shutdown();
}

#[test]
fn download_hash_mismatch_size_and_redirect_failures_leave_nothing() {
    let key = test_key("test");
    let bytes = installer_bytes(10_000);
    let cases: Vec<(&str, Box<dyn Fn(&Payload) -> Resp>, Option<Box<dyn Fn(&mut Payload)>>, Reason)> = vec![
        ("해시 불일치(한 바이트)", Box::new(|_| {
            let mut b = installer_bytes(10_000);
            b[5000] ^= 1;
            Resp::Ok(b)
        }), None, Reason::HashMismatch),
        ("크기 모자람", Box::new(|_| Resp::Ok(installer_bytes(9_999))), None, Reason::HashMismatch),
        ("크기 넘침(읽으며 멈춤)", Box::new(|_| Resp::Stream(10_000_000)), None, Reason::HashMismatch),
        ("설치 파일 64 MiB 초과 선언", Box::new(|_| Resp::Stream(1)), Some(Box::new(|p: &mut Payload| p.size = (64 * 1024 * 1024 + 1).to_string())), Reason::HashMismatch),
        ("연결 실패", Box::new(|_| Resp::Fail), None, Reason::Network),
    ];
    for (name, resp, tweak, reason) in cases {
        let home = common::test_home("update-dlfail");
        let net = FakeNet::default();
        let mut p = Payload::new("1.3.0", &bytes);
        if let Some(t) = &tweak {
            t(&mut p);
        }
        net.serve_list(signed(&p.text(), &key));
        net.serve_installer(&p, resp(&p));
        let h = start(&home, true, &net);
        assert_eq!(check(&h).state, State::Available, "{name}");
        let st = install(&h, "1.3.0");
        assert_eq!((st.state, st.problem), (State::Failed, Some(Problem::Rejected(reason))), "{name}");
        assert!(h.take_ready().is_none(), "{name}");
        assert!(update_files(&home).is_empty(), "{name}: .part·설치 파일 남지 않음 {:?}", update_files(&home));
        assert_eq!(rejections(&home), vec![(reason.code().to_owned(), "1.3.0".to_owned())], "{name}");
        if name.contains("64 MiB") {
            assert!(net.calls().iter().all(|(_, p)| !p.contains("pcdeck-setup-")), "선언이 상한 밖이면 요청 0");
        }
        h.shutdown();
    }
    // 설치 파일 리디렉션이 허용 밖 → HOST_MISMATCH
    let home = common::test_home("update-dlhost");
    let net = FakeNet::default();
    let p = Payload::new("1.3.0", &bytes);
    net.serve_list(signed(&p.text(), &key));
    net.route(Host::GitHub, p.url.strip_prefix("https://github.com").unwrap(), Resp::Redirect(302, Some("https://evil.example/a.exe".into())));
    let h = start(&home, true, &net);
    check(&h);
    assert_eq!(install(&h, "1.3.0").problem, Some(Problem::Rejected(Reason::HostMismatch)));
    assert!(update_files(&home).is_empty());
    h.shutdown();
}

// ---------------------------------------------------------------- 거부 기록·24시간·연속 안내·최고 버전

/// AC-32 표: 경우마다 설치 단계 0(설치 파일 요청 0·updates 폴더 비어 있음) + `update_rejected` 1행.
#[test]
fn every_rejection_records_reason_and_never_reaches_install() {
    let key = test_key("test");
    let good = Payload::new("1.3.0", b"x").text();
    let sig = sign_raw(&key, &pcdeck_core::update::manifest::signed_message(good.as_bytes()));
    let mut bad_sig = sig.clone();
    bad_sig[10] ^= 0x80;
    let mut old_os = Payload::new("1.3.0", b"x");
    old_os.min_os_build = "99999".into();
    let list = source().list_path();
    let cases: Vec<(&str, Resp, Reason, &str)> = vec![
        ("변조 payload", Resp::Ok(outer(good.replace("막대", "막데").as_bytes(), &sig)), Reason::SignatureInvalid, ""),
        ("변조 서명", Resp::Ok(outer(good.as_bytes(), &bad_sig)), Reason::SignatureInvalid, ""),
        ("DER 서명", Resp::Ok(outer(good.as_bytes(), &to_der(&sig))), Reason::SignatureInvalid, ""),
        ("다른 키", Resp::Ok(signed(&good, &test_key("other"))), Reason::SignatureInvalid, ""),
        ("낮은 버전", Resp::Ok(signed(&Payload::new("1.1.0", b"x").text(), &key)), Reason::Downgrade, "1.1.0"),
        ("OS 빌드", Resp::Ok(signed(&old_os.text(), &key)), Reason::OsTooOld, "1.3.0"),
        ("목록 크기 초과", Resp::Stream(64 * 1024 + 1), Reason::SignatureInvalid, ""),
        ("호스트 밖 //evil", Resp::Redirect(302, Some("//evil.example/x".into())), Reason::HostMismatch, ""),
        ("호스트 밖 @", Resp::Redirect(302, Some("https://github.com@evil.example/".into())), Reason::HostMismatch, ""),
        ("호스트 밖 끝 점", Resp::Redirect(302, Some("https://github.com./x".into())), Reason::HostMismatch, ""),
        ("호스트 밖 포트", Resp::Redirect(302, Some("https://github.com:8443/x".into())), Reason::HostMismatch, ""),
        ("연결 실패", Resp::Fail, Reason::Network, ""),
    ];
    for (name, resp, reason, version) in cases {
        let home = common::test_home("update-reject");
        let net = FakeNet::default();
        net.route(Host::GitHub, &list, resp);
        let h = start(&home, true, &net);
        let st = check(&h);
        assert_eq!((st.state, st.problem), (State::Failed, Some(Problem::Rejected(reason))), "{name}");
        assert_eq!(st.reason_ko(), Some(reason.text_ko()), "{name}");
        assert_eq!(st.offered, None, "{name}: 제안 없음");
        assert_eq!(h.install("1.3.0"), InstallRequest::NotOffered, "{name}: 설치 단계로 가지 않음");
        std::thread::sleep(std::time::Duration::from_millis(30));
        assert!(net.calls().iter().all(|(_, p)| !p.contains("pcdeck-setup-")), "{name}: 설치 파일 요청 0");
        assert!(update_files(&home).is_empty(), "{name}");
        assert_eq!(rejections(&home), vec![(reason.code().to_owned(), version.to_owned())], "{name}");
        h.shutdown();
    }
}

#[test]
fn same_reason_and_version_is_recorded_once_per_day_and_streak_notice_after_three() {
    let home = common::test_home("update-dedupe");
    let net = FakeNet::default();
    net.route(Host::GitHub, &source().list_path(), Resp::Fail);
    let h = start(&home, true, &net);
    let st = check(&h);
    assert_eq!(st.notice_ko, None);
    check(&h);
    let st = check(&h);
    assert_eq!(st.notice_ko, Some(text::STREAK), "같은 사유 3번 연속 = 직접 받기 안내");
    assert_eq!(rejections(&home).len(), 1, "같은 사유·같은 버전(빈 값)은 24시간에 1행");
    // 다른 사유가 끼면 연속이 끊긴다, 다른 (사유, 버전) 은 새 행
    net.serve_list(signed(&Payload::new("1.1.0", b"x").text(), &test_key("test")));
    let st = check(&h);
    assert_eq!((st.problem, st.notice_ko), (Some(Problem::Rejected(Reason::Downgrade)), None));
    net.serve_list(signed(&Payload::new("1.0.0", b"x").text(), &test_key("test")));
    check(&h);
    check(&h);
    assert_eq!(
        rejections(&home),
        vec![("NETWORK".into(), "".into()), ("DOWNGRADE".into(), "1.1.0".into()), ("DOWNGRADE".into(), "1.0.0".into())]
    );
    // 성공하면 안내가 사라진다(래치 아님)
    net.serve_list(signed(&Payload::new("1.3.0", b"x").text(), &test_key("test")));
    let st = check(&h);
    assert_eq!((st.state, st.notice_ko), (State::Available, None));
    h.shutdown();
    // 24시간 창: 25시간 전 행만 있으면 다시 적는다
    let db = Database::open(&home, "0.1.0-test", 1_000).unwrap();
    db.conn().execute("UPDATE event_log SET ts_ms = ts_ms - 25 * 3600 * 1000 WHERE kind = 'update_rejected'", []).unwrap();
    assert!(pcdeck_core::update::record::reject(db.conn(), Reason::Network, None, pcdeck_core::now_ms()).unwrap());
    assert!(!pcdeck_core::update::record::reject(db.conn(), Reason::Network, None, pcdeck_core::now_ms()).unwrap());
}

#[test]
fn remembered_highest_version_blocks_rollback_lists() {
    let home = common::test_home("update-highest");
    let net = FakeNet::default();
    let key = test_key("test");
    net.serve_list(signed(&Payload::new("1.4.0", b"x").text(), &key));
    let h = start(&home, true, &net);
    assert_eq!(check(&h).offered, Some(Version(1, 4, 0)));
    assert_eq!(highest(&home).as_deref(), Some("1.4.0"));
    // 옛 목록(1.3.0 > 현재 1.2.0 이지만 기억한 1.4.0 보다 낮음)
    net.serve_list(signed(&Payload::new("1.3.0", b"x").text(), &key));
    let st = check(&h);
    assert_eq!((st.state, st.problem, st.offered), (State::Failed, Some(Problem::Rejected(Reason::Downgrade)), None));
    // 현재 버전 목록도(최고가 더 높으니) 되돌리기
    net.serve_list(signed(&Payload::new("1.2.0", b"x").text(), &key));
    assert_eq!(check(&h).problem, Some(Problem::Rejected(Reason::Downgrade)));
    assert_eq!(highest(&home).as_deref(), Some("1.4.0"), "내려가지 않는다");
    assert_eq!(rejections(&home), vec![("DOWNGRADE".into(), "1.3.0".into()), ("DOWNGRADE".into(), "1.2.0".into())]);
    h.shutdown();
    // 다시 시작해도 기억한다(DB 내부 키)
    let h = start(&home, true, &net);
    net.serve_list(signed(&Payload::new("1.3.5", b"x").text(), &key));
    assert_eq!(check(&h).problem, Some(Problem::Rejected(Reason::Downgrade)));
    h.shutdown();
}

/// 보안 검토 발견 4: "검증 통과 최고 버전" 을 읽을 DB 를 못 열면 바닥을 현재 버전으로 낮춰 계속하지 않는다 — 요청 0 으로 이번 확인을
/// 건너뛰고 상태 = 실패(`Problem::Record`). 롤백 목록(기억한 1.4.0 보다 낮은 1.3.0)이 제안으로 새지 않는다. DB 가 다시 열리면 평소대로(래치 아님).
#[test]
fn unreadable_record_skips_the_check_with_zero_requests_and_recovers() {
    let home = common::test_home("update-record-fail");
    let net = FakeNet::default();
    let key = test_key("test");
    net.serve_list(signed(&Payload::new("1.4.0", b"x").text(), &key));
    let h = start(&home, true, &net);
    assert_eq!(check(&h).offered, Some(Version(1, 4, 0)));
    assert_eq!(highest(&home).as_deref(), Some("1.4.0"));
    // 정상 확인이 끝나 서비스·시험 어느 쪽도 DB 를 쥐고 있지 않다 — DB 파일을 DB 가 아닌 바이트로 바꾼다(열기 실패 주입)
    let db_path = home.db_path();
    let good = std::fs::read(&db_path).unwrap();
    std::fs::write(&db_path, vec![b'x'; 4096]).unwrap();
    // 기억한 최고(1.4.0)보다 낮은 옛 목록 — DB 를 읽지 못한 채 현재(1.2.0) 바닥으로 확인했다면 1.3.0 이 제안으로 새 나왔다
    net.serve_list(signed(&Payload::new("1.3.0", b"x").text(), &key));
    let (calls, requests) = (net.call_count(), h.requests());
    assert_eq!(h.check_now(), CheckRequest::Started);
    assert!(wait_until(10_000, || h.status().problem == Some(Problem::Record)), "기록을 못 읽은 실패 상태가 되어야 함");
    let st = settle(&h);
    assert_eq!((st.state, st.problem, st.offered), (State::Failed, Some(Problem::Record), None), "{st:?}");
    assert_eq!(st.problem.unwrap().text_ko(), text::RECORD);
    assert_eq!((net.call_count(), h.requests()), (calls, requests), "요청 0 — 목록도 받지 않았다");
    // 같은 거부 기록(`update_rejected`)이 아니다 — 거부 사유가 아님
    std::fs::write(&db_path, &good).unwrap();
    assert!(rejections(&home).is_empty());
    // DB 가 다시 열리면 다음 확인은 평소대로 — 기억한 1.4.0 이 살아 있어 옛 목록은 되돌리기로 거부
    let st = check(&h);
    assert_eq!((st.state, st.problem), (State::Failed, Some(Problem::Rejected(Reason::Downgrade))), "{st:?}");
    assert_eq!(highest(&home).as_deref(), Some("1.4.0"));
    h.shutdown();
}

#[test]
fn turning_off_mid_check_discards_result() {
    let home = common::test_home("update-offmid");
    let net = FakeNet::default();
    net.serve_list(signed(&Payload::new("1.3.0", b"x").text(), &test_key("test")));
    let h = start(&home, true, &net);
    assert_eq!(check(&h).state, State::Available);
    h.set_enabled(false);
    let st = h.status();
    assert_eq!((st.enabled, st.state, st.offered), (false, State::Idle, None), "끄면 제안을 버린다");
    assert_eq!(h.install("1.3.0"), InstallRequest::Off);
    h.shutdown();
}

#[test]
fn startup_cleanup_removes_old_and_part_files_only() {
    let home = common::test_home("update-cleanup");
    let dir = home.root().join("updates");
    std::fs::create_dir_all(&dir).unwrap();
    for name in ["pcdeck-setup-1.1.0.exe", "pcdeck-setup-1.2.0.exe", "pcdeck-setup-1.3.0.exe", "pcdeck-setup-1.3.0.exe.part", "notes.txt"] {
        std::fs::File::create(dir.join(name)).unwrap().write_all(b"x").unwrap();
    }
    let net = FakeNet::default();
    let h = start(&home, false, &net);
    assert!(wait_until(5_000, || update_files(&home).len() == 2));
    let mut left = update_files(&home);
    left.sort();
    assert_eq!(left, vec!["notes.txt".to_owned(), "pcdeck-setup-1.3.0.exe".to_owned()], "현재(1.2.0) 이하와 .part 만 지움");
    assert_eq!(net.call_count(), 0);
    h.shutdown();
}

// ---------------------------------------------------------------- 설정 키(IF-08)

#[test]
fn update_check_enabled_setting_registered_with_ack_and_internal_highest_key_is_read_only() {
    use pcdeck_core::settings::defs::{CONSUMER_UPDATE, DEFS, UPDATE_HIGHEST_KEY, def};
    let d = DEFS.iter().find(|d| d.key == "update_check_enabled").expect("DEFS 에 등록");
    assert_eq!((d.default, d.consumer, d.user_settable), ("1", CONSUMER_UPDATE, true));
    assert!((d.validate)("0").is_ok() && (d.validate)("1").is_ok() && (d.validate)("2").is_err());
    assert!(DEFS.iter().all(|d| d.key != UPDATE_HIGHEST_KEY), "내부 키는 설정 목록 밖");
    let hd = def(UPDATE_HIGHEST_KEY).unwrap();
    assert!(!hd.user_settable);
    assert!((hd.validate)("").is_ok() && (hd.validate)("1.4.0").is_ok() && (hd.validate)("1.4").is_err());

    let home = common::test_home("update-setting");
    let mut db = Database::open(&home, "0.1.0-test", 1_000).unwrap();
    assert!(pcdeck_core::update::read_enabled(db.conn()), "행이 없으면 기본 1 = 켬(F-D7)");
    store::set(db.conn(), "update_check_enabled", "0", 2_000).unwrap();
    assert!(!pcdeck_core::update::read_enabled(db.conn()));
    assert_eq!(pcdeck_core::update::ack_enabled(db.conn_mut(), false, 3_000).unwrap(), store::AckOutcome::Applied);
    assert!(matches!(store::set(db.conn(), UPDATE_HIGHEST_KEY, "9.9.9", 4_000), Err(store::SettingError::ReadOnlyKey)));
    let applied: Option<String> = db
        .conn()
        .query_row("SELECT applied_by FROM settings WHERE setting_key = 'update_check_enabled'", params![], |r| r.get(0))
        .unwrap();
    assert_eq!(applied.as_deref(), Some("update"));
}
