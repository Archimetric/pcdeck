//! 페어링·연결 암호 기반 (R5-T3, PAIRING-SPEC v0.2.2 §2·§3·§6.8·§7.1).
//!
//! | 파일 | 내용 |
//! |---|---|
//! | [`cng`] | Windows CNG 래퍼 — X25519·AES-256-GCM·SHA-256·HMAC-SHA-256·시스템 난수. 곡선 연산·블록 암호·해시·난수는 여기서만 부른다 |
//! | [`noise`] | Noise rev 34 §5 상태 기계(CipherState·SymmetricState·HandshakeState), `Noise_XX_25519_AESGCM_SHA256`·`Noise_IK_25519_AESGCM_SHA256` 두 패턴만 |
//! | [`kloc`] | 연결된 기기 다시 찾기 태그 키 `K_loc` (사양 §3.2 — HMAC 두 번 + 정렬한 두 공개 키) |
//!
//! 직접 만드는 것은 상태 기계·HKDF(HMAC 호출)·`K_loc`(HMAC 두 번)뿐이다. 곡선 연산·블록 암호·해시·난수는 만들지 않는다
//! (사양 §2.2 끝 "직접 만드는 것 / 만들지 않는 것").
//!
//! **evidence=7** (R5-T3 에서 새로 원문을 받아 대조한 외부 의미 — 2026-11-17. CNG 함수 의미는 DOC-ORACLE §1·§2.1(evidence=50)
//! 그대로 쓰고 다시 세지 않는다):
//! 1. RFC 7748(rfc-editor.org txt) — §5 "MUST mask the most significant bit"·"MUST accept non-canonical values … 2^255 - 19
//!    through 2^255 - 1", §5.2 두 벡터, §6.1 Alice·Bob·"checking whether the result is zero … ORing all the bytes", §7 "could
//!    reject points on the twist and could reject non-minimal field elements"
//! 2. cr.yp.to/ecdh.html "How do I validate Curve25519 public keys?" — 차단 목록 12값(10진 원문)
//! 3. libsodium `crypto_scalarmult/curve25519/ref10/x25519_ref10.c` `has_small_order` — **코드**(문서 아님), 7값 바이트 대조용
//! 4. Noise rev 34(noiseprotocol.org/noise.html) — §4.3·§5.1~§5.3 처리 규칙(이 회차 재대조 — [`noise`] 머리말)
//! 5. noise_wiki `Test-vectors` — 벡터 형식·"alternating between the initiator and responder, starting with the initiator"
//! 6. cacophony 저장소 `LICENSE`(Unlicense) — 벡터 반입 허락
//! 7. snow 저장소 `LICENSE-MIT`·`Cargo.toml` `license = "Apache-2.0 OR MIT"` — 벡터 반입 허락(MIT 고지 보존)
//!
//! 비밀 값 규칙(사양 §12.4, DOC-ORACLE C-5): CNG `Destroy*` 가 메모리를 지운다고 가정하지 않는다. 이 모듈이 직접 들고 있는
//! 비밀 바이트(원시 DH 비밀 — 뒤집기 전후 둘 다, HKDF 출력, 내보낸 개인 블롭, `K_loc`)는 [`Secret32`]·[`SecretBytes`] 에 담고
//! drop 에서 [`wipe`] 로 지운다. 두 형식의 `Debug` 는 값을 내지 않는다.

pub mod cng;
pub mod kloc;
pub mod noise;

use std::fmt;

/// R4 의 버퍼 지우기(휘발성 쓰기 + 순서 울타리)를 그대로 쓴다 — 같은 함수를 두 벌 두지 않는다.
pub use crate::claude::receiver::sec::{constant_time_eq, wipe};

/// 암호 래퍼 오류. 값(키·비밀·평문)을 담지 않는다 — NTSTATUS 숫자와 호출 이름만.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CryptoError {
    /// CNG 호출 실패(호출 이름, NTSTATUS 를 u32 로).
    Cng { api: &'static str, status: u32 },
    /// AES-GCM 태그 불일치(`STATUS_AUTH_TAG_MISMATCH` 0xC000A002) — 변조·키 틀림·논스 틀림.
    AuthFailed,
    /// 상대 공개 키를 CNG 가 가져오기에서 거부했다(낮은 차수 u=0 등 — DOC-ORACLE §2.1 ④). Noise 에서는 DH 오류 = 핸드셰이크 실패.
    PeerKeyRejected { status: u32 },
    /// 길이가 정해진 입력의 길이가 틀렸다.
    BadLength,
    /// ECC 개인 블롭 형식이 틀렸다(magic·cbKey·길이·Y 칸) 또는 블롭의 공개 값 X 가 개인 값 d 와 맞지 않는다.
    BadBlob,
}

impl fmt::Display for CryptoError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            CryptoError::Cng { api, status } => write!(f, "CNG call failed: {api} → 0x{status:08X}"),
            CryptoError::AuthFailed => write!(f, "authentication tag mismatch"),
            CryptoError::PeerKeyRejected { status } => write!(f, "peer public key import refused 0x{status:08X}"),
            CryptoError::BadLength => write!(f, "wrong input length"),
            CryptoError::BadBlob => write!(f, "wrong key blob format"),
        }
    }
}

impl std::error::Error for CryptoError {}

/// 32바이트 비밀(원시 DH 비밀·HKDF 출력·`K_loc`·체이닝 키). drop 에서 지운다. `Debug` 에 값이 없다.
pub struct Secret32([u8; 32]);

impl Secret32 {
    pub fn new(bytes: [u8; 32]) -> Secret32 {
        Secret32(bytes)
    }

    /// 값 읽기. 복사본을 만들면 그 복사본을 지우는 책임은 호출자에게 있다.
    pub fn expose(&self) -> &[u8; 32] {
        &self.0
    }

    /// 32바이트 전부 0 인가 — 상수 시간(OR 누적 후 한 번 비교, RFC 7748 §6.1·사양 §3.3 2번).
    pub fn is_all_zero(&self) -> bool {
        is_all_zero_ct(&self.0)
    }
}

impl Clone for Secret32 {
    fn clone(&self) -> Secret32 {
        Secret32(self.0)
    }
}

impl Drop for Secret32 {
    fn drop(&mut self) {
        wipe(&mut self.0);
    }
}

impl fmt::Debug for Secret32 {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("Secret32(…)")
    }
}

/// 길이가 정해지지 않은 비밀 바이트(내보낸 개인 블롭·HMAC 입력 이어 붙임). drop 에서 지운다. `Debug` 에 값이 없다.
pub struct SecretBytes(Vec<u8>);

impl SecretBytes {
    pub fn new(bytes: Vec<u8>) -> SecretBytes {
        SecretBytes(bytes)
    }

    pub fn with_capacity(n: usize) -> SecretBytes {
        SecretBytes(Vec::with_capacity(n))
    }

    /// 덧붙이기. 용량을 넘으면 Vec 이 새 버퍼로 옮기며 옛 버퍼를 지우지 못하므로, 호출자는 `with_capacity` 로 충분히 잡는다.
    /// 그래도 넘칠 때를 대비해 여기서 직접 새 버퍼로 옮기고 옛 버퍼를 지운다.
    pub fn extend_from_slice(&mut self, more: &[u8]) {
        let need = self.0.len() + more.len();
        if need > self.0.capacity() {
            let mut bigger = Vec::with_capacity(need.max(self.0.capacity() * 2));
            bigger.extend_from_slice(&self.0);
            wipe(&mut self.0);
            self.0 = bigger;
        }
        self.0.extend_from_slice(more);
    }

    pub fn expose(&self) -> &[u8] {
        &self.0
    }

    pub fn len(&self) -> usize {
        self.0.len()
    }

    pub fn is_empty(&self) -> bool {
        self.0.is_empty()
    }
}

impl Drop for SecretBytes {
    fn drop(&mut self) {
        wipe(&mut self.0);
    }
}

impl fmt::Debug for SecretBytes {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "SecretBytes({} bytes, …)", self.0.len())
    }
}

/// 소유한 `String` 의 **할당 전체**(길이가 아니라 용량)를 0 으로 덮고 비운다(R5-T8b, T8 발견 1 — 코드가 든 요청·응답 문자열).
/// 0 바이트는 올바른 UTF-8 이라 덮는 동안에도 문자열 불변식이 깨지지 않는다. 이미 할당자에 돌려준 옛 버퍼(재할당 전 사본)는
/// 지울 수 없다 — 사양 §6.6 I-P1 "해제된 힙 잔여는 보장 밖".
pub fn wipe_string(s: &mut String) {
    // SAFETY: 아래에서 0(올바른 UTF-8)만 쓴다.
    let bytes = unsafe { s.as_mut_vec() };
    let cap = bytes.capacity();
    let p = bytes.as_mut_ptr();
    for i in 0..cap {
        // SAFETY: `Vec::as_mut_ptr` 의 포인터는 용량 전체에 유효하다(길이 밖은 초기화되지 않았을 수 있지만 쓰기는 허용된다).
        unsafe { std::ptr::write_volatile(p.add(i), 0) };
    }
    std::sync::atomic::compiler_fence(std::sync::atomic::Ordering::SeqCst);
    s.clear();
}

/// 소유한 UTF-16 버퍼의 할당 전체를 0 으로 덮고 비운다([`wipe_string`] 과 같은 규칙 — 웹뷰로 넘기는 넓은 문자열).
pub fn wipe_wide(v: &mut Vec<u16>) {
    let cap = v.capacity();
    let p = v.as_mut_ptr();
    for i in 0..cap {
        // SAFETY: p..p+cap 은 이 Vec 이 소유한 할당이다.
        unsafe { std::ptr::write_volatile(p.add(i), 0) };
    }
    std::sync::atomic::compiler_fence(std::sync::atomic::Ordering::SeqCst);
    v.clear();
}

/// 전부 0 인가 — 상수 시간(모든 바이트 OR 누적 후 한 번 비교. `black_box` 로 조기 종료 분기 방지).
pub fn is_all_zero_ct(bytes: &[u8]) -> bool {
    let mut acc = 0u8;
    for b in bytes {
        acc |= *b;
    }
    std::hint::black_box(acc) == 0
}
