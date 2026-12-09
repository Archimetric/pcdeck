//! SHA-256 (Windows CNG — 외부 크레이트 0) + 폴더 목록 해시 (MASTERPLAN-R3 D-8). 격리 사본 확인·복원 확인·원장 점검이 쓴다.
//!
//! 공식 문서 대조(learn.microsoft.com, 2026-11-11):
//! - `BCryptOpenAlgorithmProvider(BCRYPT_SHA256_ALGORITHM, 구현 NULL, 플래그 0)`.
//! - `BCryptCreateHash`: 해시 객체 버퍼를 NULL·길이 0 으로 주면 함수가 잡고 `BCryptDestroyHash` 가 푼다(Win7+).
//!   비밀 값 NULL = 일반 해시.
//! - `BCryptHashData` 를 여러 번 → `BCryptFinishHash`(출력 길이는 해시 길이와 **정확히** 같아야 한다 — SHA-256 = 32).
//!   끝낸 핸들은 재사용 플래그 없이는 다시 못 쓴다 → 한 번 쓰고 버린다.
//! - 반환은 NTSTATUS — 0 이상이 성공(`NT_SUCCESS`).
//!
//! 내려받기 방지(§0 "클라우드 안"): 파일 해시는 먼저 [`super::read::stat_no_follow`] 로 보고 **이름 대리 재분석 지점·
//! 클라우드 자리표시자(태그·`RECALL_*`·`OFFLINE`)면 열지 않고 거부**한다. 연 뒤에는 그 핸들의 파일 ID 가 앞서 본 것과
//! 같은지 다시 확인한다(사이에 링크로 바뀐 경우 거부).
//!
//! 폴더 목록 해시(`dir_manifest_sha256`) 형식 — 원본과 사본에서 같은 함수로 계산해 비교한다:
//! - 깊이 우선, 한 폴더 안의 항목은 이름의 UTF-16 단위 순서(대소문자 구분 서수)로 정렬, 폴더 줄이 그 안 항목보다 먼저
//! - 폴더(빈 폴더 포함, 루트 자신 제외): `D\t<상대 경로>\n`
//! - 파일: `F\t<상대 경로>\t<바이트 수 10진>\t<SHA-256 소문자 16진>\n`
//! - 상대 경로 구분자 `\`, 문자 인코딩 UTF-8. Win32 이름에는 탭·줄바꿈(제어 문자)이 들어갈 수 없어 구분이 모호하지 않다.
//!   유니코드로 바꿀 수 없는 이름(짝 없는 서로게이트)은 거부(`non_unicode_name`) — 해시가 같아 보이는 일을 막는 보수 쪽.
//! - 이렇게 이은 전체 글을 SHA-256. 항목이 하나도 없으면 빈 글의 SHA-256.
//! - 속성·시각은 넣지 않는다(복사가 보관 비트·시각을 바꿀 수 있다 — 내용과 구조만 확인).

use super::read::{self, DirEntry, HandleInfo};
use super::{FsError, verbatim_path};
use std::ffi::OsString;
use std::io::Read;
use std::ops::ControlFlow;
use std::os::windows::ffi::OsStrExt;
use std::os::windows::fs::OpenOptionsExt;
use std::os::windows::io::AsRawHandle;
use std::path::{Path, PathBuf};
use windows::Win32::Foundation::HANDLE;
use windows::Win32::Security::Cryptography::{
    BCRYPT_ALG_HANDLE, BCRYPT_HASH_HANDLE, BCRYPT_OPEN_ALGORITHM_PROVIDER_FLAGS, BCRYPT_SHA256_ALGORITHM,
    BCryptCloseAlgorithmProvider, BCryptCreateHash, BCryptDestroyHash, BCryptFinishHash, BCryptHashData,
    BCryptOpenAlgorithmProvider,
};
use windows::Win32::Storage::FileSystem::FILE_FLAG_SEQUENTIAL_SCAN;
use windows::core::PCWSTR;

pub const SHA256_LEN: usize = 32;
/// 파일을 읽는 한 번의 크기(상주 메모리 예산 — D-3 "스캔 중 증가 ≤ 30 MiB" 안).
const READ_CHUNK: usize = 1 << 20;

fn nt_check(api: &'static str, status: windows::Win32::Foundation::NTSTATUS) -> Result<(), FsError> {
    if status.0 >= 0 { Ok(()) } else { Err(FsError::os(api, i64::from(status.0 as u32))) }
}

/// CNG SHA-256 한 번 쓰기용.
pub struct Sha256 {
    alg: BCRYPT_ALG_HANDLE,
    hash: BCRYPT_HASH_HANDLE,
}

impl Sha256 {
    pub fn new() -> Result<Sha256, FsError> {
        let mut alg = BCRYPT_ALG_HANDLE::default();
        // SAFETY: alg 은 쓰기 가능한 핸들 자리, 알고리즘 이름은 상수 PCWSTR, 구현 이름 NULL = 기본 공급자.
        let st = unsafe {
            BCryptOpenAlgorithmProvider(&mut alg, BCRYPT_SHA256_ALGORITHM, PCWSTR::null(), BCRYPT_OPEN_ALGORITHM_PROVIDER_FLAGS(0))
        };
        nt_check("BCryptOpenAlgorithmProvider", st)?;
        let mut hash = BCRYPT_HASH_HANDLE::default();
        // SAFETY: alg 은 방금 연 유효한 공급자, 해시 객체 버퍼 NULL(함수가 잡음 — Win7+), 비밀 값 없음.
        let st = unsafe { BCryptCreateHash(alg, &mut hash, None, None, 0) };
        if let Err(e) = nt_check("BCryptCreateHash", st) {
            // SAFETY: 위에서 연 공급자를 한 번 닫는다.
            unsafe {
                let _ = BCryptCloseAlgorithmProvider(alg, 0);
            }
            return Err(e);
        }
        Ok(Sha256 { alg, hash })
    }

    pub fn update(&mut self, data: &[u8]) -> Result<(), FsError> {
        for chunk in data.chunks(u32::MAX as usize) {
            // SAFETY: self.hash 는 유효한 해시 핸들, chunk 는 읽기 전용 바이트(길이 ≤ u32::MAX).
            let st = unsafe { BCryptHashData(self.hash, chunk, 0) };
            nt_check("BCryptHashData", st)?;
        }
        Ok(())
    }

    pub fn finish(self) -> Result<[u8; SHA256_LEN], FsError> {
        let mut out = [0u8; SHA256_LEN];
        // SAFETY: self.hash 는 유효한 해시 핸들, out 은 해시 길이(32)와 정확히 같은 버퍼.
        let st = unsafe { BCryptFinishHash(self.hash, &mut out, 0) };
        nt_check("BCryptFinishHash", st)?;
        Ok(out)
    }
}

impl Drop for Sha256 {
    fn drop(&mut self) {
        // SAFETY: new() 가 만든 핸들들을 한 번씩만 푼다(해시 먼저, 공급자 나중 — 문서 순서).
        unsafe {
            let _ = BCryptDestroyHash(self.hash);
            let _ = BCryptCloseAlgorithmProvider(self.alg, 0);
        }
    }
}

/// 바이트열의 SHA-256.
pub fn sha256(data: &[u8]) -> Result<[u8; SHA256_LEN], FsError> {
    let mut h = Sha256::new()?;
    h.update(data)?;
    h.finish()
}

/// 소문자 16진.
pub fn hex(digest: &[u8; SHA256_LEN]) -> String {
    const DIGITS: &[u8; 16] = b"0123456789abcdef";
    let mut s = String::with_capacity(SHA256_LEN * 2);
    for b in digest {
        s.push(DIGITS[usize::from(b >> 4)] as char);
        s.push(DIGITS[usize::from(b & 0x0f)] as char);
    }
    s
}

/// 파일 하나의 해시 결과.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct FileDigest {
    /// 실제로 읽은 바이트 수.
    pub size: u64,
    pub sha256: [u8; SHA256_LEN],
}

/// 해시 진행 콜백 — 지금까지 읽은 바이트(이 호출 전체 누계)를 받고 `false` 면 멈춘다(`FsError::Cancelled`).
pub type Progress<'a> = &'a mut dyn FnMut(u64) -> bool;

fn refuse_unsafe(info: &HandleInfo) -> Result<(), FsError> {
    if info.is_name_surrogate() {
        return Err(FsError::Refused("name_surrogate"));
    }
    if info.is_cloud_placeholder() {
        return Err(FsError::Refused("cloud_placeholder"));
    }
    Ok(())
}

/// 파일 하나의 SHA-256. 폴더·이름 대리 재분석 지점·클라우드 자리표시자는 거부(열지 않는다). 다른 프로그램의 열기를
/// 막지 않는 공유 방식으로 연다(std 기본: 읽기·쓰기·삭제 공유).
pub fn hash_file(path: &Path, progress: Progress<'_>) -> Result<FileDigest, FsError> {
    let mut done = 0u64;
    hash_file_counted(path, progress, &mut done)
}

fn hash_file_counted(path: &Path, progress: Progress<'_>, done: &mut u64) -> Result<FileDigest, FsError> {
    let before = read::stat_no_follow(path)?;
    refuse_unsafe(&before)?; // 정션은 폴더이기도 하다 — 링크 사유를 먼저 알린다
    if before.is_directory {
        return Err(FsError::Refused("directory"));
    }
    let long = verbatim_path(path)?;
    let mut file = std::fs::OpenOptions::new()
        .read(true)
        .custom_flags(FILE_FLAG_SEQUENTIAL_SCAN.0)
        .open(&long)
        .map_err(|e| FsError::os("CreateFileW(read)", i64::from(e.raw_os_error().unwrap_or(0))))?;
    let opened = read::info_by_handle(HANDLE(file.as_raw_handle()))?;
    if opened.file_id != before.file_id || opened.is_directory {
        return Err(FsError::Refused("changed_during_open"));
    }
    refuse_unsafe(&opened)?;
    let mut h = Sha256::new()?;
    let mut buf = vec![0u8; READ_CHUNK];
    let mut size = 0u64;
    loop {
        let n = file
            .read(&mut buf)
            .map_err(|e| FsError::os("ReadFile", i64::from(e.raw_os_error().unwrap_or(0))))?;
        if n == 0 {
            break;
        }
        h.update(&buf[..n])?;
        size += n as u64;
        *done += n as u64;
        if !progress(*done) {
            return Err(FsError::Cancelled);
        }
    }
    Ok(FileDigest { size, sha256: h.finish()? })
}

/// 폴더 목록 해시 결과.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct DirManifest {
    pub sha256: [u8; SHA256_LEN],
    pub files: u64,
    /// 루트 자신을 뺀 하위 폴더 수(빈 폴더 포함).
    pub dirs: u64,
    pub bytes: u64,
}

struct Frame {
    path: PathBuf,
    rel: String,
    entries: Vec<DirEntry>,
    next: usize,
}

fn sorted_children(dir: &Path) -> Result<Vec<DirEntry>, FsError> {
    let mut entries = Vec::new();
    read::list_dir(dir, &mut |e| {
        entries.push(e);
        ControlFlow::Continue(())
    })?;
    entries.sort_by(|a, b| a.name.encode_wide().cmp(b.name.encode_wide()));
    Ok(entries)
}

fn utf8_name(name: &OsString) -> Result<&str, FsError> {
    name.to_str().ok_or(FsError::Refused("non_unicode_name"))
}

/// 폴더 목록 해시(형식은 모듈 머리말). 안에 이름 대리 재분석 지점이 하나라도 있으면 `Refused("reparse_inside")`,
/// 클라우드 자리표시자가 있으면 `Refused("cloud_placeholder")` — 따라가거나 내려받지 않는다. 반복 스택(재귀 없음),
/// 메모리는 지금 걷는 경로 위 폴더들의 항목 목록만.
pub fn dir_manifest(root: &Path, progress: Progress<'_>) -> Result<DirManifest, FsError> {
    let info = read::stat_no_follow(root)?;
    if info.is_name_surrogate() {
        return Err(FsError::Refused("reparse_inside"));
    }
    if !info.is_directory {
        return Err(FsError::Refused("not_directory"));
    }
    if info.is_cloud_placeholder() {
        return Err(FsError::Refused("cloud_placeholder"));
    }
    let mut outer = Sha256::new()?;
    let mut result = DirManifest { sha256: [0; SHA256_LEN], files: 0, dirs: 0, bytes: 0 };
    let mut done = 0u64;
    let mut stack = vec![Frame { path: root.to_path_buf(), rel: String::new(), entries: sorted_children(root)?, next: 0 }];
    while let Some(top) = stack.last_mut() {
        let Some(entry) = top.entries.get(top.next).cloned() else {
            stack.pop();
            continue;
        };
        top.next += 1;
        let rel = if top.rel.is_empty() {
            utf8_name(&entry.name)?.to_owned()
        } else {
            format!("{}\\{}", top.rel, utf8_name(&entry.name)?)
        };
        let path = top.path.join(&entry.name);
        if entry.is_name_surrogate() {
            return Err(FsError::Refused("reparse_inside"));
        }
        if entry.is_cloud_placeholder() {
            return Err(FsError::Refused("cloud_placeholder"));
        }
        if entry.is_dir() {
            outer.update(format!("D\t{rel}\n").as_bytes())?;
            result.dirs += 1;
            let entries = sorted_children(&path)?;
            stack.push(Frame { path, rel, entries, next: 0 });
        } else {
            let d = hash_file_counted(&path, &mut *progress, &mut done)?;
            outer.update(format!("F\t{rel}\t{}\t{}\n", d.size, hex(&d.sha256)).as_bytes())?;
            result.files += 1;
            result.bytes += d.size;
        }
    }
    result.sha256 = outer.finish()?;
    Ok(result)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// FIPS 180-2 / NIST 예제 벡터.
    #[test]
    fn known_vectors() {
        assert_eq!(hex(&sha256(b"").unwrap()), "e3b0c44298fc1c149afbf4c8996fb92427ae41e4649b934ca495991b7852b855");
        assert_eq!(hex(&sha256(b"abc").unwrap()), "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad");
        assert_eq!(
            hex(&sha256(b"abcdbcdecdefdefgefghfghighijhijkijkljklmklmnlmnomnopnopq").unwrap()),
            "248d6a61d20638b8e5c026930c3e6039a33ce45964ff2167f6ecedd419db06c1"
        );
        // 100만 개의 'a' — 여러 번 나눠 넣어도 같다(스트리밍)
        let mut h = Sha256::new().unwrap();
        let block = [b'a'; 1000];
        for _ in 0..1000 {
            h.update(&block).unwrap();
        }
        assert_eq!(hex(&h.finish().unwrap()), "cdc76e5c9914fb9281a1c7e284d73e67f1809a48a497200e046d39ccc7112cd0");
    }

    #[test]
    fn hex_shape() {
        let mut d = [0u8; SHA256_LEN];
        d[0] = 0xAB;
        d[31] = 0x0F;
        let s = hex(&d);
        assert_eq!(s.len(), 64);
        assert!(s.starts_with("ab00") && s.ends_with("0f"));
    }
}
