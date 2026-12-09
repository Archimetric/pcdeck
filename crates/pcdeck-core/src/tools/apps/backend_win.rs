//! 기본 앱 실제 뒷단 — WinRT `Windows.Management.Deployment.PackageManager`·`Windows.ApplicationModel.Package`·
//! `Windows.System.Launcher`, Win32 프로세스 열거·`OpenProcess`·`GetPackageFullName`.
//!
//! ## 공식 문서 대조 (learn.microsoft.com, 2026-11-30 R12-T3 직접 열람 — evidence 는 회차 보고)
//! - `PackageManager.FindPackagesForUser(String)`(windows-rs 이름 `FindPackagesByUserSecurityId`): "If this parameter is string.Empty, the packages
//!   are retrieved for the current user." · 다른 SID 면 관리자 필요 — **빈 문자열만** 넘긴다.
//! - `Package.IsFramework`·`IsResourcePackage`·`IsBundle`·`SignatureKind`("How the app package is signed")·`InstalledPath`("the current package's path in
//!   the original install folder") · `PackageId.FullName`·`FamilyName`·`Version`.
//! - `PackageManager.RemovePackageAsync(String)`: "Removes a Package for the current user" · 호출 조건 "The caller is running with Medium IL, or higher" ·
//!   "This request can't be canceled" · "Any app associated with the package that is being removed will be shutdown automatically" — 그래서 부르기
//!   직전에 실행 중 검사를 한다(D-2, 서비스). 옵션을 받는 겹지정(`RemovalOptions`)은 쓰지 않는다(불변식 5 — 모든 사용자 제거 옵션 금지).
//!   `DeferRemovalWhenPackagesAreInUse` 도 쓰지 않는다(L-1 — S-14 실측 항목).
//! - `GetPackageFullName(hProcess, …)`: 핸들은 "PROCESS_QUERY_INFORMATION or PROCESS_QUERY_LIMITED_INFORMATION access right", 패키지 없는 프로세스는
//!   `APPMODEL_ERROR_NO_PACKAGE`. `OpenProcess`: System·CSRSS 는 `ERROR_ACCESS_DENIED` — 열 수 없는 프로세스는 건너뛴다.
//! - `Launcher.LaunchUriAsync(Uri)`: "This API may also be called from a Windows desktop application." · 반환 "true if the default app for the URI
//!   scheme was launched; false otherwise". Store 링크 형식은 launch-store-app 문서(#9).
//!
//! ## 스레드
//! 부르는 스레드(대시보드 작업 스레드가 띄운 일 스레드 — 화면·막대 스레드 아님, 불변식 8)에서 COM 을 MTA 로 초기화하고(`media::gsmtc::ComMta` —
//! 프로세스 수명 MTA 유지 포함) 그 안에서 WinRT 를 부른다. 비동기 작업은 완료 콜백(`when`)을 통로로 기다린다.

use super::backend::{AppsBackend, BackendError, RemoveOutcome};
use super::model::{RawPackage, SignatureKind};
use crate::media::gsmtc::ComMta;
use crate::tools::startup::backend::StartupBackend;
use crate::tools::startup::backend_win::WinStartupBackend;
use crate::tools::startup::model::DriveKind;
use std::sync::mpsc;
use std::time::Duration;
use windows::ApplicationModel::Package;
use windows::Foundation::Uri;
use windows::Management::Deployment::PackageManager;
use windows::Win32::Foundation::{CloseHandle, ERROR_SUCCESS, HANDLE};
use windows::Win32::Storage::Packaging::Appx::GetPackageFullName;
use windows::Win32::System::Threading::{OpenProcess, PROCESS_QUERY_LIMITED_INFORMATION};
use windows::core::{HSTRING, PWSTR};

// 제거 완료를 기다리는 상한 — 화면 응답 제한(30초)과 별개로 일 스레드가 끝까지 기다리는 길이(M-10). 넘으면 `Unknown`(결과 모름).
// 값은 trait 쪽(`super::backend::REMOVE_WAIT`) 하나 — 서비스가 공용 잠금의 생존 표시를 이 길이에 맞춘다(R12-T8 · R12I-L4).
pub use super::backend::REMOVE_WAIT;
/// Store 링크 실행 응답을 기다리는 상한.
pub const LAUNCH_WAIT: Duration = Duration::from_secs(30);
/// 패키지 전체 이름 버퍼(문서 "Identity constants" — `PACKAGE_FULL_NAME_MAX_LENGTH` 127 + NUL).
const FULL_NAME_BUF: usize = 128;
/// 크기 계산이 볼 항목 수 상한(한 패키지) — 넘으면 크기 모름(`None`).
const SIZE_ENTRY_CAP: usize = 200_000;
/// 시간 초과를 나타내는 HRESULT 자리(`HRESULT_FROM_WIN32(ERROR_TIMEOUT)`).
const TIMEOUT_HRESULT: u32 = 0x8007_05B4;

/// 실제 뒷단(상태 없음).
#[derive(Clone, Copy, Debug, Default)]
pub struct WinAppsBackend;

fn hr_of(e: &windows::core::Error) -> u32 {
    e.code().0 as u32
}

fn version_text(p: &Package) -> String {
    p.Id().and_then(|id| id.Version()).map_or_else(|_| String::new(), |v| format!("{}.{}.{}.{}", v.Major, v.Minor, v.Build, v.Revision))
}

/// 패키지 하나 읽기. 목록 조건에 쓰는 칸을 못 읽으면 목록에서 떨어지는 쪽 값으로 둔다(서명 = 모름, 종류 = 프레임워크로 봄).
fn read_package(p: &Package) -> Option<RawPackage> {
    let id = p.Id().ok()?;
    let full_name = id.FullName().ok()?.to_string_lossy();
    let family_name = id.FamilyName().ok()?.to_string_lossy();
    Some(RawPackage {
        full_name,
        family_name,
        version: version_text(p),
        display_name: p.DisplayName().map(|s| s.to_string_lossy()).unwrap_or_default(),
        publisher: p.PublisherDisplayName().map(|s| s.to_string_lossy()).unwrap_or_default(),
        is_framework: p.IsFramework().unwrap_or(true),
        is_resource: p.IsResourcePackage().unwrap_or(true),
        is_bundle: p.IsBundle().unwrap_or(true),
        signature: p.SignatureKind().map_or(SignatureKind::Other(-1), |k| SignatureKind::from_raw(k.0)),
        installed_path: p.InstalledPath().ok().map(|s| s.to_string_lossy()).filter(|s| !s.is_empty()),
    })
}

struct Owned(HANDLE);

impl Drop for Owned {
    fn drop(&mut self) {
        // SAFETY: OpenProcess 가 돌려준 유효한 핸들을 한 번만 닫는다.
        let _ = unsafe { CloseHandle(self.0) };
    }
}

/// 그 프로세스의 패키지 전체 이름(없거나 열 수 없으면 `None`).
fn package_of(pid: u32) -> Option<String> {
    // SAFETY: 인자는 접근 권한 상수·상속 안 함·프로세스 번호. 실패는 Err(접근 거부 등 — 건너뛴다).
    let h = Owned(unsafe { OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, false, pid) }.ok()?);
    let mut buf = [0u16; FULL_NAME_BUF];
    let mut len = FULL_NAME_BUF as u32;
    // SAFETY: 유효한 핸들, 버퍼 길이(글자 수)를 len 에 넣었고 버퍼는 그만큼 쓸 수 있다.
    let rc = unsafe { GetPackageFullName(h.0, &mut len, Some(PWSTR(buf.as_mut_ptr()))) };
    if rc != ERROR_SUCCESS {
        return None;
    }
    let n = (len as usize).saturating_sub(1).min(FULL_NAME_BUF);
    let s = String::from_utf16_lossy(&buf[..n]);
    (!s.is_empty()).then_some(s)
}

/// 폴더 크기(항목 수 상한) — **저장공간 탭 스캔과 같은 규칙**(R13 T-C D-12 / AC-101): 파일마다 `storage::fsops::read::local_size`
/// ("로컬 차지" — 압축·희소 파일은 `GetCompressedFileSizeW` 의 실제 차지, 클라우드 자리표시자 `RECALL_ON_OPEN` 은 0, 그 밖은 열거 크기),
/// 이름 대리 재분석 지점(링크·연결 지점)은 따라가지도 세지도 않는다. 예전(R12)에는 논리 크기(`len`)로 세고 재분석 지점을 모두 뺐다 —
/// 압축된 패키지 폴더에서 저장공간 탭보다 크게 잡혔다.
fn walk_size(root: &std::path::Path) -> Option<u64> {
    use crate::storage::fsops::read::{list_dir, local_size};
    use std::ops::ControlFlow;
    use std::os::windows::fs::MetadataExt;
    const FILE_ATTRIBUTE_REPARSE_POINT: u32 = 0x400;
    let top = std::fs::symlink_metadata(root).ok()?;
    if !top.is_dir() || top.file_attributes() & FILE_ATTRIBUTE_REPARSE_POINT != 0 {
        return None;
    }
    let mut total: u64 = 0;
    let mut seen = 0usize;
    let mut over = false;
    let mut stack = vec![root.to_path_buf()];
    while let Some(dir) = stack.pop() {
        list_dir(&dir, &mut |entry| {
            seen += 1;
            if seen > SIZE_ENTRY_CAP {
                over = true;
                return ControlFlow::Break(());
            }
            let path = dir.join(&entry.name);
            if entry.is_dir() {
                if !entry.is_name_surrogate() {
                    stack.push(path);
                }
            } else if let Ok(n) = local_size(&path, &entry) {
                total = total.saturating_add(n);
            }
            ControlFlow::Continue(())
        })
        .ok()?;
        if over {
            return None;
        }
    }
    Some(total)
}

impl AppsBackend for WinAppsBackend {
    fn packages(&self) -> Result<Vec<RawPackage>, BackendError> {
        let _com = ComMta::init();
        let pm = PackageManager::new().map_err(|e| BackendError::Os(hr_of(&e)))?;
        // 빈 문자열 = 지금 사용자(#6) — 다른 SID 는 넘기지 않는다
        let all = pm.FindPackagesByUserSecurityId(&HSTRING::new()).map_err(|e| BackendError::Os(hr_of(&e)))?;
        Ok(all.into_iter().filter_map(|p| read_package(&p)).collect())
    }

    fn running_package_full_names(&self) -> Result<Vec<String>, BackendError> {
        let procs = crate::collector::processes::enumerate().map_err(|e| BackendError::Os(e.code as u32))?;
        Ok(procs.iter().filter(|p| p.pid > 4).filter_map(|p| package_of(p.pid)).collect())
    }

    fn remove_package(&self, full_name: &str) -> RemoveOutcome {
        if full_name.is_empty() || full_name.contains('\0') {
            return RemoveOutcome::Failed(0x8007_0057);
        }
        let _com = ComMta::init();
        let pm = match PackageManager::new() {
            Ok(pm) => pm,
            Err(e) => return RemoveOutcome::Failed(hr_of(&e)),
        };
        // 옵션 없는 겹지정 하나(지금 사용자 몫만 — 불변식 5)
        let op = match pm.RemovePackageAsync(&HSTRING::from(full_name)) {
            Ok(op) => op,
            Err(e) => return RemoveOutcome::Failed(hr_of(&e)),
        };
        let (tx, rx) = mpsc::sync_channel(1);
        if let Err(e) = op.when(move |r| {
            let _ = tx.send(r.map(|_| ()).map_err(|e| hr_of(&e)));
        }) {
            return RemoveOutcome::Failed(hr_of(&e));
        }
        // 취소할 수 없는 작업이다(#7) — 끝날 때까지 기다리고, 상한을 넘으면 결과 모름(Cancel 을 부르지 않는다)
        match rx.recv_timeout(REMOVE_WAIT) {
            Ok(Ok(())) => RemoveOutcome::Completed,
            Ok(Err(hr)) => RemoveOutcome::Failed(hr),
            Err(_) => RemoveOutcome::Unknown,
        }
    }

    fn launch_uri(&self, uri: &str) -> Result<bool, BackendError> {
        let _com = ComMta::init();
        let u = Uri::CreateUri(&HSTRING::from(uri)).map_err(|e| BackendError::Os(hr_of(&e)))?;
        let op = windows::System::Launcher::LaunchUriAsync(&u).map_err(|e| BackendError::Os(hr_of(&e)))?;
        let (tx, rx) = mpsc::sync_channel(1);
        op.when(move |r| {
            let _ = tx.send(r.map_err(|e| hr_of(&e)));
        })
        .map_err(|e| BackendError::Os(hr_of(&e)))?;
        match rx.recv_timeout(LAUNCH_WAIT) {
            Ok(Ok(b)) => Ok(b),
            Ok(Err(hr)) => Err(BackendError::Os(hr)),
            Err(_) => Err(BackendError::Os(TIMEOUT_HRESULT)),
        }
    }

    fn drive_kind(&self, root: &str) -> DriveKind {
        WinStartupBackend.drive_kind(root)
    }

    fn folder_size(&self, path: &str) -> Option<u64> {
        walk_size(std::path::Path::new(path))
    }

    fn user_terms(&self) -> Vec<String> {
        WinStartupBackend.user_terms()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn bad_full_names_never_reach_the_os() {
        assert_eq!(WinAppsBackend.remove_package(""), RemoveOutcome::Failed(0x8007_0057));
        assert_eq!(WinAppsBackend.remove_package("a\0b"), RemoveOutcome::Failed(0x8007_0057));
    }

    #[test]
    fn size_walk_of_a_missing_folder_is_unknown() {
        // 파일을 만드는 크기 시험은 tests/tools_apps.rs(시험 임시 폴더 가드 — 정리 경로 검사기의 제품 소스 규칙)
        assert_eq!(walk_size(std::path::Path::new(r"Z:\no\such\pcdeck\folder")), None);
    }
}
