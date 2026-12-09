//! 다리 전용 조회 `dashboard.protected_names` — 내장 보호 이름 표 전체를 페이지에 준다 (R2-T5a, 결함 V9-D1).
//!
//! 작업 모드 편집의 "직접 추가" 가 실행 중이 아닌 보호 이름(`CptHost.exe` 등)도 그 자리에서 거부하려면 페이지가 표 전체를
//! 알아야 한다. 표의 원본은 core 상수(`pcdeck_core::protect::table`, 03 §3.3.1 + F-02.2) 하나뿐이다 — 페이지에 이름을 복사해
//! 두지 않고 이 조회로 받아 간다. 이 명령은 core 의 IF-09 명령 표(`ipc::request`)에 없는 **대시보드 호스트 전용**이라 core 를
//! 건드리지 않는다: [`try_reply`] 가 core 의 `decode_any` 보다 먼저 봉투를 읽어 이 명령일 때만 직접 답한다.
//!
//! 사용자가 더한 보호 목록(`protected_extra_json`)은 여기에 싣지 않는다 — 페이지가 편집할 때마다 `config.get` 으로 새로 읽는다
//! (보호 목록 화면에서 방금 더한 이름이 바로 반영되게). 저장 때 본체가 같은 표·같은 목록으로 다시 거른다(AC-09) — 이 조회는
//! 사용자에게 빨리 알리는 앞단일 뿐 안전장치가 아니다.

use pcdeck_core::error::CoreError;
use pcdeck_core::ipc::Response;
use pcdeck_core::ipc::request::decode_envelope;
use pcdeck_core::json::{self, Value};
use pcdeck_core::protect::table;

pub const CMD: &str = "dashboard.protected_names";

/// pcdeck 자신 — core 의 이름 판정(`modes::judge::ProtectJudge::name_protected`)이 이 글자로 가른다.
/// 표(`protect::table`)에는 없고 판정 함수 안에만 있는 이름이라 여기서 한 번 더 적는다(바뀌면 아래 시험이 알려 주지 못하므로
/// judge.rs 와 함께 고친다).
const SELF_EXE: &str = "pcdeck.exe";

/// 이 요청이 `dashboard.protected_names` 이면 응답 문자열, 아니면 `None`(core 의 `decode_any` 가 이어서 처리).
/// 봉투 규칙(크기·깊이·`v`·`id`·모르는 필드)은 core 의 `decode_envelope` 가 쥐고, 이 명령은 인자를 받지 않는다.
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
    Some(json::to_string(&Value::object([("id", Value::from(id)), ("ok", names_value())])))
}

fn entry(name: &str, kind: &str, label: &str) -> Value {
    Value::object([("name", Value::from(name)), ("kind", Value::from(kind)), ("label", Value::from(label))])
}

/// 표 전체 — `kind`: `self`(pcdeck 자신) · `system`(Windows 핵심·보안) · `builtin`(작업 연결 이름표, `label` = 범주 글자).
fn names_value() -> Value {
    let mut items = vec![entry(SELF_EXE, "self", "")];
    items.extend(table::SYSTEM_NAMES_F022.iter().chain(table::SECURITY_NAMES.iter()).map(|n| entry(n, "system", "")));
    items.extend(table::all_work_link_names().map(|(c, n)| entry(n, "builtin", c.label())));
    Value::object([("names", Value::Array(items))])
}

#[cfg(test)]
mod tests {
    use super::*;

    fn reply(text: &str) -> Value {
        json::parse(&try_reply(text).expect("이 명령이어야 함")).unwrap()
    }

    fn names(v: &Value) -> Vec<(String, String, String)> {
        v.get("ok")
            .and_then(|o| o.get("names"))
            .and_then(Value::as_array)
            .expect("ok.names 배열")
            .iter()
            .map(|e| {
                let s = |k: &str| e.get(k).and_then(Value::as_str).unwrap().to_owned();
                (s("name"), s("kind"), s("label"))
            })
            .collect()
    }

    #[test]
    fn answers_with_the_whole_core_table() {
        let v = reply(r#"{"v":1,"id":7,"cmd":"dashboard.protected_names"}"#);
        assert_eq!(v.get("id").and_then(Value::as_i64), Some(7));
        let got = names(&v);
        for (c, n) in table::all_work_link_names() {
            assert!(got.contains(&(n.to_owned(), "builtin".into(), c.label().to_owned())), "{n} 가 빠짐");
        }
        for n in table::SYSTEM_NAMES_F022.iter().chain(table::SECURITY_NAMES.iter()) {
            assert!(got.iter().any(|(x, k, _)| x == n && k == "system"), "{n} 가 빠짐");
        }
        assert!(got.iter().any(|(x, k, _)| x == "pcdeck.exe" && k == "self"));
        let zoom = got.iter().find(|(x, _, _)| x == "Zoom.exe").expect("Zoom.exe");
        assert_eq!(zoom.2, "화상회의");
        assert!(got.iter().any(|(x, _, _)| x == "CptHost.exe"), "실행 중이 아니어도 표에 있다");
        assert!(!got.iter().any(|(x, _, _)| x.eq_ignore_ascii_case("chrome.exe")), "브라우저는 표에 없다");
    }

    #[test]
    fn other_commands_fall_through_to_the_core() {
        assert!(try_reply(r#"{"v":1,"id":1,"cmd":"overview.get"}"#).is_none());
        assert!(try_reply("not json dashboard.protected_names").is_none(), "깨진 봉투는 core 가 오류로 답한다");
        // 이름이 다른 명령의 인자에 끼어 있어도 이 명령이 아니다
        assert!(try_reply(r#"{"v":1,"id":1,"cmd":"config.set","args":{"key":"dashboard.protected_names","value":"x"}}"#).is_none());
    }

    #[test]
    fn rejects_arguments() {
        let v = reply(r#"{"v":1,"id":3,"cmd":"dashboard.protected_names","args":{"x":1}}"#);
        assert_eq!(v.get("id").and_then(Value::as_i64), Some(3));
        assert_eq!(v.get("error").and_then(|e| e.get("code")).and_then(Value::as_str), Some("INVALID_REQUEST"));
        assert!(v.get("ok").is_none());
    }
}
