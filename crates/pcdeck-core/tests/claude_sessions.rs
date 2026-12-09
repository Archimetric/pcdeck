//! R4-T1 세션 파일 읽기 (IF-02, D-6, AC-21 의 코어 쪽).
//!
//! 모든 시험은 `%TEMP%\pcdeck-r4-t1\<시험>-<pid>-<시각>-<n>\claude-home\` 가짜 홈에서만 돈다(RG5 — 실제 `~/.claude`
//! 를 읽지도 쓰지도 않는다). 카나리 값은 실행 중에 만든 가짜 문자열이다.

mod common;

use pcdeck_core::claude::ingest;
use pcdeck_core::claude::sessions::{
    self, EndCause, FileSignalKind, ParsedFile, ProcProbe, ProcessProbe, SessionWatcher, UnknownReason, WinProcessProbe,
};
use pcdeck_core::claude::state::SessionStatus;
use std::cell::RefCell;
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

/// 가짜 Claude 홈(세션 폴더까지 만든다). 실제 홈과 겹치지 않음을 확인한다. 시험 폴더는 이 시험 묶음이 끝날 때 정리된다(R-018).
fn fake_home(name: &str) -> PathBuf {
    let run = common::test_dir::fresh_path("pcdeck-r4-t1", name);
    common::test_dir::own(&run);
    let root = run.join("claude-home");
    std::fs::create_dir_all(root.join("sessions")).unwrap();
    if let Some(profile) = std::env::var_os("USERPROFILE") {
        let real = PathBuf::from(profile).join(".claude");
        assert!(!root.starts_with(&real) && !real.starts_with(&root), "가짜 홈이 실제 ~/.claude 와 겹치면 안 됨");
    }
    root
}

fn write(home: &Path, name: &str, body: &str) {
    std::fs::write(home.join("sessions").join(name), body).unwrap();
}

fn session_json(pid: u32, sid: &str, status: &str, at: i64) -> String {
    format!(r#"{{"pid":{pid},"sessionId":"{sid}","cwd":"C:\\work\\demo","status":"{status}","statusUpdatedAt":{at},"name":"데모","kind":"interactive","version":"9.9.9"}}"#)
}

/// pid → 결과를 미리 정한 가짜 확인기. 물어본 pid 를 기록한다.
#[derive(Default)]
struct FakeProbe {
    map: BTreeMap<u32, ProcProbe>,
    asked: RefCell<Vec<u32>>,
}

impl FakeProbe {
    fn with(mut self, pid: u32, p: ProcProbe) -> Self {
        self.map.insert(pid, p);
        self
    }
}

impl ProcessProbe for FakeProbe {
    fn probe(&self, pid: u32) -> ProcProbe {
        self.asked.borrow_mut().push(pid);
        self.map.get(&pid).copied().unwrap_or(ProcProbe::Unverifiable)
    }
}

const T: i64 = 1_762_900_000_000; // 2025-11 근처 Unix ms

#[test]
fn name_rule_is_exact() {
    for ok in ["1.json", "123.json", "0001.json", "99999999999999999999.json"] {
        assert!(sessions::is_allowed_name(ok), "{ok}");
    }
    for bad in ["abc.key", "123.key", "123.json.key", "123.JSON", "x123.json", ".json", "123json", "123.jsonx", "12 3.json", "-1.json", "１２.json"] {
        assert!(!sessions::is_allowed_name(bad), "{bad}");
    }
}

/// AC-21 (코어 쪽): 허용 형식 1개 → 그 상태, 알 수 없는 status 1개 → unknown, `.key`(카나리) → 열리지 않고 어디에도 없음.
#[test]
fn ac21_key_canary_is_never_opened_and_never_appears() {
    let home = fake_home("ac21");
    let canary = format!("CANARY-{}-{}", "keyfile", pcdeck_core::now_ms());
    write(&home, "111.json", &session_json(111, "sess-aaa", "busy", T));
    write(&home, "222.json", &session_json(222, "sess-bbb", "thinking", T));
    write(&home, "abc.key", &canary);
    write(&home, "111.key", &canary);
    write(&home, "333.json.key", &canary);
    write(&home, "notes.txt", &canary);
    let probe = FakeProbe::default().with(111, ProcProbe::Alive { created_ms: T - 60_000 }).with(222, ProcProbe::Alive { created_ms: T - 60_000 });
    let mut w = SessionWatcher::new();
    let report = w.poll(&home, &probe, T + 1_000);

    assert!(report.dir_present);
    let mut opened = report.opened.clone();
    opened.sort();
    assert_eq!(opened, vec!["111.json".to_owned(), "222.json".to_owned()], "허용 이름 파일만 열었다");
    assert_eq!(report.unlisted, 4, ".key 3개 + notes.txt 는 세기만");
    let dump = format!("{report:?}");
    assert!(!dump.contains(&canary), "카나리가 폴링 결과에 없다");

    let s1 = report.signals.iter().find(|s| s.session_id.as_deref() == Some("sess-aaa")).unwrap();
    assert_eq!(s1.kind, FileSignalKind::Status(SessionStatus::Working));
    assert_eq!(s1.cwd_label.as_deref(), Some("demo"), "전체 경로가 아니라 마지막 이름만");
    assert_eq!(s1.raw_status.as_deref(), Some("busy"));
    let s2 = report.signals.iter().find(|s| s.session_id.as_deref() == Some("sess-bbb")).unwrap();
    assert_eq!(s2.kind, FileSignalKind::Unknown(UnknownReason::UnknownStatus));

    // DB 에 넣어도 카나리 0건, 상태는 working / unknown
    let mut db = common::open_test_db("ac21-db");
    ingest::ingest_file_signals(db.conn_mut(), &report.signals, T + 1_000).unwrap();
    let rows = ingest::load_sessions(db.conn()).unwrap();
    let by = |sid: &str| rows.iter().find(|r| r.session_id == sid).unwrap().status;
    assert_eq!(by("sess-aaa"), SessionStatus::Working);
    assert_eq!(by("sess-bbb"), SessionStatus::Unknown);
    assert_no_text_in_db(db.conn(), &canary);
    let unknown_logs: i64 = db
        .conn()
        .query_row("SELECT count(*) FROM event_log WHERE kind='claude_signal_unknown' AND detail_json LIKE '%unknown_status%'", [], |r| r.get(0))
        .unwrap();
    assert_eq!(unknown_logs, 1);
}

/// DB 의 모든 테이블·모든 TEXT 칸에 `needle` 이 없다.
fn assert_no_text_in_db(conn: &rusqlite::Connection, needle: &str) {
    let tables: Vec<String> = {
        let mut st = conn.prepare("SELECT name FROM sqlite_master WHERE type='table'").unwrap();
        st.query_map([], |r| r.get(0)).unwrap().map(Result::unwrap).collect()
    };
    for t in tables {
        let cols: Vec<String> = {
            let mut st = conn.prepare(&format!("PRAGMA table_info({t})")).unwrap();
            st.query_map([], |r| r.get::<_, String>(1)).unwrap().map(Result::unwrap).collect()
        };
        for c in cols {
            let n: i64 = conn
                .query_row(&format!("SELECT count(*) FROM {t} WHERE CAST({c} AS TEXT) LIKE '%' || ?1 || '%'"), [needle], |r| r.get(0))
                .unwrap();
            assert_eq!(n, 0, "{t}.{c} 에 카나리가 있다");
        }
    }
}

/// 이름은 맞지만 `.key` 로 가는 심볼릭 링크 → 열지 않는다. 링크를 만들 권한이 없으면(개발자 모드 꺼짐) 그 사실을
/// 출력하고 링크 없는 나머지만 확인한다.
#[test]
fn symlink_named_like_session_file_is_not_opened() {
    let home = fake_home("symlink");
    let canary = format!("CANARY-{}-{}", "linked", pcdeck_core::now_ms());
    write(&home, "real.key", &canary);
    let link = home.join("sessions").join("444.json");
    match std::os::windows::fs::symlink_file(home.join("sessions").join("real.key"), &link) {
        Ok(()) => {
            let probe = FakeProbe::default();
            let mut w = SessionWatcher::new();
            let report = w.poll(&home, &probe, T);
            assert!(report.opened.is_empty(), "링크는 열지 않는다: {:?}", report.opened);
            assert_eq!(report.not_regular, 1);
            assert!(!format!("{report:?}").contains(&canary));
            println!("symlink 시험 실행됨");
        }
        Err(e) => println!("symlink 시험 미실행 — 링크를 만들 수 없음(권한): {e}"),
    }
    // 이름이 맞는 폴더도 열지 않는다
    std::fs::create_dir_all(home.join("sessions").join("555.json")).unwrap();
    let mut w = SessionWatcher::new();
    let report = w.poll(&home, &FakeProbe::default(), T);
    assert!(!report.opened.contains(&"555.json".to_owned()));
}

/// 64 KiB 초과 → 열지 않고 unknown(bad_json), pid 는 파일 이름에서.
#[test]
fn oversized_file_is_not_opened() {
    let home = fake_home("oversize");
    let canary = format!("CANARY-{}-{}", "big", pcdeck_core::now_ms());
    let mut body = session_json(666, "sess-big", "busy", T);
    body.pop(); // 끝 }
    body.push_str(&format!(r#","pad":"{}{}"}}"#, canary, "x".repeat(70_000)));
    write(&home, "666.json", &body);
    let exact = format!(r#"{{"pad":"{}"}}"#, "y".repeat(65_536 - 10));
    assert_eq!(exact.len(), 65_536);
    write(&home, "667.json", &exact);
    let mut w = SessionWatcher::new();
    let report = w.poll(&home, &FakeProbe::default(), T);
    assert!(!report.opened.contains(&"666.json".to_owned()), "크기 초과는 열지 않는다");
    assert!(report.opened.contains(&"667.json".to_owned()), "정확히 64 KiB 는 연다");
    let big = report.signals.iter().find(|s| s.pid == Some(666)).unwrap();
    assert_eq!(big.kind, FileSignalKind::Unknown(UnknownReason::BadJson));
    assert!(!format!("{report:?}").contains(&canary));
    let exact_sig = report.signals.iter().find(|s| s.pid == Some(667)).unwrap();
    assert_eq!(exact_sig.kind, FileSignalKind::Unknown(UnknownReason::MissingKey));
}

/// 형식 판정 (순수 함수): 필수 키·모양·허용 키 외 값 버림·가림.
#[test]
fn parse_rules() {
    let ok = sessions::parse_session_bytes(session_json(7, "s-7", "idle", T).as_bytes());
    let ParsedFile::Record(r) = ok else { panic!("정상 파일") };
    assert_eq!((r.pid, r.session_id.as_str(), r.status, r.status_updated_at_ms), (7, "s-7", Some(SessionStatus::Idle), T));
    assert_eq!(r.name.as_deref(), Some("데모"));

    let bad_json = sessions::parse_session_bytes(b"{not json");
    assert_eq!(bad_json, ParsedFile::Unknown { reason: UnknownReason::BadJson, pid: None, session_id: None });
    assert!(matches!(sessions::parse_session_bytes(b"[1,2]"), ParsedFile::Unknown { reason: UnknownReason::BadJson, .. }));
    assert!(matches!(sessions::parse_session_bytes(&[0xff, 0xfe]), ParsedFile::Unknown { reason: UnknownReason::BadJson, .. }));

    for (body, what) in [
        (format!(r#"{{"sessionId":"s","status":"idle","statusUpdatedAt":{T}}}"#), "pid 없음"),
        (format!(r#"{{"pid":"7","sessionId":"s","status":"idle","statusUpdatedAt":{T}}}"#), "pid 문자열"),
        (format!(r#"{{"pid":0,"sessionId":"s","status":"idle","statusUpdatedAt":{T}}}"#), "pid 0"),
        (format!(r#"{{"pid":7,"status":"idle","statusUpdatedAt":{T}}}"#), "sessionId 없음"),
        (format!(r#"{{"pid":7,"sessionId":"a b","status":"idle","statusUpdatedAt":{T}}}"#), "sessionId 모양"),
        (format!(r#"{{"pid":7,"sessionId":"s","statusUpdatedAt":{T}}}"#), "status 없음"),
        (r#"{"pid":7,"sessionId":"s","status":"idle"}"#.to_owned(), "statusUpdatedAt 없음"),
        (r#"{"pid":7,"sessionId":"s","status":"idle","statusUpdatedAt":1762900000}"#.to_owned(), "초 단위로 보이는 시각"),
        (r#"{"pid":7,"sessionId":"s","status":"idle","statusUpdatedAt":"2025-11-12"}"#.to_owned(), "문자열 시각"),
    ] {
        assert!(
            matches!(sessions::parse_session_bytes(body.as_bytes()), ParsedFile::Unknown { reason: UnknownReason::MissingKey, .. }),
            "{what}"
        );
    }
    // 알 수 없는 status: 레코드는 나오되 status=None, raw_status 는 식별자 모양만
    let ParsedFile::Record(u) = sessions::parse_session_bytes(session_json(8, "s-8", "thinking", T).as_bytes()) else { panic!() };
    assert_eq!((u.status, u.raw_status.as_str()), (None, "thinking"));
    let weird = format!(r#"{{"pid":8,"sessionId":"s-8","status":"{} 이상","statusUpdatedAt":{T}}}"#, "x");
    let ParsedFile::Record(u) = sessions::parse_session_bytes(weird.as_bytes()) else { panic!() };
    assert_eq!(u.raw_status, "(가림)");
    // 토큰 모양 cwd·name 은 가린다, cwd·name 이 없어도 상태는 판정한다(판단 J-2)
    let fake = format!("{}{}", "ghp_", "A1b2".repeat(9));
    let body = format!(r#"{{"pid":9,"sessionId":"s-9","cwd":"C:\\k\\{fake}","name":"{fake}","status":"busy","statusUpdatedAt":{T},"secret":"{fake}"}}"#);
    let ParsedFile::Record(m) = sessions::parse_session_bytes(body.as_bytes()) else { panic!() };
    assert_eq!((m.cwd_label.as_deref(), m.name.as_deref()), (Some("(가림)"), Some("(가림)")));
    assert!(!format!("{m:?}").contains(&fake), "허용 키 밖 값(secret)은 꺼내지 않는다");
    let bare = format!(r#"{{"pid":10,"sessionId":"s-10","status":"busy","statusUpdatedAt":{T}}}"#);
    let ParsedFile::Record(b) = sessions::parse_session_bytes(bare.as_bytes()) else { panic!() };
    assert_eq!((b.cwd_label, b.name, b.status), (None, None, Some(SessionStatus::Working)));
}

/// 바뀌지 않은 파일은 다시 열지 않고, pid 확인은 매번 한다. 프로세스가 끝나면 `Ended` 를 한 번만 낸다(F-04.10).
#[test]
fn unchanged_files_are_not_reopened_and_gone_pid_ends_once() {
    let home = fake_home("watch");
    write(&home, "777.json", &session_json(777, "sess-777", "busy", T));
    let alive = FakeProbe::default().with(777, ProcProbe::Alive { created_ms: T - 1_000 });
    let mut w = SessionWatcher::new();
    let r1 = w.poll(&home, &alive, T);
    assert_eq!(r1.opened, vec!["777.json".to_owned()]);
    assert_eq!(r1.signals.len(), 1);
    let r2 = w.poll(&home, &alive, T + 5_000);
    assert!(r2.opened.is_empty(), "크기·수정 시각이 같으면 다시 열지 않는다");
    assert!(r2.signals.is_empty());
    assert_eq!(alive.asked.borrow().len(), 2, "pid 확인은 매 주기");

    let gone = FakeProbe::default().with(777, ProcProbe::Gone);
    let r3 = w.poll(&home, &gone, T + 10_000);
    assert_eq!(r3.signals.len(), 1);
    assert_eq!(r3.signals[0].kind, FileSignalKind::Ended(EndCause::ProcessGone));
    assert_eq!(r3.signals[0].session_id.as_deref(), Some("sess-777"));
    let r4 = w.poll(&home, &gone, T + 15_000);
    assert!(r4.signals.is_empty(), "끝남은 한 번만");
}

/// PID 재사용: 그 번호의 프로세스 생성 시각이 statusUpdatedAt(+2초)보다 늦으면 다른 프로세스 → ended.
#[test]
fn pid_reuse_is_detected_by_creation_time() {
    assert_eq!(sessions::end_cause(ProcProbe::Alive { created_ms: T - 5 }, Some(T)), None);
    assert_eq!(sessions::end_cause(ProcProbe::Alive { created_ms: T + 2_000 }, Some(T)), None, "여유 2초 안");
    assert_eq!(sessions::end_cause(ProcProbe::Alive { created_ms: T + 2_001 }, Some(T)), Some(EndCause::PidReused));
    assert_eq!(sessions::end_cause(ProcProbe::Gone, Some(T)), Some(EndCause::ProcessGone));
    assert_eq!(sessions::end_cause(ProcProbe::Unverifiable, Some(T)), None, "확인할 수 없으면 판정하지 않는다");

    let home = fake_home("reuse");
    write(&home, "888.json", &session_json(888, "sess-888", "idle", T));
    let reused = FakeProbe::default().with(888, ProcProbe::Alive { created_ms: T + 60_000 });
    let mut w = SessionWatcher::new();
    let r = w.poll(&home, &reused, T + 120_000);
    assert!(r.signals.iter().any(|s| s.kind == FileSignalKind::Ended(EndCause::PidReused)));
}

/// 파일이 사라지고 프로세스도 끝났으면 ended 후 잊는다. 폴더가 없으면 아무것도 열지 않는다.
#[test]
fn vanished_file_and_missing_dir() {
    let base = fake_home("vanish");
    // 세션 폴더가 없는 홈
    let empty = base.parent().unwrap().join("no-sessions-home");
    std::fs::create_dir_all(&empty).unwrap();
    let mut w = SessionWatcher::new();
    let r = w.poll(&empty, &FakeProbe::default(), T);
    assert!(!r.dir_present && r.opened.is_empty() && r.signals.is_empty());

    // 기억한 파일이 다른 홈에서 사라진 것처럼: 같은 watcher 로 세션 폴더 없는 홈을 본다
    write(&base, "901.json", &session_json(901, "sess-901", "busy", T));
    let mut w = SessionWatcher::new();
    let alive = FakeProbe::default().with(901, ProcProbe::Alive { created_ms: T - 1 });
    w.poll(&base, &alive, T);
    assert_eq!(w.known_len(), 1);
    let r = w.poll(&empty, &alive, T + 5_000);
    assert!(r.signals.is_empty(), "프로세스가 살아 있으면 끝남으로 내리지 않는다");
    assert_eq!(w.known_len(), 1);
    let gone = FakeProbe::default().with(901, ProcProbe::Gone);
    let r = w.poll(&empty, &gone, T + 10_000);
    assert_eq!(r.signals.len(), 1);
    assert_eq!(r.signals[0].kind, FileSignalKind::Ended(EndCause::ProcessGone));
    assert_eq!(w.known_len(), 0, "끝난 뒤 잊는다");
}

/// 실제 프로세스 확인(읽기 전용): 이 시험 프로세스는 살아 있고 생성 시각이 지금 이전, 없는 번호는 없음.
#[test]
fn real_probe_on_self_and_on_missing_pid() {
    let me = std::process::id();
    match WinProcessProbe.probe(me) {
        ProcProbe::Alive { created_ms } => {
            assert!(created_ms > 0 && created_ms <= pcdeck_core::now_ms(), "생성 시각 {created_ms}");
        }
        other => panic!("자기 프로세스는 살아 있어야 함: {other:?}"),
    }
    // 이렇게 큰 번호의 프로세스는 없다(OpenProcess = ERROR_INVALID_PARAMETER → Gone)
    assert_eq!(WinProcessProbe.probe(0xFFFF_FFF1), ProcProbe::Gone);
    assert_eq!(WinProcessProbe.probe(0), ProcProbe::Unverifiable);
    assert_eq!(sessions::filetime_to_unix_ms(116_444_736_000_000_000), 0);
    assert_eq!(sessions::filetime_to_unix_ms(116_444_736_000_000_000 + 10_000), 1);
}

/// 한글 폴더 이름(cp949 함정 — UTF-8 고정) 이 그대로 라벨이 된다.
#[test]
fn korean_cwd_label_survives() {
    let home = fake_home("hangul");
    let body = format!(r#"{{"pid":31,"sessionId":"s-31","cwd":"C:\\작업\\한글 폴더","status":"idle","statusUpdatedAt":{T},"name":"세션 이름"}}"#);
    write(&home, "31.json", &body);
    let mut w = SessionWatcher::new();
    let r = w.poll(&home, &FakeProbe::default(), T);
    assert_eq!(r.signals[0].cwd_label.as_deref(), Some("한글 폴더"));
    assert_eq!(r.signals[0].name.as_deref(), Some("세션 이름"));
}


/// 정적 검사(AC-21 둘째 줄의 코어 쪽, R4-T5a 로 범위 확대): `claude/**`(하위 폴더 `receiver/`·`hookcfg/` 포함) 소스의 파일 열기·
/// 교체·폴더 목록 호출은 아래 허용 지점뿐이다. 세션 폴더(`~/.claude/sessions` — `.key` 카나리가 있을 수 있는 곳)를 여는 것은
/// `sessions.rs::open_limited` 1곳이고, 나머지는 각자 자기 파일만 다룬다:
/// - `sessions.rs` `open_limited` — 세션 파일(허용 이름 `^[0-9]+\.json$` 만 타입으로 받음, D-6) + `poll` 의 폴더 목록 1곳
/// - `receiver/runfiles.rs` — pcdeck 데이터 폴더 `run/` 의 토큰·공지 파일(읽기 1·평문 쓰기 1·소유자 전용 쓰기 1, R4-T2)
/// - `hookcfg/fileio.rs` — Claude 사용자 설정 파일·임시 파일·되돌림 기록(읽기 1·새로 만들기 1·임시 쓰기 1·`ReplaceFileW` 1·
///   폴더 목록 1, R4-T3)
/// - `receiver/client.rs` `open` — 이름 있는 파이프(`\\.\pipe\…`) 연결 1곳. 파일이 아니지만 `CreateFileW` 라 목록에 올린다.
///
/// `use` 문(가져오기)과 `#[cfg(test)]` 아래 시험 코드는 세지 않는다. 음성 대조군: 최상위·하위 폴더 각각에 열기 호출을 넣으면 걸리고,
/// 허용 파일 안이라도 다른 함수에 넣으면 걸린다.
#[test]
fn single_open_point_static_check() {
    let dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("src").join("claude");
    let files = read_tree(&dir);
    assert!(files.contains_key("sessions.rs") && files.contains_key("receiver/runfiles.rs") && files.contains_key("hookcfg/fileio.rs"));
    assert!(files.keys().any(|k| k.starts_with("receiver/")) && files.keys().any(|k| k.starts_with("hookcfg/")), "하위 폴더까지 읽음");
    assert!(files.len() >= 20, "claude/** 파일 {}개", files.len());
    let allowed: Vec<(String, String, String)> = [
        ("hookcfg/fileio.rs", "File::open", "read_capped"),
        ("hookcfg/fileio.rs", "OpenOptions::new", "create_new"),
        ("hookcfg/fileio.rs", "OpenOptions::new", "write_temp"),
        ("hookcfg/fileio.rs", "ReplaceFile", "replace"),
        ("receiver/client.rs", "CreateFile", "open"),
        ("receiver/runfiles.rs", "File::open", "read_capped"),
        ("receiver/runfiles.rs", "fs::write(", "write_plain"),
        ("receiver/runfiles.rs", "CreateFile", "write_private"),
        ("sessions.rs", "OpenOptions::new", "open_limited"),
    ]
    .iter()
    .map(|(f, p, n)| ((*f).to_owned(), (*p).to_owned(), (*n).to_owned()))
    .collect();
    assert_eq!(scan_open_calls(&files), allowed, "열기·교체 지점 = 허용 목록");
    let lists: Vec<(String, usize)> =
        files.iter().map(|(n, t)| (n.clone(), product_code(t).matches("read_dir(").count())).filter(|(_, c)| *c > 0).collect();
    assert_eq!(lists, vec![("hookcfg/fileio.rs".to_owned(), 1), ("sessions.rs".to_owned(), 1)], "폴더 목록 = fileio 1곳 + sessions 1곳");

    // 음성 대조군 — 최상위 파일
    let mut injected = files.clone();
    injected.get_mut("ingest.rs").unwrap().push_str("\nfn sneaky() { let _ = std::fs::read_to_string(\"x\"); }\n");
    assert_eq!(scan_open_calls(&injected).len(), allowed.len() + 1, "최상위 파일에 넣은 열기 호출이 걸려야 함");
    // 하위 폴더(T5a 이전 검사가 못 보던 곳)
    for sub in ["receiver/sink.rs", "hookcfg/service.rs"] {
        let mut injected = files.clone();
        injected.get_mut(sub).unwrap().push_str("\nfn sneaky() { let _ = std::fs::File::open(\"y\"); }\n");
        let found = scan_open_calls(&injected);
        assert!(found.iter().any(|(f, _, n)| f == sub && n == "sneaky"), "{sub} 에 넣은 열기 호출이 걸려야 함: {found:?}");
    }
    // 허용 파일 안이라도 다른 함수
    let mut injected = files.clone();
    injected.get_mut("hookcfg/fileio.rs").unwrap().push_str("\npub fn other(a: &HSTRING, b: &HSTRING) { let _ = unsafe { ReplaceFileW(a, b, PCWSTR::null(), REPLACE_FILE_FLAGS(0), None, None) }; }\n");
    assert_ne!(scan_open_calls(&injected), allowed, "허용 파일의 다른 함수에서 부른 교체가 걸려야 함");
    let mut injected = files.clone();
    injected.get_mut("sessions.rs").unwrap().push_str("\nfn other() { let _ = std::fs::File::open(\"y\"); }\n");
    assert_eq!(scan_open_calls(&injected).len(), allowed.len() + 1);
    // `#[cfg(test)]` 위로 올린 시험 흉내는 제품 코드로 본다(아래만 면제)
    let mut injected = files.clone();
    injected.get_mut("mask.rs").unwrap().insert_str(0, "fn early() { let _ = std::fs::read(\"z\"); }\n");
    assert_eq!(scan_open_calls(&injected).len(), allowed.len() + 1);
}

/// 이동·복사 계열(`fs::rename`·`MoveFile*`·`CopyFile*`)은 여기서 보지 않는다 — 저장소 전체를 보는 정리 경로 검사기
/// (`tools/check_cleanup_paths.py` ②, 허용 = storage `move.rs`·safemode 1건·`ReplaceFile` 은 `hookcfg/fileio.rs` 고정 건수)의 몫.
const OPEN_PATTERNS: &[&str] =
    &["File::open", "File::create", "OpenOptions::new", "fs::read(", "read_to_string(", "CreateFile", "fs::write(", "ReplaceFile"];

/// `claude/**` 의 `.rs` 전부 — 키 = `claude/` 기준 상대 경로(`/` 구분).
fn read_tree(dir: &Path) -> BTreeMap<String, String> {
    fn walk(base: &Path, dir: &Path, out: &mut BTreeMap<String, String>) {
        for e in std::fs::read_dir(dir).unwrap() {
            let p = e.unwrap().path();
            if p.is_dir() {
                walk(base, &p, out);
            } else if p.extension().is_some_and(|x| x == "rs") {
                let rel = p.strip_prefix(base).unwrap().components().map(|c| c.as_os_str().to_string_lossy().into_owned()).collect::<Vec<_>>().join("/");
                out.insert(rel, std::fs::read_to_string(&p).unwrap());
            }
        }
    }
    let mut out = BTreeMap::new();
    walk(dir, dir, &mut out);
    out
}

/// 주석·`use` 문을 빼고 `#[cfg(test)]` 앞까지의 제품 코드에서 열기 호출을 찾아 (파일, 패턴, 감싼 함수) 목록.
fn scan_open_calls(files: &BTreeMap<String, String>) -> Vec<(String, String, String)> {
    let mut out = Vec::new();
    for (name, text) in files {
        let code = product_code(text);
        let mut current_fn = String::new();
        for line in code.lines() {
            if let Some(i) = line.find("fn ") {
                let rest = &line[i + 3..];
                current_fn = rest.chars().take_while(|c| c.is_alphanumeric() || *c == '_').collect();
            }
            for p in OPEN_PATTERNS {
                if line.contains(p) {
                    out.push((name.clone(), (*p).to_owned(), current_fn.clone()));
                }
            }
        }
    }
    out
}

/// `//` 주석(문서 주석 포함)을 줄 단위로 지우고, `use …;` 문(여러 줄 포함)을 비우고, `#[cfg(test)]` 줄부터 끝까지 버린다.
/// 문자열 안의 `//` 는 이 소스들의 열기 호출 줄에 없다.
fn product_code(text: &str) -> String {
    let mut out = Vec::new();
    let mut in_use = false;
    for l in text.lines() {
        if l.trim_start().starts_with("#[cfg(test)]") {
            break;
        }
        let l = match l.find("//") {
            Some(i) => &l[..i],
            None => l,
        };
        let t = l.trim_start();
        if in_use || t.starts_with("use ") || t.starts_with("pub use ") || t.starts_with("pub(crate) use ") {
            in_use = !l.contains(';');
            out.push("");
            continue;
        }
        out.push(l);
    }
    out.join("\n")
}
