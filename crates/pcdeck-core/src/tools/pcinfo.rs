//! 이 PC 정보(F-34 · R-036 · AC-107·108) — **실제 조회기** [`SystemProbe`](Win32 읽기 전용, 관리자 불필요). 값 모양·정규화·가림은
//! [`model`], 일련번호 파서는 [`smbios`], GPU 열거는 [`gpu`]. 조회는 부르는 스레드에서 한다(대시보드 작업 스레드 — 막대 스레드 0,
//! SPEC-R12 불변식 8). 각 조회는 실패해도 그 칸만 `None` 이다.
//!
//! 하드웨어 조회 이름(기기 이름·펌웨어 표)이 이 파일과 `pcinfo/smbios.rs` 에만 있어야 한다 — `tools/check_forbidden_calls.py` 의
//! `HARDWARE_ALLOWED` 에 이 두 파일이 올라 있고, 내 기기(peers) 소스는 이 모듈을 부르지 않는다(기기 ID 를 하드웨어로 만들지 않는다 —
//! 00-brief 슬롯 9, 시험 `tools_pcinfo_gate.rs` 가 소스로 고정).
//!
//! ## 조회 방법과 근거 (learn.microsoft.com · DMTF, 구현 전 대조 — evidence 8)
//! | 칸 | 호출 | 근거 |
//! |---|---|---|
//! | CPU 이름 | `RegGetValueW(HKLM, "HARDWARE\DESCRIPTION\System\CentralProcessor\0", "ProcessorNameString", RRF_RT_REG_SZ)` | `nf-winreg-reggetvaluew` — 형식 제한 플래그·`pvData` NULL 이면 크기만(`ERROR_MORE_DATA` 면 다시) |
//! | 논리 코어 | `GetActiveProcessorCount(ALL_PROCESSOR_GROUPS)` | `nf-winbase-getactiveprocessorcount` — 그룹 지정이 `ALL_PROCESSOR_GROUPS` 면 시스템 전체 활성 수, 실패 0 |
//! | 메모리 | `GlobalMemoryStatusEx` → `ullTotalPhys` | `nf-sysinfoapi-globalmemorystatusex` — `dwLength` 를 먼저 채운다, 실패 0 |
//! | GPU | [`gpu::list`] (DXGI) | `gpu.rs` 머리말 |
//! | 드라이브 | `GetLogicalDrives` → 문자마다 `GetDriveTypeW` **== `DRIVE_FIXED`(3)** 만 → `GetDiskFreeSpaceExW`(전체·사용자에게 열린 여유) · `GetVolumeInformationW`(파일 시스템 이름) | `nf-fileapi-getdrivetypew`: `DRIVE_FIXED` 3 "fixed media", `DRIVE_REMOTE` 4 네트워크 — 네트워크·이동식·광학은 **열지 않는다**(불변식 10 정신: 느린 응답·원격 접속 시도 0) |
//! | Windows 판·빌드 | `HKLM\SOFTWARE\Microsoft\Windows NT\CurrentVersion` 의 `ProductName`·`DisplayVersion`·`CurrentBuild`(REG_SZ)·`UBR`(REG_DWORD) | 읽기만. 이름 보정은 [`model::fix_edition`] |
//! | 기기 이름 | `GetComputerNameExW(ComputerNamePhysicalDnsHostname)` | `nf-sysinfoapi-getcomputernameexw` — 버퍼가 작으면 `ERROR_MORE_DATA` + `lpnSize` 에 필요한 크기(NUL 포함), 성공 때는 NUL 제외 글자 수 |
//! | 일련번호 | `GetSystemFirmwareTable('RSMB', 0, …)` → [`smbios::serial_from_raw`] | `nf-sysinfoapi-getsystemfirmwaretable` — 버퍼 NULL 이면 필요한 크기, 실패 0, 공급자 `'RSMB'` = 원본 SMBIOS 표(DMTF DSP0134 §6.1·§7.2 Type 1 offset 07h) |
//!
//! 드라이브 문자·크기·파일 시스템 이름은 이 PC 의 값이라 어디에도 기록하지 않는다(AC-108) — 이 모듈은 DB·로그 타입을 가져오지 않는다.

mod gpu;
pub mod model;
mod smbios;

pub use model::{PcInfo, Probe, RawDrive, RawGpu, RawOs, collect, get_value, reveal_value};

use windows::Win32::Foundation::{ERROR_MORE_DATA, ERROR_SUCCESS};
use windows::Win32::Storage::FileSystem::{GetDiskFreeSpaceExW, GetDriveTypeW, GetLogicalDrives, GetVolumeInformationW};
use windows::Win32::System::Registry::{
    HKEY, HKEY_LOCAL_MACHINE, RRF_RT_REG_DWORD, RRF_RT_REG_SZ, RRF_SUBKEY_WOW6464KEY, RegGetValueW,
};
use windows::Win32::System::SystemInformation::{
    ComputerNamePhysicalDnsHostname, FIRMWARE_TABLE_PROVIDER, GetComputerNameExW, GetSystemFirmwareTable, GlobalMemoryStatusEx,
    MEMORYSTATUSEX,
};
use windows::Win32::System::Threading::{ALL_PROCESSOR_GROUPS, GetActiveProcessorCount};
use windows::core::{PCWSTR, PWSTR};

/// `GetDriveTypeW` 의 "고정 매체" 반환값(`DRIVE_FIXED` = 3 — learn.microsoft.com `nf-fileapi-getdrivetypew`). windows 크레이트의 같은 상수는
/// 이 저장소가 켜지 않은 기능(`Win32_System_WindowsProgramming`) 뒤에 있어 값을 여기에 둔다.
const DRIVE_FIXED: u32 = 3;
/// `'RSMB'` — 원본 SMBIOS 표 공급자 서명(`'RSMB'` 의 4글자를 큰 자리부터 쌓은 값, 문서 예제의 `GetSystemFirmwareTable('RSMB', 0, …)`).
const RSMB: FIRMWARE_TABLE_PROVIDER = FIRMWARE_TABLE_PROVIDER(0x5253_4D42);
/// 펌웨어 표 버퍼 상한(정상 표는 수십 KB — 비정상 크기 응답으로 큰 버퍼를 잡지 않는다).
const FIRMWARE_TABLE_MAX: usize = 4 << 20;
/// 레지스트리 문자열 상한(바이트) — 이 화면이 읽는 값은 모두 짧다.
const REG_STRING_MAX_BYTES: u32 = 4096;

const CPU_KEY: &str = r"HARDWARE\DESCRIPTION\System\CentralProcessor\0";
const VERSION_KEY: &str = r"SOFTWARE\Microsoft\Windows NT\CurrentVersion";

/// 펌웨어 제조사가 일련번호 칸을 채우지 않을 때 넣는 자리표시 글자(소문자 비교) — 일련번호가 아니므로 "없음" 으로 다룬다.
const SERIAL_PLACEHOLDERS: [&str; 9] = [
    "to be filled by o.e.m.",
    "default string",
    "not specified",
    "not applicable",
    "none",
    "n/a",
    "system serial number",
    "chassis serial number",
    "0",
];

/// 이 PC 의 실제 조회기.
#[derive(Clone, Copy, Debug, Default)]
pub struct SystemProbe;

impl Probe for SystemProbe {
    fn cpu_name(&self) -> Option<String> {
        reg_string(CPU_KEY, "ProcessorNameString")
    }

    fn logical_cores(&self) -> Option<u32> {
        // SAFETY: 인자는 값 하나, 실패는 0.
        let n = unsafe { GetActiveProcessorCount(ALL_PROCESSOR_GROUPS) };
        (n > 0).then_some(n)
    }

    fn memory_total_bytes(&self) -> Option<u64> {
        let mut status = MEMORYSTATUSEX { dwLength: u32::try_from(std::mem::size_of::<MEMORYSTATUSEX>()).ok()?, ..MEMORYSTATUSEX::default() };
        // SAFETY: dwLength 를 채운 유효한 구조체 하나(문서: 호출 전에 dwLength 설정).
        unsafe { GlobalMemoryStatusEx(&mut status) }.ok()?;
        Some(status.ullTotalPhys)
    }

    fn gpus(&self) -> Option<Vec<RawGpu>> {
        gpu::list()
    }

    fn drives(&self) -> Option<Vec<RawDrive>> {
        // SAFETY: 인자 없음. 비트 i = 드라이브 문자 'A'+i 가 있다, 실패 0.
        let mask = unsafe { GetLogicalDrives() };
        if mask == 0 {
            return None;
        }
        let mut out = Vec::new();
        for bit in 0..26u8 {
            if mask & (1u32 << bit) == 0 {
                continue;
            }
            let letter = char::from(b'A' + bit);
            let root = wide(&format!("{letter}:\\"));
            // SAFETY: root 는 NUL 로 끝나는 UTF-16 루트 경로.
            if unsafe { GetDriveTypeW(PCWSTR(root.as_ptr())) } != DRIVE_FIXED {
                continue; // 네트워크·이동식·광학·RAM 디스크는 열지 않는다
            }
            out.push(fixed_drive(letter, &root));
        }
        Some(out)
    }

    fn os(&self) -> Option<RawOs> {
        let os = RawOs {
            product_name: reg_string(VERSION_KEY, "ProductName"),
            display_version: reg_string(VERSION_KEY, "DisplayVersion"),
            build: reg_string(VERSION_KEY, "CurrentBuild").and_then(|s| s.trim().parse().ok()),
            ubr: reg_dword(VERSION_KEY, "UBR"),
        };
        let any = os.product_name.is_some() || os.display_version.is_some() || os.build.is_some() || os.ubr.is_some();
        any.then_some(os)
    }

    fn device_name(&self) -> Option<String> {
        let mut size = 0u32;
        // SAFETY: 버퍼 없이 크기만 묻는다 — 문서: 버퍼가 작으면 ERROR_MORE_DATA 와 필요한 크기(NUL 포함)를 lpnSize 에.
        let first = unsafe { GetComputerNameExW(ComputerNamePhysicalDnsHostname, None, &mut size) };
        if first.is_ok() || size == 0 || size > 1024 {
            return None;
        }
        let mut buf = vec![0u16; size as usize];
        let mut len = size;
        // SAFETY: buf 는 size 글자 쓰기 가능. 성공하면 len = NUL 을 뺀 글자 수.
        unsafe { GetComputerNameExW(ComputerNamePhysicalDnsHostname, Some(PWSTR(buf.as_mut_ptr())), &mut len) }.ok()?;
        let name = String::from_utf16_lossy(buf.get(..len as usize)?);
        crate::peers::crypto::wipe_wide(&mut buf);
        Some(name)
    }

    fn serial(&self) -> Option<String> {
        let mut table = firmware_table()?;
        let serial = smbios::serial_from_raw(&table);
        zero(&mut table);
        let mut text = String::from_utf8_lossy(&serial?).into_owned();
        if is_placeholder(&text) {
            crate::peers::crypto::wipe_string(&mut text);
            return None;
        }
        Some(text)
    }
}

fn wide(s: &str) -> Vec<u16> {
    s.encode_utf16().chain(std::iter::once(0)).collect()
}

/// 고정 드라이브 하나의 크기·여유·파일 시스템 이름(각각 실패하면 그 칸만 `None`).
fn fixed_drive(letter: char, root: &[u16]) -> RawDrive {
    let (mut free, mut total) = (0u64, 0u64);
    // SAFETY: root 는 NUL 로 끝나는 UTF-16 루트 경로, 출력은 유효한 u64 둘(셋째는 쓰지 않음 — None).
    let sizes = unsafe { GetDiskFreeSpaceExW(PCWSTR(root.as_ptr()), Some(&mut free), Some(&mut total), None) }.is_ok();
    let mut fs_buf = [0u16; 64];
    // SAFETY: root 는 같고, 파일 시스템 이름 버퍼 하나만 받는다(나머지 선택 인자는 None).
    let fs_ok = unsafe { GetVolumeInformationW(PCWSTR(root.as_ptr()), None, None, None, None, Some(&mut fs_buf)) }.is_ok();
    let fs = fs_ok.then(|| {
        let end = fs_buf.iter().position(|&c| c == 0).unwrap_or(fs_buf.len());
        String::from_utf16_lossy(&fs_buf[..end])
    });
    RawDrive { letter, total_bytes: sizes.then_some(total), free_bytes: sizes.then_some(free), fs }
}

/// 원본 SMBIOS 표 전체(`RawSMBIOSData`). 못 읽으면 `None`.
fn firmware_table() -> Option<Vec<u8>> {
    // SAFETY: 버퍼 NULL — 문서: 필요한 크기를 돌려준다(실패 0).
    let size = unsafe { GetSystemFirmwareTable(RSMB, 0, None) } as usize;
    if size == 0 || size > FIRMWARE_TABLE_MAX {
        return None;
    }
    let mut buf = vec![0u8; size];
    // SAFETY: buf 는 size 바이트 쓰기 가능.
    let written = unsafe { GetSystemFirmwareTable(RSMB, 0, Some(&mut buf)) } as usize;
    if written == 0 || written > buf.len() {
        zero(&mut buf);
        return None;
    }
    buf.truncate(written);
    Some(buf)
}

fn is_placeholder(serial: &str) -> bool {
    let lower = serial.trim().to_lowercase();
    lower.is_empty() || SERIAL_PLACEHOLDERS.contains(&lower.as_str())
}

/// 일련번호가 든 바이트 버퍼를 0 으로 덮는다(최적화로 지워지지 않게 volatile).
fn zero(buf: &mut [u8]) {
    for b in buf.iter_mut() {
        // SAFETY: 슬라이스 원소에 대한 유효한 쓰기.
        unsafe { std::ptr::write_volatile(b, 0) };
    }
}

/// `HKLM\<sub>` 의 REG_SZ 값(64비트 보기). 없거나 형식이 다르거나 크면 `None`.
fn reg_string(sub: &str, value: &str) -> Option<String> {
    let (sub, value) = (wide(sub), wide(value));
    let flags = RRF_RT_REG_SZ | RRF_SUBKEY_WOW6464KEY;
    let mut size = 0u32;
    // SAFETY: 두 이름은 NUL 로 끝나는 UTF-16, 데이터 없이 크기만 묻는다(문서).
    let rc = unsafe { reg_get(HKEY_LOCAL_MACHINE, &sub, &value, flags, None, Some(&mut size)) };
    if rc != ERROR_SUCCESS || size == 0 || size > REG_STRING_MAX_BYTES {
        return None;
    }
    // 값이 그 사이 커질 수 있어 세 번까지 다시 묻는다
    for _ in 0..3 {
        let units = (size as usize).div_ceil(2) + 1;
        let mut buf = vec![0u16; units];
        let mut bytes = u32::try_from(units * 2).ok()?;
        // SAFETY: buf 는 bytes 바이트 쓰기 가능, 같은 하위 키·값·형식.
        let rc = unsafe { reg_get(HKEY_LOCAL_MACHINE, &sub, &value, flags, Some(buf.as_mut_ptr().cast()), Some(&mut bytes)) };
        if rc == ERROR_MORE_DATA && bytes <= REG_STRING_MAX_BYTES {
            size = bytes;
            continue;
        }
        if rc != ERROR_SUCCESS {
            return None;
        }
        let end = buf.iter().position(|&c| c == 0).unwrap_or(buf.len());
        return Some(String::from_utf16_lossy(&buf[..end]));
    }
    None
}

/// `HKLM\<sub>` 의 REG_DWORD 값(64비트 보기).
fn reg_dword(sub: &str, value: &str) -> Option<u32> {
    let (sub, value) = (wide(sub), wide(value));
    let mut data = 0u32;
    let mut bytes = 4u32;
    // SAFETY: data 는 4바이트 쓰기 가능, 형식은 REG_DWORD 로 제한.
    let rc = unsafe {
        reg_get(
            HKEY_LOCAL_MACHINE,
            &sub,
            &value,
            RRF_RT_REG_DWORD | RRF_SUBKEY_WOW6464KEY,
            Some(std::ptr::addr_of_mut!(data).cast()),
            Some(&mut bytes),
        )
    };
    (rc == ERROR_SUCCESS && bytes == 4).then_some(data)
}

/// `RegGetValueW` 한 번(이름은 NUL 로 끝나는 UTF-16).
///
/// # Safety
/// `data` 가 `Some` 이면 `*size` 바이트 이상 쓰기 가능한 메모리를 가리켜야 한다.
unsafe fn reg_get(
    root: HKEY,
    sub: &[u16],
    value: &[u16],
    flags: windows::Win32::System::Registry::REG_ROUTINE_FLAGS,
    data: Option<*mut core::ffi::c_void>,
    size: Option<&mut u32>,
) -> windows::Win32::Foundation::WIN32_ERROR {
    // SAFETY: 호출자가 보증한 버퍼, 이름은 NUL 로 끝난다.
    unsafe { RegGetValueW(root, PCWSTR(sub.as_ptr()), PCWSTR(value.as_ptr()), flags, None, data, size.map(|s| s as *mut u32)) }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn placeholders_are_not_serials() {
        for p in ["To Be Filled By O.E.M.", "  default string ", "None", "N/A", "0", "System Serial Number", ""] {
            assert!(is_placeholder(p), "{p:?}");
        }
        for ok in ["PF3ABC12", "R90XYZ", "0123456"] {
            assert!(!is_placeholder(ok), "{ok:?}");
        }
    }

    #[test]
    fn zero_overwrites() {
        let mut b = vec![7u8; 16];
        zero(&mut b);
        assert!(b.iter().all(|x| *x == 0));
    }
}
