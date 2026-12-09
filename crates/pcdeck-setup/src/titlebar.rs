//! 설치 창 제목 표시줄을 어둡게 — 본문이 어두운 창에서 제목 표시줄만 흰색이면 어색하다(R6 S8).
//!
//! `DwmSetWindowAttribute(hwnd, DWMWA_USE_IMMERSIVE_DARK_MODE, &TRUE, 4)`. 공식 문서(DWMWINDOWATTRIBUTE, dwmapi.h):
//! `DWMWA_USE_IMMERSIVE_DARK_MODE` = **20**, `pvAttribute` 는 `BOOL`(TRUE = 창 틀을 어두운 색으로, FALSE = 늘 밝게), 문서가 적은
//! 지원 시작 = Windows 11 빌드 22000(Windows 10 20H1 이상에서도 같은 값 20 이 듣는다 — 문서 밖 관찰). 더 옛 빌드는 값이 다르거나(19)
//! 속성이 없어 호출이 실패한다 — 실패는 무시하고 밝은 제목 표시줄로 둔다(설치는 그대로 된다).
//!
//! **정적 가져오기 금지**: `dwmapi.dll` 은 KnownDLLs 가 아니므로 가져오기 표에 넣으면 DLL 끼워 넣기 방어 허용 목록
//! (`tools/build_release.py` 의 `SETUP_IMPORTS`)이 달라진다. 그래서 `LoadLibraryExW(L"dwmapi.dll", NULL,
//! LOAD_LIBRARY_SEARCH_SYSTEM32)` + `GetProcAddress` 로 **System32 에서만** 동적으로 적재한다(앱의 `calendar/tz.rs`·`protect/camera.rs` 와
//! 같은 방식). 그래서 `windows` 크레이트 기능 `Win32_Graphics_Dwm` 도 필요 없다 — 함수 모양을 여기서 직접 적는다.

use windows::Win32::Foundation::{FreeLibrary, HWND};
use windows::Win32::System::LibraryLoader::{GetProcAddress, LOAD_LIBRARY_SEARCH_SYSTEM32, LoadLibraryExW};
use windows::core::{s, w};

/// `DWMWA_USE_IMMERSIVE_DARK_MODE`(dwmapi.h `DWMWINDOWATTRIBUTE` 20).
const DWMWA_USE_IMMERSIVE_DARK_MODE: u32 = 20;

/// `HRESULT DwmSetWindowAttribute(HWND hwnd, DWORD dwAttribute, LPCVOID pvAttribute, DWORD cbAttribute)` (dwmapi.h).
type DwmSetWindowAttributeFn = unsafe extern "system" fn(HWND, u32, *const core::ffi::c_void, u32) -> i32;

/// 창의 제목 표시줄을 어두운 모양으로 켜거나(`dark`) 끈다(R13 T-B5 — 고대비일 때는 Windows 가 제목 표시줄 색을 사용자 색으로 그리므로 끈다).
/// 반환 = 성공 여부(실패해도 호출한 쪽은 그냥 계속한다).
pub fn set_dark(hwnd: HWND, dark: bool) -> bool {
    // SAFETY: 시스템 폴더에서만 찾는다(DLL 바꿔치기 방지). 실패는 false.
    let Ok(module) = (unsafe { LoadLibraryExW(w!("dwmapi.dll"), None, LOAD_LIBRARY_SEARCH_SYSTEM32) }) else {
        return false;
    };
    // SAFETY: 유효한 모듈, NUL 로 끝나는 이름.
    let ok = match unsafe { GetProcAddress(module, s!("DwmSetWindowAttribute")) } {
        Some(p) => {
            // SAFETY: 서명은 문서(dwmapi.h)와 같은 ABI — 위 `DwmSetWindowAttributeFn`.
            let f = unsafe { std::mem::transmute::<unsafe extern "system" fn() -> isize, DwmSetWindowAttributeFn>(p) };
            let on: i32 = i32::from(dark); // BOOL — 4바이트(TRUE = 어두운 창 틀, FALSE = 늘 밝게)
            // SAFETY: hwnd 는 이 스레드가 만든 살아 있는 창, on 은 호출 동안 살아 있는 4바이트 BOOL.
            let hr = unsafe { f(hwnd, DWMWA_USE_IMMERSIVE_DARK_MODE, (&raw const on).cast(), 4) };
            hr >= 0
        }
        None => false,
    };
    // SAFETY: 위에서 얻은 모듈. 이미 적재돼 있던 DLL 이면 참조 수만 줄어든다.
    let _ = unsafe { FreeLibrary(module) };
    ok
}
