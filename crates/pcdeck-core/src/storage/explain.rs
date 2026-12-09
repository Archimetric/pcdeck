//! 정리 항목 설명의 저장 모양 (R13 T-B4a, SPEC-R13 D-2) — `cleanup_items.explanation_ko` 칸에 **문구 키**로 적고, 응답을 만들 때 그 언어로 푼다.
//!
//! 스캔은 항목마다 설명 조각 몇 개(규칙 설명 + "최근 N일 안에 바뀜" 같은 덧붙임)를 붙인다. 예전에는 한국어 문장을 이어 붙여 저장했고 화면은
//! 그 문장을 정규식으로 다시 읽었다(저장값 나이·휴지통 항목 수). 이제는 조각을 키와 숫자 인자로 저장한다:
//!
//! ```text
//! i18n:storage.rule.user_temp.explanation;storage.explain.too_new:days=3
//! ```
//!
//! - 머리 `i18n:` 다음 조각을 `;` 로 나눈다. 조각 = 키(`[a-z0-9_.]`) [`:` 이름`=`값(`,` 로 여럿)]. 값은 숫자만 쓴다(경로·이름 없음 — F-00.8).
//! - 머리가 없는 값(R13 전에 저장된 행)은 옛 한국어 문장 그대로 보인다(옛 행을 고치지 않는다 — SPEC-R13 §8 "DB 옛 행의 한국어 문구 고치기" 안 함).
//! - 표에 없는 키는 키 글자 그대로 보인다(누락이 눈에 띄게).

use crate::i18n::{Lang, Text, format};

/// 저장 모양의 머리.
pub const PREFIX: &str = "i18n:";

/// 설명 조각 하나(키 + 숫자 인자).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Part {
    pub key: String,
    pub params: Vec<(String, String)>,
}

/// 저장 전의 설명(조각 목록).
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Explain {
    parts: Vec<Part>,
}

impl Explain {
    /// 조각 하나로 시작한다.
    pub fn of(text: Text) -> Explain {
        let mut e = Explain::default();
        e.push(text);
        e
    }

    /// 인자 없는 조각을 덧붙인다.
    pub fn push(&mut self, text: Text) {
        self.parts.push(Part { key: text.key.to_owned(), params: Vec::new() });
    }

    /// 숫자 인자가 있는 조각을 덧붙인다.
    pub fn push_with(&mut self, text: Text, params: &[(&str, i64)]) {
        self.parts.push(Part {
            key: text.key.to_owned(),
            params: params.iter().map(|(k, v)| ((*k).to_owned(), v.to_string())).collect(),
        });
    }

    /// DB 에 적을 글자.
    pub fn encode(&self) -> String {
        let parts: Vec<String> = self
            .parts
            .iter()
            .map(|p| {
                if p.params.is_empty() {
                    p.key.clone()
                } else {
                    let ps: Vec<String> = p.params.iter().map(|(k, v)| format!("{k}={v}")).collect();
                    format!("{}:{}", p.key, ps.join(","))
                }
            })
            .collect();
        format!("{PREFIX}{}", parts.join(";"))
    }
}

/// 저장된 글자 → 조각 목록. 머리가 없거나 모양이 틀리면 `None`(옛 행 — 글자 그대로 보인다).
pub fn decode(stored: &str) -> Option<Vec<Part>> {
    let body = stored.strip_prefix(PREFIX)?;
    let mut out = Vec::new();
    for raw in body.split(';').filter(|s| !s.is_empty()) {
        let (key, rest) = raw.split_once(':').map_or((raw, None), |(k, r)| (k, Some(r)));
        if !crate::i18n::is_key(key) {
            return None;
        }
        let mut params = Vec::new();
        for kv in rest.into_iter().flat_map(|r| r.split(',')) {
            let (k, v) = kv.split_once('=')?;
            if k.is_empty() || v.is_empty() || !v.bytes().all(|b| b.is_ascii_digit() || b == b'-') {
                return None;
            }
            params.push((k.to_owned(), v.to_owned()));
        }
        out.push(Part { key: key.to_owned(), params });
    }
    Some(out)
}

/// 저장된 설명을 그 언어로 — 조각을 한 칸 띄어 잇는다. 옛 행은 글자 그대로.
pub fn render(stored: &str, lang: Lang) -> String {
    match decode(stored) {
        Some(parts) => parts
            .iter()
            .map(|p| {
                let params: Vec<(&str, &str)> = p.params.iter().map(|(k, v)| (k.as_str(), v.as_str())).collect();
                format(&p.key, lang, &params)
            })
            .collect::<Vec<_>>()
            .join(" "),
        None => stored.to_owned(),
    }
}

/// 그 키의 조각이 있는가(옛 행은 `false`).
pub fn has(stored: &str, text: Text) -> bool {
    decode(stored).is_some_and(|ps| ps.iter().any(|p| p.key == text.key))
}

/// 그 키의 조각의 숫자 인자.
pub fn param(stored: &str, text: Text, name: &str) -> Option<i64> {
    decode(stored)?.into_iter().find(|p| p.key == text.key)?.params.into_iter().find(|(k, _)| k == name)?.1.parse().ok()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::i18n::table::resp_storage as t;

    #[test]
    fn round_trip_renders_each_language_and_keeps_numbers() {
        let mut e = Explain::of(t::RX_TEMP);
        e.push_with(t::EX_TOO_NEW, &[("days", 3)]);
        let s = e.encode();
        assert_eq!(s, "i18n:storage.rule.user_temp.explanation;storage.explain.too_new:days=3");
        assert_eq!(render(&s, Lang::Ko), format!("{} 최근 3일 안에 바뀐 내용이 있어 이번에는 정리하지 않습니다.", t::RX_TEMP.ko));
        assert!(render(&s, Lang::En).ends_with("Something in it changed in the last 3 days, so it is not cleaned up this time."));
        assert_eq!(param(&s, t::EX_TOO_NEW, "days"), Some(3));
        assert!(has(&s, t::RX_TEMP) && !has(&s, t::EX_GIT));
    }

    #[test]
    fn old_rows_and_bad_shapes_show_as_is() {
        let old = "프로그램이 잠깐 쓰고 남긴 파일입니다.";
        assert_eq!(render(old, Lang::En), old);
        assert_eq!(decode(old), None);
        assert_eq!(decode("i18n:Bad Key"), None);
        assert_eq!(decode("i18n:storage.explain.too_new:days=C:\\x"), None, "숫자 밖 인자 거부(경로가 섞이지 않게)");
        assert_eq!(param(old, t::EX_TOO_NEW, "days"), None);
    }
}
