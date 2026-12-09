//! ECDSA P-256 — Windows CNG(`bcrypt.dll`). 외부 크레이트 0.
//!
//! 공식 문서 대조(learn.microsoft.com, 2026-11-20 — `docs/r6/S7-RESULT.md` §5):
//! - `BCryptGenerateKeyPair(hAlgorithm, phKey, dwLength, dwFlags)` — "dwLength: The length, in bits, of the key." ECDSA P-256 공급자에서
//!   256. 만든 키는 "cannot be used until the BCryptFinalizeKeyPair function is called". `dwFlags` 0.
//! - `BCryptFinalizeKeyPair(hKey, 0)` — 마무리 뒤에만 내보내기·서명.
//! - `BCryptExportKey(hKey, NULL, BCRYPT_ECCPRIVATE_BLOB, pbOutput, cbOutput, pcbResult, 0)` — "If this parameter [pbOutput] is NULL,
//!   this function will place the required size in the pcbResult". 블롭 = `BCRYPT_ECCKEY_BLOB { dwMagic, cbKey }` + X[cbKey] + Y[cbKey]
//!   + d[cbKey], 빅 엔디언, magic `BCRYPT_ECDSA_PRIVATE_P256_MAGIC`(`ECS2`), cbKey 32 → 104바이트.
//! - `BCryptSignHash(hKey, NULL, pbInput, cbInput, pbOutput, cbOutput, pcbResult, 0)` — ECDSA 는 패딩 정보 NULL·플래그 0, 입력은 미리
//!   계산한 해시. **서명 형식(r ‖ s 64바이트, 각 32바이트 빅 엔디언)은 문서에 적혀 있지 않다**([미문서]) — S4 실측(64바이트·검증
//!   통과·DER 거부)과 이 도구의 시험(만든 서명을 앱 검증기가 통과)으로 확인한다.
//! - `BCryptImportKeyPair(…, BCRYPT_ECCPUBLIC_BLOB | BCRYPT_ECCPRIVATE_BLOB, …, 0)` — 플래그 0 = 키 검증 켬.
//!
//! 키 핸들 파기(`BCryptDestroyKey`)는 메모리 지우기를 보장한다는 문구가 없다 — 이 모듈이 직접 쥔 버퍼(내보낸 블롭)만 지운다.

use crate::Fail;
use pcdeck_core::peers::crypto::{SecretBytes, cng};
use pcdeck_core::update::keys::{PUBLIC_KEY_LEN, PublicKey, SIGNATURE_LEN};
use pcdeck_core::update::verify;
use windows::Win32::Foundation::NTSTATUS;
use windows::Win32::Security::Cryptography::{
    BCRYPT_ALG_HANDLE, BCRYPT_ECCPRIVATE_BLOB, BCRYPT_ECCPUBLIC_BLOB, BCRYPT_ECDSA_P256_ALGORITHM, BCRYPT_ECDSA_PRIVATE_P256_MAGIC,
    BCRYPT_FLAGS, BCRYPT_KEY_HANDLE, BCRYPT_OPEN_ALGORITHM_PROVIDER_FLAGS, BCryptCloseAlgorithmProvider, BCryptDestroyKey,
    BCryptExportKey, BCryptFinalizeKeyPair, BCryptGenerateKeyPair, BCryptImportKeyPair, BCryptOpenAlgorithmProvider, BCryptSignHash,
};
use windows::core::PCWSTR;

/// 좌표 길이(P-256).
pub const COORD: usize = 32;
/// 개인 블롭 길이 = 머리 8 + X 32 + Y 32 + d 32.
pub const PRIVATE_BLOB_LEN: usize = 8 + 3 * COORD;
/// 키 길이(비트) — `BCryptGenerateKeyPair` 의 `dwLength`.
const KEY_BITS: u32 = 256;

fn nt(api: &'static str, st: NTSTATUS) -> Result<(), Fail> {
    if st.0 < 0 { Err(Fail::os(format!("{api} 실패 0x{:08X}", st.0 as u32))) } else { Ok(()) }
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
            // SAFETY: 이 구조체가 만든(가져온) 키를 한 번 파기한다.
            unsafe {
                let _ = BCryptDestroyKey(self.0);
            }
        }
    }
}

fn open() -> Result<Alg, Fail> {
    let mut h = BCRYPT_ALG_HANDLE::default();
    // SAFETY: h 는 쓰기 자리, 알고리즘 이름은 상수, 구현 이름 NULL = 기본 공급자.
    let st = unsafe {
        BCryptOpenAlgorithmProvider(&mut h, BCRYPT_ECDSA_P256_ALGORITHM, PCWSTR::null(), BCRYPT_OPEN_ALGORITHM_PROVIDER_FLAGS(0))
    };
    nt("BCryptOpenAlgorithmProvider(ECDSA_P256)", st)?;
    Ok(Alg(h))
}

/// 새 키 쌍 — (개인 블롭 104바이트(지우는 버퍼), 공개 키 65바이트).
pub fn generate() -> Result<(SecretBytes, PublicKey), Fail> {
    let alg = open()?;
    let mut k = BCRYPT_KEY_HANDLE::default();
    // SAFETY: alg 은 방금 연 공급자, k 는 쓰기 자리, 길이 256비트, 플래그 0.
    nt("BCryptGenerateKeyPair", unsafe { BCryptGenerateKeyPair(alg.0, &mut k, KEY_BITS, 0) })?;
    let key = Key(k);
    // SAFETY: key 는 방금 만든 키(마무리 전), 플래그 0.
    nt("BCryptFinalizeKeyPair", unsafe { BCryptFinalizeKeyPair(key.0, 0) })?;
    let mut need = 0u32;
    // SAFETY: 출력 NULL = 필요한 크기만 묻기.
    nt("BCryptExportKey(크기)", unsafe { BCryptExportKey(key.0, None, BCRYPT_ECCPRIVATE_BLOB, None, &mut need, 0) })?;
    if need as usize != PRIVATE_BLOB_LEN {
        return Err(Fail::os(format!("BCryptExportKey 크기가 예상과 다릅니다({need} ≠ {PRIVATE_BLOB_LEN})")));
    }
    let mut buf = vec![0u8; PRIVATE_BLOB_LEN];
    let mut got = 0u32;
    // SAFETY: buf 는 need 바이트의 쓰기 자리.
    let st = unsafe { BCryptExportKey(key.0, None, BCRYPT_ECCPRIVATE_BLOB, Some(&mut buf), &mut got, 0) };
    // 버퍼는 곧바로 지우는 버퍼로 옮긴다(이동 — 복사본 없음). 실패해도 drop 에서 지워진다.
    let blob = SecretBytes::new(buf);
    nt("BCryptExportKey", st)?;
    if got as usize != PRIVATE_BLOB_LEN {
        return Err(Fail::os("BCryptExportKey 길이가 모자랍니다"));
    }
    let public = public_of_blob(blob.expose())?;
    Ok((blob, public))
}

/// 개인 블롭 모양(magic·cbKey·길이) 확인 + 공개 키(`04 ‖ X ‖ Y`) 꺼내기.
pub fn public_of_blob(blob: &[u8]) -> Result<PublicKey, Fail> {
    if blob.len() != PRIVATE_BLOB_LEN {
        return Err(Fail::refused("키 블롭 길이가 틀렸습니다"));
    }
    let magic = u32::from_le_bytes([blob[0], blob[1], blob[2], blob[3]]);
    let cb = u32::from_le_bytes([blob[4], blob[5], blob[6], blob[7]]);
    if magic != BCRYPT_ECDSA_PRIVATE_P256_MAGIC || cb as usize != COORD {
        return Err(Fail::refused("키 블롭이 ECDSA P-256 개인 키가 아닙니다"));
    }
    let mut public = [0u8; PUBLIC_KEY_LEN];
    public[0] = 0x04;
    public[1..].copy_from_slice(&blob[8..8 + 2 * COORD]);
    Ok(public)
}

/// 공개 키가 곡선 위 점으로 CNG 에 받아들여지는가(가져오기 + 키 검증).
pub fn public_key_valid(point: &PublicKey) -> bool {
    let Some(blob) = verify::public_blob(point) else { return false };
    let Ok(alg) = open() else { return false };
    let mut k = BCRYPT_KEY_HANDLE::default();
    // SAFETY: alg 유효, blob 72바이트 읽기 전용, 플래그 0 = 검증 켬.
    let st = unsafe { BCryptImportKeyPair(alg.0, None, BCRYPT_ECCPUBLIC_BLOB, &mut k, &blob, 0) };
    if st.0 < 0 {
        return false;
    }
    drop(Key(k));
    true
}

/// `message` 의 SHA-256 에 개인 블롭으로 서명 → P1363 `r ‖ s` 64바이트. 블롭은 CNG 가 가져오며 키 검증(블롭의 X·Y 가 d 와 맞는지)을
/// 한다. 서명 길이가 64 가 아니면 실패(DER 등 다른 형식이 나오면 쓰지 않는다).
pub fn sign(blob: &SecretBytes, message: &[u8]) -> Result<[u8; SIGNATURE_LEN], Fail> {
    public_of_blob(blob.expose())?;
    let digest = cng::sha256(&[message]).map_err(|e| Fail::os(format!("SHA-256 실패: {e}")))?;
    let alg = open()?;
    let mut k = BCRYPT_KEY_HANDLE::default();
    // SAFETY: alg 유효, blob 104바이트 읽기 전용, k 쓰기 자리, 플래그 0(키 검증 켬).
    let st = unsafe { BCryptImportKeyPair(alg.0, None, BCRYPT_ECCPRIVATE_BLOB, &mut k, blob.expose(), 0) };
    nt("BCryptImportKeyPair(ECCPRIVATEBLOB)", st)?;
    let key = Key(k);
    let mut len = 0u32;
    // SAFETY: 출력 NULL = 서명 길이만 묻기. 패딩 정보 NULL·플래그 0(ECDSA).
    nt("BCryptSignHash(크기)", unsafe { BCryptSignHash(key.0, None, &digest, None, &mut len, BCRYPT_FLAGS(0)) })?;
    if len as usize != SIGNATURE_LEN {
        return Err(Fail::os(format!("BCryptSignHash 서명 길이가 {len} — P1363 64바이트가 아닙니다")));
    }
    let mut sig = [0u8; SIGNATURE_LEN];
    let mut got = 0u32;
    // SAFETY: sig 는 64바이트 쓰기 자리.
    nt("BCryptSignHash", unsafe { BCryptSignHash(key.0, None, &digest, Some(&mut sig), &mut got, BCRYPT_FLAGS(0)) })?;
    if got as usize != SIGNATURE_LEN {
        return Err(Fail::os("BCryptSignHash 서명 길이가 모자랍니다"));
    }
    Ok(sig)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn generate_sign_verify_with_core_verifier() {
        let (blob, public) = generate().unwrap();
        assert_eq!(blob.len(), PRIVATE_BLOB_LEN);
        assert_eq!(public[0], 0x04);
        assert!(public_key_valid(&public));
        let msg = b"pcdeck-update-v1\n{}";
        let sig = sign(&blob, msg).unwrap();
        assert_eq!(verify::p256(&public, msg, &sig), Ok(true));
        assert_eq!(verify::p256(&public, b"other", &sig), Ok(false));
        // 두 번 만든 키는 다르다
        let (_, other) = generate().unwrap();
        assert_ne!(public, other);
    }

    #[test]
    fn blob_shape_is_checked() {
        let (blob, _) = generate().unwrap();
        let mut bad = blob.expose().to_vec();
        bad[0] ^= 1;
        assert!(public_of_blob(&bad).is_err());
        assert!(public_of_blob(&bad[..100]).is_err());
        // X 를 바꾼 블롭은 CNG 키 검증에서 거부된다(d 와 맞지 않는 공개 값)
        let mut tampered = blob.expose().to_vec();
        tampered[9] ^= 1;
        assert!(sign(&SecretBytes::new(tampered), b"m").is_err());
    }
}
