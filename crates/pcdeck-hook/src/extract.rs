//! 훅 입력(JSON)에서 허용 필드만 꺼낸다 (MASTERPLAN-R4 D-1, 03 IF-01 "나머지는 메모리에서 버린다", F-04.4).
//!
//! 꺼내는 것(DOC-ORACLE A-9 공통·이벤트별 필드): 최상위 객체의 `hook_event_name`·`session_id`·`cwd`·`notification_type`·
//! `source`·`reason`(문자열일 때만), `agent_id`(값은 버리고 **있는지만** — null 이 아니면 서브에이전트).
//!
//! 꺼내지 않는 것: 그 밖의 모든 키 — `prompt`·`tool_input`·`tool_response`·`last_assistant_message`·`transcript_path`·
//! `message` 등. 이 스캐너는 그 값들을 **복사하지 않고 건너뛰기만** 한다(문자열 해석·할당 없음). 그래서 원본 입력
//! 버퍼 하나만 지우면 그 내용이 이 프로세스 메모리에 남지 않는다(입력 버퍼 지우기는 `input.rs`).
//!
//! 규칙: 최상위는 객체여야 하고 뒤에 공백 외 글자가 없어야 한다. 꺼낼 키가 두 번 나오면 입력 전체를 버린다(해석이
//! 갈리는 입력). 꺼낸 문자열은 [`STRING_MAX`] 바이트 이하. 중첩은 [`DEPTH_MAX`] 까지(반복문 — 재귀 없음, 스택 걱정 없음).
//! 건너뛰는 값의 문법은 느슨하게만 본다(따옴표·괄호 짝·이스케이프 모양) — 그 값은 쓰지 않으므로 엄격 검증이 필요 없다.

use pcdeck_core::claude::ingest::{HookSignal, SESSION_ID_MAX};
use pcdeck_core::claude::mask;
use pcdeck_core::claude::receiver::sec::wipe;
use pcdeck_core::claude::receiver::wire;
use pcdeck_core::claude::state::HookEvent;
use pcdeck_core::event_log::is_identifier;

/// 꺼낸 문자열 하나의 최대 바이트.
pub const STRING_MAX: usize = 4096;
/// 키 이름 최대 바이트(이보다 긴 키는 꺼낼 키가 아니다 — 해석하지 않고 건너뜀).
pub const KEY_MAX: usize = 64;
/// 건너뛰는 값의 최대 중첩.
pub const DEPTH_MAX: usize = 4096;

/// 꺼낼 키. 순서 = [`Facts`] 채우는 순서.
pub const WANTED: [&str; 7] = ["hook_event_name", "session_id", "cwd", "notification_type", "agent_id", "source", "reason"];

/// 꺼낸 값. `cwd` 는 전체 경로라 drop 에서 지운다.
#[derive(Default)]
pub struct Facts {
    pub hook_event_name: Option<String>,
    pub session_id: Option<String>,
    pub cwd: Option<String>,
    pub notification_type: Option<String>,
    pub agent_present: bool,
    pub source: Option<String>,
    pub reason: Option<String>,
}

impl Drop for Facts {
    fn drop(&mut self) {
        if let Some(c) = self.cwd.take() {
            let mut b = c.into_bytes();
            wipe(&mut b);
        }
    }
}

impl Facts {
    /// 보낼 신호. `session_id` 가 식별자 모양이 아니면 `None`(수신기도 거부한다 — 보내지 않음).
    /// 폴더는 마지막 이름만 남기고 가림 규칙을 적용한다(코어가 한 번 더 — 이중 방어).
    pub fn to_signal(&self, event: HookEvent, ts_ms: i64) -> Option<HookSignal> {
        let session_id = self.session_id.as_deref().filter(|s| is_identifier(s, SESSION_ID_MAX))?.to_owned();
        let tag = |v: &Option<String>| v.as_deref().filter(|s| is_identifier(s, wire::TAG_MAX)).map(str::to_owned);
        let sig = HookSignal {
            session_id,
            event,
            notification_type: tag(&self.notification_type),
            sub_agent: self.agent_present,
            source: tag(&self.source),
            reason: tag(&self.reason),
            cwd_label: self.cwd.as_deref().and_then(mask::cwd_label),
            ts_ms,
        };
        wire::fields_ok(&sig).then_some(sig)
    }
}

struct Scanner<'a> {
    s: &'a [u8],
    i: usize,
}

impl<'a> Scanner<'a> {
    fn peek(&self) -> Option<u8> {
        self.s.get(self.i).copied()
    }

    fn bump(&mut self) {
        self.i = self.i.saturating_add(1);
    }

    fn ws(&mut self) {
        while matches!(self.peek(), Some(b' ' | b'\t' | b'\n' | b'\r')) {
            self.bump();
        }
    }

    fn eat(&mut self, b: u8) -> Option<()> {
        (self.peek()? == b).then(|| self.bump())
    }

    fn literal(&mut self, word: &[u8]) -> Option<()> {
        let end = self.i.checked_add(word.len())?;
        (self.s.get(self.i..end)? == word).then(|| self.i = end)
    }

    fn number(&mut self) -> Option<()> {
        let start = self.i;
        while matches!(self.peek(), Some(b'0'..=b'9' | b'-' | b'+' | b'.' | b'e' | b'E')) {
            self.bump();
        }
        (self.i > start).then_some(())
    }

    /// 문자열을 건너뛰고 따옴표 안쪽 원문 범위(이스케이프 해석 전)를 돌려준다. 제어 문자·잘못된 이스케이프 모양이면 `None`.
    fn string_raw(&mut self) -> Option<&'a [u8]> {
        self.eat(b'"')?;
        let start = self.i;
        loop {
            match self.peek()? {
                b'"' => {
                    let raw = self.s.get(start..self.i)?;
                    self.bump();
                    return Some(raw);
                }
                b'\\' => {
                    self.bump();
                    match self.peek()? {
                        b'"' | b'\\' | b'/' | b'b' | b'f' | b'n' | b'r' | b't' => self.bump(),
                        b'u' => {
                            self.bump();
                            for _ in 0..4 {
                                if !self.peek()?.is_ascii_hexdigit() {
                                    return None;
                                }
                                self.bump();
                            }
                        }
                        _ => return None,
                    }
                }
                c if c < 0x20 => return None,
                _ => self.bump(),
            }
        }
    }

    /// 값 하나를 건너뛴다(내용은 보지 않는다).
    fn skip_value(&mut self) -> Option<()> {
        let mut stack: Vec<u8> = Vec::new();
        loop {
            self.ws();
            match self.peek()? {
                b'{' => {
                    self.bump();
                    self.ws();
                    if self.peek()? == b'}' {
                        self.bump();
                    } else {
                        stack.push(b'}');
                        if stack.len() > DEPTH_MAX {
                            return None;
                        }
                        self.string_raw()?;
                        self.ws();
                        self.eat(b':')?;
                        continue;
                    }
                }
                b'[' => {
                    self.bump();
                    self.ws();
                    if self.peek()? == b']' {
                        self.bump();
                    } else {
                        stack.push(b']');
                        if stack.len() > DEPTH_MAX {
                            return None;
                        }
                        continue;
                    }
                }
                b'"' => {
                    self.string_raw()?;
                }
                b't' => self.literal(b"true")?,
                b'f' => self.literal(b"false")?,
                b'n' => self.literal(b"null")?,
                b'-' | b'0'..=b'9' => self.number()?,
                _ => return None,
            }
            // 값 하나가 끝났다 — 닫는 괄호들과 쉼표 처리.
            loop {
                let Some(&close) = stack.last() else { return Some(()) };
                self.ws();
                match self.peek()? {
                    b',' => {
                        self.bump();
                        if close == b'}' {
                            self.ws();
                            self.string_raw()?;
                            self.ws();
                            self.eat(b':')?;
                        }
                        break;
                    }
                    c if c == close => {
                        self.bump();
                        stack.pop();
                    }
                    _ => return None,
                }
            }
        }
    }
}

/// JSON 문자열 원문(따옴표 안쪽)의 이스케이프를 풀어 UTF-8 문자열로. 결과는 원문보다 길지 않으므로 처음 잡은 용량을
/// 넘지 않는다(재할당 없음).
fn decode(raw: &[u8]) -> Option<String> {
    let mut out: Vec<u8> = Vec::with_capacity(raw.len());
    let mut i = 0usize;
    let hex4 = |at: usize| -> Option<u32> {
        let h = raw.get(at..at.checked_add(4)?)?;
        u32::from_str_radix(std::str::from_utf8(h).ok()?, 16).ok()
    };
    while let Some(&b) = raw.get(i) {
        if b != b'\\' {
            out.push(b);
            i += 1;
            continue;
        }
        let esc = *raw.get(i + 1)?;
        i += 2;
        let ch = match esc {
            b'"' => '"',
            b'\\' => '\\',
            b'/' => '/',
            b'b' => '\u{8}',
            b'f' => '\u{c}',
            b'n' => '\n',
            b'r' => '\r',
            b't' => '\t',
            b'u' => {
                let hi = hex4(i)?;
                i += 4;
                let code = if (0xD800..0xDC00).contains(&hi) {
                    if raw.get(i..i + 2)? != b"\\u" {
                        return None;
                    }
                    let lo = hex4(i + 2)?;
                    if !(0xDC00..0xE000).contains(&lo) {
                        return None;
                    }
                    i += 6;
                    0x10000 + ((hi - 0xD800) << 10) + (lo - 0xDC00)
                } else if (0xDC00..0xE000).contains(&hi) {
                    return None;
                } else {
                    hi
                };
                char::from_u32(code)?
            }
            _ => return None,
        };
        let mut tmp = [0u8; 4];
        out.extend_from_slice(ch.encode_utf8(&mut tmp).as_bytes());
    }
    match String::from_utf8(out) {
        Ok(s) => Some(s),
        Err(e) => {
            let mut b = e.into_bytes();
            wipe(&mut b);
            None
        }
    }
}

/// 입력에서 허용 필드를 꺼낸다. 형식이 맞지 않으면 `None`(보내지 않는다).
pub fn extract(input: &[u8]) -> Option<Facts> {
    let mut sc = Scanner { s: input, i: 0 };
    let mut f = Facts::default();
    let mut seen = [false; WANTED.len()];
    sc.ws();
    sc.eat(b'{')?;
    sc.ws();
    if sc.peek()? == b'}' {
        sc.bump();
    } else {
        loop {
            sc.ws();
            let raw_key = sc.string_raw()?;
            sc.ws();
            sc.eat(b':')?;
            sc.ws();
            let idx = if raw_key.len() <= KEY_MAX {
                decode(raw_key).and_then(|k| WANTED.iter().position(|w| *w == k))
            } else {
                None
            };
            match idx {
                Some(i) => {
                    let slot = seen.get_mut(i)?;
                    if *slot {
                        return None;
                    }
                    *slot = true;
                    if WANTED.get(i) == Some(&"agent_id") {
                        f.agent_present = sc.peek()? != b'n';
                        sc.skip_value()?;
                    } else if sc.peek()? == b'"' {
                        let raw = sc.string_raw()?;
                        if raw.len() > STRING_MAX * 6 {
                            return None;
                        }
                        let v = decode(raw)?;
                        if v.len() > STRING_MAX {
                            let mut b = v.into_bytes();
                            wipe(&mut b);
                            return None;
                        }
                        match i {
                            0 => f.hook_event_name = Some(v),
                            1 => f.session_id = Some(v),
                            2 => f.cwd = Some(v),
                            3 => f.notification_type = Some(v),
                            5 => f.source = Some(v),
                            6 => f.reason = Some(v),
                            _ => {}
                        }
                    } else {
                        sc.skip_value()?;
                    }
                }
                None => sc.skip_value()?,
            }
            sc.ws();
            match sc.peek()? {
                b',' => sc.bump(),
                b'}' => {
                    sc.bump();
                    break;
                }
                _ => return None,
            }
        }
    }
    sc.ws();
    (sc.i == input.len()).then_some(f)
}

#[cfg(test)]
mod tests {
    use super::*;

    const CANARY: &str = "CANARY-PROMPT-7f3a";

    fn sample(extra: &str) -> String {
        format!(
            "{{\"session_id\":\"abc-123\",\"transcript_path\":\"C:\\\\x\\\\{CANARY}.jsonl\",\"cwd\":\"C:\\\\work\\\\demo\",\
             \"hook_event_name\":\"UserPromptSubmit\",\"prompt\":\"{CANARY} sk-ant-FAKEFAKEFAKEFAKEFAKE\",\
             \"tool_input\":{{\"command\":\"echo {CANARY}\",\"nested\":[1,2,{{\"a\":[true,false,null,-1.5e3]}}]}}{extra}}}"
        )
    }

    #[test]
    fn picks_only_allowed_fields() {
        let s = sample("");
        let f = extract(s.as_bytes()).unwrap();
        assert_eq!(f.hook_event_name.as_deref(), Some("UserPromptSubmit"));
        assert_eq!(f.session_id.as_deref(), Some("abc-123"));
        assert_eq!(f.cwd.as_deref(), Some("C:\\work\\demo"));
        assert!(!f.agent_present);
        let sig = f.to_signal(HookEvent::UserPromptSubmit, 5).unwrap();
        assert_eq!(sig.cwd_label.as_deref(), Some("demo"));
        assert!(!format!("{sig:?}").contains(CANARY), "신호에 카나리 없음");
    }

    #[test]
    fn agent_id_presence_only() {
        let f = extract(sample(",\"agent_id\":\"sub-9\"").as_bytes()).unwrap();
        assert!(f.agent_present);
        let f = extract(sample(",\"agent_id\":null").as_bytes()).unwrap();
        assert!(!f.agent_present);
    }

    #[test]
    fn duplicate_wanted_key_rejects_whole_input() {
        assert!(extract(sample(",\"session_id\":\"other\"").as_bytes()).is_none());
        // 이스케이프로 숨긴 같은 키도 같은 키다
        assert!(extract(sample(",\"\\u0073ession_id\":\"other\"").as_bytes()).is_none());
    }

    #[test]
    fn broken_inputs_are_none() {
        for bad in ["", "[]", "{", "{\"a\":}", "{\"a\":1,}", "{\"a\":1} x", "{\"a\":\"\u{1}\"}", "{\"a\":\"\\q\"}", "nul"] {
            assert!(extract(bad.as_bytes()).is_none(), "{bad:?}");
        }
    }

    #[test]
    fn deep_nesting_in_skipped_value_is_bounded() {
        let deep = format!("{{\"x\":{}{}}}", "[".repeat(DEPTH_MAX + 2), "]".repeat(DEPTH_MAX + 2));
        assert!(extract(deep.as_bytes()).is_none());
        let ok = format!("{{\"session_id\":\"s\",\"x\":{}{}}}", "[".repeat(100), "]".repeat(100));
        assert_eq!(extract(ok.as_bytes()).unwrap().session_id.as_deref(), Some("s"));
    }

    #[test]
    fn unicode_escapes_and_surrogates() {
        let f = extract("{\"cwd\":\"C:\\\\\\uD55C\\uAE00\\\\\\uD83D\\uDE00\"}".as_bytes()).unwrap();
        assert_eq!(f.cwd.as_deref(), Some("C:\\한글\\😀"));
        assert!(extract("{\"cwd\":\"\\uD83D\"}".as_bytes()).is_none(), "짝 없는 서로게이트");
    }

    #[test]
    fn secret_shaped_cwd_is_masked() {
        let f = extract("{\"session_id\":\"s1\",\"cwd\":\"C:\\\\ghp_FAKEFAKEFAKEFAKEFAKE1234\"}".as_bytes()).unwrap();
        let sig = f.to_signal(HookEvent::Stop, 1).unwrap();
        assert_eq!(sig.cwd_label.as_deref(), Some(mask::MASKED));
    }

    #[test]
    fn bad_session_id_is_not_sent() {
        let f = extract("{\"session_id\":\"has space\"}".as_bytes()).unwrap();
        assert!(f.to_signal(HookEvent::Stop, 1).is_none());
    }
}
