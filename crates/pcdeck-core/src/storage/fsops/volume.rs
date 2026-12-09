//! 볼륨 — GUID 경로·마운트 목록·드라이브 종류·버스 종류·여유 공간 (MASTERPLAN-R3 D-8·F-03.12·F-03.20·F-D21).
//! 전부 읽기 전용이고 관리자 권한이 필요 없다(S-10 25행: 일반 사용자로 버스 종류 조회 합격).
//!
//! 공식 문서 대조(learn.microsoft.com, 2026-11-11):
//! - "Naming a Volume": 볼륨 GUID 경로 = `\\?\Volume{GUID}\`. 드라이브 문자는 볼륨을 붙였다 뗄 때 바뀔 수 있다.
//!   볼륨 함수의 입력·출력은 끝 `\` 가 있고, **`CreateFile` 은 끝 `\` 를 빼야 볼륨 장치**를 연다(붙이면 루트 폴더).
//!   한 볼륨에 GUID 경로가 둘 이상일 수 있다 → 비교는 [`canonical_volume_id`] 로 한 번 거른 값끼리.
//! - `GetVolumeNameForVolumeMountPointW`: 입력은 끝 `\` 필수(`X:\`, 마운트 폴더), 출력 버퍼 50자면 충분, GUID 경로가
//!   여럿이면 마운트 관리자 캐시의 첫 번째.
//! - `GetVolumePathNameW`: 경로가 들어 있는 볼륨의 마운트 지점(가장 긴 접두). 버퍼는 입력 전체 길이 이상으로.
//! - `FindFirstVolumeW`/`FindNextVolumeW`/`FindVolumeClose` + `GetVolumePathNamesForVolumeNameW`(드라이브 문자·마운트
//!   폴더 목록, 이중 NUL 끝, 모자라면 `ERROR_MORE_DATA` + 필요 길이).
//! - `GetDriveTypeW`: 끝 `\` 필수. `DRIVE_REMOVABLE`(2)·`DRIVE_FIXED`(3)·`DRIVE_REMOTE`(4)·`DRIVE_CDROM`(5)·
//!   `DRIVE_RAMDISK`(6)·`DRIVE_NO_ROOT_DIR`(1)·`DRIVE_UNKNOWN`(0). 문서 스스로 "USB 인지는 따로 보라" 고 적는다 —
//!   외장 SSD 는 `DRIVE_FIXED` 로 나온다(S-10 실측 G: = 고정 + USB, U-31).
//! - `IOCTL_STORAGE_QUERY_PROPERTY` + `StorageDeviceProperty`/`PropertyStandardQuery` → `STORAGE_DEVICE_DESCRIPTOR`
//!   (`BusType`·`RemovableMedia`). 장치는 `CreateFileW` 접근 0 으로 연다("접근 0 = 장치에 접근하지 않고 속성만").
//!   `STORAGE_BUS_TYPE`: `BusTypeUsb` = 7, `BusType1394` = 4, `BusTypeSd` = 0x0C, `BusTypeMmc` = 0x0D, `Unknown` = 0.

use super::{ERROR_MORE_DATA, FsError, units_of};
use crate::collector::os::{OwnedHandle, from_wide, win32_code};
use std::ffi::OsString;
use std::os::windows::ffi::OsStringExt;
use std::path::{Path, PathBuf};
use windows::Win32::Foundation::HANDLE;
use windows::Win32::Storage::FileSystem::{
    CreateFileW, FILE_FLAGS_AND_ATTRIBUTES, FILE_SHARE_READ, FILE_SHARE_WRITE, FindFirstVolumeW, FindNextVolumeW,
    FindVolumeClose, GetDiskFreeSpaceExW, GetDriveTypeW, GetVolumeNameForVolumeMountPointW, GetVolumePathNameW,
    GetVolumePathNamesForVolumeNameW, OPEN_EXISTING,
};
use windows::Win32::System::IO::DeviceIoControl;
use windows::Win32::System::Ioctl::{
    IOCTL_STORAGE_QUERY_PROPERTY, PropertyStandardQuery, STORAGE_DEVICE_DESCRIPTOR, STORAGE_PROPERTY_QUERY,
    StorageDeviceProperty,
};
use windows::core::PCWSTR;

/// 볼륨 GUID 경로 버퍼 길이(문서 "50 characters" 에 여유).
const VOLUME_NAME_CAP: usize = 64;
const ERROR_NO_MORE_FILES: i64 = 18;

/// 볼륨 GUID 경로 `\\?\Volume{xxxxxxxx-xxxx-xxxx-xxxx-xxxxxxxxxxxx}\` (끝 `\` 포함, GUID 는 소문자로 맞춤).
/// `quarantine_ledger.quarantine_volume_id`·`quarantine_path` 의 접두로 쓴다(드라이브 문자 대신 — F-03.20).
#[derive(Clone, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct VolumeId(String);

impl VolumeId {
    /// 글자 모양을 검사해 만든다(대소문자는 소문자로). 끝 `\` 는 없으면 붙인다.
    pub fn parse(s: &str) -> Option<VolumeId> {
        let body = s.strip_prefix("\\\\?\\Volume{").or_else(|| s.strip_prefix("\\\\?\\volume{"))?;
        let body = body.strip_suffix('\\').unwrap_or(body);
        let guid = body.strip_suffix('}')?;
        let groups: Vec<&str> = guid.split('-').collect();
        let ok = groups.len() == 5
            && groups.iter().zip([8usize, 4, 4, 4, 12]).all(|(g, n)| g.len() == n && g.bytes().all(|b| b.is_ascii_hexdigit()));
        ok.then(|| VolumeId(format!("\\\\?\\Volume{{{}}}\\", guid.to_ascii_lowercase())))
    }

    /// `\\?\Volume{…}\` (끝 `\` 포함).
    pub fn as_str(&self) -> &str {
        &self.0
    }

    /// 볼륨 장치를 여는 이름(끝 `\` 없음 — 문서: 붙이면 루트 폴더가 열린다).
    fn device_name(&self) -> &str {
        self.0.trim_end_matches('\\')
    }
}

impl std::fmt::Display for VolumeId {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.0)
    }
}

/// `GetDriveTypeW` 결과.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DriveType {
    Unknown,
    NoRootDir,
    Removable,
    Fixed,
    Remote,
    CdRom,
    RamDisk,
}

impl DriveType {
    pub fn from_raw(v: u32) -> DriveType {
        match v {
            1 => DriveType::NoRootDir,
            2 => DriveType::Removable,
            3 => DriveType::Fixed,
            4 => DriveType::Remote,
            5 => DriveType::CdRom,
            6 => DriveType::RamDisk,
            _ => DriveType::Unknown,
        }
    }
}

/// 장치가 붙은 버스(`STORAGE_BUS_TYPE` 값 그대로 + 해석).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct BusInfo {
    pub bus_type: i32,
    pub removable_media: bool,
}

pub const BUS_TYPE_UNKNOWN: i32 = 0x00;
pub const BUS_TYPE_1394: i32 = 0x04;
pub const BUS_TYPE_USB: i32 = 0x07;
pub const BUS_TYPE_SD: i32 = 0x0C;
pub const BUS_TYPE_MMC: i32 = 0x0D;

impl BusInfo {
    /// 몸 밖에 꽂는 버스(USB·1394·SD·MMC)인가.
    pub fn is_external(&self) -> bool {
        matches!(self.bus_type, BUS_TYPE_USB | BUS_TYPE_1394 | BUS_TYPE_SD | BUS_TYPE_MMC)
    }
}

/// 격리 보관함 후보 판정용 볼륨 종류(D-10 `quarantine.roots.kind`, F-D21).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum VolumeKind {
    /// 고정 + 내부 버스 — 기본 후보
    Fixed,
    /// `DRIVE_REMOVABLE` — 기본 후보 제외, 직접 고르면 경고 후 허용
    Removable,
    /// `DRIVE_FIXED` 인데 버스가 USB·1394·SD·MMC(외장 SSD 등, U-31) — 이동식과 같게 취급
    UsbFixed,
    /// `DRIVE_FIXED` 인데 버스 종류를 알아내지 못함 — MASTERPLAN-R3 §5: 이동식과 같게(보수 쪽)
    FixedBusUnknown,
    /// 네트워크 드라이브 — 보관함 금지(D-8)
    Remote,
    /// CD·RAM 디스크·알 수 없음·루트 없음 — 후보 아님
    Other,
}

impl VolumeKind {
    /// D-10 표의 4종 + R3-T0 이 더한 2종(`fixed_bus_unknown`·`other` — 03 정정 목록 대상).
    pub const fn as_str(self) -> &'static str {
        match self {
            VolumeKind::Fixed => "fixed",
            VolumeKind::Removable => "removable",
            VolumeKind::UsbFixed => "usb_fixed",
            VolumeKind::FixedBusUnknown => "fixed_bus_unknown",
            VolumeKind::Remote => "remote",
            VolumeKind::Other => "other",
        }
    }

    /// 이동식처럼 다룰 것(기본 후보 제외 + "분리하면 복원할 수 없습니다" 경고 — F-D21).
    pub const fn treat_as_removable(self) -> bool {
        matches!(self, VolumeKind::Removable | VolumeKind::UsbFixed | VolumeKind::FixedBusUnknown)
    }
}

/// 드라이브 종류 + 버스 → 볼륨 종류 (OS 호출 없음 — 단위 시험 대상).
pub fn classify(drive: DriveType, bus: Option<BusInfo>) -> VolumeKind {
    match drive {
        DriveType::Remote => VolumeKind::Remote,
        DriveType::Removable => VolumeKind::Removable,
        DriveType::Fixed => match bus {
            Some(b) if b.is_external() => VolumeKind::UsbFixed,
            Some(b) if b.bus_type == BUS_TYPE_UNKNOWN => VolumeKind::FixedBusUnknown,
            Some(_) => VolumeKind::Fixed,
            None => VolumeKind::FixedBusUnknown,
        },
        DriveType::CdRom | DriveType::RamDisk | DriveType::Unknown | DriveType::NoRootDir => VolumeKind::Other,
    }
}

/// 지금 연결된 볼륨 하나.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct MountedVolume {
    pub id: VolumeId,
    /// 드라이브 문자 루트(`D:\`)·마운트 폴더. 문자가 없는 볼륨(복구 파티션 등)은 비어 있다.
    pub mount_paths: Vec<PathBuf>,
    pub drive_type: DriveType,
    /// 버스 조회 실패면 `None`.
    pub bus: Option<BusInfo>,
    pub kind: VolumeKind,
}

fn wide_nul(units: &[u16]) -> Vec<u16> {
    let mut v = units.to_vec();
    v.push(0);
    v
}

/// 경로가 들어 있는 볼륨의 마운트 지점(끝 `\` 포함 — 예: `C:\`, 마운트 폴더). 경로가 꼭 있을 필요는 없다(문서:
/// 볼륨이 있으면 없는 이름이어도 성공). 보통 모양 경로(`C:\…`)를 받는다.
pub fn volume_mount_of(path: &Path) -> Result<PathBuf, FsError> {
    let input = wide_nul(&units_of(path.as_os_str()));
    let mut buf = vec![0u16; input.len() + 2];
    // SAFETY: input 은 NUL 로 끝나는 UTF-16, buf 는 쓰기 가능한 슬라이스(입력 길이 이상 — 문서 권고).
    unsafe { GetVolumePathNameW(PCWSTR(input.as_ptr()), &mut buf) }.map_err(|e| FsError::from_win("GetVolumePathNameW", &e))?;
    let end = buf.iter().position(|&c| c == 0).unwrap_or(buf.len());
    let mut out: Vec<u16> = buf[..end].to_vec();
    if out.last() != Some(&u16::from(b'\\')) {
        out.push(u16::from(b'\\')); // 문서의 "한 글자 모자랄 때 끝 \ 없음" 특례 대비
    }
    Ok(PathBuf::from(OsString::from_wide(&out)))
}

/// 마운트 지점(`X:\`·마운트 폴더·볼륨 GUID 경로, 끝 `\` 필수) → 볼륨 GUID 경로.
pub fn volume_id_of_mount(mount: &Path) -> Result<VolumeId, FsError> {
    let mut units = units_of(mount.as_os_str());
    if units.last() != Some(&u16::from(b'\\')) {
        units.push(u16::from(b'\\'));
    }
    let input = wide_nul(&units);
    let mut buf = [0u16; VOLUME_NAME_CAP];
    // SAFETY: input 은 NUL 로 끝나는 UTF-16(끝 \ 포함), buf 는 64칸.
    unsafe { GetVolumeNameForVolumeMountPointW(PCWSTR(input.as_ptr()), &mut buf) }
        .map_err(|e| FsError::from_win("GetVolumeNameForVolumeMountPointW", &e))?;
    VolumeId::parse(&from_wide(&buf)).ok_or(FsError::BadPath("volume_name_shape"))
}

/// 경로가 들어 있는 볼륨의 GUID 경로.
pub fn volume_id_of_path(path: &Path) -> Result<VolumeId, FsError> {
    volume_id_of_mount(&volume_mount_of(path)?)
}

/// 저장해 둔 볼륨 GUID 경로를 지금 마운트 관리자가 아는 대표 GUID 경로로 거른다. 볼륨이 연결되어 있지 않으면 `None`
/// (F-03.20 "분리됨" 판정 — 매번 새로 묻는다, 고정 래치 없음). 한 볼륨에 GUID 경로가 여럿일 때 비교 기준을 맞춘다.
pub fn canonical_volume_id(id: &VolumeId) -> Option<VolumeId> {
    volume_id_of_mount(Path::new(id.as_str())).ok()
}

/// 볼륨이 지금 연결되어 있는가.
pub fn is_attached(id: &VolumeId) -> bool {
    canonical_volume_id(id).is_some()
}

/// 보통 경로(`D:\pcdeck-quarantine\…`) → 볼륨 GUID 경로(`\\?\Volume{…}\pcdeck-quarantine\…`). 드라이브 문자가 바뀌어도
/// 같은 곳을 가리키는 저장용 모양(D-8). 경로는 정규화된 절대 경로여야 한다(마운트 지점 접두를 글자로 뗀다).
pub fn to_volume_path(path: &Path) -> Result<PathBuf, FsError> {
    let mount = volume_mount_of(path)?;
    let id = volume_id_of_mount(&mount)?;
    let full = units_of(path.as_os_str());
    let prefix = units_of(mount.as_os_str());
    let lower = |u: &[u16]| -> Vec<u16> { u.iter().map(|&c| if (65..=90).contains(&c) { c + 32 } else { c }).collect() };
    let mut full_cmp = lower(&full);
    if full_cmp.len() + 1 == prefix.len() {
        full_cmp.push(u16::from(b'\\')); // 경로가 마운트 지점 자신(끝 \ 없이)
    }
    if !full_cmp.starts_with(&lower(&prefix)) {
        return Err(FsError::BadPath("not_under_mount"));
    }
    let rest = if full.len() >= prefix.len() { &full[prefix.len()..] } else { &[][..] };
    let mut out = units_of(std::ffi::OsStr::new(id.as_str()));
    out.extend_from_slice(rest);
    Ok(PathBuf::from(OsString::from_wide(&out)))
}

/// 볼륨 GUID 경로 → 지금 마운트된 보통 경로(화면 표시·사용자 안내용). 볼륨이 분리됐거나 드라이브 문자·마운트 폴더가
/// 없으면 `None`. 여러 마운트 지점이 있으면 첫 번째(드라이브 문자가 보통 먼저).
pub fn from_volume_path(stored: &Path) -> Option<PathBuf> {
    let text = units_of(stored.as_os_str());
    // "\\?\Volume{8-4-4-4-12}\" = 49 글자
    const LEN: usize = 49;
    if text.len() < LEN {
        return None;
    }
    let head = String::from_utf16(&text[..LEN]).ok()?;
    let id = VolumeId::parse(&head)?;
    let mount = mount_paths_of(&canonical_volume_id(&id)?).ok()?.into_iter().next()?;
    let mut out = units_of(mount.as_os_str());
    out.extend_from_slice(&text[LEN..]);
    Some(PathBuf::from(OsString::from_wide(&out)))
}

/// 볼륨의 드라이브 문자·마운트 폴더 목록.
pub fn mount_paths_of(id: &VolumeId) -> Result<Vec<PathBuf>, FsError> {
    let input = wide_nul(&units_of(std::ffi::OsStr::new(id.as_str())));
    let mut cap = 512usize;
    loop {
        let mut buf = vec![0u16; cap];
        let mut needed = 0u32;
        // SAFETY: input 은 NUL 로 끝나는 UTF-16(끝 \ 포함), buf 는 cap 칸, needed 는 쓰기 가능한 u32.
        let r = unsafe { GetVolumePathNamesForVolumeNameW(PCWSTR(input.as_ptr()), Some(&mut buf), &mut needed) };
        match r {
            Ok(()) => {
                let mut out = Vec::new();
                for part in buf.split(|&c| c == 0) {
                    if part.is_empty() {
                        break; // 이중 NUL = 목록 끝
                    }
                    out.push(PathBuf::from(OsString::from_wide(part)));
                }
                return Ok(out);
            }
            Err(e) => {
                let code = win32_code(e.code().0 as u32);
                let want = needed as usize;
                if code == ERROR_MORE_DATA && want > cap && want <= 1 << 20 {
                    cap = want;
                    continue;
                }
                return Err(FsError::os("GetVolumePathNamesForVolumeNameW", code));
            }
        }
    }
}

/// `GetDriveTypeW`(루트 경로, 끝 `\` 필수 — 없으면 붙인다).
pub fn drive_type(root: &Path) -> DriveType {
    let mut units = units_of(root.as_os_str());
    if units.last() != Some(&u16::from(b'\\')) {
        units.push(u16::from(b'\\'));
    }
    let input = wide_nul(&units);
    // SAFETY: input 은 NUL 로 끝나는 UTF-16.
    DriveType::from_raw(unsafe { GetDriveTypeW(PCWSTR(input.as_ptr())) })
}

/// 볼륨이 놓인 장치의 버스 종류. 볼륨 장치를 **접근 권한 0** 으로 열고(관리자 불필요, 데이터 접근 없음)
/// `IOCTL_STORAGE_QUERY_PROPERTY(StorageDeviceProperty, PropertyStandardQuery)` 를 보낸다.
pub fn bus_info(id: &VolumeId) -> Result<BusInfo, FsError> {
    let name = wide_nul(&units_of(std::ffi::OsStr::new(id.device_name())));
    // SAFETY: name 은 NUL 로 끝나는 UTF-16(끝 \ 없음 = 볼륨 장치). 접근 0, 공유 읽기·쓰기(볼륨 열기 요구 — 문서).
    let handle = unsafe {
        CreateFileW(
            PCWSTR(name.as_ptr()),
            0,
            FILE_SHARE_READ | FILE_SHARE_WRITE,
            None,
            OPEN_EXISTING,
            FILE_FLAGS_AND_ATTRIBUTES(0),
            None,
        )
    }
    .map_err(|e| FsError::from_win("CreateFileW(volume)", &e))?;
    let owned = OwnedHandle(handle);
    query_bus(owned.0)
}

fn query_bus(h: HANDLE) -> Result<BusInfo, FsError> {
    let query = STORAGE_PROPERTY_QUERY {
        PropertyId: StorageDeviceProperty,
        QueryType: PropertyStandardQuery,
        AdditionalParameters: [0],
    };
    // 설명자 + 뒤에 붙는 문자열들(제조사·제품명 등)을 담을 8바이트 정렬 버퍼
    let mut buf = [0u64; 128];
    let mut returned = 0u32;
    let in_size = u32::try_from(std::mem::size_of::<STORAGE_PROPERTY_QUERY>()).unwrap_or(0);
    let out_size = u32::try_from(std::mem::size_of_val(&buf)).unwrap_or(0);
    // SAFETY: query 는 읽기 전용 입력 구조체, buf 는 out_size 바이트의 쓰기 가능한 자리, 동기 호출(OVERLAPPED 없음).
    unsafe {
        DeviceIoControl(
            h,
            IOCTL_STORAGE_QUERY_PROPERTY,
            Some((&query as *const STORAGE_PROPERTY_QUERY).cast()),
            in_size,
            Some(buf.as_mut_ptr().cast()),
            out_size,
            Some(&mut returned),
            None,
        )
    }
    .map_err(|e| FsError::from_win("DeviceIoControl(IOCTL_STORAGE_QUERY_PROPERTY)", &e))?;
    let need = std::mem::offset_of!(STORAGE_DEVICE_DESCRIPTOR, RawPropertiesLength);
    if (returned as usize) < need {
        return Err(FsError::os("DeviceIoControl(IOCTL_STORAGE_QUERY_PROPERTY short reply)", i64::from(returned)));
    }
    // SAFETY: buf 는 8바이트 정렬이고 STORAGE_DEVICE_DESCRIPTOR 보다 크며, OS 가 BusType 까지 채웠음을 위에서 확인했다.
    let desc: STORAGE_DEVICE_DESCRIPTOR = unsafe { std::ptr::read(buf.as_ptr().cast()) };
    Ok(BusInfo { bus_type: desc.BusType.0, removable_media: desc.RemovableMedia })
}

/// 사용자가 쓸 수 있는 여유 바이트(`GetDiskFreeSpaceExW` 의 호출자 몫 — 쿼터 반영).
pub fn free_bytes(root: &Path) -> Result<u64, FsError> {
    let mut units = units_of(root.as_os_str());
    if units.last() != Some(&u16::from(b'\\')) {
        units.push(u16::from(b'\\'));
    }
    let input = wide_nul(&units);
    let mut avail = 0u64;
    // SAFETY: input 은 NUL 로 끝나는 UTF-16, avail 은 쓰기 가능한 u64.
    unsafe { GetDiskFreeSpaceExW(PCWSTR(input.as_ptr()), Some(&mut avail), None, None) }
        .map_err(|e| FsError::from_win("GetDiskFreeSpaceExW", &e))?;
    Ok(avail)
}

/// 지금 연결된 모든 볼륨(마운트 지점이 없는 볼륨 포함 — 호출자가 거른다). 버스 조회 실패는 그 볼륨만 `bus: None`.
/// 파일·폴더는 열지 않는다(볼륨 장치를 접근 0 으로 여는 것뿐).
pub fn mounted_volumes() -> Result<Vec<MountedVolume>, FsError> {
    let mut name = [0u16; VOLUME_NAME_CAP];
    // SAFETY: name 은 64칸 쓰기 가능한 버퍼.
    let handle = unsafe { FindFirstVolumeW(&mut name) }.map_err(|e| FsError::from_win("FindFirstVolumeW", &e))?;
    struct VolFind(HANDLE);
    impl Drop for VolFind {
        fn drop(&mut self) {
            // SAFETY: FindFirstVolumeW 가 준 유효한 핸들, 한 번만 닫는다.
            unsafe {
                let _ = FindVolumeClose(self.0);
            }
        }
    }
    let find = VolFind(handle);
    let mut out = Vec::new();
    loop {
        if let Some(id) = VolumeId::parse(&from_wide(&name)) {
            let mount_paths = mount_paths_of(&id).unwrap_or_default();
            let drive = mount_paths.first().map_or_else(|| drive_type(Path::new(id.as_str())), |m| drive_type(m));
            let bus = bus_info(&id).ok();
            out.push(MountedVolume { kind: classify(drive, bus), id, mount_paths, drive_type: drive, bus });
        }
        name = [0u16; VOLUME_NAME_CAP];
        // SAFETY: find.0 은 유효한 볼륨 검색 핸들, name 은 64칸.
        if let Err(e) = unsafe { FindNextVolumeW(find.0, &mut name) } {
            let code = win32_code(e.code().0 as u32);
            if code == ERROR_NO_MORE_FILES {
                break;
            }
            return Err(FsError::os("FindNextVolumeW", code));
        }
    }
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn volume_id_shape() {
        let id = VolumeId::parse(r"\\?\Volume{0A1B2C3D-0000-1111-2222-333344445555}\").unwrap();
        assert_eq!(id.as_str(), r"\\?\Volume{0a1b2c3d-0000-1111-2222-333344445555}\");
        assert_eq!(id.device_name(), r"\\?\Volume{0a1b2c3d-0000-1111-2222-333344445555}");
        assert_eq!(VolumeId::parse(r"\\?\Volume{0a1b2c3d-0000-1111-2222-333344445555}"), Some(id.clone()), "끝 \\ 없어도");
        for bad in [r"C:\", r"\\?\Volume{xyz}\", r"\\?\Volume{0a1b2c3d-0000-1111-2222-33334444555}\", r"\\.\Volume{0a1b2c3d-0000-1111-2222-333344445555}\"] {
            assert_eq!(VolumeId::parse(bad), None, "{bad}");
        }
    }

    #[test]
    fn classify_matrix() {
        let bus = |t: i32| Some(BusInfo { bus_type: t, removable_media: false });
        assert_eq!(classify(DriveType::Fixed, bus(0x11)), VolumeKind::Fixed, "NVMe");
        assert_eq!(classify(DriveType::Fixed, bus(0x0B)), VolumeKind::Fixed, "SATA");
        assert_eq!(classify(DriveType::Fixed, bus(BUS_TYPE_USB)), VolumeKind::UsbFixed, "외장 SSD(S-10 G:)");
        assert_eq!(classify(DriveType::Fixed, bus(BUS_TYPE_SD)), VolumeKind::UsbFixed);
        assert_eq!(classify(DriveType::Fixed, bus(BUS_TYPE_UNKNOWN)), VolumeKind::FixedBusUnknown);
        assert_eq!(classify(DriveType::Fixed, None), VolumeKind::FixedBusUnknown, "조회 실패 = 보수 쪽(§5)");
        assert_eq!(classify(DriveType::Removable, bus(BUS_TYPE_USB)), VolumeKind::Removable);
        assert_eq!(classify(DriveType::Remote, None), VolumeKind::Remote);
        assert_eq!(classify(DriveType::CdRom, None), VolumeKind::Other);
        assert!(VolumeKind::UsbFixed.treat_as_removable());
        assert!(VolumeKind::FixedBusUnknown.treat_as_removable());
        assert!(!VolumeKind::Fixed.treat_as_removable());
        assert!(!VolumeKind::Remote.treat_as_removable(), "원격은 이동식 경고가 아니라 금지(D-8)");
    }

    #[test]
    fn bus_constants_match_windows_crate() {
        use windows::Win32::Storage::FileSystem as fs;
        assert_eq!(BUS_TYPE_USB, fs::BusTypeUsb.0);
        assert_eq!(BUS_TYPE_1394, fs::BusType1394.0);
        assert_eq!(BUS_TYPE_SD, fs::BusTypeSd.0);
        assert_eq!(BUS_TYPE_MMC, fs::BusTypeMmc.0);
        assert_eq!(BUS_TYPE_UNKNOWN, fs::BusTypeUnknown.0);
        // DRIVE_* 상수는 `Win32_System_WindowsProgramming` 기능에 있어 켜지 않고 문서 값으로 대조한다(GetDriveTypeW 표).
        assert_eq!(DriveType::from_raw(3), DriveType::Fixed);
        assert_eq!(DriveType::from_raw(2), DriveType::Removable);
        assert_eq!(DriveType::from_raw(4), DriveType::Remote);
        assert_eq!(DriveType::from_raw(0), DriveType::Unknown);
    }
}
