//! Windows 표시 언어 읽기 (F-36.1 `auto`) — OS 에서 읽는 자리는 이 파일 하나.
//!
//! 쓰는 함수: `GetUserDefaultUILanguage`(kernel32, winnls.h) — 현재 사용자의 UI 언어 식별자(LANGID, 16비트)를 돌려준다.
//! 사용자가 정하지 않았으면 시스템 기본 UI 언어. 읽기 전용이고 OS 설정을 바꾸지 않는다.

/// 현재 사용자의 Windows 표시 언어 식별자(LANGID). 시험은 이 함수를 부르지 않고 [`super::lang`] 의 순수 함수에 값을 넣는다.
pub fn os_ui_language_id() -> u16 {
    // SAFETY: 인자가 없고 값만 돌려주는 조회 함수다(포인터·핸들 없음).
    unsafe { windows::Win32::Globalization::GetUserDefaultUILanguage() }
}
