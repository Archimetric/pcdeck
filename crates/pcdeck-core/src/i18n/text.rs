//! 문구 한 줄과 자리 표시자 (IF-13) — 키 → `{ko, en}`.
//!
//! 자리 표시자는 `{name}`(`[a-z0-9_]`)만이다. 두 언어의 집합이 같아야 하고(`tools/check_text_keys.py` 와 시험이 같은 규칙으로 본다),
//! `{`·`}` 가 자리 표시자가 아닌 곳에 있으면 형식 위반이다.

use super::lang::Lang;
use std::collections::BTreeSet;

/// 표의 한 줄. 코드 상수로 빌드에 들어간다(외부 파일·다운로드 없음).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Text {
    pub key: &'static str,
    pub ko: &'static str,
    pub en: &'static str,
}

/// 표 한 줄을 만든다 — `check_text_keys.py` 가 소스에서 이 호출 모양(`t("키", "한국어", "English")`)을 읽는다.
pub const fn t(key: &'static str, ko: &'static str, en: &'static str) -> Text {
    Text { key, ko, en }
}

impl Text {
    pub fn get(&self, lang: Lang) -> &'static str {
        match lang {
            Lang::Ko => self.ko,
            Lang::En => self.en,
        }
    }

    /// 지금 언어(`i18n::current`)의 문구 — 응답의 언어 중립 칸(SPEC-R13 D-2).
    pub fn now(&self) -> &'static str {
        self.get(super::lang::current())
    }

    /// 지금 언어로 자리 표시자를 채운 문구.
    pub fn now_with(&self, params: &[(&str, &str)]) -> String {
        render(self.now(), params)
    }

    /// 한국어로 자리 표시자를 채운 문구(`*_ko` 호환 칸·한국어로 저장하는 곳).
    pub fn ko_with(&self, params: &[(&str, &str)]) -> String {
        render(self.ko, params)
    }
}

/// 문구 키 형식: `[a-z0-9_.]`, 1~80 (IF-13).
pub fn is_key(s: &str) -> bool {
    !s.is_empty() && s.len() <= 80 && s.bytes().all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'_' || b == b'.')
}

fn is_placeholder_name(s: &str) -> bool {
    !s.is_empty() && s.bytes().all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'_')
}

/// 문구의 자리 표시자 이름 집합. 짝이 안 맞는 `{`·`}`·빈 이름·`[a-z0-9_]` 밖 이름이 있으면 `None`.
pub fn placeholders(s: &str) -> Option<BTreeSet<&str>> {
    let mut out = BTreeSet::new();
    let mut rest = s;
    while let Some(i) = rest.find(['{', '}']) {
        if rest.as_bytes()[i] == b'}' {
            return None;
        }
        let after = &rest[i + 1..];
        let end = after.find('}')?;
        let name = &after[..end];
        if !is_placeholder_name(name) {
            return None;
        }
        out.insert(name);
        rest = &after[end + 1..];
    }
    Some(out)
}

/// 자리 표시자를 값으로 바꾼다. 값에 든 `{…}` 는 다시 풀지 않는다. 모르는 이름의 자리는 그대로 둔다.
pub fn render(template: &str, params: &[(&str, &str)]) -> String {
    let mut out = String::with_capacity(template.len());
    let mut rest = template;
    while let Some(i) = rest.find('{') {
        out.push_str(&rest[..i]);
        let after = &rest[i + 1..];
        let Some(end) = after.find('}') else {
            out.push_str(&rest[i..]);
            return out;
        };
        let name = &after[..end];
        match params.iter().find(|(k, _)| *k == name) {
            Some((_, v)) => out.push_str(v),
            None => {
                out.push('{');
                out.push_str(name);
                out.push('}');
            }
        }
        rest = &after[end + 1..];
    }
    out.push_str(rest);
    out
}
