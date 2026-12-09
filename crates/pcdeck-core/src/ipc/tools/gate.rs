//! 대시보드 전용 명령의 **문지기**(SPEC-R12 §10 M-6, 03 IF-09 "도구" 행 "대시보드 전용", F-00.18).
//!
//! 대시보드 전용 = ① `tools.` 로 시작하는 **모든** 명령(앞으로 생길 것 포함 — 목록이 아니라 접두어로 판정한다) ② `risk_token` 인자가 있는
//! `storage.execute`(위험 확인 토큰으로 위험 정리를 실행하는 요청 — R12-T5) ③ (R12-T8 · 구현 검토 R12I-L5) 이름이 `.confirm_risk` 로 끝나는
//! **모든** 명령(위험 확인 토큰을 만드는 명령 — `storage.confirm_risk`·`winset.confirm_risk`, 끝말로 판정) ④ (R-042) `memory.` 로 시작하는
//! **모든** 명령(Claude 세션 묶음 보기 — 다른 프로세스의 명령줄에서 뽑은 이름 조각이 실린다, 접두어로 판정) ⑤ (R13 T-P) `docs.` 로 시작하는
//! **모든** 명령(앱 안에서 면책·개인정보·이용 조건·오픈소스 고지 열기 — 큰 글을 돌려주는 대시보드 화면 전용 명령, 접두어로 판정).
//! 이 요청이 대시보드 다리가 아닌 쪽(막대·패널·시험 제어·기기 간
//! 처리기 쪽 해석기)에서 들어오면 **해석기가 명령을 알아보기 전에** `LOCAL_REFUSED` 로 거부한다(엔진에 닿지 않는다).
//!
//! ## 어디에 걸려 있나
//! 대시보드가 아닌 쪽의 텍스트 해석기마다 맨 앞에서 [`check_text`]`(`[`Bridge::BarPanel`]`, …)` 를 부른다: `ModeRequest::decode`·
//! `OptimizeRequest::decode`·`WidgetRequest::decode`·`MediaWidgetRequest::decode`·`Request::decode`·`decode_any`(모드·최적화·위젯 처리기의
//! `handle_text` 와 시험 제어의 `mode req`·`optimize req`·`widget req` 가 이 해석기들을 쓴다). 대시보드 다리(`dashboard/bridge.rs`)는 봉투를 한
//! 번 풀고 `tools.*` 를 이 해석기들보다 **먼저** 가르므로 [`Bridge::Dashboard`] 로 통과한다 — 순서가 바뀌면 대시보드 시험이 깨진다(실패하는
//! 쪽으로 닫힘). 기기 간 메시지 처리기에는 이 이름이 닫힌 종류 열거형에 없고 모듈 참조도 없다(시험 `tools_pcinfo_gate.rs`).
//!
//! 판정은 `cmd` 문자열과 `args` 의 **키 존재**만 본다(값·형식은 보지 않는다 — 값이 `null` 이어도 `risk_token` 키가 있으면 대시보드 전용).
//! 대소문자는 구별하지 않는다(닫는 쪽으로 틀리는 것이 안전하다).

use crate::error::{CoreError, ErrorCode};
use crate::ipc::docs::is_docs_family;
use crate::ipc::memory::is_memory_family;
use crate::ipc::request::{RequestError, envelope};
use crate::json::Object;

/// 요청이 들어온 다리.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Bridge {
    /// 대시보드(WebView2) 다리 — 대시보드 전용 명령을 받는다.
    Dashboard,
    /// 막대·패널·시험 제어·그 밖 대시보드가 아닌 쪽 — 대시보드 전용 명령은 거부.
    BarPanel,
}

/// 거부 문구(경로·값 없음).
pub const REFUSED_MESSAGE: &str = crate::i18n::table::resp_request::DASHBOARD_ONLY.ko;

/// `tools.` 로 시작하는 명령 이름인가.
pub fn is_tools_family(cmd: &str) -> bool {
    cmd.as_bytes().get(..6).is_some_and(|prefix| prefix.eq_ignore_ascii_case(b"tools."))
}

/// 위험 확인 토큰을 만드는 명령인가 — 이름이 `.confirm_risk` 로 끝나는 모든 명령(`storage.confirm_risk`·`winset.confirm_risk`·앞으로 생길
/// 것, 대소문자 무시 — R12-T8 · 구현 검토 R12I-L5, 명세 "`*.confirm_risk`").
pub fn is_confirm_risk(cmd: &str) -> bool {
    const SUFFIX: &[u8] = b".confirm_risk";
    let b = cmd.as_bytes();
    b.len() > SUFFIX.len() && b[b.len() - SUFFIX.len()..].eq_ignore_ascii_case(SUFFIX)
}

/// 대시보드 전용 요청인가 — `tools.*` 전부, `*.confirm_risk` 전부, `memory.*` 전부(R-042), `docs.*` 전부(R13 T-P), 그리고 `risk_token` 키가 있는 `storage.execute`.
pub fn is_dashboard_only(cmd: &str, args: &Object) -> bool {
    is_tools_family(cmd)
        || is_confirm_risk(cmd)
        || is_memory_family(cmd)
        || is_docs_family(cmd)
        || (cmd.eq_ignore_ascii_case("storage.execute") && args.contains_key("risk_token"))
}

/// 이 다리가 이 요청을 받아도 되는가. 안 되면 `LOCAL_REFUSED`.
pub fn check(bridge: Bridge, cmd: &str, args: &Object) -> Result<(), CoreError> {
    if bridge == Bridge::BarPanel && is_dashboard_only(cmd, args) {
        return Err(CoreError::text(ErrorCode::LocalRefused, crate::i18n::table::resp_request::DASHBOARD_ONLY.key));
    }
    Ok(())
}

/// 대시보드가 아닌 쪽 해석기의 한 줄: 봉투를 푼 **직후**(명령을 알아보기 전에) `?` 로 부른다. `Err` 의 `id` 는 요청 id.
pub fn refuse_off_dashboard(id: i64, cmd: &str, args: &Object) -> Result<(), RequestError> {
    check(Bridge::BarPanel, cmd, args).map_err(|error| RequestError { id: Some(id), error })
}

/// 요청 문자열의 봉투만 풀어 [`check`] 한다. 봉투가 틀리면 그 봉투 오류를 그대로 돌려준다(뒤따르는 해석기도 같은 봉투 검사를 하므로
/// 같은 오류다). 풀어 둔 인자는 버릴 때 지워진다([`envelope`]).
pub fn check_text(bridge: Bridge, text: &str) -> Result<(), RequestError> {
    let (id, cmd, args) = envelope(text)?;
    check(bridge, &cmd, &args).map_err(|error| RequestError { id: Some(id), error })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::json::Value;

    fn args(keys: &[&str]) -> Object {
        keys.iter().map(|k| ((*k).to_owned(), Value::Null)).collect()
    }

    #[test]
    fn tools_family_is_by_prefix() {
        for yes in ["tools.pcinfo.get", "tools.anything", "tools.", "TOOLS.x", "Tools.startup.list"] {
            assert!(is_tools_family(yes), "{yes}");
        }
        for no in ["tools", "toolsx.a", "tool.a", "storage.tools.x", "", "도구.a", "to"] {
            assert!(!is_tools_family(no), "{no}");
        }
    }

    #[test]
    fn storage_execute_is_dashboard_only_only_with_risk_token() {
        assert!(is_dashboard_only("storage.execute", &args(&["token", "risk_token"])));
        assert!(is_dashboard_only("storage.execute", &args(&["risk_token"])), "값이 null 이어도 키가 있으면");
        assert!(is_dashboard_only("Storage.Execute", &args(&["risk_token"])));
        assert!(!is_dashboard_only("storage.execute", &args(&["token"])));
        assert!(!is_dashboard_only("storage.status", &args(&["risk_token"])), "다른 명령은 이 규칙의 대상이 아니다");
    }

    #[test]
    fn every_confirm_risk_command_is_dashboard_only() {
        for yes in ["storage.confirm_risk", "winset.confirm_risk", "Storage.CONFIRM_RISK", "x.y.confirm_risk"] {
            assert!(is_dashboard_only(yes, &args(&[])), "{yes}");
        }
        for no in ["confirm_risk", ".confirm_riskx", "storage.confirm", "storage.status"] {
            assert!(!is_dashboard_only(no, &args(&[])), "{no}");
        }
    }

    #[test]
    fn every_memory_command_is_dashboard_only() {
        for yes in ["memory.claude_sessions", "Memory.Claude_Sessions", "memory.anything", "memory."] {
            assert!(is_dashboard_only(yes, &args(&[])), "{yes}");
            assert_eq!(check(Bridge::BarPanel, yes, &args(&[])).unwrap_err().code, ErrorCode::LocalRefused, "{yes}");
            assert!(check(Bridge::Dashboard, yes, &args(&[])).is_ok(), "{yes}");
        }
        for no in ["memory", "memoryx.a", "processes.top", "overview.get"] {
            assert!(!is_dashboard_only(no, &args(&[])), "{no}");
        }
    }

    #[test]
    fn every_docs_command_is_dashboard_only() {
        for yes in ["docs.get", "Docs.Get", "docs.anything_later", "docs."] {
            assert!(is_dashboard_only(yes, &args(&[])), "{yes}");
            assert_eq!(check(Bridge::BarPanel, yes, &args(&[])).unwrap_err().code, ErrorCode::LocalRefused, "{yes}");
            assert!(check(Bridge::Dashboard, yes, &args(&[])).is_ok(), "{yes}");
        }
        for no in ["docs", "docsx.a", "doc.get", "tools_docs.x"] {
            assert!(!is_dashboard_only(no, &args(&[])), "{no}");
        }
    }

    #[test]
    fn only_the_bar_panel_side_is_refused() {
        let a = args(&[]);
        assert!(check(Bridge::Dashboard, "tools.pcinfo.get", &a).is_ok());
        let e = check(Bridge::BarPanel, "tools.pcinfo.get", &a).unwrap_err();
        assert_eq!(e.code, ErrorCode::LocalRefused);
        assert_eq!(e.message_ko, REFUSED_MESSAGE);
        assert!(check(Bridge::BarPanel, "modes.list", &a).is_ok());
        assert!(check(Bridge::BarPanel, "storage.execute", &args(&["token"])).is_ok());
    }

    #[test]
    fn text_check_passes_envelope_errors_through_and_keeps_the_id() {
        let e = check_text(Bridge::BarPanel, r#"{"v":1,"id":7,"cmd":"tools.x"}"#).unwrap_err();
        assert_eq!((e.id, e.error.code), (Some(7), ErrorCode::LocalRefused));
        let e = check_text(Bridge::BarPanel, "not json").unwrap_err();
        assert_eq!(e.error.code, ErrorCode::InvalidRequest);
        assert!(check_text(Bridge::Dashboard, r#"{"v":1,"id":7,"cmd":"tools.x"}"#).is_ok());
    }
}
