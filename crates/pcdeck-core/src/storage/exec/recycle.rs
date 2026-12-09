//! 휴지통 실행기 (R12-T5, 03 F-35.3 · SPEC-R12 D-8 · §10 M-8) — `recycle_bin_empty` 규칙(위험 I, `irreversible_delete`)의 항목을
//! 파일 시스템을 직접 지우지 않고 **셸 휴지통 API** 로 비운다.
//!
//! - **미리보기**: `GetDriveTypeW == DRIVE_FIXED` 인 드라이브마다 `SHQueryRecycleBinW("X:\\")` 의 크기·항목 수(드라이브별 항목 하나 —
//!   이동식·네트워크·CD·RAM 디스크는 대상이 아니다). 항목 경로 = 그 드라이브 루트 `X:\` 그대로(비우기 인자와 같은 글자).
//! - **실행**: 미리본 드라이브마다 실행 **직전** 같은 드라이브를 다시 질의해 크기 또는 항목 수가 미리보기보다 **늘었으면** 비우지
//!   않는다(묶음 전체 = `PREVIEW_EXPIRED` — [`recheck`], 항목 하나 = `changed_since_preview`). 비우기 =
//!   `SHEmptyRecycleBinW(NULL 창, "X:\\", SHERB_NOCONFIRMATION | SHERB_NOPROGRESSUI | SHERB_NOSOUND)` — **루트 인자에 NULL·빈 문자열을
//!   넘기지 않는다**(문서상 NULL·빈 문자열 = 모든 드라이브의 휴지통). 실행 뒤 다시 질의해 남은 크기를 결과에 싣는다.
//! - 뒷단은 [`RecycleBackend`] 트레이트 뒤에 있다 — 시험은 가짜 뒷단(호출 인자 기록)만 쓰고 사용자의 실제 휴지통을 비우지 않는다.
//!   운영 앱이 아닌 실행(시험 트리 주입·C-1 실제 읽기 전용)은 [`NoRecycle`] 을 쓴다(대상 0, 비우기 호출 0).
//!
//! 공식 문서 대조(learn.microsoft.com, 2026-11-30 — 회차 보고 evidence):
//! - `SHQueryRecycleBinW`(nf-shellapi-shqueryrecyclebinw): `pszRootPath` = 휴지통이 있는 루트 드라이브 경로(MAX_PATH 이하),
//!   `SHQUERYRBINFO.cbSize` 를 먼저 채워야 한다, 성공 = `S_OK`. Remarks 의 NULL 처리는 자기모순("Windows 2000 에서 NULL 이면
//!   E_INVALIDARG" + "빈 문자열·NULL 이면 모든 드라이브") — 그래서 **드라이브 루트만** 넘긴다.
//! - `SHQUERYRBINFO`(ns-shellapi-shqueryrbinfo): `i64Size` = 그 휴지통 모든 개체의 총 바이트, `i64NumItems` = 항목 수.
//! - `SHEmptyRecycleBinW`(nf-shellapi-shemptyrecyclebinw): `hwnd` 는 NULL 가능(대화상자 부모 — 아래 플래그로 대화상자를 띄우지
//!   않는다), 루트가 빈 문자열·NULL 이면 **모든 드라이브** 휴지통을 비운다, 플래그 `SHERB_NOCONFIRMATION`·`SHERB_NOPROGRESSUI`·
//!   `SHERB_NOSOUND`, 성공 = `S_OK`.
//! - `GetDriveTypeW`(nf-fileapi-getdrivetypew): 끝 `\` 필수, `DRIVE_FIXED = 3`(이동식 2·원격 4·CD 5·RAM 6).
//! - `GetLogicalDrives`(nf-fileapi-getlogicaldrives): 비트 0 = A, 1 = B …, 실패 = 0. "사용 가능" = 문자가 붙은 논리 드라이브
//!   (로컬 볼륨·이동식·**매핑된 네트워크 공유** 포함 — 그래서 종류를 따로 본다).

use super::{ExecDeps, Interrupted, ItemOutcome, fault};
use crate::storage::fault::FaultPoint;
use crate::storage::preview::ItemRecord;
use crate::storage::types::{ItemResult, ProposedAction};
use std::fmt;

/// `GetDriveTypeW` 의 `DRIVE_FIXED`.
pub const DRIVE_FIXED: u32 = 3;

/// 한 드라이브 휴지통의 질의 값(`SHQUERYRBINFO`).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct RecycleInfo {
    pub bytes: u64,
    pub items: u64,
}

/// 휴지통 OS 접점. 운영 = [`OsRecycle`], 시험 = 가짜(인자 기록), 운영 앱이 아닌 실행 = [`NoRecycle`].
///
/// `root` 는 늘 [`parse_drive_root`] 를 통과한 `"X:\\"` 세 글자다 — 빈 문자열·NULL 은 이 트레이트로 표현할 수 없다.
pub trait RecycleBackend: Send + Sync {
    /// 문자가 붙은 논리 드라이브 루트(`"C:\\"` …). 종류는 따로 본다.
    fn logical_drives(&self) -> Vec<String>;
    /// `GetDriveTypeW(root)`.
    fn drive_type(&self, root: &str) -> u32;
    /// `SHQueryRecycleBinW(root)`. 실패 = HRESULT.
    fn query(&self, root: &str) -> Result<RecycleInfo, i32>;
    /// `SHEmptyRecycleBinW(NULL, root, 확인·진행·소리 없음)`. 실패 = HRESULT.
    fn empty(&self, root: &str) -> Result<(), i32>;
}

/// 대상 없음(시험 트리 주입·C-1 실제 읽기 전용 실행 — 사용자의 실제 휴지통을 질의도 비우기도 하지 않는다).
#[derive(Clone, Copy, Debug, Default)]
pub struct NoRecycle;

impl RecycleBackend for NoRecycle {
    fn logical_drives(&self) -> Vec<String> {
        Vec::new()
    }
    fn drive_type(&self, _root: &str) -> u32 {
        0
    }
    fn query(&self, _root: &str) -> Result<RecycleInfo, i32> {
        Err(E_NOT_AVAILABLE)
    }
    fn empty(&self, _root: &str) -> Result<(), i32> {
        Err(E_NOT_AVAILABLE)
    }
}

/// [`NoRecycle`] 의 실패 값(`E_NOTIMPL`).
pub const E_NOT_AVAILABLE: i32 = 0x8000_4001_u32 as i32;

/// 운영 뒷단 — 실제 셸 휴지통.
#[derive(Clone, Copy, Debug, Default)]
pub struct OsRecycle;

#[cfg(windows)]
mod os {
    use super::{RecycleInfo, parse_drive_root};
    use windows::Win32::Storage::FileSystem::GetLogicalDrives;
    use windows::Win32::UI::Shell::{
        SHERB_NOCONFIRMATION, SHERB_NOPROGRESSUI, SHERB_NOSOUND, SHEmptyRecycleBinW, SHQUERYRBINFO, SHQueryRecycleBinW,
    };
    use windows::core::PCWSTR;

    /// `"X:\\"` → NUL 로 끝나는 UTF-16. 루트 모양이 아니면 `None`(호출하지 않는다 — 빈 문자열·NULL 이 OS 로 갈 길이 없다).
    fn root_wide(root: &str) -> Option<Vec<u16>> {
        let r = parse_drive_root(root)?;
        let mut w: Vec<u16> = r.encode_utf16().collect();
        w.push(0);
        Some(w)
    }

    pub(super) fn logical_drives() -> Vec<String> {
        // SAFETY: 인자 없는 조회.
        let mask = unsafe { GetLogicalDrives() };
        (0u8..26).filter(|i| mask & (1u32 << i) != 0).map(|i| format!("{}:\\", char::from(b'A' + i))).collect()
    }

    pub(super) fn drive_type(root: &str) -> u32 {
        if parse_drive_root(root).is_none() {
            return 0;
        }
        match crate::storage::fsops::volume::drive_type(std::path::Path::new(root)) {
            crate::storage::fsops::volume::DriveType::Fixed => super::DRIVE_FIXED,
            crate::storage::fsops::volume::DriveType::Removable => 2,
            crate::storage::fsops::volume::DriveType::Remote => 4,
            crate::storage::fsops::volume::DriveType::CdRom => 5,
            crate::storage::fsops::volume::DriveType::RamDisk => 6,
            crate::storage::fsops::volume::DriveType::NoRootDir => 1,
            crate::storage::fsops::volume::DriveType::Unknown => 0,
        }
    }

    pub(super) fn query(root: &str) -> Result<RecycleInfo, i32> {
        let w = root_wide(root).ok_or(super::E_NOT_AVAILABLE)?;
        let mut info = SHQUERYRBINFO { cbSize: std::mem::size_of::<SHQUERYRBINFO>() as u32, i64Size: 0, i64NumItems: 0 };
        // SAFETY: w = NUL 로 끝나는 드라이브 루트, info.cbSize 를 먼저 채웠다(문서 요구).
        unsafe { SHQueryRecycleBinW(PCWSTR(w.as_ptr()), &mut info) }.map_err(|e| e.code().0)?;
        Ok(RecycleInfo { bytes: u64::try_from(info.i64Size).unwrap_or(0), items: u64::try_from(info.i64NumItems).unwrap_or(0) })
    }

    pub(super) fn empty(root: &str) -> Result<(), i32> {
        let w = root_wide(root).ok_or(super::E_NOT_AVAILABLE)?;
        // SAFETY: w = NUL 로 끝나는 드라이브 루트(빈 문자열·NULL 아님 — M-8). 창 없음(대화상자를 띄우지 않는 플래그).
        unsafe { SHEmptyRecycleBinW(None, PCWSTR(w.as_ptr()), SHERB_NOCONFIRMATION | SHERB_NOPROGRESSUI | SHERB_NOSOUND) }
            .map_err(|e| e.code().0)
    }
}

impl RecycleBackend for OsRecycle {
    fn logical_drives(&self) -> Vec<String> {
        #[cfg(windows)]
        {
            os::logical_drives()
        }
        #[cfg(not(windows))]
        {
            Vec::new()
        }
    }
    fn drive_type(&self, root: &str) -> u32 {
        #[cfg(windows)]
        {
            os::drive_type(root)
        }
        #[cfg(not(windows))]
        {
            let _ = root;
            0
        }
    }
    fn query(&self, root: &str) -> Result<RecycleInfo, i32> {
        #[cfg(windows)]
        {
            os::query(root)
        }
        #[cfg(not(windows))]
        {
            let _ = root;
            Err(E_NOT_AVAILABLE)
        }
    }
    fn empty(&self, root: &str) -> Result<(), i32> {
        #[cfg(windows)]
        {
            os::empty(root)
        }
        #[cfg(not(windows))]
        {
            let _ = root;
            Err(E_NOT_AVAILABLE)
        }
    }
}

/// `"X:\\"`(대소문자 무관, 정확히 세 글자) → 대문자 `"X:\\"`. 그 밖(빈 문자열·폴더 경로·`\\?\`·UNC·두 글자 `X:`)은 `None`.
pub fn parse_drive_root(s: &str) -> Option<String> {
    let b = s.as_bytes();
    if b.len() == 3 && b[0].is_ascii_alphabetic() && b[1] == b':' && b[2] == b'\\' {
        Some(format!("{}:\\", char::from(b[0].to_ascii_uppercase())))
    } else {
        None
    }
}

/// 미리보기 대상 드라이브 하나(스캔·미리보기가 질의한 값).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RecycleDrive {
    /// `"X:\\"`
    pub root: String,
    pub info: RecycleInfo,
}

/// 고정 드라이브(`DRIVE_FIXED`)마다 질의한다. 질의 실패·빈 휴지통(크기 0·항목 0)인 드라이브는 빼고, 드라이브 문자 순.
pub fn survey(backend: &dyn RecycleBackend) -> Vec<RecycleDrive> {
    let mut out = Vec::new();
    for d in backend.logical_drives() {
        let Some(root) = parse_drive_root(&d) else { continue };
        if backend.drive_type(&root) != DRIVE_FIXED {
            continue;
        }
        if let Ok(info) = backend.query(&root)
            && (info.bytes > 0 || info.items > 0)
        {
            out.push(RecycleDrive { root, info });
        }
    }
    out.sort_by(|a, b| a.root.cmp(&b.root));
    out
}

/// 미리보기 토큰이 묶는 휴지통 값(항목 하나 = 드라이브 하나).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RecycleSnap {
    pub item_id: i64,
    pub root: String,
    pub info: RecycleInfo,
}

/// 미리보기 때 휴지통 항목을 다시 질의한 결과.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SnapRefusal {
    /// 항목 경로가 드라이브 루트가 아니다(손으로 고친 행 등)
    NotDriveRoot,
    /// 지금은 고정 드라이브가 아니다(이동식·네트워크로 바뀜·빠짐)
    NotFixed,
    /// 질의 실패
    QueryFailed(i32),
}

/// 미리보기: 항목 경로 → 지금 질의한 값.
pub fn snap_for(backend: &dyn RecycleBackend, item_id: i64, path: &str) -> Result<RecycleSnap, SnapRefusal> {
    let root = parse_drive_root(path).ok_or(SnapRefusal::NotDriveRoot)?;
    if backend.drive_type(&root) != DRIVE_FIXED {
        return Err(SnapRefusal::NotFixed);
    }
    let info = backend.query(&root).map_err(SnapRefusal::QueryFailed)?;
    Ok(RecycleSnap { item_id, root, info })
}

/// 실행 전 다시 질의해 미리보기보다 늘었는가(크기 **또는** 항목 수). 늘었으면 `PREVIEW_EXPIRED`(M-8).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RecycleExpired {
    pub root: String,
}

impl fmt::Display for RecycleExpired {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("recycle bin contents changed since the preview")
    }
}

/// 늘었는가(같거나 줄었으면 `false`). 다시 질의하지 못했거나 고정 드라이브가 아니게 됐으면 늘어난 것과 같이 본다(닫히는 쪽).
fn grew(backend: &dyn RecycleBackend, snap: &RecycleSnap) -> Result<RecycleInfo, ()> {
    if backend.drive_type(&snap.root) != DRIVE_FIXED {
        return Err(());
    }
    let now = backend.query(&snap.root).map_err(|_| ())?;
    if now.bytes > snap.info.bytes || now.items > snap.info.items { Err(()) } else { Ok(now) }
}

/// 묶음 전체 사전 확인(의도를 기록하기 **전** — 바뀌었으면 아무것도 바꾸지 않는다). 비우기는 부르지 않는다.
pub fn recheck(backend: &dyn RecycleBackend, snaps: &[RecycleSnap]) -> Result<(), RecycleExpired> {
    for s in snaps {
        if grew(backend, s).is_err() {
            return Err(RecycleExpired { root: s.root.clone() });
        }
    }
    Ok(())
}

/// 휴지통 항목 하나 실행. `snap` = 미리보기 토큰이 묶은 값(없으면 미리보기 밖 — 거부).
pub(super) fn run(it: &ItemRecord, snap: Option<&RecycleSnap>, deps: &ExecDeps<'_>) -> Result<ItemOutcome, Interrupted> {
    let refused = || ItemOutcome::new(it.id, ItemResult::RefusedPath, None);
    if it.proposed_action != Some(ProposedAction::DeleteIrreversible) {
        return Ok(refused());
    }
    let (Some(root), Some(snap)) = (parse_drive_root(&it.path), snap) else { return Ok(refused()) };
    if snap.root != root || snap.item_id != it.id {
        return Ok(refused());
    }
    let backend = deps.recycle;
    // 실행 직전 다시 질의 — 늘었거나 질의 실패·고정 드라이브 아님이면 비우지 않는다.
    let before = match grew(backend, snap) {
        Ok(b) => b,
        Err(()) => return Ok(ItemOutcome::new(it.id, ItemResult::ChangedSincePreview, None)),
    };
    if before.bytes == 0 && before.items == 0 {
        // 그 사이 사용자가 비웠다 — 비울 것이 없다(호출하지 않음).
        let mut o = ItemOutcome::new(it.id, ItemResult::Skipped, None);
        o.remaining_bytes = Some(0);
        return Ok(o);
    }
    let r = backend.empty(&root);
    fault(deps, FaultPoint::AfterItemOs(it.id))?;
    let after = backend.query(&root).ok();
    let mut o = match r {
        Ok(()) => {
            let mut o = ItemOutcome::new(it.id, ItemResult::Ok, None);
            o.bytes = after.map_or(before.bytes, |a| before.bytes.saturating_sub(a.bytes));
            o
        }
        Err(_) => ItemOutcome::new(it.id, ItemResult::Failed, None),
    };
    o.remaining_bytes = after.map(|a| a.bytes);
    Ok(o)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn drive_root_shape_only() {
        assert_eq!(parse_drive_root("c:\\").as_deref(), Some("C:\\"));
        assert_eq!(parse_drive_root("D:\\").as_deref(), Some("D:\\"));
        for bad in ["", "C:", "C:\\x", "\\\\?\\C:\\", "\\\\host\\share\\", "1:\\", "CC:\\", "C:/"] {
            assert_eq!(parse_drive_root(bad), None, "{bad:?}");
        }
    }

    #[test]
    fn no_recycle_has_no_targets() {
        assert!(survey(&NoRecycle).is_empty());
        assert!(NoRecycle.empty("C:\\").is_err());
    }
}
