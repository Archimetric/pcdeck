//! ECDSA P-256 서명 검증 — Windows CNG (SPEC-R6 §4.2 2). 외부 크레이트 0(기존 `Win32_Security_Cryptography` 기능).
//!
//! 공식 문서 대조(learn.microsoft.com, 2026-11-20 — `docs/r6/S4-RESULT.md` evidence 표):
//! - `BCRYPT_ECDSA_P256_ALGORITHM` = `L"ECDSA_P256"` — "The 256-bit prime elliptic curve digital signature algorithm (FIPS 186-2)"
//!   (CNG Algorithm Identifiers).
//! - `BCRYPT_ECCKEY_BLOB { ULONG dwMagic; ULONG cbKey; }` + `BYTE X[cbKey]` + `BYTE Y[cbKey]`, "The X and Y coordinates are unsigned
//!   integers encoded in big-endian format". 공개 키 magic = `BCRYPT_ECDSA_PUBLIC_P256_MAGIC`(0x31534345 `ECS1`), `cbKey` = 32 →
//!   블롭 72바이트 = 헤더 8 + 65바이트 비압축 점에서 `04` 를 뗀 64바이트.
//! - `BCryptImportKeyPair(alg, NULL, BCRYPT_ECCPUBLIC_BLOB, &key, blob, 0)` — 플래그 0 = 키 검증 켬(곡선 밖 점은 가져오기에서 실패).
//! - `BCryptVerifySignature(key, NULL, pbHash, cbHash, pbSignature, cbSignature, 0)` — "When dwFlags is 0, this parameter
//!   [pPaddingInfo] must be NULL", ECDSA 는 "the original message to be verified must first be hashed, and the resultant hash value
//!   (pre-hash) is passed in the pbHash buffer". 성공 = `STATUS_SUCCESS`, 불일치 = `STATUS_INVALID_SIGNATURE`.
//! - **서명 형식(P1363 `r ‖ s` 64바이트)은 문서에 적혀 있지 않다**([미문서]) — `BCryptSignHash` 가 내는 길이 64 와 그 서명의 검증
//!   통과, DER(70~72바이트) 거부를 시험이 실측한다(`tests/update_channel.rs`).

use crate::peers::crypto::cng;
use windows::Win32::Foundation::NTSTATUS;
use windows::Win32::Security::Cryptography::{
    BCRYPT_ALG_HANDLE, BCRYPT_ECCPUBLIC_BLOB, BCRYPT_ECDSA_P256_ALGORITHM, BCRYPT_ECDSA_PUBLIC_P256_MAGIC, BCRYPT_FLAGS,
    BCRYPT_KEY_HANDLE, BCRYPT_OPEN_ALGORITHM_PROVIDER_FLAGS, BCryptCloseAlgorithmProvider, BCryptDestroyKey, BCryptImportKeyPair,
    BCryptOpenAlgorithmProvider, BCryptVerifySignature,
};
use windows::core::PCWSTR;

/// 좌표 길이(P-256).
const COORD: usize = 32;
/// `STATUS_INVALID_SIGNATURE`.
pub const STATUS_INVALID_SIGNATURE: u32 = 0xC000_A000;

/// CNG 호출 실패(이름·NTSTATUS). 값(키·서명)은 담지 않는다.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct CngError {
    pub api: &'static str,
    pub status: u32,
}

fn fail(api: &'static str, st: NTSTATUS) -> CngError {
    CngError { api, status: st.0 as u32 }
}

struct Alg(BCRYPT_ALG_HANDLE);

impl Drop for Alg {
    fn drop(&mut self) {
        if !self.0.is_invalid() {
            // SAFETY: 이 구조체가 연 공급자를 한 번 닫는다.
            unsafe {
                let _ = BCryptCloseAlgorithmProvider(self.0, 0);
            }
        }
    }
}

struct Key(BCRYPT_KEY_HANDLE);

impl Drop for Key {
    fn drop(&mut self) {
        if !self.0.is_invalid() {
            // SAFETY: 이 구조체가 가져온 키를 한 번 파기한다.
            unsafe {
                let _ = BCryptDestroyKey(self.0);
            }
        }
    }
}

/// 65바이트 비압축 점 → `BCRYPT_ECCPUBLIC_BLOB`(72바이트). 첫 바이트가 `04` 가 아니면 `None`.
pub fn public_blob(point: &[u8; 65]) -> Option<[u8; 8 + 2 * COORD]> {
    let (&tag, xy) = point.split_first()?;
    if tag != 0x04 {
        return None;
    }
    let mut blob = [0u8; 8 + 2 * COORD];
    blob[..4].copy_from_slice(&BCRYPT_ECDSA_PUBLIC_P256_MAGIC.to_le_bytes());
    blob[4..8].copy_from_slice(&(COORD as u32).to_le_bytes());
    blob[8..].copy_from_slice(xy);
    Some(blob)
}

/// `message` 의 SHA-256 에 대한 P1363 서명(`r ‖ s`)이 `point` 로 맞는가. `Ok(false)` = 서명 불일치 또는 키 가져오기 거부(곡선 밖
/// 점·잘못된 첫 바이트). `Err` = 그 밖의 CNG 실패(호출자는 거부로 다룬다).
pub fn p256(point: &[u8; 65], message: &[u8], signature: &[u8; 2 * COORD]) -> Result<bool, CngError> {
    let Some(blob) = public_blob(point) else {
        return Ok(false);
    };
    let digest = cng::sha256(&[message]).map_err(|_| CngError { api: "BCryptHash(SHA256)", status: 0 })?;
    let mut h = BCRYPT_ALG_HANDLE::default();
    // SAFETY: h 는 쓰기 자리, 알고리즘 이름은 상수, 구현 이름 NULL = 기본 공급자.
    let st = unsafe {
        BCryptOpenAlgorithmProvider(&mut h, BCRYPT_ECDSA_P256_ALGORITHM, PCWSTR::null(), BCRYPT_OPEN_ALGORITHM_PROVIDER_FLAGS(0))
    };
    if st.0 < 0 {
        return Err(fail("BCryptOpenAlgorithmProvider(ECDSA_P256)", st));
    }
    let alg = Alg(h);
    let mut k = BCRYPT_KEY_HANDLE::default();
    // SAFETY: alg 은 방금 연 공급자, 가져오기 키 없음, k 는 쓰기 자리, blob 은 72바이트 읽기 전용, 플래그 0(검증 켬).
    let st = unsafe { BCryptImportKeyPair(alg.0, None, BCRYPT_ECCPUBLIC_BLOB, &mut k, &blob, 0) };
    if st.0 < 0 {
        return Ok(false);
    }
    let key = Key(k);
    // SAFETY: key 는 가져온 공개 키, 패딩 정보 NULL(플래그 0), digest 32바이트·signature 64바이트 읽기 전용.
    let st = unsafe { BCryptVerifySignature(key.0, None, &digest, signature, BCRYPT_FLAGS(0)) };
    match st.0 as u32 {
        0 => Ok(true),
        STATUS_INVALID_SIGNATURE => Ok(false),
        _ => Err(fail("BCryptVerifySignature", st)),
    }
}
