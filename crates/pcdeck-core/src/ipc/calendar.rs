//! IF-09 구글 캘린더 명령 (03 §5.10 일정 행, SPEC-R7 S4 §4.1) — 대시보드 설정 탭 "일정" 칸이 쓴다. 처리 대상은
//! [`crate::calendar::service::CalendarHandle`]. 이 파일은 파일·네트워크에 직접 접근하지 않는다.
//!
//! | 명령 | 인자 | 응답 `ok` | 오류 |
//! |---|---|---|---|
//! | `calendar.status` | 없음 | `{enabled, has_address, state, status, status_ko, minutes_since_success, today_count, unsupported_recurrence, unparsed, truncated, next_retry_min, problem_code, reason, reason_ko}` — **주소·제목 없음** | — |
//! | `calendar.set_address` | `address`(문자열) | `{saved:true, status, status_ko}`(저장됨) | `INVALID_REQUEST`(`calendar.address_rejected`), `INTERNAL` |
//! | `calendar.clear_address` | 없음 | `{cleared}` — 주소가 있었는가 | `INTERNAL` |
//! | `calendar.refresh` | 없음 | `{queued}` — 꺼져 있거나 주소가 없으면 `false` | — |
//!
//! `state` = `off`·`no_address`·`unreadable`·`checking`·`connected`·`failed`. 켬·끔은 이 묶음이 아니라 `config.set
//! calendar_google_enabled`(IF-08 — 소비 모듈 `calendar_reader` 가 반영 뒤 ack).
//!
//! **주소 위생**: `set_address` 의 주소 글자는 해석한 인자에서 꺼내(복사하지 않고 옮겨) [`AddressArg`] 로만 들고, 남은 인자 값은 명령을
//! 만든 뒤 지운다(`pairing.enter_code` 와 같은 방식 — `ipc/peers.rs`). `AddressArg` 는 `Debug` 에 값이 없고 버릴 때 지운다. 응답·오류
//! 문구에 주소를 넣지 않는다. 남는 사본(보고 대상): 화면 다리가 받은 요청 원문 글자와 JSON 해석기 안의 임시 버퍼 — 다리 쪽은 요청
//! 글자를 해석한 뒤 지워야 한다(앱 연결 회차). **이 명령들은 화면에서만 들어온다** — 기기 간 메시지 처리기에는 대응 경로가 없다.

use super::modes::only_keys;
use super::request::{Args, RequestError, envelope};
use crate::calendar::service::{CalendarError, CalendarHandle, CalendarStatus};
use crate::error::{CoreError, ErrorCode};
use crate::i18n::Msg;
use crate::json::{Object, Value};

/// 주소 거부 문구의 키(문구 표 `resp_calendar.rs`).
pub const REJECT_KEY: &str = crate::calendar::url::REJECT_KEY;

/// 주소 거부 오류 — 응답 `message` 는 지금 언어, `message_ko` 는 한국어 거부 문구(SPEC-R13 D-2 의 첫 적용 경로).
pub fn rejected() -> CoreError {
    CoreError::localized(ErrorCode::InvalidRequest, Msg::new(REJECT_KEY))
}

/// 주소 글자 상한(검사 표의 2048 바이트보다 넉넉히 — 넘으면 검사 전에 거부).
pub const MAX_ADDRESS_ARG: usize = 4096;

/// 주소 인자 — `Debug` 에 값이 없고 버릴 때 지운다.
#[derive(PartialEq, Eq)]
pub struct AddressArg(String);

impl AddressArg {
    /// 글자를 꺼낸다(이 값은 빈 글자가 된다 — 꺼낸 쪽이 지울 책임).
    pub fn take(&mut self) -> String {
        std::mem::take(&mut self.0)
    }
}

impl Clone for AddressArg {
    fn clone(&self) -> Self {
        AddressArg(self.0.clone())
    }
}

impl std::fmt::Debug for AddressArg {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("AddressArg(…)")
    }
}

impl Drop for AddressArg {
    fn drop(&mut self) {
        crate::peers::crypto::wipe_string(&mut self.0);
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum CalendarCommand {
    Status,
    SetAddress { address: AddressArg },
    ClearAddress,
    Refresh,
}

impl CalendarCommand {
    pub const NAMES: [&'static str; 4] = ["calendar.status", "calendar.set_address", "calendar.clear_address", "calendar.refresh"];

    pub fn name(&self) -> &'static str {
        match self {
            CalendarCommand::Status => "calendar.status",
            CalendarCommand::SetAddress { .. } => "calendar.set_address",
            CalendarCommand::ClearAddress => "calendar.clear_address",
            CalendarCommand::Refresh => "calendar.refresh",
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CalendarRequest {
    pub id: i64,
    pub command: CalendarCommand,
}

/// 이 묶음의 명령 이름인가(`calendar.` 로 시작).
pub fn is_calendar_family(cmd: &str) -> bool {
    cmd.starts_with("calendar.")
}

impl CalendarRequest {
    /// 다른 묶음이면 `Ok(None)`, 이 묶음인데 모르는 명령·인자 오류면 `UNSUPPORTED_TYPE`·`INVALID_REQUEST`. 해석한 인자의 남은 글자는
    /// 명령을 만든 뒤 지운다.
    pub fn decode(text: &str) -> Result<Option<CalendarRequest>, RequestError> {
        let (id, cmd, args) = envelope(text)?;
        Self::from_args(id, &cmd, args)
    }

    /// 다리가 봉투를 한 번만 풀고([`super::request::decode_envelope`]) 명령 이름으로 묶음을 고른 뒤 넘기는 길(보안 검토 S4-07 — 주소가
    /// 든 인자를 다른 해석기들이 다시 풀지 않게). 이 묶음이 아니면 인자를 지우고 `Ok(None)`.
    pub fn from_parts(id: i64, cmd: &str, args: Object) -> Result<Option<CalendarRequest>, RequestError> {
        Self::from_args(id, cmd, Args(args))
    }

    fn from_args(id: i64, cmd: &str, mut args: Args) -> Result<Option<CalendarRequest>, RequestError> {
        if !is_calendar_family(cmd) {
            return Ok(None); // `args` 는 버릴 때 지워진다
        }
        let command = parse(cmd, &mut args);
        Ok(Some(CalendarRequest { id, command: command.map_err(|error| RequestError { id: Some(id), error })? }))
    }
}

fn parse(cmd: &str, args: &mut Object) -> Result<CalendarCommand, CoreError> {
    let none = |args: &Object, c: CalendarCommand| only_keys(args, &[]).map(|()| c);
    match cmd {
        "calendar.status" => none(args, CalendarCommand::Status),
        "calendar.clear_address" => none(args, CalendarCommand::ClearAddress),
        "calendar.refresh" => none(args, CalendarCommand::Refresh),
        "calendar.set_address" => {
            only_keys(args, &["address"])?;
            match args.remove("address") {
                Some(Value::String(s)) => {
                    let arg = AddressArg(s);
                    if arg.0.is_empty() || arg.0.len() > MAX_ADDRESS_ARG {
                        return Err(rejected());
                    }
                    Ok(CalendarCommand::SetAddress { address: arg })
                }
                Some(mut other) => {
                    super::peers::wipe_value(&mut other);
                    Err(CoreError::invalid_text("request.address_string"))
                }
                None => Err(CoreError::invalid_text("request.address_required")),
            }
        }
        _ => Err(CoreError::text(ErrorCode::UnsupportedType, "request.unsupported_cmd")),
    }
}

/// 명령 하나를 처리한다(화면 스레드 밖에서 — `set_address`·`clear_address` 는 DPAPI·파일 쓰기).
pub fn handle(h: &CalendarHandle, command: CalendarCommand) -> Result<Value, CoreError> {
    match command {
        CalendarCommand::Status => Ok(status_value(&h.status())),
        CalendarCommand::SetAddress { mut address } => {
            let mut text = address.take();
            let r = h.set_address(&mut text);
            crate::peers::crypto::wipe_string(&mut text);
            match r {
                Ok(()) => Ok(Value::object([
                    ("saved", Value::from(true)),
                    ("status", Value::from(crate::i18n::tr(crate::calendar::service::text::SAVED))),
                    ("status_ko", Value::from(crate::i18n::ko(crate::calendar::service::text::SAVED))),
                ])),
                Err(e) => Err(error(&e)),
            }
        }
        CalendarCommand::ClearAddress => h.clear_address().map(|had| Value::object([("cleared", Value::from(had))])).map_err(|e| error(&e)),
        CalendarCommand::Refresh => Ok(Value::object([("queued", Value::from(h.refresh()))])),
    }
}

/// 손잡이 오류 → IF-09 오류(주소·경로 없음).
pub fn error(e: &CalendarError) -> CoreError {
    match e {
        CalendarError::Rejected(_) => rejected(),
        CalendarError::Store(_) | CalendarError::Thread(_) => CoreError::new(ErrorCode::Internal),
    }
}

fn opt_u32(v: Option<u32>) -> Value {
    Value::from(v.map(i64::from))
}

/// `calendar.status` — 주소·제목 없음.
pub fn status_value(s: &CalendarStatus) -> Value {
    Value::object([
        ("enabled", Value::from(s.enabled)),
        ("has_address", Value::from(s.has_address)),
        ("state", Value::from(s.state.as_str())),
        ("status", Value::from(s.line(crate::i18n::current()))),
        ("status_ko", Value::from(s.line_ko())),
        ("minutes_since_success", opt_u32(s.minutes_since_success)),
        ("today_count", Value::from(i64::try_from(s.today_count).unwrap_or(i64::MAX))),
        ("unsupported_recurrence", Value::from(i64::from(s.unsupported_recurrence))),
        ("unparsed", Value::from(i64::from(s.unparsed))),
        ("truncated", Value::from(s.truncated)),
        ("next_retry_min", opt_u32(s.next_retry_min)),
        ("problem_code", Value::from(s.problem.map(|p| p.code()))),
        ("reason", Value::from(s.problem.map(|p| crate::i18n::tr(p.reason_key())))),
        ("reason_ko", Value::from(s.problem.map(|p| p.reason_ko()))),
    ])
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use super::*;
    use crate::calendar::url::reject_ko;

    fn dec(t: &str) -> Result<Option<CalendarRequest>, RequestError> {
        CalendarRequest::decode(t)
    }

    #[test]
    fn parses_commands_and_rejects_bad_args() {
        assert_eq!(dec(r#"{"v":1,"id":1,"cmd":"overview.get"}"#).unwrap(), None);
        let ok = |t: &str| dec(t).unwrap().unwrap().command;
        assert_eq!(ok(r#"{"v":1,"id":1,"cmd":"calendar.status"}"#), CalendarCommand::Status);
        assert_eq!(ok(r#"{"v":1,"id":1,"cmd":"calendar.clear_address"}"#), CalendarCommand::ClearAddress);
        assert_eq!(ok(r#"{"v":1,"id":1,"cmd":"calendar.refresh"}"#), CalendarCommand::Refresh);
        let set = ok(r#"{"v":1,"id":1,"cmd":"calendar.set_address","args":{"address":"https://example.invalid/x.ics"}}"#);
        assert!(matches!(set, CalendarCommand::SetAddress { .. }));
        assert!(!format!("{set:?}").contains("example.invalid"), "Debug 에 주소 없음");
        for t in [
            r#"{"v":1,"id":1,"cmd":"calendar.status","args":{"x":1}}"#,
            r#"{"v":1,"id":1,"cmd":"calendar.set_address"}"#,
            r#"{"v":1,"id":1,"cmd":"calendar.set_address","args":{"address":""}}"#,
            r#"{"v":1,"id":1,"cmd":"calendar.set_address","args":{"address":7}}"#,
            r#"{"v":1,"id":1,"cmd":"calendar.set_address","args":{"address":"a","extra":"b"}}"#,
        ] {
            let e = dec(t).unwrap_err();
            assert_eq!((e.id, e.error.code), (Some(1), ErrorCode::InvalidRequest), "{t}");
        }
        let long = format!(r#"{{"v":1,"id":1,"cmd":"calendar.set_address","args":{{"address":"{}"}}}}"#, "a".repeat(MAX_ADDRESS_ARG + 1));
        let long_err = dec(&long).unwrap_err().error;
        assert_eq!(long_err.message_ko, reject_ko());
        assert_eq!(long_err.text.as_ref().map(|m| m.key), Some(REJECT_KEY), "거부 문구는 문구 표 키로 — 응답 언어로 풀린다(D-2)");
        assert_eq!(dec(r#"{"v":1,"id":1,"cmd":"calendar.get_address"}"#).unwrap_err().error.code, ErrorCode::UnsupportedType);
    }
}
