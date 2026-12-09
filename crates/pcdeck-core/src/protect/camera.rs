//! ⓑ 카메라 "지금 사용 중" — Media Foundation 센서 활동 모니터 (U-42 의 공식 경로).
//!
//! 공식 문서 대조 (2026-11-09, MicrosoftDocs/sdk-api 원문, mfidl.h):
//! - `MFCreateSensorActivityMonitor(pCallback, ppActivityMonitor)` (Mfsensorgroup) — 보고는
//!   `IMFSensorActivitiesReportCallback::OnActivitiesReport` 로 "Raised by the media pipeline when a new
//!   IMFSensorActivitiesReport is available".
//! - `IMFSensorActivityMonitor::Start` / `Stop`.
//! - `IMFSensorActivitiesReport::GetCount`·`GetActivityReport` → `IMFSensorActivityReport::GetProcessCount`·
//!   `GetProcessActivity` → `IMFSensorProcessActivity::GetProcessId`(Win10 1703+, desktop apps) ·
//!   `GetStreamingState` "whether the sensor is currently streaming".
//! - 문서 예제의 주의: "the callback can be called multiple times and may not contain any reports".
//!
//! 판정 규칙: 대기 시간 안에 받은 보고들에서 `GetStreamingState = TRUE` 인 프로세스를 모은다(합집합 —
//! 넓게 보호). 대기 시간 안에 보고가 하나도 없으면 "지금 스트리밍 중인 카메라 없음" 으로 본다 —
//! 문서 예제도 같은 방식이다(보고가 와야 "사용 중"). 이 가정은 이 PC 실측으로 확인했다(R2-T1 보고).
//!
//! **동적 적재**: `mfsensorgroup.dll` 은 미디어 구성 요소가 없는 Windows N 에는 없다. 정적으로 가져오면
//! pcdeck 자체가 시작하지 못하므로 `LoadLibraryExW(시스템 폴더만)` + `GetProcAddress` 로 찾고,
//! 없으면 이 갈래는 `Unavailable`(F-18.10 경고 고정) 이다. 적재한 DLL 은 내려놓지 않는다(MF 작업
//! 스레드가 콜백을 늦게 부를 수 있어서).
//!
//! **화면 캡처 중**(F-18.2 문구)은 공식 조회 경로를 찾지 못했고 03 §3.3.1 표에도 행이 없다 — 보고.

use super::audio::ComGuard;
use super::behavior::Probe;
use std::collections::BTreeSet;
use std::ffi::c_void;
use std::sync::{Arc, Condvar, Mutex};
use std::time::{Duration, Instant};
use std::sync::atomic::{AtomicU32, Ordering};
use windows::Win32::Foundation::{E_NOINTERFACE, E_POINTER};
use windows::Win32::Media::MediaFoundation::{
    IMFSensorActivitiesReport, IMFSensorActivitiesReportCallback, IMFSensorActivitiesReportCallback_Vtbl,
    IMFSensorActivityMonitor,
};
use windows::Win32::System::LibraryLoader::{GetProcAddress, LOAD_LIBRARY_SEARCH_SYSTEM32, LoadLibraryExW};
use windows::core::{GUID, HRESULT, IUnknown, IUnknown_Vtbl, Interface, s, w};

type CreateMonitorFn = unsafe extern "system" fn(*mut c_void, *mut *mut c_void) -> HRESULT;

#[derive(Default)]
struct Shared {
    callbacks: u32,
    reports: u32,
    streaming: BTreeSet<u32>,
    error: Option<String>,
}

type SharedState = Arc<(Mutex<Shared>, Condvar)>;

// ---- 콜백 COM 객체 (직접 구현) ----
//
// `windows::core::implement` 매크로는 `::windows_core` 크레이트를 직접 의존성으로 요구한다(새 의존성
// 항목). 그래서 IUnknown 3개 + OnActivitiesReport 1개짜리 vtable 을 손으로 만든다. 규칙은 COM 그대로:
// 참조 수는 원자적, QueryInterface 는 IUnknown·IMFSensorActivitiesReportCallback 두 IID 만, 마지막
// Release 에서 Box 를 푼다. 콜백 안에서는 패닉하지 않는다(extern "system" 밖으로 못 나감).

#[repr(C)]
struct CallbackObject {
    vtbl: *const IMFSensorActivitiesReportCallback_Vtbl,
    refs: AtomicU32,
    shared: SharedState,
}

static CALLBACK_VTBL: IMFSensorActivitiesReportCallback_Vtbl = IMFSensorActivitiesReportCallback_Vtbl {
    base__: IUnknown_Vtbl { QueryInterface: cb_query_interface, AddRef: cb_add_ref, Release: cb_release },
    OnActivitiesReport: cb_on_activities_report,
};

unsafe extern "system" fn cb_query_interface(this: *mut c_void, iid: *const GUID, out: *mut *mut c_void) -> HRESULT {
    if out.is_null() || iid.is_null() {
        return E_POINTER;
    }
    // SAFETY: 호출자(COM)가 유효한 IID 포인터와 출력 자리를 준다.
    unsafe {
        if *iid == IUnknown::IID || *iid == IMFSensorActivitiesReportCallback::IID {
            cb_add_ref(this);
            *out = this;
            HRESULT(0)
        } else {
            *out = std::ptr::null_mut();
            E_NOINTERFACE
        }
    }
}

unsafe extern "system" fn cb_add_ref(this: *mut c_void) -> u32 {
    // SAFETY: this 는 살아 있는 CallbackObject (참조를 가진 쪽만 부른다).
    let obj = unsafe { &*(this as *const CallbackObject) };
    obj.refs.fetch_add(1, Ordering::Relaxed) + 1
}

unsafe extern "system" fn cb_release(this: *mut c_void) -> u32 {
    // SAFETY: 위와 같다.
    let left = unsafe { &*(this as *const CallbackObject) }.refs.fetch_sub(1, Ordering::AcqRel) - 1;
    if left == 0 {
        // SAFETY: 마지막 참조 — Box::into_raw 로 만든 그 포인터를 한 번만 되돌린다.
        drop(unsafe { Box::from_raw(this as *mut CallbackObject) });
    }
    left
}

unsafe extern "system" fn cb_on_activities_report(this: *mut c_void, report: *mut c_void) -> HRESULT {
    // SAFETY: this 는 살아 있는 CallbackObject, report 는 호출 동안 유효한 빌린 인터페이스 포인터.
    let obj = unsafe { &*(this as *const CallbackObject) };
    let Some(report) = (unsafe { IMFSensorActivitiesReport::from_raw_borrowed(&report) }) else { return E_POINTER };
    let result = read_report(report);
    let (lock, cv) = &*obj.shared;
    if let Ok(mut s) = lock.lock() {
        s.callbacks += 1;
        match result {
            Ok((n, pids)) => {
                s.reports += n;
                s.streaming.extend(pids);
            }
            Err(e) => s.error = Some(e),
        }
    }
    cv.notify_all();
    HRESULT(0)
}

fn new_callback(shared: SharedState) -> IMFSensorActivitiesReportCallback {
    let raw = Box::into_raw(Box::new(CallbackObject { vtbl: &CALLBACK_VTBL, refs: AtomicU32::new(1), shared }));
    // SAFETY: 참조 수 1 인 올바른 COM 객체 — 이 값이 drop 될 때 Release 한다.
    unsafe { IMFSensorActivitiesReportCallback::from_raw(raw as *mut c_void) }
}

/// 보고 하나 → (센서 보고 수, 스트리밍 중인 프로세스들).
fn read_report(report: &IMFSensorActivitiesReport) -> Result<(u32, Vec<u32>), String> {
    let e = |api: &str, err: windows::core::Error| format!("{api} failed (0x{:08X})", err.code().0 as u32);
    // SAFETY: 콜백이 받은 유효한 보고.
    let count = unsafe { report.GetCount() }.map_err(|x| e("IMFSensorActivitiesReport::GetCount", x))?;
    let mut pids = Vec::new();
    for i in 0..count {
        // SAFETY: i < count.
        let activity = unsafe { report.GetActivityReport(i) }.map_err(|x| e("GetActivityReport", x))?;
        // SAFETY: 유효한 센서 보고.
        let n = unsafe { activity.GetProcessCount() }.map_err(|x| e("GetProcessCount", x))?;
        for j in 0..n {
            // SAFETY: j < n.
            let p = unsafe { activity.GetProcessActivity(j) }.map_err(|x| e("GetProcessActivity", x))?;
            // SAFETY: 유효한 프로세스 활동.
            let streaming = unsafe { p.GetStreamingState() }.map_err(|x| e("GetStreamingState", x))?;
            if streaming.as_bool() {
                // SAFETY: 위와 같다.
                pids.push(unsafe { p.GetProcessId() }.map_err(|x| e("IMFSensorProcessActivity::GetProcessId", x))?);
            }
        }
    }
    Ok((count, pids))
}

/// 카메라 판정 결과 + 기록용 수치.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CameraProbe {
    pub probe: Probe,
    /// 대기 동안 받은 콜백 수 / 센서 보고 수
    pub callbacks: u32,
    pub reports: u32,
    /// 모니터 시작부터 첫 콜백까지 (마이크로초) — 대기 시간 기본값 근거
    pub first_callback_us: Option<u64>,
}

type StartupFn = unsafe extern "system" fn(u32, u32) -> HRESULT;
type ShutdownFn = unsafe extern "system" fn() -> HRESULT;

/// mfapi.h `MF_VERSION` (= MF_SDK_VERSION 0x0002 << 16 | MF_API_VERSION 0x0070) / `MFSTARTUP_LITE`
/// (소켓 초기화 안 함). windows 크레이트 상수와 같은 값 — 이 기능을 쓰려고 MF 함수를 정적으로
/// 가져오지 않도록 여기 숫자로 둔다.
const MF_VERSION: u32 = 0x0002_0070;
const MFSTARTUP_LITE: u32 = 1;

struct MfFns {
    create: CreateMonitorFn,
    startup: StartupFn,
    shutdown: ShutdownFn,
}

fn load_proc(dll: windows::core::PCWSTR, name: windows::core::PCSTR) -> Option<unsafe extern "system" fn() -> isize> {
    // SAFETY: 시스템 폴더에서만 찾는다(DLL 바꿔치기 방지). 실패는 None.
    let module = unsafe { LoadLibraryExW(dll, None, LOAD_LIBRARY_SEARCH_SYSTEM32) }.ok()?;
    // SAFETY: 유효한 모듈, NUL 로 끝나는 이름.
    unsafe { GetProcAddress(module, name) }
}

fn load_fns() -> Option<MfFns> {
    let create = load_proc(w!("mfsensorgroup.dll"), s!("MFCreateSensorActivityMonitor"))?;
    let startup = load_proc(w!("mfplat.dll"), s!("MFStartup"))?;
    let shutdown = load_proc(w!("mfplat.dll"), s!("MFShutdown"))?;
    // SAFETY: 각 서명은 문서(mfidl.h·mfapi.h)와 같은 ABI —
    // HRESULT MFCreateSensorActivityMonitor(IMFSensorActivitiesReportCallback*, IMFSensorActivityMonitor**),
    // HRESULT MFStartup(ULONG Version, DWORD dwFlags), HRESULT MFShutdown().
    unsafe {
        Some(MfFns {
            create: std::mem::transmute::<unsafe extern "system" fn() -> isize, CreateMonitorFn>(create),
            startup: std::mem::transmute::<unsafe extern "system" fn() -> isize, StartupFn>(startup),
            shutdown: std::mem::transmute::<unsafe extern "system" fn() -> isize, ShutdownFn>(shutdown),
        })
    }
}

/// `MFStartup` 짝 — 문서: "call MFShutdown once for every previous call to MFStartup".
struct MfGuard(ShutdownFn);

impl Drop for MfGuard {
    fn drop(&mut self) {
        // SAFETY: 성공한 MFStartup 과 짝. 이 스레드는 MF 작업 큐 스레드가 아니다(문서 금지 사항).
        let _ = unsafe { (self.0)() };
    }
}

/// 카메라를 지금 스트리밍 중인 프로세스. `wait` 동안 보고를 기다린다(보고가 오면 조금 더 기다려
/// 이어지는 보고까지 모은다). 호출 스레드에서 COM(MTA)·Media Foundation 을 초기화하고 짝을 맞춘다.
///
/// 공식 문서 대조 추가 (mfapi.h `MFStartup`): "An application must call this function before using Media
/// Foundation" — 부르지 않으면 모니터 생성이 `MF_E_SHUTDOWN`(0xC00D3E85)으로 실패한다(이 PC 실측).
/// 반환 `E_NOTIMPL`("media components are not present") / `MF_E_DISABLED_IN_SAFEMODE` 는 `Unavailable`.
pub fn probe(wait: Duration) -> CameraProbe {
    let _com = ComGuard::mta();
    let Some(fns) = load_fns() else {
        return CameraProbe { probe: Probe::Unavailable("mfsensorgroup.dll/mfplat.dll missing".into()), callbacks: 0, reports: 0, first_callback_us: None };
    };
    // SAFETY: 문서 서명대로 상수 인자.
    let hr = unsafe { (fns.startup)(MF_VERSION, MFSTARTUP_LITE) };
    if hr.is_err() {
        const E_NOTIMPL: u32 = 0x8000_4001;
        const MF_E_DISABLED_IN_SAFEMODE: u32 = 0xC00D_36EF;
        let code = hr.0 as u32;
        let msg = format!("MFStartup failed (0x{code:08X})");
        let probe = if code == E_NOTIMPL || code == MF_E_DISABLED_IN_SAFEMODE { Probe::Unavailable(msg) } else { Probe::Failed(msg) };
        return CameraProbe { probe, callbacks: 0, reports: 0, first_callback_us: None };
    }
    let _mf = MfGuard(fns.shutdown);
    let create = fns.create;
    let shared: SharedState = Arc::new((Mutex::new(Shared::default()), Condvar::new()));
    let callback = new_callback(shared.clone());
    let mut raw: *mut c_void = std::ptr::null_mut();
    // SAFETY: 콜백은 살아 있는 COM 객체(모니터가 AddRef), raw 는 출력 자리.
    let hr = unsafe { create(callback.as_raw(), &mut raw) };
    if hr.is_err() || raw.is_null() {
        return CameraProbe {
            probe: Probe::Failed(format!("MFCreateSensorActivityMonitor failed (0x{:08X})", hr.0 as u32)),
            callbacks: 0,
            reports: 0,
            first_callback_us: None,
        };
    }
    // SAFETY: 성공한 생성 함수가 참조 하나를 넘겨준 IMFSensorActivityMonitor 포인터.
    let monitor = unsafe { IMFSensorActivityMonitor::from_raw(raw) };
    // SAFETY: 유효한 모니터.
    if let Err(e) = unsafe { monitor.Start() } {
        return CameraProbe {
            probe: Probe::Failed(format!("IMFSensorActivityMonitor::Start failed (0x{:08X})", e.code().0 as u32)),
            callbacks: 0,
            reports: 0,
            first_callback_us: None,
        };
    }

    let started = Instant::now();
    let deadline = started + wait;
    let (lock, cv) = &*shared;
    let mut first_callback_at: Option<Instant> = None;
    if let Ok(mut guard) = lock.lock() {
        loop {
            let now = Instant::now();
            if guard.callbacks > 0 && first_callback_at.is_none() {
                first_callback_at = Some(now);
            }
            // 첫 콜백 뒤 SETTLE 만큼 더 모은다(장치별 보고가 나뉘어 올 수 있음 — 이 PC 실측: 쉬는 상태에서도
            // 보고 0개짜리 콜백이 2번 온다).
            let stop_at = first_callback_at.map(|t| (t + SETTLE).min(deadline)).unwrap_or(deadline);
            if now >= stop_at {
                break;
            }
            match cv.wait_timeout(guard, stop_at - now) {
                Ok((g, _)) => guard = g,
                Err(_) => {
                    // 콜백 스레드가 잠금 중 패닉 — 판정 실패
                    // SAFETY: 유효한 모니터.
                    let _ = unsafe { monitor.Stop() };
                    return CameraProbe { probe: Probe::Failed("lock poisoned".into()), callbacks: 0, reports: 0, first_callback_us: None };
                }
            }
        }
    }
    // SAFETY: 유효한 모니터. Stop 실패는 판정 결과를 바꾸지 않는다.
    let _ = unsafe { monitor.Stop() };
    drop(monitor);

    let Ok(s) = lock.lock() else {
        return CameraProbe { probe: Probe::Failed("lock poisoned".into()), callbacks: 0, reports: 0, first_callback_us: None };
    };
    let probe = match &s.error {
        Some(e) => Probe::Failed(e.clone()),
        // 모니터가 시작됐는데 대기 시간 안에 콜백이 한 번도 없으면 "아무도 안 씀" 과 "아직 모름" 을
        // 가를 수 없다 → 판정 실패(보호).
        None if s.callbacks == 0 => Probe::Failed(format!("no camera activity report (within {} ms)", wait.as_millis())),
        None => Probe::Ok(s.streaming.clone()),
    };
    let first_callback_us = first_callback_at.map(|t| u64::try_from((t - started).as_micros()).unwrap_or(u64::MAX));
    CameraProbe { probe, callbacks: s.callbacks, reports: s.reports, first_callback_us }
}

/// 첫 콜백 뒤 더 기다리는 시간.
const SETTLE: Duration = Duration::from_millis(100);
