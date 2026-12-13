//! R4-T2 수신기 — 실제 이름 있는 파이프로 보안 경계·거부·바쁨·멈춤·DB 기록을 잰다.
//! 시험 폴더는 `%TEMP%\pcdeck-core-tests\` 아래 새 폴더(RG5), 파이프 이름은 시험마다 새 난수. 지우는 파일 없음.
//! 카나리·토큰 모양 값은 가짜(개발 규칙 §16). 토큰 값은 출력하지 않는다.

mod common;

use pcdeck_core::claude::ingest::{self, HookSignal};
use pcdeck_core::claude::receiver::wire::{self, MAX_MESSAGE, Reject};
use pcdeck_core::claude::receiver::{
    self, DbSink, PIPE_FILE, Receiver, ReceiverConfig, Sink, client, client::SendError, sec,
};
use pcdeck_core::claude::state::{HookEvent, SessionStatus};
use pcdeck_core::claude::token::{self, InstallToken};
use std::path::PathBuf;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};
use windows::Win32::Foundation::{GENERIC_WRITE, HLOCAL, LocalFree};
use windows::Win32::Security::Authorization::{
    ConvertSecurityDescriptorToStringSecurityDescriptorW, GetSecurityInfo, SDDL_REVISION_1, SE_KERNEL_OBJECT,
};
use windows::Win32::Security::{DACL_SECURITY_INFORMATION, OWNER_SECURITY_INFORMATION, PSECURITY_DESCRIPTOR};
use windows::Win32::Storage::FileSystem::{CreateFileW, FILE_SHARE_NONE, OPEN_EXISTING, READ_CONTROL};
use windows::Win32::System::Pipes::{CreateNamedPipeW, GetNamedPipeServerProcessId, PIPE_TYPE_BYTE, PIPE_WAIT};
use windows::Win32::Storage::FileSystem::PIPE_ACCESS_INBOUND;
use windows::core::{HSTRING, PWSTR};

#[derive(Debug, Clone, PartialEq)]
enum Got {
    Accepted(HookSignal),
    Rejected(Reject),
}

#[derive(Clone, Default)]
struct Collect(Arc<Mutex<Vec<Got>>>);

impl Sink for Collect {
    fn accepted(&mut self, sig: HookSignal, _now: i64) {
        self.0.lock().unwrap().push(Got::Accepted(sig));
    }
    fn rejected(&mut self, why: Reject, _now: i64) {
        self.0.lock().unwrap().push(Got::Rejected(why));
    }
}

impl Collect {
    fn wait_len(&self, n: usize) -> Vec<Got> {
        let until = Instant::now() + Duration::from_secs(5);
        loop {
            let v = self.0.lock().unwrap().clone();
            if v.len() >= n || Instant::now() > until {
                return v;
            }
            std::thread::sleep(Duration::from_millis(5));
        }
    }
}

fn run_dir(name: &str) -> PathBuf {
    receiver::run_dir(&common::fresh_dir(name))
}

fn sig(sid: &str, ev: HookEvent) -> HookSignal {
    HookSignal {
        session_id: sid.into(),
        event: ev,
        notification_type: None,
        sub_agent: false,
        source: None,
        reason: None,
        cwd_label: Some("demo".into()),
        ts_ms: pcdeck_core::now_ms(),
    }
}

fn start(name: &str, tweak: impl FnOnce(&mut ReceiverConfig)) -> (Receiver, Collect, PathBuf) {
    let dir = run_dir(name);
    let mut cfg = ReceiverConfig::new(dir.clone());
    tweak(&mut cfg);
    let c = Collect::default();
    let r = Receiver::start(cfg, Box::new(c.clone())).unwrap();
    (r, c, dir)
}

fn msg_for(dir: &std::path::Path, s: &HookSignal) -> Vec<u8> {
    let t = token::load(dir).unwrap();
    wire::encode(&t, s).unwrap()
}

fn with_token(dir: &std::path::Path, rest: &str) -> Vec<u8> {
    let t = token::load(dir).unwrap();
    let mut v = Vec::new();
    v.extend_from_slice(b"{\"token\":\"");
    t.append_hex(&mut v);
    v.extend_from_slice(b"\",");
    v.extend_from_slice(rest.as_bytes());
    v
}

#[test]
fn start_announces_pipe_and_creates_token() {
    let (r, _c, dir) = start("rcv-start", |_| {});
    assert!(receiver::valid_pipe_name(r.pipe_name()));
    assert_eq!(receiver::read_pipe_name(&dir).as_deref(), Some(r.pipe_name()));
    assert_eq!(std::fs::read_to_string(dir.join(PIPE_FILE)).unwrap(), format!("{}\n", r.pipe_name()));
    assert!(r.report().token_created);
    assert!(token::load(&dir).is_ok());
    // 공지 파일에 토큰 없음(16진)
    let t = token::load(&dir).unwrap();
    let mut hex = Vec::new();
    t.append_hex(&mut hex);
    let announced = std::fs::read(dir.join(PIPE_FILE)).unwrap();
    assert!(!announced.windows(hex.len()).any(|w| w == hex.as_slice()));
    let stats = r.stop().unwrap();
    assert_eq!(stats.accepted, 0);
}

#[test]
fn accepted_roundtrip_message_after_client_closed() {
    let (r, c, dir) = start("rcv-ok", |_| {});
    let mut s = sig("sess-ok", HookEvent::Notification);
    s.notification_type = Some("idle_prompt".into());
    s.source = None;
    // send() 는 쓰고 바로 닫는다 → 서버는 닫힌 뒤에도 그 메시지를 읽어야 한다
    client::send(r.pipe_name(), &msg_for(&dir, &s)).unwrap();
    let got = c.wait_len(1);
    assert_eq!(got, vec![Got::Accepted(s)]);
    r.stop();
}

#[test]
fn rejections_change_nothing_and_are_classified() {
    let (r, c, dir) = start("rcv-rej", |_| {});
    let other = InstallToken::generate().unwrap();
    let good = msg_for(&dir, &sig("sess-r", HookEvent::Stop));
    let body = String::from_utf8(good.clone()).unwrap().split_once(',').unwrap().1.to_owned();
    let cases: Vec<(Vec<u8>, Reject)> = vec![
        (wire::encode(&other, &sig("sess-r", HookEvent::Stop)).unwrap(), Reject::BadToken),
        (b"plain text".to_vec(), Reject::NotJson),
        (Vec::new(), Reject::NotJson),
        (with_token(&dir, &format!("\"prompt\":\"CANARY-0001\",{body}")), Reject::UnknownField),
        (with_token(&dir, &body.replace("\"Stop\"", "\"PostToolUse\"")), Reject::UnknownEvent),
        (with_token(&dir, &body.replace("\"v\":1", "\"v\":9")), Reject::BadVersion),
        (with_token(&dir, &body.replace("sess-r", "sess r")), Reject::BadField),
        (vec![b' '; MAX_MESSAGE + 1], Reject::TooLarge),
    ];
    for (m, _) in &cases {
        client::send(r.pipe_name(), m).unwrap();
    }
    let got = c.wait_len(cases.len());
    let want: Vec<Got> = cases.iter().map(|(_, w)| Got::Rejected(*w)).collect();
    let mut got_sorted = got.clone();
    let mut want_sorted = want.clone();
    let key = |g: &Got| format!("{g:?}");
    got_sorted.sort_by_key(key);
    want_sorted.sort_by_key(key);
    assert_eq!(got_sorted, want_sorted);
    r.stop();
}

#[test]
fn exactly_max_size_message_is_accepted() {
    let (r, c, dir) = start("rcv-max", |_| {});
    let mut m = msg_for(&dir, &sig("sess-max", HookEvent::Stop));
    // 끝 '}' 앞에 공백을 채워 정확히 8 KiB
    let close = m.pop().unwrap();
    m.resize(MAX_MESSAGE - 1, b' ');
    m.push(close);
    assert_eq!(m.len(), MAX_MESSAGE);
    client::send(r.pipe_name(), &m).unwrap();
    assert!(matches!(c.wait_len(1).as_slice(), [Got::Accepted(_)]));
    r.stop();
}

#[test]
fn rate_limit_then_recovers() {
    let (r, c, dir) = start("rcv-rate", |_| {});
    let m = msg_for(&dir, &sig("sess-rate", HookEvent::PreToolUse));
    let n = 150;
    let t0 = Instant::now();
    for _ in 0..n {
        client::send(r.pipe_name(), &m).unwrap();
    }
    let spent = t0.elapsed();
    let got = c.wait_len(n);
    let limited = got.iter().filter(|g| **g == Got::Rejected(Reject::RateLimited)).count();
    let ok = got.iter().filter(|g| matches!(g, Got::Accepted(_))).count();
    assert_eq!(limited + ok, n);
    let windows = spent.as_millis() as usize / 1000 + 1;
    assert!(ok <= 50 * (windows + 1), "1초 창마다 50건 이하 (ok={ok}, {spent:?})");
    assert!(limited > 0, "{n}건을 {spent:?} 에 보내면 일부는 429");
    std::thread::sleep(Duration::from_millis(1_100));
    client::send(r.pipe_name(), &m).unwrap();
    let after = c.wait_len(n + 1);
    assert!(matches!(after.last(), Some(Got::Accepted(_))), "다음 1초 창에서 풀림 — 래치 아님");
    r.stop();
}

#[test]
fn client_sees_server_pid_and_same_user() {
    let (r, _c, _dir) = start("rcv-sid", |_| {});
    let pipe = client::connect(r.pipe_name()).unwrap();
    let mut pid = 0u32;
    unsafe { GetNamedPipeServerProcessId(pipe.0, &mut pid) }.unwrap();
    assert_eq!(pid, std::process::id(), "클라이언트 핸들로 서버 pid 를 얻는다");
    assert!(client::server_is_same_user(&pipe));
    drop(pipe);
    r.stop();
}

#[test]
fn pipe_security_descriptor_is_current_user_only() {
    let (r, _c, _dir) = start("rcv-sd", |_| {});
    let sid = sec::current_user().unwrap().sid_string().unwrap();
    let name = HSTRING::from(r.pipe_name());
    let h = unsafe {
        CreateFileW(&name, GENERIC_WRITE.0 | READ_CONTROL.0, FILE_SHARE_NONE, None, OPEN_EXISTING, Default::default(), None)
    }
    .unwrap();
    let h = sec::Owned(h);
    let mut sd = PSECURITY_DESCRIPTOR::default();
    let rc = unsafe {
        GetSecurityInfo(
            h.0,
            SE_KERNEL_OBJECT,
            OWNER_SECURITY_INFORMATION | DACL_SECURITY_INFORMATION,
            None,
            None,
            None,
            None,
            Some(&mut sd),
        )
    };
    assert_eq!(rc.0, 0);
    let mut text = PWSTR::null();
    unsafe {
        ConvertSecurityDescriptorToStringSecurityDescriptorW(
            sd,
            SDDL_REVISION_1,
            OWNER_SECURITY_INFORMATION | DACL_SECURITY_INFORMATION,
            &mut text,
            None,
        )
    }
    .unwrap();
    let s = unsafe { text.to_string() }.unwrap();
    unsafe {
        let _ = LocalFree(Some(HLOCAL(text.0.cast())));
        let _ = LocalFree(Some(HLOCAL(sd.0)));
    }
    // 소유자 = 나, 보호된 DACL 에 ACE 하나(나) — Everyone(WD)·익명(AN)·SYSTEM 없음
    assert!(s.starts_with(&format!("O:{sid}D:P(")), "{s}");
    assert_eq!(s.matches('(').count(), 1, "ACE 하나: {s}");
    assert!(s.ends_with(&format!(";;;{sid})")), "{s}");
    for other in [";WD)", ";AN)", ";SY)", ";BA)"] {
        assert!(!s.contains(other), "{other} in {s}");
    }
    drop(h);
    r.stop();
}

#[test]
fn squatted_name_is_skipped() {
    // 같은 이름을 먼저 만든 "선점자"(기본 보안 기술자 — Everyone 읽기)
    let squat = receiver::new_pipe_name().unwrap();
    let wide = HSTRING::from(squat.as_str());
    let h = unsafe { CreateNamedPipeW(&wide, PIPE_ACCESS_INBOUND, PIPE_TYPE_BYTE | PIPE_WAIT, 1, 0, 0, 0, None) };
    assert!(!h.is_invalid());
    let _squatter = sec::Owned(h);
    let (r, c, dir) = start("rcv-squat", |cfg| cfg.first_name = Some(squat.clone()));
    assert_eq!(r.report().names_taken, 1);
    assert_ne!(r.pipe_name(), squat);
    assert_eq!(receiver::read_pipe_name(&dir).as_deref(), Some(r.pipe_name()), "공지 파일은 새 이름");
    client::send(r.pipe_name(), &msg_for(&dir, &sig("sess-sq", HookEvent::Stop))).unwrap();
    assert!(matches!(c.wait_len(1).as_slice(), [Got::Accepted(_)]));
    r.stop();
}

#[test]
fn remote_path_is_rejected() {
    let (r, _c, _dir) = start("rcv-remote", |_| {});
    let suffix = r.pipe_name().strip_prefix(r"\\.\pipe\").unwrap().to_owned();
    for host in ["127.0.0.1", "localhost"] {
        let remote = format!(r"\\{host}\pipe\{suffix}");
        let t0 = Instant::now();
        let res = client::connect(&remote);
        println!("remote {host}: {:?} in {:?}", res.as_ref().err(), t0.elapsed());
        assert!(res.is_err(), "SMB 경유(원격) 연결은 성공하지 않는다");
    }
    r.stop();
}

#[test]
fn stopped_server_fails_fast_and_stop_is_quick() {
    let (r, _c, dir) = start("rcv-stop", |_| {});
    let name = r.pipe_name().to_owned();
    let t0 = Instant::now();
    r.stop();
    let stop_took = t0.elapsed();
    assert!(stop_took < Duration::from_secs(1), "멈춤 {stop_took:?}");
    let t1 = Instant::now();
    let res = client::send(&name, &msg_for(&dir, &sig("sess-x", HookEvent::Stop)));
    let fail_took = t1.elapsed();
    assert_eq!(res, Err(SendError::NotFound));
    assert!(fail_took < Duration::from_millis(50), "이름 남음 → 즉시 실패 {fail_took:?}");
    assert_eq!(receiver::read_pipe_name(&dir).as_deref(), Some(name.as_str()), "공지 파일은 남지만 무해");
}

#[test]
fn busy_waits_30ms_once_then_gives_up() {
    let (r, c, dir) = start("rcv-busy", |cfg| {
        cfg.instances = 1;
        cfg.read_deadline_ms = 3_000;
    });
    let hold = client::connect(r.pipe_name()).unwrap(); // 하나뿐인 인스턴스를 붙잡음(쓰지 않음)
    let t0 = Instant::now();
    let res = client::send(r.pipe_name(), &msg_for(&dir, &sig("sess-b", HookEvent::Stop)));
    let took = t0.elapsed();
    assert_eq!(res, Err(SendError::Busy));
    assert!(took >= Duration::from_millis(25) && took < Duration::from_millis(200), "바쁨 실패 {took:?}");
    drop(hold);
    // 붙잡던 클라이언트가 닫히면 인스턴스가 돌아온다
    std::thread::sleep(Duration::from_millis(50));
    client::send(r.pipe_name(), &msg_for(&dir, &sig("sess-b", HookEvent::Stop))).unwrap();
    assert!(matches!(c.wait_len(1).as_slice(), [Got::Accepted(_)]));
    r.stop();
}

#[test]
fn silent_client_is_cut_after_deadline() {
    let (r, c, dir) = start("rcv-slow", |cfg| {
        cfg.instances = 1;
        cfg.read_deadline_ms = 150;
    });
    let _hold = client::connect(r.pipe_name()).unwrap();
    std::thread::sleep(Duration::from_millis(400));
    client::send(r.pipe_name(), &msg_for(&dir, &sig("sess-s", HookEvent::Stop))).unwrap();
    assert!(matches!(c.wait_len(1).as_slice(), [Got::Accepted(_)]));
    let stats = r.stop().unwrap();
    assert!(stats.timed_out >= 1, "{stats:?}");
}

#[test]
fn db_sink_writes_state_and_hook_rejected_without_body() {
    let home = common::test_home("rcv-db");
    let db = pcdeck_core::db::Database::open(&home, "0.1.0-test", 1_000).unwrap();
    let dir = receiver::run_dir(home.root());
    let r = Receiver::start(ReceiverConfig::new(dir.clone()), Box::new(DbSink::new(db, None))).unwrap();
    let canary = "CANARY-sk-ant-FAKEFAKEFAKE0123456789";
    let mut s = sig("sess-db", HookEvent::UserPromptSubmit);
    s.cwd_label = Some(format!("ghp_FAKEFAKEFAKEFAKEFAKE{}", 7));
    client::send(r.pipe_name(), &msg_for(&dir, &s)).unwrap();
    let good = String::from_utf8(msg_for(&dir, &sig("sess-db", HookEvent::Stop))).unwrap();
    let body = good.split_once(',').unwrap().1.to_owned();
    client::send(r.pipe_name(), &with_token(&dir, &format!("\"prompt\":\"{canary}\",{body}"))).unwrap();
    let other = InstallToken::generate().unwrap();
    client::send(r.pipe_name(), &wire::encode(&other, &sig("sess-db", HookEvent::Stop)).unwrap()).unwrap();
    client::send(r.pipe_name(), canary.as_bytes()).unwrap();
    std::thread::sleep(Duration::from_millis(300));
    let stats = r.stop().unwrap();
    assert_eq!((stats.accepted, stats.rejected), (1, 3), "{stats:?}");

    let db = pcdeck_core::db::Database::open(&home, "0.1.0-test", 2_000).unwrap();
    let rows = ingest::load_sessions(db.conn()).unwrap();
    assert_eq!(rows.len(), 1);
    assert_eq!(rows[0].status, SessionStatus::Working, "거부된 Stop 은 상태를 바꾸지 않는다");
    assert_eq!(rows[0].cwd_label.as_deref(), Some(pcdeck_core::claude::mask::MASKED), "토큰 모양 폴더 이름은 가림");
    let mut stmt = db.conn().prepare("SELECT detail_json FROM event_log WHERE kind = 'hook_rejected' ORDER BY id").unwrap();
    let details: Vec<String> = stmt.query_map([], |r| r.get(0)).unwrap().map(Result::unwrap).collect();
    let mut statuses: Vec<i64> = details
        .iter()
        .map(|d| {
            let v = pcdeck_core::json::parse(d).unwrap();
            let o = v.as_object().unwrap();
            let mut keys: Vec<&str> = o.keys().map(String::as_str).collect();
            keys.sort_unstable();
            assert_eq!(keys, ["count", "http_status", "window_sec"]);
            assert_eq!(o["window_sec"].as_i64(), Some(60));
            assert_eq!(o["count"].as_i64(), Some(1));
            o["http_status"].as_i64().unwrap()
        })
        .collect();
    statuses.sort_unstable();
    assert_eq!(statuses, vec![400, 401, 415]);
    // DB 어디에도 카나리·가짜 토큰 없음(전 테이블의 문자열 값)
    let tables: Vec<String> = db
        .conn()
        .prepare("SELECT name FROM sqlite_master WHERE type='table'")
        .unwrap()
        .query_map([], |r| r.get(0))
        .unwrap()
        .map(Result::unwrap)
        .collect();
    for t in tables {
        let mut q = db.conn().prepare(&format!("SELECT * FROM \"{t}\"")).unwrap();
        let n = q.column_count();
        let mut rs = q.query([]).unwrap();
        while let Some(row) = rs.next().unwrap() {
            for i in 0..n {
                if let Ok(Some(v)) = row.get::<_, Option<String>>(i) {
                    assert!(!v.contains("CANARY") && !v.contains("FAKEFAKE"), "{t}: 카나리 발견");
                }
            }
        }
    }
}

/// 동시 4클라이언트 × 각 12건(합 48 < 초당 50) — 잃는 메시지 0, 죽는 인스턴스 0. 끊기와 연결 대기 사이에 붙어서 쓰고 닫는
/// 클라이언트(ERROR_NO_DATA)를 놓치지 않는지 보는 회귀 시험(병렬 실행에서 처음 드러남).
#[test]
fn concurrent_clients_lose_nothing() {
    let (r, c, dir) = start("rcv-conc", |_| {});
    let name = r.pipe_name().to_owned();
    let mut threads = Vec::new();
    for t in 0..4 {
        let name = name.clone();
        let m = msg_for(&dir, &sig(&format!("sess-c{t}"), HookEvent::PreToolUse));
        threads.push(std::thread::spawn(move || {
            let mut fails = 0;
            for _ in 0..12 {
                if client::send(&name, &m).is_err() {
                    fails += 1;
                }
            }
            fails
        }));
    }
    let fails: usize = threads.into_iter().map(|h| h.join().unwrap()).sum();
    let sent = 48 - fails;
    let got = c.wait_len(sent);
    std::thread::sleep(Duration::from_millis(100));
    let stats = r.stop().unwrap();
    assert_eq!(got.len(), sent, "보낸 것 = 받은 것 (바쁨 실패 {fails})");
    assert!(got.iter().all(|g| matches!(g, Got::Accepted(_))), "{got:?}");
    assert_eq!(stats.dead_instances, 0, "{stats:?}");
}

/// 정적 검사: 수신기·토큰·중계기 소스의 파일 열기 호출은 `receiver/runfiles.rs` 의 3곳(읽기·평문 쓰기·소유자 전용 쓰기)과
/// `receiver/client.rs` 의 파이프 열기 1곳뿐이다. 세션 폴더(`claude/sessions.rs`)의 1곳 검사(R4-T1)와 짝을 이룬다.
/// 음성 대조군: 같은 검사기에 열기 호출을 하나 더 넣은 글을 주면 걸린다.
#[test]
fn run_files_are_the_only_open_points() {
    const PATTERNS: [&str; 7] =
        ["File::open(", "OpenOptions::new(", "fs::read(", "fs::write(", "read_to_string(", "CreateFileW(", "File::create("];
    fn count(text: &str) -> usize {
        text.lines()
            .take_while(|l| !l.trim_start().starts_with("#[cfg(test)]"))
            .filter(|l| !l.trim_start().starts_with("//"))
            .map(|l| PATTERNS.iter().filter(|p| l.contains(*p)).count())
            .sum()
    }
    let core = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("src").join("claude");
    let hook = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("..").join("pcdeck-hook").join("src");
    let mut found = std::collections::BTreeMap::new();
    for dir in [core.join("receiver"), hook] {
        for e in std::fs::read_dir(&dir).unwrap() {
            let p = e.unwrap().path();
            if p.extension().is_some_and(|x| x == "rs") {
                let n = count(&std::fs::read_to_string(&p).unwrap());
                if n > 0 {
                    found.insert(p.file_name().unwrap().to_string_lossy().into_owned(), n);
                }
            }
        }
    }
    let token_rs = std::fs::read_to_string(core.join("token.rs")).unwrap();
    assert_eq!(count(&token_rs), 0, "token.rs 에는 열기 호출이 없다(runfiles 경유)");
    let want: std::collections::BTreeMap<String, usize> = [("client.rs".to_owned(), 1), ("runfiles.rs".to_owned(), 3)].into();
    assert_eq!(found, want);
    assert_eq!(count("fn sneaky() { let _ = std::fs::read_to_string(\"x\"); }\n"), 1, "대조군");
}

/// 지적 31: DbSink 의 쓰기 실패가 밖에서 보인다 — 종류별 실패 수(Sink 를 넘긴 뒤에도 읽을 수 있는 공유 카운터)와
/// 종류마다 첫 실패 한 번의 기록 콜백(오류 종류·SQLite 코드만, 값·본문·경로 없음).
#[test]
fn db_sink_failures_are_counted_and_logged_once_per_kind() {
    let home = common::test_home("rcv-dbfail");
    let db = pcdeck_core::db::Database::open(&home, "0.1.0-test", 1_000).unwrap();
    let logged: Arc<Mutex<Vec<(String, Option<rusqlite::ErrorCode>)>>> = Arc::default();
    let sink_log = Arc::clone(&logged);
    let mut sink = DbSink::new(db, None)
        .with_error_log(Box::new(move |kind: &'static str, code| sink_log.lock().unwrap().push((kind.to_owned(), code))));
    let failures = sink.failures();
    assert_eq!((failures.ingest(), failures.reject_write()), (0, 0));
    let internal_errors = |sink: &DbSink| -> Vec<String> {
        let mut st = sink.db().conn().prepare("SELECT detail_json FROM event_log WHERE kind = 'internal_error' ORDER BY id").unwrap();
        st.query_map([], |r| r.get::<_, String>(0)).unwrap().map(Result::unwrap).collect()
    };
    // 이 연결에서만 보이는 임시 트리거로 쓰기를 막는다(시험 DB 만 — 표는 그대로). 먼저 훅 적용만 막는다.
    sink.db()
        .conn()
        .execute_batch("CREATE TEMP TRIGGER block_ev BEFORE INSERT ON claude_events BEGIN SELECT RAISE(ABORT, 'blocked'); END;")
        .unwrap();
    sink.accepted(sig("sess-fail", HookEvent::UserPromptSubmit), 5_000);
    sink.accepted(sig("sess-fail", HookEvent::Stop), 5_001);
    assert_eq!(failures.ingest(), 2);
    // 운영 기록: internal_error 한 행(종류 이름 + SQLite 확장 코드 — 트리거 거부 = SQLITE_CONSTRAINT_TRIGGER 1811), 값·본문 없음
    let rows = internal_errors(&sink);
    assert_eq!(rows.len(), 1, "같은 종류는 한 번만: {rows:?}");
    assert!(rows[0].contains("\"module\":\"hook_ingest\"") && rows[0].contains("\"code\":1811"), "{}", rows[0]);
    assert!(!rows[0].contains("sess-fail") && !rows[0].contains("demo") && !rows[0].contains("blocked"), "{}", rows[0]);

    // 이번엔 event_log 쓰기도 막는다 — 거부 집계 쓰기 실패(기록도 못 남김)
    sink.db()
        .conn()
        .execute_batch("CREATE TEMP TRIGGER block_log BEFORE INSERT ON event_log BEGIN SELECT RAISE(ABORT, 'blocked'); END;")
        .unwrap();
    sink.rejected(Reject::BadToken, 5_002);
    sink.tick(65_000); // 분이 바뀜 → 지난 분 집계 쓰기 → 실패
    assert_eq!((failures.ingest(), failures.reject_write()), (2, 1));
    let got = logged.lock().unwrap().clone();
    assert_eq!(got.iter().map(|(k, _)| k.as_str()).collect::<Vec<_>>(), vec!["hook_ingest", "hook_rejected_write"], "종류마다 첫 실패만");
    assert!(got.iter().all(|(_, c)| *c == Some(rusqlite::ErrorCode::ConstraintViolation)), "{got:?}");
    assert_eq!(sink.last_error(), Some("hook_rejected_write"));
    // 막힘이 풀리면 다음(2번째) 실패에서 남는다
    sink.db().conn().execute_batch("DROP TRIGGER temp.block_log;").unwrap();
    sink.db()
        .conn()
        .execute_batch("CREATE TEMP TRIGGER block_hr BEFORE INSERT ON event_log WHEN NEW.kind = 'hook_rejected' BEGIN SELECT RAISE(ABORT, 'blocked'); END;")
        .unwrap();
    sink.rejected(Reject::BadToken, 70_000);
    sink.tick(130_000);
    assert_eq!(failures.reject_write(), 2);
    let rows = internal_errors(&sink);
    assert_eq!(rows.len(), 2, "{rows:?}");
    assert!(rows[1].contains("\"module\":\"hook_rejected_write\""), "{}", rows[1]);
}
