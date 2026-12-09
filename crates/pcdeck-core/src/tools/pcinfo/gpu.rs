//! GPU 목록 — DXGI 어댑터 열거(읽기만, 관리자 불필요). 앱 시작 때 `dxgi.dll` 이 따라 올라오지 않도록 **필요한 때만** 시스템 폴더에서
//! 적재하고 `CreateDXGIFactory1` 을 `GetProcAddress` 로 찾는다(`calendar/tz.rs`·`protect/camera.rs` 와 같은 방식 — windows 바인딩을 직접
//! 부르면 가져오기 표에 올라 프로세스가 시작할 때부터 적재된다).
//!
//! ## 근거 (learn.microsoft.com, 구현 전 대조 — evidence 4)
//! - `nf-dxgi-createdxgifactory1`: `HRESULT CreateDXGIFactory1(REFIID riid, void **ppFactory)` — riid 는 `IDXGIFactory1` 의 IID, 성공 `S_OK`.
//! - `nf-dxgi-idxgifactory1-enumadapters1`: 어댑터 번호가 개수 이상이면 `DXGI_ERROR_NOT_FOUND` — 이것이 열거의 끝이다.
//! - `ns-dxgi-dxgi_adapter_desc1`: `Description[128]`(WCHAR)·`DedicatedVideoMemory`(SIZE_T)·`Flags`(UINT).
//! - `ne-dxgi-dxgi_adapter_flag`: `DXGI_ADAPTER_FLAG_SOFTWARE` = 2 "Specifies a software adapter" — 이 플래그가 선 어댑터("Microsoft Basic
//!   Render Driver" 등)는 GPU 가 아니므로 뺀다. `DXGI_ADAPTER_FLAG_REMOTE` 는 "Value always set to 0. This flag is reserved" 라 보지 않는다.
//!
//! 열거한 COM 개체는 안쪽 함수가 끝날 때 모두 놓인다. 모듈은 내리지 않는다(다른 곳의 이 DLL 사용을 흔들지 않고, 저장소의 다른 동적
//! 적재도 같다 — 크기는 작고 이 화면을 열 때만 올라온다).

use super::model::{LIST_MAX, RawGpu};
use std::ffi::c_void;
use windows::Win32::Foundation::HMODULE;
use windows::Win32::Graphics::Dxgi::{DXGI_ADAPTER_FLAG_SOFTWARE, IDXGIFactory1};
use windows::Win32::System::LibraryLoader::{GetProcAddress, LOAD_LIBRARY_SEARCH_SYSTEM32, LoadLibraryExW};
use windows::core::{GUID, HRESULT, Interface, s, w};

type CreateFactory1 = unsafe extern "system" fn(*const GUID, *mut *mut c_void) -> HRESULT;

/// 하드웨어 GPU 목록(소프트웨어 어댑터 제외). `dxgi.dll` 을 못 찾거나 공장을 못 만들면 `None`.
pub fn list() -> Option<Vec<RawGpu>> {
    // SAFETY: 시스템 폴더에서만 찾는다(DLL 바꿔치기 방지). 실패는 None.
    let module: HMODULE = unsafe { LoadLibraryExW(w!("dxgi.dll"), None, LOAD_LIBRARY_SEARCH_SYSTEM32) }.ok()?;
    // SAFETY: 유효한 모듈, NUL 로 끝나는 이름.
    let create = unsafe { GetProcAddress(module, s!("CreateDXGIFactory1")) }?;
    // SAFETY: 문서 서명 `HRESULT CreateDXGIFactory1(REFIID, void**)` 과 같은 ABI(extern "system").
    let create = unsafe { std::mem::transmute::<unsafe extern "system" fn() -> isize, CreateFactory1>(create) };
    enumerate(create)
}

fn enumerate(create: CreateFactory1) -> Option<Vec<RawGpu>> {
    let mut raw: *mut c_void = std::ptr::null_mut();
    // SAFETY: riid 는 IDXGIFactory1 의 IID, 출력은 유효한 포인터 변수 하나.
    let hr = unsafe { create(&IDXGIFactory1::IID, &mut raw) };
    if hr.is_err() || raw.is_null() {
        return None;
    }
    // SAFETY: 성공한 CreateDXGIFactory1 이 준 IDXGIFactory1 포인터(참조 하나를 이 값이 넘겨받는다).
    let factory = unsafe { IDXGIFactory1::from_raw(raw) };
    let mut gpus = Vec::new();
    let mut seen: Vec<(u32, u32, u32, u32)> = Vec::new();
    for index in 0..u32::try_from(LIST_MAX).unwrap_or(32) {
        // SAFETY: 살아 있는 공장에 대한 읽기 호출.
        // (`DXGI_ERROR_NOT_FOUND` = 열거의 끝, 다른 오류도 더 읽을 수 없으니 같이 끝낸다 — 이미 모은 목록은 그대로 돌려준다)
        let Ok(adapter) = (unsafe { factory.EnumAdapters1(index) }) else { break };
        // SAFETY: 살아 있는 어댑터에 대한 읽기 호출.
        let Ok(desc) = (unsafe { adapter.GetDesc1() }) else { continue };
        if desc.Flags & u32::try_from(DXGI_ADAPTER_FLAG_SOFTWARE.0).unwrap_or(2) != 0 {
            continue;
        }
        // 같은 하드웨어가 어댑터 개체(LUID)만 달리해 여러 번 나오는 PC 가 있다(이 PC 실측: Iris Xe 하나가 세 번 — 가상 디스플레이 계열). 같은 장치
        // 번호(제조사·장치·하위 시스템·개정)는 한 개로 센다 — 작업 관리자가 GPU 하나로 보이는 것과 같다. 한계: 완전히 같은 카드 둘(같은 모델
        // 2장)도 한 줄로 합쳐진다(DXGI 어댑터 설명에는 버스 위치가 없어 구별할 수 없다).
        let identity = (desc.VendorId, desc.DeviceId, desc.SubSysId, desc.Revision);
        if seen.contains(&identity) {
            continue;
        }
        seen.push(identity);
        let end = desc.Description.iter().position(|&c| c == 0).unwrap_or(desc.Description.len());
        let name = String::from_utf16_lossy(&desc.Description[..end]);
        gpus.push(RawGpu { name, vram_bytes: u64::try_from(desc.DedicatedVideoMemory).ok() });
    }
    Some(gpus)
}
