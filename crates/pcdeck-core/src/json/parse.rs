//! JSON 파서 (RFC 8259). 재귀 하강, 깊이 제한 있음, 패닉 경로 없음.
//!
//! 거부하는 것 (모두 `ParseError` 로 끝난다 — 오프셋은 바이트 위치):
//! - 입력 크기 초과(`TooLarge`), UTF-8 아님(`InvalidUtf8`), BOM(`Bom`, 옵션으로 허용 가능)
//! - 끝의 쓰레기(`TrailingData`), 잘린 입력(`UnexpectedEnd`), 빈 입력(`UnexpectedEnd`)
//! - 문자열 안 날것의 제어 문자 U+0000~U+001F(`ControlCharInString`)
//! - 알 수 없는 이스케이프(`InvalidEscape`), 잘못된 `\uXXXX`(`InvalidUnicodeEscape`),
//!   짝 없는 서로게이트(`LoneSurrogate`)
//! - 숫자 문법 위반(앞자리 0, `+1`, `.5`, `1.`, `1e`, `NaN`, `Infinity` — `InvalidNumber`),
//!   범위 밖(i64 를 넘는 정수, 무한대가 되는 실수 — `NumberOutOfRange`), 100 글자 초과(`NumberTooLong`)
//! - 중복 키(`DuplicateKey`), 깊이 초과(`TooDeep`)
//!
//! 공백은 RFC 의 4가지(스페이스·탭·LF·CR)만 인정한다.

use super::number::Number;
use super::value::{Object, Value};
use std::fmt;

/// 기본 중첩 깊이 상한(객체·배열이 겹치는 수).
pub const DEFAULT_MAX_DEPTH: usize = 64;
/// 옵션으로도 넘을 수 없는 깊이 상한 — 재귀가 스택을 다 쓰지 않게.
pub const HARD_MAX_DEPTH: usize = 512;
/// 기본 최대 입력 크기 (1 MiB).
pub const DEFAULT_MAX_BYTES: usize = 1 << 20;
/// 숫자 하나의 최대 글자 수 (RFC 8259 §9 — 구현이 범위·정밀도 한계를 둘 수 있다).
pub const MAX_NUMBER_LEN: usize = 100;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ParseOptions {
    pub max_depth: usize,
    pub max_bytes: usize,
    /// `true` 면 맨 앞의 BOM(U+FEFF) 하나를 건너뛴다. 기본 `false`(거부).
    pub allow_bom: bool,
}

impl Default for ParseOptions {
    fn default() -> Self {
        ParseOptions {
            max_depth: DEFAULT_MAX_DEPTH,
            max_bytes: DEFAULT_MAX_BYTES,
            allow_bom: false,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ParseErrorKind {
    TooLarge,
    InvalidUtf8,
    Bom,
    UnexpectedEnd,
    UnexpectedChar,
    TrailingData,
    TooDeep,
    InvalidLiteral,
    InvalidNumber,
    NumberOutOfRange,
    NumberTooLong,
    ControlCharInString,
    InvalidEscape,
    InvalidUnicodeEscape,
    LoneSurrogate,
    DuplicateKey,
    ExpectedKey,
    ExpectedColon,
    ExpectedCommaOrEnd,
}

impl ParseErrorKind {
    /// 사람용 문구 키(문구 표 `resp_json.rs`) — 사용자 설정 파일(Claude Code 설정·보호 목록)의 형식 오류를 화면에 보일 때도 쓴다.
    pub fn key(&self) -> &'static str {
        match self {
            ParseErrorKind::TooLarge => "json.error.too_large",
            ParseErrorKind::InvalidUtf8 => "json.error.invalid_utf8",
            ParseErrorKind::Bom => "json.error.bom",
            ParseErrorKind::UnexpectedEnd => "json.error.unexpected_end",
            ParseErrorKind::UnexpectedChar => "json.error.unexpected_char",
            ParseErrorKind::TrailingData => "json.error.trailing_data",
            ParseErrorKind::TooDeep => "json.error.too_deep",
            ParseErrorKind::InvalidLiteral => "json.error.invalid_literal",
            ParseErrorKind::InvalidNumber => "json.error.invalid_number",
            ParseErrorKind::NumberOutOfRange => "json.error.number_out_of_range",
            ParseErrorKind::NumberTooLong => "json.error.number_too_long",
            ParseErrorKind::ControlCharInString => "json.error.control_char",
            ParseErrorKind::InvalidEscape => "json.error.invalid_escape",
            ParseErrorKind::InvalidUnicodeEscape => "json.error.invalid_unicode_escape",
            ParseErrorKind::LoneSurrogate => "json.error.lone_surrogate",
            ParseErrorKind::DuplicateKey => "json.error.duplicate_key",
            ParseErrorKind::ExpectedKey => "json.error.expected_key",
            ParseErrorKind::ExpectedColon => "json.error.expected_colon",
            ParseErrorKind::ExpectedCommaOrEnd => "json.error.expected_comma_or_end",
        }
    }

    /// 한국어 문구.
    pub fn message_ko(&self) -> &'static str {
        crate::i18n::ko(self.key())
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ParseError {
    pub kind: ParseErrorKind,
    /// 오류가 난 바이트 위치.
    pub offset: usize,
}

impl fmt::Display for ParseError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "JSON error at byte {}: {}", self.offset, self.kind.key())
    }
}

impl std::error::Error for ParseError {}

/// 기본 옵션으로 파싱한다.
pub fn parse(input: &str) -> Result<Value, ParseError> {
    parse_with(input, &ParseOptions::default())
}

/// 바이트 입력(파일 등). 크기를 먼저 보고, UTF-8 을 확인한 뒤 파싱한다.
pub fn parse_bytes(input: &[u8], opts: &ParseOptions) -> Result<Value, ParseError> {
    if input.len() > opts.max_bytes {
        return Err(err(ParseErrorKind::TooLarge, 0));
    }
    match std::str::from_utf8(input) {
        Ok(text) => parse_with(text, opts),
        Err(e) => Err(err(ParseErrorKind::InvalidUtf8, e.valid_up_to())),
    }
}

pub fn parse_with(input: &str, opts: &ParseOptions) -> Result<Value, ParseError> {
    if input.len() > opts.max_bytes {
        return Err(err(ParseErrorKind::TooLarge, 0));
    }
    let mut start = 0;
    if input.starts_with('\u{FEFF}') {
        if !opts.allow_bom {
            return Err(err(ParseErrorKind::Bom, 0));
        }
        start = '\u{FEFF}'.len_utf8();
    }
    let mut p = Parser {
        src: input,
        bytes: input.as_bytes(),
        pos: start,
        max_depth: opts.max_depth.min(HARD_MAX_DEPTH),
    };
    p.skip_ws();
    let value = p.value(0)?;
    p.skip_ws();
    if p.pos != p.bytes.len() {
        return Err(err(ParseErrorKind::TrailingData, p.pos));
    }
    Ok(value)
}

fn err(kind: ParseErrorKind, offset: usize) -> ParseError {
    ParseError { kind, offset }
}

struct Parser<'a> {
    src: &'a str,
    bytes: &'a [u8],
    pos: usize,
    max_depth: usize,
}

impl Parser<'_> {
    fn peek(&self) -> Option<u8> {
        self.bytes.get(self.pos).copied()
    }

    fn fail<T>(&self, kind: ParseErrorKind) -> Result<T, ParseError> {
        Err(err(kind, self.pos))
    }

    fn skip_ws(&mut self) {
        while let Some(b' ' | b'\t' | b'\n' | b'\r') = self.peek() {
            self.pos += 1;
        }
    }

    /// `depth` = 지금 열려 있는 객체·배열 수.
    fn value(&mut self, depth: usize) -> Result<Value, ParseError> {
        match self.peek() {
            None => self.fail(ParseErrorKind::UnexpectedEnd),
            Some(b'{') => self.object(self.enter(depth)?),
            Some(b'[') => self.array(self.enter(depth)?),
            Some(b'"') => self.string().map(Value::String),
            Some(b't') => self.literal(b"true", Value::Bool(true)),
            Some(b'f') => self.literal(b"false", Value::Bool(false)),
            Some(b'n') => self.literal(b"null", Value::Null),
            Some(b'-' | b'0'..=b'9') => self.number().map(Value::Number),
            Some(_) => self.fail(ParseErrorKind::UnexpectedChar),
        }
    }

    fn enter(&self, depth: usize) -> Result<usize, ParseError> {
        let next = depth + 1;
        if next > self.max_depth {
            return self.fail(ParseErrorKind::TooDeep);
        }
        Ok(next)
    }

    fn literal(&mut self, word: &[u8], value: Value) -> Result<Value, ParseError> {
        let rest = self.bytes.get(self.pos..).unwrap_or_default();
        if rest.starts_with(word) {
            self.pos += word.len();
            return Ok(value);
        }
        if word.starts_with(rest) {
            // 남은 입력이 낱말의 앞부분뿐 = 잘린 입력
            return Err(err(ParseErrorKind::UnexpectedEnd, self.bytes.len()));
        }
        self.fail(ParseErrorKind::InvalidLiteral)
    }

    fn object(&mut self, depth: usize) -> Result<Value, ParseError> {
        self.pos += 1; // '{'
        let mut map = Object::new();
        self.skip_ws();
        if self.peek() == Some(b'}') {
            self.pos += 1;
            return Ok(Value::Object(map));
        }
        loop {
            self.skip_ws();
            match self.peek() {
                Some(b'"') => {}
                None => return self.fail(ParseErrorKind::UnexpectedEnd),
                Some(_) => return self.fail(ParseErrorKind::ExpectedKey),
            }
            let key_offset = self.pos;
            let key = self.string()?;
            self.skip_ws();
            match self.peek() {
                Some(b':') => self.pos += 1,
                None => return self.fail(ParseErrorKind::UnexpectedEnd),
                Some(_) => return self.fail(ParseErrorKind::ExpectedColon),
            }
            self.skip_ws();
            let val = self.value(depth)?;
            if map.contains_key(&key) {
                return Err(err(ParseErrorKind::DuplicateKey, key_offset));
            }
            map.insert(key, val);
            self.skip_ws();
            match self.peek() {
                Some(b',') => self.pos += 1,
                Some(b'}') => {
                    self.pos += 1;
                    return Ok(Value::Object(map));
                }
                None => return self.fail(ParseErrorKind::UnexpectedEnd),
                Some(_) => return self.fail(ParseErrorKind::ExpectedCommaOrEnd),
            }
        }
    }

    fn array(&mut self, depth: usize) -> Result<Value, ParseError> {
        self.pos += 1; // '['
        let mut items = Vec::new();
        self.skip_ws();
        if self.peek() == Some(b']') {
            self.pos += 1;
            return Ok(Value::Array(items));
        }
        loop {
            self.skip_ws();
            items.push(self.value(depth)?);
            self.skip_ws();
            match self.peek() {
                Some(b',') => self.pos += 1,
                Some(b']') => {
                    self.pos += 1;
                    return Ok(Value::Array(items));
                }
                None => return self.fail(ParseErrorKind::UnexpectedEnd),
                Some(_) => return self.fail(ParseErrorKind::ExpectedCommaOrEnd),
            }
        }
    }

    fn digits(&mut self) -> usize {
        let start = self.pos;
        while let Some(b'0'..=b'9') = self.peek() {
            self.pos += 1;
        }
        self.pos - start
    }

    fn number(&mut self) -> Result<Number, ParseError> {
        let start = self.pos;
        if self.peek() == Some(b'-') {
            self.pos += 1;
        }
        match self.peek() {
            Some(b'0') => {
                self.pos += 1;
                if let Some(b'0'..=b'9') = self.peek() {
                    return self.fail(ParseErrorKind::InvalidNumber); // 앞자리 0
                }
            }
            Some(b'1'..=b'9') => {
                self.digits();
            }
            _ => return self.fail(ParseErrorKind::InvalidNumber),
        }
        let mut is_float = false;
        if self.peek() == Some(b'.') {
            self.pos += 1;
            is_float = true;
            if self.digits() == 0 {
                return self.fail(ParseErrorKind::InvalidNumber);
            }
        }
        if let Some(b'e' | b'E') = self.peek() {
            self.pos += 1;
            is_float = true;
            if let Some(b'+' | b'-') = self.peek() {
                self.pos += 1;
            }
            if self.digits() == 0 {
                return self.fail(ParseErrorKind::InvalidNumber);
            }
        }
        if self.pos - start > MAX_NUMBER_LEN {
            return Err(err(ParseErrorKind::NumberTooLong, start));
        }
        let Some(text) = self.src.get(start..self.pos) else {
            return Err(err(ParseErrorKind::InvalidNumber, start));
        };
        let out_of_range = err(ParseErrorKind::NumberOutOfRange, start);
        if is_float {
            let v: f64 = text.parse().map_err(|_| out_of_range)?;
            Number::from_f64(v).ok_or(out_of_range)
        } else {
            text.parse::<i64>().map(Number::from_i64).map_err(|_| out_of_range)
        }
    }

    /// 여는 따옴표에서 시작해 닫는 따옴표 다음에서 끝난다.
    fn string(&mut self) -> Result<String, ParseError> {
        self.pos += 1; // '"'
        let mut out = String::new();
        let mut run_start = self.pos;
        loop {
            match self.peek() {
                None => return self.fail(ParseErrorKind::UnexpectedEnd),
                Some(b'"') => {
                    self.push_run(&mut out, run_start)?;
                    self.pos += 1;
                    return Ok(out);
                }
                Some(b'\\') => {
                    self.push_run(&mut out, run_start)?;
                    self.pos += 1;
                    let ch = self.escape()?;
                    out.push(ch);
                    run_start = self.pos;
                }
                Some(0x00..=0x1F) => return self.fail(ParseErrorKind::ControlCharInString),
                // 0x80 이상(멀티바이트 UTF-8)은 그대로 지나간다. 멈추는 자리는 늘 ASCII 라
                // 잘라낸 구간은 언제나 올바른 UTF-8 경계다.
                Some(_) => self.pos += 1,
            }
        }
    }

    fn push_run(&self, out: &mut String, run_start: usize) -> Result<(), ParseError> {
        match self.src.get(run_start..self.pos) {
            Some(run) => {
                out.push_str(run);
                Ok(())
            }
            None => Err(err(ParseErrorKind::InvalidUtf8, run_start)),
        }
    }

    /// 역슬래시 다음 글자에서 시작한다.
    fn escape(&mut self) -> Result<char, ParseError> {
        let ch = match self.peek() {
            None => return self.fail(ParseErrorKind::UnexpectedEnd),
            Some(b'"') => '"',
            Some(b'\\') => '\\',
            Some(b'/') => '/',
            Some(b'b') => '\u{8}',
            Some(b'f') => '\u{c}',
            Some(b'n') => '\n',
            Some(b'r') => '\r',
            Some(b't') => '\t',
            Some(b'u') => {
                self.pos += 1;
                return self.unicode_escape();
            }
            Some(_) => return self.fail(ParseErrorKind::InvalidEscape),
        };
        self.pos += 1;
        Ok(ch)
    }

    /// `\u` 다음 4자리에서 시작한다. 서로게이트 쌍은 `😀` 처럼 두 개가 붙어야 한다.
    fn unicode_escape(&mut self) -> Result<char, ParseError> {
        let at = self.pos.saturating_sub(2);
        let first = self.hex4()?;
        let code = match first {
            0xD800..=0xDBFF => {
                match (self.peek(), self.bytes.get(self.pos + 1).copied()) {
                    (Some(b'\\'), Some(b'u')) => self.pos += 2,
                    (None, _) | (Some(b'\\'), None) => {
                        return self.fail(ParseErrorKind::UnexpectedEnd);
                    }
                    _ => return Err(err(ParseErrorKind::LoneSurrogate, at)),
                }
                let second = self.hex4()?;
                if !(0xDC00..=0xDFFF).contains(&second) {
                    return Err(err(ParseErrorKind::LoneSurrogate, at));
                }
                0x10000 + ((first - 0xD800) << 10) + (second - 0xDC00)
            }
            0xDC00..=0xDFFF => return Err(err(ParseErrorKind::LoneSurrogate, at)),
            other => other,
        };
        char::from_u32(code).ok_or(err(ParseErrorKind::LoneSurrogate, at))
    }

    fn hex4(&mut self) -> Result<u32, ParseError> {
        let mut v: u32 = 0;
        for _ in 0..4 {
            let digit = match self.peek() {
                None => return self.fail(ParseErrorKind::UnexpectedEnd),
                Some(b) => match (b as char).to_digit(16) {
                    Some(d) => d,
                    None => return self.fail(ParseErrorKind::InvalidUnicodeEscape),
                },
            };
            v = (v << 4) | digit;
            self.pos += 1;
        }
        Ok(v)
    }
}
