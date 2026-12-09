//! 화면 언어 (F-36.1) — 설정 값 `ui_language`(`auto`/`ko`/`en`)와 실제로 쓰는 언어(`ko`/`en`).
//!
//! `auto` 는 Windows 표시 언어(사용자 UI 언어)가 한국어면 `ko`, 아니면 `en` 이다. 판정은 **언어 번호를 입력으로 받는 순수 함수**
//! ([`lang_from_langid`]·[`resolve`])라서 시험이 실제 OS 언어를 바꾸지 않고 값을 넣어 본다. OS 에서 읽는 자리는 [`super::os`] 하나.
//!
//! 지금 쓰는 언어는 프로세스 전체에서 하나다([`current`]) — IF-09 오류 응답의 `message` 가 이것을 쓴다. 바꾸는 쪽은 소비 모듈
//! (문구 표, [`super::setting::refresh_current`])뿐이다.

use std::sync::atomic::{AtomicU8, Ordering};

/// 실제로 쓰는 언어 둘.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Lang {
    Ko,
    En,
}

impl Lang {
    pub const ALL: [Lang; 2] = [Lang::Ko, Lang::En];

    pub fn as_str(self) -> &'static str {
        match self {
            Lang::Ko => "ko",
            Lang::En => "en",
        }
    }

    pub fn parse(s: &str) -> Option<Lang> {
        Lang::ALL.into_iter().find(|l| l.as_str() == s)
    }
}

/// 설정 `ui_language` 의 값(03 §4.6) — `auto` 는 실행 때 [`resolve`] 가 `ko`/`en` 으로 푼다.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum UiLanguage {
    Auto,
    Ko,
    En,
}

impl UiLanguage {
    pub const ALL: [UiLanguage; 3] = [UiLanguage::Auto, UiLanguage::Ko, UiLanguage::En];

    pub fn as_str(self) -> &'static str {
        match self {
            UiLanguage::Auto => "auto",
            UiLanguage::Ko => "ko",
            UiLanguage::En => "en",
        }
    }

    pub fn parse(s: &str) -> Option<UiLanguage> {
        UiLanguage::ALL.into_iter().find(|l| l.as_str() == s)
    }
}

/// 한국어의 주 언어 번호 — winnt.h `LANG_KOREAN` = 0x12. 언어 식별자(LANGID)의 아래 10비트가 주 언어(`PRIMARYLANGID` = `id & 0x3ff`)다.
const PRIMARY_LANGUAGE_KOREAN: u16 = 0x12;
const PRIMARY_LANGUAGE_MASK: u16 = 0x3ff;

/// Windows 언어 식별자(LANGID) → 언어. 한국어(`ko-KR` 0x0412 · 중립 0x0012)면 `ko`, 그 밖(읽지 못한 0 포함)은 `en`.
pub fn lang_from_langid(langid: u16) -> Lang {
    if langid & PRIMARY_LANGUAGE_MASK == PRIMARY_LANGUAGE_KOREAN { Lang::Ko } else { Lang::En }
}

/// 설정 값과 OS 표시 언어 번호로 실제 언어를 고른다 — `auto` 만 OS 값을 본다.
pub fn resolve(setting: UiLanguage, os_langid: u16) -> Lang {
    match setting {
        UiLanguage::Ko => Lang::Ko,
        UiLanguage::En => Lang::En,
        UiLanguage::Auto => lang_from_langid(os_langid),
    }
}

static CURRENT: AtomicU8 = AtomicU8::new(0);

/// 지금 쓰는 언어(시작 값 = 한국어 — 기존 화면과 같다).
pub fn current() -> Lang {
    if CURRENT.load(Ordering::Acquire) == 1 { Lang::En } else { Lang::Ko }
}

/// 지금 쓰는 언어를 바꾼다(소비 모듈만 부른다).
pub fn set_current(lang: Lang) {
    CURRENT.store(u8::from(lang == Lang::En), Ordering::Release);
}
