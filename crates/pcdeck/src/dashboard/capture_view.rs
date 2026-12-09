//! 다리 전용 명령 `dashboard.capture_view` — "도구 → 이 PC 정보" 화면이 보이기 시작했다·끝났다를 페이지가 알린다 (R12-T6, SPEC-R12 §10 M-7 ①).
//!
//! `dashboard.protected_names`·`bar.monitors` 와 같은 **대시보드 호스트 전용** 명령이다 — core 의 IF-09 명령 표에 없고, 다리([`super::bridge::route`])가
//! 봉투를 한 번 푼 뒤 이 이름이면 화면 스레드에서 바로 답한다(창 속성 호출 둘 — 기다림 없음).
//!
//! | 인자 | 응답 `ok` |
//! |---|---|
//! | `sensitive`(참/거짓 — 이 PC 정보 화면이 지금 보이는가) | `{wanted, excluded}` — `wanted` = 설정 `capture_exclude` 가 켜져 있는가, `excluded` = 다시 읽은 대시보드 창의 표시 선호가 "캡처 제외" 인가 |
//!
//! 동작(호스트 = `host::AppHost` → `dashboard::capture_view`):
//! - `sensitive:true` 이고 설정이 켜져 있으면 대시보드 창에 `SetWindowDisplayAffinity(WDA_EXCLUDEFROMCAPTURE)` 를 걸고 `GetWindowDisplayAffinity` 로 확인한다.
//!   설정이 꺼져 있으면 창을 건드리지 않는다(사용자가 끈 설정을 화면 하나가 뒤집지 않는다).
//! - `sensitive:false` 면 창을 **설정이 정한 상태**로 되돌린다(F-01.14 — 대시보드 창은 열려 있는 동안 `capture_exclude` 를 따른다, `mod.rs::open`).
//!   그래서 설정이 켜져 있는 동안은 다른 화면에서도 제외가 유지된다 — M-7 ① 의 "다른 화면으로 가면 푼다" 를 기존 F-01.14 보다 약하게 읽지 않는다.
//! - 화면은 `sensitive:true` 응답에서 `wanted && !excluded` 이면 "PC 정보가 화면 공유에 보일 수 있습니다" 를 보인다(지원 안 됨·실패).
//!
//! 근거(learn.microsoft.com — 회차 보고 evidence): `SetWindowDisplayAffinity` 는 최상위 창 단위이고 `WDA_EXCLUDEFROMCAPTURE` 는 Windows 10 2004 부터,
//! 그 전 판에서는 `WDA_MONITOR` 처럼 동작한다 — 그래서 다시 읽은 값으로만 "걸렸다" 고 말한다.

use pcdeck_core::error::CoreError;
use pcdeck_core::ipc::Response;
use pcdeck_core::json::{self, Object, Value};

pub const CMD: &str = "dashboard.capture_view";

/// 호스트가 한 일의 결과.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct CaptureView {
    /// 설정 `capture_exclude` 가 켜져 있는가(모르면 참 — 기본값 F-D13)
    pub wanted: bool,
    /// 다시 읽은 창의 표시 선호가 캡처 제외인가
    pub excluded: bool,
}

/// 인자 `{sensitive: bool}` 만 받는다(다른 키·다른 종류 = `INVALID_REQUEST`).
pub fn parse(args: &Object) -> Result<bool, CoreError> {
    if args.keys().any(|k| k != "sensitive") {
        return Err(CoreError::invalid_text("request.args_unknown_key"));
    }
    args.get("sensitive").and_then(Value::as_bool).ok_or_else(|| CoreError::invalid_text("host.sensitive_bool"))
}

/// 응답 본문 (순수 — 시험 대상).
pub fn value(v: CaptureView) -> Value {
    Value::object([("wanted", Value::from(v.wanted)), ("excluded", Value::from(v.excluded))])
}

/// 응답 문자열. `apply` = 호스트에 넘길 일(인자를 푼 뒤에만 부른다).
pub fn reply(id: i64, args: &Object, apply: impl FnOnce(bool) -> CaptureView) -> String {
    match parse(args) {
        Ok(sensitive) => json::to_string(&Value::object([("id", Value::from(id)), ("ok", value(apply(sensitive)))])),
        Err(e) => Response::error(Some(id), e).to_json(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn args(text: &str) -> Object {
        match json::parse(text).unwrap() {
            Value::Object(o) => o,
            _ => panic!(),
        }
    }

    #[test]
    fn only_a_boolean_sensitive_is_accepted() {
        assert_eq!(parse(&args(r#"{"sensitive":true}"#)).unwrap(), true);
        assert_eq!(parse(&args(r#"{"sensitive":false}"#)).unwrap(), false);
        for bad in [r#"{}"#, r#"{"sensitive":1}"#, r#"{"sensitive":"yes"}"#, r#"{"sensitive":true,"hwnd":5}"#] {
            assert!(parse(&args(bad)).is_err(), "{bad}");
        }
    }

    #[test]
    fn reply_carries_both_flags_and_calls_the_host_only_after_parsing() {
        let mut called = None;
        let out = reply(4, &args(r#"{"sensitive":true}"#), |s| {
            called = Some(s);
            CaptureView { wanted: true, excluded: false }
        });
        assert_eq!(called, Some(true));
        let v = json::parse(&out).unwrap();
        assert_eq!(v.get("id").and_then(Value::as_i64), Some(4));
        let ok = v.get("ok").unwrap();
        assert_eq!((ok.get("wanted"), ok.get("excluded")), (Some(&Value::Bool(true)), Some(&Value::Bool(false))));
        let mut touched = false;
        let bad = reply(5, &args(r#"{"sensitive":"x"}"#), |_| {
            touched = true;
            CaptureView::default()
        });
        assert!(bad.contains("INVALID_REQUEST") && !touched, "{bad}");
    }
}
