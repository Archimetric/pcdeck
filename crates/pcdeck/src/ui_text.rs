//! 네이티브 화면의 문구 도우미 (SPEC-R13 D-4) — 막대·덱·카드·알림 말풍선·트레이가 **그릴 때마다** 부른다.
//!
//! 문구는 코어 문구 표(`pcdeck_core::i18n`, 키 → 한국어·영어) 하나에서 나온다. 언어는 프로세스의 "지금 언어"(`i18n::current()`)이고,
//! 바꾸는 쪽은 설정 `ui_language` 소비 모듈(`dashboard::winset_job::refresh_language`)뿐이다. 그래서 이 도우미가 돌려준 글자를 상태에
//! 붙잡아 두지 않는다 — 언어가 바뀌면 주 창이 네이티브 창 전부에 다시 그리기를 보내고(`app::language`), 다음 그리기가 새 언어로 다시 찾는다.
//! 트레이 메뉴는 열 때마다 만든다. 이미 떠 있는 트레이 말풍선만 예외(다음부터 바뀜 — D-4).
//!
//! 시험은 프로세스 전역 언어를 바꾸지 않는다 — [`with_lang`] 이 **그 시험 스레드에서만** 언어를 덮어쓴다(병렬 시험끼리 전역을 두고 다투지 않게).

use pcdeck_core::i18n::{self, Lang};

#[cfg(test)]
thread_local! {
    /// 시험 스레드의 언어 덮어쓰기(`None` = 프로세스의 지금 언어).
    static TEST_LANG: std::cell::Cell<Option<Lang>> = const { std::cell::Cell::new(None) };
}

/// 지금 언어의 문구. 표에 없으면 키 그대로(빈 칸 대신 누락이 보인다). 찾아보기는 표 색인 한 번이라 그릴 때마다 불러도 된다.
pub fn text(key: &'static str) -> &'static str {
    text_in(key, lang())
}

/// 그 언어의 문구(시험·언어를 명시하는 곳).
pub fn text_in(key: &'static str, lang: Lang) -> &'static str {
    i18n::text(key, lang).unwrap_or(key)
}

/// 자리 표시자(`{name}`)를 채운 지금 언어의 문구.
pub fn format(key: &str, params: &[(&str, &str)]) -> String {
    i18n::format(key, lang(), params)
}

/// 지금 언어.
pub fn lang() -> Lang {
    #[cfg(test)]
    if let Some(l) = TEST_LANG.with(std::cell::Cell::get) {
        return l;
    }
    i18n::current()
}

/// 시험 전용: 이 스레드에서 `f` 가 도는 동안만 언어를 `lang` 으로 본다(끝나면 — 패닉이어도 — 원래대로).
#[cfg(test)]
pub fn with_lang<R>(lang: Lang, f: impl FnOnce() -> R) -> R {
    struct Restore(Option<Lang>);
    impl Drop for Restore {
        fn drop(&mut self) {
            TEST_LANG.with(|c| c.set(self.0));
        }
    }
    let _restore = Restore(TEST_LANG.with(|c| c.replace(Some(lang))));
    f()
}

#[cfg(test)]
mod tests {
    use super::*;

    // 지금 언어(프로세스 전역)는 바꾸지 않는다 — 언어를 명시한 찾기와 이 스레드 덮어쓰기만 본다
    #[test]
    fn looks_up_both_languages_and_falls_back_to_the_key() {
        assert_eq!(text_in("winset.ui.tab", Lang::Ko), "Windows 설정");
        assert_eq!(text_in("winset.ui.tab", Lang::En), "Windows settings");
        assert_eq!(text_in("no.such.key", Lang::En), "no.such.key");
        assert_eq!(text("no.such.key"), "no.such.key");
        assert_eq!(format("no.such.key", &[]), "no.such.key");
    }

    #[test]
    fn with_lang_overrides_only_this_thread_and_restores() {
        let before = lang();
        with_lang(Lang::En, || {
            assert_eq!(lang(), Lang::En);
            assert_eq!(text("winset.ui.tab"), "Windows settings");
            // 다른 스레드는 덮어쓰기를 보지 않는다
            let other = std::thread::spawn(lang).join().expect("스레드");
            assert_eq!(other, before);
        });
        assert_eq!(lang(), before);
        // 패닉이어도 되돌린다
        let r = std::panic::catch_unwind(|| with_lang(Lang::En, || panic!("시험용")));
        assert!(r.is_err());
        assert_eq!(lang(), before);
    }
}
