//! 다리 전용 조회 `bar.monitors` — 설정 탭 "막대를 표시할 모니터" 목록 (R7 S6, 03 F-13 `[R7 S6]`·§5.10).
//!
//! `dashboard.protected_names`(`protect_names.rs`)와 같은 **대시보드 호스트 전용** 명령이다 — core 의 IF-09 명령 표에 없고, 다리가
//! core 의 `decode_any` 보다 먼저 봉투를 읽어 이 명령일 때만 직접 답한다([`try_reply`]). 모니터 목록은 화면 스레드에서 바로 센다
//! (`EnumDisplayMonitors`·`GetMonitorInfoW`·`EnumDisplayDevicesW`·`QueryDisplayConfig` — 기다림 없는 조회, `bar::monitor::list`).
//!
//! 응답 `{monitors:[{id, number, width, height, primary, virtual}], current, chosen, fell_back}`:
//! - `id` = GDI 장치 이름 `\\.\DISPLAYn`(설정 `bar_monitor` 값과 같은 글자), `number` = n, 크기 = 물리 px.
//! - **사용자 고유 값을 싣지 않는다** — 모니터 제조사·모델 이름, 일련번호, 기기 경로(EDID·`DeviceID`), 어댑터 이름, 화면 좌표는 없다.
//! - `current` = 막대가 지금 놓인 모니터의 `id`(막대가 없거나 앱 상태를 빌릴 수 없으면 null), `chosen` = 설정 값(`primary` 또는 `id`),
//!   `fell_back` = 고른 모니터가 없어 주 모니터에 놓였는가.

use crate::bar::monitor::{self, Monitor};
use pcdeck_core::error::CoreError;
use pcdeck_core::ipc::Response;
use pcdeck_core::ipc::request::decode_envelope;
use pcdeck_core::json::{self, Value};

pub const CMD: &str = "bar.monitors";

/// 이 요청이 `bar.monitors` 이면 응답 문자열, 아니면 `None`(core 의 `decode_any` 가 이어서 처리). 인자는 받지 않는다.
pub fn try_reply(text: &str) -> Option<String> {
    if !text.contains(CMD) {
        return None;
    }
    let (id, cmd, args) = decode_envelope(text).ok()?;
    if cmd != CMD {
        return None;
    }
    if !args.is_empty() {
        return Some(Response::error(Some(id), CoreError::invalid_text("request.args_unknown_key")).to_json());
    }
    let list = monitor::list();
    // 막대 상태(놓인 모니터·설정 값) — 빌릴 수 없으면(재진입) 목록만 싣는다. 이 호출은 다리 처리 안에서 상태를 빌리지 않은 채로 온다.
    let state = crate::app::with(|a| {
        let chosen = a.settings.bar_monitor.clone();
        let placed = a.bar.as_ref().map(|b| (b.placed.device.clone(), b.placed.fell_back));
        (chosen, placed)
    });
    let (chosen, current, fell_back) = match state {
        Some((chosen, Some((device, fb)))) => (chosen, Some(device).filter(|d| !d.is_empty()), fb),
        Some((chosen, None)) => (chosen, None, false),
        None => (monitor::PRIMARY.to_owned(), None, false),
    };
    Some(json::to_string(&Value::object([("id", Value::from(id)), ("ok", value(&list, current.as_deref(), &chosen, fell_back))])))
}

fn entry(m: &Monitor) -> Value {
    let (w, h) = (m.rect.right - m.rect.left, m.rect.bottom - m.rect.top);
    Value::object([
        ("id", Value::from(m.device.as_str())),
        ("number", monitor::device_number(&m.device).map_or(Value::Null, Value::from)),
        ("width", Value::from(w)),
        ("height", Value::from(h)),
        ("primary", Value::from(m.primary)),
        ("virtual", Value::from(m.is_virtual)),
    ])
}

/// 응답 본문 (순수 — 시험 대상).
pub fn value(list: &[Monitor], current: Option<&str>, chosen: &str, fell_back: bool) -> Value {
    Value::object([
        ("monitors", Value::Array(list.iter().map(entry).collect())),
        ("current", current.map_or(Value::Null, Value::from)),
        ("chosen", Value::from(chosen)),
        ("fell_back", Value::from(fell_back)),
    ])
}

#[cfg(test)]
mod tests {
    use super::*;
    use windows::Win32::Foundation::RECT;
    use windows::Win32::Graphics::Gdi::HMONITOR;

    fn mon(device: &str, rect: RECT, primary: bool, is_virtual: bool, index: usize) -> Monitor {
        Monitor { hmon: HMONITOR::default(), device: device.into(), rect, work: rect, primary, is_virtual, index }
    }

    fn fixture() -> Vec<Monitor> {
        vec![
            mon(r"\\.\DISPLAY1", RECT { left: 0, top: 0, right: 1920, bottom: 1080 }, true, false, 0),
            mon(r"\\.\DISPLAY2", RECT { left: 1920, top: -200, right: 4480, bottom: 1240 }, false, false, 1),
            mon(r"\\.\DISPLAY5", RECT { left: -1920, top: 0, right: 0, bottom: 1080 }, false, true, 2),
        ]
    }

    /// 응답 모양 = 03 F-13 `[R7 S6]`·§5.10 (설정 탭·`tests/r7/s6_settings_unit.js` 가짜 다리와 같은 키).
    #[test]
    fn reply_shape_matches_03() {
        let v = value(&fixture(), Some(r"\\.\DISPLAY1"), r"\\.\DISPLAY7", true);
        let keys = |o: &Value| o.as_object().unwrap().iter().map(|(k, _)| k.to_owned()).collect::<Vec<_>>();
        assert_eq!(keys(&v), ["chosen", "current", "fell_back", "monitors"], "키 목록(정렬)");
        let ms = v.get("monitors").and_then(Value::as_array).unwrap();
        assert_eq!(ms.len(), 3);
        assert_eq!(keys(&ms[0]), ["height", "id", "number", "primary", "virtual", "width"], "키 목록(정렬)");
        let m2 = &ms[1];
        assert_eq!(m2.get("id").and_then(Value::as_str), Some(r"\\.\DISPLAY2"));
        assert_eq!(m2.get("number").and_then(Value::as_i64), Some(2));
        assert_eq!((m2.get("width").and_then(Value::as_i64), m2.get("height").and_then(Value::as_i64)), (Some(2560), Some(1440)));
        assert_eq!(ms[2].get("virtual"), Some(&Value::Bool(true)), "가상 표시 — 숨기기는 설정 탭이 거른다");
        assert_eq!(ms[0].get("primary"), Some(&Value::Bool(true)));
        assert_eq!(v.get("chosen").and_then(Value::as_str), Some(r"\\.\DISPLAY7"));
        assert_eq!(v.get("fell_back"), Some(&Value::Bool(true)));
        assert_eq!(value(&[], None, "primary", false).get("current"), Some(&Value::Null));
    }

    /// 사용자 고유 값 없음: 장치 이름·크기·주/가상 표시만 — 좌표·작업 영역·어댑터/제조사 이름·기기 경로 글자가 응답에 없다.
    #[test]
    fn reply_has_no_user_unique_values() {
        let text = json::to_string(&value(&fixture(), None, "primary", false));
        for bad in ["-200", "4480", "-1920", "Intel", "PCI", "MONITOR\\", "DEL", "left", "top", "work", "adapter", "serial", "name"] {
            assert!(!text.contains(bad), "{bad} 가 응답에: {text}");
        }
    }

    #[test]
    fn only_this_command_is_answered() {
        assert!(try_reply(r#"{"v":1,"id":1,"cmd":"config.get"}"#).is_none());
        assert!(try_reply(r#"{"v":1,"id":1,"cmd":"dashboard.protected_names"}"#).is_none());
        let bad = try_reply(r#"{"v":1,"id":2,"cmd":"bar.monitors","args":{"x":1}}"#).unwrap();
        assert!(bad.contains("INVALID_REQUEST"), "{bad}");
        // 실제 조회(이 PC 의 모니터) — 모양만 본다. 앱 상태가 없는 단위 시험이라 current = null
        let ok = json::parse(&try_reply(r#"{"v":1,"id":3,"cmd":"bar.monitors"}"#).unwrap()).unwrap();
        assert_eq!(ok.get("id").and_then(Value::as_i64), Some(3));
        let body = ok.get("ok").unwrap();
        assert!(body.get("monitors").and_then(Value::as_array).is_some());
        assert_eq!(body.get("current"), Some(&Value::Null));
    }
}
