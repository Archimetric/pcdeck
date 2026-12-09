//! R7 S4 보안 검토 반영(SECURITY-REVIEW-S4) — S4-06 보내지 않는 WinHTTP 확인, S4-07 요청 사본 지우기·묶음 판별 순서, S4-09 꺼짐 시작,
//! S4-11 중단 표시와 탈출구, S4-14 깬 직후 재시도, S4-15 지우기 실패. 가짜 가져오기·시계는 이 파일에만(cargo 기능 `test-calendar`).
//! **실제 네트워크 요청 없음** — S4-06 확인은 핸들을 열고 옵션만 건 뒤 보내지 않고 닫는다(이름 풀이·연결은 보내기에서 일어난다 — 문서).
//! 시험 홈은 `%TEMP%\pcdeck-core-tests\` 아래 새 폴더, 끝나면(실패해도) 가드가 정리한다.

mod common;

use pcdeck_core::calendar::fetch::{self, FetchError, Fetcher};
use pcdeck_core::calendar::secret::{ADDRESS_FILE, AddressFile, KEYS_DIR};
use pcdeck_core::calendar::service::{CalendarClock, CalendarHandle, MARKER_FILE, ServiceOptions, State};
use pcdeck_core::calendar::url::{self, Address};
use pcdeck_core::home::{DataHome, MapEnv, ProtectedRoots, RunMode};
use pcdeck_core::ipc::calendar::{CalendarCommand, CalendarRequest};
use pcdeck_core::ipc::request::{Args, decode_envelope};
use pcdeck_core::ipc::{ClaudeRequest, PeersRequest, StorageRequest};
use pcdeck_core::json::{Object, Value};
use pcdeck_core::modes::schedule::LocalDateTime;
use std::path::PathBuf;
use std::sync::atomic::{AtomicI64, AtomicU64, Ordering};
use std::sync::mpsc::{Receiver, Sender};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

const ADDR: &str = "https://calendar.google.com/calendar/ical/example%40example.invalid/private-0000/basic.ics";
const MIN: i64 = 60_000;

struct Home {
    home: DataHome,
    _dir: common::TestDir,
}

fn home(name: &str) -> Home {
    let dir = common::fresh_guard(name);
    let env = MapEnv::default().with("PCDECK_HOME", dir.path().as_os_str());
    let home = DataHome::resolve(RunMode::Test, &env, ProtectedRoots::from_os().unwrap()).unwrap();
    Home { home, _dir: dir }
}

fn wait_until(what: &str, mut f: impl FnMut() -> bool) {
    let t = Instant::now();
    while !f() {
        assert!(t.elapsed() < Duration::from_secs(20), "기다림 시간 초과: {what}");
        std::thread::sleep(Duration::from_millis(2));
    }
}

fn settle() {
    std::thread::sleep(Duration::from_millis(120));
}

struct FakeClock {
    utc: AtomicI64,
    mono: AtomicU64,
}

impl FakeClock {
    fn new() -> Arc<FakeClock> {
        let utc = LocalDateTime::ymd_hms(2026, 11, 19, 3, 0, 0).unwrap().local_seconds() * 1000;
        Arc::new(FakeClock { utc: AtomicI64::new(utc), mono: AtomicU64::new(1_000_000) })
    }
    fn advance(&self, ms: i64) {
        self.utc.fetch_add(ms, Ordering::SeqCst);
        self.mono.fetch_add(ms as u64, Ordering::SeqCst);
    }
}

impl CalendarClock for FakeClock {
    fn utc_ms(&self) -> i64 {
        self.utc.load(Ordering::SeqCst)
    }
    fn mono_ms(&self) -> u64 {
        self.mono.load(Ordering::SeqCst)
    }
    fn local_now(&self) -> LocalDateTime {
        LocalDateTime::from_local_seconds(self.utc_ms() / 1000).unwrap()
    }
}

#[derive(Default)]
struct Inner {
    default: Option<Result<Vec<u8>, FetchError>>,
    block: Option<Receiver<()>>,
    entered: Option<Sender<()>>,
}

#[derive(Clone, Default)]
struct Script(Arc<Mutex<Inner>>);

struct Fake(Script);

impl Fetcher for Fake {
    fn fetch(&mut self, _a: &Address) -> Result<Vec<u8>, FetchError> {
        let (block, entered) = {
            let mut g = self.0.0.lock().unwrap();
            (g.block.take(), g.entered.take())
        };
        if let Some(tx) = entered {
            let _ = tx.send(());
        }
        if let Some(rx) = block {
            let _ = rx.recv();
        }
        self.0.0.lock().unwrap().default.clone().unwrap_or(Err(FetchError::Network(1)))
    }
}

fn ics() -> Vec<u8> {
    b"BEGIN:VCALENDAR\r\nBEGIN:VEVENT\r\nUID:x\r\nSUMMARY:t\r\nDTSTART:20261119T050000Z\r\nEND:VEVENT\r\nEND:VCALENDAR\r\n".to_vec()
}

fn marker_path(h: &DataHome) -> PathBuf {
    h.root().join("run").join(MARKER_FILE)
}

fn start(h: &DataHome, enabled: bool, script: &Script, clock: &Arc<FakeClock>) -> CalendarHandle {
    CalendarHandle::start_injected(h, enabled, Box::new(Fake(script.clone())), clock.clone(), "Asia/Seoul", ServiceOptions::default(), || {})
        .unwrap()
}

fn save(h: &DataHome) {
    AddressFile::new(h).unwrap().save(&url::check(ADDR).unwrap()).unwrap();
}

// ---------------- S4-06 ----------------

/// 세션·연결·요청 핸들을 열고 운영과 같은 함수로 옵션(직접 연결·넘김 never·쿠키/인증 끔·자동 로그온 HIGH·TLS·재시도·시간 제한)을
/// 모두 건 뒤 **보내지 않고** 닫는다 — OS 가 옵션을 받아들이는지 확인. 네트워크 요청 0.
#[test]
fn s4_06_winhttp_handles_and_options_are_accepted_without_sending() {
    let before = fetch::sessions_opened();
    assert_eq!(fetch::probe_setup(), Ok(()));
    assert_eq!(fetch::sessions_opened(), before + 1);
    // S4-05: 직접 연결만 — 자동 프록시 형식을 쓰지 않는다(소스 대조)
    let src = std::fs::read_to_string(concat!(env!("CARGO_MANIFEST_DIR"), "/src/calendar/fetch.rs")).unwrap();
    let code: String = src.lines().filter(|l| !l.trim_start().starts_with("//")).collect::<Vec<_>>().join("\n");
    assert!(code.contains("WINHTTP_ACCESS_TYPE_NO_PROXY") && !code.contains("AUTOMATIC_PROXY") && !code.contains("DEFAULT_PROXY"));
}

// ---------------- S4-07 ----------------

#[test]
fn s4_07_other_families_and_parsed_args_are_wiped() {
    // 묶음 판별: 봉투를 한 번만 풀고 이름으로 고른다 — 캘린더가 아니면 `Ok(None)`(인자는 버릴 때 지워짐)
    let set = format!(r#"{{"v":1,"id":3,"cmd":"calendar.set_address","args":{{"address":"{ADDR}"}}}}"#);
    let (id, cmd, args) = decode_envelope(&set).unwrap();
    assert!(PeersRequest::from_parts(id, &cmd, args.clone()).unwrap().is_none());
    let req = CalendarRequest::from_parts(id, &cmd, args).unwrap().unwrap();
    assert!(matches!(req.command, CalendarCommand::SetAddress { .. }));
    // 페어링 코드가 든 요청은 캘린더 해석기가 버린다
    let (id, cmd, args) = decode_envelope(r#"{"v":1,"id":4,"cmd":"pairing.enter_code","args":{"code":"012345"}}"#).unwrap();
    assert!(CalendarRequest::from_parts(id, &cmd, args).unwrap().is_none());
    // 다른 해석기들도 주소 요청을 `Ok(None)` 으로 돌려보낸다(사본은 `Args` 가 지운다)
    assert!(PeersRequest::decode(&set).unwrap().is_none());
    assert!(StorageRequest::decode(&set).unwrap().is_none());
    assert!(ClaudeRequest::decode(&set).unwrap().is_none());
    // `Args` 는 글자 값을 0 으로 덮는다(키는 그대로)
    let mut o = Object::new();
    o.insert("address".into(), Value::from(ADDR));
    o.insert("n".into(), Value::from(7i64));
    let mut a = Args(o);
    a.wipe();
    let s = pcdeck_core::json::to_string(&Value::Object(a.0.clone()));
    assert!(s.contains("\"address\":\"\"") && s.contains("\"n\":7") && !s.contains("example"), "{s}");
    // 봉투 오류(모르는 필드)여도 실패로 돌아가고 인자는 남기지 않는다(값은 지운 뒤 버림 — 오류 문구에 주소 없음)
    let e = decode_envelope(&format!(r#"{{"v":1,"id":5,"cmd":"calendar.set_address","x":1,"args":{{"address":"{ADDR}"}}}}"#)).unwrap_err();
    assert!(!e.error.message_ko.contains("example"));
}

// ---------------- S4-09 ----------------

#[test]
fn s4_09_disabled_start_does_not_decrypt_the_address() {
    let h = home("s4sec-disabled");
    save(&h.home);
    // 덩어리를 망가뜨려도 꺼진 채 시작하면 풀지 않으므로 "읽을 수 없음" 이 아니다(파일이 비었는지만 본다)
    let path = h.home.root().join(KEYS_DIR).join(ADDRESS_FILE);
    let mut blob = std::fs::read(&path).unwrap();
    let mid = blob.len() / 2;
    blob[mid] ^= 0x55;
    std::fs::write(&path, &blob).unwrap();
    let clock = FakeClock::new();
    let script = Script::default();
    let handle = start(&h.home, false, &script, &clock);
    let st = handle.status();
    assert_eq!((st.state, st.has_address), (State::Off, true));
    // 켜고 요청할 때 풀어 본다 → 읽을 수 없음, 요청 0
    handle.set_enabled(true);
    clock.advance(30_000);
    handle.nudge();
    wait_until("읽을 수 없음", || handle.status().state == State::Unreadable);
    assert_eq!(handle.requests(), 0);
    handle.shutdown();
}

// ---------------- S4-11 ----------------

/// 표시가 "읽는 중" 인가(없거나 0 바이트면 아님).
fn marker_set(h: &DataHome) -> bool {
    std::fs::read(marker_path(h)).is_ok_and(|b| b == b"1")
}

/// 표시는 해석·오늘 계산 구간에만 건다(CTO 결정 [위임]) — 받는 중(네트워크 대기)에 앱이 끝나도(전원 차단 흉내 = 그 순간의 파일 상태로
/// 다시 시작) 다음 시작의 자동 읽기는 멈추지 않는다. 해석·오늘 계산이 끝나면 표시는 0 바이트.
#[test]
fn s4_11_marker_is_not_set_while_fetching_and_cleared_after_parsing() {
    let h = home("s4sec-marker");
    save(&h.home);
    let clock = FakeClock::new();
    let script = Script::default();
    let (release, block) = std::sync::mpsc::channel();
    let (entered_tx, entered) = std::sync::mpsc::channel();
    {
        let mut g = script.0.lock().unwrap();
        g.block = Some(block);
        g.entered = Some(entered_tx);
        g.default = Some(Ok(ics()));
    }
    let handle = start(&h.home, true, &script, &clock);
    clock.advance(30_000);
    handle.nudge();
    entered.recv_timeout(Duration::from_secs(5)).unwrap();
    assert!(!marker_set(&h.home), "받는 동안(네트워크 대기)은 표시하지 않는다");
    // 이 순간 앱이 끝났다고 보고(그때의 파일 그대로) 다시 시작 — 중단 상태가 아니고 30초 뒤 자동으로 읽는다
    let script2 = Script::default();
    script2.0.lock().unwrap().default = Some(Ok(ics()));
    let clock2 = FakeClock::new();
    let again = start(&h.home, true, &script2, &clock2);
    assert_eq!(again.status().state, State::Checking);
    clock2.advance(30_000);
    again.nudge();
    wait_until("다시 시작 뒤 자동 읽기", || again.requests() == 1 && again.status().state == State::Connected);
    again.shutdown();
    // 처음 손잡이도 받기를 끝내고 해석·오늘 계산을 마치면 표시는 0 바이트
    release.send(()).unwrap();
    wait_until("연결", || handle.status().state == State::Connected);
    assert_eq!(std::fs::metadata(marker_path(&h.home)).unwrap().len(), 0, "해석·오늘 계산이 끝나면 0 바이트");
    handle.shutdown();
}

#[test]
fn s4_11_leftover_marker_pauses_automatic_reads_until_refresh_or_resave() {
    for escape in ["refresh", "resave"] {
        let h = home("s4sec-interrupted");
        save(&h.home);
        std::fs::create_dir_all(h.home.root().join("run")).unwrap();
        std::fs::write(marker_path(&h.home), b"1").unwrap(); // 지난번 읽는 중에 끝났다
        let clock = FakeClock::new();
        let script = Script::default();
        script.0.lock().unwrap().default = Some(Ok(ics()));
        let handle = start(&h.home, true, &script, &clock);
        let st = handle.status();
        assert_eq!(st.state, State::Interrupted);
        assert_eq!(st.line_ko(), "지난번 일정 읽기가 끝나지 않았습니다 — [지금 새로 고침]을 누르면 다시 시도합니다");
        for _ in 0..8 {
            clock.advance(60 * MIN);
            handle.nudge();
        }
        settle();
        assert_eq!(handle.requests(), 0, "자동 읽기 쉼");
        match escape {
            "refresh" => assert!(handle.refresh()),
            _ => {
                let mut a = ADDR.to_owned();
                handle.set_address(&mut a).unwrap();
            }
        }
        assert_eq!(std::fs::metadata(marker_path(&h.home)).unwrap().len(), 0, "{escape}: 표시를 지움");
        wait_until("다시 읽음", || handle.requests() == 1 && handle.status().state == State::Connected);
        handle.shutdown();
    }
}

#[test]
fn s4_11_shutdown_while_reading_is_not_treated_as_a_crash() {
    let h = home("s4sec-shutdown");
    save(&h.home);
    let clock = FakeClock::new();
    let script = Script::default();
    let (release, block) = std::sync::mpsc::channel();
    let (entered_tx, entered) = std::sync::mpsc::channel();
    {
        let mut g = script.0.lock().unwrap();
        g.block = Some(block);
        g.entered = Some(entered_tx);
        g.default = Some(Ok(ics()));
    }
    let handle = start(&h.home, true, &script, &clock);
    clock.advance(30_000);
    handle.nudge();
    entered.recv_timeout(Duration::from_secs(5)).unwrap();
    assert!(!marker_set(&h.home), "받는 중에는 표시 없음");
    handle.shutdown(); // 3초 기다리고 스레드를 놓는다
    assert!(!marker_set(&h.home), "정상 종료 뒤에도 표시 없음");
    let again = start(&h.home, true, &Script::default(), &clock);
    assert_eq!(again.status().state, State::Checking, "다음 시작은 중단 상태가 아니다");
    again.shutdown();
    let _ = release.send(()); // 놓인 스레드를 끝낸다
}

/// S4b-01: 받기가 끝났을 때 이미 종료 중이거나(손잡이가 스레드를 놓음) 세대가 바뀌었으면(주소 지움) 해석하지 않는다 — 읽는 중 표시
/// 파일을 아예 만들지 않는다(예전에는 늦게 온 응답을 해석하며 표시를 썼다).
#[test]
fn s4b_01_late_response_after_shutdown_or_clear_is_not_parsed() {
    for case in ["shutdown", "clear"] {
        let h = home("s4sec-late");
        save(&h.home);
        let clock = FakeClock::new();
        let script = Script::default();
        let (release, block) = std::sync::mpsc::channel();
        let (entered_tx, entered) = std::sync::mpsc::channel();
        {
            let mut g = script.0.lock().unwrap();
            g.block = Some(block);
            g.entered = Some(entered_tx);
            g.default = Some(Ok(ics()));
        }
        let handle = start(&h.home, true, &script, &clock);
        clock.advance(30_000);
        handle.nudge();
        entered.recv_timeout(Duration::from_secs(5)).unwrap();
        match case {
            "shutdown" => {
                handle.shutdown(); // 3초 기다리고 받는 중인 스레드를 놓는다
                release.send(()).unwrap(); // 그 뒤에 응답이 도착
                settle();
            }
            _ => {
                assert!(handle.clear_address().unwrap());
                release.send(()).unwrap();
                settle();
                assert_eq!(handle.status().state, State::NoAddress);
                assert!(handle.snapshot().items.is_empty());
                handle.shutdown();
            }
        }
        assert!(!marker_path(&h.home).exists(), "{case}: 해석하지 않았으므로 읽는 중 표시 파일이 없다");
    }
}

/// S4-15 잔여: 지우기에 실패한 뒤 앱이 켬 설정을 꺼도 "꺼짐·주소 없음" 이 아니라 "지우지 못했습니다"·`has_address` 참 — [지우기] 를
/// 다시 누를 수 있다. 잠금을 풀고 다시 지우면 성공하고, 그동안 요청은 0.
#[test]
fn s4_15_clear_failure_survives_disable_and_can_be_retried() {
    use std::os::windows::fs::OpenOptionsExt;
    let h = home("s4sec-clearfail-off");
    save(&h.home);
    let clock = FakeClock::new();
    let script = Script::default();
    script.0.lock().unwrap().default = Some(Ok(ics()));
    let handle = start(&h.home, true, &script, &clock);
    clock.advance(30_000);
    handle.nudge();
    wait_until("연결", || handle.status().state == State::Connected);
    let n = handle.requests();
    let path = h.home.root().join(KEYS_DIR).join(ADDRESS_FILE);
    let lockf = std::fs::OpenOptions::new().read(true).share_mode(0).open(&path).unwrap();
    assert!(handle.clear_address().is_err());
    handle.set_enabled(false); // 앱이 지우기 실패 뒤 켬 설정을 끈다
    let st = handle.status();
    assert_eq!((st.state, st.has_address, st.enabled), (State::ClearFailed, true, false));
    assert_eq!(st.line_ko(), "주소를 지우지 못했습니다 — [지우기]를 다시 누르세요");
    for _ in 0..4 {
        clock.advance(60 * MIN);
        handle.nudge();
    }
    settle();
    assert_eq!(handle.requests(), n);
    drop(lockf);
    assert!(handle.clear_address().unwrap(), "다시 지우기 성공");
    let st = handle.status();
    assert_eq!((st.state, st.has_address), (State::Off, false));
    assert_eq!(std::fs::metadata(&path).unwrap().len(), 0);
    assert_eq!(handle.requests(), n, "요청 0");
    handle.shutdown();
}

// ---------------- S4-14 ----------------

#[test]
fn s4_14_connection_failure_right_after_resume_retries_in_a_minute_once() {
    let h = home("s4sec-resume");
    save(&h.home);
    let clock = FakeClock::new();
    let script = Script::default();
    script.0.lock().unwrap().default = Some(Err(FetchError::Network(12007)));
    let handle = start(&h.home, true, &script, &clock);
    handle.resumed();
    clock.advance(30_000);
    handle.nudge();
    wait_until("첫 실패", || handle.requests() == 1 && handle.status().state == State::Failed);
    assert_eq!(handle.status().next_retry_min, Some(1), "깬 직후 실패 → 1분: {:?}", handle.status());
    clock.advance(MIN);
    handle.nudge();
    // 짧은 재시도 한 번은 실패 수에 세지 않는다 → 두 번째 실패는 첫 간격(15분)
    wait_until("두 번째는 평소 간격", || handle.requests() == 2 && handle.status().next_retry_min == Some(15));
    // 깬 지 2분이 지난 뒤의 실패는 짧은 재시도 없음 — 다시 깨면 한 번 더 생긴다
    handle.resumed();
    assert!(handle.refresh());
    clock.advance(10_000);
    handle.nudge();
    wait_until("새로 고침 실패 → 1분", || handle.requests() == 3 && handle.status().next_retry_min == Some(1));
    handle.shutdown();
}

// ---------------- S4-15 ----------------

#[test]
fn s4_15_clear_failure_is_visible_and_stops_requests() {
    use std::os::windows::fs::OpenOptionsExt;
    let h = home("s4sec-clearfail");
    save(&h.home);
    let clock = FakeClock::new();
    let script = Script::default();
    script.0.lock().unwrap().default = Some(Ok(ics()));
    let handle = start(&h.home, true, &script, &clock);
    clock.advance(30_000);
    handle.nudge();
    wait_until("연결", || handle.status().state == State::Connected);
    // 주소 파일을 공유 없이 열어 쓰기를 막는다
    let path = h.home.root().join(KEYS_DIR).join(ADDRESS_FILE);
    let lockf = std::fs::OpenOptions::new().read(true).share_mode(0).open(&path).unwrap();
    assert!(handle.clear_address().is_err());
    let st = handle.status();
    assert_eq!(st.state, State::ClearFailed);
    assert_eq!(st.line_ko(), "주소를 지우지 못했습니다 — [지우기]를 다시 누르세요");
    assert!(!handle.refresh());
    let n = handle.requests();
    for _ in 0..4 {
        clock.advance(60 * MIN);
        handle.nudge();
    }
    settle();
    assert_eq!(handle.requests(), n, "지우지 못해도 이번 실행은 요청 0");
    drop(lockf);
    assert!(handle.clear_address().unwrap());
    assert_eq!(handle.status().state, State::NoAddress);
    assert_eq!(std::fs::metadata(&path).unwrap().len(), 0);
    handle.shutdown();
}
