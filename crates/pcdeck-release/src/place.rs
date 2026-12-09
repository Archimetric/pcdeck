//! 출력 위치 판정 — 키 파일이 git 저장소에 들어가지 않게(개발 규칙 §16 ② "시크릿은 git 이력에 넣지 않는다"), 다음 키가 이동식(외장) 매체에
//! 놓이게(SPEC-R6 §8 "다른 매체").
//!
//! 이동식 판정(`--require-removable`) — 공식 문서 대조(learn.microsoft.com, 2026-11-20 — `docs/r6/S7-RESULT.md` §5):
//! - `GetDriveTypeW`: "DRIVE_REMOVABLE … The drive has removable media; for example, a floppy drive, thumb drive, or flash card reader" ·
//!   "DRIVE_FIXED … The drive has fixed media; for example, a hard disk drive or flash drive". USB 외장 하드·SSD 는 보통 **FIXED** 로
//!   나온다 — 드라이브 종류만으로는 판정할 수 없다.
//! - 그래서 장치 버스를 본다: 저장 장치 속성 질의 IOCTL(`StorageDeviceProperty`, `PropertyStandardQuery` — 호출은 아래 pcdeck-core 함수
//!   한 곳, 이 파일은 이름을 쓰지 않는다: 금지 호출 검사의 하드웨어 조회 이름 규칙) → `STORAGE_DEVICE_DESCRIPTOR.BusType`(`STORAGE_BUS_TYPE`: `BusTypeUsb` 7·`BusType1394` 4·`BusTypeSd` 0x0C·`BusTypeMmc` 0x0D) +
//!   `RemovableMedia`. 조회는 pcdeck-core `storage::fsops::volume`(R3 격리 보관함의 같은 판정 — 볼륨 장치를 **접근 권한 0** 으로 연다,
//!   관리자 불필요) 그대로 쓴다: `classify(GetDriveType, BusType)` → 고정+USB/1394/SD/MMC = `usb_fixed`, 고정+버스 모름 =
//!   `fixed_bus_unknown`.
//! - 판정: `removable`·`usb_fixed` = 통과 · `fixed`(내장 SATA/NVMe 등) = 거부 · `remote`(네트워크) = 거부 · 버스를 모름·그 밖 = 경고 +
//!   확인 질문(`yes`).

use crate::Fail;
use pcdeck_core::storage::fsops::volume::{self, VolumeKind};
use std::path::{Path, PathBuf};

/// 시험 기능 빌드가 키·목록을 쓸 수 있는 유일한 폴더 `%TEMP%\pcdeck-r6-s7\`.
pub const TEST_ROOT_NAME: &str = "pcdeck-r6-s7";

/// `%TEMP%\pcdeck-r6-s7`.
pub fn test_root() -> PathBuf {
    std::env::temp_dir().join(TEST_ROOT_NAME)
}

/// 절대 경로로(현재 폴더 기준). `..`·`.` 조각은 남지 않게 다시 만든다.
pub fn absolute(path: &Path) -> Result<PathBuf, Fail> {
    let abs = std::path::absolute(path).map_err(|e| Fail::usage(format!("경로를 절대 경로로 바꾸지 못했습니다: {} ({e})", path.display())))?;
    let mut out = PathBuf::new();
    for c in abs.components() {
        match c {
            std::path::Component::ParentDir => {
                out.pop();
            }
            std::path::Component::CurDir => {}
            other => out.push(other.as_os_str()),
        }
    }
    Ok(out)
}

/// `path` 의 조상 폴더 중 `.git` 이 있는 첫 폴더(= git 저장소 작업 트리 안).
pub fn enclosing_git_repo(path: &Path) -> Option<PathBuf> {
    path.ancestors().skip(1).find(|dir| dir.join(".git").exists()).map(Path::to_path_buf)
}

/// OneDrive 동기화 폴더 루트를 알려 주는 환경 변수(OneDrive 가 로그인한 계정 종류별로 설정한다 — 개인 `OneDriveConsumer`, 회사·학교
/// `OneDriveCommercial`, 둘 중 하나를 가리키는 `OneDrive`). 환경 변수 이름은 Windows 에서 대소문자를 구분하지 않는다.
pub const SYNC_ENV_VARS: [&str; 3] = ["OneDrive", "OneDriveConsumer", "OneDriveCommercial"];

/// 경로를 비교용 조각 목록으로: `/`→`\`, `\\?\`·`\\?\UNC\` 접두사 제거, 소문자, 빈 조각·`.` 제거(Windows 경로 대소문자 무시 — 유니코드
/// 전체 대소문자 접기는 아니다: `to_lowercase`. 이름이 바뀌는 별명(8.3 짧은 이름·정션)은 [`canonical_parts`] 가 따로 본다).
fn parts(path: &Path) -> Vec<String> {
    let s = path.to_string_lossy().replace('/', "\\");
    let s = match s.strip_prefix(r"\\?\UNC\") {
        Some(rest) => format!(r"\\{rest}"),
        None => s.strip_prefix(r"\\?\").map(str::to_owned).unwrap_or(s),
    };
    s.to_lowercase().split('\\').filter(|p| !p.is_empty() && *p != ".").map(str::to_owned).collect()
}

/// 실제 위치(정션·심볼릭 링크·8.3 이름을 푼 경로)의 조각. 부모 폴더가 있을 때만(새 파일은 아직 없으므로 부모를 푼 뒤 이름을 붙인다).
fn canonical_parts(abs: &Path) -> Option<Vec<String>> {
    let (parent, name) = (abs.parent()?, abs.file_name()?);
    let real = std::fs::canonicalize(parent).ok()?;
    Some(parts(&real.join(name)))
}

/// 환경 변수가 가리키는 동기화 폴더 루트들(절대 경로로 바꾼 것 + 있으면 실제 위치). `get` = 환경 변수 읽기(시험이 가짜 값을 준다).
pub fn synced_roots_with(get: &dyn Fn(&str) -> Option<std::ffi::OsString>) -> Vec<Vec<String>> {
    let mut out: Vec<Vec<String>> = Vec::new();
    for name in SYNC_ENV_VARS {
        let Some(v) = get(name).filter(|v| !v.is_empty()) else { continue };
        let Ok(root) = absolute(Path::new(&v)) else { continue };
        let mut found = vec![parts(&root)];
        if let Ok(real) = std::fs::canonicalize(&root) {
            found.push(parts(&real));
        }
        for p in found {
            if !p.is_empty() && !out.contains(&p) {
                out.push(p);
            }
        }
    }
    out
}

/// `abs`(절대 경로) 가 `roots` 중 하나의 **아래**인가 — 조각 단위 접두사(`OneDrive2` 는 `OneDrive` 아래가 아니다).
pub fn is_under_any(abs: &Path, roots: &[Vec<String>]) -> bool {
    let mut candidates = vec![parts(abs)];
    candidates.extend(canonical_parts(abs));
    candidates.iter().any(|c| roots.iter().any(|r| c.len() >= r.len() && c[..r.len()] == r[..]))
}

/// 서명 키(와 같은 폴더의 산출물)를 클라우드 동기화 폴더에 만들지 않는다(보안 검토 발견 6 — 휴대용 키 파일이 OneDrive 로 올라가면
/// 개발 규칙 §16 의 "시크릿 백업 사본을 만들지 않는다"·"외부 서비스 전송 금지" 를 어긴다). 판정 = [`SYNC_ENV_VARS`] 가 가리키는 폴더 아래.
pub fn check_not_synced(abs: &Path, what: &str) -> Result<(), Fail> {
    if is_under_any(abs, &synced_roots_with(&|k| std::env::var_os(k))) {
        return Err(Fail::refused(format!(
            "동기화 폴더(OneDrive)에는 서명 키를 만들 수 없습니다 — {what} 를 동기화되지 않는 폴더에 쓰세요: {}",
            abs.display()
        )));
    }
    Ok(())
}

/// 새 파일을 쓸 자리 확인: 절대 경로·부모 폴더 있음·파일 없음·git 저장소 밖·동기화 폴더 밖. 시험 기능 빌드는 [`test_root`] 아래만.
pub fn check_new_file_place(path: &Path, what: &str) -> Result<PathBuf, Fail> {
    let abs = absolute(path)?;
    if crate::is_test_build() && !abs.starts_with(test_root()) {
        return Err(Fail::refused(format!(
            "시험 기능 빌드는 {what} 를 %TEMP%\\{TEST_ROOT_NAME}\\ 아래에만 씁니다 — 실제 키·목록은 기본 빌드로 만드세요"
        )));
    }
    if let Some(repo) = enclosing_git_repo(&abs) {
        return Err(Fail::refused(format!(
            "{what} 를 git 저장소 안({})에 쓰지 않습니다 — 저장소 밖 폴더를 고르세요",
            repo.display()
        )));
    }
    check_not_synced(&abs, what)?;
    match abs.parent() {
        Some(dir) if dir.is_dir() => {}
        _ => return Err(Fail::usage(format!("{what} 를 둘 폴더가 없습니다: {}", abs.display()))),
    }
    if abs.exists() {
        return Err(Fail::refused(format!("{what} 가 이미 있습니다 — 덮어쓰지 않습니다: {}", abs.display())));
    }
    Ok(abs)
}

/// 이동식 판정 결과.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Medium {
    /// 이동식·외장(통과)
    Removable(VolumeKind),
    /// 내장 고정 디스크·네트워크(거부)
    Internal(VolumeKind),
    /// 판정 못 함(경고 + 확인 질문)
    Unknown(Option<VolumeKind>),
}

/// `path` 가 놓일 볼륨의 매체 종류.
pub fn medium_of(path: &Path) -> Medium {
    let dir = path.parent().unwrap_or(path);
    let Ok(mount) = volume::volume_mount_of(dir) else { return Medium::Unknown(None) };
    let drive = volume::drive_type(&mount);
    let bus = volume::volume_id_of_mount(&mount).ok().and_then(|id| volume::bus_info(&id).ok());
    medium_from(volume::classify(drive, bus))
}

/// 볼륨 종류 → 판정(OS 호출 없음 — 단위 시험 대상).
pub fn medium_from(kind: VolumeKind) -> Medium {
    match kind {
        VolumeKind::Removable | VolumeKind::UsbFixed => Medium::Removable(kind),
        VolumeKind::Fixed | VolumeKind::Remote => Medium::Internal(kind),
        VolumeKind::FixedBusUnknown | VolumeKind::Other => Medium::Unknown(Some(kind)),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn git_repo_detection_and_judgement_table() {
        let here = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("x.key");
        assert!(enclosing_git_repo(&here).is_some(), "이 크레이트는 저장소 안");
        assert_eq!(medium_from(VolumeKind::UsbFixed), Medium::Removable(VolumeKind::UsbFixed));
        assert_eq!(medium_from(VolumeKind::Removable), Medium::Removable(VolumeKind::Removable));
        assert_eq!(medium_from(VolumeKind::Fixed), Medium::Internal(VolumeKind::Fixed));
        assert_eq!(medium_from(VolumeKind::Remote), Medium::Internal(VolumeKind::Remote));
        assert_eq!(medium_from(VolumeKind::FixedBusUnknown), Medium::Unknown(Some(VolumeKind::FixedBusUnknown)));
        // 시스템 드라이브(이 PC 의 %TEMP%)는 내장 고정 디스크로 판정돼야 한다(실측 — 외장 디스크에서 시험하지 않는다)
        let m = medium_of(&std::env::temp_dir().join("x"));
        assert!(matches!(m, Medium::Internal(_) | Medium::Unknown(_)), "{m:?}");
        let abs = absolute(Path::new("C:\\a\\b\\..\\c")).unwrap();
        assert_eq!(abs, PathBuf::from("C:\\a\\c"));
    }

    fn roots(pairs: &[(&str, &str)]) -> Vec<Vec<String>> {
        let owned: Vec<(String, std::ffi::OsString)> = pairs.iter().map(|(k, v)| ((*k).to_owned(), (*v).into())).collect();
        synced_roots_with(&|k| owned.iter().find(|(n, _)| n.eq_ignore_ascii_case(k)).map(|(_, v)| v.clone()))
    }

    /// 발견 6: 세 환경 변수 모두·대소문자 무시·끝 구분자·`/`·`\\?\` 접두사·`..` 정리 후 조각 단위 접두사. 형제 폴더(`OneDrive2`)는 아래가 아니다.
    #[test]
    fn synced_folder_rule_is_component_prefix_after_normalising() {
        let r = roots(&[("OneDrive", r"C:\Users\x\OneDrive"), ("OneDriveCommercial", r"D:\Corp\OneDrive - Corp\")]);
        assert!(r.len() >= 2);
        for under in [
            r"C:\Users\x\OneDrive\keys\a.key",
            r"c:\users\X\onedrive\a.key",
            r"C:/Users/x/OneDrive/a.key",
            r"C:\Users\x\OneDrive\sub\..\a.key",
            r"\\?\C:\Users\x\OneDrive\a.key",
            r"D:\Corp\OneDrive - Corp\Documents\a.key",
        ] {
            let abs = absolute(Path::new(under)).unwrap();
            assert!(is_under_any(&abs, &r), "{under}");
        }
        for not_under in [
            r"C:\Users\x\OneDrive2\a.key",
            r"C:\Users\x\OneDriveX\a.key",
            r"C:\Users\x\a.key",
            r"C:\Users\x\OneDrive\..\a.key",
            r"D:\Corp\a.key",
            r"E:\Users\x\OneDrive\a.key",
        ] {
            let abs = absolute(Path::new(not_under)).unwrap();
            assert!(!is_under_any(&abs, &r), "{not_under}");
        }
        // 환경 변수가 없거나 비어 있으면 아무것도 막지 않는다(동기화 클라이언트가 없는 PC)
        assert!(roots(&[]).is_empty() && roots(&[("OneDrive", "")]).is_empty());
        assert!(!is_under_any(Path::new(r"C:\Users\x\OneDrive\a.key"), &roots(&[])));
        // 환경 변수 이름은 대소문자를 가리지 않는다(Windows)
        assert!(!roots(&[("ONEDRIVECONSUMER", r"C:\Users\x\OneDrive")]).is_empty());
    }
}
