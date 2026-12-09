//! 우리가 끼워 넣는 조각의 글자 만들기 — 원문의 서식(줄바꿈·들여쓰기 단위·`:` 뒤 공백·한 줄 여부·`\u` 이스케이프)을
//! 감지해 같은 모양으로 쓴다. 원문의 나머지는 손대지 않으므로 이 모듈은 **우리 조각의 생김새**만 정한다.

use super::scan::Node;

/// 끼워 넣을 값(우리 조각 전용 — 키 순서를 지키려고 목록으로 든다).
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Frag {
    Obj(Vec<(String, Frag)>),
    Arr(Vec<Frag>),
    Str(String),
    Int(i64),
    Bool(bool),
}

/// 원문에서 감지한 서식.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Style {
    /// `"\r\n"` 또는 `"\n"`
    pub nl: &'static str,
    /// 들여쓰기 한 단계(공백 n 개 또는 탭)
    pub unit: String,
    /// 여러 줄 서식의 키 뒤 구분(보통 `": "`)
    pub colon: String,
    /// 한 줄 서식의 키 뒤 구분(보통 `":"`)
    pub colon_compact: String,
    /// 한 줄 서식의 쉼표 뒤(보통 `""`)
    pub comma_compact: String,
    /// 루트가 비어 있지 않은 한 줄짜리면 `true`
    pub compact: bool,
    /// 원문이 ASCII 만 쓰고 `\u` 이스케이프가 있으면 `true` — 우리 문자열의 비 ASCII 도 `\u` 로
    pub ascii: bool,
}

impl Style {
    pub fn detect(text: &str, root: &Node) -> Style {
        let nl = if text.contains("\r\n") { "\r\n" } else { "\n" };
        let members = root.members().unwrap_or(&[]);
        let (rs, re) = root.span();
        let root_text = text.get(rs..re).unwrap_or("");
        let compact = !members.is_empty() && !root_text.contains('\n');
        let mut unit = "  ".to_owned();
        if let Some(first) = members.first() {
            let lead = text.get(rs + 1..first.key_span.0).unwrap_or("");
            if let Some(i) = lead.rfind('\n') {
                let ind = lead.get(i + 1..).unwrap_or("");
                if !ind.is_empty() && ind.chars().all(|c| c == ' ' || c == '\t') {
                    unit = if ind.starts_with('\t') { "\t".to_owned() } else { ind.to_owned() };
                }
            }
        }
        let colon_found = members.first().and_then(|m| text.get(m.key_span.1..m.value.span().0)).map(str::to_owned);
        let colon_ok = |s: &String| s.contains(':') && s.chars().all(|c| c == ':' || c == ' ' || c == '\t');
        let (colon, colon_compact) = match colon_found.filter(colon_ok) {
            Some(c) if compact => (": ".to_owned(), c),
            Some(c) if !c.contains('\n') => (c, ":".to_owned()),
            _ => (": ".to_owned(), ":".to_owned()),
        };
        let comma_compact = match (members.first(), members.get(1)) {
            (Some(a), Some(b)) if compact => text
                .get(a.value.span().1..b.key_span.0)
                .and_then(|s| s.find(',').and_then(|i| s.get(i + 1..)))
                .filter(|s| s.chars().all(|c| c == ' ' || c == '\t'))
                .unwrap_or("")
                .to_owned(),
            _ => String::new(),
        };
        let ascii = text.is_ascii() && text.contains("\\u");
        Style { nl, unit, colon, colon_compact, comma_compact, compact, ascii }
    }

    fn quote(&self, s: &str, out: &mut String) {
        out.push('"');
        for ch in s.chars() {
            match ch {
                '"' => out.push_str("\\\""),
                '\\' => out.push_str("\\\\"),
                '\n' => out.push_str("\\n"),
                '\r' => out.push_str("\\r"),
                '\t' => out.push_str("\\t"),
                c if (c as u32) < 0x20 => out.push_str(&format!("\\u{:04x}", c as u32)),
                c if self.ascii && !c.is_ascii() => {
                    let mut buf = [0u16; 2];
                    for u in c.encode_utf16(&mut buf) {
                        out.push_str(&format!("\\u{:04x}", u));
                    }
                }
                c => out.push(c),
            }
        }
        out.push('"');
    }

    /// 여러 줄 서식. `indent` = 이 값이 놓이는 줄의 들여쓰기.
    pub fn pretty(&self, f: &Frag, indent: &str, out: &mut String) {
        match f {
            Frag::Str(s) => self.quote(s, out),
            Frag::Int(n) => out.push_str(&n.to_string()),
            Frag::Bool(b) => out.push_str(if *b { "true" } else { "false" }),
            Frag::Arr(items) if items.is_empty() => out.push_str("[]"),
            Frag::Obj(members) if members.is_empty() => out.push_str("{}"),
            Frag::Arr(items) => {
                let inner = format!("{indent}{}", self.unit);
                out.push('[');
                for (i, it) in items.iter().enumerate() {
                    if i > 0 {
                        out.push(',');
                    }
                    out.push_str(self.nl);
                    out.push_str(&inner);
                    self.pretty(it, &inner, out);
                }
                out.push_str(self.nl);
                out.push_str(indent);
                out.push(']');
            }
            Frag::Obj(members) => {
                let inner = format!("{indent}{}", self.unit);
                out.push('{');
                for (i, (k, v)) in members.iter().enumerate() {
                    if i > 0 {
                        out.push(',');
                    }
                    out.push_str(self.nl);
                    out.push_str(&inner);
                    self.member_pretty(k, v, &inner, out);
                }
                out.push_str(self.nl);
                out.push_str(indent);
                out.push('}');
            }
        }
    }

    pub fn member_pretty(&self, k: &str, v: &Frag, indent: &str, out: &mut String) {
        self.quote(k, out);
        out.push_str(&self.colon);
        self.pretty(v, indent, out);
    }

    /// 한 줄 서식.
    pub fn compact(&self, f: &Frag, colon: &str, comma: &str, out: &mut String) {
        match f {
            Frag::Str(s) => self.quote(s, out),
            Frag::Int(n) => out.push_str(&n.to_string()),
            Frag::Bool(b) => out.push_str(if *b { "true" } else { "false" }),
            Frag::Arr(items) => {
                out.push('[');
                for (i, it) in items.iter().enumerate() {
                    if i > 0 {
                        out.push(',');
                        out.push_str(comma);
                    }
                    self.compact(it, colon, comma, out);
                }
                out.push(']');
            }
            Frag::Obj(members) => {
                out.push('{');
                for (i, (k, v)) in members.iter().enumerate() {
                    if i > 0 {
                        out.push(',');
                        out.push_str(comma);
                    }
                    self.member_compact(k, v, colon, comma, out);
                }
                out.push('}');
            }
        }
    }

    pub fn member_compact(&self, k: &str, v: &Frag, colon: &str, comma: &str, out: &mut String) {
        self.quote(k, out);
        out.push_str(colon);
        self.compact(v, colon, comma, out);
    }
}

impl Frag {
    /// 시험·진단용 한 줄 글(서식 감지 없이).
    pub fn compact_text(&self) -> String {
        let st = Style {
            nl: "\n",
            unit: "  ".into(),
            colon: ": ".into(),
            colon_compact: ":".into(),
            comma_compact: String::new(),
            compact: true,
            ascii: false,
        };
        let mut s = String::new();
        st.compact(self, ":", "", &mut s);
        s
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use super::*;
    use crate::claude::hookcfg::scan::scan;

    #[test]
    fn detects_common_styles() {
        let t = "{\r\n    \"a\": 1,\r\n    \"b\": 2\r\n}\r\n";
        let s = Style::detect(t, &scan(t).unwrap());
        assert_eq!((s.nl, s.unit.as_str(), s.colon.as_str(), s.compact), ("\r\n", "    ", ": ", false));
        let t = "{\n\t\"a\": 1\n}";
        assert_eq!(Style::detect(t, &scan(t).unwrap()).unit, "\t");
        let t = "{\"a\":1, \"b\":2}";
        let s = Style::detect(t, &scan(t).unwrap());
        assert!(s.compact);
        assert_eq!((s.colon_compact.as_str(), s.comma_compact.as_str()), (":", " "));
        let t = "{}\n";
        assert!(!Style::detect(t, &scan(t).unwrap()).compact, "빈 루트는 여러 줄로");
    }

    #[test]
    fn ascii_mode_escapes_non_ascii() {
        let t = "{\"a\": \"\\u00e9\"}";
        let s = Style::detect(t, &scan(t).unwrap());
        let mut out = String::new();
        s.compact(&Frag::Str("C:\\사용자\\x".into()), ":", "", &mut out);
        assert_eq!(out, "\"C:\\\\\\uc0ac\\uc6a9\\uc790\\\\x\"");
    }
}
