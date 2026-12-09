//! 다리의 업데이트 명령 (R6 S6) — 봉투를 한 번 풀어 이름으로 묶음을 고르는 순서, 손잡이 없음(안전 모드), 실제 손잡이(배포처 없음 — 요청 0)의
//! 상태·확인·설치·다시 시작 응답, 대시보드 밖 경로가 없음. 시험 홈은 %TEMP% 아래 새 폴더(R-018 — 프로세스 끝에 정리). 인터넷에 닿는 시험 0.

use super::*;
use crate::dashboard::update_job::{put_handle_for_test, test_home, test_lock};
use pcdeck_core::json::{self, Value};
use pcdeck_core::update::service::UpdateHandle;

struct NoHost;

impl Host for NoHost {
    fn mode_engine(&mut self) -> Result<Arc<Engine>, CoreError> {
        panic!("업데이트 시험은 모드 엔진을 부르지 않는다")
    }
    fn overview(&mut self) -> Result<Overview, CoreError> {
        panic!("업데이트 시험은 R1 명령을 부르지 않는다")
    }
    fn processes_top(&mut self, _: usize) -> Result<Payload, CoreError> {
        panic!("업데이트 시험은 R1 명령을 부르지 않는다")
    }
    fn config_get(&mut self, _: Option<&[String]>) -> Result<Vec<SettingEntry>, CoreError> {
        panic!("업데이트 시험은 R1 명령을 부르지 않는다")
    }
    fn config_set(&mut self, _: &str, _: &str) -> Result<SettingEntry, CoreError> {
        panic!("업데이트 시험은 R1 명령을 부르지 않는다")
    }
    fn diagnostics(&mut self) -> Result<Payload, CoreError> {
        panic!("업데이트 시험은 R1 명령을 부르지 않는다")
    }
    fn safemode_clear(&mut self) -> Result<bool, CoreError> {
        panic!("업데이트 시험은 R1 명령을 부르지 않는다")
    }
    fn subscribe_overview(&mut self) {
        panic!("업데이트 시험은 R1 명령을 부르지 않는다")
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

fn parsed(out: &str) -> Value {
    json::parse(out).unwrap_or_else(|e| panic!("JSON 아님: {out} ({e:?})"))
}

fn code_of(out: &str) -> String {
    parsed(out).get("error").and_then(|e| e.get("code")).and_then(Value::as_str).unwrap_or("").to_owned()
}

fn ok_of(out: &str) -> Value {
    parsed(out).get("ok").cloned().unwrap_or_else(|| panic!("ok 응답이어야 함: {out}"))
}

/// 모든 `update.*` 는 화면 스레드에서 바로 답한다(`Routed::Reply`) — 작업 스레드·앱 모드 줄로 가지 않는다.
#[test]
fn update_commands_are_answered_on_the_screen_thread() {
    let _g = test_lock();
    for (cmd, args) in [("update.status", ""), ("update.check", ""), ("update.install", r#"{"version":"1.2.3"}"#), ("update.restart", "")] {
        let text = if args.is_empty() { format!(r#"{{"v":1,"id":3,"cmd":"{cmd}"}}"#) } else { format!(r#"{{"v":1,"id":3,"cmd":"{cmd}","args":{args}}}"#) };
        assert!(matches!(route(&text, &mut NoHost), Routed::Reply(_)), "{cmd}");
    }
}

/// 손잡이가 없을 때(안전 모드·시작 실패)·모르는 이름·인자 오류·봉투 오류.
#[test]
fn update_commands_without_a_handle_and_bad_requests() {
    let _g = test_lock();
    assert!(put_handle_for_test(None, None).is_none(), "다른 시험이 손잡이를 남기지 않았다");
    for (cmd, args) in [("update.status", ""), ("update.check", ""), ("update.install", r#"{"version":"1.2.3"}"#), ("update.restart", "")] {
        let out = ask(cmd, args);
        assert_eq!(code_of(&out), "LOCAL_REFUSED", "{cmd}: {out}");
        assert!(out.contains(pcdeck_core::ipc::update::text::UNAVAILABLE), "{out}");
    }
    assert_eq!(code_of(&ask("update.apply", "")), "UNSUPPORTED_TYPE");
    assert_eq!(code_of(&ask("update.status", r#"{"x":1}"#)), "INVALID_REQUEST");
    assert_eq!(code_of(&ask("update.install", "")), "INVALID_REQUEST");
    assert_eq!(code_of(&ask("update.install", r#"{"version":"1.2"}"#)), "INVALID_REQUEST");
    assert_eq!(code_of(&ask("update.install", r#"{"version":"1.2.3","url":"https://x.invalid/a.exe"}"#)), "INVALID_REQUEST");
    assert_eq!(code_of(&ask("update.install", r#"{"path":"C:\\setup.exe"}"#)), "INVALID_REQUEST");
    assert_eq!(code_of(&handle(r#"{"v":1,"id":7,"cmd":"update.status","args":{},"extra":1}"#, &mut NoHost)), "INVALID_REQUEST");
    assert_eq!(code_of(&handle("not json", &mut NoHost)), "INVALID_REQUEST");
    // 다른 묶음은 그대로(봉투를 한 번 풀어 이름으로 고르는 순서가 업데이트 묶음 때문에 바뀌지 않았다)
    assert_eq!(code_of(&ask("summary.delete", "")), "UNSUPPORTED_TYPE");
    assert_eq!(code_of(&ask("peers.events", "")), "UNSUPPORTED_TYPE");
}

/// 실제 손잡이(시험 모드 = 배포처 없음 — 요청 0): 상태·확인·설치·다시 시작 응답. 인터넷에 닿지 않는다.
#[test]
fn update_commands_with_an_offline_handle() {
    let _g = test_lock();
    let home = test_home("offline");
    let h = UpdateHandle::start_app(&home, true, || {}).unwrap();
    assert!(put_handle_for_test(Some(h), Some(home)).is_none());
    // 상태: 배포처 없음·켜짐·idle, 시험 모드에는 제거 항목을 읽을 길이 없어(환경 변수 없음) 설치 정보 없음
    let st = ok_of(&ask("update.status", ""));
    assert_eq!(st.get("source_set").and_then(Value::as_bool), Some(false));
    assert_eq!(st.get("enabled").and_then(Value::as_bool), Some(true));
    assert_eq!(st.get("state").and_then(Value::as_str), Some("idle"));
    assert_eq!(st.get("current").and_then(Value::as_str), Some(pcdeck_core::APP_VERSION));
    assert!(st.get("offered").is_some_and(Value::is_null) && st.get("reason_ko").is_some_and(Value::is_null));
    assert_eq!(st.get("can_install").and_then(Value::as_bool), Some(false));
    assert!(st.get("installed").is_some_and(Value::is_null), "{st:?}");
    assert_eq!(st.get("placement").and_then(Value::as_str), Some("none"));
    assert_eq!(st.get("restart_needed").and_then(Value::as_bool), Some(false));
    // 확인: 배포처가 없어 요청 0
    let c = ok_of(&ask("update.check", ""));
    assert_eq!(c.get("result").and_then(Value::as_str), Some("no_source"));
    assert_eq!(c.get("message_ko").and_then(Value::as_str), Some(pcdeck_core::ipc::update::text::STATUS_NO_SOURCE));
    // 설치: 제안이 없는 빌드라 시작하지 않는다 — 설치기도 앱 종료도 없다
    let i = ok_of(&ask("update.install", r#"{"version":"9.9.9"}"#));
    assert_eq!(i.get("result").and_then(Value::as_str), Some("off"));
    // 다시 시작: 설치 정보가 없으니 할 수 없다(종료 계획 없음)
    let r = ok_of(&ask("update.restart", ""));
    assert_eq!(r.get("result").and_then(Value::as_str), Some("not_possible"));
    assert!(crate::dashboard::update_job::take_restart().is_none(), "계획이 세워지지 않았다");
    let h = put_handle_for_test(None, None).unwrap();
    assert_eq!(h.requests(), 0, "배포처가 없는 손잡이는 요청 0");
    h.shutdown();
}
