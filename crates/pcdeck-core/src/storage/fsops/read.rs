//! 열거·속성 읽기 (MASTERPLAN-R3 D-3). **파일 내용을 열지 않는다** — 스캔은 순수 메타데이터다.
//!
//! 공식 문서 대조(learn.microsoft.com, 2026-11-11):
//! - `FindFirstFileExW`: `FindExInfoBasic`(짧은 이름 생략) + `FIND_FIRST_EX_LARGE_FETCH`(큰 버퍼, Win7+). 결과는
//!   정렬되지 않는다. 실패 시 `INVALID_HANDLE_VALUE` + `GetLastError`. 닫기는 `FindClose`.
//! - `WIN32_FIND_DATAW.dwReserved0`: `dwFileAttributes` 에 `FILE_ATTRIBUTE_REPARSE_POINT` 가 **있을 때만** 재분석
//!   태그, 아니면 "정의되지 않은 값 — 쓰지 말 것" → 없으면 0 으로 둔다.
//! - `IsReparseTagNameSurrogate`: 태그 비트 29(N). 켜져 있으면 다른 이름(마운트된 폴더 등)을 대신한다 — 정션·
//!   심볼릭 링크·마운트 지점. **들어가지 않는다**(§0 경로 경계).
//! - `FILE_ATTRIBUTE_RECALL_ON_OPEN`: 디렉터리 열거에서만 보이고, **여는 것만으로** 원격에서 가져온다 →
//!   [`DirEntry::open_would_recall`] 이면 이 모듈의 어떤 함수도 그 항목을 열지 않는다.
//!   `FILE_ATTRIBUTE_RECALL_ON_DATA_ACCESS`: 파일은 **읽으면**, 폴더는 **열거하면** 가져온다 — 폴더에 들어갈지는
//!   호출자(스캔)가 [`Visit`] 로 정한다.
//! - `GetCompressedFileSizeW`: 실제 디스크 사용량(압축·희소 반영). 실패 판정은 반환값 `INVALID_FILE_SIZE` **이고**
//!   `GetLastError != 0` 일 때(그래서 호출 전에 마지막 오류를 0 으로). **심볼릭 링크면 대상의 크기**를 준다 →
//!   이름 대리 항목에는 부르지 않는다.
//! - `CreateFileW`: 접근 `FILE_READ_ATTRIBUTES` + `FILE_FLAG_OPEN_REPARSE_POINT` = 재분석 지점 자신을 연다(대상을
//!   따라가지 않음, 필터가 동작하지 않아도 핸들을 준다), `FILE_FLAG_BACKUP_SEMANTICS` = 디렉터리 핸들에 필요.
//!   S-3 실측: 이 조합으로 열면 클라우드 파일이 내려받아지지 않는다.
//! - `GetFileInformationByHandleEx`: `FileAttributeTagInfo`(속성 + 태그), `FileStandardInfo`(`AllocationSize` =
//!   할당된 공간 — 클라우드 효과 지표, S-3 발견 2), `FileBasicInfo`(수정 시각), `FileIdInfo`(64비트 볼륨 일련번호 +
//!   128비트 파일 ID — "둘을 합쳐 비교하면 같은 파일인지 안다"). `FileIdInfo` 를 못 주는 파일 시스템이면
//!   `GetFileInformationByHandle` 의 32비트 일련번호 + 64비트 인덱스로 대신한다([`FileId::source`]).
//!
//! R3-T3 이 더한 것(모두 읽기 — 아무것도 바꾸지 않는다): 이름으로 하나 찾기([`find_by_name`] — 부모 전체 열거를 피함),
//! 핸들의 최종 경로([`final_path_guid`]), 잠금 탐침([`probe_delete_lock`] — `DELETE` 접근으로 열어 보고 바로 닫음).

use super::{
    ATTR_DIRECTORY, ATTR_OFFLINE, ATTR_RECALL_ON_DATA_ACCESS, ATTR_RECALL_ON_OPEN, ATTR_REPARSE_POINT,
    ATTR_SPARSE_FILE, ERROR_FILE_NOT_FOUND, ERROR_NO_MORE_FILES, FsError, filetime_to_unix_ms, has_recall_attrs,
    is_cloud_tag, is_name_surrogate_tag, verbatim_wide,
};
use crate::collector::os::{OwnedHandle, filetime_u64, win32_code};
use std::ffi::OsString;
use std::ops::ControlFlow;
use std::os::windows::ffi::OsStringExt;
use std::path::{Path, PathBuf};
use windows::Win32::Foundation::{GetLastError, HANDLE, SetLastError, WIN32_ERROR};
use windows::Win32::Storage::FileSystem::{
    BY_HANDLE_FILE_INFORMATION, CreateFileW, FILE_ATTRIBUTE_TAG_INFO, FILE_BASIC_INFO, FILE_FLAG_BACKUP_SEMANTICS,
    FILE_FLAG_OPEN_REPARSE_POINT, FILE_ID_INFO, FILE_INFO_BY_HANDLE_CLASS, FILE_READ_ATTRIBUTES, FILE_SHARE_DELETE,
    FILE_SHARE_READ, FILE_SHARE_WRITE, FILE_STANDARD_INFO, FIND_FIRST_EX_LARGE_FETCH, FileAttributeTagInfo,
    FileBasicInfo, FileIdInfo, FileStandardInfo, FindClose, FindExInfoBasic, FindExSearchNameMatch, FindFirstFileExW,
    FindNextFileW, GetCompressedFileSizeW, GetFileInformationByHandle, GetFileInformationByHandleEx, INVALID_FILE_SIZE,
    OPEN_EXISTING, WIN32_FIND_DATAW,
};
use windows::core::PCWSTR;

/// 열거로 얻은 항목 하나(파일을 열지 않고 얻은 값만).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct DirEntry {
    /// 이름(경로 없음). 짝 없는 서로게이트도 잃지 않도록 `OsString`.
    pub name: OsString,
    pub attributes: u32,
    /// `FILE_ATTRIBUTE_REPARSE_POINT` 가 있을 때만 의미 있는 태그, 없으면 0.
    pub reparse_tag: u32,
    /// 논리 크기(바이트). 폴더는 0. 클라우드 자리표시자는 **로컬 차지가 아니다** — [`local_size`].
    pub size: u64,
    pub last_write_ms: i64,
}

impl DirEntry {
    pub fn is_dir(&self) -> bool {
        self.attributes & ATTR_DIRECTORY != 0
    }

    pub fn is_reparse_point(&self) -> bool {
        self.attributes & ATTR_REPARSE_POINT != 0
    }

    /// 정션·심볼릭 링크·마운트 지점 — 따라가지 않는다.
    pub fn is_name_surrogate(&self) -> bool {
        self.is_reparse_point() && is_name_surrogate_tag(self.reparse_tag)
    }

    /// 클라우드 파일 API 의 재분석 태그가 붙어 있다(노출 모드에서만 보인다 — [`super::placeholder`]).
    pub fn is_cloud_tagged(&self) -> bool {
        self.is_reparse_point() && is_cloud_tag(self.reparse_tag)
    }

    /// 데이터가 다 로컬에 있지 않다(`RECALL_ON_DATA_ACCESS`·`RECALL_ON_OPEN`·`OFFLINE`).
    pub fn has_recall_attrs(&self) -> bool {
        has_recall_attrs(self.attributes)
    }

    /// 클라우드 자리표시자로 볼 표시가 하나라도 있다(태그 또는 회수 속성) — 삭제·이동·해시 거부 기준(§0).
    pub fn is_cloud_placeholder(&self) -> bool {
        self.is_cloud_tagged() || self.has_recall_attrs()
    }

    /// 여는 것만으로 원격에서 가져오는 항목 — 이 모듈은 열지 않는다.
    pub fn open_would_recall(&self) -> bool {
        self.attributes & ATTR_RECALL_ON_OPEN != 0
    }

    pub(crate) fn from_find_data(d: &WIN32_FIND_DATAW) -> DirEntry {
        let end = d.cFileName.iter().position(|&c| c == 0).unwrap_or(d.cFileName.len());
        let attributes = d.dwFileAttributes;
        let reparse_tag = if attributes & ATTR_REPARSE_POINT != 0 { d.dwReserved0 } else { 0 };
        let size = if attributes & ATTR_DIRECTORY != 0 {
            0
        } else {
            (u64::from(d.nFileSizeHigh) << 32) | u64::from(d.nFileSizeLow)
        };
        DirEntry {
            name: OsString::from_wide(&d.cFileName[..end]),
            attributes,
            reparse_tag,
            size,
            last_write_ms: filetime_to_unix_ms(filetime_u64(d.ftLastWriteTime)),
        }
    }
}

/// `FindFirstFileExW` 검색 핸들 — drop 에서 `FindClose`.
struct FindHandle(HANDLE);

impl Drop for FindHandle {
    fn drop(&mut self) {
        if !self.0.is_invalid() {
            // SAFETY: FindFirstFileExW 가 준 유효한 검색 핸들이고 한 번만 닫는다.
            unsafe {
                let _ = FindClose(self.0);
            }
        }
    }
}

/// 열거가 끝까지 갔는지.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ListOutcome {
    Complete,
    /// 콜백이 `ControlFlow::Break` 로 멈췄다.
    Stopped,
}

/// 폴더 바로 아래 항목을 하나씩 콜백으로 넘긴다(`.`·`..` 제외, 정렬 없음). 폴더가 이름 대리 재분석 지점이어도
/// OS 는 따라가서 열거하므로 **호출자는 대상이 이름 대리가 아님을 먼저 확인**한다([`walk`] 는 확인한다).
/// 항목이 하나도 없어 OS 가 `ERROR_FILE_NOT_FOUND` 를 주면(드라이브 루트 등) 빈 폴더로 본다.
pub fn list_dir(dir: &Path, on_entry: &mut dyn FnMut(DirEntry) -> ControlFlow<()>) -> Result<ListOutcome, FsError> {
    let mut pattern = verbatim_wide(dir)?;
    pattern.pop(); // NUL
    if pattern.last() != Some(&u16::from(b'\\')) {
        pattern.push(u16::from(b'\\'));
    }
    pattern.push(u16::from(b'*'));
    pattern.push(0);

    let mut data = WIN32_FIND_DATAW::default();
    // SAFETY: pattern 은 NUL 로 끝나는 UTF-16, data 는 WIN32_FIND_DATAW 크기의 쓰기 가능한 자리, 검색 필터는 NULL
    // (문서: 지원되는 검색 방식 중 필터가 필요한 것은 없다).
    let first = unsafe {
        FindFirstFileExW(
            PCWSTR(pattern.as_ptr()),
            FindExInfoBasic,
            (&mut data as *mut WIN32_FIND_DATAW).cast(),
            FindExSearchNameMatch,
            None,
            FIND_FIRST_EX_LARGE_FETCH,
        )
    };
    let handle = match first {
        Ok(h) => FindHandle(h),
        Err(e) => {
            let code = win32_code(e.code().0 as u32);
            if code == ERROR_FILE_NOT_FOUND {
                return Ok(ListOutcome::Complete);
            }
            return Err(FsError::os("FindFirstFileExW", code));
        }
    };
    loop {
        let is_dot = {
            let n = &data.cFileName;
            (n[0] == u16::from(b'.') && n[1] == 0) || (n[0] == u16::from(b'.') && n[1] == u16::from(b'.') && n[2] == 0)
        };
        if !is_dot && on_entry(DirEntry::from_find_data(&data)).is_break() {
            return Ok(ListOutcome::Stopped);
        }
        // SAFETY: handle 은 유효한 검색 핸들, data 는 쓰기 가능한 WIN32_FIND_DATAW.
        if let Err(e) = unsafe { FindNextFileW(handle.0, &mut data) } {
            let code = win32_code(e.code().0 as u32);
            if code == ERROR_NO_MORE_FILES {
                return Ok(ListOutcome::Complete);
            }
            return Err(FsError::os("FindNextFileW", code));
        }
    }
}

/// [`walk`] 콜백의 대답.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Visit {
    /// 이 항목이 폴더면 들어간다(이름 대리 재분석 지점이면 무시 — 절대 들어가지 않는다). 파일이면 [`Visit::Skip`] 과 같다.
    Descend,
    Skip,
    /// 걷기를 멈춘다(취소·상한).
    Stop,
}

/// 걷기 중 콜백이 받는 것.
#[derive(Debug)]
pub enum WalkEvent<'a> {
    Entry {
        /// 항목의 전체 경로(`\\?\` 없는 보통 모양 — 루트가 보통 모양이면).
        path: &'a Path,
        /// 루트 바로 아래 = 1.
        depth: usize,
        entry: &'a DirEntry,
    },
    /// 들어가려던 폴더를 열거하지 못했다(권한·사라짐 등). 걷기는 계속된다(콜백이 `Stop` 을 주면 멈춤).
    DirError { path: &'a Path, depth: usize, error: FsError },
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct WalkSummary {
    pub entries: u64,
    pub dirs_listed: u64,
    pub dir_errors: u64,
    /// 이름 대리 재분석 지점이라 들어가지 않은 폴더 수.
    pub surrogates_not_followed: u64,
    pub stopped: bool,
}

/// `root` 아래를 반복 스택으로 걷는다(재귀 없음, 정렬 없음). 루트가 없거나 폴더가 아니거나 **이름 대리 재분석
/// 지점이면** 걷지 않고 오류(`Refused("root_is_name_surrogate")`). 들어가는 것은 콜백이 `Descend` 를 준 진짜 폴더뿐.
/// 메모리: 아직 열거하지 않은 폴더 경로만 쌓는다(항목을 모아 두지 않는다).
pub fn walk(root: &Path, visit: &mut dyn FnMut(WalkEvent<'_>) -> Visit) -> Result<WalkSummary, FsError> {
    let info = stat_no_follow(root)?;
    if info.is_name_surrogate() {
        return Err(FsError::Refused("root_is_name_surrogate"));
    }
    if !info.is_directory {
        return Err(FsError::Refused("root_not_directory"));
    }
    let mut summary = WalkSummary::default();
    let mut stack: Vec<(PathBuf, usize)> = vec![(root.to_path_buf(), 0)];
    while let Some((dir, depth)) = stack.pop() {
        let mut stop = false;
        let listed = list_dir(&dir, &mut |entry| {
            summary.entries += 1;
            let path = dir.join(&entry.name);
            let answer = visit(WalkEvent::Entry { path: &path, depth: depth + 1, entry: &entry });
            match answer {
                Visit::Stop => {
                    stop = true;
                    return ControlFlow::Break(());
                }
                Visit::Descend if entry.is_dir() => {
                    if entry.is_name_surrogate() {
                        summary.surrogates_not_followed += 1;
                    } else {
                        stack.push((path, depth + 1));
                    }
                }
                Visit::Descend | Visit::Skip => {}
            }
            ControlFlow::Continue(())
        });
        match listed {
            Ok(_) => summary.dirs_listed += 1,
            Err(error) => {
                summary.dir_errors += 1;
                if visit(WalkEvent::DirError { path: &dir, depth, error }) == Visit::Stop {
                    stop = true;
                }
            }
        }
        if stop {
            summary.stopped = true;
            break;
        }
    }
    Ok(summary)
}

/// 파일을 하나로 알아보는 값 — 볼륨 일련번호 + 파일 ID. 같은 [`FileIdSource`] 끼리만 비교한다.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct FileId {
    pub volume_serial: u64,
    pub id: [u8; 16],
    pub source: FileIdSource,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum FileIdSource {
    /// `FileIdInfo`(128비트 ID, 64비트 일련번호)
    FileIdInfo,
    /// `GetFileInformationByHandle`(64비트 인덱스를 앞 8바이트에, 32비트 일련번호) — `FileIdInfo` 를 못 줄 때
    ByHandleInfo,
}

/// 핸들로 읽은 메타데이터(재분석 지점을 따라가지 않고 연 핸들).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct HandleInfo {
    pub attributes: u32,
    /// 재분석 지점이 아니면 0.
    pub reparse_tag: u32,
    /// 이 파일에 할당된 공간(바이트) — 클라우드 온라인 전용 효과 지표(S-3 발견 2).
    pub allocation_size: u64,
    pub end_of_file: u64,
    pub is_directory: bool,
    pub number_of_links: u32,
    pub last_write_ms: i64,
    /// `FILE_BASIC_INFO.ChangeTime` — 내용·속성·이름(이동 포함)이 바뀐 시각. 이동·복사가 보존하는 수정 시각과 달리 이름
    /// 바꾸기에도 새로 잡힌다. 파일 시스템이 주지 않으면(FAT·exFAT 의 0) 아주 이른 값이 되어 비교에서 걸리지 않는다.
    pub change_ms: i64,
    /// `FILE_BASIC_INFO.CreationTime` — 복사로 새로 만든 파일은 새 값(0 이면 위와 같다).
    pub creation_ms: i64,
    pub file_id: FileId,
}

impl HandleInfo {
    pub fn is_reparse_point(&self) -> bool {
        self.attributes & ATTR_REPARSE_POINT != 0
    }

    pub fn is_name_surrogate(&self) -> bool {
        self.is_reparse_point() && is_name_surrogate_tag(self.reparse_tag)
    }

    pub fn is_cloud_placeholder(&self) -> bool {
        (self.is_reparse_point() && is_cloud_tag(self.reparse_tag)) || has_recall_attrs(self.attributes)
    }
}

/// 경로를 **따라가지 않고**(정션·심볼릭 링크면 그 링크 자신) 속성 읽기 권한만으로 열어 [`HandleInfo`] 를 읽는다.
/// 공유는 읽기·쓰기·삭제 모두 허용 — 다른 프로그램의 열기를 막지 않는다. 데이터는 읽지 않는다.
/// **열거에서 `RECALL_ON_OPEN` 으로 보인 항목에는 부르지 않는다**(여는 것만으로 가져온다 — 문서).
pub fn stat_no_follow(path: &Path) -> Result<HandleInfo, FsError> {
    let wide = verbatim_wide(path)?;
    // SAFETY: wide 는 NUL 로 끝나는 UTF-16. 보안 속성·템플릿 없음.
    let handle = unsafe {
        CreateFileW(
            PCWSTR(wide.as_ptr()),
            FILE_READ_ATTRIBUTES.0,
            FILE_SHARE_READ | FILE_SHARE_WRITE | FILE_SHARE_DELETE,
            None,
            OPEN_EXISTING,
            FILE_FLAG_BACKUP_SEMANTICS | FILE_FLAG_OPEN_REPARSE_POINT,
            None,
        )
    }
    .map_err(|e| FsError::from_win("CreateFileW", &e))?;
    let owned = OwnedHandle(handle);
    info_by_handle(owned.0)
}

/// 이미 연 핸들(속성 읽기 권한 이상)의 메타데이터. R3-T3 이 자기 핸들(잠금 탐침·해시 읽기)에 다시 쓴다.
pub fn info_by_handle(h: HANDLE) -> Result<HandleInfo, FsError> {
    let tag: FILE_ATTRIBUTE_TAG_INFO = query(h, FileAttributeTagInfo, "GetFileInformationByHandleEx(FileAttributeTagInfo)")?;
    let std_info: FILE_STANDARD_INFO = query(h, FileStandardInfo, "GetFileInformationByHandleEx(FileStandardInfo)")?;
    let basic: FILE_BASIC_INFO = query(h, FileBasicInfo, "GetFileInformationByHandleEx(FileBasicInfo)")?;
    let file_id = match query::<FILE_ID_INFO>(h, FileIdInfo, "GetFileInformationByHandleEx(FileIdInfo)") {
        Ok(id) => FileId { volume_serial: id.VolumeSerialNumber, id: id.FileId.Identifier, source: FileIdSource::FileIdInfo },
        Err(_) => {
            let mut bh = BY_HANDLE_FILE_INFORMATION::default();
            // SAFETY: h 는 유효한 핸들, bh 는 쓰기 가능한 구조체.
            unsafe { GetFileInformationByHandle(h, &mut bh) }
                .map_err(|e| FsError::from_win("GetFileInformationByHandle", &e))?;
            let index = (u64::from(bh.nFileIndexHigh) << 32) | u64::from(bh.nFileIndexLow);
            let mut id = [0u8; 16];
            id[..8].copy_from_slice(&index.to_le_bytes());
            FileId { volume_serial: u64::from(bh.dwVolumeSerialNumber), id, source: FileIdSource::ByHandleInfo }
        }
    };
    let attributes = tag.FileAttributes;
    Ok(HandleInfo {
        attributes,
        reparse_tag: if attributes & ATTR_REPARSE_POINT != 0 { tag.ReparseTag } else { 0 },
        allocation_size: u64::try_from(std_info.AllocationSize).unwrap_or(0),
        end_of_file: u64::try_from(std_info.EndOfFile).unwrap_or(0),
        is_directory: std_info.Directory || attributes & ATTR_DIRECTORY != 0,
        number_of_links: std_info.NumberOfLinks,
        last_write_ms: filetime_to_unix_ms(u64::try_from(basic.LastWriteTime).unwrap_or(0)),
        change_ms: filetime_to_unix_ms(u64::try_from(basic.ChangeTime).unwrap_or(0)),
        creation_ms: filetime_to_unix_ms(u64::try_from(basic.CreationTime).unwrap_or(0)),
        file_id,
    })
}

fn query<T: Default>(h: HANDLE, class: FILE_INFO_BY_HANDLE_CLASS, api: &'static str) -> Result<T, FsError> {
    let mut out = T::default();
    let size = u32::try_from(std::mem::size_of::<T>()).map_err(|_| FsError::os(api, 0))?;
    // SAFETY: out 은 class 가 요구하는 구조체 T 의 쓰기 가능한 자리이고 size 는 그 크기다.
    unsafe { GetFileInformationByHandleEx(h, class, (&mut out as *mut T).cast(), size) }
        .map_err(|e| FsError::from_win(api, &e))?;
    Ok(out)
}

/// 부모 폴더 안에서 **이름이 정확히 같은** 항목 하나를 찾는다(부모 전체를 열거하지 않는다 — R3-T1 권고). 열지 않으므로
/// `RECALL_ON_OPEN` 자리표시자도 안전하다.
///
/// 공식 문서 대조(FindFirstFileExW, 2026-11-12): `lpFileName` 은 "폴더 + 파일 이름", 이름에 `*`·`?` 를 넣으면 와일드카드다.
/// 끝이 `\` 이면 안 된다. 와일드카드를 넣지 않아도 OS 는 **짧은(8.3) 이름**으로도 맞춰 주므로 돌려받은 긴 이름이 찾는
/// 이름과 같은지(대소문자 무시) 다시 본다 — 짧은 이름으로만 맞은 항목은 "없음". 와일드카드 문자(`*`·`?`·`<`·`>`·`"`)·
/// `\`·`/`·`:`·빈 이름은 거부(`BadPath`). 없으면 `Ok(None)`.
pub fn find_by_name(parent: &Path, name: &str) -> Result<Option<DirEntry>, FsError> {
    if name.is_empty() || name == "." || name == ".." || name.chars().any(|c| matches!(c, '*' | '?' | '<' | '>' | '"' | '\\' | '/' | ':')) {
        return Err(FsError::BadPath("find_name"));
    }
    let mut pattern = verbatim_wide(parent)?;
    pattern.pop(); // NUL
    if pattern.last() != Some(&u16::from(b'\\')) {
        pattern.push(u16::from(b'\\'));
    }
    pattern.extend(name.encode_utf16());
    pattern.push(0);
    let want = name.to_lowercase();
    let mut data = WIN32_FIND_DATAW::default();
    // SAFETY: pattern 은 NUL 로 끝나는 UTF-16, data 는 쓰기 가능한 WIN32_FIND_DATAW, 필터 없음.
    let first = unsafe {
        FindFirstFileExW(
            PCWSTR(pattern.as_ptr()),
            FindExInfoBasic,
            (&mut data as *mut WIN32_FIND_DATAW).cast(),
            FindExSearchNameMatch,
            None,
            windows::Win32::Storage::FileSystem::FIND_FIRST_EX_FLAGS(0),
        )
    };
    let handle = match first {
        Ok(h) => FindHandle(h),
        Err(e) => {
            let code = win32_code(e.code().0 as u32);
            if code == ERROR_FILE_NOT_FOUND {
                return Ok(None);
            }
            return Err(FsError::os("FindFirstFileExW", code));
        }
    };
    loop {
        let entry = DirEntry::from_find_data(&data);
        if entry.name.to_str().is_some_and(|n| n.to_lowercase() == want) {
            return Ok(Some(entry));
        }
        // SAFETY: handle 은 유효한 검색 핸들, data 는 쓰기 가능한 WIN32_FIND_DATAW.
        if let Err(e) = unsafe { FindNextFileW(handle.0, &mut data) } {
            let code = win32_code(e.code().0 as u32);
            if code == ERROR_NO_MORE_FILES {
                return Ok(None);
            }
            return Err(FsError::os("FindNextFileW", code));
        }
    }
}

/// 열린 핸들이 실제로 가리키는 경로(재분석 지점을 모두 푼 "최종 경로") — 볼륨 GUID 모양
/// (`\\?\Volume{…}\…`). 삭제·이동 직전에 대상이 증서의 항목 안에 있는지 확인하는 데 쓴다(사이에 정션이 바뀐 경우 거부).
///
/// 공식 문서 대조(GetFinalPathNameByHandleW, 2026-11-12): `VOLUME_NAME_GUID` 면 `\\?\Volume{…}\` 로 시작. 반환 = 쓴
/// 길이(NUL 제외), 버퍼가 작으면 필요한 길이(NUL 포함), 실패 0. 마운트 관리자를 쓰지 않은 드라이버의 볼륨이면 GUID·DOS
/// 모양이 실패한다 — 그때는 오류(호출자는 거부 쪽).
pub fn final_path_guid(h: HANDLE) -> Result<String, FsError> {
    use windows::Win32::Storage::FileSystem::{FILE_NAME_NORMALIZED, GETFINALPATHNAMEBYHANDLE_FLAGS, GetFinalPathNameByHandleW, VOLUME_NAME_GUID};
    let mut cap = 512usize;
    loop {
        let mut buf = vec![0u16; cap];
        // SAFETY: h 는 유효한 핸들, buf 는 cap 칸 쓰기 가능한 버퍼.
        let n = unsafe { GetFinalPathNameByHandleW(h, &mut buf, GETFINALPATHNAMEBYHANDLE_FLAGS(FILE_NAME_NORMALIZED.0 | VOLUME_NAME_GUID.0)) } as usize;
        if n == 0 {
            // SAFETY: 바로 앞 호출의 마지막 오류를 읽는다.
            let last = unsafe { GetLastError() };
            return Err(FsError::os("GetFinalPathNameByHandleW", i64::from(last.0)));
        }
        if n < cap {
            return String::from_utf16(&buf[..n]).map_err(|_| FsError::BadPath("final_path_not_unicode"));
        }
        if n > 40_000 {
            return Err(FsError::os("GetFinalPathNameByHandleW", 0));
        }
        cap = n + 1;
    }
}

/// 잠금 탐침 결과.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum LockProbe {
    /// 지금 지우거나 옮길 수 있다(다른 프로그램이 삭제 공유를 막지 않음).
    Free,
    /// 다른 프로그램이 공유를 허락하지 않고 열어 두었다(`ERROR_SHARING_VIOLATION`).
    Locked,
    /// 사라졌다.
    Gone,
}

/// 잠금 탐침(MASTERPLAN-R3 D-6 ④): 대상을 `DELETE` 접근 + 공유 전부 허용 + 재분석 지점 따라가지 않음으로 열어 보고 바로
/// 닫는다. **아무것도 바꾸지 않는다**(지우기 표시 없음) — 공유 위반이면 잠김. 우리 쪽 공유가 전부 허용이라 탐침이 다른
/// 프로그램의 열기를 막지 않는다(공식 문서 CreateFileW `dwShareMode`: 기존 핸들의 공유 방식과 충돌하는 접근을 요청하면
/// `ERROR_SHARING_VIOLATION`).
pub fn probe_delete_lock(path: &Path) -> Result<LockProbe, FsError> {
    const DELETE_ACCESS: u32 = 0x0001_0000;
    match super::open_no_follow(path, DELETE_ACCESS | FILE_READ_ATTRIBUTES.0) {
        Ok(_h) => Ok(LockProbe::Free),
        Err(e) if e.is_sharing_violation() => Ok(LockProbe::Locked),
        Err(e) if e.is_not_found() => Ok(LockProbe::Gone),
        Err(e) => Err(e),
    }
}

/// `GetCompressedFileSizeW` — 실제 디스크 사용량. **심볼릭 링크면 대상 크기**를 주므로 이름 대리 항목에는 쓰지 않는다
/// (그래서 공개 입구는 항목을 확인하는 [`local_size`]).
fn compressed_size(path: &Path) -> Result<u64, FsError> {
    let wide = verbatim_wide(path)?;
    let mut high = 0u32;
    // SAFETY: 마지막 오류를 0 으로 둔 뒤 호출한다(문서: 반환이 INVALID_FILE_SIZE 이면 GetLastError 로 성공 여부를 가린다).
    let (low, last) = unsafe {
        SetLastError(WIN32_ERROR(0));
        let low = GetCompressedFileSizeW(PCWSTR(wide.as_ptr()), Some(&mut high));
        (low, GetLastError())
    };
    if low == INVALID_FILE_SIZE && last.0 != 0 {
        return Err(FsError::os("GetCompressedFileSizeW", i64::from(last.0)));
    }
    Ok((u64::from(high) << 32) | u64::from(low))
}

/// `FILE_ATTRIBUTE_COMPRESSED`(공식 문서 "File Attribute Constants" = 2048 = 0x800 — 단위 시험이 windows 크레이트 상수와
/// 대조). NTFS 압축 파일·폴더. 속성 비트 표(`fsops/mod.rs`)는 이 회차 범위 밖이라 쓰는 곳(여기) 하나에 둔다.
pub const ATTR_COMPRESSED: u32 = 0x0000_0800;

/// 항목이 이 디스크에서 실제로 차지하는 바이트("로컬 차지" — D-3).
/// - 이름 대리 재분석 지점 → `Refused("name_surrogate")`(크기를 세지 않는다 — 스캔은 0 + "링크" 표식)
/// - 폴더 → `Refused("directory")`(폴더 합계는 스캔이 더한다)
/// - `RECALL_ON_OPEN`(로컬에 실체 없음) → 0, 열지 않는다
/// - `RECALL_ON_DATA_ACCESS`·`OFFLINE` → `GetCompressedFileSizeW`(내려받기 없음)
/// - `SPARSE_FILE`·`COMPRESSED`(R3-D8 O-5) → `GetCompressedFileSizeW`. 공식 문서: 압축 파일이면 압축된 크기, 희소 파일이면
///   희소 크기(실제 할당), 둘 다 아니면 실제 파일 크기(`GetFileSize` 와 같음)를 준다 — 열거(논리) 크기로 세면 희소·압축
///   파일이 로컬 차지보다 크게 잡힌다(T7B §7.6: 희소 시험 파일이 `profile_large` 합계를 부풀림). 이 호출이 실패하면(권한 등)
///   열거 크기로 센다 — 이 파일들은 로컬에 실체가 있으므로 0 이 아니라 위쪽 값(논리 크기)이 보수 쪽이다.
/// - 그 밖 → 열거 크기 그대로
pub fn local_size(path: &Path, entry: &DirEntry) -> Result<u64, FsError> {
    if entry.is_name_surrogate() {
        return Err(FsError::Refused("name_surrogate"));
    }
    if entry.is_dir() {
        return Err(FsError::Refused("directory"));
    }
    if entry.open_would_recall() {
        return Ok(0);
    }
    if entry.attributes & (ATTR_RECALL_ON_DATA_ACCESS | ATTR_OFFLINE) != 0 {
        return compressed_size(path);
    }
    if entry.attributes & (ATTR_SPARSE_FILE | ATTR_COMPRESSED) != 0 {
        return Ok(compressed_size(path).unwrap_or(entry.size));
    }
    Ok(entry.size)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn entry(attributes: u32, tag: u32) -> DirEntry {
        DirEntry { name: "x".into(), attributes, reparse_tag: tag, size: 10, last_write_ms: 0 }
    }

    #[test]
    fn surrogate_needs_reparse_attribute() {
        // 속성에 REPARSE_POINT 가 없으면 태그 값이 있어도 이름 대리로 보지 않는다(dwReserved0 = 정의되지 않음)
        assert!(!entry(ATTR_DIRECTORY, super::super::IO_REPARSE_TAG_MOUNT_POINT).is_name_surrogate());
        assert!(entry(ATTR_DIRECTORY | ATTR_REPARSE_POINT, super::super::IO_REPARSE_TAG_MOUNT_POINT).is_name_surrogate());
        assert!(entry(ATTR_REPARSE_POINT, 0x9000_601A).is_cloud_placeholder());
        assert!(entry(ATTR_RECALL_ON_DATA_ACCESS, 0).is_cloud_placeholder(), "태그를 못 봐도 회수 속성으로");
        assert!(!entry(0x20, 0).is_cloud_placeholder());
    }

    #[test]
    fn local_size_rules_without_io() {
        let p = Path::new(r"C:\does-not-matter");
        assert_eq!(
            local_size(p, &entry(ATTR_REPARSE_POINT, super::super::IO_REPARSE_TAG_SYMLINK)),
            Err(FsError::Refused("name_surrogate"))
        );
        assert_eq!(local_size(p, &entry(ATTR_DIRECTORY, 0)), Err(FsError::Refused("directory")));
        assert_eq!(local_size(p, &entry(ATTR_RECALL_ON_OPEN, 0)), Ok(0));
        assert_eq!(local_size(p, &entry(0x20, 0)), Ok(10));
        // 희소·압축 파일은 GetCompressedFileSizeW — 없는 경로라 실패하면 열거 크기(보수 쪽)
        assert_eq!(local_size(p, &entry(ATTR_SPARSE_FILE, 0)), Ok(10));
        assert_eq!(local_size(p, &entry(ATTR_COMPRESSED, 0)), Ok(10));
    }

    #[test]
    fn compressed_attribute_matches_windows_constant() {
        use windows::Win32::Storage::FileSystem::{FILE_ATTRIBUTE_COMPRESSED, FILE_ATTRIBUTE_SPARSE_FILE};
        assert_eq!(ATTR_COMPRESSED, FILE_ATTRIBUTE_COMPRESSED.0);
        assert_eq!(ATTR_SPARSE_FILE, FILE_ATTRIBUTE_SPARSE_FILE.0);
    }
}
