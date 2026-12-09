//! 다리의 구글 캘린더 명령 (R7 S4) — 봉투를 한 번 풀어 이름으로 묶음을 고르는 순서, 손잡이 없음, 실제 손잡이(꺼짐 — 요청 0)로
//! 상태·주소 저장·지우기 응답에 주소가 없음. 시험 홈은 %TEMP% 아래 새 폴더(R-018 — 프로세스 끝에 정리).

use super::*;
use pcdeck_core::calendar::service::CalendarHandle;
use pcdeck_core::home::{DataHome, ENV_HOME, MapEnv, ProtectedRoots, RunMode};
use pcdeck_core::json::{self, Value};

/// 진짜처럼 보이지 않는 시험 주소(SPEC §4.3 모양 — 호스트만 맞고 사용자 부분은 `.invalid`).
const FAKE_ADDRESS: &str = "https://calendar.google.com/calendar/ical/example%40example.invalid/private-0000/basic.ics";

struct NoHost;

impl Host for NoHost {
    fn mode_engine(&mut self) -> Result<Arc<Engine>, CoreError> {
        panic!("캘린더 시험은 모드 엔진을 부르지 않는다")
    }
    fn overview(&mut self) -> Result<Overview, CoreError> {
        panic!("캘린더 시험은 R1 명령을 부르지 않는다")
    }
    fn processes_top(&mut self, _: usize) -> Result<Payload, CoreError> {
        panic!("캘린더 시험은 R1 명령을 부르지 않는다")
    }
    fn config_get(&mut self, _: Option<&[String]>) -> Result<Vec<SettingEntry>, CoreError> {
        panic!("캘린더 시험은 R1 명령을 부르지 않는다")
    }
    fn config_set(&mut self, _: &str, _: &str) -> Result<SettingEntry, CoreError> {
        panic!("캘린더 시험은 R1 명령을 부르지 않는다")
    }
    fn diagnostics(&mut self) -> Result<Payload, CoreError> {
        panic!("캘린더 시험은 R1 명령을 부르지 않는다")
    }
    fn safemode_clear(&mut self) -> Result<bool, CoreError> {
        panic!("캘린더 시험은 R1 명령을 부르지 않는다")
    }
    fn subscribe_overview(&mut self) {
        panic!("캘린더 시험은 R1 명령을 부르지 않는다")
    }
}

fn ask(cmd: &str, args: &str) -> String {
    let text = if args.is_empty() {
        format!(r#"{{"v":1,"id":7,"cmd":"{cmd}"}}"#)
    } else {
        format!(r#"{{"v":1,"id":7,"cmd":"{cmd}","args":{args}}}"#)
    };
    handle(&text, &mut NoHost)
}

fn code_of(out: &str) -> String {
    let v = json::parse(out).unwrap();
    v.get("error").and_then(|e| e.get("code")).and_then(Value::as_str).unwrap_or("").to_owned()
}

/// 손잡이가 없을 때·모르는 이름·봉투 오류 — 어느 쪽도 해석기를 두 번 거치지 않고 한 답을 낸다. 이 시험이 끝나면 손잡이 자리는 비어 있다.
#[test]
fn calendar_commands_route_through_one_envelope_and_handle_slot() {
    let _g = crate::calendar_ui::test_lock();
    assert!(crate::calendar_ui::with_handle(|_| ()).is_none(), "다른 시험이 손잡이를 남기지 않았다");
    // 손잡이 없음(안전 모드·시작 실패) → LOCAL_REFUSED, 응답에 주소 없음
    let out = ask("calendar.status", "");
    assert_eq!(code_of(&out), "LOCAL_REFUSED", "{out}");
    assert!(out.contains(pcdeck_core::i18n::ko(CALENDAR_UNAVAILABLE_KEY)));
    let out = ask("calendar.set_address", &format!(r#"{{"address":"{FAKE_ADDRESS}"}}"#));
    assert!(!out.contains("calendar.google.com") && !out.contains("example"), "{out}");
    assert_eq!(code_of(&out), "LOCAL_REFUSED");
    // 모르는 캘린더 명령 → UNSUPPORTED_TYPE, 인자 키 틀림 → INVALID_REQUEST(코어 규칙), 봉투 틀림 → INVALID_REQUEST
    assert_eq!(code_of(&ask("calendar.delete_everything", "")), "UNSUPPORTED_TYPE");
    assert_eq!(code_of(&ask("calendar.status", r#"{"x":1}"#)), "INVALID_REQUEST");
    assert_eq!(code_of(&handle(r#"{"v":1,"id":7,"cmd":"calendar.status","args":{},"extra":1}"#, &mut NoHost)), "INVALID_REQUEST");
    assert_eq!(code_of(&handle("not json", &mut NoHost)), "INVALID_REQUEST");
    // 내 기기 묶음도 같은 길(봉투 한 번) — 대시보드가 받지 않는 명령은 그대로 거부
    assert_eq!(code_of(&ask("peers.events", "")), "UNSUPPORTED_TYPE");
}

/// 실제 손잡이(꺼짐 — 요청 0): 상태·저장·지우기·새로 고침 응답 어디에도 주소가 없다. 주소 저장은 작업 스레드 길(`Routed::Mode`).
#[test]
fn calendar_status_reply_has_no_address() {
    let _g = crate::calendar_ui::test_lock();
    let root = crate::test_dir::fresh_path("pcdeck-bin-unit-calendar", "h");
    crate::test_dir::own(&root);
    std::fs::create_dir_all(&root).unwrap();
    let home = DataHome::resolve(
        RunMode::Test,
        &MapEnv::default().with(ENV_HOME, root.as_os_str()),
        ProtectedRoots { production: std::env::temp_dir().join("pcdeck-bin-unit-fake-prod"), others: Vec::new(), broad: Vec::new() },
    )
    .unwrap();
    let h = CalendarHandle::start_system(&home, false, || {}).unwrap();
    crate::calendar_ui::put_handle_for_test(Some(h));
    let status = ask("calendar.status", "");
    let v = json::parse(&status).unwrap();
    let ok = v.get("ok").unwrap_or_else(|| panic!("{status}"));
    assert_eq!(ok.get("state").and_then(Value::as_str), Some("off"));
    assert_eq!(ok.get("has_address").and_then(Value::as_bool), Some(false));
    // 저장은 작업 스레드 길 — 화면 스레드에서 DPAPI·파일 쓰기를 하지 않는다
    let text = format!(r#"{{"v":1,"id":8,"cmd":"calendar.set_address","args":{{"address":"{FAKE_ADDRESS}"}}}}"#);
    let job = match route(&text, &mut NoHost) {
        Routed::Mode(job) => job,
        _ => panic!("set_address 는 작업 스레드 길이어야 한다"),
    };
    assert_eq!(job.command_name(), "calendar.set_address");
    let saved = job.run().text;
    assert!(saved.contains("\"saved\":true") && saved.contains("저장됨"), "{saved}");
    let after = ask("calendar.status", "");
    for out in [&saved, &after] {
        assert!(!out.contains("calendar.google.com") && !out.contains("example") && !out.contains("private-0000"), "주소가 응답에: {out}");
    }
    assert!(after.contains("\"has_address\":true") && after.contains("\"state\":\"off\""), "{after}");
    // 잘못된 주소 → 코어 거부 문구, 주소 원문 없음
    let bad = format!(r#"{{"v":1,"id":9,"cmd":"calendar.set_address","args":{{"address":"https://evil.example/calendar/ical/x/basic.ics"}}}}"#);
    let out = match route(&bad, &mut NoHost) {
        Routed::Mode(job) => job.run().text,
        _ => panic!("작업 길"),
    };
    assert!(out.contains(pcdeck_core::calendar::url::reject_ko()) && !out.contains("evil"), "{out}");
    // 꺼짐이면 새로 고침은 줄에 넣지 않는다(요청 0)
    assert!(ask("calendar.refresh", "").contains("\"queued\":false"));
    let cleared = match route(r#"{"v":1,"id":10,"cmd":"calendar.clear_address"}"#, &mut NoHost) {
        Routed::Mode(job) => job.run().text,
        _ => panic!("clear_address 는 작업 스레드 길"),
    };
    assert!(cleared.contains("\"cleared\":true"), "{cleared}");
    let h = crate::calendar_ui::put_handle_for_test(None).unwrap();
    assert_eq!(h.requests(), 0, "꺼진 손잡이는 요청 0");
    h.shutdown();
}
