//! 주소 보관 (SPEC-R7 S4 §4.4) — 비공개 iCal 주소는 비밀값이다. 설정 표(`settings`)에 넣지 않고 앱 홈의
//! `keys\calendar.url` 에 DPAPI 로 감싸 둔다(기기 열쇠 `keys\device.key` 옆).
//!
//! - 감싸기: `CryptProtectData`(현재 사용자 범위 — `CRYPTPROTECT_LOCAL_MACHINE` 아님, `CRYPTPROTECT_UI_FORBIDDEN`, 엔트로피 =
//!   상수 `pcdeck/1/calendar-url`(비밀 아님 — 다른 덩어리와 섞이지 않게), `pPromptStruct` NULL). 의미는 R4 `claude::token`·R5
//!   `peers::keys` 머리말의 공식 문서 대조와 같다(같은 함수·같은 플래그, 엔트로피만 다름).
//! - 파일: `claude::receiver::runfiles::write_private` — 보호된 DACL(상속 끊음) `D:P(A;;FA;;;<사용자>)(A;;FA;;;SY)` 를 만들 때 걸고
//!   덮어쓸 때 `SetNamedSecurityInfoW` 로 다시 건다. **기기 열쇠 파일과 같은 규칙**이다. SPEC §4.4 의 "소유자·SYSTEM·
//!   Administrators" 와 다르다 — 기존 열쇠 파일 규칙(Administrators 없음)을 따랐다(보고 대상). 읽기 = `runfiles::read_capped`.
//! - 지우기 = **0 바이트로 덮어쓰기**(파일 삭제 호출은 저장공간 정리 경로 한 곳에만 허용 — `tools/check_cleanup_paths.py`).
//!   빈 파일 = 주소 없음. 감싼 덩어리는 이 사용자만 풀 수 있으므로 디스크에 남은 옛 덩어리 조각은 평문이 아니다.
//! - 백업 사본을 만들지 않는다(개발 규칙 §16 ④). 풀린 평문은 [`super::url::SecretText`] 로만 들고(버릴 때 지움), DPAPI 출력 버퍼도
//!   복사한 뒤 지운다.
//! - 이 모듈은 주소를 IPC·로그·`event_log` 로 돌려주지 않는다. 오류 값에는 Win32 번호만 있다.

use super::url::{self, Address, SecretText};
use crate::claude::receiver::runfiles::{self, FileError};
use crate::claude::receiver::sec::{wipe, win32_of};
use crate::home::{DataHome, HomeError};
use std::path::PathBuf;
use windows::Win32::Foundation::{HLOCAL, LocalFree};
use windows::Win32::Security::Cryptography::{CRYPT_INTEGER_BLOB, CRYPTPROTECT_UI_FORBIDDEN, CryptProtectData, CryptUnprotectData};

/// 데이터 폴더 아래 열쇠 폴더(기기 열쇠와 같은 곳).
pub const KEYS_DIR: &str = crate::peers::keys::KEYS_DIR;
/// 주소 파일 이름.
pub const ADDRESS_FILE: &str = "calendar.url";
/// 주소 파일 크기 상한(2048 바이트 주소의 DPAPI 덩어리는 3 KiB 안팎).
pub const ADDRESS_FILE_MAX: u64 = 16 * 1024;
/// DPAPI 추가 엔트로피(비밀 아님).
const ENTROPY: &[u8] = b"pcdeck/1/calendar-url";

#[derive(Debug)]
pub enum StoreError {
    Home(HomeError),
    /// 파일 입출력(Win32 오류, 0 = 덜 씀)
    Io(u32),
    /// 사용자 SID·보안 기술자·ACL
    Security(u32),
    /// `CryptProtectData` 실패
    Protect(u32),
}

impl std::fmt::Display for StoreError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            StoreError::Home(e) => write!(f, "{e}"),
            StoreError::Io(c) => write!(f, "calendar address file I/O failed ({c})"),
            StoreError::Security(c) => write!(f, "calendar address file security setup failed ({c})"),
            StoreError::Protect(c) => write!(f, "calendar address protect failed ({c})"),
        }
    }
}

impl std::error::Error for StoreError {}

impl From<HomeError> for StoreError {
    fn from(e: HomeError) -> Self {
        StoreError::Home(e)
    }
}

fn file_err(e: FileError) -> StoreError {
    match e {
        FileError::Security(c) => StoreError::Security(c),
        FileError::Io(c) => StoreError::Io(c),
        FileError::Missing | FileError::TooLarge => StoreError::Io(0),
    }
}

/// 읽은 결과.
#[derive(Debug)]
pub enum Loaded {
    /// 파일이 없거나 비었다
    None,
    Address(Address),
    /// 있는데 풀리지 않거나(다른 사용자·변조·다른 PC) 검사를 통과하지 못한다 — "저장된 주소를 읽을 수 없습니다"
    Unreadable,
}

/// `keys\calendar.url` 보관소.
#[derive(Clone, Debug)]
pub struct AddressFile {
    path: PathBuf,
}

impl AddressFile {
    /// 시험 모드면 운영 경로를 거부한다(`DataHome::guard_path`).
    pub fn new(home: &DataHome) -> Result<AddressFile, StoreError> {
        let path = home.root().join(KEYS_DIR).join(ADDRESS_FILE);
        home.guard_path(&path)?;
        Ok(AddressFile { path })
    }

    pub fn path(&self) -> &std::path::Path {
        &self.path
    }

    /// 읽고 풀고 다시 검사한다(요청할 때도 검사 — SPEC §4.3).
    pub fn load(&self) -> Result<Loaded, StoreError> {
        let blob = match runfiles::read_capped(&self.path, ADDRESS_FILE_MAX) {
            Ok(b) => b,
            Err(FileError::Missing) => return Ok(Loaded::None),
            Err(FileError::TooLarge) => return Ok(Loaded::Unreadable),
            Err(e) => return Err(file_err(e)),
        };
        if blob.is_empty() {
            return Ok(Loaded::None);
        }
        let Ok(plain) = unprotect(&blob) else { return Ok(Loaded::Unreadable) };
        Ok(match url::check(plain.expose()) {
            Ok(a) => Loaded::Address(a),
            Err(_) => Loaded::Unreadable,
        })
    }

    /// 파일에 무언가 들어 있는가 — **풀지 않는다**(꺼진 채 시작할 때 비밀을 메모리에 꺼내지 않게, 보안 검토 S4-09).
    pub fn has_content(&self) -> Result<bool, StoreError> {
        match std::fs::metadata(&self.path) {
            Ok(m) => Ok(m.len() > 0),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(false),
            Err(e) => Err(StoreError::Io(e.raw_os_error().map_or(0, |c| c as u32))),
        }
    }

    /// 검사를 통과한 주소를 감싸 쓴다(덮어씀).
    pub fn save(&self, address: &Address) -> Result<(), StoreError> {
        self.ensure_dir()?;
        let blob = protect(address.expose().as_bytes())?;
        runfiles::write_private(&self.path, &blob).map_err(file_err)
    }

    /// 0 바이트로 덮어쓴다(모듈 머리). 파일이 없으면 아무것도 하지 않는다. 반환 = 주소가 있었는가.
    pub fn clear(&self) -> Result<bool, StoreError> {
        let had = match runfiles::read_capped(&self.path, ADDRESS_FILE_MAX) {
            Ok(b) => !b.is_empty(),
            Err(FileError::Missing) => return Ok(false),
            Err(FileError::TooLarge) => true,
            Err(e) => return Err(file_err(e)),
        };
        runfiles::write_private(&self.path, &[]).map_err(file_err)?;
        Ok(had)
    }

    fn ensure_dir(&self) -> Result<(), StoreError> {
        if let Some(dir) = self.path.parent() {
            std::fs::create_dir_all(dir).map_err(|e| StoreError::Io(e.raw_os_error().map_or(0, |c| c as u32)))?;
        }
        Ok(())
    }
}

fn protect(plain: &[u8]) -> Result<Vec<u8>, StoreError> {
    let len = u32::try_from(plain.len()).map_err(|_| StoreError::Protect(0))?;
    let input = CRYPT_INTEGER_BLOB { cbData: len, pbData: plain.as_ptr().cast_mut() };
    let entropy = CRYPT_INTEGER_BLOB { cbData: ENTROPY.len() as u32, pbData: ENTROPY.as_ptr().cast_mut() };
    let mut out = CRYPT_INTEGER_BLOB::default();
    // SAFETY: 입력·엔트로피는 함수 동안 살아 있는 읽기 전용 버퍼(함수가 쓰지 않는다), 설명·예약·프롬프트 없음, out 은 출력 자리
    // (LocalFree 로 푼다). 플래그 = UI 금지만(현재 사용자 범위).
    unsafe { CryptProtectData(&input, None, Some(&entropy), None, None, CRYPTPROTECT_UI_FORBIDDEN, &mut out) }
        .map_err(|e| StoreError::Protect(win32_of(&e)))?;
    // SAFETY: 성공했으므로 out.pbData 는 cbData 바이트의 LocalAlloc 버퍼.
    let blob = unsafe { std::slice::from_raw_parts(out.pbData, out.cbData as usize) }.to_vec();
    // SAFETY: CryptProtectData 가 준 버퍼를 한 번 푼다.
    unsafe {
        let _ = LocalFree(Some(HLOCAL(out.pbData.cast())));
    }
    Ok(blob)
}

/// 푼 평문(UTF-8 이 아니면 실패). 실패 = Win32 오류 번호(0 = 형식).
fn unprotect(blob: &[u8]) -> Result<SecretText, u32> {
    let len = u32::try_from(blob.len()).map_err(|_| 0u32)?;
    let input = CRYPT_INTEGER_BLOB { cbData: len, pbData: blob.as_ptr().cast_mut() };
    let entropy = CRYPT_INTEGER_BLOB { cbData: ENTROPY.len() as u32, pbData: ENTROPY.as_ptr().cast_mut() };
    let mut out = CRYPT_INTEGER_BLOB::default();
    // SAFETY: 위와 같음. 설명 문자열은 받지 않는다(None).
    unsafe { CryptUnprotectData(&input, None, Some(&entropy), None, None, CRYPTPROTECT_UI_FORBIDDEN, &mut out) }
        .map_err(|e| win32_of(&e))?;
    // SAFETY: 성공했으므로 out.pbData 는 cbData 바이트의 LocalAlloc 버퍼 — 복사한 뒤 지우고 푼다.
    let plain = unsafe { std::slice::from_raw_parts_mut(out.pbData, out.cbData as usize) };
    let copy = plain.to_vec();
    wipe(plain);
    // SAFETY: CryptUnprotectData 가 준 버퍼를 한 번 푼다.
    unsafe {
        let _ = LocalFree(Some(HLOCAL(out.pbData.cast())));
    }
    match String::from_utf8(copy) {
        Ok(s) => Ok(SecretText::new(s)),
        Err(e) => {
            let mut bytes = e.into_bytes();
            wipe(&mut bytes);
            Err(0)
        }
    }
}
