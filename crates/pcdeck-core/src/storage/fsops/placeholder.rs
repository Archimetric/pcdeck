//! 클라우드 자리표시자 노출 모드 (MASTERPLAN-R3 D-11, S-3 함정 1).
//!
//! 클라우드 파일 API 는 동기화 엔진과 `%SystemRoot%` 아래 프로그램이 아니면 자리표시자의 재분석 지점을 **숨긴다** —
//! 그대로 걸으면 OneDrive 파일이 보통 파일로 보여 분류 ②·로컬 크기가 틀린다(S-3 실측: 숨김 모드 1 → 속성 `0x20`,
//! 노출 모드 2 → `0x420` + 태그 `0x9000601a`). 스캔(R3-T1)·클라우드(R3-T2) 작업 스레드는 시작할 때 노출을 켠다.
//!
//! 공식 문서 대조(learn.microsoft.com, 2026-11-11):
//! - `RtlSetThreadPlaceholderCompatibilityMode(CHAR Mode) -> CHAR` (ntifs.h, **Windows 10 1709+**): 현재 스레드만,
//!   앱 기본 모드를 그 스레드에 한해 덮는다. 반환 = 그 스레드의 **이전** 모드, 오류면 음수.
//! - `RtlSetProcessPlaceholderCompatibilityMode(CHAR Mode) -> CHAR`: 프로세스 전체. 반환 = 이전 모드, 오류면 음수.
//! - `RtlQueryThreadPlaceholderCompatibilityMode()`·`RtlQueryProcessPlaceholderCompatibilityMode()` -> CHAR.
//! - 값: `PHCM_APPLICATION_DEFAULT` 0, `PHCM_DISGUISE_PLACEHOLDER` 1, `PHCM_EXPOSE_PLACEHOLDERS` 2, `PHCM_MAX` 2,
//!   `PHCM_ERROR_INVALID_PARAMETER` -1, `PHCM_ERROR_NO_TEB` -2. "Windows 는 호환성 때문에 어떤 앱에는 기본으로 숨김을
//!   보여 줄 수 있다."
//! - "Build a Cloud File Sync Engine" §Compatibility: 재분석 지점을 제대로 다루는 앱은 위 두 함수로 노출을 강제할 수 있다.
//!
//! 함수는 `ntdll.dll` 에서 **실행 중에 찾는다**(`GetModuleHandleW` + `GetProcAddress`) — 가져오기 표에 넣으면 그 함수가
//! 없는 Windows 에서 pcdeck 전체가 시작하지 못한다(R2 `protect/camera.rs` 와 같은 이유). 스레드 함수가 없거나 실패하면
//! 호출자는 [`expose_process`] 로 대체하고 `capability_probe` 를 남긴다(D-11 — 기록은 호출자 몫).

use std::marker::PhantomData;
use windows::Win32::System::LibraryLoader::{GetModuleHandleW, GetProcAddress};
use windows::core::{s, w};

pub const PHCM_APPLICATION_DEFAULT: i8 = 0;
pub const PHCM_DISGUISE_PLACEHOLDER: i8 = 1;
pub const PHCM_EXPOSE_PLACEHOLDERS: i8 = 2;
pub const PHCM_ERROR_INVALID_PARAMETER: i8 = -1;
pub const PHCM_ERROR_NO_TEB: i8 = -2;

type SetModeFn = unsafe extern "system" fn(i8) -> i8;
type QueryModeFn = unsafe extern "system" fn() -> i8;

/// 노출 모드를 켜지 못한 이유.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PlaceholderError {
    /// `ntdll.dll` 에 그 함수가 없다(1709 이전 등).
    Unavailable(&'static str),
    /// 함수가 음수(`PHCM_ERROR_*`)를 돌려줬다.
    Failed { function: &'static str, code: i8 },
}

impl std::fmt::Display for PlaceholderError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            PlaceholderError::Unavailable(func) => write!(f, "{func} unavailable"),
            PlaceholderError::Failed { function, code } => write!(f, "{function} failed (code {code})"),
        }
    }
}

impl std::error::Error for PlaceholderError {}

fn ntdll_proc(name: windows::core::PCSTR) -> Option<unsafe extern "system" fn() -> isize> {
    // SAFETY: ntdll.dll 은 모든 프로세스에 항상 올라와 있다(참조 수를 늘리지 않는 GetModuleHandleW 로 충분).
    // name 은 NUL 로 끝나는 ASCII 상수.
    unsafe {
        let module = GetModuleHandleW(w!("ntdll.dll")).ok()?;
        GetProcAddress(module, name)
    }
}

fn set_fn(name: windows::core::PCSTR) -> Option<SetModeFn> {
    // SAFETY: 문서의 서명 `CHAR Rtl…(CHAR Mode)` 과 같은 함수 포인터 형으로 바꾼다(stdcall = x64 의 system).
    ntdll_proc(name).map(|p| unsafe { std::mem::transmute::<unsafe extern "system" fn() -> isize, SetModeFn>(p) })
}

fn query_fn(name: windows::core::PCSTR) -> Option<QueryModeFn> {
    // SAFETY: 문서의 서명 `CHAR Rtl…(void)` 과 같은 함수 포인터 형으로 바꾼다.
    ntdll_proc(name).map(|p| unsafe { std::mem::transmute::<unsafe extern "system" fn() -> isize, QueryModeFn>(p) })
}

/// 현재 스레드의 모드(함수가 없으면 `None`).
pub fn query_thread_mode() -> Option<i8> {
    // SAFETY: 인자 없는 조회 함수, 부작용 없음.
    query_fn(s!("RtlQueryThreadPlaceholderCompatibilityMode")).map(|f| unsafe { f() })
}

/// 프로세스의 모드(함수가 없으면 `None`).
pub fn query_process_mode() -> Option<i8> {
    // SAFETY: 인자 없는 조회 함수, 부작용 없음.
    query_fn(s!("RtlQueryProcessPlaceholderCompatibilityMode")).map(|f| unsafe { f() })
}

/// 이 스레드에서만 노출 모드를 켜 둔 증표. 버리면(drop) 이전 모드로 되돌린다. 스레드 단위 상태라 다른 스레드로
/// 옮길 수 없다(`!Send`).
pub struct ThreadExposeGuard {
    previous: i8,
    set: SetModeFn,
    _not_send: PhantomData<*const ()>,
}

impl ThreadExposeGuard {
    /// 켜기 전 이 스레드의 모드.
    pub fn previous(&self) -> i8 {
        self.previous
    }
}

impl Drop for ThreadExposeGuard {
    fn drop(&mut self) {
        // SAFETY: 같은 스레드(!Send)에서 같은 함수로 이전 모드(0~2, 켤 때 받은 값)를 되돌린다.
        unsafe {
            let _ = (self.set)(self.previous);
        }
    }
}

/// 이 스레드에서 자리표시자를 노출한다(D-11 첫 선택). 실패하면 호출자가 [`expose_process`] 로 대체한다.
pub fn expose_thread() -> Result<ThreadExposeGuard, PlaceholderError> {
    const NAME: &str = "RtlSetThreadPlaceholderCompatibilityMode";
    let set = set_fn(s!("RtlSetThreadPlaceholderCompatibilityMode")).ok_or(PlaceholderError::Unavailable(NAME))?;
    // SAFETY: 문서 서명대로 CHAR 하나를 넘긴다. 현재 스레드에만 영향.
    let previous = unsafe { set(PHCM_EXPOSE_PLACEHOLDERS) };
    if previous < 0 {
        return Err(PlaceholderError::Failed { function: NAME, code: previous });
    }
    Ok(ThreadExposeGuard { previous, set, _not_send: PhantomData })
}

/// 프로세스 전체에서 자리표시자를 노출한다(D-11 대체 경로, S-3 이 확인한 방식). 되돌리지 않는다 — pcdeck 의 다른
/// 모듈은 재분석 지점을 따라가지 않으므로(그렇게 쓰여 있다) 노출이 해가 되지 않는다. 반환 = 이전 모드.
pub fn expose_process() -> Result<i8, PlaceholderError> {
    const NAME: &str = "RtlSetProcessPlaceholderCompatibilityMode";
    let set = set_fn(s!("RtlSetProcessPlaceholderCompatibilityMode")).ok_or(PlaceholderError::Unavailable(NAME))?;
    // SAFETY: 문서 서명대로 CHAR 하나를 넘긴다.
    let previous = unsafe { set(PHCM_EXPOSE_PLACEHOLDERS) };
    if previous < 0 {
        return Err(PlaceholderError::Failed { function: NAME, code: previous });
    }
    Ok(previous)
}

/// 프로세스 단위 모드를 정해진 값으로 되돌린다(시험이 [`expose_process`] 뒤 원래 값으로 돌릴 때).
pub fn set_process_mode(mode: i8) -> Result<i8, PlaceholderError> {
    const NAME: &str = "RtlSetProcessPlaceholderCompatibilityMode";
    let set = set_fn(s!("RtlSetProcessPlaceholderCompatibilityMode")).ok_or(PlaceholderError::Unavailable(NAME))?;
    // SAFETY: 문서 서명대로 CHAR 하나를 넘긴다.
    let previous = unsafe { set(mode) };
    if previous < 0 {
        return Err(PlaceholderError::Failed { function: NAME, code: previous });
    }
    Ok(previous)
}

/// 노출 결과.
pub enum Exposure {
    /// 이 스레드에서만(가드가 살아 있는 동안).
    Thread(ThreadExposeGuard),
    /// 스레드 단위가 실패해 프로세스 전체로 켰다 — 호출자가 `capability_probe`(warn) 를 남긴다. 스레드 쪽 실패 사유 포함.
    ProcessFallback { thread_error: PlaceholderError, previous: i8 },
}

/// 스레드 단위 → 실패 시 프로세스 단위. 둘 다 실패하면 프로세스 쪽 오류(MASTERPLAN-R3 §5: 그때 클라우드 카드는 표시만).
pub fn expose_thread_or_process() -> Result<Exposure, PlaceholderError> {
    match expose_thread() {
        Ok(g) => Ok(Exposure::Thread(g)),
        Err(thread_error) => expose_process().map(|previous| Exposure::ProcessFallback { thread_error, previous }),
    }
}
