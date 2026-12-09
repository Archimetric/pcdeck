//! ⓑ 오디오 판정 — WASAPI 세션 열거 (U-41, 외부 부품 없이 `windows` 크레이트만).
//!
//! 공식 문서 대조 (2026-11-09, MicrosoftDocs/sdk-api 원문 — `evidence` 는 R2-T1 보고):
//! 1. `IMMDeviceEnumerator::EnumAudioEndpoints(eAll, DEVICE_STATE_ACTIVE)` — "If the caller specifies
//!    eAll, the method includes both rendering and capture endpoints". 장치마다
//!    `IMMEndpoint::GetDataFlow` 로 재생(eRender)/캡처(eCapture)를 가른다.
//! 2. `IMMDevice::Activate(IAudioSessionManager2)` → `GetSessionEnumerator` — "The session manager
//!    maintains a collection of audio sessions that are active on the audio device". 문서 주의: 열거기는
//!    알림으로 새로 생긴 세션을 모를 수 있다 → 판정할 때마다 새로 연다(캐시하지 않는다).
//! 3. `IAudioSessionControl::GetState` / `AudioSessionState`: Inactive = "contains at least one stream,
//!    but none ... is currently running", Active = "At least one of the streams ... is running",
//!    Expired = "contains no streams".
//! 4. `IAudioSessionControl2::GetProcessId` — 세션의 프로세스 ID. 여러 프로세스에 걸친 세션은
//!    `AUDCLNT_S_NO_SINGLE_PROCESS`(성공 코드)로 "the initial identifier of the process that created
//!    the session" 을 준다 → 그 번호를 쓴다(자식·부모 판정이 나머지를 넓힌다).
//! 5. `IAudioSessionControl2::IsSystemSoundsSession` — S_OK = 시스템 소리 세션, S_FALSE = 아님.
//!    (R0 S-10: PowerShell 에서는 PreserveSig 를 안 주면 늘 참으로 보였다 — 여기서는 HRESULT 를 직접 비교.)
//!
//! 판정 규칙 (03 §3.3.1):
//! - **캡처**: 캡처 장치 쪽 세션이 Expired 가 아니면(= 캡처 스트림을 **연** 상태, 멈춤 포함) 그
//!   프로세스는 "오디오 녹음·캡처 중". 03 문구가 "캡처 세션을 연 프로세스" 이므로 Active 만이 아니다.
//!   마이크를 쓰는 앱은 공유 모드에서 이 세션으로 잡힌다(마이크 "사용 중"의 공식 경로 — U-42 보고).
//! - **재생**: 재생 장치 쪽 세션이 Active 일 때만 "소리를 내는 중" (03: "활성 오디오 재생 세션").
//! - 장치 하나라도 세션 관리자를 못 얻거나 열거가 실패하면 그 방향(캡처/재생) 전체가 `Failed`.
//!   단 열거 중 장치가 빠진 경우(`AUDCLNT_E_DEVICE_INVALIDATED`)는 그 장치를 건너뛴다(빠진 장치에는
//!   스트림이 없다).
//! - 오디오 장치 열거기 자체를 만들 수 없으면(오디오 구성 요소 없음) `Unavailable`.
//!
//! 한계 (숨기지 않음): 독점 모드 캡처, 재생 장치에서 하는 루프백 캡처(시스템 소리 녹음)는 캡처
//! 장치 쪽 세션으로 보이지 않는다. 루프백 녹화 앱은 재생 세션(①에서만 보호)으로만 보일 수 있다 —
//! 이름 목록(OBS·반디캠)과 사용자 추가 목록이 그 틈을 메운다.
//!
//! COM: 호출 스레드에서 `CoInitializeEx(MTA)` 를 하고 끝에 짝을 맞춰 `CoUninitialize` 한다.
//! [`super::capture`] 는 이 함수를 전용 스레드에서 부른다(화면 스레드의 COM 상태를 건드리지 않게).

use super::behavior::Probe;
use std::collections::BTreeSet;
use windows::Win32::Media::Audio::{
    AUDCLNT_E_DEVICE_INVALIDATED, AudioSessionStateActive, AudioSessionStateExpired, DEVICE_STATE_ACTIVE, EDataFlow,
    IAudioSessionControl2, IAudioSessionManager2, IMMDevice, IMMDeviceEnumerator, IMMEndpoint, MMDeviceEnumerator,
    eAll, eCapture, eRender,
};
use windows::Win32::System::Com::{CLSCTX_ALL, COINIT_MULTITHREADED, CoCreateInstance, CoInitializeEx, CoUninitialize};
use windows::core::{HRESULT, Interface};

const S_OK: HRESULT = HRESULT(0);

/// 오디오 판정 결과 (캡처, 재생).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct AudioProbe {
    pub capture: Probe,
    pub playback: Probe,
    /// 열거한 장치 수 (캡처, 재생) — 기록용
    pub endpoints: (u32, u32),
    /// 본 세션 수 (시스템 소리·Expired 제외) — 기록용
    pub sessions_seen: u32,
}

/// COM 초기화 짝 — 성공(S_OK·S_FALSE)했을 때만 `CoUninitialize`.
pub(crate) struct ComGuard(bool);

impl ComGuard {
    pub(crate) fn mta() -> ComGuard {
        // SAFETY: 예약 인자는 None. 이 스레드에서 한 번 부르고 drop 에서 짝을 맞춘다.
        let hr = unsafe { CoInitializeEx(None, COINIT_MULTITHREADED) };
        // RPC_E_CHANGED_MODE(다른 방식으로 이미 초기화) 이면 COM 은 쓸 수 있지만 짝 맞출 필요 없음.
        ComGuard(hr.is_ok())
    }
}

impl Drop for ComGuard {
    fn drop(&mut self) {
        if self.0 {
            // SAFETY: 성공한 CoInitializeEx 와 짝. 이 스레드의 COM 객체는 이 guard 보다 먼저 drop 된다.
            unsafe { CoUninitialize() };
        }
    }
}

fn hr_text(api: &str, e: &windows::core::Error) -> String {
    format!("{api} failed (0x{:08X})", e.code().0 as u32)
}

/// 지금 오디오 세션을 읽는다. 호출 스레드에서 COM(MTA)을 초기화한다.
pub fn probe() -> AudioProbe {
    let _com = ComGuard::mta();
    probe_inner()
}

fn probe_inner() -> AudioProbe {
    // SAFETY: 표준 COM 생성. 실패는 Result.
    let enumerator: IMMDeviceEnumerator = match unsafe { CoCreateInstance(&MMDeviceEnumerator, None, CLSCTX_ALL) } {
        Ok(e) => e,
        Err(e) => {
            let msg = hr_text("MMDeviceEnumerator create", &e);
            return AudioProbe {
                capture: Probe::Unavailable(msg.clone()),
                playback: Probe::Unavailable(msg),
                endpoints: (0, 0),
                sessions_seen: 0,
            };
        }
    };
    // SAFETY: 유효한 열거기, 상수 인자.
    let devices = match unsafe { enumerator.EnumAudioEndpoints(eAll, DEVICE_STATE_ACTIVE) } {
        Ok(d) => d,
        Err(e) => {
            let msg = hr_text("EnumAudioEndpoints", &e);
            return AudioProbe { capture: Probe::Failed(msg.clone()), playback: Probe::Failed(msg), endpoints: (0, 0), sessions_seen: 0 };
        }
    };
    // SAFETY: 유효한 컬렉션.
    let count = match unsafe { devices.GetCount() } {
        Ok(c) => c,
        Err(e) => {
            let msg = hr_text("IMMDeviceCollection::GetCount", &e);
            return AudioProbe { capture: Probe::Failed(msg.clone()), playback: Probe::Failed(msg), endpoints: (0, 0), sessions_seen: 0 };
        }
    };

    let mut capture: Result<BTreeSet<u32>, String> = Ok(BTreeSet::new());
    let mut playback: Result<BTreeSet<u32>, String> = Ok(BTreeSet::new());
    let mut endpoints = (0u32, 0u32);
    let mut sessions_seen = 0u32;

    for i in 0..count {
        // SAFETY: i < count.
        let device = match unsafe { devices.Item(i) } {
            Ok(d) => d,
            Err(e) => {
                // 어느 방향 장치인지 모르므로 두 방향 모두 실패.
                let msg = hr_text("IMMDeviceCollection::Item", &e);
                capture = Err(msg.clone());
                playback = Err(msg);
                continue;
            }
        };
        let flow = match data_flow(&device) {
            Ok(f) => f,
            Err(msg) => {
                capture = Err(msg.clone());
                playback = Err(msg);
                continue;
            }
        };
        let is_capture = flow == eCapture;
        if is_capture {
            endpoints.0 += 1;
        } else if flow == eRender {
            endpoints.1 += 1;
        }
        let slot = if is_capture { &mut capture } else { &mut playback };
        match device_sessions(&device, is_capture) {
            Ok(DeviceSessions::Gone) => {}
            Ok(DeviceSessions::Pids { pids, seen }) => {
                sessions_seen += seen;
                if let Ok(set) = slot {
                    set.extend(pids);
                }
            }
            Err(msg) => *slot = Err(msg),
        }
    }

    AudioProbe { capture: to_probe(capture), playback: to_probe(playback), endpoints, sessions_seen }
}

fn to_probe(r: Result<BTreeSet<u32>, String>) -> Probe {
    match r {
        Ok(s) => Probe::Ok(s),
        Err(m) => Probe::Failed(m),
    }
}

fn data_flow(device: &IMMDevice) -> Result<EDataFlow, String> {
    let ep: IMMEndpoint = device.cast().map_err(|e| hr_text("IMMEndpoint cast", &e))?;
    // SAFETY: 유효한 끝점.
    unsafe { ep.GetDataFlow() }.map_err(|e| hr_text("IMMEndpoint::GetDataFlow", &e))
}

enum DeviceSessions {
    /// 열거 도중 장치가 빠짐
    Gone,
    Pids { pids: Vec<u32>, seen: u32 },
}

fn device_sessions(device: &IMMDevice, is_capture: bool) -> Result<DeviceSessions, String> {
    // SAFETY: 활성화 인자 없음(None).
    let manager: IAudioSessionManager2 = match unsafe { device.Activate(CLSCTX_ALL, None) } {
        Ok(m) => m,
        Err(e) if e.code() == AUDCLNT_E_DEVICE_INVALIDATED => return Ok(DeviceSessions::Gone),
        Err(e) => return Err(hr_text("IMMDevice::Activate(IAudioSessionManager2)", &e)),
    };
    // SAFETY: 유효한 관리자.
    let sessions = match unsafe { manager.GetSessionEnumerator() } {
        Ok(s) => s,
        Err(e) if e.code() == AUDCLNT_E_DEVICE_INVALIDATED => return Ok(DeviceSessions::Gone),
        Err(e) => return Err(hr_text("GetSessionEnumerator", &e)),
    };
    // SAFETY: 유효한 열거기.
    let n = unsafe { sessions.GetCount() }.map_err(|e| hr_text("IAudioSessionEnumerator::GetCount", &e))?;
    let mut pids = Vec::new();
    let mut seen = 0u32;
    for i in 0..n {
        // SAFETY: i < n.
        let control = unsafe { sessions.GetSession(i) }.map_err(|e| hr_text("IAudioSessionEnumerator::GetSession", &e))?;
        // SAFETY: 유효한 세션.
        let state = unsafe { control.GetState() }.map_err(|e| hr_text("IAudioSessionControl::GetState", &e))?;
        if state == AudioSessionStateExpired {
            continue;
        }
        let control2: IAudioSessionControl2 = control.cast().map_err(|e| hr_text("IAudioSessionControl2 cast", &e))?;
        // SAFETY: 유효한 세션. 반환 HRESULT 를 직접 비교(S_OK = 시스템 소리).
        if unsafe { control2.IsSystemSoundsSession() } == S_OK {
            continue;
        }
        // SAFETY: 유효한 세션. AUDCLNT_S_NO_SINGLE_PROCESS 는 성공 코드라 Ok(처음 만든 프로세스).
        let pid = match unsafe { control2.GetProcessId() } {
            Ok(p) => p,
            Err(e) if e.code() == AUDCLNT_E_DEVICE_INVALIDATED => continue,
            Err(e) => return Err(hr_text("IAudioSessionControl2::GetProcessId", &e)),
        };
        seen += 1;
        if pid == 0 {
            continue;
        }
        let counts = if is_capture { true } else { state == AudioSessionStateActive };
        if counts {
            pids.push(pid);
        }
    }
    Ok(DeviceSessions::Pids { pids, seen })
}
