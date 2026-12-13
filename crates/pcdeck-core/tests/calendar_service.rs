//! R7 S4 — 주소 보관(DPAPI·ACL·지우기), 작업 스레드(주기·실패 간격·탈출구·끔/지움 뒤 요청 0·진행 중 결과 버림·자정 재계산),
//! IF-09 `calendar.*`, 카나리(주소·제목이 DB 본체·WAL·`event_log`·홈의 어떤 파일·IF-09 응답에도 없음). SPEC-R7 §4.7 5~7.
//!
//! 가짜 가져오기·가짜 시계는 이 파일에만 있고, 그것을 넣는 생성자(`start_injected`)는 cargo 기능 `test-calendar` 로만 열린다(release
//! 결과물에 없음). **실제 네트워크 요청 없음** — 실제 가져오기는 맨 아래 `#[ignore]` 시험이 "검사에서 떨어지는 주소" 로만 부른다.
//! 시험 홈은 `%TEMP%\pcdeck-core-tests\` 아래 새 폴더이고 끝나면(실패해도) 가드가 정리한다(R-018). 주소는 지어낸 가짜다.

mod common;

use pcdeck_core::calendar::fetch::{self, FetchError, Fetcher};
use pcdeck_core::calendar::secret::{ADDRESS_FILE, AddressFile, KEYS_DIR, Loaded};
use pcdeck_core::calendar::service::{CalendarClock, CalendarHandle, ServiceOptions, State};
use pcdeck_core::calendar::url::{self, Address, reject_ko};
use pcdeck_core::calendar::{self as cal, ENABLED_KEY};
use pcdeck_core::claude::receiver::sec;
use pcdeck_core::db::Database;
use pcdeck_core::home::{DataHome, MapEnv, ProtectedRoots, RunMode};
use pcdeck_core::ipc::calendar::{self as ipc_cal, CalendarRequest};
use pcdeck_core::ipc::{Payload, Response};
use pcdeck_core::modes::schedule::LocalDateTime;
use pcdeck_core::settings::defs::CONSUMER_CALENDAR;
use pcdeck_core::settings::store as settings_store;
use std::collections::VecDeque;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicI64, AtomicU64, Ordering};
use std::sync::mpsc::{Receiver, Sender};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};
use windows::Win32::Foundation::{HLOCAL, LocalFree};
use windows::Win32::Security::Authorization::{ConvertSecurityDescriptorToStringSecurityDescriptorW, SDDL_REVISION_1};
use windows::Win32::Security::{DACL_SECURITY_INFORMATION, GetFileSecurityW, PSECURITY_DESCRIPTOR};
use windows::core::{HSTRING, PWSTR};

const ADDR: &str = "https://calendar.google.com/calendar/ical/example%40example.invalid/private-0000/basic.ics";
const ADDR2: &str = "https://calendar.google.com/calendar/ical/other%40example.invalid/private-1111/basic.ics";
const MIN: i64 = 60_000;

// ---------------- 도우미 ----------------

struct Home {
    home: DataHome,
    dir: common::TestDir,
}

fn home(name: &str) -> Home {
    let dir = common::fresh_guard(name);
    let env = MapEnv::default().with("PCDECK_HOME", dir.path().as_os_str());
    let home = DataHome::resolve(RunMode::Test, &env, ProtectedRoots::from_os().unwrap()).unwrap();
    Home { home, dir }
}

fn contains(hay: &[u8], needle: &[u8]) -> bool {
    !needle.is_empty() && hay.windows(needle.len()).any(|w| w == needle)
}

fn utf16(s: &str) -> Vec<u8> {
    s.encode_utf16().flat_map(u16::to_le_bytes).collect()
}

fn files_under(root: &Path) -> Vec<PathBuf> {
    let mut out = Vec::new();
    let mut stack = vec![root.to_path_buf()];
    while let Some(d) = stack.pop() {
        for e in std::fs::read_dir(&d).unwrap() {
            let p = e.unwrap().path();
            if p.is_dir() { stack.push(p) } else { out.push(p) }
        }
    }
    out
}

fn wait_until(what: &str, mut f: impl FnMut() -> bool) {
    let t = Instant::now();
    while !f() {
        assert!(t.elapsed() < Duration::from_secs(20), "기다림 시간 초과: {what}");
        std::thread::sleep(Duration::from_millis(2));
    }
}

/// 작업 스레드가 깨어나 한 바퀴 돌 시간(요청이 **없어야** 하는 확인용).
fn settle() {
    std::thread::sleep(Duration::from_millis(120));
}

fn dacl_sddl(path: &Path) -> String {
    let wide = HSTRING::from(path.as_os_str());
    let mut need = 0u32;
    let _ = unsafe { GetFileSecurityW(&wide, DACL_SECURITY_INFORMATION.0, None, 0, &mut need) };
    assert!(need > 0);
    let mut buf = vec![0u64; (need as usize).div_ceil(8)];
    let sd = PSECURITY_DESCRIPTOR(buf.as_mut_ptr().cast());
    unsafe { GetFileSecurityW(&wide, DACL_SECURITY_INFORMATION.0, Some(sd), need, &mut need) }.ok().unwrap();
    let mut text = PWSTR::null();
    unsafe { ConvertSecurityDescriptorToStringSecurityDescriptorW(sd, SDDL_REVISION_1, DACL_SECURITY_INFORMATION, &mut text, None) }
        .unwrap();
    let s = unsafe { text.to_string() }.unwrap();
    unsafe {
        let _ = LocalFree(Some(HLOCAL(text.0.cast())));
    }
    s
}

/// 가짜 시계: UTC·단조를 함께 옮긴다. ICU 가 없을 때의 현지 = UTC.
struct FakeClock {
    utc: AtomicI64,
    mono: AtomicU64,
}

impl FakeClock {
    fn new(utc: i64) -> Arc<FakeClock> {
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

fn utc_of(y: i32, mo: u8, d: u8, h: u8, mi: u8) -> i64 {
    LocalDateTime::ymd_hms(y, mo, d, h, mi, 0).unwrap().local_seconds() * 1000
}

/// 가짜 가져오기 대본.
#[derive(Default)]
struct Inner {
    calls: u64,
    responses: VecDeque<Result<Vec<u8>, FetchError>>,
    default: Option<Result<Vec<u8>, FetchError>>,
    block: Option<Receiver<()>>,
    entered: Option<Sender<()>>,
    addresses: Vec<String>,
}

#[derive(Clone, Default)]
struct Script(Arc<Mutex<Inner>>);

impl Script {
    fn calls(&self) -> u64 {
        self.0.lock().unwrap().calls
    }
    fn always(&self, r: Result<Vec<u8>, FetchError>) {
        self.0.lock().unwrap().default = Some(r);
    }
    fn then(&self, r: Result<Vec<u8>, FetchError>) {
        self.0.lock().unwrap().responses.push_back(r);
    }
}

struct Fake(Script);

impl Fetcher for Fake {
    fn fetch(&mut self, a: &Address) -> Result<Vec<u8>, FetchError> {
        let (block, entered) = {
            let mut g = self.0.0.lock().unwrap();
            g.calls += 1;
            g.addresses.push(a.expose().to_owned());
            (g.block.take(), g.entered.take())
        };
        if let Some(tx) = entered {
            let _ = tx.send(());
        }
        if let Some(rx) = block {
            let _ = rx.recv();
        }
        let mut g = self.0.0.lock().unwrap();
        g.responses.pop_front().or_else(|| g.default.clone()).unwrap_or(Err(FetchError::Network(1)))
    }
}

fn ics_one(title: &str, dtstart_utc: &str) -> Vec<u8> {
    format!(
        "BEGIN:VCALENDAR\r\nVERSION:2.0\r\nBEGIN:VEVENT\r\nUID:x@example.invalid\r\nSUMMARY:{title}\r\nDTSTART:{dtstart_utc}\r\nDURATION:PT1H\r\nEND:VEVENT\r\nEND:VCALENDAR\r\n"
    )
    .into_bytes()
}

fn weekly_class() -> Vec<u8> {
    let p = format!("{}/tests/fixtures/calendar/weekly_class.ics", env!("CARGO_MANIFEST_DIR"));
    std::fs::read_to_string(p).unwrap().replace('\n', "\r\n").into_bytes()
}

fn save_address(h: &DataHome, a: &str) {
    AddressFile::new(h).unwrap().save(&url::check(a).unwrap()).unwrap();
}

struct Svc {
    handle: CalendarHandle,
    clock: Arc<FakeClock>,
    script: Script,
    _home: Home,
}

fn svc(name: &str, enabled: bool, with_address: bool, utc: i64) -> Svc {
    let h = home(name);
    if with_address {
        save_address(&h.home, ADDR);
    }
    let clock = FakeClock::new(utc);
    let script = Script::default();
    let handle = CalendarHandle::start_injected(
        &h.home,
        enabled,
        Box::new(Fake(script.clone())),
        clock.clone(),
        "Asia/Seoul",
        ServiceOptions::default(),
        || {},
    )
    .unwrap();
    Svc { handle, clock, script, _home: h }
}

impl Svc {
    fn step(&self, ms: i64) {
        self.clock.advance(ms);
        self.handle.nudge();
    }
}

// ---------------- 보관 ----------------

#[test]
fn address_file_is_dpapi_wrapped_private_and_cleared_to_zero_bytes() {
    let h = home("s4-secret");
    let store = AddressFile::new(&h.home).unwrap();
    assert!(matches!(store.load().unwrap(), Loaded::None));
    store.save(&url::check(ADDR).unwrap()).unwrap();
    let path = h.home.root().join(KEYS_DIR).join(ADDRESS_FILE);
    assert_eq!(store.path(), path.as_path());
    let blob = std::fs::read(&path).unwrap();
    assert!(!blob.is_empty());
    for needle in ["private-0000", "example%40example.invalid", "calendar.google.com"] {
        assert!(!contains(&blob, needle.as_bytes()) && !contains(&blob, &utf16(needle)), "평문 없음: {needle}");
    }
    match store.load().unwrap() {
        Loaded::Address(a) => assert_eq!(a.expose(), ADDR),
        other => panic!("{other:?}"),
    }
    // 기기 열쇠와 같은 보호 ACL(상속 끊음, 소유자·SYSTEM)
    let sddl = dacl_sddl(&path);
    let me = sec::current_user().unwrap().sid_string().unwrap();
    let (flags, aces) = sddl.split_at(sddl.find('(').unwrap());
    assert!(flags == "D:P" || flags == "D:PAI", "{sddl}");
    assert_eq!(aces, format!("(A;;FA;;;{me})(A;;FA;;;SY)"));
    // 덮어쓰기 저장 + 지우기 = 0 바이트(삭제 없음)
    store.save(&url::check(ADDR2).unwrap()).unwrap();
    assert!(matches!(store.load().unwrap(), Loaded::Address(a) if a.expose() == ADDR2));
    assert!(store.clear().unwrap());
    assert_eq!(std::fs::metadata(&path).unwrap().len(), 0);
    assert!(matches!(store.load().unwrap(), Loaded::None));
    assert!(!store.clear().unwrap(), "이미 비었다");
    // 변조된 덩어리 → 읽을 수 없음(조용히 만들지 않음)
    let mut bad = blob.clone();
    let mid = bad.len() / 2;
    bad[mid] ^= 0x55;
    std::fs::write(&path, &bad).unwrap();
    assert!(matches!(store.load().unwrap(), Loaded::Unreadable));
    drop(h.dir);
}

// ---------------- 주기·실패 간격·탈출구 ----------------

#[test]
fn first_fetch_after_30s_then_every_15_minutes() {
    let s = svc("s4-cadence", true, true, utc_of(2026, 11, 19, 3, 0));
    s.script.always(Ok(ics_one("주간 회의", "20261119T050000Z")));
    assert_eq!(s.handle.status().state, State::Checking);
    s.step(29_000);
    settle();
    assert_eq!(s.handle.requests(), 0, "30초 전에는 요청 없음");
    s.step(1_000);
    wait_until("첫 요청", || s.handle.requests() == 1 && s.handle.status().state == State::Connected);
    let snap = s.handle.snapshot();
    assert_eq!(snap.items.len(), 1);
    assert_eq!((snap.items[0].start_local_min, snap.items[0].end_local_min), (14 * 60, 15 * 60), "05:00Z = 14:00 KST");
    assert_eq!(snap.status.line_ko(), "연결됨 · 마지막 확인 0분 전 · 오늘 일정 1개");
    assert_eq!(snap.agenda_events().len(), 1);
    s.step(14 * MIN);
    settle();
    assert_eq!(s.handle.requests(), 1);
    assert_eq!(s.handle.status().line_ko(), "연결됨 · 마지막 확인 14분 전 · 오늘 일정 1개");
    s.step(MIN);
    wait_until("15분 뒤 두 번째", || s.handle.requests() == 2 && s.script.calls() == 2);
    assert_eq!(s.script.0.lock().unwrap().addresses.iter().filter(|a| *a == ADDR).count(), 2, "저장한 주소 그대로");
}

#[test]
fn failure_backoff_15_30_60_cap_and_escape_hatches() {
    let s = svc("s4-backoff", true, true, utc_of(2026, 11, 19, 3, 0));
    s.script.always(Err(FetchError::Timeout));
    s.step(30_000);
    wait_until("1회", || s.handle.requests() == 1 && s.handle.status().state == State::Failed);
    assert_eq!(s.handle.status().line_ko(), "확인하지 못했습니다 — 구글 캘린더에 연결하지 못했습니다 · 다음 시도 15분 뒤");
    for (gap_min, n) in [(15, 2), (30, 3), (60, 4), (60, 5)] {
        s.step((gap_min - 1) * MIN);
        settle();
        assert_eq!(s.handle.requests(), n - 1, "{gap_min}분 전에는 요청 없음");
        let v0 = s.handle.version();
        s.step(MIN);
        // 요청 수는 보내기 전에 오른다 — 실패 처리(다음 기한 계산)까지 끝난 뒤에 시계를 옮긴다(버전은 실패 처리 때 오른다)
        wait_until("간격 뒤 요청", || s.handle.requests() == n && s.handle.version() > v0);
    }
    wait_until("상한 60분", || s.handle.status().next_retry_min == Some(60));
    // 탈출구 ① [지금 새로 고침]: 실패 수가 0 으로 — 최소 간격(10초) 뒤 바로, 그다음 실패는 다시 15분
    assert!(s.handle.refresh());
    settle();
    assert_eq!(s.handle.requests(), 5, "연타 방지 10초");
    s.step(10_000);
    wait_until("새로 고침", || s.handle.requests() == 6);
    wait_until("간격이 처음으로", || s.handle.status().next_retry_min == Some(15));
    // 탈출구 ② 주소 다시 저장
    s.step(10 * MIN);
    settle();
    let mut text = ADDR2.to_owned();
    s.handle.set_address(&mut text).unwrap();
    assert!(text.is_empty(), "요청 글자는 지운다");
    wait_until("주소 저장 뒤 바로", || s.handle.requests() == 7 && s.script.calls() == 7);
    wait_until("간격 15분", || s.handle.status().next_retry_min == Some(15));
    assert_eq!(s.script.0.lock().unwrap().addresses.last().map(String::as_str), Some(ADDR2));
    // 상태 문구: 404 → 주소 문구, 3xx → 연결 문구, 큰 본문, iCal 아님
    for (resp, want) in [
        (Err(FetchError::Gone(404)), pcdeck_core::i18n::ko(fetch::reason_key::GONE)),
        (Err(FetchError::Redirect(302)), pcdeck_core::i18n::ko(fetch::reason_key::CONNECT)),
        (Err(FetchError::TooLarge), pcdeck_core::i18n::ko(fetch::reason_key::TOO_LARGE)),
        (Ok(b"<html>not a calendar</html>".to_vec()), "일정 파일을 읽을 수 없습니다"),
    ] {
        s.script.then(resp);
        let before = s.handle.requests();
        s.step(10_000);
        assert!(s.handle.refresh());
        wait_until("문구", || s.handle.requests() == before + 1 && s.handle.status().line_ko().contains(want));
    }
}

#[test]
fn restart_resets_the_backoff_and_waits_30s() {
    // 탈출구 ③ 앱 다시 시작 — 새 손잡이는 실패 수 0, 30초 뒤 첫 요청
    let h = home("s4-restart");
    save_address(&h.home, ADDR);
    let clock = FakeClock::new(utc_of(2026, 11, 19, 3, 0));
    for round in 0..2u64 {
        let script = Script::default();
        script.always(Err(FetchError::Network(5)));
        let handle =
            CalendarHandle::start_injected(&h.home, true, Box::new(Fake(script.clone())), clock.clone(), "Asia/Seoul", ServiceOptions::default(), || {})
                .unwrap();
        clock.advance(30_000);
        handle.nudge();
        wait_until("첫 요청", || handle.requests() == 1 && handle.status().next_retry_min == Some(15));
        clock.advance(15 * MIN);
        handle.nudge();
        wait_until("둘째", || handle.requests() == 2 && handle.status().next_retry_min == Some(30));
        handle.shutdown();
        assert_eq!(script.calls(), 2, "회차 {round}");
    }
}

// ---------------- 끔·지움 → 요청 0 ----------------

#[test]
fn disable_and_clear_empty_memory_and_make_zero_requests() {
    let s = svc("s4-zero", true, true, utc_of(2026, 11, 19, 3, 0));
    s.script.always(Ok(ics_one("비밀 회의", "20261119T050000Z")));
    s.step(30_000);
    wait_until("연결", || s.handle.status().state == State::Connected);
    assert_eq!(s.handle.snapshot().items.len(), 1);
    // 끔 → 바로 비움, 그 뒤 며칠이 지나도 요청 0
    s.handle.set_enabled(false);
    let snap = s.handle.snapshot();
    assert!(snap.items.is_empty() && snap.agenda_events().is_empty());
    assert_eq!(snap.status.line_ko(), "꺼짐");
    let n = s.handle.requests();
    for _ in 0..20 {
        s.step(6 * 60 * MIN);
    }
    settle();
    assert_eq!((s.handle.requests(), s.script.calls()), (n, n), "끈 뒤 요청 0");
    // 다시 켬 = 탈출구(바로 다시 시도)
    s.handle.set_enabled(true);
    wait_until("켬 뒤 요청", || s.handle.requests() == n + 1 && s.handle.status().state == State::Connected);
    // 주소 지움 → 비움·파일 0 바이트·요청 0
    assert!(s.handle.clear_address().unwrap());
    let snap = s.handle.snapshot();
    assert!(snap.items.is_empty());
    assert_eq!((snap.status.state, snap.status.has_address), (State::NoAddress, false));
    assert_eq!(snap.status.line_ko(), "주소가 없습니다");
    let path = s._home.home.root().join(KEYS_DIR).join(ADDRESS_FILE);
    assert_eq!(std::fs::metadata(&path).unwrap().len(), 0);
    let n = s.handle.requests();
    assert!(!s.handle.refresh(), "주소가 없으면 새로 고침 안 함");
    for _ in 0..20 {
        s.step(6 * 60 * MIN);
    }
    settle();
    assert_eq!((s.handle.requests(), s.script.calls()), (n, n), "지운 뒤 요청 0");
}

#[test]
fn result_of_a_request_in_flight_is_dropped_after_clear() {
    let s = svc("s4-inflight", true, true, utc_of(2026, 11, 19, 3, 0));
    let (release, block) = std::sync::mpsc::channel();
    let (entered_tx, entered) = std::sync::mpsc::channel();
    {
        let mut g = s.script.0.lock().unwrap();
        g.block = Some(block);
        g.entered = Some(entered_tx);
        g.default = Some(Ok(ics_one("버려질 일정", "20261119T050000Z")));
    }
    s.step(30_000);
    entered.recv_timeout(Duration::from_secs(5)).unwrap();
    // 요청이 진행 중일 때 지움 — 손잡이는 막히지 않고 돌아온다
    let t = Instant::now();
    assert!(s.handle.clear_address().unwrap());
    assert!(t.elapsed() < Duration::from_secs(2));
    release.send(()).unwrap();
    settle();
    let snap = s.handle.snapshot();
    assert!(snap.items.is_empty(), "진행 중 결과는 버린다");
    assert_eq!(snap.status.state, State::NoAddress);
    assert_eq!(s.handle.requests(), 1);
}

#[test]
fn midnight_recomputes_today_without_a_new_request() {
    // 23:55 KST(월)에 받고 10분 뒤 00:05(화) — 받지 않고 오늘을 다시 계산
    let s = svc("s4-midnight", true, true, utc_of(2026, 11, 9, 14, 55));
    s.script.always(Ok(weekly_class()));
    s.step(30_000);
    wait_until("월요일 수업", || s.handle.snapshot().items.len() == 1);
    assert_eq!(s.handle.snapshot().items[0].title, "자료구조 수업");
    s.step(10 * MIN);
    wait_until("화요일은 없음", || s.handle.snapshot().items.is_empty() && s.handle.snapshot().day.is_some_and(|d| d.day() == 10));
    assert_eq!(s.handle.requests(), 1);
}

/// R-045 #9: 앱이 켜진 채 PC 시간대를 바꾸면(서울 → 뉴욕) 깨우기 한 번에 "오늘" 을 새 시간대로 다시 계산한다 — 요청 없이.
/// 바뀌지 않았으면 변환기를 다시 열지 않는다(묻기만 한다).
#[test]
fn time_zone_change_recomputes_today_in_the_new_zone_without_a_request() {
    let h = home("s4-zone-change");
    save_address(&h.home, ADDR);
    // 2026-11-19 03:00Z = 서울 19일 12:00 = 뉴욕 18일 22:00. 일정 05:00Z = 서울 19일 14:00 = 뉴욕 19일 00:00(뉴욕의 오늘 아님)
    let clock = FakeClock::new(utc_of(2026, 11, 19, 3, 0));
    let script = Script::default();
    script.always(Ok(ics_one("주간 회의", "20261119T050000Z")));
    let zone = Arc::new(Mutex::new("Asia/Seoul".to_owned()));
    let asked = Arc::new(AtomicU64::new(0));
    let (z, n) = (zone.clone(), asked.clone());
    let handle = CalendarHandle::start_injected_with_zone_source(
        &h.home,
        true,
        Box::new(Fake(script.clone())),
        clock.clone(),
        move || {
            n.fetch_add(1, Ordering::SeqCst);
            Some(z.lock().unwrap().clone())
        },
        ServiceOptions::default(),
        || {},
    )
    .unwrap();
    clock.advance(30_000);
    handle.nudge();
    wait_until("서울 기준 오늘 일정", || handle.snapshot().items.len() == 1);
    let snap = handle.snapshot();
    assert_eq!(snap.day.map(|d| d.day()), Some(19));
    assert_eq!(snap.items[0].start_local_min, 14 * 60);
    // 바뀌지 않은 깨우기: 묻기만 하고 그대로
    let before = asked.load(Ordering::SeqCst);
    handle.nudge();
    wait_until("다시 물음", || asked.load(Ordering::SeqCst) > before);
    settle();
    assert_eq!(handle.snapshot().day.map(|d| d.day()), Some(19));
    // 시간대 바꿈 → 깨우기 → 뉴욕 18일, 오늘 일정 없음, 요청은 그대로 1
    *zone.lock().unwrap() = "America/New_York".to_owned();
    handle.nudge();
    wait_until("뉴욕 기준 오늘", || handle.snapshot().day.is_some_and(|d| d.day() == 18));
    assert!(handle.snapshot().items.is_empty(), "뉴욕의 18일에는 일정 없음");
    assert_eq!(handle.requests(), 1, "다시 계산은 요청 없이");
    // 되돌리면 다시 서울 19일
    *zone.lock().unwrap() = "Asia/Seoul".to_owned();
    handle.nudge();
    wait_until("다시 서울", || handle.snapshot().items.len() == 1 && handle.snapshot().day.is_some_and(|d| d.day() == 19));
    assert_eq!(handle.requests(), 1);
    handle.shutdown();
    drop(h.dir);
}

// ---------------- 운영 경로(네트워크 없이) ----------------

#[test]
fn production_zone_and_constructor_run_without_network() {
    // 이 PC 시간대 = ICU 기본 시간대 — 그 현지 시각이 GetLocalTime 과 1분 안(운영은 시간대를 주입하지 않는다)
    let mut z = pcdeck_core::calendar::tz::Zones::system().expect("이 PC 시간대를 ICU 가 알아야 함");
    let local = z.utc_to_local(pcdeck_core::now_ms()).unwrap();
    let sys = pcdeck_core::modes::schedule::system_local_now();
    assert!((local.local_seconds() - sys.local_seconds()).abs() <= 60, "{local} vs {sys}");
    // 운영 생성자(실제 가져오기·시스템 시계·이 PC 시간대): 빈 시험 홈·꺼짐 → 꺼짐, 요청 0, WinHTTP 세션 0
    let h = home("s4-system");
    let before = fetch::sessions_opened();
    let handle = CalendarHandle::start_system(&h.home, false, || {}).unwrap();
    settle();
    let st = handle.status();
    assert_eq!((st.state, st.has_address), (State::Off, false));
    assert!(handle.refresh() == false && handle.requests() == 0);
    handle.shutdown();
    assert_eq!(fetch::sessions_opened(), before, "세션 0");
}

// ---------------- IF-09 ----------------

fn call(h: &CalendarHandle, text: &str) -> String {
    match CalendarRequest::decode(text) {
        Err(e) => Response::error(e.id, e.error).to_json(),
        Ok(None) => panic!("다른 묶음"),
        Ok(Some(r)) => match ipc_cal::handle(h, r.command) {
            Ok(v) => Response::ok(r.id, Payload::Storage(v)).to_json(),
            Err(e) => Response::error(Some(r.id), e).to_json(),
        },
    }
}

#[test]
fn ipc_commands_and_rejections_never_echo_the_address() {
    let s = svc("s4-ipc", false, false, utc_of(2026, 11, 19, 3, 0));
    let st = call(&s.handle, r#"{"v":1,"id":1,"cmd":"calendar.status"}"#);
    assert!(st.contains("\"state\":\"off\"") && st.contains("\"has_address\":false") && st.contains("\"status_ko\":\"꺼짐\""), "{st}");
    // 거부(다른 호스트) — 문구 하나, 주소 원문 없음, 저장 안 됨
    let evil = "https://calendar.google.com.evil.example/calendar/ical/x/private-9999/basic.ics";
    let r = call(&s.handle, &format!(r#"{{"v":1,"id":2,"cmd":"calendar.set_address","args":{{"address":"{evil}"}}}}"#));
    assert!(r.contains(reject_ko()) && r.contains("INVALID_REQUEST"), "{r}");
    assert!(!r.contains("evil.example") && !r.contains("private-9999"), "{r}");
    assert!(!s.handle.status().has_address);
    // 저장
    let r = call(&s.handle, &format!(r#"{{"v":1,"id":3,"cmd":"calendar.set_address","args":{{"address":"{ADDR}"}}}}"#));
    assert_eq!(r, r#"{"id":3,"ok":{"saved":true,"status":"저장됨","status_ko":"저장됨"}}"#);
    let st = call(&s.handle, r#"{"v":1,"id":4,"cmd":"calendar.status"}"#);
    assert!(st.contains("\"has_address\":true") && !st.contains("private-0000") && !st.contains("example.invalid"), "{st}");
    // 꺼져 있으면 새로 고침 없음
    assert_eq!(call(&s.handle, r#"{"v":1,"id":5,"cmd":"calendar.refresh"}"#), r#"{"id":5,"ok":{"queued":false}}"#);
    assert_eq!(call(&s.handle, r#"{"v":1,"id":6,"cmd":"calendar.clear_address"}"#), r#"{"id":6,"ok":{"cleared":true}}"#);
    assert_eq!(call(&s.handle, r#"{"v":1,"id":7,"cmd":"calendar.clear_address"}"#), r#"{"id":7,"ok":{"cleared":false}}"#);
    settle();
    assert_eq!(s.handle.requests(), 0, "꺼져 있는 동안 요청 0");
}

// ---------------- 카나리 ----------------

#[test]
fn canary_address_and_titles_never_reach_db_wal_event_log_files_or_ipc() {
    const CANARY_ADDR: &str = "https://calendar.google.com/calendar/ical/canary7f3a%40example.invalid/private-c0ffee5eed/basic.ics";
    const CANARY_TITLE: &str = "CANARY-TITLE-91d2";
    let h = home("s4-canary");
    let mut db = Database::open(&h.home, "0.7.0-test", 1).unwrap();
    // 설정 켬 + 소비 모듈 ack(IF-08) — event_log 에 setting_effective 가 남는다(값 없이)
    settings_store::set(db.conn(), ENABLED_KEY, "1", 2).unwrap();
    assert!(cal::read_enabled(db.conn()));
    assert_eq!(cal::ack_enabled(db.conn_mut(), true, 3).unwrap(), settings_store::AckOutcome::Applied);
    let e = settings_store::entry(db.conn(), ENABLED_KEY).unwrap();
    assert_eq!((e.consumer.as_str(), e.value.as_str()), (CONSUMER_CALENDAR, "1"));
    let clock = FakeClock::new(utc_of(2026, 11, 19, 3, 0));
    let script = Script::default();
    script.always(Ok(ics_one(CANARY_TITLE, "20261119T050000Z")));
    let handle =
        CalendarHandle::start_injected(&h.home, true, Box::new(Fake(script.clone())), clock.clone(), "Asia/Seoul", ServiceOptions::default(), || {})
            .unwrap();
    let mut responses = Vec::new();
    responses.push(call(&handle, &format!(r#"{{"v":1,"id":1,"cmd":"calendar.set_address","args":{{"address":"{CANARY_ADDR}"}}}}"#)));
    wait_until("받음", || handle.status().state == State::Connected);
    responses.push(call(&handle, r#"{"v":1,"id":2,"cmd":"calendar.status"}"#));
    responses.push(call(&handle, r#"{"v":1,"id":3,"cmd":"calendar.refresh"}"#));
    let snap = handle.snapshot();
    assert_eq!(snap.items[0].title, CANARY_TITLE, "메모리에는 있다");
    let debug = format!("{snap:?} {:?} {handle:?}", handle.status());
    assert!(!debug.contains(CANARY_TITLE) && !debug.contains("canary7f3a"), "Debug 에 없음");
    for r in &responses {
        assert!(!r.contains("canary7f3a") && !r.contains("c0ffee5eed") && !r.contains(CANARY_TITLE), "IF-09 응답: {r}");
    }
    // 설정 목록 응답(config.list 모양)에도 없음
    let entries = settings_store::entries(db.conn()).unwrap();
    assert!(!format!("{entries:?}").contains("canary7f3a"));
    handle.shutdown();
    drop(db);
    // 홈의 모든 파일(DB 본체·WAL·SHM·열쇠 파일 등) — 평문 주소(UTF-8·UTF-16)·제목 0
    let files = files_under(h.home.root());
    assert!(files.iter().any(|p| p.file_name().is_some_and(|n| n == "pcdeck.db" || n.to_string_lossy().ends_with(".db"))), "{files:?}");
    for f in &files {
        let bytes = std::fs::read(f).unwrap();
        for needle in ["canary7f3a", "c0ffee5eed", CANARY_TITLE] {
            assert!(!contains(&bytes, needle.as_bytes()) && !contains(&bytes, &utf16(needle)), "{} 에 {needle}", f.display());
        }
    }
    // event_log 행(값)에도 없음 — 열쇠 이름만
    let conn = rusqlite::Connection::open(h.home.db_path()).unwrap();
    let mut st = conn.prepare("SELECT kind, IFNULL(detail_json,''), IFNULL(subject,'') FROM event_log").unwrap();
    let rows: Vec<(String, String, String)> = st.query_map([], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?))).unwrap().map(Result::unwrap).collect();
    assert!(rows.iter().any(|r| r.0 == "setting_effective" && r.1.contains(ENABLED_KEY)));
    for r in &rows {
        assert!(!format!("{r:?}").contains("canary") && !r.1.contains(CANARY_TITLE));
    }
    drop(st);
    drop(conn);
    drop(h.dir);
}

// ---------------- 실제 가져오기 — 검사에서 떨어지는 주소만 ----------------

/// 실제 `fetch` 경로: 검사에서 떨어지는 주소는 WinHTTP 세션을 **열지 않는다**(네트워크 호출 0). 요청 가능한 주소는 넣지 않는다.
/// 실행: `cargo test -j 2 -p pcdeck-core --test calendar_service -- --ignored rejected_addresses`
#[test]
#[ignore = "실제 가져오기 경로 — 거부 주소만(네트워크 0), 명시 실행"]
fn rejected_addresses_open_no_winhttp_session() {
    let before = fetch::sessions_opened();
    for bad in [
        "https://calendar.google.com.evil.example/calendar/ical/a/basic.ics",
        "http://calendar.google.com/calendar/ical/a/basic.ics",
        "https://user@calendar.google.com/calendar/ical/a/basic.ics",
        "https://calendar.google.com/calendar/ical/a/basic.ics?x=1",
        "https://127.0.0.1/calendar/ical/a/basic.ics",
        "https://calendar.google.com:8443/calendar/ical/a/basic.ics",
    ] {
        assert_eq!(fetch::fetch_text(bad), Err(FetchError::Rejected), "{bad}");
    }
    assert_eq!(fetch::sessions_opened(), before, "세션 0");
}
