//! 설치기 언어 (SPEC-R13 D-5 · R-035) — 지금 언어 하나(프로세스 전역)와 Windows 표시 언어 읽기.
//!
//! 설치 시점에는 pcdeck 설정이 없으므로(설치기는 데이터 폴더를 읽지 않는다) **언어 = `GetUserDefaultUILanguage` 만** 본다.
//! 규칙은 코어 `crates/pcdeck-core/src/i18n/lang.rs` 와 같다 — 주 언어(LANGID 의 아래 10비트)가 한국어(0x12)면 한국어, 그 밖(읽지 못한 0
//! 포함)은 영어. 설치기는 코어에 기대지 않으므로(`ui.rs` 머리말·D-5) 코드는 여기 따로 둔다 — 같은 값인지는 시험이 코어의 값과 대조하지 못하니
//! (크레이트 의존 없음) 두 파일의 상수 주석이 같은 출처(winnt.h `LANG_KOREAN`)를 가리킨다.
//!
//! `[문서 대조]` `GetUserDefaultUILanguage`(learn.microsoft.com nf-winnls-getuserdefaultuilanguage): 인자 없음, 현재 사용자의 UI 언어
//! 식별자(LANGID)를 돌려준다. kernel32 가져오기라 설치기 가져오기 DLL 허용 목록(`tools/build_release.py` `SETUP_IMPORTS`)이 그대로다.

use std::sync::atomic::{AtomicU8, Ordering};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Lang {
    Ko,
    En,
}

impl Lang {
    pub fn code(self) -> &'static str {
        match self {
            Lang::Ko => "ko",
            Lang::En => "en",
        }
    }

    /// 시험 기능의 `/test-lang ko|en` 값.
    #[cfg(feature = "test-root")]
    pub fn parse(s: &str) -> Option<Lang> {
        match s {
            "ko" => Some(Lang::Ko),
            "en" => Some(Lang::En),
            _ => None,
        }
    }
}

/// winnt.h `LANG_KOREAN` = 0x12 — 언어 식별자(LANGID)의 아래 10비트가 주 언어(`PRIMARYLANGID` = `id & 0x3ff`)다.
const PRIMARY_LANGUAGE_KOREAN: u16 = 0x12;
const PRIMARY_LANGUAGE_MASK: u16 = 0x3ff;

/// Windows 언어 식별자 → 언어. 한국어(`ko-KR` 0x0412 · 중립 0x0012)면 한국어, 그 밖은 영어.
pub fn from_langid(langid: u16) -> Lang {
    if langid & PRIMARY_LANGUAGE_MASK == PRIMARY_LANGUAGE_KOREAN { Lang::Ko } else { Lang::En }
}

/// 현재 사용자의 Windows 표시 언어 식별자. 읽기 전용 — OS 설정을 바꾸지 않는다.
pub fn os_langid() -> u16 {
    // SAFETY: 인자가 없고 값만 돌려주는 조회 함수다(포인터·핸들 없음).
    unsafe { windows::Win32::Globalization::GetUserDefaultUILanguage() }
}

/// 지금 Windows 표시 언어로 고른 언어.
pub fn detect() -> Lang {
    from_langid(os_langid())
}

static CURRENT: AtomicU8 = AtomicU8::new(0);

/// 지금 쓰는 언어(시작 값 = 한국어 — `main` 이 화면을 그리기 전에 [`set_current`] 로 정한다).
pub fn current() -> Lang {
    if CURRENT.load(Ordering::Acquire) == 1 { Lang::En } else { Lang::Ko }
}

pub fn set_current(l: Lang) {
    CURRENT.store(u8::from(l == Lang::En), Ordering::Release);
}

/// 시험이 프로세스 전역 언어(위 `CURRENT`)를 바꿀 때 서로 밟지 않게 하는 자물쇠 — 언어를 바꾸는 시험은 시작할 때 잡는다.
#[cfg(test)]
pub(crate) static TEST_LOCK: std::sync::Mutex<()> = std::sync::Mutex::new(());

#[cfg(test)]
pub(crate) fn test_lock() -> std::sync::MutexGuard<'static, ()> {
    TEST_LOCK.lock().unwrap_or_else(|e| e.into_inner())
}

#[cfg(test)]
mod tests {
    use super::*;

    /// 한국어 = 주 언어 0x12(ko-KR 0x0412·중립 0x0012), 영어·그 밖·읽지 못함(0)은 영어.
    #[test]
    fn primary_language_decides() {
        assert_eq!(from_langid(0x0412), Lang::Ko);
        assert_eq!(from_langid(0x0012), Lang::Ko);
        assert_eq!(from_langid(0x0409), Lang::En, "en-US");
        assert_eq!(from_langid(0x0809), Lang::En, "en-GB");
        assert_eq!(from_langid(0x0411), Lang::En, "ja-JP");
        assert_eq!(from_langid(0x0804), Lang::En, "zh-CN");
        assert_eq!(from_langid(0), Lang::En, "읽지 못함");
        assert_eq!(from_langid(0x0013), Lang::En, "0x13 = 네덜란드어(주 언어가 다름)");
    }

    /// 실제 OS 읽기 — 값은 이 PC 에 따라 다르므로 부르기만 한다. 두 번 읽어도 같은 값.
    #[test]
    fn reading_os_is_stable() {
        assert_eq!(detect(), detect());
    }
}
