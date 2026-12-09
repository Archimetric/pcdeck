//! `user_api` 동작의 하위 동작 — 닫힌 목록 (SPEC-R9 §5 · 03 IF-12 `[v1.2 R9 위임 2026-11-29]`).
//!
//! 문서가 레지스트리 대신 **사용자 권한 설정 API** 를 정답으로 적은 항목만 쓴다. 범위는 늘 현재 사용자(정적 검사가 확인).
//! - `spi` = `SystemParametersInfoW` 의 GET/SET 쌍(https://learn.microsoft.com/en-us/windows/win32/api/winuser/nf-winuser-systemparametersinfow).
//!   SET 은 `SPIF_UPDATEINIFILE | SPIF_SENDCHANGE`. 구조체(`STICKYKEYS`·`FILTERKEYS`·`TOGGLEKEYS`)는 GET 으로 읽어 **이 동작의 비트만**
//!   바꾸고 나머지는 그대로 쓴다([`merge_bits`]).
//! - `shell_state` = `SHGetSetSettings` 의 `SHELLSTATE` 비트 필드(https://learn.microsoft.com/en-us/windows/win32/api/shlobj_core/nf-shlobj_core-shgetsetsettings).
//!   `dwMask` 에 이 동작의 `SSF_*` 하나만 준다.
//!
//! 변경 값 JSON(03 §4.1 확장): `{"spi":N}`(값 전체) · `{"spi_flags":N}`(구조체 `dwFlags` 중 **이 동작의 비트만** — 0 또는 비트 값) ·
//! `{"shell":0|1}`. 엔진 안에서는 [`crate::winset::backend::RegValue::Dword`] 하나로 들고 다니고, JSON 이름만 동작이 정한다
//! ([`UserOp::json_name`]). 되돌리기는 같은 API 로 저장한 값을 다시 쓴다.

/// 하위 동작(닫힌 목록 — 이번 회차에 필요한 것만, 새 하위 동작 = SPEC 개정).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum UserOp {
    /// `SPI_GETKEYBOARDDELAY`/`SPI_SETKEYBOARDDELAY` — 0(약 250 ms)~3(약 1 s). SET 은 `uiParam`
    KeyboardDelay,
    /// `SPI_GETKEYBOARDSPEED`/`SPI_SETKEYBOARDSPEED` — 0(초당 약 2.5회)~31(약 30회). SET 은 `uiParam`
    KeyboardSpeed,
    /// `SPI_GETMENUSHOWDELAY`/`SPI_SETMENUSHOWDELAY` — 밀리초. SET 은 `uiParam`
    MenuShowDelay,
    /// `SPI_GETUIEFFECTS`/`SPI_SETUIEFFECTS` — BOOL(전체 UI 효과). SET 은 `pvParam` 자리에 값
    UiEffects,
    /// `SPI_GETCLIENTAREAANIMATION`/`SPI_SETCLIENTAREAANIMATION` — BOOL. SET 은 `pvParam` 자리에 값
    ClientAreaAnimation,
    /// `SPI_GETWINARRANGING`/`SPI_SETWINARRANGING` — BOOL(창 배치 전체 — 끄면 dock·snap 도 동작하지 않음). SET 은 `pvParam` 자리에 값
    WinArranging,
    /// `SPI_GETSTICKYKEYS`/`SPI_SETSTICKYKEYS` 의 `STICKYKEYS.dwFlags` 중 `SKF_HOTKEYACTIVE`(0x4)
    StickyKeysHotkey,
    /// `SPI_GETFILTERKEYS`/`SPI_SETFILTERKEYS` 의 `FILTERKEYS.dwFlags` 중 `FKF_HOTKEYACTIVE`(0x4)
    FilterKeysHotkey,
    /// `SPI_GETTOGGLEKEYS`/`SPI_SETTOGGLEKEYS` 의 `TOGGLEKEYS.dwFlags` 중 `TKF_HOTKEYACTIVE`(0x4)
    ToggleKeysHotkey,
    /// `SHELLSTATE.fShowExtensions`(`SSF_SHOWEXTENSIONS` 0x2) — TRUE = 확장자 보임
    ShowExtensions,
    /// `SHELLSTATE.fShowAllObjects`(`SSF_SHOWALLOBJECTS` 0x1) — TRUE = 숨김 파일·폴더 보임
    ShowAllObjects,
}

/// 하위 동작이 읽고 쓰는 Windows 쪽 자리(같은 자리를 나눠 쓰는 비트 동작을 묶는다 — 가짜 뒷단의 모형과 실제 뒷단의 구조체).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum UserStore {
    KeyboardDelay,
    KeyboardSpeed,
    MenuShowDelay,
    UiEffects,
    ClientAreaAnimation,
    WinArranging,
    StickyKeys,
    FilterKeys,
    ToggleKeys,
    ShellState,
}

/// 변경 값 JSON 의 이름(SPEC-R9 §5).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum UserJson {
    Spi,
    SpiFlags,
    Shell,
}

impl UserJson {
    pub fn as_str(self) -> &'static str {
        match self {
            UserJson::Spi => "spi",
            UserJson::SpiFlags => "spi_flags",
            UserJson::Shell => "shell",
        }
    }
}

/// `*_HOTKEYACTIVE` 비트(STICKYKEYS·FILTERKEYS·TOGGLEKEYS 문서 모두 0x00000004).
pub const HOTKEYACTIVE: u32 = 0x0000_0004;
/// `SSF_SHOWALLOBJECTS` — SHELLSTATE 첫 비트 필드(`fShowAllObjects : 1`, 구조체의 첫 비트).
pub const SSF_SHOWALLOBJECTS: u32 = 0x0000_0001;
/// `SSF_SHOWEXTENSIONS` — 둘째 비트 필드(`fShowExtensions : 1`).
pub const SSF_SHOWEXTENSIONS: u32 = 0x0000_0002;
/// 메뉴 표시 지연을 **기록할 수 있는** 상한(밀리초). 문서는 범위를 적지 않는다 — 지금 값이 이보다 크면 바꾸지 않는다
/// (전 값 기록 규칙 F-24.18 의 숫자판: 변조된 전 값으로 엉뚱한 값을 쓰지 않게). 화면에서 고를 수 있는 범위는 카탈로그(0~4000)가 정한다.
pub const MENU_SHOW_DELAY_RECORD_MAX: u32 = 60_000;

impl UserOp {
    pub const ALL: [UserOp; 11] = [
        UserOp::KeyboardDelay,
        UserOp::KeyboardSpeed,
        UserOp::MenuShowDelay,
        UserOp::UiEffects,
        UserOp::ClientAreaAnimation,
        UserOp::WinArranging,
        UserOp::StickyKeysHotkey,
        UserOp::FilterKeysHotkey,
        UserOp::ToggleKeysHotkey,
        UserOp::ShowExtensions,
        UserOp::ShowAllObjects,
    ];

    /// 기록·시험 출력용 이름(`spi.*`·`shell_state.*`) — 위치·값 원문이 아니다.
    pub fn as_str(self) -> &'static str {
        match self {
            UserOp::KeyboardDelay => "spi.keyboard_delay",
            UserOp::KeyboardSpeed => "spi.keyboard_speed",
            UserOp::MenuShowDelay => "spi.menu_show_delay",
            UserOp::UiEffects => "spi.ui_effects",
            UserOp::ClientAreaAnimation => "spi.client_area_animation",
            UserOp::WinArranging => "spi.win_arranging",
            UserOp::StickyKeysHotkey => "spi.stickykeys_hotkey",
            UserOp::FilterKeysHotkey => "spi.filterkeys_hotkey",
            UserOp::ToggleKeysHotkey => "spi.togglekeys_hotkey",
            UserOp::ShowExtensions => "shell_state.show_extensions",
            UserOp::ShowAllObjects => "shell_state.show_all_objects",
        }
    }

    pub fn store(self) -> UserStore {
        match self {
            UserOp::KeyboardDelay => UserStore::KeyboardDelay,
            UserOp::KeyboardSpeed => UserStore::KeyboardSpeed,
            UserOp::MenuShowDelay => UserStore::MenuShowDelay,
            UserOp::UiEffects => UserStore::UiEffects,
            UserOp::ClientAreaAnimation => UserStore::ClientAreaAnimation,
            UserOp::WinArranging => UserStore::WinArranging,
            UserOp::StickyKeysHotkey => UserStore::StickyKeys,
            UserOp::FilterKeysHotkey => UserStore::FilterKeys,
            UserOp::ToggleKeysHotkey => UserStore::ToggleKeys,
            UserOp::ShowExtensions | UserOp::ShowAllObjects => UserStore::ShellState,
        }
    }

    /// 자리 안에서 이 동작이 맡은 비트(`None` = 값 전체).
    pub fn mask(self) -> Option<u32> {
        match self {
            UserOp::StickyKeysHotkey | UserOp::FilterKeysHotkey | UserOp::ToggleKeysHotkey => Some(HOTKEYACTIVE),
            UserOp::ShowExtensions => Some(SSF_SHOWEXTENSIONS),
            UserOp::ShowAllObjects => Some(SSF_SHOWALLOBJECTS),
            _ => None,
        }
    }

    pub fn json(self) -> UserJson {
        match self {
            UserOp::StickyKeysHotkey | UserOp::FilterKeysHotkey | UserOp::ToggleKeysHotkey => UserJson::SpiFlags,
            UserOp::ShowExtensions | UserOp::ShowAllObjects => UserJson::Shell,
            _ => UserJson::Spi,
        }
    }

    pub fn json_name(self) -> &'static str {
        self.json().as_str()
    }

    /// 숫자 입력(`SetNumber`)을 받을 수 있는 하위 동작인가(BOOL·비트 동작은 아님).
    pub fn numeric(self) -> bool {
        matches!(self, UserOp::KeyboardDelay | UserOp::KeyboardSpeed | UserOp::MenuShowDelay)
    }

    /// 이 동작의 값으로 기록·쓰기 해도 되는 값인가(문서 범위 — 밖이면 엔진은 바꾸지 않는다).
    pub fn valid(self, n: u32) -> bool {
        match self {
            UserOp::KeyboardDelay => n <= 3,
            UserOp::KeyboardSpeed => n <= 31,
            UserOp::MenuShowDelay => n <= MENU_SHOW_DELAY_RECORD_MAX,
            UserOp::UiEffects | UserOp::ClientAreaAnimation | UserOp::WinArranging => n <= 1,
            UserOp::StickyKeysHotkey | UserOp::FilterKeysHotkey | UserOp::ToggleKeysHotkey => n == 0 || n == HOTKEYACTIVE,
            UserOp::ShowExtensions | UserOp::ShowAllObjects => n <= 1,
        }
    }

    /// 자리의 원래 값(구조체 `dwFlags`·SHELLSTATE 비트 필드·SPI 값) → 이 동작의 API 값.
    /// `spi_flags` = 비트만 남긴 값, `shell` = 0/1, BOOL = 0/1(0 이 아니면 1), 숫자 = 그대로.
    pub fn from_raw(self, raw: u32) -> u32 {
        match (self.mask(), self.json()) {
            (Some(m), UserJson::SpiFlags) => raw & m,
            (Some(m), _) => u32::from(raw & m != 0),
            (None, _) if matches!(self, UserOp::UiEffects | UserOp::ClientAreaAnimation | UserOp::WinArranging) => u32::from(raw != 0),
            (None, _) => raw,
        }
    }

    /// 이 동작의 API 값을 자리의 원래 값에 넣은 결과 — 비트 동작은 **그 비트만** 바꾼다([`merge_bits`]).
    pub fn into_raw(self, current_raw: u32, value: u32) -> u32 {
        match (self.mask(), self.json()) {
            (Some(m), UserJson::SpiFlags) => merge_bits(current_raw, m, value),
            (Some(m), _) => merge_bits(current_raw, m, if value != 0 { m } else { 0 }),
            (None, _) => value,
        }
    }
}

/// `current` 에서 `mask` 비트만 `value` 의 것으로 바꾼다(다른 비트 보존 — SPEC-R9 §5 "해당 비트만").
pub const fn merge_bits(current: u32, mask: u32, value: u32) -> u32 {
    (current & !mask) | (value & mask)
}

#[cfg(test)]
mod tests;
