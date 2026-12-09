//! 막대를 놓을 모니터 (F-13.1 `[R7 S6]`) — 지금 연결된 모니터 목록과 설정 값 `bar_monitor` 에 맞는 모니터 고르기.
//!
//! - 모니터 이름 = GDI 장치 이름 `\\.\DISPLAY<n>`(`GetMonitorInfoW` + `MONITORINFOEXW.szDevice`). Windows 가 붙이는 번호라 사용자
//!   고유 값이 없다. 목록 순서·위치로 가리키지 않는다(배치를 바꾸면 다른 모니터가 된다).
//! - 고른 모니터가 없으면 주 모니터([`pick`] — 설정 값은 그대로 둔다: 모니터가 돌아오면 다음 배치에서 그리로 간다).
//! - 가상 디스플레이 판정은 대시보드 목록에서 숨길 때만 쓴다([`is_virtual`] — 막대 배치에는 쓰지 않는다).
//!
//! `[문서 대조]`(learn.microsoft.com): `EnumDisplayMonitors`(콜백이 TRUE 를 돌려주면 계속), `GetMonitorInfoW` 에 `MONITORINFOEXW`
//! (cbSize = MONITORINFOEXW 크기 → szDevice 를 채움, dwFlags `MONITORINFOF_PRIMARY`), `EnumDisplayDevicesW(NULL, i)` = 어댑터 i
//! (DeviceName = `\\.\DISPLAYn`, DeviceString = 어댑터 이름, StateFlags `DISPLAY_DEVICE_MIRRORING_DRIVER` = 원격 등을 위한 가짜 장치,
//! DeviceID 는 "Not used" 라 쓰지 않음), `QueryDisplayConfig(QDC_ONLY_ACTIVE_PATHS)` + `DisplayConfigGetDeviceInfo(GET_SOURCE_NAME)` =
//! 활성 경로의 출력 방식·원본 장치 이름(`DISPLAYCONFIG_OUTPUT_TECHNOLOGY_INDIRECT_VIRTUAL` = 17 — 가상 간접 디스플레이).

use crate::win;
use windows::Win32::Devices::Display::{
    DISPLAYCONFIG_DEVICE_INFO_GET_SOURCE_NAME, DISPLAYCONFIG_MODE_INFO, DISPLAYCONFIG_OUTPUT_TECHNOLOGY_INDIRECT_VIRTUAL,
    DISPLAYCONFIG_PATH_INFO, DISPLAYCONFIG_SOURCE_DEVICE_NAME, DisplayConfigGetDeviceInfo, GetDisplayConfigBufferSizes,
    QDC_ONLY_ACTIVE_PATHS, QueryDisplayConfig,
};
use windows::Win32::Foundation::{ERROR_SUCCESS, LPARAM, RECT};
use windows::Win32::Graphics::Gdi::{
    DISPLAY_DEVICE_MIRRORING_DRIVER, DISPLAY_DEVICEW, EnumDisplayDevicesW, EnumDisplayMonitors, GetMonitorInfoW, HDC, HMONITOR,
    MONITORINFO, MONITORINFOEXW,
};
use windows::Win32::UI::WindowsAndMessaging::MONITORINFOF_PRIMARY;
use windows::core::{BOOL, PCWSTR};

pub use pcdeck_core::settings::defs::BAR_MONITOR_PRIMARY as PRIMARY;

/// 지금 연결된 모니터 하나.
#[derive(Clone, Debug, PartialEq)]
pub struct Monitor {
    pub hmon: HMONITOR,
    /// `\\.\DISPLAY<n>`
    pub device: String,
    /// 모니터 전체 사각형 (물리 px, 화면 좌표)
    pub rect: RECT,
    /// 작업 영역 (작업 표시줄·AppBar 를 뺀 곳)
    pub work: RECT,
    pub primary: bool,
    /// 가상 디스플레이로 보인다 ([`is_virtual`] — 목록 숨기기용)
    pub is_virtual: bool,
    /// `EnumDisplayMonitors` 순서 번호 (`hit_test_failed.monitor_index`)
    pub index: usize,
}

/// `\\.\DISPLAY12` → 12 (설정 탭 "디스플레이 12"). 모양이 다르면 None.
pub fn device_number(device: &str) -> Option<u32> {
    device.strip_prefix("\\\\.\\DISPLAY").and_then(|n| n.parse().ok())
}

/// 어댑터 이름에 이 글자가 들어 있으면 가상으로 본다(대소문자 무시 — 휴리스틱, 03 F-13 `[R7 S6]`).
pub const VIRTUAL_NAME_HINTS: &[&str] = &["virtual", "sharing monitor", "remote display", "parsec", "spacedesk", "indirect display"];

/// 가상 디스플레이인가 (순수 판정). `indirect_virtual` = 활성 경로 출력 방식이 INDIRECT_VIRTUAL, `mirroring` = 미러링 드라이버,
/// `adapter` = `EnumDisplayDevicesW` 의 DeviceString.
pub fn is_virtual(indirect_virtual: bool, mirroring: bool, adapter: &str) -> bool {
    let lower = adapter.to_lowercase();
    indirect_virtual || mirroring || VIRTUAL_NAME_HINTS.iter().any(|h| lower.contains(h))
}

/// 설정 값에 맞는 모니터 고르기 (순수). `entries` = (장치 이름, 주 모니터인가) — 목록 순서.
/// 반환 = (고른 번호, 주 모니터로 대신했는가). `wanted` 가 `primary` 면 대신한 것이 아니다. 목록이 비면 None.
/// 주 모니터 표시가 하나도 없으면(읽기 실패) 첫 모니터를 주 모니터로 본다.
pub fn pick(entries: &[(&str, bool)], wanted: &str) -> Option<(usize, bool)> {
    if entries.is_empty() {
        return None;
    }
    let primary = entries.iter().position(|(_, p)| *p).unwrap_or(0);
    if wanted == PRIMARY {
        return Some((primary, false));
    }
    match entries.iter().position(|(d, _)| d.eq_ignore_ascii_case(wanted)) {
        Some(i) => Some((i, false)),
        None => Some((primary, true)),
    }
}

/// 이 모니터를 실제로 쓴 결과의 ack 값 — 고른 값 그대로 썼으면 그 값, 대신했으면 `primary`.
pub fn effective_value(wanted: &str, fell_back: bool) -> String {
    if fell_back || wanted == PRIMARY { PRIMARY.to_owned() } else { wanted.to_owned() }
}

/// 지금 연결된 모니터 (Win32). 하나도 못 읽으면 빈 목록.
pub fn list() -> Vec<Monitor> {
    let mut handles: Vec<HMONITOR> = Vec::new();
    unsafe extern "system" fn collect(h: HMONITOR, _: HDC, _: *mut RECT, data: LPARAM) -> BOOL {
        // SAFETY: data 는 아래 `list` 의 `&mut Vec<HMONITOR>` (EnumDisplayMonitors 가 돌아오기 전까지만 쓴다)
        let v = unsafe { &mut *(data.0 as *mut Vec<HMONITOR>) };
        v.push(h);
        BOOL(1)
    }
    unsafe {
        let _ = EnumDisplayMonitors(None, None, Some(collect), LPARAM(&mut handles as *mut Vec<HMONITOR> as isize));
    }
    let virtual_sources = indirect_virtual_sources();
    let adapters = adapters();
    let mut out = Vec::with_capacity(handles.len());
    for h in handles {
        let mut mi = MONITORINFOEXW {
            monitorInfo: MONITORINFO { cbSize: std::mem::size_of::<MONITORINFOEXW>() as u32, ..Default::default() },
            ..Default::default()
        };
        if !unsafe { GetMonitorInfoW(h, &mut mi as *mut MONITORINFOEXW as *mut MONITORINFO) }.as_bool() {
            continue;
        }
        let device = wide_to_string(&mi.szDevice);
        let (adapter, mirroring) =
            adapters.iter().find(|(name, _, _)| name.eq_ignore_ascii_case(&device)).map(|(_, s, m)| (s.as_str(), *m)).unwrap_or(("", false));
        let indirect = virtual_sources.iter().any(|s| s.eq_ignore_ascii_case(&device));
        out.push(Monitor {
            hmon: h,
            is_virtual: is_virtual(indirect, mirroring, adapter),
            device,
            rect: mi.monitorInfo.rcMonitor,
            work: mi.monitorInfo.rcWork,
            primary: mi.monitorInfo.dwFlags & MONITORINFOF_PRIMARY != 0,
            index: out.len(),
        });
    }
    out
}

/// 설정 값으로 고른 모니터와 "주 모니터로 대신했는가". 목록을 못 읽으면 주 모니터 핸들 하나로 만든다.
pub fn choose(wanted: &str) -> (Monitor, bool) {
    let all = list();
    let entries: Vec<(&str, bool)> = all.iter().map(|m| (m.device.as_str(), m.primary)).collect();
    if let Some((i, fell_back)) = pick(&entries, wanted) {
        return (all[i].clone(), fell_back);
    }
    let h = win::primary_monitor();
    let (rect, work) = win::monitor_info(h).unwrap_or_default();
    (Monitor { hmon: h, device: String::new(), rect, work, primary: true, is_virtual: false, index: 0 }, wanted != PRIMARY)
}

/// 시험·기록용 한 줄: `\\.\DISPLAY1:0,0,1920,1080:primary …`
pub fn describe(list: &[Monitor]) -> String {
    list.iter()
        .map(|m| {
            format!(
                "{}#{}:{}{}{}",
                m.device,
                m.index,
                win::rect_str(&m.rect).replace(' ', "_"),
                if m.primary { ":primary" } else { "" },
                if m.is_virtual { ":virtual" } else { "" }
            )
        })
        .collect::<Vec<_>>()
        .join(" ")
}

fn wide_to_string(buf: &[u16]) -> String {
    let n = buf.iter().position(|&c| c == 0).unwrap_or(buf.len());
    String::from_utf16_lossy(&buf[..n])
}

/// 어댑터 목록: (장치 이름, 어댑터 이름, 미러링 드라이버인가).
fn adapters() -> Vec<(String, String, bool)> {
    let mut out = Vec::new();
    for i in 0..64u32 {
        let mut d = DISPLAY_DEVICEW { cb: std::mem::size_of::<DISPLAY_DEVICEW>() as u32, ..Default::default() };
        if !unsafe { EnumDisplayDevicesW(PCWSTR::null(), i, &mut d, 0) }.as_bool() {
            break;
        }
        out.push((wide_to_string(&d.DeviceName), wide_to_string(&d.DeviceString), d.StateFlags.contains(DISPLAY_DEVICE_MIRRORING_DRIVER)));
    }
    out
}

/// 활성 표시 경로 중 출력 방식이 INDIRECT_VIRTUAL 인 원본의 GDI 장치 이름. 읽지 못하면 빈 목록(이름 규칙만 남는다).
fn indirect_virtual_sources() -> Vec<String> {
    let (mut np, mut nm) = (0u32, 0u32);
    if unsafe { GetDisplayConfigBufferSizes(QDC_ONLY_ACTIVE_PATHS, &mut np, &mut nm) } != ERROR_SUCCESS {
        return Vec::new();
    }
    let mut paths = vec![DISPLAYCONFIG_PATH_INFO::default(); np as usize];
    let mut modes = vec![DISPLAYCONFIG_MODE_INFO::default(); nm as usize];
    let rc = unsafe { QueryDisplayConfig(QDC_ONLY_ACTIVE_PATHS, &mut np, paths.as_mut_ptr(), &mut nm, modes.as_mut_ptr(), None) };
    if rc != ERROR_SUCCESS {
        return Vec::new();
    }
    paths.truncate(np as usize);
    let mut out = Vec::new();
    for p in &paths {
        if p.targetInfo.outputTechnology != DISPLAYCONFIG_OUTPUT_TECHNOLOGY_INDIRECT_VIRTUAL {
            continue;
        }
        let mut name = DISPLAYCONFIG_SOURCE_DEVICE_NAME::default();
        name.header.r#type = DISPLAYCONFIG_DEVICE_INFO_GET_SOURCE_NAME;
        name.header.size = std::mem::size_of::<DISPLAYCONFIG_SOURCE_DEVICE_NAME>() as u32;
        name.header.adapterId = p.sourceInfo.adapterId;
        name.header.id = p.sourceInfo.id;
        if unsafe { DisplayConfigGetDeviceInfo(&mut name.header) } == 0 {
            out.push(wide_to_string(&name.viewGdiDeviceName));
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    const ONE: &str = r"\\.\DISPLAY1";
    const TWO: &str = r"\\.\DISPLAY2";

    #[test]
    fn pick_primary_named_and_missing() {
        let e = [(ONE, true), (TWO, false)];
        assert_eq!(pick(&e, PRIMARY), Some((0, false)));
        assert_eq!(pick(&e, TWO), Some((1, false)));
        assert_eq!(pick(&e, r"\\.\display2"), Some((1, false)), "대소문자 무시");
        assert_eq!(pick(&e, r"\\.\DISPLAY7"), Some((0, true)), "없는 모니터 → 주 모니터");
        // 주 모니터가 두 번째에 있어도 그쪽으로 대신한다
        let e = [(TWO, false), (ONE, true)];
        assert_eq!(pick(&e, r"\\.\DISPLAY7"), Some((1, true)));
        assert_eq!(pick(&[], PRIMARY), None);
        // 주 모니터 표시가 없으면 첫 모니터
        assert_eq!(pick(&[(TWO, false)], PRIMARY), Some((0, false)));
    }

    #[test]
    fn effective_value_reports_fallback_as_primary() {
        assert_eq!(effective_value(TWO, false), TWO);
        assert_eq!(effective_value(TWO, true), PRIMARY);
        assert_eq!(effective_value(PRIMARY, false), PRIMARY);
    }

    #[test]
    fn virtual_rule() {
        assert!(!is_virtual(false, false, "Intel(R) Iris(R) Xe Graphics"));
        assert!(!is_virtual(false, false, "DisplayLink USB Device"));
        assert!(is_virtual(true, false, "Intel(R) Iris(R) Xe Graphics"), "출력 방식 INDIRECT_VIRTUAL");
        assert!(is_virtual(false, true, "x"), "미러링 드라이버");
        for name in ["Virtual MonitorX", "Sharing Monitor", "Microsoft Remote Display Adapter", "Parsec Virtual Display Adapter", "spacedesk Graphics Adapter"] {
            assert!(is_virtual(false, false, name), "{name}");
        }
    }
}
