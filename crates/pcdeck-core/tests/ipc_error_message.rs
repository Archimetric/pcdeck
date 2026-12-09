//! R9-T3 오류 응답 `{code, message, message_ko}` (03 §5.14 IF-13 "언어 선택" — `message` = 현재 언어, `message_ko` = 호환).
//! 프로세스 전역 언어를 바꾸는 시험이라 이 파일에는 시험이 하나뿐이다(병렬 시험끼리 전역을 두고 다투지 않게).

/// 03 `[R7 S4]` 거부 문구(시험의 기준값 — 문구 표 한국어 열이 이 글자와 같아야 한다).
const REJECT_KO: &str = "구글 캘린더의 iCal 비공개 주소만 넣을 수 있습니다";
use pcdeck_core::error::{CoreError, ErrorCode};
use pcdeck_core::i18n::{self, Lang};
use pcdeck_core::ipc::Response;
use pcdeck_core::json::{self, Value};

fn error_of(resp: &Response, lang: Option<Lang>) -> Value {
    let text = match lang {
        Some(l) => resp.to_json_in(l),
        None => resp.to_json(),
    };
    let v = json::parse(&text).unwrap();
    assert!(v.get("ok").is_none());
    v.get("error").cloned().unwrap()
}

fn field<'a>(e: &'a Value, k: &str) -> &'a str {
    e.get(k).and_then(Value::as_str).unwrap_or_else(|| panic!("error.{k} 없음"))
}

#[test]
fn error_object_carries_code_message_and_message_ko() {
    // 1) 언어를 명시한 직렬화 — 전역과 무관
    for code in ErrorCode::ALL {
        let resp = Response::error(Some(3), CoreError::new(code));
        let ko = error_of(&resp, Some(Lang::Ko));
        let en = error_of(&resp, Some(Lang::En));
        assert_eq!(ko.as_object().unwrap().len(), 3, "code·message·message_ko 셋");
        assert_eq!(field(&ko, "code"), code.as_str());
        assert_eq!(field(&ko, "message"), code.message_ko());
        assert_eq!(field(&ko, "message_ko"), code.message_ko());
        assert_eq!(field(&en, "message"), i18n::error_message(code, Lang::En));
        assert_eq!(field(&en, "message_ko"), code.message_ko(), "호환 칸은 언어와 무관하게 한국어");
        assert_ne!(field(&en, "message"), field(&en, "message_ko"), "{}: 영어 문구가 한국어와 같으면 번역 누락", code.as_str());
    }
    // 03 §5.1 이 쌍으로 적은 문구
    let risk = Response::error(Some(1), CoreError::new(ErrorCode::RiskNotConfirmed));
    assert_eq!(field(&error_of(&risk, Some(Lang::En)), "message"), "High-risk items need confirmation in the warning dialog");
    // 요청마다 바꾼 한국어 문구(개발 오류 설명)는 한국어 `message` 에 그대로, 영어에는 그 코드의 기본 영어 문구
    let custom = Response::error(Some(1), CoreError::invalid("카탈로그에 없는 항목"));
    assert_eq!(field(&error_of(&custom, Some(Lang::Ko)), "message"), "카탈로그에 없는 항목");
    assert_eq!(field(&error_of(&custom, Some(Lang::En)), "message"), "The request is not in a valid format");
    assert_eq!(field(&error_of(&custom, Some(Lang::En)), "message_ko"), "카탈로그에 없는 항목");
    // id 를 모르는 오류도 같은 모양
    let anon = Response::error(None, CoreError::new(ErrorCode::Busy));
    assert_eq!(field(&error_of(&anon, Some(Lang::En)), "message"), "Another task is running right now");

    // SPEC-R13 D-2: 문구 표의 문구로 만든 오류(첫 적용 경로 = 일정 주소 거부)는 `message` 가 그 문구를 응답 언어로 푼 것이다 —
    // 코드의 일반 영어 문구로 떨어지지 않는다. `message_ko` 는 같은 문구의 한국어(03 `[R7 S4]` 거부 문구 그대로)
    let reject = Response::error(Some(5), pcdeck_core::ipc::calendar::rejected());
    let (rko, ren) = (error_of(&reject, Some(Lang::Ko)), error_of(&reject, Some(Lang::En)));
    assert_eq!(field(&rko, "code"), "INVALID_REQUEST");
    assert_eq!(field(&rko, "message"), REJECT_KO);
    assert_eq!(field(&rko, "message_ko"), REJECT_KO);
    assert_eq!(field(&ren, "message"), "Only a Google Calendar secret address in iCal format can be entered");
    assert_ne!(field(&ren, "message"), i18n::error_message(ErrorCode::InvalidRequest, Lang::En), "구체 문구가 코드 일반 문구로 떨어지면 안 됨");
    assert_eq!(field(&ren, "message_ko"), REJECT_KO, "호환 칸은 언어와 무관하게 한국어");
    assert_eq!(i18n::lookup(pcdeck_core::ipc::calendar::REJECT_KEY).map(|e| e.ko), Some(REJECT_KO), "문구 표 한국어 = 03 거부 문구");
    // 자리 표시자 인자도 응답 언어로 채운다(틀 자체 — 표의 아무 자리 표시자 문구)
    let with_args = CoreError::localized(ErrorCode::Busy, i18n::Msg::new("winset.ui.hist_count").with("n", "4"));
    assert_eq!(with_args.message_ko, "항목 4개");
    assert_eq!(field(&error_of(&Response::error(Some(6), with_args.clone()), Some(Lang::En)), "message"), "4 items");
    assert_eq!(field(&error_of(&Response::error(Some(6), with_args), Some(Lang::Ko)), "message"), "항목 4개");

    // 2) `to_json()` 은 지금 쓰는 언어를 따른다(시작 값 = 한국어)
    assert_eq!(i18n::current(), Lang::Ko);
    assert_eq!(field(&error_of(&risk, None), "message"), code_ko(ErrorCode::RiskNotConfirmed));
    assert_eq!(field(&error_of(&reject, None), "message"), REJECT_KO);
    i18n::set_current(Lang::En);
    assert_eq!(field(&error_of(&risk, None), "message"), "High-risk items need confirmation in the warning dialog");
    assert_eq!(field(&error_of(&risk, None), "message_ko"), code_ko(ErrorCode::RiskNotConfirmed));
    assert_eq!(field(&error_of(&reject, None), "message"), "Only a Google Calendar secret address in iCal format can be entered");
    assert_eq!(field(&error_of(&reject, None), "message_ko"), REJECT_KO);
    i18n::set_current(Lang::Ko);
    assert_eq!(field(&error_of(&risk, None), "message"), code_ko(ErrorCode::RiskNotConfirmed));
    assert_eq!(field(&error_of(&reject, None), "message"), REJECT_KO);
}

fn code_ko(c: ErrorCode) -> &'static str {
    c.message_ko()
}
