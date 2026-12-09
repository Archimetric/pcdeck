//! 격리 보관함 루트 — 해석·금지 위치·후보(F-03.12)·`quarantine_root` ack (MASTERPLAN-R3 D-8·D-10, F-D5·F-D21).
//!
//! 설정 `quarantine_root` 의 값 = 보관함 폴더(`D:\pcdeck-quarantine` 같은 드라이브 문자 경로 또는 볼륨 GUID 경로). 엔진은
//! 매번 새로 해석한다(고정 래치 없음 — 분리·재연결을 그때마다 다시 판정, F-03.20).
//!
//! 금지 위치(D-8): 드라이브 루트 자체, 네트워크 드라이브, 클라우드 루트 안, `%TEMP%` 안, 규칙 경로 안(캐시 4종·브라우저
//! 사용자 데이터), 시스템 폴더(`%WINDIR%`·Program Files), 항상 제외 폴더 안(pcdeck 데이터·`%TEMP%\claude`), 그리고 거꾸로
//! **프로필·`%TEMP%`·`%LOCALAPPDATA%` 를 품는 곳**(보관함은 모든 스캔에서 빠지므로 프로필 전체가 빠지게 된다). 이동식·USB·
//! 버스 모름은 금지가 아니라 **확인 필요**(`confirm_removable` — "이 드라이브를 분리하면 복원할 수 없습니다").

use crate::settings::defs::{CONSUMER_STORAGE, QUARANTINE_ROOT_KEY};
use crate::settings::store::{self as settings_store, AckOutcome, SettingError};
use crate::storage::fsops::volume::{self, DriveType, VolumeId, VolumeKind};
use crate::storage::pathguard::{NormPath, PathRefusal, normalize};
use crate::storage::roots::StorageRoots;
use crate::storage::rules::CloudRootRef;
use rusqlite::Connection;
use std::fmt;
use std::path::{Path, PathBuf};

/// 후보로 제안하는 폴더 이름(`<드라이브>\pcdeck-quarantine`).
pub const VAULT_DIR_NAME: &str = "pcdeck-quarantine";

// 경고 문구 — 원본 = 문구 표 `resp_storage.rs`. `&str` 상수는 그 한국어(시험·03 대조 호환).
pub const TEXT_REMOVABLE: &str = crate::i18n::table::resp_storage::WARN_REMOVABLE.ko;
pub const TEXT_SAME_DRIVE: &str = crate::i18n::table::resp_storage::WARN_SAME_DRIVE.ko;

/// 보관함 루트를 쓸 수 없는 이유.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum VaultRefusal {
    /// 아직 고르지 않음(빈 값)
    Unset,
    Path(PathRefusal),
    DriveRoot,
    NetworkDrive,
    InsideCloudRoot,
    InsideTemp,
    InsideRulePath,
    InsideSystem,
    InsideExcluded,
    /// 프로필·`%TEMP%`·`%LOCALAPPDATA%` 를 품는다
    ContainsUserRoots,
    /// 저장된 볼륨이 지금 연결되어 있지 않다(F-03.20)
    Detached,
    /// 이동식 — 확인 필요(`confirm_removable`)
    RemovableNeedsConfirm,
    /// CD·RAM 디스크 등 후보가 아닌 드라이브
    UnsupportedDrive,
    Os(i64),
}

impl VaultRefusal {
    pub fn message_ko(self) -> &'static str {
        self.text().ko
    }

    /// 사람용 문구(문구 표 `resp_storage.rs`).
    pub fn text(self) -> crate::i18n::Text {
        use crate::i18n::table::resp_storage as rs;
        match self {
            VaultRefusal::Unset => rs::V_UNSET,
            VaultRefusal::Path(_) => rs::V_PATH,
            VaultRefusal::DriveRoot => rs::V_DRIVE_ROOT,
            VaultRefusal::NetworkDrive => rs::V_NETWORK,
            VaultRefusal::InsideCloudRoot => rs::V_CLOUD,
            VaultRefusal::InsideTemp => rs::V_TEMP,
            VaultRefusal::InsideRulePath => rs::V_RULE_PATH,
            VaultRefusal::InsideSystem => rs::V_SYSTEM,
            VaultRefusal::InsideExcluded => rs::V_EXCLUDED,
            VaultRefusal::ContainsUserRoots => rs::V_USER_ROOTS,
            VaultRefusal::Detached => rs::V_DETACHED,
            VaultRefusal::RemovableNeedsConfirm => rs::WARN_REMOVABLE,
            VaultRefusal::UnsupportedDrive => rs::V_UNSUPPORTED_DRIVE,
            VaultRefusal::Os(_) => rs::V_OS,
        }
    }
}

impl fmt::Display for VaultRefusal {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.message_ko())
    }
}

impl std::error::Error for VaultRefusal {}

/// 해석된 보관함.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Vault {
    /// 지금 마운트된 모양(`D:\pcdeck-quarantine`) — 화면 표시·스캔 제외
    root: NormPath,
    /// 저장용 볼륨 GUID 모양(`\\?\Volume{…}\pcdeck-quarantine`)
    volume_root: PathBuf,
    volume_id: VolumeId,
    kind: VolumeKind,
}

impl Vault {
    pub fn root(&self) -> &NormPath {
        &self.root
    }
    pub fn volume_root(&self) -> &Path {
        &self.volume_root
    }
    pub fn volume_id(&self) -> &VolumeId {
        &self.volume_id
    }
    pub fn kind(&self) -> VolumeKind {
        self.kind
    }
    /// 이동식처럼 다룰 드라이브인가(경고 문구 — F-D21).
    pub fn removable(&self) -> bool {
        self.kind.treat_as_removable()
    }

    /// 설정 값을 해석한다(이동식 확인은 보지 않음 — 이미 ack 된 값이라고 본다). 금지 위치·분리면 거부.
    pub fn resolve(value: &str, roots: &StorageRoots, cloud: &[CloudRootRef]) -> Result<Vault, VaultRefusal> {
        if value.is_empty() {
            return Err(VaultRefusal::Unset);
        }
        let display: PathBuf = if value.starts_with("\\\\?\\Volume{") || value.starts_with("\\\\?\\volume{") {
            volume::from_volume_path(Path::new(value)).ok_or(VaultRefusal::Detached)?
        } else {
            PathBuf::from(value)
        };
        let root = normalize(&display).map_err(VaultRefusal::Path)?;
        judge_location(&root, roots, cloud)?;
        let drive = volume::drive_type(root.drive_root().as_path());
        match drive {
            DriveType::Remote => return Err(VaultRefusal::NetworkDrive),
            DriveType::NoRootDir | DriveType::Unknown => return Err(VaultRefusal::Detached),
            DriveType::CdRom | DriveType::RamDisk => return Err(VaultRefusal::UnsupportedDrive),
            DriveType::Fixed | DriveType::Removable => {}
        }
        let volume_id = volume::volume_id_of_path(root.as_path()).map_err(|e| VaultRefusal::Os(e.code().unwrap_or(0)))?;
        let bus = volume::bus_info(&volume_id).ok();
        let kind = volume::classify(drive, bus);
        let volume_root = volume::to_volume_path(root.as_path()).map_err(|e| VaultRefusal::Os(e.code().unwrap_or(0)))?;
        Ok(Vault { root, volume_root, volume_id, kind })
    }

    /// DB 의 설정 값을 읽어 해석한다(행이 없으면 기본값 = 빈 값 = `Unset`).
    pub fn from_setting(conn: &Connection, roots: &StorageRoots, cloud: &[CloudRootRef]) -> Result<Vault, VaultRefusal> {
        let value = settings_store::entry(conn, QUARANTINE_ROOT_KEY).map(|e| e.value).unwrap_or_default();
        Vault::resolve(&value, roots, cloud)
    }
}

/// 금지 위치 판정(OS 호출 없음 — 단위 시험 대상).
pub fn judge_location(p: &NormPath, roots: &StorageRoots, cloud: &[CloudRootRef]) -> Result<(), VaultRefusal> {
    if p.is_drive_root() {
        return Err(VaultRefusal::DriveRoot);
    }
    if cloud.iter().any(|c| p.is_within(&c.path) || c.path.is_within(p)) {
        return Err(VaultRefusal::InsideCloudRoot);
    }
    if p.is_within(roots.temp()) {
        return Err(VaultRefusal::InsideTemp);
    }
    let local = roots.local_app_data();
    let rule_dirs = ["npm-cache", "pip\\Cache", "Yarn\\Cache", "NuGet\\v3-cache", "Google\\Chrome\\User Data", "Microsoft\\Edge\\User Data"];
    for rel in rule_dirs {
        let mut cur = Some(local.clone());
        for seg in rel.split('\\') {
            cur = cur.and_then(|c| c.join(seg).ok());
        }
        if cur.is_some_and(|r| p.is_within(&r)) {
            return Err(VaultRefusal::InsideRulePath);
        }
    }
    let sys = roots.system();
    if sys.windows_dir.iter().chain(sys.program_files.iter()).any(|s| p.is_within(s)) {
        return Err(VaultRefusal::InsideSystem);
    }
    if roots.is_excluded(p) {
        return Err(VaultRefusal::InsideExcluded);
    }
    if [roots.profile(), roots.temp(), local].iter().any(|r| r.is_within(p)) {
        return Err(VaultRefusal::ContainsUserRoots);
    }
    Ok(())
}

/// 이동식 확인 판정(OS 호출 없음).
pub fn judge_removable(kind: VolumeKind, confirm_removable: bool) -> Result<(), VaultRefusal> {
    if kind.treat_as_removable() && !confirm_removable { Err(VaultRefusal::RemovableNeedsConfirm) } else { Ok(()) }
}

/// ack 실패.
#[derive(Debug)]
pub enum AckError {
    Refused(VaultRefusal),
    Setting(SettingError),
}

impl fmt::Display for AckError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            AckError::Refused(r) => write!(f, "{r}"),
            AckError::Setting(e) => write!(f, "{e:?}"),
        }
    }
}

impl std::error::Error for AckError {}

/// `config.set quarantine_root` 뒤 저장공간 엔진의 ack(IF-08): 저장된 값을 금지 위치·이동식 확인으로 판정하고 통과하면
/// `settings::store::ack`. 빈 값(미설정)은 그대로 ack. 거부면 ack 하지 않는다(화면이 5초 뒤 "적용되지 않았습니다").
/// 판정이 통과한 값을 쓰는 쪽(T4)은 `StorageRoots::exclude(vault.root())` 로 보관함을 스캔에서 뺀다.
pub fn ack_root(
    conn: &mut Connection,
    roots: &StorageRoots,
    cloud: &[CloudRootRef],
    confirm_removable: bool,
    now_ms: i64,
) -> Result<AckOutcome, AckError> {
    let value = settings_store::entry(conn, QUARANTINE_ROOT_KEY).map_err(AckError::Setting)?.value;
    if !value.is_empty() {
        let v = Vault::resolve(&value, roots, cloud).map_err(AckError::Refused)?;
        judge_removable(v.kind, confirm_removable).map_err(AckError::Refused)?;
    }
    settings_store::ack(conn, QUARANTINE_ROOT_KEY, &value, CONSUMER_STORAGE, now_ms).map_err(AckError::Setting)
}

/// 보관함 루트 후보 하나(D-10 `quarantine.roots`).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RootCandidate {
    /// 드라이브 문자 루트(`D:\`)
    pub mount: String,
    /// 제안 폴더(`D:\pcdeck-quarantine`)
    pub suggested_path: String,
    pub volume_id: String,
    pub kind: VolumeKind,
    pub same_as_profile: bool,
    pub free_bytes: Option<u64>,
    pub recommended: bool,
    /// 고를 때 보일 경고(이동식·같은 드라이브)
    pub warn: Vec<crate::i18n::Text>,
}

impl RootCandidate {
    /// 경고의 한국어(시험·호환).
    pub fn warn_ko(&self) -> Vec<&'static str> {
        self.warn.iter().map(|t| t.ko).collect()
    }
}

/// 후보 판정 입력(시험 주입용 — OS 값과 분리).
#[derive(Clone, Debug)]
pub struct CandidateInput {
    pub mount: String,
    pub volume_id: String,
    pub kind: VolumeKind,
    pub same_as_profile: bool,
    pub free_bytes: Option<u64>,
}

/// F-03.12: 원본(프로필)과 다른 **고정** 드라이브가 있으면 그것을 추천, 없으면 같은 드라이브(경고). 이동식·USB·버스 모름은
/// 목록에 두되 추천하지 않는다(경고 붙임). 네트워크·그 밖(CD 등)은 목록에서 뺀다.
pub fn rank_candidates(inputs: Vec<CandidateInput>) -> Vec<RootCandidate> {
    let mut out: Vec<RootCandidate> = inputs
        .into_iter()
        .filter(|c| !matches!(c.kind, VolumeKind::Remote | VolumeKind::Other))
        .map(|c| {
            let mut warn = Vec::new();
            if c.kind.treat_as_removable() {
                warn.push(crate::i18n::table::resp_storage::WARN_REMOVABLE);
            }
            if c.same_as_profile {
                warn.push(crate::i18n::table::resp_storage::WARN_SAME_DRIVE);
            }
            let sep = if c.mount.ends_with('\\') { "" } else { "\\" };
            RootCandidate {
                suggested_path: format!("{}{sep}{VAULT_DIR_NAME}", c.mount),
                mount: c.mount,
                volume_id: c.volume_id,
                kind: c.kind,
                same_as_profile: c.same_as_profile,
                free_bytes: c.free_bytes,
                recommended: false,
                warn,
            }
        })
        .collect();
    let best_other = out
        .iter()
        .enumerate()
        .filter(|(_, c)| c.kind == VolumeKind::Fixed && !c.same_as_profile)
        .max_by_key(|(_, c)| c.free_bytes.unwrap_or(0))
        .map(|(i, _)| i);
    let pick = best_other.or_else(|| out.iter().position(|c| c.kind == VolumeKind::Fixed && c.same_as_profile));
    if let Some(i) = pick {
        out[i].recommended = true;
    }
    out
}

/// 지금 연결된 볼륨에서 후보를 만든다(드라이브 문자가 있는 볼륨만).
pub fn candidates(roots: &StorageRoots) -> Result<Vec<RootCandidate>, VaultRefusal> {
    let profile_vol = volume::volume_id_of_path(roots.profile().as_path()).ok();
    let vols = volume::mounted_volumes().map_err(|e| VaultRefusal::Os(e.code().unwrap_or(0)))?;
    let mut inputs = Vec::new();
    for v in vols {
        let Some(mount) = v.mount_paths.iter().find(|m| m.as_os_str().len() == 3) else { continue };
        inputs.push(CandidateInput {
            mount: mount.to_string_lossy().into_owned(),
            volume_id: v.id.as_str().to_owned(),
            kind: v.kind,
            same_as_profile: profile_vol.as_ref() == Some(&v.id),
            free_bytes: volume::free_bytes(mount).ok(),
        });
    }
    Ok(rank_candidates(inputs))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn c(mount: &str, kind: VolumeKind, same: bool, free: u64) -> CandidateInput {
        CandidateInput { mount: mount.into(), volume_id: format!("v-{mount}"), kind, same_as_profile: same, free_bytes: Some(free) }
    }

    #[test]
    fn recommends_other_fixed_drive_first() {
        let r = rank_candidates(vec![
            c(r"C:\", VolumeKind::Fixed, true, 100),
            c(r"D:\", VolumeKind::Fixed, false, 50),
            c(r"E:\", VolumeKind::Removable, false, 999),
            c(r"G:\", VolumeKind::UsbFixed, false, 999),
            c(r"Z:\", VolumeKind::Remote, false, 999),
        ]);
        assert_eq!(r.len(), 4, "네트워크는 목록에서 뺀다");
        let rec: Vec<_> = r.iter().filter(|x| x.recommended).map(|x| x.mount.as_str()).collect();
        assert_eq!(rec, vec![r"D:\"]);
        assert_eq!(r[1].suggested_path, r"D:\pcdeck-quarantine");
        assert!(r.iter().find(|x| x.mount == r"G:\").unwrap().warn_ko().contains(&TEXT_REMOVABLE), "외장 SSD = 이동식 경고");
    }

    #[test]
    fn falls_back_to_same_drive_with_warning() {
        let r = rank_candidates(vec![c(r"C:\", VolumeKind::Fixed, true, 100), c(r"E:\", VolumeKind::Removable, false, 999)]);
        let rec = r.iter().find(|x| x.recommended).unwrap();
        assert_eq!(rec.mount, r"C:\");
        assert!(rec.warn_ko().contains(&TEXT_SAME_DRIVE));
        assert!(!r.iter().find(|x| x.mount == r"E:\").unwrap().recommended, "이동식은 기본 후보 제외(F-D21)");
    }

    #[test]
    fn removable_needs_confirm() {
        assert_eq!(judge_removable(VolumeKind::Removable, false), Err(VaultRefusal::RemovableNeedsConfirm));
        assert_eq!(judge_removable(VolumeKind::UsbFixed, false), Err(VaultRefusal::RemovableNeedsConfirm));
        assert_eq!(judge_removable(VolumeKind::FixedBusUnknown, false), Err(VaultRefusal::RemovableNeedsConfirm));
        assert_eq!(judge_removable(VolumeKind::Removable, true), Ok(()));
        assert_eq!(judge_removable(VolumeKind::Fixed, false), Ok(()));
    }
}
