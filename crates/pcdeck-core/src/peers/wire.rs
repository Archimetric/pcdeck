//! 기기 간 메시지 직렬화·검사 (R5-T6 — PAIRING-SPEC v0.2.3 §6.4·§7.1·§7.2·§8.4 ⑤, S-21, CTO 결정 N-06).
//!
//! 두 묶음:
//! - **봉투**(연결 뒤 요청·응답, §7.2): 요청 `{v, msg_id, from, to, counter, ts_ms, type, payload}`, 응답 `{v, re, from, to, ts_ms,
//!   ok:true, payload}` 또는 `{v, re, from, to, ts_ms, ok:false, error}`.
//! - **페어링 메시지**(§6.4, 코드 확인 `pk_*` 는 T3 `pairing::passkey`): XX 2·3 와 IK 1·2 의 페이로드 `{"proto":1}` 고정(N-06 —
//!   이름은 `hello` 에서만), `hello{name, app_version}`, `approve{perm_granted}`, `commit{perm_granted}`, `ack`, `done`,
//!   `reject{code}`, `abort{code}`. 모두 `type` 열쇠로 종류를 밝힌다(`pk_*` 와 같은 꼴).
//!
//! 엄격 규칙(§7.2·§6.4 끝 S-21): 모르는 키·**중복 키**(코어 JSON 파서가 거부 — 검사 단계와 처리 단계가 다른 값을 읽는 파서 차이를
//! 막는다)·정수 아닌 숫자·정수 범위 밖(`counter`·`ts_ms` = 0 ~ 2^53−1)·`msg_id`/`re`/`from`/`to` 가 정확히 32글자 소문자 16진이
//! 아님 → 거부. 앱 평문 16 KiB 초과도 거부(§4.3). 판정 순서는 처리 순서 ⑤ 그대로 — `v` 가 먼저(`UNSUPPORTED_VERSION`), 나머지
//! 형식은 `INVALID_REQUEST`.
//!
//! **알 수 없는 `msg_id`**: 형식이 깨져 `msg_id` 를 못 읽은 요청에도 오류 응답은 보낸다(신뢰 기기에게는 진단 정보를 준다 — §13).
//! 그때 `re` 는 32글자 0 ([`UNKNOWN_RE`]) — 요청자는 자기 `msg_id` 와 다르므로 그 응답을 "형식 오류" 로만 읽는다.

use crate::error::ErrorCode;
use crate::json::{self, Object, ParseOptions, Value};
use crate::peers::Permission;
use crate::peers::net::frame::MAX_APP_PLAINTEXT;
use crate::peers::types::{PermLevel, parse_perm_granted};

/// 봉투 버전(§7.2).
pub const ENVELOPE_VERSION: i64 = 1;
/// JavaScript 안전 정수 상한 2^53−1(§7.2 S-21).
pub const MAX_SAFE_INT: i64 = (1 << 53) - 1;
/// 봉투 JSON 깊이 상한(봉투 1 + payload 안 객체·배열 몇 단).
pub const MAX_DEPTH: usize = 8;
/// `msg_id` 를 못 읽었을 때의 `re`.
pub const UNKNOWN_RE: &str = "00000000000000000000000000000000";
/// 요청 봉투의 키(정확히 이 여덟 개).
pub const REQUEST_KEYS: [&str; 8] = ["v", "msg_id", "from", "to", "counter", "ts_ms", "type", "payload"];

/// 정확히 32글자 소문자 16진인가(`msg_id`·`re`·`from`·`to`·`device_id`).
pub fn is_id32(s: &str) -> bool {
    s.len() == 32 && s.bytes().all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b))
}

/// 소문자 16진.
pub fn hex_lower(b: &[u8]) -> String {
    const D: &[u8; 16] = b"0123456789abcdef";
    let mut s = String::with_capacity(b.len() * 2);
    for x in b {
        s.push(D[(x >> 4) as usize] as char);
        s.push(D[(x & 15) as usize] as char);
    }
    s
}

fn parse_opts() -> ParseOptions {
    ParseOptions { max_depth: MAX_DEPTH, max_bytes: MAX_APP_PLAINTEXT, allow_bom: false }
}

/// 0 ~ 2^53−1 정수(정수 표기만 — `1.0`·`1e3` 은 거부).
pub fn safe_uint(v: &Value) -> Option<i64> {
    let n = v.as_number()?;
    if !n.is_integer() {
        return None;
    }
    let i = n.as_i64()?;
    (0..=MAX_SAFE_INT).contains(&i).then_some(i)
}

// ---------- 요청 봉투 ----------

/// 해석된 요청(⑤ 의 형식 검사를 통과한 것). `type` 은 문자열 그대로 — 열거형 판정(⑥)은 처리기가 한다.
#[derive(Clone, Debug, PartialEq)]
pub struct Request {
    pub msg_id: String,
    pub from: String,
    pub to: String,
    pub counter: i64,
    pub ts_ms: i64,
    pub type_name: String,
    pub payload: Object,
}

/// 봉투 해석 실패 — 응답 코드와 읽어 낸 `msg_id`(있으면).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct EnvelopeError {
    pub code: ErrorCode,
    pub msg_id: Option<String>,
}

impl EnvelopeError {
    fn invalid(msg_id: Option<String>) -> EnvelopeError {
        EnvelopeError { code: ErrorCode::InvalidRequest, msg_id }
    }
}

/// 요청 봉투 해석(⑤ 의 `v`·허용 키·형식·중복 키·정수 범위). `from`·`to`·`ts_ms`·`counter` 의 **의미** 판정은 처리기.
pub fn decode_request(bytes: &[u8]) -> Result<Request, EnvelopeError> {
    if bytes.len() > MAX_APP_PLAINTEXT {
        return Err(EnvelopeError::invalid(None));
    }
    let v = json::parse_bytes(bytes, &parse_opts()).map_err(|_| EnvelopeError::invalid(None))?;
    let Value::Object(o) = v else { return Err(EnvelopeError::invalid(None)) };
    let msg_id = o.get("msg_id").and_then(Value::as_str).filter(|s| is_id32(s)).map(str::to_owned);
    // ① 버전 — 다른 무엇보다 먼저(모르는 버전의 다른 형식을 INVALID 로 오판하지 않게).
    match o.get("v").map(safe_uint) {
        Some(Some(ENVELOPE_VERSION)) => {}
        Some(Some(_)) => return Err(EnvelopeError { code: ErrorCode::UnsupportedVersion, msg_id }),
        _ => return Err(EnvelopeError::invalid(msg_id)),
    }
    if o.len() != REQUEST_KEYS.len() || REQUEST_KEYS.iter().any(|k| !o.contains_key(*k)) {
        return Err(EnvelopeError::invalid(msg_id));
    }
    let Some(id) = msg_id.clone() else { return Err(EnvelopeError::invalid(None)) };
    let id32 = |k: &str| o.get(k).and_then(Value::as_str).filter(|s| is_id32(s)).map(str::to_owned);
    let (Some(from), Some(to)) = (id32("from"), id32("to")) else { return Err(EnvelopeError::invalid(msg_id)) };
    let (Some(counter), Some(ts_ms)) = (o.get("counter").and_then(safe_uint), o.get("ts_ms").and_then(safe_uint)) else {
        return Err(EnvelopeError::invalid(msg_id));
    };
    let Some(type_name) = o.get("type").and_then(Value::as_str).filter(|s| !s.is_empty() && s.len() <= 64) else {
        return Err(EnvelopeError::invalid(msg_id));
    };
    let Some(Value::Object(payload)) = o.get("payload") else { return Err(EnvelopeError::invalid(msg_id)) };
    Ok(Request { msg_id: id, from, to, counter, ts_ms, type_name: type_name.to_owned(), payload: payload.clone() })
}

/// 요청 봉투 쓰기(요청자). 키는 코어 JSON 이 정렬한다.
pub fn encode_request(r: &Request) -> Vec<u8> {
    let v = Value::object([
        ("v", Value::from(ENVELOPE_VERSION)),
        ("msg_id", Value::from(r.msg_id.as_str())),
        ("from", Value::from(r.from.as_str())),
        ("to", Value::from(r.to.as_str())),
        ("counter", Value::from(r.counter)),
        ("ts_ms", Value::from(r.ts_ms)),
        ("type", Value::from(r.type_name.as_str())),
        ("payload", Value::Object(r.payload.clone())),
    ]);
    json::to_string(&v).into_bytes()
}

// ---------- 응답 봉투 ----------

/// 응답(§7.2). `result` = 성공 payload 또는 오류 코드.
#[derive(Clone, Debug, PartialEq)]
pub struct Response {
    pub re: String,
    pub from: String,
    pub to: String,
    pub ts_ms: i64,
    pub result: Result<Object, ErrorCode>,
}

pub fn encode_response(r: &Response) -> Vec<u8> {
    let mut pairs: Vec<(&str, Value)> = vec![
        ("v", Value::from(ENVELOPE_VERSION)),
        ("re", Value::from(r.re.as_str())),
        ("from", Value::from(r.from.as_str())),
        ("to", Value::from(r.to.as_str())),
        ("ts_ms", Value::from(r.ts_ms)),
    ];
    match &r.result {
        Ok(p) => {
            pairs.push(("ok", Value::from(true)));
            pairs.push(("payload", Value::Object(p.clone())));
        }
        Err(code) => {
            pairs.push(("ok", Value::from(false)));
            pairs.push(("error", Value::from(code.as_str())));
        }
    }
    json::to_string(&Value::object(pairs)).into_bytes()
}

/// 응답 해석(요청자 쪽 — 같은 엄격 규칙). 형식이 틀리면 `None`(요청자는 연결 실패로 다룬다).
pub fn decode_response(bytes: &[u8]) -> Option<Response> {
    if bytes.len() > MAX_APP_PLAINTEXT {
        return None;
    }
    let v = json::parse_bytes(bytes, &parse_opts()).ok()?;
    let o = v.as_object()?;
    if o.get("v").and_then(safe_uint)? != ENVELOPE_VERSION || o.len() != 7 {
        return None;
    }
    let id32 = |k: &str| o.get(k).and_then(Value::as_str).filter(|s| is_id32(s)).map(str::to_owned);
    let (re, from, to) = (id32("re")?, id32("from")?, id32("to")?);
    let ts_ms = o.get("ts_ms").and_then(safe_uint)?;
    let result = match o.get("ok")?.as_bool()? {
        true => match o.get("payload")? {
            Value::Object(p) => Ok(p.clone()),
            _ => return None,
        },
        false => Err(ErrorCode::parse(o.get("error")?.as_str()?)?),
    };
    Some(Response { re, from, to, ts_ms, result })
}

// ---------- 핸드셰이크 페이로드 ----------

/// XX 2·3, IK 1·2 의 페이로드(N-06 — 이름 없음).
pub const PROTO_PAYLOAD: &[u8] = b"{\"proto\":1}";

/// 핸드셰이크 페이로드가 정확히 `{"proto":1}` 인가(키 하나, 값 정수 1).
pub fn is_proto_payload(bytes: &[u8]) -> bool {
    let Ok(v) = json::parse_bytes(bytes, &ParseOptions { max_depth: 2, max_bytes: 64, allow_bom: false }) else { return false };
    let Some(o) = v.as_object() else { return false };
    o.len() == 1 && o.get("proto").and_then(safe_uint) == Some(1)
}

// ---------- 페어링 메시지 (§6.4) ----------

/// `reject`·`abort` 의 코드(§6.4).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PairCode {
    LocalRefused,
    Internal,
    Timeout,
}

impl PairCode {
    pub const fn as_str(self) -> &'static str {
        match self {
            PairCode::LocalRefused => "LOCAL_REFUSED",
            PairCode::Internal => "INTERNAL",
            PairCode::Timeout => "TIMEOUT",
        }
    }

    pub fn parse(s: &str) -> Option<PairCode> {
        [PairCode::LocalRefused, PairCode::Internal, PairCode::Timeout].into_iter().find(|c| c.as_str() == s)
    }
}

/// 코드 확인 뒤의 페어링 메시지(`pk_*` 제외).
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum PairMsg {
    /// 이름·판(상대가 준 글자 — 받는 쪽이 §21 정규화).
    Hello { name: String, app_version: String },
    Approve { perm: Permission },
    Commit { perm: Permission },
    Ack,
    Done,
    Reject { code: PairCode },
    Abort { code: PairCode },
}

/// `hello` 글자의 원문 상한(정규화 전 — 정규화가 64바이트로 자르지만 큰 입력을 받지 않게).
pub const HELLO_FIELD_MAX: usize = 1024;

impl PairMsg {
    pub fn encode(&self) -> Vec<u8> {
        let v = match self {
            PairMsg::Hello { name, app_version } => Value::object([
                ("type", Value::from("hello")),
                ("name", Value::from(name.as_str())),
                ("app_version", Value::from(app_version.as_str())),
            ]),
            PairMsg::Approve { perm } => {
                Value::object([("type", Value::from("approve")), ("perm_granted", Value::from(perm_str(*perm)))])
            }
            PairMsg::Commit { perm } => {
                Value::object([("type", Value::from("commit")), ("perm_granted", Value::from(perm_str(*perm)))])
            }
            PairMsg::Ack => Value::object([("type", Value::from("ack"))]),
            PairMsg::Done => Value::object([("type", Value::from("done"))]),
            PairMsg::Reject { code } => Value::object([("type", Value::from("reject")), ("code", Value::from(code.as_str()))]),
            PairMsg::Abort { code } => Value::object([("type", Value::from("abort")), ("code", Value::from(code.as_str()))]),
        };
        json::to_string(&v).into_bytes()
    }

    /// 엄격 해석 — 모르는 `type`·필드, 중복 키, 잘못된 값 → `None`(페어링 즉시 중단, §6.4 끝).
    pub fn decode(bytes: &[u8]) -> Option<PairMsg> {
        let v = json::parse_bytes(bytes, &ParseOptions { max_depth: 2, max_bytes: 4096, allow_bom: false }).ok()?;
        let o = v.as_object()?;
        let field = |k: &str| o.get(k).and_then(Value::as_str);
        match field("type")? {
            "hello" if o.len() == 3 => {
                let (name, ver) = (field("name")?, field("app_version")?);
                (name.len() <= HELLO_FIELD_MAX && ver.len() <= HELLO_FIELD_MAX)
                    .then(|| PairMsg::Hello { name: name.to_owned(), app_version: ver.to_owned() })
            }
            "approve" if o.len() == 2 => Some(PairMsg::Approve { perm: parse_perm_granted(field("perm_granted")?)? }),
            "commit" if o.len() == 2 => Some(PairMsg::Commit { perm: parse_perm_granted(field("perm_granted")?)? }),
            "ack" if o.len() == 1 => Some(PairMsg::Ack),
            "done" if o.len() == 1 => Some(PairMsg::Done),
            "reject" if o.len() == 2 => Some(PairMsg::Reject { code: PairCode::parse(field("code")?)? }),
            "abort" if o.len() == 2 => Some(PairMsg::Abort { code: PairCode::parse(field("code")?)? }),
            _ => None,
        }
    }
}

/// 권한 단계의 저장·전송 문자열.
pub fn perm_str(p: Permission) -> &'static str {
    PermLevel::from_permission(p).as_str()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn id32_shape() {
        assert!(is_id32("0123456789abcdef0123456789abcdef"));
        assert!(!is_id32("0123456789ABCDEF0123456789abcdef"));
        assert!(!is_id32("0123456789abcdef0123456789abcde"));
    }
}
