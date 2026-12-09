//! 개인 키 블롭 감싸기 — 두 방식 (SPEC-R6 §8 `[M-12]`).
//!
//! 1. **DPAPI**(`dpapi`, 현재 키 기본): `CryptProtectData`(현재 사용자 범위 — `CRYPTPROTECT_LOCAL_MACHINE` 아님,
//!    `CRYPTPROTECT_UI_FORBIDDEN`), **추가 엔트로피 = 문맥 ‖ 공개 키 ‖ 서명 암호**. 같은 사용자로 도는 다른 프로세스도 암호 없이는
//!    풀지 못한다(SPEC §8 "같은 사용자 프로세스가 조용히 풀지 못하게"). 이 PC·이 Windows 사용자 프로필에서만 풀린다.
//! 2. **휴대용**(`portable`, 다음 키용 제안 — S7-RESULT §6 제안 1): PBKDF2-HMAC-SHA256(암호, 무작위 소금 16바이트, 600,000회) → 32바이트
//!    → AES-256-GCM(무작위 논스 12바이트, 덧붙인 데이터 = 문맥 ‖ 공개 키). 이 PC 의 DPAPI 와 무관하다 — PC 가 고장 나거나 다시 설치돼도
//!    외장 매체와 암호만 있으면 풀린다. 다음 키는 "현재 키를 잃었을 때 쓰는 키" 이므로 이 PC 에 묶이면 목적을 잃는다.
//!
//! 공식 문서 대조(learn.microsoft.com, 2026-11-20 — `docs/r6/S7-RESULT.md` §5):
//! - `CryptProtectData`: "pOptionalEntropy — A pointer to a DATA_BLOB structure that contains a password or other additional entropy
//!   used to encrypt the data. The DATA_BLOB structure used in the encryption phase must also be used in the decryption phase."
//!   `CRYPTPROTECT_UI_FORBIDDEN` "This flag is used for remote situations where presenting a user interface (UI) is not an option".
//!   "Typically, only a user with the same logon credential as the user who encrypted the data can decrypt the data … the encryption
//!   and decryption usually must be done on the same computer." 출력 버퍼는 `LocalFree`.
//! - `CryptUnprotectData`: 엔트로피가 다르면 실패. 평문 버퍼는 다 쓴 뒤 지우라고 권한다("SecureZeroMemory") → 복사 직후 지운다.
//! - `BCryptDeriveKeyPBKDF2(hPrf, pbPassword, cbPassword, pbSalt, cbSalt, cIterations, pbDerivedKey, cbDerivedKey, 0)` — "hPrf: … opened
//!   by using the BCRYPT_ALG_HANDLE_HMAC_FLAG flag".
//! - AES-GCM 은 pcdeck-core `peers::crypto::cng::AesGcmKey`(R5 에서 CAVP 벡터로 실측된 래퍼) 그대로.

use crate::{Fail, ecdsa};
use pcdeck_core::peers::crypto::cng::{self, AesGcmKey};
use pcdeck_core::peers::crypto::{CryptoError, Secret32, SecretBytes, wipe};
use pcdeck_core::update::keys::PublicKey;
use windows::Win32::Foundation::{HLOCAL, LocalFree};
use windows::Win32::Security::Cryptography::{
    BCRYPT_ALG_HANDLE, BCRYPT_ALG_HANDLE_HMAC_FLAG, BCRYPT_SHA256_ALGORITHM, BCryptCloseAlgorithmProvider, BCryptDeriveKeyPBKDF2,
    BCryptOpenAlgorithmProvider, CRYPT_INTEGER_BLOB, CRYPTPROTECT_UI_FORBIDDEN, CryptProtectData, CryptUnprotectData,
};
use windows::core::PCWSTR;

/// 엔트로피·덧붙인 데이터의 문맥 접두(다른 용도의 DPAPI 블롭·암호문과 섞이지 않게).
pub const CONTEXT: &[u8] = b"pcdeck-update-signing-key-v1\n";
/// 휴대용 감싸기의 PBKDF2 반복 횟수(OWASP Password Storage Cheat Sheet 의 PBKDF2-HMAC-SHA256 권고 600,000).
pub const PBKDF2_ITERATIONS: u64 = 600_000;
/// 읽을 때 받는 반복 횟수 범위(파일을 고쳐 0·터무니없는 값으로 만든 경우 거부).
pub const PBKDF2_MIN: u64 = 100_000;
pub const PBKDF2_MAX: u64 = 10_000_000;
/// 소금·논스 길이.
pub const SALT_LEN: usize = 16;
pub const NONCE_LEN: usize = 12;

/// 감싸기 방식.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Method {
    Dpapi,
    Portable,
}

impl Method {
    /// 키 파일 `PCDECK_UPDATE_KEY_WRAP` 값.
    pub fn as_str(self) -> &'static str {
        match self {
            Method::Dpapi => "dpapi-user+password",
            Method::Portable => "pbkdf2-sha256+aes256gcm",
        }
    }

    pub fn parse(s: &str) -> Option<Method> {
        [Method::Dpapi, Method::Portable].into_iter().find(|m| m.as_str() == s)
    }
}

/// 감싼 결과(키 파일에 그대로 적는다 — 소금·반복 횟수는 휴대용만).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Wrapped {
    pub method: Method,
    /// DPAPI 블롭, 또는 논스 ‖ 암호문 ‖ 태그
    pub blob: Vec<u8>,
    pub salt: Option<[u8; SALT_LEN]>,
    pub iterations: Option<u64>,
}

fn blob_of(bytes: &[u8]) -> Result<CRYPT_INTEGER_BLOB, Fail> {
    let len = u32::try_from(bytes.len()).map_err(|_| Fail::usage("감쌀 데이터가 너무 큽니다"))?;
    Ok(CRYPT_INTEGER_BLOB { cbData: len, pbData: bytes.as_ptr().cast_mut() })
}

/// 문맥 ‖ 공개 키 ‖ 암호 (지우는 버퍼).
fn entropy(public: &PublicKey, password: &SecretBytes) -> SecretBytes {
    let mut e = SecretBytes::with_capacity(CONTEXT.len() + public.len() + password.len());
    e.extend_from_slice(CONTEXT);
    e.extend_from_slice(public);
    e.extend_from_slice(password.expose());
    e
}

/// 감싸기.
pub fn wrap(method: Method, key_blob: &SecretBytes, public: &PublicKey, password: &SecretBytes) -> Result<Wrapped, Fail> {
    match method {
        Method::Dpapi => {
            let ent = entropy(public, password);
            let input = blob_of(key_blob.expose())?;
            let ent_blob = blob_of(ent.expose())?;
            let mut out = CRYPT_INTEGER_BLOB::default();
            // SAFETY: 입력·엔트로피는 호출 동안 살아 있는 읽기 전용 버퍼(함수가 쓰지 않는다), 설명·예약·프롬프트 없음, 출력은 LocalFree.
            unsafe { CryptProtectData(&input, None, Some(&ent_blob), None, None, CRYPTPROTECT_UI_FORBIDDEN, &mut out) }
                .map_err(|e| Fail::os(format!("CryptProtectData 실패 0x{:08X}", e.code().0 as u32)))?;
            // SAFETY: 성공 — out.pbData 는 cbData 바이트의 LocalAlloc 버퍼.
            let blob = unsafe { std::slice::from_raw_parts(out.pbData, out.cbData as usize) }.to_vec();
            // SAFETY: CryptProtectData 가 준 버퍼를 한 번 푼다.
            unsafe {
                let _ = LocalFree(Some(HLOCAL(out.pbData.cast())));
            }
            Ok(Wrapped { method, blob, salt: None, iterations: None })
        }
        Method::Portable => {
            let mut salt = [0u8; SALT_LEN];
            let mut nonce = [0u8; NONCE_LEN];
            cng::random(&mut salt).map_err(crypto_fail)?;
            cng::random(&mut nonce).map_err(crypto_fail)?;
            let k = pbkdf2(password, &salt, PBKDF2_ITERATIONS)?;
            let aes = AesGcmKey::new(k.expose()).map_err(crypto_fail)?;
            let sealed = aes.seal(&nonce, &aad(public), key_blob.expose()).map_err(crypto_fail)?;
            let mut blob = Vec::with_capacity(NONCE_LEN + sealed.len());
            blob.extend_from_slice(&nonce);
            blob.extend_from_slice(&sealed);
            Ok(Wrapped { method, blob, salt: Some(salt), iterations: Some(PBKDF2_ITERATIONS) })
        }
    }
}

/// 풀기 — 암호가 틀리거나(엔트로피·태그 불일치) 다른 PC·사용자(DPAPI)면 거부. 결과 블롭의 모양과 공개 키 짝까지 확인한다.
pub fn unwrap(w: &Wrapped, public: &PublicKey, password: &SecretBytes) -> Result<SecretBytes, Fail> {
    let key_blob = match w.method {
        Method::Dpapi => {
            let ent = entropy(public, password);
            let input = blob_of(&w.blob)?;
            let ent_blob = blob_of(ent.expose())?;
            let mut out = CRYPT_INTEGER_BLOB::default();
            // SAFETY: 위와 같음. 설명 문자열은 받지 않는다(None).
            unsafe { CryptUnprotectData(&input, None, Some(&ent_blob), None, None, CRYPTPROTECT_UI_FORBIDDEN, &mut out) }.map_err(|e| {
                Fail::refused(format!(
                    "키를 풀지 못했습니다 — 암호가 틀렸거나, 이 키를 만든 PC·Windows 사용자가 아닙니다(CryptUnprotectData 0x{:08X})",
                    e.code().0 as u32
                ))
            })?;
            // SAFETY: 성공 — out.pbData 는 cbData 바이트의 LocalAlloc 버퍼. 지우는 버퍼로 복사한 뒤 원래 버퍼를 지우고 푼다.
            let plain = unsafe { std::slice::from_raw_parts_mut(out.pbData, out.cbData as usize) };
            let mut copy = SecretBytes::with_capacity(plain.len());
            copy.extend_from_slice(plain);
            wipe(plain);
            // SAFETY: CryptUnprotectData 가 준 버퍼를 한 번 푼다.
            unsafe {
                let _ = LocalFree(Some(HLOCAL(out.pbData.cast())));
            }
            copy
        }
        Method::Portable => {
            let (Some(salt), Some(iters)) = (w.salt, w.iterations) else {
                return Err(Fail::refused("휴대용 키 파일에 소금·반복 횟수가 없습니다"));
            };
            if !(PBKDF2_MIN..=PBKDF2_MAX).contains(&iters) {
                return Err(Fail::refused("키 파일의 반복 횟수가 허용 범위 밖입니다"));
            }
            if w.blob.len() < NONCE_LEN {
                return Err(Fail::refused("키 파일의 감싼 블롭이 너무 짧습니다"));
            }
            let (nonce, sealed) = w.blob.split_at(NONCE_LEN);
            let nonce: [u8; NONCE_LEN] = nonce.try_into().map_err(|_| Fail::refused("논스 길이"))?;
            let k = pbkdf2(password, &salt, iters)?;
            let aes = AesGcmKey::new(k.expose()).map_err(crypto_fail)?;
            match aes.open(&nonce, &aad(public), sealed) {
                Ok(plain) => SecretBytes::new(plain),
                Err(CryptoError::AuthFailed) => {
                    return Err(Fail::refused("키를 풀지 못했습니다 — 암호가 틀렸거나 키 파일이 바뀌었습니다"));
                }
                Err(e) => return Err(crypto_fail(e)),
            }
        }
    };
    // 블롭 모양 + 블롭 안의 공개 값이 파일의 공개 키와 같은지(같지 않으면 쓰지 않는다)
    let inner = ecdsa::public_of_blob(key_blob.expose())?;
    if inner != *public {
        return Err(Fail::refused("풀어 낸 개인 키가 키 파일의 공개 키와 짝이 아닙니다"));
    }
    Ok(key_blob)
}

fn aad(public: &PublicKey) -> Vec<u8> {
    let mut a = Vec::with_capacity(CONTEXT.len() + public.len());
    a.extend_from_slice(CONTEXT);
    a.extend_from_slice(public);
    a
}

fn crypto_fail(e: CryptoError) -> Fail {
    Fail::os(format!("CNG 실패: {e}"))
}

/// PBKDF2-HMAC-SHA256 → 32바이트(지우는 값).
fn pbkdf2(password: &SecretBytes, salt: &[u8], iterations: u64) -> Result<Secret32, Fail> {
    let mut h = BCRYPT_ALG_HANDLE::default();
    // SAFETY: h 쓰기 자리, 상수 알고리즘 이름, HMAC 플래그(PBKDF2 의 PRF 요구).
    let st = unsafe { BCryptOpenAlgorithmProvider(&mut h, BCRYPT_SHA256_ALGORITHM, PCWSTR::null(), BCRYPT_ALG_HANDLE_HMAC_FLAG) };
    if st.0 < 0 {
        return Err(Fail::os(format!("BCryptOpenAlgorithmProvider(SHA256 HMAC) 실패 0x{:08X}", st.0 as u32)));
    }
    let mut out = [0u8; 32];
    // SAFETY: h 는 방금 연 HMAC 공급자, 암호·소금 읽기 전용, out 32바이트 쓰기 자리, 플래그 0.
    let st = unsafe { BCryptDeriveKeyPBKDF2(h, Some(password.expose()), Some(salt), iterations, &mut out, 0) };
    // SAFETY: 위에서 연 공급자를 한 번 닫는다.
    unsafe {
        let _ = BCryptCloseAlgorithmProvider(h, 0);
    }
    let key = Secret32::new(out);
    wipe(&mut out);
    if st.0 < 0 {
        return Err(Fail::os(format!("BCryptDeriveKeyPBKDF2 실패 0x{:08X}", st.0 as u32)));
    }
    Ok(key)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn pw(s: &str) -> SecretBytes {
        SecretBytes::new(s.as_bytes().to_vec())
    }

    #[test]
    fn both_methods_round_trip_and_reject_wrong_password() {
        let (blob, public) = ecdsa::generate().unwrap();
        for m in [Method::Dpapi, Method::Portable] {
            let w = wrap(m, &blob, &public, &pw("시험 암호 correct horse")).unwrap();
            assert!(!w.blob.windows(32).any(|win| win == &blob.expose()[72..]), "{m:?}: d 가 그대로 보이면 안 된다");
            let back = unwrap(&w, &public, &pw("시험 암호 correct horse")).unwrap();
            assert_eq!(back.expose(), blob.expose());
            assert!(unwrap(&w, &public, &pw("시험 암호 correct hors")).is_err(), "{m:?}: 틀린 암호");
            // 파일의 공개 키를 바꾸면(엔트로피·덧붙인 데이터가 달라져) 풀리지 않는다
            let (_, other) = ecdsa::generate().unwrap();
            assert!(unwrap(&w, &other, &pw("시험 암호 correct horse")).is_err(), "{m:?}: 다른 공개 키");
        }
    }

    #[test]
    fn portable_rejects_tampering_and_bad_iterations() {
        let (blob, public) = ecdsa::generate().unwrap();
        let w = wrap(Method::Portable, &blob, &public, &pw("p")).unwrap();
        let mut t = w.clone();
        let last = t.blob.len() - 1;
        t.blob[last] ^= 1;
        assert!(unwrap(&t, &public, &pw("p")).is_err());
        let mut t = w.clone();
        t.iterations = Some(1);
        assert!(unwrap(&t, &public, &pw("p")).is_err());
        let mut t = w;
        t.salt = None;
        assert!(unwrap(&t, &public, &pw("p")).is_err());
        assert_eq!(Method::parse(Method::Portable.as_str()), Some(Method::Portable));
        assert_eq!(Method::parse("dpapi"), None);
    }
}
