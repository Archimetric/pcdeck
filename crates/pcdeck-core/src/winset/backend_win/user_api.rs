//! 실제 뒷단의 `user_api` — `SystemParametersInfoW`·`SHGetSetSettings`·`WM_SETTINGCHANGE` 방송 (SPEC-R9 §5, 03 IF-12 `user_api`).
//!
//! 공식 문서 대조(2026-11-29, learn.microsoft.com 원문을 이 회차에서 열어 읽음 — 인자·구조체·플래그 이름은 문서 그대로):
//! - SystemParametersInfoW — https://learn.microsoft.com/en-us/windows/win32/api/winuser/nf-winuser-systemparametersinfow
//!   - `SPI_GETKEYBOARDDELAY`(0x0016): `pvParam` → 정수, 0~3. `SPI_SETKEYBOARDDELAY`(0x0017): `uiParam` = 0·1·2·3.
//!   - `SPI_GETKEYBOARDSPEED`(0x000A): `pvParam` → DWORD, 0~31. `SPI_SETKEYBOARDSPEED`(0x000B): `uiParam` 0~31(31 초과는 31).
//!   - `SPI_GETMENUSHOWDELAY`(0x006A): `pvParam` → DWORD(밀리초). `SPI_SETMENUSHOWDELAY`(0x006B): `uiParam` = 밀리초.
//!   - `SPI_GETUIEFFECTS`(0x103E)·`SPI_GETCLIENTAREAANIMATION`(0x1042)·`SPI_GETWINARRANGING`(0x0082 — 문서 "Use SPI_GETWINARRANGING"):
//!     `pvParam` → BOOL. `SPI_SETUIEFFECTS`(0x103F)·`SPI_SETCLIENTAREAANIMATION`(0x1043)·`SPI_SETWINARRANGING`(0x0083):
//!     "Set pvParam to TRUE/FALSE" — 값을 `pvParam` 자리에 그대로 넣는다(포인터가 아니다).
//!   - `SPI_GETSTICKYKEYS`(0x003A)/`SPI_SETSTICKYKEYS`(0x003B), `SPI_GETFILTERKEYS`(0x0032)/`SPI_SETFILTERKEYS`(0x0033),
//!     `SPI_GETTOGGLEKEYS`(0x0034)/`SPI_SETTOGGLEKEYS`(0x0035): "Set the cbSize member of this structure and the uiParam parameter to
//!     sizeof(…)". 구조체 = STICKYKEYS{cbSize, dwFlags} · FILTERKEYS{cbSize, dwFlags, iWaitMSec, iDelayMSec, iRepeatMSec, iBounceMSec} ·
//!     TOGGLEKEYS{cbSize, dwFlags}(https://learn.microsoft.com/en-us/windows/win32/api/winuser/ns-winuser-stickykeys ·
//!     …/ns-winuser-filterkeys · …/ns-winuser-togglekeys). `SKF_/FKF_/TKF_HOTKEYACTIVE` = 0x00000004.
//!   - `fWinIni` = `SPIF_UPDATEINIFILE`(사용자 프로필에 저장) | `SPIF_SENDCHANGE`(`WM_SETTINGCHANGE` 방송). 실패 = 0 + `GetLastError`.
//! - SHGetSetSettings(`lpss`, `dwMask`, `bSet`) — 반환값 없음(void) —
//!   https://learn.microsoft.com/en-us/windows/win32/api/shlobj_core/nf-shlobj_core-shgetsetsettings. `dwMask` = 다룰 `SSF_*` 만.
//!   SHELLSTATE 비트 필드 순서 `fShowAllObjects : 1; fShowExtensions : 1; …`
//!   (https://learn.microsoft.com/en-us/windows/win32/api/shlobj_core/ns-shlobj_core-shellstatea). 실패를 알려 주지 않으므로 엔진이 늘
//!   다시 읽어 확인한다(F-24.9). `windows` 크레이트 바인딩은 `SHELLSTATEA` 를 받는다(비트 필드 배치는 A·W 같음).
//! - SendMessageTimeoutW(`HWND_BROADCAST`, `WM_SETTINGCHANGE`, 0, NULL, `SMTO_ABORTIFHUNG`, 시간 제한, NULL) —
//!   https://learn.microsoft.com/en-us/windows/win32/api/winuser/nf-winuser-sendmessagetimeoutw · …/winmsg/wm-settingchange.
//!   0 = 실패·시간 초과. `HWND_BROADCAST` 는 창마다 시간 제한까지 기다릴 수 있어(문서) 시간 제한을 짧게 둔다. `lParam` = NULL —
//!   문서: "some applications send this message with lParam set to NULL". 영역 이름 문자열은 문서에 정해진 값이 없어 쓰지 않는다
//!   (원격 시험 PC 실측에서 바로 반영되지 않으면 그때 정한다).

use crate::winset::backend::BackendError;
use crate::winset::catalog::UserOp;
use crate::winset::catalog::user_api::UserStore;
use windows::Win32::Foundation::{GetLastError, LPARAM, WPARAM};
use windows::Win32::UI::Shell::{SHELLSTATEA, SHGetSetSettings, SSF_MASK, SSF_SHOWALLOBJECTS, SSF_SHOWEXTENSIONS};
use windows::Win32::UI::WindowsAndMessaging::{
    HWND_BROADCAST, SMTO_ABORTIFHUNG, SPI_GETCLIENTAREAANIMATION, SPI_GETFILTERKEYS, SPI_GETKEYBOARDDELAY, SPI_GETKEYBOARDSPEED,
    SPI_GETMENUSHOWDELAY, SPI_GETSTICKYKEYS, SPI_GETTOGGLEKEYS, SPI_GETUIEFFECTS, SPI_GETWINARRANGING, SPI_SETCLIENTAREAANIMATION,
    SPI_SETFILTERKEYS, SPI_SETKEYBOARDDELAY, SPI_SETKEYBOARDSPEED, SPI_SETMENUSHOWDELAY, SPI_SETSTICKYKEYS, SPI_SETTOGGLEKEYS,
    SPI_SETUIEFFECTS, SPI_SETWINARRANGING, SPIF_SENDCHANGE, SPIF_UPDATEINIFILE, SYSTEM_PARAMETERS_INFO_ACTION,
    SYSTEM_PARAMETERS_INFO_UPDATE_FLAGS, SendMessageTimeoutW, SystemParametersInfoW, WM_SETTINGCHANGE,
};

/// 방송 시간 제한(밀리초, 창 하나당 — 문서: 전체 대기는 창 수만큼 늘 수 있다). 응답 없는 창은 `SMTO_ABORTIFHUNG` 가 건너뛴다.
const BROADCAST_TIMEOUT_MS: u32 = 100;

const fn no_update() -> SYSTEM_PARAMETERS_INFO_UPDATE_FLAGS {
    SYSTEM_PARAMETERS_INFO_UPDATE_FLAGS(0)
}

fn save_and_notify() -> SYSTEM_PARAMETERS_INFO_UPDATE_FLAGS {
    SPIF_UPDATEINIFILE | SPIF_SENDCHANGE
}

/// `GetLastError` 번호(0 이면 일반 실패 = ERROR_GEN_FAILURE 31 로 본다 — 0 을 "성공" 으로 기록하지 않게).
fn last_error() -> BackendError {
    // SAFETY: 인자 없는 스레드 오류 값 읽기.
    let code = unsafe { GetLastError() }.0;
    BackendError::Os(if code == 0 { 31 } else { code })
}

/// 문서 이름의 접근성 구조체(`windows` 의 Win32_UI_Accessibility 기능을 켜지 않으려고 같은 배치를 여기 둔다 — 필드·순서는 문서 그대로).
#[repr(C)]
#[derive(Default)]
#[allow(non_snake_case, non_camel_case_types)]
struct STICKYKEYS {
    cbSize: u32,
    dwFlags: u32,
}

/// 나머지 필드는 읽은 그대로 다시 쓴다(코드에서 이름으로 읽지 않음).
#[repr(C)]
#[derive(Default)]
#[allow(non_snake_case, non_camel_case_types, dead_code)]
struct FILTERKEYS {
    cbSize: u32,
    dwFlags: u32,
    iWaitMSec: u32,
    iDelayMSec: u32,
    iRepeatMSec: u32,
    iBounceMSec: u32,
}

/// TOGGLEKEYS 는 STICKYKEYS 와 같은 배치({cbSize, dwFlags}).
#[allow(non_camel_case_types)]
type TOGGLEKEYS = STICKYKEYS;

fn spi_get_u32(action: SYSTEM_PARAMETERS_INFO_ACTION) -> Result<u32, BackendError> {
    let mut v = 0u32;
    // SAFETY: pvParam = 4바이트 정수 자리(문서: int·DWORD·BOOL 모두 4바이트), uiParam 0.
    unsafe { SystemParametersInfoW(action, 0, Some((&raw mut v).cast()), no_update()) }.map_err(|_| last_error())?;
    Ok(v)
}

/// `uiParam` 에 값을 넣는 SET(키보드 지연·속도·메뉴 지연).
fn spi_set_ui(action: SYSTEM_PARAMETERS_INFO_ACTION, value: u32) -> Result<(), BackendError> {
    // SAFETY: pvParam 을 쓰지 않는 SET.
    unsafe { SystemParametersInfoW(action, value, None, save_and_notify()) }.map_err(|_| last_error())
}

/// `pvParam` 자리에 BOOL 값을 넣는 SET(문서 "Set pvParam to TRUE/FALSE").
fn spi_set_pv_bool(action: SYSTEM_PARAMETERS_INFO_ACTION, value: u32) -> Result<(), BackendError> {
    let pv = usize::from(value != 0) as *mut core::ffi::c_void;
    // SAFETY: 이 SET 들은 pvParam 을 역참조하지 않고 값으로 쓴다(문서).
    unsafe { SystemParametersInfoW(action, 0, Some(pv), save_and_notify()) }.map_err(|_| last_error())
}

/// `SPI_SETWINARRANGING` 전용 — 값을 `uiParam`·`pvParam` 두 자리에 모두 넣는다.
/// 실측(2026-11-30 노트북 시험 계정, 대화형 로그인): 문서대로 `pvParam` 에만 TRUE 를 넣으면 SET 은 성공을 돌려주지만
/// `SPI_GETWINARRANGING` 이 계속 FALSE — 끄기(두 자리 모두 0)만 반영됐다. 문서와 실제 동작이 어긋나므로 두 자리 모두 채운다
/// (`pvParam` 은 역참조되지 않는다 — 끄기 때 NULL 로 정상 동작한 것이 근거). 증거 `docs/r9/evidence/2026-11-30-laptop-interactive-roundtrip.jsonl` C-21.
fn spi_set_ui_and_pv_bool(action: SYSTEM_PARAMETERS_INFO_ACTION, value: u32) -> Result<(), BackendError> {
    let b = u32::from(value != 0);
    let pv = b as usize as *mut core::ffi::c_void;
    // SAFETY: 이 SET 은 pvParam 을 역참조하지 않고 값으로 쓴다(위 실측).
    unsafe { SystemParametersInfoW(action, b, Some(pv), save_and_notify()) }.map_err(|_| last_error())
}

/// 구조체 GET → (그 비트만 바꿈) → SET. `cbSize`·`uiParam` = 구조체 크기(문서).
fn spi_struct<T: Default>(get: SYSTEM_PARAMETERS_INFO_ACTION, set: Option<SYSTEM_PARAMETERS_INFO_ACTION>, flags: impl Fn(&mut T) -> &mut u32, size_field: impl Fn(&mut T) -> &mut u32, edit: impl FnOnce(u32) -> u32) -> Result<u32, BackendError> {
    let size = u32::try_from(core::mem::size_of::<T>()).map_err(|_| BackendError::BadLocation)?;
    let mut s = T::default();
    *size_field(&mut s) = size;
    // SAFETY: pvParam = cbSize 를 채운 문서 배치 구조체, uiParam = 그 크기.
    unsafe { SystemParametersInfoW(get, size, Some((&raw mut s).cast()), no_update()) }.map_err(|_| last_error())?;
    let raw = *flags(&mut s);
    let Some(set) = set else { return Ok(raw) };
    *flags(&mut s) = edit(raw);
    *size_field(&mut s) = size;
    // SAFETY: 같은 구조체(다른 필드는 GET 으로 읽은 그대로).
    unsafe { SystemParametersInfoW(set, size, Some((&raw mut s).cast()), save_and_notify()) }.map_err(|_| last_error())?;
    Ok(raw)
}

fn ssf_of(op: UserOp) -> SSF_MASK {
    if op == UserOp::ShowExtensions { SSF_SHOWEXTENSIONS } else { SSF_SHOWALLOBJECTS }
}

fn shell_get(op: UserOp) -> u32 {
    let mut ss = SHELLSTATEA::default();
    // SAFETY: 출력 구조체 하나, dwMask = 이 동작의 SSF 하나, bSet = FALSE.
    unsafe { SHGetSetSettings(Some(&raw mut ss), ssf_of(op), false) };
    ss._bitfield1 as u32
}

fn shell_set(op: UserOp, value: u32) {
    let mut ss = SHELLSTATEA { _bitfield1: op.into_raw(0, value) as i32, ..Default::default() };
    // SAFETY: dwMask = 이 동작의 SSF 하나라 그 필드만 쓰인다(문서: "which settings should be set").
    unsafe { SHGetSetSettings(Some(&raw mut ss), ssf_of(op), true) };
}

/// 자리의 원래 값을 읽는다(구조체 `dwFlags`·SHELLSTATE 비트 필드·SPI 값).
fn read_raw(op: UserOp) -> Result<u32, BackendError> {
    match op.store() {
        UserStore::KeyboardDelay => spi_get_u32(SPI_GETKEYBOARDDELAY),
        UserStore::KeyboardSpeed => spi_get_u32(SPI_GETKEYBOARDSPEED),
        UserStore::MenuShowDelay => spi_get_u32(SPI_GETMENUSHOWDELAY),
        UserStore::UiEffects => spi_get_u32(SPI_GETUIEFFECTS),
        UserStore::ClientAreaAnimation => spi_get_u32(SPI_GETCLIENTAREAANIMATION),
        UserStore::WinArranging => spi_get_u32(SPI_GETWINARRANGING),
        UserStore::StickyKeys => spi_struct::<STICKYKEYS>(SPI_GETSTICKYKEYS, None, |s| &mut s.dwFlags, |s| &mut s.cbSize, |r| r),
        UserStore::FilterKeys => spi_struct::<FILTERKEYS>(SPI_GETFILTERKEYS, None, |s| &mut s.dwFlags, |s| &mut s.cbSize, |r| r),
        UserStore::ToggleKeys => spi_struct::<TOGGLEKEYS>(SPI_GETTOGGLEKEYS, None, |s| &mut s.dwFlags, |s| &mut s.cbSize, |r| r),
        UserStore::ShellState => Ok(shell_get(op)),
    }
}

pub(super) fn user_get(op: UserOp) -> Result<u32, BackendError> {
    read_raw(op).map(|raw| op.from_raw(raw))
}

pub(super) fn user_set(op: UserOp, value: u32) -> Result<(), BackendError> {
    if !op.valid(value) {
        return Err(BackendError::BadLocation);
    }
    let edit = |raw: u32| op.into_raw(raw, value);
    match op.store() {
        UserStore::KeyboardDelay => spi_set_ui(SPI_SETKEYBOARDDELAY, value),
        UserStore::KeyboardSpeed => spi_set_ui(SPI_SETKEYBOARDSPEED, value),
        UserStore::MenuShowDelay => spi_set_ui(SPI_SETMENUSHOWDELAY, value),
        UserStore::UiEffects => spi_set_pv_bool(SPI_SETUIEFFECTS, value),
        UserStore::ClientAreaAnimation => spi_set_pv_bool(SPI_SETCLIENTAREAANIMATION, value),
        UserStore::WinArranging => spi_set_ui_and_pv_bool(SPI_SETWINARRANGING, value),
        UserStore::StickyKeys => spi_struct::<STICKYKEYS>(SPI_GETSTICKYKEYS, Some(SPI_SETSTICKYKEYS), |s| &mut s.dwFlags, |s| &mut s.cbSize, edit).map(|_| ()),
        UserStore::FilterKeys => spi_struct::<FILTERKEYS>(SPI_GETFILTERKEYS, Some(SPI_SETFILTERKEYS), |s| &mut s.dwFlags, |s| &mut s.cbSize, edit).map(|_| ()),
        UserStore::ToggleKeys => spi_struct::<TOGGLEKEYS>(SPI_GETTOGGLEKEYS, Some(SPI_SETTOGGLEKEYS), |s| &mut s.dwFlags, |s| &mut s.cbSize, edit).map(|_| ()),
        UserStore::ShellState => {
            shell_set(op, value);
            Ok(())
        }
    }
}

pub(super) fn broadcast_setting_change() -> Result<(), BackendError> {
    // SAFETY: 메시지 하나 보내기, lParam = NULL(문서 허용), 결과 자리 없음.
    let r = unsafe { SendMessageTimeoutW(HWND_BROADCAST, WM_SETTINGCHANGE, WPARAM(0), LPARAM(0), SMTO_ABORTIFHUNG, BROADCAST_TIMEOUT_MS, None) };
    if r.0 == 0 { Err(last_error()) } else { Ok(()) }
}

#[cfg(test)]
mod tests;
