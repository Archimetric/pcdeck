//! 중계기 → 수신기 메시지 형식 (MASTERPLAN-R4 D-2 — 03 IF-01 의 HTTP 본문을 파이프 메시지 하나로 옮김).
//!
//! 메시지 = UTF-8 JSON 객체 하나(파이프 메시지 모드 — 쓰기 한 번 = 메시지 한 개), 8 KiB 이하:
//! `{"token":"<16진 64자>","v":1,"event":"<HookEvent>","session_id":"…","sub_agent":false,"ts_ms":…,
//!   "cwd_label"?:"…","notification_type"?:"…","source"?:"…","reason"?:"…"}`
//!
//! 허용 키는 [`ALLOWED_KEYS`] 10개뿐이다. 프롬프트·도구 입력·응답·대화 기록 경로 자리는 **형식에 없다** — 중계기가
//! 꺼내지 않고([`encode`] 는 [`HookSignal`] 만 받는다), 수신기는 모르는 키가 하나라도 있으면 메시지 전체를 거부한다
//! (이중 방어. D-2 의 "버린다" 보다 엄격하게 — 게이트 3 의 거부 7종 "알 수 없는 필드").
//!
//! 거부 판정 순서: 크기 → JSON → 모르는 키 → 토큰 → 나머지 필드. 토큰을 모르는 보낸이에게 필드 형식 정보를 주지 않는다
//! (어차피 응답이 없지만 순서를 고정해 둔다). 거부는 상태를 바꾸지 않고 `hook_rejected` 집계에만 남는다(본문 기록 없음).
//! 거부 사유의 `http_status` 숫자는 03 IF-01 표의 대응 값을 그대로 쓴다(`event_log` 어휘가 그 키를 쓰므로) —
//! 파이프에는 HTTP 가 없고 숫자는 사유 분류 코드일 뿐이다.

use super::super::ingest::{HookSignal, SESSION_ID_MAX};
use super::super::state::HookEvent;
use super::super::token::InstallToken;
use crate::event_log::is_identifier;
use crate::json::{self, ParseOptions, Value};

/// 메시지 최대 크기(03 IF-01 "본문 8KB").
pub const MAX_MESSAGE: usize = 8 * 1024;
/// 형식 판.
pub const WIRE_VERSION: i64 = 1;
/// `cwd_label` 최대 바이트(가림 규칙의 64글자 × UTF-8 4바이트).
pub const CWD_LABEL_MAX_BYTES: usize = 256;
/// `notification_type`·`source`·`reason` 최대 길이(식별자 모양).
pub const TAG_MAX: usize = 64;
/// 허용 키 (이 밖의 키 = 거부).
pub const ALLOWED_KEYS: [&str; 10] =
    ["token", "v", "event", "session_id", "sub_agent", "ts_ms", "cwd_label", "notification_type", "source", "reason"];

/// 거부 사유.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum Reject {
    /// 토큰 없음·불일치 (401)
    BadToken,
    /// 8 KiB 초과 (413)
    TooLarge,
    /// JSON 아님 (415)
    NotJson,
    /// 초당 50건 초과 (429)
    RateLimited,
    /// 형식 판이 1 이 아님 (400)
    BadVersion,
    /// 허용 키 밖의 키가 있음 (400)
    UnknownField,
    /// 이벤트 이름이 8종 밖 (400)
    UnknownEvent,
    /// 필드 형식 오류 (400)
    BadField,
}

impl Reject {
    pub const ALL: [Reject; 8] = [
        Reject::BadToken,
        Reject::TooLarge,
        Reject::NotJson,
        Reject::RateLimited,
        Reject::BadVersion,
        Reject::UnknownField,
        Reject::UnknownEvent,
        Reject::BadField,
    ];

    /// `hook_rejected.detail.http_status` (03 IF-01 거부 조건 표의 숫자).
    pub fn http_status(self) -> i64 {
        match self {
            Reject::BadToken => 401,
            Reject::TooLarge => 413,
            Reject::NotJson => 415,
            Reject::RateLimited => 429,
            Reject::BadVersion | Reject::UnknownField | Reject::UnknownEvent | Reject::BadField => 400,
        }
    }

    pub fn as_str(self) -> &'static str {
        match self {
            Reject::BadToken => "bad_token",
            Reject::TooLarge => "too_large",
            Reject::NotJson => "not_json",
            Reject::RateLimited => "rate_limited",
            Reject::BadVersion => "bad_version",
            Reject::UnknownField => "unknown_field",
            Reject::UnknownEvent => "unknown_event",
            Reject::BadField => "bad_field",
        }
    }
}

/// 신호의 필드가 형식에 맞는가(중계기가 보내기 전에, 수신기가 받은 뒤에 같은 규칙).
pub fn fields_ok(sig: &HookSignal) -> bool {
    is_identifier(&sig.session_id, SESSION_ID_MAX)
        && sig.ts_ms > 0
        && sig.cwd_label.as_deref().is_none_or(cwd_label_ok)
        && [&sig.notification_type, &sig.source, &sig.reason].iter().all(|t| t.as_deref().is_none_or(tag_ok))
}

fn cwd_label_ok(s: &str) -> bool {
    !s.is_empty() && s.len() <= CWD_LABEL_MAX_BYTES && !s.chars().any(char::is_control)
}

fn tag_ok(s: &str) -> bool {
    is_identifier(s, TAG_MAX)
}

/// 메시지를 만든다. 형식 밖 신호·8 KiB 초과면 `None`(보내지 않는다). 결과에 토큰 16진이 들어 있으니 호출자가 다 쓴 뒤
/// [`super::sec::wipe`] 로 지운다.
pub fn encode(token: &InstallToken, sig: &HookSignal) -> Option<Vec<u8>> {
    if !fields_ok(sig) {
        return None;
    }
    let mut pairs: Vec<(&str, Value)> = vec![
        ("v", Value::Number(json::Number::from_i64(WIRE_VERSION))),
        ("event", Value::String(sig.event.as_str().to_owned())),
        ("session_id", Value::String(sig.session_id.clone())),
        ("sub_agent", Value::Bool(sig.sub_agent)),
        ("ts_ms", Value::Number(json::Number::from_i64(sig.ts_ms))),
    ];
    for (k, v) in [
        ("cwd_label", &sig.cwd_label),
        ("notification_type", &sig.notification_type),
        ("source", &sig.source),
        ("reason", &sig.reason),
    ] {
        if let Some(v) = v {
            pairs.push((k, Value::String(v.clone())));
        }
    }
    let body = json::to_string(&Value::object(pairs));
    // body 는 '{' 로 시작하는 비어 있지 않은 객체(위에서 키 5개 이상) — 토큰을 맨 앞 키로 끼운다.
    let rest = body.strip_prefix('{')?;
    let mut out = Vec::with_capacity(body.len() + 80);
    out.extend_from_slice(b"{\"token\":\"");
    token.append_hex(&mut out);
    out.extend_from_slice(b"\",");
    out.extend_from_slice(rest.as_bytes());
    if out.len() > MAX_MESSAGE {
        super::sec::wipe(&mut out);
        return None;
    }
    Some(out)
}

/// 받은 메시지를 검사해 신호로 바꾼다.
pub fn decode(bytes: &[u8], token: &InstallToken) -> Result<HookSignal, Reject> {
    if bytes.len() > MAX_MESSAGE {
        return Err(Reject::TooLarge);
    }
    let opts = ParseOptions { max_depth: 4, max_bytes: MAX_MESSAGE, allow_bom: false };
    let value = json::parse_bytes(bytes, &opts).map_err(|_| Reject::NotJson)?;
    let Some(obj) = value.as_object() else { return Err(Reject::BadField) };
    if obj.keys().any(|k| !ALLOWED_KEYS.contains(&k.as_str())) {
        return Err(Reject::UnknownField);
    }
    match obj.get("token").and_then(Value::as_str) {
        Some(hex) if token.matches_hex(hex.as_bytes()) => {}
        _ => return Err(Reject::BadToken),
    }
    if obj.get("v").and_then(Value::as_i64) != Some(WIRE_VERSION) {
        return Err(Reject::BadVersion);
    }
    let event = obj.get("event").and_then(Value::as_str).ok_or(Reject::BadField)?;
    let event = HookEvent::parse(event).ok_or(Reject::UnknownEvent)?;
    let session_id = obj.get("session_id").and_then(Value::as_str).ok_or(Reject::BadField)?.to_owned();
    let sub_agent = obj.get("sub_agent").and_then(Value::as_bool).ok_or(Reject::BadField)?;
    let ts_ms = obj.get("ts_ms").and_then(Value::as_i64).ok_or(Reject::BadField)?;
    let opt = |key: &str| -> Result<Option<String>, Reject> {
        match obj.get(key) {
            None => Ok(None),
            Some(Value::String(s)) => Ok(Some(s.clone())),
            Some(_) => Err(Reject::BadField),
        }
    };
    let sig = HookSignal {
        session_id,
        event,
        notification_type: opt("notification_type")?,
        sub_agent,
        source: opt("source")?,
        reason: opt("reason")?,
        cwd_label: opt("cwd_label")?,
        ts_ms,
    };
    if !fields_ok(&sig) {
        return Err(Reject::BadField);
    }
    Ok(sig)
}
