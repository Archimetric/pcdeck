//! 내려받은 설치 파일 (SPEC-R6 §4.6 `[M-6]` `[R-5]`) — `<데이터 폴더>\updates\` 하나만 쓴다. **이 저장소에서 업데이트 파일을 지우는
//! 유일한 위치**(`tools/check_cleanup_paths.py` 허용 1곳 — CTO 결정 2026-11-20 [위임] SPEC-R6 §4.6).
//!
//! ## 내려받기 (`PartFile` → `ReadyInstaller`)
//! 1. `pcdeck-setup-<버전>.exe.part` 를 **새로**(`CREATE_NEW` — 같은 이름이 있으면 실패, 재분석 지점을 따라가지 않음) 배타 쓰기로 만들고,
//!    받으면서 SHA-256 을 계산하고 크기를 센다(목록의 `size` 를 넘는 순간 멈춤 — Content-Length 를 믿지 않음).
//! 2. 쓰기 핸들을 닫고 크기·해시를 대조한다(다르면 `.part` 를 지우고 `HASH_MISMATCH`).
//! 3. **읽기 + 삭제(이름 바꾸기) 권한, 공유는 READ 만** 인 핸들로 다시 열어 해시를 한 번 더 대조한다 — 이 핸들이 열려 있는 동안 다른
//!    누구도 쓰기·삭제·이름 바꾸기로 열 수 없다(CreateFileW `dwShareMode`: "If this flag is not specified, but the file … has been
//!    opened for … access, the function fails").
//! 4. 그 핸들을 쥔 채 **같은 핸들로** `.part` 를 떼는 이름 바꾸기(`SetFileInformationByHandle(FileRenameInfo)`, 덮어쓰기 없음). 이름
//!    바꾸기에는 삭제 권한이 필요하고("Delete access allows both delete and rename operations"), 우리 핸들이 공유 DELETE 를 주지 않으므로
//!    `MoveFileExW` 같은 이름 기반 호출은 이 시점에 실패한다 → 명세 §4.6 의 "읽기 전용 핸들을 쥔 채 이름 바꾸기" 는 **삭제 권한이 든
//!    핸들로만** 가능하다(명세 변경 제안 — S4-RESULT).
//! 5. [`ReadyInstaller`] = 준비된 경로 + 쥔 핸들. 설치기 실행·앱 종료는 S5/S6. 실행 중 파일과 공유 모드의 충돌은 S4 실측(S4-RESULT).
//!
//! 파일 이름의 `<버전>` 은 서명 통과 + 모양 검사 뒤의 [`Version`] 으로만 만든다.
//!
//! ## 정리 (시작할 때, [`cleanup`])
//! 비재귀. 이름이 `^pcdeck-setup-\d+\.\d+\.\d+\.exe(\.part)?$` 이고 재분석 지점이 아닌 **파일** 중 현재 버전 이하와 `.part` 만 지운다.
//! `updates` 자체가 재분석 지점이면 정리하지 않는다(내려받기도 거부).

use super::version::Version;
use crate::home::DataHome;
use crate::storage::fsops::hash::Sha256;
use std::fs::{File, OpenOptions};
use std::io::{Read, Write};
use std::os::windows::fs::{MetadataExt, OpenOptionsExt};
use std::os::windows::io::AsRawHandle;
use std::path::{Path, PathBuf};
use windows::Win32::Foundation::{GENERIC_READ, HANDLE};
use windows::Win32::Storage::FileSystem::{
    DELETE, FILE_ATTRIBUTE_REPARSE_POINT, FILE_FLAG_OPEN_REPARSE_POINT, FILE_RENAME_INFO, FILE_SHARE_READ, FileRenameInfo,
    SetFileInformationByHandle,
};

/// 데이터 폴더 아래 업데이트 폴더 이름.
pub const UPDATES_DIR: &str = "updates";
/// 설치 파일 상한(§4.1 "설치 파일 64 MiB").
pub const MAX_INSTALLER_BYTES: u64 = 64 * 1024 * 1024;
const NAME_PREFIX: &str = "pcdeck-setup-";
const READ_CHUNK: usize = 64 * 1024;

/// 파일 단계 실패.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum FileError {
    /// 크기가 목록과 다르다(넘침·모자람) → `HASH_MISMATCH`
    Size,
    /// SHA-256 이 목록과 다르다(처음 또는 다시 연 핸들의 재대조) → `HASH_MISMATCH`
    Hash,
    /// `updates` 또는 대상 이름이 재분석 지점 — 따라가지도 쓰지도 않는다
    Reparse,
    /// 디스크 입출력 실패(OS 오류 번호, 없으면 0)
    Io(i32),
}

fn io(e: &std::io::Error) -> FileError {
    FileError::Io(e.raw_os_error().unwrap_or(0))
}

fn is_reparse(m: &std::fs::Metadata) -> bool {
    m.file_attributes() & FILE_ATTRIBUTE_REPARSE_POINT.0 != 0
}

/// 업데이트 폴더 경로(데이터 폴더 보호 규칙 통과).
pub fn updates_dir(home: &DataHome) -> Option<PathBuf> {
    let dir = home.root().join(UPDATES_DIR);
    home.guard_path(&dir).ok()?;
    Some(dir)
}

pub fn installer_name(v: Version) -> String {
    format!("{NAME_PREFIX}{v}.exe")
}

pub fn part_name(v: Version) -> String {
    format!("{NAME_PREFIX}{v}.exe.part")
}

/// 우리 파일 하나를 지운다 — 재분석 지점이 아니고 일반 파일일 때만. 이 파일의 유일한 삭제 호출.
fn remove_own(path: &Path) -> Result<bool, FileError> {
    match std::fs::symlink_metadata(path) {
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(false),
        Err(e) => Err(io(&e)),
        Ok(m) if is_reparse(&m) || !m.file_type().is_file() => Err(FileError::Reparse),
        Ok(_) => std::fs::remove_file(path).map(|()| true).map_err(|e| io(&e)),
    }
}

/// 폴더를 확인(없으면 만듦). 재분석 지점이면 거부.
fn ensure_dir(dir: &Path) -> Result<(), FileError> {
    match std::fs::symlink_metadata(dir) {
        Ok(m) if is_reparse(&m) || !m.is_dir() => Err(FileError::Reparse),
        Ok(_) => Ok(()),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => std::fs::create_dir_all(dir).map_err(|e| io(&e)),
        Err(e) => Err(io(&e)),
    }
}

/// 정리 결과(건수만).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct CleanupReport {
    pub removed: u32,
    pub kept: u32,
    pub skipped_reparse: u32,
    pub failed: u32,
    /// `updates` 자체가 재분석 지점이라 아무것도 보지 않았다
    pub dir_refused: bool,
}

/// 이름 → (세 정수, `.part` 인가). `^pcdeck-setup-\d+\.\d+\.\d+\.exe(\.part)?$`(ASCII 숫자). 정수가 u64 를 넘으면 `u64::MAX`.
pub fn parse_name(name: &str) -> Option<([u64; 3], bool)> {
    let rest = name.strip_prefix(NAME_PREFIX)?;
    let (mid, part) = match rest.strip_suffix(".exe.part") {
        Some(m) => (m, true),
        None => (rest.strip_suffix(".exe")?, false),
    };
    let mut nums = [0u64; 3];
    let mut it = mid.split('.');
    for n in &mut nums {
        let s = it.next()?;
        if s.is_empty() || !s.bytes().all(|b| b.is_ascii_digit()) {
            return None;
        }
        *n = s.parse().unwrap_or(u64::MAX);
    }
    if it.next().is_some() {
        return None;
    }
    Some((nums, part))
}

/// 시작 때 정리(§4.6). 실패는 건수로만(다음 시작에 다시).
pub fn cleanup(dir: &Path, current: Version) -> CleanupReport {
    let mut r = CleanupReport::default();
    match std::fs::symlink_metadata(dir) {
        Ok(m) if is_reparse(&m) || !m.is_dir() => {
            r.dir_refused = true;
            return r;
        }
        Ok(_) => {}
        Err(_) => return r,
    }
    let Ok(entries) = std::fs::read_dir(dir) else {
        return r;
    };
    let cur = [u64::from(current.0), u64::from(current.1), u64::from(current.2)];
    for entry in entries.flatten() {
        let name = entry.file_name();
        let Some((nums, part)) = name.to_str().and_then(parse_name) else {
            continue;
        };
        if !(part || nums <= cur) {
            r.kept += 1;
            continue;
        }
        match remove_own(&entry.path()) {
            Ok(true) => r.removed += 1,
            Ok(false) => {}
            Err(FileError::Reparse) => r.skipped_reparse += 1,
            Err(_) => r.failed += 1,
        }
    }
    r
}

/// 받는 중인 `.part`. 끝내지 않고 버려지면(drop) `.part` 를 지운다.
pub struct PartFile {
    file: Option<File>,
    part: PathBuf,
    target: PathBuf,
    version: Version,
    hasher: Option<Sha256>,
    written: u64,
    limit: u64,
    error: Option<FileError>,
    done: bool,
}

impl std::fmt::Debug for PartFile {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "PartFile({} {} bytes)", self.version, self.written)
    }
}

impl PartFile {
    /// `dir` 에 `.part` 를 새로 만든다. `limit` = 목록의 `size`(그 이상 받으면 멈춤).
    pub fn create(dir: &Path, version: Version, limit: u64) -> Result<PartFile, FileError> {
        ensure_dir(dir)?;
        let part = dir.join(part_name(version));
        let target = dir.join(installer_name(version));
        remove_own(&part)?;
        let hasher = Sha256::new().map_err(|_| FileError::Io(0))?;
        let file = OpenOptions::new()
            .write(true)
            .create_new(true)
            .share_mode(0)
            .custom_flags(FILE_FLAG_OPEN_REPARSE_POINT.0)
            .open(&part)
            .map_err(|e| io(&e))?;
        Ok(PartFile { file: Some(file), part, target, version, hasher: Some(hasher), written: 0, limit, error: None, done: false })
    }

    /// 조각 하나 쓰기. `false` = 멈춤(상한 초과 → [`FileError::Size`], 쓰기·해시 실패 → [`FileError::Io`]).
    pub fn write(&mut self, chunk: &[u8]) -> bool {
        if self.error.is_some() {
            return false;
        }
        let next = self.written.saturating_add(chunk.len() as u64);
        if next > self.limit {
            self.error = Some(FileError::Size);
            return false;
        }
        let (Some(f), Some(h)) = (self.file.as_mut(), self.hasher.as_mut()) else {
            self.error = Some(FileError::Io(0));
            return false;
        };
        if let Err(e) = f.write_all(chunk) {
            self.error = Some(io(&e));
            return false;
        }
        if h.update(chunk).is_err() {
            self.error = Some(FileError::Io(0));
            return false;
        }
        self.written = next;
        true
    }

    /// 쓰는 중 생긴 오류(멈춘 이유).
    pub fn error(&self) -> Option<FileError> {
        self.error
    }

    /// 크기·해시 대조 → 다시 열어 재대조 → 핸들을 쥔 채 이름 바꾸기. 실패하면 `.part` 를 지운다.
    pub fn finish(mut self, size: u64, sha256: &[u8; 32]) -> Result<ReadyInstaller, FileError> {
        if let Some(e) = self.error {
            return Err(e);
        }
        if let Some(f) = self.file.take() {
            f.sync_all().map_err(|e| io(&e))?;
        }
        if self.written != size {
            return Err(FileError::Size);
        }
        let first = self.hasher.take().ok_or(FileError::Io(0))?.finish().map_err(|_| FileError::Io(0))?;
        if !crate::peers::crypto::constant_time_eq(&first, sha256) {
            return Err(FileError::Hash);
        }
        let held = open_held(&self.part)?;
        let meta = held.metadata().map_err(|e| io(&e))?;
        if is_reparse(&meta) || meta.len() != size {
            return Err(FileError::Size);
        }
        if !crate::peers::crypto::constant_time_eq(&hash_handle(&held)?, sha256) {
            return Err(FileError::Hash);
        }
        // 같은 이름의 지난 준비 파일(같은 버전)이 있으면 치운다 — 재분석 지점이면 거부.
        remove_own(&self.target)?;
        rename_by_handle(&held, &self.target)?;
        self.done = true;
        Ok(ReadyInstaller { path: self.target.clone(), version: self.version, file: held })
    }
}

impl Drop for PartFile {
    fn drop(&mut self) {
        if !self.done {
            drop(self.file.take());
            let _ = remove_own(&self.part);
        }
    }
}

/// 읽기 + 삭제(이름 바꾸기) 권한, 공유 READ 만, 재분석 지점을 따라가지 않음.
fn open_held(path: &Path) -> Result<File, FileError> {
    OpenOptions::new()
        .access_mode(GENERIC_READ.0 | DELETE.0)
        .share_mode(FILE_SHARE_READ.0)
        .custom_flags(FILE_FLAG_OPEN_REPARSE_POINT.0)
        .open(path)
        .map_err(|e| io(&e))
}

/// 열린 핸들로 처음부터 끝까지 읽은 SHA-256.
fn hash_handle(file: &File) -> Result<[u8; 32], FileError> {
    let mut h = Sha256::new().map_err(|_| FileError::Io(0))?;
    let mut buf = vec![0u8; READ_CHUNK];
    let mut reader = file;
    loop {
        let n = reader.read(&mut buf).map_err(|e| io(&e))?;
        if n == 0 {
            break;
        }
        h.update(buf.get(..n).unwrap_or(&[])).map_err(|_| FileError::Io(0))?;
    }
    h.finish().map_err(|_| FileError::Io(0))
}

/// 핸들로 이름 바꾸기(`FILE_RENAME_INFO`: 덮어쓰기 없음, `RootDirectory` NULL, 절대 경로, NUL 끝).
fn rename_by_handle(file: &File, target: &Path) -> Result<(), FileError> {
    use std::os::windows::ffi::OsStrExt;
    let name: Vec<u16> = target.as_os_str().encode_wide().chain(std::iter::once(0)).collect();
    let name_bytes = (name.len() - 1) * 2;
    let header = std::mem::offset_of!(FILE_RENAME_INFO, FileName);
    let total = header + name.len() * 2;
    // 8바이트 정렬 버퍼(HANDLE 칸) — u64 배열로 잡는다.
    let mut buf = vec![0u64; total.div_ceil(8)];
    let base = buf.as_mut_ptr().cast::<u8>();
    // SAFETY: buf 는 total 바이트 이상·8바이트 정렬. 머리 칸을 쓰고 이름을 FileName 칸부터 복사한다(NUL 포함, 버퍼 안).
    unsafe {
        let info = base.cast::<FILE_RENAME_INFO>();
        (*info).Anonymous.ReplaceIfExists = false;
        (*info).RootDirectory = HANDLE::default();
        (*info).FileNameLength = u32::try_from(name_bytes).map_err(|_| FileError::Io(0))?;
        std::ptr::copy_nonoverlapping(name.as_ptr().cast::<u8>(), base.add(header), name.len() * 2);
    }
    let size = u32::try_from(total).map_err(|_| FileError::Io(0))?;
    let h = HANDLE(file.as_raw_handle());
    // SAFETY: h 는 삭제 권한으로 연 유효한 핸들, 버퍼는 위에서 채운 FILE_RENAME_INFO(size 바이트).
    unsafe { SetFileInformationByHandle(h, FileRenameInfo, base.cast_const().cast(), size) }
        .map_err(|e| FileError::Io(i32::try_from(crate::claude::receiver::sec::win32_of(&e)).unwrap_or(0)))
}

/// 내려받아 대조를 마친 설치 파일 — 경로 + **쥔 핸들**(읽기·삭제 권한, 공유 READ 만). 이 값이 살아 있는 동안 파일 내용은 바뀌지
/// 않는다. 설치기 실행(`CreateProcessW` — 절대 경로 `lpApplicationName`, 따옴표 첫 토큰, §2.6 `[M-6]`)은 S5/S6 이 이 값을 쥔 채 한다.
#[derive(Debug)]
pub struct ReadyInstaller {
    path: PathBuf,
    version: Version,
    file: File,
}

impl ReadyInstaller {
    pub fn path(&self) -> &Path {
        &self.path
    }

    pub fn version(&self) -> Version {
        self.version
    }

    /// 쥔 핸들(빌려 줌 — 닫지 말 것).
    pub fn handle(&self) -> &File {
        &self.file
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn name_rule() {
        assert_eq!(parse_name("pcdeck-setup-1.2.3.exe"), Some(([1, 2, 3], false)));
        assert_eq!(parse_name("pcdeck-setup-0.0.10.exe.part"), Some(([0, 0, 10], true)));
        assert_eq!(parse_name("pcdeck-setup-99999999999999999999.0.0.exe"), Some(([u64::MAX, 0, 0], false)));
        for bad in [
            "pcdeck-setup-1.2.exe",
            "pcdeck-setup-1.2.3.4.exe",
            "pcdeck-setup-1.2.3.exe.bak",
            "Pcdeck-setup-1.2.3.exe",
            "pcdeck-setup-1.2.3.EXE",
            "pcdeck-setup-1.2.x.exe",
            "pcdeck-setup-1..3.exe",
            "pcdeck-setup-+1.2.3.exe",
            "pcdeck-setup-１.2.3.exe",
            "x-pcdeck-setup-1.2.3.exe",
            "pcdeck.db",
        ] {
            assert_eq!(parse_name(bad), None, "{bad}");
        }
        assert_eq!(installer_name(Version(1, 2, 3)), "pcdeck-setup-1.2.3.exe");
        assert_eq!(part_name(Version(1, 2, 3)), "pcdeck-setup-1.2.3.exe.part");
    }
}
