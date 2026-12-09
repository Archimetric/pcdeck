//! 응답 `message` 틀 (SPEC-R13 D-2) — 코어 응답·오류에 "지금 언어"로 푼 문구를 언어 중립 이름 `message` 로 싣는다.
//!
//! 문구는 글자가 아니라 **키 + 인자**([`Msg`])로 들고 다니다가 직렬화할 때 그 언어로 푼다. 화면 이전 동안(한 판)은 호환용 `message_ko`
//! (같은 문구의 한국어)를 함께 싣는다 — 빼는 것은 T-B4.
//!
//! | 쓰는 곳 | 어떻게 |
//! |---|---|
//! | 오류 | [`crate::error::CoreError::localized`] 로 만든다 → IF-09 오류 응답의 `message` 가 이 문구를 그 언어로 푼다(`ipc/response.rs`) |
//! | 성공 응답 | [`Msg::fields`] 가 `("message", …)`·`("message_ko", …)` 두 칸을 돌려준다 — 응답 객체에 그대로 넣는다(T-B4 가 `*_ko` 필드를 옮길 때) |
//!
//! 인자 값에 경로·시크릿·주소 원문을 넣지 않는다(F-00.8 — `Debug` 에도 나온다).

use super::lang::Lang;
use crate::json::Value;

/// 문구 키 + 자리 표시자 인자. 키는 문구 표(`i18n/table`)에 있어야 한다 — 없으면 키 글자가 그대로 보인다(개발 중 누락이 눈에 띈다).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Msg {
    pub key: &'static str,
    pub params: Vec<(&'static str, String)>,
    /// 값이 문구 키인 자리 표시자 — 풀 때 **같은 언어**로 그 키를 먼저 푼다(예: 사유 문구를 끼운 문장).
    pub keyed: Vec<(&'static str, &'static str)>,
}

impl Msg {
    pub fn new(key: &'static str) -> Msg {
        Msg { key, params: Vec::new(), keyed: Vec::new() }
    }

    /// 자리 표시자 `{name}` 의 값을 더한다.
    pub fn with(mut self, name: &'static str, value: impl Into<String>) -> Msg {
        self.params.push((name, value.into()));
        self
    }

    /// 자리 표시자 `{name}` 에 다른 문구(키)를 끼운다 — 그 문구는 이 문구와 같은 언어로 풀린다.
    pub fn with_key(mut self, name: &'static str, key: &'static str) -> Msg {
        self.keyed.push((name, key));
        self
    }

    /// 그 언어로 푼 문구.
    pub fn render(&self, lang: Lang) -> String {
        let keyed: Vec<(&str, String)> = self.keyed.iter().map(|(k, key)| (*k, super::table::text_or_key(key, lang))).collect();
        let params: Vec<(&str, &str)> =
            self.params.iter().map(|(k, v)| (*k, v.as_str())).chain(keyed.iter().map(|(k, v)| (*k, v.as_str()))).collect();
        super::table::format(self.key, lang, &params)
    }

    /// 지금 언어로 푼 문구.
    pub fn render_now(&self) -> String {
        self.render(super::lang::current())
    }

    /// 성공 응답에 넣을 두 칸 — `message`(그 언어)·`message_ko`(호환, 한국어).
    pub fn fields(&self, lang: Lang) -> [(&'static str, Value); 2] {
        [("message", Value::from(self.render(lang))), ("message_ko", Value::from(self.render(Lang::Ko)))]
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn renders_in_each_language_and_fills_placeholders() {
        let m = Msg::new("winset.ui.footer").with("n", "3").with("risk", "1").with("admin", "0");
        assert_eq!(m.render(Lang::Ko), "고른 항목 3 · 위험 1 · 관리자 필요 0");
        assert_eq!(m.render(Lang::En), "Picked 3 · High-risk 1 · Needs admin 0");
        let [(k1, v1), (k2, v2)] = m.fields(Lang::En);
        assert_eq!((k1, v1.as_str()), ("message", Some("Picked 3 · High-risk 1 · Needs admin 0")));
        assert_eq!((k2, v2.as_str()), ("message_ko", Some("고른 항목 3 · 위험 1 · 관리자 필요 0")));
        // 표에 없는 키는 키 글자 그대로(빈 칸이 아니라 누락이 보이게)
        assert_eq!(Msg::new("no.such.key").render(Lang::En), "no.such.key");
    }
}
