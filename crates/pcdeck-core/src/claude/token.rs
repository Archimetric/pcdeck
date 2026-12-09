//! 설치 토큰 (MASTERPLAN-R4 D-3, 03 IF-01 "인증") — 32바이트 난수를 DPAPI 사용자 범위로 감싸
//! `<데이터 폴더>\run\hook.token` 에 둔다. 코어 수신기와 중계기(`pcdeck-hook.exe`)가 같은 사용자 권한으로 읽는다.
//!
//! 용도와 한계(03 IF-01 "한계" 그대로): 같은 사용자로 도는 악성 프로그램은 이 파일을 풀 수 있다(같은 신뢰 경계).
//! 토큰은 **다른 사용자·다른 설치(시험 홈 ↔ 운영)** 사이의 혼선과 위조를 막는다.
//!
//! 시크릿 위생(개발 규칙 §16): 토큰 값은 로그·DB·IPC·화면·설정 파일·명령줄·환경 변수에 나가지 않는다. 이 모듈의
//! [`InstallToken`] 은 `Debug` 에 값을 찍지 않고, drop 에서 0 으로 덮는다. 파일에는 DPAPI 로 감싼 덩어리만 있다
//! (평문·16진 문자열 없음 — 시험이 확인). 백업 사본을 만들지 않는다.
//!
//! 공식 문서 대조(learn.microsoft.com, 2026-11-12):
//! - `CryptProtectData`(dpapi.h): 플래그 없이 부르면 "현재 사용자" 범위 — "only a user with logon credentials that match
//!   those of the user who encrypted the data can decrypt the data"(`CRYPTPROTECT_LOCAL_MACHINE` 을 주면 그 PC 의 모든
//!   사용자가 풀 수 있으므로 쓰지 않는다). `CRYPTPROTECT_UI_FORBIDDEN` = UI 가 필요하면 실패. 결과 `pbData` 는 `LocalFree`.
//!   MAC 이 붙어 변조된 덩어리는 풀리지 않는다. `pPromptStruct` 는 2027-04 에 제거 예정 — NULL 로 둔다.
//! - `CryptUnprotectData`: 같은 `pOptionalEntropy` 를 줘야 풀린다. 결과는 `LocalFree`, 민감 데이터는 다 쓴 뒤 지운다.
//! - `BCryptGenRandom(NULL, …, BCRYPT_USE_SYSTEM_PREFERRED_RNG)`: 알고리즘 핸들 없이 시스템 기본 난수 생성기.
//! - 파일 ACL: SDDL `D:P(A;;FA;;;<사용자>)(A;;FA;;;SY)` — `P` = 보호(상속 끊음). `CreateFileW` 가 이미 있는 파일을 열 때는
//!   보안 속성을 무시하므로("CreateFile ignores the lpSecurityDescriptor member when opening an existing file") 쓰기 전에
//!   `SetNamedSecurityInfoW(SE_FILE_OBJECT, DACL|PROTECTED_DACL)` 로 다시 건다(`SetFileSecurity` 는 문서상 obsolete).
//!
//! 파일 읽기·쓰기(ACL 포함)는 `receiver::runfiles` 한 곳에서만 한다(이 파일에는 열기 호출이 없다 — `claude/*.rs` 열기 지점
//! 1곳 정적 검사 유지). 토큰은 **없거나 풀리지 않을 때만** 한 번 쓴다(원자적 교체 없음 — `runfiles` 머리말).

use super::receiver::runfiles;
use super::receiver::sec::{self, wipe, win32_of};
use std::fmt;
use std::path::{Path, PathBuf};
use windows::Win32::Foundation::{HLOCAL, LocalFree};
use windows::Win32::Security::Cryptography::{
    BCRYPT_USE_SYSTEM_PREFERRED_RNG, BCryptGenRandom, CRYPT_INTEGER_BLOB, CRYPTPROTECT_UI_FORBIDDEN, CryptProtectData,
    CryptUnprotectData,
};

/// 토큰 길이(바이트).
pub const TOKEN_LEN: usize = 32;
/// 전송용 16진 글자 수.
pub const TOKEN_HEX_LEN: usize = TOKEN_LEN * 2;
/// 데이터 폴더 아래 연결 정보 폴더.
pub const RUN_DIR: &str = "run";
/// 토큰 파일 이름.
pub const TOKEN_FILE: &str = "hook.token";
/// 토큰 파일 크기 상한(DPAPI 덩어리는 수백 바이트). 넘으면 열어 읽지 않는다.
pub const TOKEN_FILE_MAX: u64 = 4096;
/// DPAPI 추가 엔트로피 — 다른 프로그램이 같은 사용자 범위로 감싼 덩어리와 섞이지 않게(비밀 아님).
const ENTROPY: &[u8] = b"pcdeck-hook-token-v1";

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TokenError {
    /// BCryptGenRandom 실패(NTSTATUS)
    Random(i32),
    /// CryptProtectData 실패(Win32 오류)
    Protect(u32),
    /// CryptUnprotectData 실패 — 변조·다른 사용자·다른 엔트로피
    Unprotect(u32),
    /// 풀린 길이가 32 가 아님
    BadLength,
    /// 파일이 없음
    Missing,
    /// 파일이 상한보다 큼
    TooLarge,
    /// 파일 읽기·쓰기 실패(Win32 오류 또는 0)
    Io(u32),
    /// 사용자 SID·보안 기술자 준비 실패
    Security(u32),
}

impl fmt::Display for TokenError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            TokenError::Random(s) => write!(f, "random generation failed (0x{:08x})", *s as u32),
            TokenError::Protect(c) => write!(f, "token protect failed ({c})"),
            TokenError::Unprotect(c) => write!(f, "token unprotect failed ({c})"),
            TokenError::BadLength => f.write_str("token length mismatch"),
            TokenError::Missing => f.write_str("token file missing"),
            TokenError::TooLarge => f.write_str("token file too large"),
            TokenError::Io(c) => write!(f, "token file I/O failed ({c})"),
            TokenError::Security(c) => write!(f, "security descriptor setup failed ({c})"),
        }
    }
}

impl std::error::Error for TokenError {}

/// 설치 토큰. 값은 `Debug` 에 나오지 않고 drop 에서 지워진다. 복제(`Clone`)를 일부러 두지 않는다 — 사본이 늘지 않게.
pub struct InstallToken {
    bytes: [u8; TOKEN_LEN],
}

impl InstallToken {
    /// 새 난수 토큰.
    pub fn generate() -> Result<InstallToken, TokenError> {
        let mut bytes = [0u8; TOKEN_LEN];
        // SAFETY: bytes 는 유효한 32바이트 버퍼, 알고리즘 핸들 없음 + 시스템 기본 난수 플래그(문서가 NULL 을 요구).
        let status = unsafe { BCryptGenRandom(None, &mut bytes, BCRYPT_USE_SYSTEM_PREFERRED_RNG) };
        if status.is_err() {
            wipe(&mut bytes);
            return Err(TokenError::Random(status.0));
        }
        Ok(InstallToken { bytes })
    }

    /// 시험·풀기 결과용: 바이트에서 만든다(받은 배열은 호출자가 지운다).
    pub fn from_bytes(bytes: [u8; TOKEN_LEN]) -> InstallToken {
        InstallToken { bytes }
    }

    /// 16진 소문자 64자를 `out` 끝에 붙인다(전송용). 호출자가 `out` 을 다 쓴 뒤 지운다.
    pub fn append_hex(&self, out: &mut Vec<u8>) {
        const HEX: &[u8; 16] = b"0123456789abcdef";
        for b in self.bytes {
            out.push(HEX[usize::from(b >> 4)]);
            out.push(HEX[usize::from(b & 0x0F)]);
        }
    }

    /// 받은 16진 글자가 이 토큰과 같은가(상수 시간 — 길이가 64 가 아니면 바로 거짓, 길이는 비밀이 아님).
    pub fn matches_hex(&self, hex: &[u8]) -> bool {
        if hex.len() != TOKEN_HEX_LEN {
            return false;
        }
        let mut mine = Vec::with_capacity(TOKEN_HEX_LEN);
        self.append_hex(&mut mine);
        let ok = sec::constant_time_eq(&mine, hex);
        wipe(&mut mine);
        ok
    }

    /// DPAPI(현재 사용자 범위)로 감싼 덩어리.
    pub fn protect(&self) -> Result<Vec<u8>, TokenError> {
        let input = CRYPT_INTEGER_BLOB { cbData: TOKEN_LEN as u32, pbData: self.bytes.as_ptr().cast_mut() };
        let entropy = CRYPT_INTEGER_BLOB { cbData: ENTROPY.len() as u32, pbData: ENTROPY.as_ptr().cast_mut() };
        let mut out = CRYPT_INTEGER_BLOB::default();
        // SAFETY: 입력·엔트로피는 함수 동안 살아 있는 읽기 전용 버퍼(함수가 쓰지 않는다), 설명·프롬프트 없음,
        // out 은 출력 자리(LocalFree 로 푼다).
        unsafe {
            CryptProtectData(&input, None, Some(&entropy), None, None, CRYPTPROTECT_UI_FORBIDDEN, &mut out)
        }
        .map_err(|e| TokenError::Protect(win32_of(&e)))?;
        // SAFETY: 성공했으므로 out.pbData 는 cbData 바이트의 LocalAlloc 버퍼.
        let blob = unsafe { std::slice::from_raw_parts(out.pbData, out.cbData as usize) }.to_vec();
        // SAFETY: CryptProtectData 가 준 버퍼를 한 번 푼다.
        unsafe {
            let _ = LocalFree(Some(HLOCAL(out.pbData.cast())));
        }
        Ok(blob)
    }

    /// 감싼 덩어리를 푼다. 변조·다른 사용자·다른 엔트로피면 오류.
    pub fn unprotect(blob: &[u8]) -> Result<InstallToken, TokenError> {
        if blob.is_empty() || blob.len() as u64 > TOKEN_FILE_MAX {
            return Err(TokenError::Unprotect(0));
        }
        let input = CRYPT_INTEGER_BLOB { cbData: blob.len() as u32, pbData: blob.as_ptr().cast_mut() };
        let entropy = CRYPT_INTEGER_BLOB { cbData: ENTROPY.len() as u32, pbData: ENTROPY.as_ptr().cast_mut() };
        let mut out = CRYPT_INTEGER_BLOB::default();
        // SAFETY: 위와 같음. 설명 문자열은 받지 않는다(None).
        unsafe { CryptUnprotectData(&input, None, Some(&entropy), None, None, CRYPTPROTECT_UI_FORBIDDEN, &mut out) }
            .map_err(|e| TokenError::Unprotect(win32_of(&e)))?;
        // SAFETY: 성공했으므로 out.pbData 는 cbData 바이트의 LocalAlloc 버퍼 — 읽은 뒤 지우고 푼다.
        let plain = unsafe { std::slice::from_raw_parts_mut(out.pbData, out.cbData as usize) };
        let result = if plain.len() == TOKEN_LEN {
            let mut bytes = [0u8; TOKEN_LEN];
            bytes.copy_from_slice(plain);
            Ok(InstallToken { bytes })
        } else {
            Err(TokenError::BadLength)
        };
        wipe(plain);
        // SAFETY: CryptUnprotectData 가 준 버퍼를 한 번 푼다.
        unsafe {
            let _ = LocalFree(Some(HLOCAL(out.pbData.cast())));
        }
        result
    }
}

impl Drop for InstallToken {
    fn drop(&mut self) {
        wipe(&mut self.bytes);
    }
}

impl fmt::Debug for InstallToken {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("InstallToken(<redacted>)")
    }
}

/// `<run_dir>\hook.token`.
pub fn token_path(run_dir: &Path) -> PathBuf {
    run_dir.join(TOKEN_FILE)
}

/// 토큰 파일을 읽어 푼다(중계기·수신기 공통). 만들지 않는다. 파일 열기는 `receiver::runfiles` 한 곳에서만.
pub fn load(run_dir: &Path) -> Result<InstallToken, TokenError> {
    let blob = runfiles::read_capped(&token_path(run_dir), TOKEN_FILE_MAX).map_err(file_err)?;
    InstallToken::unprotect(&blob)
}

/// 수신기 시작 때: 읽어서 풀리면 그 토큰, 없거나 풀리지 않으면(변조·다른 사용자) 새로 만들어 쓴다.
/// 반환 = (토큰, 새로 만들었는가). `run_dir` 은 이미 있어야 한다.
pub fn load_or_create(run_dir: &Path) -> Result<(InstallToken, bool), TokenError> {
    match load(run_dir) {
        Ok(t) => return Ok((t, false)),
        Err(TokenError::Io(c)) => return Err(TokenError::Io(c)),
        Err(_) => {}
    }
    let token = InstallToken::generate()?;
    let blob = token.protect()?;
    runfiles::write_private(&token_path(run_dir), &blob).map_err(file_err)?;
    Ok((token, true))
}

fn file_err(e: runfiles::FileError) -> TokenError {
    match e {
        runfiles::FileError::Missing => TokenError::Missing,
        runfiles::FileError::TooLarge => TokenError::TooLarge,
        runfiles::FileError::Io(c) => TokenError::Io(c),
        runfiles::FileError::Security(c) => TokenError::Security(c),
    }
}
