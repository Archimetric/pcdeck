//! Windows CNG(`bcrypt.dll`) 래퍼 — X25519 · AES-256-GCM · SHA-256 · HMAC-SHA-256 · 시스템 난수 (PAIRING-SPEC §2.2).
//!
//! 외부 크레이트 0 — 기존 `windows` 크레이트의 `Win32_Security_Cryptography` 기능만 쓴다(Cargo.toml 변화 없음).
//!
//! 공식 문서·실측 대조 (DOC-ORACLE §1 C-1~C-5·§2.1 — 이 회차 이전에 대조됨, 여기서는 그 규칙을 코드로 옮긴다):
//! - X25519 절차: `BCryptOpenAlgorithmProvider(BCRYPT_ECDH_ALGORITHM)` → `BCryptSetProperty(BCRYPT_ECC_CURVE_NAME,
//!   "curve25519")` → `BCryptGenerateKeyPair`·`BCryptFinalizeKeyPair` / `BCryptImportKeyPair` → `BCryptSecretAgreement` →
//!   `BCryptDeriveKey(BCRYPT_KDF_RAW_SECRET)` (CNG Named Elliptic Curves·CNG Algorithm Identifiers Remarks·BCryptDeriveKey).
//! - 확정 규칙(DOC-ORACLE §2.1 실측): ① 블롭의 X·d 칸 = RFC 7748 표기(리틀 엔디언) 그대로, 공개 72바이트 magic `ECKP`,
//!   개인 104바이트 magic `ECKV`, `cbKey`=32, Y 칸 전부 0 ② `BCRYPT_KDF_RAW_SECRET` 출력 = RFC 표기의 **역순** → 뒤집어
//!   쓴다 ③ 외부 스칼라는 클램핑한 값만 가져와진다 — 제품은 CNG 생성 키만, 시험 벡터 재생만 클램핑 후 가져오기
//!   ([`X25519KeyPair::test_vector_from_scalar`]) ④ 낮은 차수 u=0 은 가져오기에서 거부.
//! - 이 회차 실측(R5-T3, 이 PC, `peers_crypto_cng.rs` 의 `measure_*` 시험이 출력·고정): `BCryptGenerateKeyPair` 길이 인자
//!   [`X25519_GENERATE_BITS`](255·0 성공, 256·512 거부), u 의 최상위 비트·비정규 u·차단 목록 12값·RFC 7748 §5.2 u 처리
//!   — 결과는 아래 [`X25519KeyPair::dh`] 문서.
//! - AES-GCM: `BCRYPT_CHAINING_MODE = BCRYPT_CHAIN_MODE_GCM`, `BCRYPT_AUTHENTICATED_CIPHER_MODE_INFO`(cbSize·dwInfoVersion=1,
//!   pbMacContext NULL), 복호 실패 = `STATUS_AUTH_TAG_MISMATCH`(0xC000A002), `BCRYPT_BLOCK_PADDING` 금지(BCryptEncrypt·
//!   BCryptDecrypt·BCRYPT_AUTHENTICATED_CIPHER_MODE_INFO 문서). 논스 12바이트·태그 16바이트(CAVP 실측).
//! - HMAC-SHA-256 = 의사 핸들 `BCRYPT_HMAC_SHA256_ALG_HANDLE` + `BCryptHash`(Win10+), SHA-256 = `BCRYPT_SHA256_ALG_HANDLE` +
//!   `BCryptHash`(CNG Algorithm Pseudo-handles·BCryptHash 문서). 난수 = `BCryptGenRandom(NULL, …, SYSTEM_PREFERRED_RNG)`.
//! - `BCryptDestroyKey`·`BCryptDestroySecret` 는 "destroys" 뿐 메모리 지우기 보장 문구 없음(C-5 미문서) — 핸들 해제까지만
//!   믿고, 이 파일이 직접 들고 있는 버퍼는 [`super::wipe`] 로 지운다.
//!
//! **정규 표현 검사를 하지 않는다(C-3, 사양 §6.8)**: 상대 공개 키의 최상위 비트·u ≥ p 검사는 Noise 계층([`super::noise`])과
//! `devices` 저장 때만 한다. 래퍼는 최상위 비트를 RFC 7748 §5 대로 지울 뿐 거르지 않는다 — RFC 7748 §5.2 벡터 2(u 의 최상위
//! 비트 1)는 래퍼의 시험 벡터 경로([`X25519KeyPair::test_vector_dh_unvalidated`])에서 RFC 값 그대로 나온다. 제품 경로
//! ([`X25519KeyPair::dh`])는 CNG 기본 검증이 곡선 밖 u 를 거부하므로 §5.2 의 u 두 개를 가져오지 않는다(실측 — 그 함수 문서).

use super::{CryptoError, Secret32, SecretBytes, wipe};
use std::ffi::c_void;
use windows::Win32::Foundation::NTSTATUS;
use windows::Win32::Security::Cryptography::{
    BCRYPT_AES_ALGORITHM, BCRYPT_ALG_HANDLE, BCRYPT_AUTHENTICATED_CIPHER_MODE_INFO,
    BCRYPT_AUTHENTICATED_CIPHER_MODE_INFO_VERSION, BCRYPT_CHAIN_MODE_GCM, BCRYPT_CHAINING_MODE, BCRYPT_ECC_CURVE_NAME,
    BCRYPT_ECCPRIVATE_BLOB, BCRYPT_ECCPUBLIC_BLOB, BCRYPT_ECDH_ALGORITHM, BCRYPT_ECDH_PRIVATE_GENERIC_MAGIC,
    BCRYPT_ECDH_PUBLIC_GENERIC_MAGIC, BCRYPT_FLAGS, BCRYPT_HANDLE, BCRYPT_HMAC_SHA256_ALG_HANDLE, BCRYPT_KDF_RAW_SECRET,
    BCRYPT_KEY_HANDLE, BCRYPT_NO_KEY_VALIDATION, BCRYPT_OPEN_ALGORITHM_PROVIDER_FLAGS, BCRYPT_SECRET_HANDLE, BCRYPT_SHA256_ALG_HANDLE,
    BCRYPT_USE_SYSTEM_PREFERRED_RNG, BCryptCloseAlgorithmProvider, BCryptDecrypt, BCryptDeriveKey, BCryptDestroyKey,
    BCryptDestroySecret, BCryptEncrypt, BCryptExportKey, BCryptFinalizeKeyPair, BCryptGenRandom, BCryptGenerateKeyPair,
    BCryptGenerateSymmetricKey, BCryptHash, BCryptImportKeyPair, BCryptOpenAlgorithmProvider, BCryptSecretAgreement,
    BCryptSetProperty,
};
use windows::core::PCWSTR;

/// X25519 공개 키·스칼라·DH 결과 길이.
pub const X25519_LEN: usize = 32;
/// `BCryptGenerateKeyPair` 의 길이 인자 — **이 PC 실측값**(DOC-ORACLE O-#27 ⑨, MASTERPLAN-R5 T3 행). 문서는 이름 지정 곡선의
/// 길이를 적지 않는다([미문서] — C-1 행). 곡선 표의 "Key size 255" 를 넣었을 때 성공함을 `measure_generate_bits` 시험이 확인한다.
pub const X25519_GENERATE_BITS: u32 = 255;
/// CNG 공개 블롭 길이(헤더 8 + X 32 + Y 32) — DOC-ORACLE §2.1 ①.
pub const ECC_PUBLIC_BLOB_LEN: usize = 72;
/// CNG 개인 블롭 길이(헤더 8 + X 32 + Y 32 + d 32) — DOC-ORACLE §2.1 ①. T4 `keys.rs` 가 DPAPI 로 감싸 저장하는 형식.
pub const ECC_PRIVATE_BLOB_LEN: usize = 104;
/// AES-256 키 길이.
pub const AES_KEY_LEN: usize = 32;
/// GCM 논스 길이(Noise AESGCM — 4바이트 0 + 8바이트 빅 엔디언 카운터).
pub const GCM_NONCE_LEN: usize = 12;
/// GCM 태그 길이(Noise AESGCM "128-bit tag appended").
pub const GCM_TAG_LEN: usize = 16;
/// SHA-256·HMAC-SHA-256 출력 길이.
pub const SHA256_LEN: usize = 32;

const STATUS_AUTH_TAG_MISMATCH: u32 = 0xC000_A002;

fn st_u32(st: NTSTATUS) -> u32 {
    st.0 as u32
}

fn check(api: &'static str, st: NTSTATUS) -> Result<(), CryptoError> {
    if st.0 >= 0 { Ok(()) } else { Err(CryptoError::Cng { api, status: st_u32(st) }) }
}

/// 널 종료 UTF-16 바이트(BCryptSetProperty 문자열 값).
fn wide_bytes(p: PCWSTR) -> Vec<u8> {
    let mut v = Vec::new();
    // SAFETY: p 는 windows 크레이트의 `w!` 상수 — 널 종료 UTF-16 정적 문자열.
    let units = unsafe { p.as_wide() };
    for u in units.iter().copied().chain(std::iter::once(0u16)) {
        v.extend_from_slice(&u.to_le_bytes());
    }
    v
}

// ---------- 핸들 소유 ----------

/// 연 알고리즘 공급자 — drop 에서 한 번 닫는다.
struct Alg(BCRYPT_ALG_HANDLE);

impl Drop for Alg {
    fn drop(&mut self) {
        if !self.0.is_invalid() {
            // SAFETY: 이 구조체가 연 공급자를 한 번 닫는다. 실패는 할 수 있는 것이 없다.
            unsafe {
                let _ = BCryptCloseAlgorithmProvider(self.0, 0);
            }
        }
    }
}

/// CNG 키 핸들 — drop 에서 `BCryptDestroyKey`. (메모리 지우기 보장은 없다 — C-5.)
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

/// CNG 비밀 합의 핸들 — drop 에서 `BCryptDestroySecret`.
struct AgreedSecret(BCRYPT_SECRET_HANDLE);

impl Drop for AgreedSecret {
    fn drop(&mut self) {
        if !self.0.is_invalid() {
            // SAFETY: 이 구조체가 만든 비밀 핸들을 한 번 파기한다.
            unsafe {
                let _ = BCryptDestroySecret(self.0);
            }
        }
    }
}

fn open_alg(id: PCWSTR) -> Result<Alg, CryptoError> {
    let mut h = BCRYPT_ALG_HANDLE::default();
    // SAFETY: h 는 쓰기 가능한 자리, id 는 상수 PCWSTR, 구현 이름 NULL = 기본 공급자.
    let st = unsafe { BCryptOpenAlgorithmProvider(&mut h, id, PCWSTR::null(), BCRYPT_OPEN_ALGORITHM_PROVIDER_FLAGS(0)) };
    check("BCryptOpenAlgorithmProvider", st)?;
    Ok(Alg(h))
}

fn set_string_property(alg: &Alg, prop: PCWSTR, value: PCWSTR) -> Result<(), CryptoError> {
    let v = wide_bytes(value);
    // SAFETY: alg 은 이 구조체가 연 유효한 공급자, v 는 널 종료 UTF-16 바이트.
    let st = unsafe { BCryptSetProperty(BCRYPT_HANDLE::from(alg.0), prop, &v, 0) };
    check("BCryptSetProperty", st)
}

// ---------- 난수·해시·HMAC ----------

/// 시스템 난수로 `buf` 를 채운다(`BCryptGenRandom(NULL, …, BCRYPT_USE_SYSTEM_PREFERRED_RNG)` — SP800-90 CTR_DRBG).
pub fn random(buf: &mut [u8]) -> Result<(), CryptoError> {
    if buf.is_empty() {
        return Ok(());
    }
    // SAFETY: 알고리즘 핸들 없이 시스템 기본 생성기, buf 는 쓰기 가능한 바이트.
    let st = unsafe { BCryptGenRandom(None, buf, BCRYPT_USE_SYSTEM_PREFERRED_RNG) };
    check("BCryptGenRandom", st)
}

/// SHA-256(조각들을 이어 붙인 것). 입력은 공개 값이라는 전제(Noise `MixHash` 의 `h ‖ data`·`device_id`) — 비밀 입력에는
/// [`hmac_sha256`] 처럼 지우는 버퍼를 쓴다.
pub fn sha256(parts: &[&[u8]]) -> Result<[u8; SHA256_LEN], CryptoError> {
    let total: usize = parts.iter().map(|p| p.len()).sum();
    let mut input = Vec::with_capacity(total);
    for p in parts {
        input.extend_from_slice(p);
    }
    let mut out = [0u8; SHA256_LEN];
    // SAFETY: 의사 핸들(Win10+ — 열고 닫지 않는다), 비밀 없음, input 읽기, out 은 해시 길이 32 와 정확히 같다.
    let st = unsafe { BCryptHash(BCRYPT_SHA256_ALG_HANDLE, None, &input, &mut out) };
    check("BCryptHash(SHA256)", st)?;
    Ok(out)
}

/// HMAC-SHA-256(key, 조각들을 이어 붙인 것). 이어 붙인 입력 버퍼와 결과는 비밀로 다룬다(지움).
pub fn hmac_sha256(key: &[u8], parts: &[&[u8]]) -> Result<Secret32, CryptoError> {
    let total: usize = parts.iter().map(|p| p.len()).sum();
    let mut input = SecretBytes::with_capacity(total);
    for p in parts {
        input.extend_from_slice(p);
    }
    let mut out = Secret32::new([0u8; SHA256_LEN]);
    // SAFETY: 의사 핸들(Win10+), key·input 은 읽기 전용, 출력은 HMAC 길이 32 와 정확히 같다. 출력 자리는 Secret32 안이라
    // drop 에서 지워진다.
    let st = unsafe { BCryptHash(BCRYPT_HMAC_SHA256_ALG_HANDLE, Some(key), input.expose(), &mut out.0) };
    check("BCryptHash(HMAC_SHA256)", st)?;
    Ok(out)
}

// ---------- AES-256-GCM ----------

/// AES-256-GCM 키 하나(공급자 + 키 핸들 소유). Noise CipherState 의 `k`.
pub struct AesGcmKey {
    // 필드 순서 = drop 순서: 키를 먼저 파기하고 공급자를 닫는다.
    key: Key,
    _alg: Alg,
}

impl std::fmt::Debug for AesGcmKey {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("AesGcmKey(…)")
    }
}

impl AesGcmKey {
    /// 32바이트 키로 만든다. 키 바이트는 호출자가 지운다(보통 [`Secret32`] 에 들어 있다).
    pub fn new(key: &[u8; AES_KEY_LEN]) -> Result<AesGcmKey, CryptoError> {
        let alg = open_alg(BCRYPT_AES_ALGORITHM)?;
        set_string_property(&alg, BCRYPT_CHAINING_MODE, BCRYPT_CHAIN_MODE_GCM)?;
        let mut kh = BCRYPT_KEY_HANDLE::default();
        // SAFETY: alg 유효, 키 객체 버퍼 NULL(함수가 잡고 DestroyKey 가 푼다 — Win7+), key 읽기 전용.
        let st = unsafe { BCryptGenerateSymmetricKey(alg.0, &mut kh, None, key, 0) };
        check("BCryptGenerateSymmetricKey", st)?;
        Ok(AesGcmKey { key: Key(kh), _alg: alg })
    }

    /// 암호화 → `암호문 ‖ 태그 16바이트`. 평문이 비어 있어도 태그 16바이트가 나온다(Noise 빈 페이로드).
    pub fn seal(&self, nonce: &[u8; GCM_NONCE_LEN], ad: &[u8], plaintext: &[u8]) -> Result<Vec<u8>, CryptoError> {
        let mut out = vec![0u8; plaintext.len() + GCM_TAG_LEN];
        let (ct, tag) = out.split_at_mut(plaintext.len());
        self.run(true, nonce, ad, plaintext, ct, tag)?;
        Ok(out)
    }

    /// 복호화(`암호문 ‖ 태그`) → 평문. 태그가 틀리면 [`CryptoError::AuthFailed`].
    pub fn open(&self, nonce: &[u8; GCM_NONCE_LEN], ad: &[u8], sealed: &[u8]) -> Result<Vec<u8>, CryptoError> {
        if sealed.len() < GCM_TAG_LEN {
            return Err(CryptoError::BadLength);
        }
        let (ct, tag) = sealed.split_at(sealed.len() - GCM_TAG_LEN);
        let mut tag = tag.to_vec();
        let mut out = vec![0u8; ct.len()];
        match self.run(false, nonce, ad, ct, &mut out, &mut tag) {
            Ok(()) => Ok(out),
            Err(e) => {
                wipe(&mut out);
                Err(e)
            }
        }
    }

    fn run(
        &self,
        encrypt: bool,
        nonce: &[u8; GCM_NONCE_LEN],
        ad: &[u8],
        input: &[u8],
        output: &mut [u8],
        tag: &mut [u8],
    ) -> Result<(), CryptoError> {
        let mut nonce_buf = *nonce;
        let mut ad_buf = ad.to_vec();
        // `BCRYPT_INIT_AUTH_MODE_INFO` 매크로 상당: 구조체 전체 0 + cbSize + dwInfoVersion=1. 체인 안 함 → pbMacContext NULL.
        let info = BCRYPT_AUTHENTICATED_CIPHER_MODE_INFO {
            cbSize: std::mem::size_of::<BCRYPT_AUTHENTICATED_CIPHER_MODE_INFO>() as u32,
            dwInfoVersion: BCRYPT_AUTHENTICATED_CIPHER_MODE_INFO_VERSION,
            pbNonce: nonce_buf.as_mut_ptr(),
            cbNonce: GCM_NONCE_LEN as u32,
            pbAuthData: if ad_buf.is_empty() { std::ptr::null_mut() } else { ad_buf.as_mut_ptr() },
            cbAuthData: ad_buf.len() as u32,
            pbTag: tag.as_mut_ptr(),
            cbTag: tag.len() as u32,
            pbMacContext: std::ptr::null_mut(),
            cbMacContext: 0,
            cbAAD: 0,
            cbData: 0,
            dwFlags: 0,
        };
        let pinfo = &info as *const BCRYPT_AUTHENTICATED_CIPHER_MODE_INFO as *const c_void;
        let mut got = 0u32;
        let in_opt = if input.is_empty() { None } else { Some(input) };
        let out_opt = if output.is_empty() { None } else { Some(&mut *output) };
        // SAFETY: self.key 는 유효한 GCM 키 핸들. info 의 포인터(nonce_buf·ad_buf·tag)는 이 호출 동안 살아 있는 버퍼를 가리키고
        // 길이 칸과 맞다. IV 인자는 NULL(GCM 은 info 의 논스를 쓴다), 패딩 플래그 없음(인증 모드에서 금지).
        let st = unsafe {
            if encrypt {
                BCryptEncrypt(self.key.0, in_opt, Some(pinfo), None, out_opt, &mut got, BCRYPT_FLAGS(0))
            } else {
                BCryptDecrypt(self.key.0, in_opt, Some(pinfo), None, out_opt, &mut got, BCRYPT_FLAGS(0))
            }
        };
        if !encrypt && st_u32(st) == STATUS_AUTH_TAG_MISMATCH {
            return Err(CryptoError::AuthFailed);
        }
        check(if encrypt { "BCryptEncrypt(GCM)" } else { "BCryptDecrypt(GCM)" }, st)?;
        if got as usize != input.len() {
            return Err(CryptoError::BadLength);
        }
        Ok(())
    }
}

// ---------- X25519 ----------

fn open_x25519() -> Result<Alg, CryptoError> {
    let alg = open_alg(BCRYPT_ECDH_ALGORITHM)?;
    set_string_property(&alg, BCRYPT_ECC_CURVE_NAME, windows::core::w!("curve25519"))?;
    Ok(alg)
}

fn blob_header(magic: u32) -> [u8; 8] {
    let mut h = [0u8; 8];
    h[..4].copy_from_slice(&magic.to_le_bytes());
    h[4..].copy_from_slice(&(X25519_LEN as u32).to_le_bytes());
    h
}

fn import(alg: &Alg, blob_type: PCWSTR, blob: &[u8], flags: u32) -> Result<Key, NTSTATUS> {
    let mut k = BCRYPT_KEY_HANDLE::default();
    // SAFETY: alg 유효(곡선 지정 공급자), k 쓰기 자리, blob 읽기 전용.
    let st = unsafe { BCryptImportKeyPair(alg.0, None, blob_type, &mut k, blob, flags) };
    if st.0 >= 0 { Ok(Key(k)) } else { Err(st) }
}

fn export(key: &Key, blob_type: PCWSTR) -> Result<SecretBytes, CryptoError> {
    let mut cb = 0u32;
    // SAFETY: 크기만 묻는 호출(출력 버퍼 없음).
    let st = unsafe { BCryptExportKey(key.0, None, blob_type, None, &mut cb, 0) };
    check("BCryptExportKey(size)", st)?;
    if cb as usize > ECC_PRIVATE_BLOB_LEN {
        return Err(CryptoError::BadBlob);
    }
    let mut out = SecretBytes::new(vec![0u8; cb as usize]);
    // SAFETY: out 은 cb 바이트 쓰기 가능(SecretBytes 안 — drop 에서 지움).
    let st = unsafe { BCryptExportKey(key.0, None, blob_type, Some(&mut out.0), &mut cb, 0) };
    check("BCryptExportKey", st)?;
    out.0.truncate(cb as usize);
    Ok(out)
}

/// 상대 공개 u(RFC 7748 표기) → CNG 공개 키 핸들. 정규 표현 검사는 하지 않는다(C-3 — Noise 계층 몫).
/// 최상위 비트는 RFC 7748 §5 "implementations of X25519 MUST mask the most significant bit in the final byte" 대로
/// 지운 뒤 넘긴다(바이트 연산 — 검사가 아니라 X25519 의 입력 해석 규칙. CNG 는 최상위 비트가 1 인 u 를 검증을 꺼도 거부한다
/// — 실측). `validate=false` 는 `BCRYPT_NO_KEY_VALIDATION` — 시험 벡터 재생 전용([`X25519KeyPair::test_vector_dh_unvalidated`]).
fn import_peer_public(alg: &Alg, u: &[u8; X25519_LEN], validate: bool) -> Result<Key, CryptoError> {
    let mut blob = [0u8; ECC_PUBLIC_BLOB_LEN];
    blob[..8].copy_from_slice(&blob_header(BCRYPT_ECDH_PUBLIC_GENERIC_MAGIC));
    blob[8..40].copy_from_slice(u);
    blob[39] &= 0x7f;
    // Y 칸(40..72)은 0 — DOC-ORACLE §2.1 ①.
    let flags = if validate { 0 } else { BCRYPT_NO_KEY_VALIDATION };
    import(alg, BCRYPT_ECCPUBLIC_BLOB, &blob, flags).map_err(|st| CryptoError::PeerKeyRejected { status: st_u32(st) })
}

/// 비밀 합의 + `BCRYPT_KDF_RAW_SECRET` → 뒤집어 RFC 7748 표기로(DOC-ORACLE §2.1 ②). 뒤집기 전 버퍼도 지운다.
fn agree(private: &Key, public: &Key) -> Result<Secret32, CryptoError> {
    let raw = agree_raw_cng_order(private, public)?;
    let mut out = Secret32::new([0u8; X25519_LEN]);
    for (i, b) in raw.0.iter().enumerate() {
        out.0[X25519_LEN - 1 - i] = *b;
    }
    Ok(out)
}

/// 비밀 합의 + `BCRYPT_KDF_RAW_SECRET` 출력 그대로(CNG 순서 — RFC 표기의 역순). [`agree`] 만 부른다(단위 시험이 순서를 관측).
fn agree_raw_cng_order(private: &Key, public: &Key) -> Result<Secret32, CryptoError> {
    let mut s = BCRYPT_SECRET_HANDLE::default();
    // SAFETY: 두 키 핸들 유효, s 쓰기 자리.
    let st = unsafe { BCryptSecretAgreement(private.0, public.0, &mut s, 0) };
    check("BCryptSecretAgreement", st)?;
    let s = AgreedSecret(s);
    let mut raw = Secret32::new([0u8; X25519_LEN]);
    let mut cb = X25519_LEN as u32;
    // SAFETY: s 유효, 출력 32바이트(Secret32 안 — drop 에서 지움), KDF 매개변수 없음.
    let st = unsafe { BCryptDeriveKey(s.0, BCRYPT_KDF_RAW_SECRET, None, Some(&mut raw.0), &mut cb, 0) };
    check("BCryptDeriveKey(RAW_SECRET)", st)?;
    if cb as usize != X25519_LEN {
        return Err(CryptoError::BadLength);
    }
    Ok(raw)
}

/// X25519 키 쌍(CNG 키 핸들 + 공개 값). drop 에서 키 파기·공급자 닫기. `Debug` 에 비밀 값 없음(공개 키도 내지 않는다).
pub struct X25519KeyPair {
    // 필드 순서 = drop 순서: 키를 먼저 파기하고 공급자를 닫는다.
    key: Key,
    alg: Alg,
    public: [u8; X25519_LEN],
}

impl std::fmt::Debug for X25519KeyPair {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("X25519KeyPair(…)")
    }
}

impl X25519KeyPair {
    /// CNG 로 새 키 쌍을 만든다(제품의 유일한 키 생성 경로 — 사양 §3.1 "외부 스칼라를 가져오지 않는다").
    pub fn generate() -> Result<X25519KeyPair, CryptoError> {
        let alg = open_x25519()?;
        let mut k = BCRYPT_KEY_HANDLE::default();
        // SAFETY: alg 유효(곡선 지정 공급자), k 쓰기 자리. 길이 = 실측 상수.
        let st = unsafe { BCryptGenerateKeyPair(alg.0, &mut k, X25519_GENERATE_BITS, 0) };
        check("BCryptGenerateKeyPair", st)?;
        let key = Key(k);
        // SAFETY: key 유효, 아직 확정 전.
        check("BCryptFinalizeKeyPair", unsafe { BCryptFinalizeKeyPair(key.0, 0) })?;
        let public = read_public(&key)?;
        Ok(X25519KeyPair { key, alg, public })
    }

    /// CNG 가 내보낸 개인 블롭 104바이트(magic `ECKV`·cbKey 32·X·Y(0)·d)를 다시 가져온다(T4 — DPAPI 를 푼 뒤).
    /// 블롭의 X 와 d 가 맞는지(`X25519(d, 9) == X`) 확인하고, 맞지 않으면 [`CryptoError::BadBlob`] — 공개 값을 잘못 알리는
    /// 키를 쓰지 않는다. 블롭 바이트는 호출자가 지운다(보통 [`SecretBytes`]).
    pub fn from_private_blob(blob: &[u8]) -> Result<X25519KeyPair, CryptoError> {
        if blob.len() != ECC_PRIVATE_BLOB_LEN {
            return Err(CryptoError::BadBlob);
        }
        if blob[..8] != blob_header(BCRYPT_ECDH_PRIVATE_GENERIC_MAGIC) || blob[40..72].iter().any(|b| *b != 0) {
            return Err(CryptoError::BadBlob);
        }
        let alg = open_x25519()?;
        let key = import(&alg, BCRYPT_ECCPRIVATE_BLOB, blob, 0).map_err(|_| CryptoError::BadBlob)?;
        let derived = public_of(&alg, &key)?;
        let mut x = [0u8; X25519_LEN];
        x.copy_from_slice(&blob[8..40]);
        if derived != x {
            return Err(CryptoError::BadBlob);
        }
        Ok(X25519KeyPair { key, alg, public: derived })
    }

    /// **공개 시험 벡터 재생 전용** — 외부 스칼라를 클램핑해 가져온다(DOC-ORACLE §2.1 ③: CNG 는 클램핑한 스칼라만 받는다.
    /// X25519 는 스칼라를 어차피 클램핑하므로 결과는 같다). 제품 코드는 부르지 않는다(사양 §3.1 — 제품 키는 [`Self::generate`]
    /// 만). 공개 값은 블롭 X 칸을 믿지 않고 `X25519(d, 9)` 로 계산한다.
    #[doc(hidden)]
    #[cfg(feature = "test-vectors")]
    pub fn test_vector_from_scalar(scalar: &[u8; X25519_LEN]) -> Result<X25519KeyPair, CryptoError> {
        let mut blob = SecretBytes::new(vec![0u8; ECC_PRIVATE_BLOB_LEN]);
        blob.0[..8].copy_from_slice(&blob_header(BCRYPT_ECDH_PRIVATE_GENERIC_MAGIC));
        blob.0[72..104].copy_from_slice(scalar);
        blob.0[72] &= 248;
        blob.0[103] &= 127;
        blob.0[103] |= 64;
        let alg = open_x25519()?;
        let key = import(&alg, BCRYPT_ECCPRIVATE_BLOB, blob.expose(), 0)
            .map_err(|st| CryptoError::Cng { api: "BCryptImportKeyPair(ECCPRIVATE)", status: st_u32(st) })?;
        let public = public_of(&alg, &key)?;
        Ok(X25519KeyPair { key, alg, public })
    }

    /// 공개 값(RFC 7748 표기 32바이트).
    pub fn public_key(&self) -> &[u8; X25519_LEN] {
        &self.public
    }

    /// CNG 개인 블롭 104바이트 내보내기(T4 가 DPAPI 로 감싼다). 결과는 비밀 — drop 에서 지운다.
    pub fn export_private_blob(&self) -> Result<SecretBytes, CryptoError> {
        let b = export(&self.key, BCRYPT_ECCPRIVATE_BLOB)?;
        if b.len() != ECC_PRIVATE_BLOB_LEN {
            return Err(CryptoError::BadBlob);
        }
        Ok(b)
    }

    /// `X25519(self.d, peer_u)` — RFC 7748 표기 32바이트(원시 비밀을 뒤집은 값). 전부 0 검사는 하지 않는다(호출자 몫 —
    /// Noise 계층·`K_loc`; 래퍼는 CNG 결과를 그대로 낸다). 상대 키 가져오기 거부 = [`CryptoError::PeerKeyRejected`].
    ///
    /// 상대 u 처리 — RFC 7748 §5 + **이 PC 실측(R5-T3, `peers_crypto_cng.rs` `measure_*` 시험)**:
    /// - 최상위 비트는 가져오기 전에 지운다(RFC "MUST mask"). CNG 는 최상위 비트가 1 인 u 를 검증 여부와 관계없이 거부한다.
    /// - CNG 기본 가져오기(플래그 0 — 이 함수)는 낮은 차수 5값(0·1·order 8 두 값·p−1), 비정규 u(p … 2^255−1 19값),
    ///   차단 목록 12값 전부, 그리고 RFC 7748 §5.2 두 벡터의 u 를 `0xC000000D` 로 거부한다. §5.2 의 u 는 벡터 1 = **곡선 위지만
    ///   소수 차수 부분군 밖**, 벡터 2 = 꼬임 곡선 점이다(이 회차 파이썬 계산 — 오일러 판정 + `ℓ·P` 사다리). 받아들인 값
    ///   (§6.1 Alice·Bob 공개 키, 생성 키 1,000쌍)은 모두 소수 차수 부분군 점이다. 관측은 "부분군 점만 받는다" 와 맞지만 CNG
    ///   문서가 검증 내용을 적지 않으므로 이유는 [미문서]. RFC 7748 §7 이 허용하는 쪽("implementations could reject points on
    ///   the twist and could reject non-minimal field elements … will interoperate")이고, 정직한 상대 키(`X25519(d, 9)`, d 는
    ///   8 의 배수)는 늘 부분군 점이라 영향이 없다(`honest_keys_always_pass_default_validation` 시험).
    /// - 그래서 RFC 7748 §5.2 의 바이트 재현은 검증을 끈 시험 전용 경로([`Self::test_vector_dh_unvalidated`])로 한다.
    /// - 전부 0 결과는 이 PC 의 CNG 에서 관측되지 않았다(검증을 꺼도 낮은 차수는 `BCryptSecretAgreement` 가 0xC0000001 로 실패).
    pub fn dh(&self, peer_u: &[u8; X25519_LEN]) -> Result<Secret32, CryptoError> {
        let peer = import_peer_public(&self.alg, peer_u, true)?;
        agree(&self.key, &peer)
    }

    /// **공개 시험 벡터 재생 전용** — [`Self::dh`] 와 같지만 상대 키를 `BCRYPT_NO_KEY_VALIDATION` 으로 가져온다(곡선 밖 u 도
    /// 받는다). RFC 7748 §5.2 두 벡터를 바이트 단위로 재현해 마스킹·뒤집기·CNG 계산을 확인하는 데만 쓴다. 제품 코드는 부르지 않는다.
    #[doc(hidden)]
    #[cfg(feature = "test-vectors")]
    pub fn test_vector_dh_unvalidated(&self, peer_u: &[u8; X25519_LEN]) -> Result<Secret32, CryptoError> {
        let peer = import_peer_public(&self.alg, peer_u, false)?;
        agree(&self.key, &peer)
    }
}

fn read_public(key: &Key) -> Result<[u8; X25519_LEN], CryptoError> {
    let b = export(key, BCRYPT_ECCPUBLIC_BLOB)?;
    let b = b.expose();
    if b.len() != ECC_PUBLIC_BLOB_LEN || b[..8] != blob_header(BCRYPT_ECDH_PUBLIC_GENERIC_MAGIC) {
        return Err(CryptoError::BadBlob);
    }
    let mut x = [0u8; X25519_LEN];
    x.copy_from_slice(&b[8..40]);
    Ok(x)
}

/// `X25519(d, 9)` — 키의 공개 값을 블롭 칸이 아니라 계산으로 얻는다.
fn public_of(alg: &Alg, key: &Key) -> Result<[u8; X25519_LEN], CryptoError> {
    let mut nine = [0u8; X25519_LEN];
    nine[0] = 9;
    let base = import_peer_public(alg, &nine, true).map_err(|e| match e {
        CryptoError::PeerKeyRejected { status } => CryptoError::Cng { api: "BCryptImportKeyPair(base u=9)", status },
        other => other,
    })?;
    let p = agree(key, &base)?;
    Ok(*p.expose())
}

/// CNG 동작 실측 — 이 PC 에서 상대 u 를 마스킹 없이 그대로 넣었을 때 무엇이 일어나는지 기록한다(R5-T3 실측, SECURITY-REVIEW-1b
/// N-03 "CNG 가 최상위 비트를 버리는지는 아직 모른다"). 시험만 부른다. 반환: 가져오기 상태(NTSTATUS) 또는 합의 결과(RFC 표기).
#[doc(hidden)]
#[cfg(feature = "test-vectors")]
pub fn measure_raw_peer_import(
    pair: &X25519KeyPair,
    u: &[u8; X25519_LEN],
    no_key_validation: bool,
) -> Result<Result<[u8; X25519_LEN], CryptoError>, u32> {
    let mut blob = [0u8; ECC_PUBLIC_BLOB_LEN];
    blob[..8].copy_from_slice(&blob_header(BCRYPT_ECDH_PUBLIC_GENERIC_MAGIC));
    blob[8..40].copy_from_slice(u);
    let flags = if no_key_validation { BCRYPT_NO_KEY_VALIDATION } else { 0 };
    let peer = import(&pair.alg, BCRYPT_ECCPUBLIC_BLOB, &blob, flags).map_err(st_u32)?;
    Ok(agree(&pair.key, &peer).map(|s| *s.expose()))
}

/// `BCryptGenerateKeyPair` 길이 인자 실측 — 주어진 길이로 생성·확정이 되는지(NTSTATUS). 시험만 부른다.
#[doc(hidden)]
#[cfg(feature = "test-vectors")]
pub fn measure_generate_bits(bits: u32) -> u32 {
    let alg = match open_x25519() {
        Ok(a) => a,
        Err(CryptoError::Cng { status, .. }) => return status,
        Err(_) => return u32::MAX,
    };
    let mut k = BCRYPT_KEY_HANDLE::default();
    // SAFETY: alg 유효, k 쓰기 자리.
    let st = unsafe { BCryptGenerateKeyPair(alg.0, &mut k, bits, 0) };
    if st.0 < 0 {
        return st_u32(st);
    }
    let key = Key(k);
    // SAFETY: key 유효.
    st_u32(unsafe { BCryptFinalizeKeyPair(key.0, 0) })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn h32(s: &str) -> [u8; 32] {
        let mut out = [0u8; 32];
        for (i, o) in out.iter_mut().enumerate() {
            *o = u8::from_str_radix(&s[2 * i..2 * i + 2], 16).unwrap();
        }
        out
    }

    #[test]
    fn raw_secret_comes_out_reversed_and_agree_reverses_it() {
        // 음성 대조(검토서 T10-4, 사양 §19): CNG 원시 비밀을 직접 관측 — RFC 7748 §6.1 K 의 **역순**이고 K 와 다르다. 그러니
        // agree() 의 뒤집기를 빼먹으면 §6.1 시험이 실패한다.
        let k_rfc = h32("4a5d9d5ba4ce2de1728e3bf480350f25e07e21c947d19e3376f09b3c1e161742");
        let alice = X25519KeyPair::test_vector_from_scalar(&h32(
            "77076d0a7318a57d3c16c17251b26645df4c2f87ebc0992ab177fba51db92c2a",
        ))
        .unwrap();
        let bob_pub = h32("de9edb7d7b7dc1b4d35b61c2ece435373f8343c85b78674dadfc7e146f882b4f");
        let peer = import_peer_public(&alice.alg, &bob_pub, true).unwrap();
        let raw = agree_raw_cng_order(&alice.key, &peer).unwrap();
        let mut rev = k_rfc;
        rev.reverse();
        assert_eq!(raw.expose(), &rev, "원시 비밀 = RFC K 의 역순");
        assert_ne!(raw.expose(), &k_rfc, "원시 비밀을 그대로 쓰면 RFC 값이 아니다");
        assert_eq!(agree(&alice.key, &peer).unwrap().expose(), &k_rfc);
    }
}
