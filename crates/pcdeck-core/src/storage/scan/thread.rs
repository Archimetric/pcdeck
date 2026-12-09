//! 스캔 스레드 준비 — 배경 처리 모드 + 자리표시자 노출 (MASTERPLAN-R3 D-3·D-11). 둘 다 **이 스레드에만** 걸리고
//! [`ThreadSetup`] 이 버려질 때 되돌린다(노출 모드가 프로세스 단위로 대체된 경우만 되돌리지 않음 — placeholder 모듈 문서).
//!
//! 공식 문서 대조(learn.microsoft.com `SetThreadPriority`, 2026-11-12):
//! - `THREAD_MODE_BACKGROUND_BEGIN`(0x00010000): "자원 스케줄링 우선순위를 낮춰 앞쪽 작업에 큰 영향 없이 배경 작업을
//!   한다". **`hThread` 가 현재 스레드 핸들일 때만** 쓸 수 있고, 이미 배경 모드면 실패
//!   (`ERROR_THREAD_MODE_ALREADY_BACKGROUND` = 400).
//! - `THREAD_MODE_BACKGROUND_END`(0x00020000): 배경 모드 전 우선순위로 되돌림. 현재 스레드만, 배경 모드가 아니면 실패
//!   (`ERROR_THREAD_MODE_NOT_BACKGROUND` = 401).
//! - 비고: "디스크·메모리를 쓰는 배경 작업은 CPU 우선순위만 낮춰서는 부족하다 — BEGIN/END 를 쓰라. 배경 모드 스레드는
//!   임계 구역·힙·핸들 같은 자원을 다른 스레드와 덜 나눠야 우선순위 역전이 없다." → 스캔 스레드는 자기 DB 연결로만
//!   쓰고(묶음 쓰기는 스캔 끝), 잠금(F-03.18)은 원자 값이라 붙잡고 기다리는 일이 없다.
//! - 반환: 성공 0 아님, 실패 0 + `GetLastError`.

use crate::storage::fsops::placeholder::{self, Exposure, PlaceholderError};
use windows::Win32::System::Threading::{GetCurrentThread, SetThreadPriority, THREAD_MODE_BACKGROUND_BEGIN, THREAD_MODE_BACKGROUND_END};

pub const ERROR_THREAD_MODE_ALREADY_BACKGROUND: i64 = 400;

/// 배경 모드 결과.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Background {
    /// 이 준비가 켰다(버릴 때 끈다).
    Entered,
    /// 이미 배경 모드였다(끄지 않는다 — 켠 쪽이 끈다).
    AlreadyBackground,
    /// 실패(Win32 번호) — 스캔은 보통 우선순위로 계속한다.
    Failed(i64),
}

/// 노출 결과(호출자 R3-T4 가 대체·실패 시 `capability_probe` 를 남긴다 — D-11).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ExposureReport {
    Thread,
    ProcessFallback(PlaceholderError),
    /// 둘 다 실패 — 클라우드 파일이 보통 파일로 보일 수 있다(MASTERPLAN-R3 §5: 클라우드 루트는 등록 여부로만 ② 분류).
    Failed(PlaceholderError),
}

/// 스레드 준비. 같은 스레드에서 만들고 버린다(`!Send` — 노출 가드가 스레드 단위).
pub struct ThreadSetup {
    background: Background,
    exposure: ExposureReport,
    _guard: Option<placeholder::ThreadExposeGuard>,
    /// 노출이 프로세스 단위로 대체돼 가드가 없어도 `!Send` — 배경 모드 끄기는 켠 스레드에서만.
    _not_send: std::marker::PhantomData<*const ()>,
}

impl ThreadSetup {
    pub fn enter() -> ThreadSetup {
        // SAFETY: GetCurrentThread 는 현재 스레드의 의사 핸들(닫지 않는다). 문서: BEGIN 은 현재 스레드에만.
        let background = match unsafe { SetThreadPriority(GetCurrentThread(), THREAD_MODE_BACKGROUND_BEGIN) } {
            Ok(()) => Background::Entered,
            Err(e) => {
                let code = crate::collector::os::win32_code(e.code().0 as u32);
                if code == ERROR_THREAD_MODE_ALREADY_BACKGROUND { Background::AlreadyBackground } else { Background::Failed(code) }
            }
        };
        let (exposure, guard) = match placeholder::expose_thread_or_process() {
            Ok(Exposure::Thread(g)) => (ExposureReport::Thread, Some(g)),
            Ok(Exposure::ProcessFallback { thread_error, .. }) => (ExposureReport::ProcessFallback(thread_error), None),
            Err(e) => (ExposureReport::Failed(e), None),
        };
        ThreadSetup { background, exposure, _guard: guard, _not_send: std::marker::PhantomData }
    }

    pub fn background(&self) -> Background {
        self.background
    }

    pub fn exposure(&self) -> ExposureReport {
        self.exposure
    }
}

impl Drop for ThreadSetup {
    fn drop(&mut self) {
        if self.background == Background::Entered {
            // SAFETY: 같은 스레드(`!Send` 가드를 품은 구조체 — 다른 스레드로 옮겨지지 않음)에서 켠 배경 모드를 끈다.
            unsafe {
                let _ = SetThreadPriority(GetCurrentThread(), THREAD_MODE_BACKGROUND_END);
            }
        }
    }
}
