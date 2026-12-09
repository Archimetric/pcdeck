//! 전역 단축키 (F-01.8 끊김 표시, F-01.11 막대 숨기기/보이기) — `RegisterHotKey`.
//!
//! 다른 프로그램이 같은 조합을 이미 쓰면 등록이 실패한다(`ERROR_HOTKEY_ALREADY_REGISTERED` = 1409).
//! 그때는 다음 후보로 넘어가고, 실패마다 events.log 에 남기며, 끝내 하나도 못 쓰면 `capability_probe`
//! (`result=error`, `code`=마지막 오류 번호)를 남긴다. 쓰게 된 조합은 트레이 메뉴 글자에 보인다.
//! `MOD_NOREPEAT`: 누르고 있는 동안 반복 입력이 끊김 표시를 여러 번 남기지 않게 한다.

use windows::Win32::Foundation::HWND;
use windows::Win32::UI::Input::KeyboardAndMouse::{
    HOT_KEY_MODIFIERS, MOD_ALT, MOD_CONTROL, MOD_NOREPEAT, MOD_SHIFT, RegisterHotKey, UnregisterHotKey,
};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum HotkeyId {
    Glitch = 1,
    ToggleBar = 2,
}

impl HotkeyId {
    pub fn from_wparam(w: usize) -> Option<HotkeyId> {
        match w {
            1 => Some(HotkeyId::Glitch),
            2 => Some(HotkeyId::ToggleBar),
            _ => None,
        }
    }

    /// `capability_probe.capability` 이름.
    pub fn capability(self) -> &'static str {
        match self {
            HotkeyId::Glitch => "hotkey_glitch_marker",
            HotkeyId::ToggleBar => "hotkey_bar_toggle",
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Combo {
    pub vk: u32,
    pub label: &'static str,
}

const VK_B: u32 = 0x42;
const VK_G: u32 = 0x47;
const VK_F9: u32 = 0x78;
const VK_F10: u32 = 0x79;
const VK_F11: u32 = 0x7A;
const VK_F12: u32 = 0x7B;

/// 모든 후보는 Ctrl+Alt+Shift + 키 (흔한 앱 단축키와 겹치지 않게 세 수식키를 함께 쓴다).
pub const GLITCH_CANDIDATES: &[Combo] = &[
    Combo { vk: VK_G, label: "Ctrl+Alt+Shift+G" },
    Combo { vk: VK_F9, label: "Ctrl+Alt+Shift+F9" },
    Combo { vk: VK_F10, label: "Ctrl+Alt+Shift+F10" },
];
pub const TOGGLE_BAR_CANDIDATES: &[Combo] = &[
    Combo { vk: VK_B, label: "Ctrl+Alt+Shift+B" },
    Combo { vk: VK_F11, label: "Ctrl+Alt+Shift+F11" },
    Combo { vk: VK_F12, label: "Ctrl+Alt+Shift+F12" },
];

fn modifiers() -> HOT_KEY_MODIFIERS {
    MOD_CONTROL | MOD_ALT | MOD_SHIFT | MOD_NOREPEAT
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Registration {
    pub id: HotkeyId,
    pub combo: Option<Combo>,
    /// (후보 이름, Win32 오류 번호)
    pub failures: Vec<(&'static str, u32)>,
}

/// 후보를 차례로 등록해 본다. `try_one` 은 시험에서 가짜로 바꿔 끼운다.
pub fn register_with(
    id: HotkeyId,
    candidates: &[Combo],
    mut try_one: impl FnMut(&Combo) -> Result<(), u32>,
) -> Registration {
    let mut failures = Vec::new();
    for c in candidates {
        match try_one(c) {
            Ok(()) => return Registration { id, combo: Some(*c), failures },
            Err(code) => failures.push((c.label, code)),
        }
    }
    Registration { id, combo: None, failures }
}

pub fn register(hwnd: HWND, id: HotkeyId, candidates: &[Combo]) -> Registration {
    register_with(id, candidates, |c| {
        unsafe { RegisterHotKey(Some(hwnd), id as i32, modifiers(), c.vk) }.map_err(|e| (e.code().0 as u32) & 0xFFFF)
    })
}

pub fn unregister(hwnd: HWND, id: HotkeyId) {
    unsafe {
        let _ = UnregisterHotKey(Some(hwnd), id as i32);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn falls_back_to_next_candidate_and_records_failures() {
        let r = register_with(HotkeyId::Glitch, GLITCH_CANDIDATES, |c| if c.vk == VK_G { Err(1409) } else { Ok(()) });
        assert_eq!(r.combo.map(|c| c.label), Some("Ctrl+Alt+Shift+F9"));
        assert_eq!(r.failures, vec![("Ctrl+Alt+Shift+G", 1409)]);
        let none = register_with(HotkeyId::ToggleBar, TOGGLE_BAR_CANDIDATES, |_| Err(1409));
        assert_eq!(none.combo, None);
        assert_eq!(none.failures.len(), 3);
    }

    #[test]
    fn ids_roundtrip() {
        assert_eq!(HotkeyId::from_wparam(1), Some(HotkeyId::Glitch));
        assert_eq!(HotkeyId::from_wparam(2), Some(HotkeyId::ToggleBar));
        assert_eq!(HotkeyId::from_wparam(9), None);
    }
}
