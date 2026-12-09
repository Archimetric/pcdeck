//! 다리 전용 조회 `theme.get` + 알림 `theme.changed` — 대시보드가 지금 테마를 아는 길 (R13-T-A2a, SPEC-R13 D-8 · §2 구조도).
//!
//! 03 §5.10 "테마" 행은 바꾸는 길을 `config.set('ui_theme', …)` 하나로 정하고 "Windows 고대비·앱 모드 변경 알림은 화면이 직접 받는다" 고
//! 적는다. 그런데 사용자가 `dark`·`light` 를 직접 고르면 웹뷰가 받는 OS 신호(`prefers-color-scheme`)와 화면 테마가 달라진다 — 그래서
//! 앱이 정한 **지금 테마**를 읽는 조회 하나와 바뀔 때의 알림 하나를 둔다(SPEC-R13 §2 "MW → theme.changed → DASH"). 대시보드 적용은
//! 다음 Task(이 파일은 길만).
//!
//! `bar.monitors`·`dashboard.protected_names` 와 같은 **대시보드 호스트 전용** 명령이다 — core 의 IF-09 명령 표에 없고, 다리가 core 의
//! `decode_any` 보다 먼저 봉투를 읽어 이 명령일 때만 직접 답한다([`try_reply`]). 막대·패널 다리에는 이 길이 없다.
//!
//! 응답·알림 본문 `{theme, chosen, high_contrast_on, apps_light, high_contrast_overrides}`:
//! - `theme` = 지금 테마(`dark`/`light`/`high_contrast`), `chosen` = 설정 `ui_theme`(`auto`/`dark`/`light`)
//! - `high_contrast_on`·`apps_light` = 판정에 쓴 Windows 상태
//! - `high_contrast_overrides` = 직접 고른 테마를 고대비가 이기는 중 → 화면의 "Windows 고대비가 켜져 있습니다" 안내 조건(D-8)
//!
//! 알림 = `{"event":"theme.changed","data":<본문>}` — 지금 테마가 실제로 바뀔 때만(`app/theme_switch.rs`). 대시보드가 열려 있지 않으면 보내지 않는다.

use pcdeck_core::error::{CoreError, ErrorCode};
use pcdeck_core::ipc::Response;
use pcdeck_core::ipc::request::decode_envelope;
use pcdeck_core::json::{self, Value};
use pcdeck_core::ui_theme::{OsTheme, UiTheme, high_contrast_overrides, resolve};

pub const CMD: &str = "theme.get";
/// 알림 이름.
pub const EVENT_CHANGED: &str = "theme.changed";

/// 이 요청이 `theme.get` 이면 응답 문자열, 아니면 `None`(다리가 이어서 처리). 인자는 받지 않는다.
pub fn try_reply(text: &str) -> Option<String> {
    if !text.contains(CMD) {
        return None;
    }
    let (id, cmd, args) = decode_envelope(text).ok()?;
    if cmd != CMD {
        return None;
    }
    if !args.is_empty() {
        return Some(Response::error(Some(id), CoreError::new(ErrorCode::InvalidRequest)).to_json());
    }
    // 이 호출은 다리 처리 안에서 앱 상태를 빌리지 않은 채로 온다 — 빌릴 수 없으면(재진입) BUSY, 화면이 다시 묻는다
    let Some((chosen, os)) = crate::app::theme_inputs() else {
        return Some(Response::error(Some(id), CoreError::new(ErrorCode::Busy)).to_json());
    };
    Some(json::to_string(&Value::object([("id", Value::from(id)), ("ok", value(chosen, os))])))
}

/// 응답·알림 본문 (순수 — 시험 대상).
pub fn value(chosen: UiTheme, os: OsTheme) -> Value {
    Value::object([
        ("theme", Value::from(resolve(chosen, os).as_str())),
        ("chosen", Value::from(chosen.as_str())),
        ("high_contrast_on", Value::from(os.high_contrast)),
        ("apps_light", Value::from(os.apps_light)),
        ("high_contrast_overrides", Value::from(high_contrast_overrides(chosen, os))),
    ])
}

/// 알림 문자열 (순수 — 시험 대상).
fn changed_message(chosen: UiTheme, os: OsTheme) -> String {
    json::to_string(&Value::object([("event", Value::from(EVENT_CHANGED)), ("data", value(chosen, os))]))
}

/// 지금 테마가 바뀌었을 때(`app/theme_switch.rs`) — 대시보드가 열려 있으면 페이지에 알린다(없으면 아무 일 없음).
pub fn push_changed(chosen: UiTheme, os: OsTheme) {
    super::webview::post_to_page(&changed_message(chosen, os));
}

#[cfg(test)]
mod tests {
    use super::*;

    fn keys(o: &Value) -> Vec<String> {
        o.as_object().unwrap().iter().map(|(k, _)| k.to_owned()).collect()
    }

    #[test]
    fn body_shape_and_values() {
        let v = value(UiTheme::Dark, OsTheme { high_contrast: true, apps_light: true });
        assert_eq!(keys(&v), ["apps_light", "chosen", "high_contrast_on", "high_contrast_overrides", "theme"], "키 목록(정렬)");
        assert_eq!(v.get("theme").and_then(Value::as_str), Some("high_contrast"), "고대비 우선(CQ-12)");
        assert_eq!(v.get("chosen").and_then(Value::as_str), Some("dark"));
        assert_eq!(v.get("high_contrast_overrides"), Some(&Value::Bool(true)), "안내 조건");
        let auto = value(UiTheme::Auto, OsTheme { high_contrast: false, apps_light: true });
        assert_eq!(auto.get("theme").and_then(Value::as_str), Some("light"));
        assert_eq!(auto.get("high_contrast_overrides"), Some(&Value::Bool(false)));
    }

    #[test]
    fn changed_message_is_an_event_envelope() {
        let m = json::parse(&changed_message(UiTheme::Auto, OsTheme::default())).unwrap();
        assert_eq!(m.get("event").and_then(Value::as_str), Some("theme.changed"));
        assert_eq!(m.get("data").and_then(|d| d.get("theme")).and_then(Value::as_str), Some("dark"));
    }

    #[test]
    fn only_this_command_is_answered() {
        assert!(try_reply(r#"{"v":1,"id":1,"cmd":"config.get"}"#).is_none());
        assert!(try_reply(r#"{"v":1,"id":1,"cmd":"bar.monitors"}"#).is_none());
        let bad = try_reply(r#"{"v":1,"id":2,"cmd":"theme.get","args":{"x":1}}"#).unwrap();
        assert!(bad.contains("INVALID_REQUEST"), "{bad}");
        // 앱 상태가 없는 단위 시험 — 설정을 읽을 수 없으니 BUSY(화면이 다시 묻는다)
        let busy = try_reply(r#"{"v":1,"id":3,"cmd":"theme.get"}"#).unwrap();
        assert!(busy.contains("BUSY"), "{busy}");
    }
}
