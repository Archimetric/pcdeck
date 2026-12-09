//! 위치 보존 토큰 스캐너 — 원문을 다시 직렬화하지 않고, 값마다 **원문 바이트 위치**(span)를 단 가벼운 나무를 만든다.
//!
//! 이 스캐너는 문법 검사기가 아니다. 부르는 쪽([`super::doc`])이 먼저 [`crate::json::parse_with`](엄격 — 끝 쉼표·주석·
//! 중복 키·잘못된 숫자 거부)로 통과시킨 글만 넣는다. 그래도 모든 경로는 패닉 없이 [`ScanError`] 로 끝난다(인덱스는
//! `get` 으로만, 깊이 상한 있음).
//!
//! 위치는 BOM 을 뗀 **텍스트 기준 바이트 오프셋** `[시작, 끝)` 이다. 문자열은 따옴표까지 포함한 위치와 풀어 쓴 값을 함께
//! 들고, 숫자·`true`·`false`·`null` 은 위치만 든다(값은 비교에 쓰지 않는다 — 내용 비교는 [`crate::json::Value`] 로).

#![deny(clippy::unwrap_used, clippy::expect_used, clippy::panic, clippy::indexing_slicing)]

/// `[시작, 끝)` 바이트 위치.
pub type Span = (usize, usize);

/// 깊이 상한 — 검증 파서의 기본 상한(64)과 같다.
pub const MAX_DEPTH: usize = 64;

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Node {
    Object { span: Span, members: Vec<Member> },
    Array { span: Span, items: Vec<Node> },
    String { span: Span, value: String },
    /// 숫자·`true`·`false`·`null`
    Scalar { span: Span },
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Member {
    pub key: String,
    /// 키 문자열(따옴표 포함)의 위치
    pub key_span: Span,
    pub value: Node,
}

impl Member {
    /// 키 시작 ~ 값 끝.
    pub fn span(&self) -> Span {
        (self.key_span.0, self.value.span().1)
    }
}

impl Node {
    pub fn span(&self) -> Span {
        match self {
            Node::Object { span, .. } | Node::Array { span, .. } | Node::String { span, .. } | Node::Scalar { span } => *span,
        }
    }

    pub fn members(&self) -> Option<&[Member]> {
        match self {
            Node::Object { members, .. } => Some(members),
            _ => None,
        }
    }

    pub fn items(&self) -> Option<&[Node]> {
        match self {
            Node::Array { items, .. } => Some(items),
            _ => None,
        }
    }

    pub fn as_str(&self) -> Option<&str> {
        match self {
            Node::String { value, .. } => Some(value),
            _ => None,
        }
    }

    /// 객체의 키로 찾기(검증 파서가 중복 키를 거부했으므로 하나뿐).
    pub fn get(&self, key: &str) -> Option<&Node> {
        self.member(key).map(|m| &m.value)
    }

    pub fn member(&self, key: &str) -> Option<&Member> {
        self.members()?.iter().find(|m| m.key == key)
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ScanError {
    UnexpectedEnd,
    UnexpectedChar(usize),
    TooDeep,
    BadEscape(usize),
    TrailingData(usize),
}

/// 텍스트 전체를 값 하나로 읽는다(앞뒤 공백 허용).
pub fn scan(text: &str) -> Result<Node, ScanError> {
    let mut s = Scanner { b: text.as_bytes(), pos: 0 };
    s.ws();
    let v = s.value(0)?;
    s.ws();
    if s.pos != s.b.len() {
        return Err(ScanError::TrailingData(s.pos));
    }
    Ok(v)
}

struct Scanner<'a> {
    b: &'a [u8],
    pos: usize,
}

impl Scanner<'_> {
    fn peek(&self) -> Option<u8> {
        self.b.get(self.pos).copied()
    }

    fn ws(&mut self) {
        while matches!(self.peek(), Some(b' ' | b'\t' | b'\n' | b'\r')) {
            self.pos += 1;
        }
    }

    fn expect(&mut self, c: u8) -> Result<(), ScanError> {
        match self.peek() {
            Some(x) if x == c => {
                self.pos += 1;
                Ok(())
            }
            Some(_) => Err(ScanError::UnexpectedChar(self.pos)),
            None => Err(ScanError::UnexpectedEnd),
        }
    }

    fn value(&mut self, depth: usize) -> Result<Node, ScanError> {
        if depth > MAX_DEPTH {
            return Err(ScanError::TooDeep);
        }
        match self.peek() {
            None => Err(ScanError::UnexpectedEnd),
            Some(b'{') => self.object(depth),
            Some(b'[') => self.array(depth),
            Some(b'"') => {
                let (span, value) = self.string()?;
                Ok(Node::String { span, value })
            }
            Some(_) => self.scalar(),
        }
    }

    fn object(&mut self, depth: usize) -> Result<Node, ScanError> {
        let start = self.pos;
        self.expect(b'{')?;
        let mut members = Vec::new();
        self.ws();
        if self.peek() == Some(b'}') {
            self.pos += 1;
            return Ok(Node::Object { span: (start, self.pos), members });
        }
        loop {
            self.ws();
            if self.peek() != Some(b'"') {
                return Err(self.peek().map_or(ScanError::UnexpectedEnd, |_| ScanError::UnexpectedChar(self.pos)));
            }
            let (key_span, key) = self.string()?;
            self.ws();
            self.expect(b':')?;
            self.ws();
            let value = self.value(depth + 1)?;
            members.push(Member { key, key_span, value });
            self.ws();
            match self.peek() {
                Some(b',') => self.pos += 1,
                Some(b'}') => {
                    self.pos += 1;
                    return Ok(Node::Object { span: (start, self.pos), members });
                }
                Some(_) => return Err(ScanError::UnexpectedChar(self.pos)),
                None => return Err(ScanError::UnexpectedEnd),
            }
        }
    }

    fn array(&mut self, depth: usize) -> Result<Node, ScanError> {
        let start = self.pos;
        self.expect(b'[')?;
        let mut items = Vec::new();
        self.ws();
        if self.peek() == Some(b']') {
            self.pos += 1;
            return Ok(Node::Array { span: (start, self.pos), items });
        }
        loop {
            self.ws();
            items.push(self.value(depth + 1)?);
            self.ws();
            match self.peek() {
                Some(b',') => self.pos += 1,
                Some(b']') => {
                    self.pos += 1;
                    return Ok(Node::Array { span: (start, self.pos), items });
                }
                Some(_) => return Err(ScanError::UnexpectedChar(self.pos)),
                None => return Err(ScanError::UnexpectedEnd),
            }
        }
    }

    fn scalar(&mut self) -> Result<Node, ScanError> {
        let start = self.pos;
        while let Some(c) = self.peek() {
            if matches!(c, b',' | b'}' | b']' | b' ' | b'\t' | b'\n' | b'\r') {
                break;
            }
            self.pos += 1;
        }
        if self.pos == start {
            return Err(ScanError::UnexpectedChar(start));
        }
        Ok(Node::Scalar { span: (start, self.pos) })
    }

    fn hex4(&mut self) -> Result<u32, ScanError> {
        let mut v = 0u32;
        for _ in 0..4 {
            let c = self.peek().ok_or(ScanError::UnexpectedEnd)?;
            let d = (c as char).to_digit(16).ok_or(ScanError::BadEscape(self.pos))?;
            v = v * 16 + d;
            self.pos += 1;
        }
        Ok(v)
    }

    /// 따옴표로 싼 문자열. (따옴표 포함 위치, 풀어 쓴 값).
    fn string(&mut self) -> Result<(Span, String), ScanError> {
        let start = self.pos;
        self.expect(b'"')?;
        let mut out: Vec<u8> = Vec::new();
        loop {
            let c = self.peek().ok_or(ScanError::UnexpectedEnd)?;
            match c {
                b'"' => {
                    self.pos += 1;
                    let value = String::from_utf8(out).map_err(|_| ScanError::BadEscape(start))?;
                    return Ok(((start, self.pos), value));
                }
                b'\\' => {
                    let at = self.pos;
                    self.pos += 1;
                    let e = self.peek().ok_or(ScanError::UnexpectedEnd)?;
                    self.pos += 1;
                    let ch = match e {
                        b'"' => '"',
                        b'\\' => '\\',
                        b'/' => '/',
                        b'b' => '\u{8}',
                        b'f' => '\u{c}',
                        b'n' => '\n',
                        b'r' => '\r',
                        b't' => '\t',
                        b'u' => {
                            let hi = self.hex4()?;
                            let cp = if (0xD800..0xDC00).contains(&hi) {
                                if self.peek() != Some(b'\\') {
                                    return Err(ScanError::BadEscape(at));
                                }
                                self.pos += 1;
                                if self.peek() != Some(b'u') {
                                    return Err(ScanError::BadEscape(at));
                                }
                                self.pos += 1;
                                let lo = self.hex4()?;
                                if !(0xDC00..0xE000).contains(&lo) {
                                    return Err(ScanError::BadEscape(at));
                                }
                                0x10000 + ((hi - 0xD800) << 10) + (lo - 0xDC00)
                            } else {
                                hi
                            };
                            char::from_u32(cp).ok_or(ScanError::BadEscape(at))?
                        }
                        _ => return Err(ScanError::BadEscape(at)),
                    };
                    let mut buf = [0u8; 4];
                    out.extend_from_slice(ch.encode_utf8(&mut buf).as_bytes());
                }
                _ => {
                    out.push(c);
                    self.pos += 1;
                }
            }
        }
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::indexing_slicing)]
mod tests {
    use super::*;

    #[test]
    fn spans_point_into_original_text() {
        let t = " {\"a\" : [1, \"x\\u00e9\\ud83d\\ude00\"], \"b\":{}}\n";
        let root = scan(t).unwrap();
        let (s, e) = root.span();
        assert_eq!(&t[s..e], "{\"a\" : [1, \"x\\u00e9\\ud83d\\ude00\"], \"b\":{}}");
        let a = root.member("a").unwrap();
        assert_eq!(&t[a.key_span.0..a.key_span.1], "\"a\"");
        let items = a.value.items().unwrap();
        assert_eq!(items[1].as_str(), Some("x\u{e9}\u{1F600}"));
        let (s, e) = items[0].span();
        assert_eq!(&t[s..e], "1");
        assert!(root.get("b").unwrap().members().unwrap().is_empty());
    }

    #[test]
    fn errors_do_not_panic() {
        for t in ["", "{", "{\"a\"", "{\"a\":", "[1,", "\"\\q\"", "{} x", "\"\\ud800x\""] {
            assert!(scan(t).is_err(), "{t:?}");
        }
        let deep = "[".repeat(MAX_DEPTH + 2) + &"]".repeat(MAX_DEPTH + 2);
        assert_eq!(scan(&deep), Err(ScanError::TooDeep));
    }
}
