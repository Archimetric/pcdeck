//! 연결된 기기 다시 찾기 태그 키 `K_loc(A,B)` (PAIRING-SPEC §3.2 "K_loc 바이트 정의" — S-03, §5.2).
//!
//! ```text
//! Z     = DH(s_A, S_B)        32바이트, RFC 7748 표기(= CNG 원시 비밀을 뒤집은 값)
//!         Z 가 전부 0 이면 계산하지 않는다(S-08 — K_loc 없음 = 다시 찾기 안 함)
//! lo,hi = 두 정적 공개 키(RFC 7748 표기)를 부호 없는 바이트 사전순으로 정렬
//! prk   = HMAC-SHA-256(key = "pcdeck/1/locate/extract", msg = Z ‖ lo ‖ hi)
//! K_loc = HMAC-SHA-256(key = prk, msg = "pcdeck/1/locate/key" ‖ 0x01)
//! ```
//! 라벨은 ASCII 그대로(끝 문자·길이 접두 없음). 정렬은 공개 값 비교라 상수 시간일 필요가 없다(SECURITY-REVIEW-1b S-03 행).
//! 상대 공개 키는 `devices` 에 저장된 값(저장 때 정규 표현 검사 — C-3, T4)이어야 한다. 여기서도 정규 표현이 아니면 거부한다
//! (정렬·`Z` 가 같은 키의 두 표기로 갈리지 않게).
//! Noise §14 "The key pair should not be used outside of Noise" 와 어긋나는 사용이며 security-head 가 이 바이트 정의를 조건으로
//! 수용했다(검토서 Q-5, 사양 §3.2 `s` 행).

use super::cng::{self, X25519_LEN, X25519KeyPair};
use super::noise::is_canonical_public;
use super::{CryptoError, Secret32, is_all_zero_ct};

/// `prk` 의 HMAC 키(라벨).
pub const LABEL_EXTRACT: &[u8] = b"pcdeck/1/locate/extract";
/// `K_loc` 의 HMAC 메시지 앞 라벨(뒤에 0x01).
pub const LABEL_KEY: &[u8] = b"pcdeck/1/locate/key";

/// `K_loc` 계산이 안 되는 이유.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum KlocError {
    /// `Z` 가 전부 0(S-08) — 다시 찾기를 하지 않는다.
    ZeroSecret,
    /// 상대 공개 키가 정규 표현이 아니다(C-3).
    NonCanonicalKey,
    /// 상대 공개 키가 자기 키와 같다.
    SelfKey,
    /// CNG 오류(상대 키 가져오기 거부 포함).
    Crypto(CryptoError),
}

impl From<CryptoError> for KlocError {
    fn from(e: CryptoError) -> KlocError {
        KlocError::Crypto(e)
    }
}

/// 이 기기의 정적 키와 상대의 정적 공개 키로 `K_loc` 을 계산한다(양쪽이 같은 값을 얻는다).
pub fn k_loc(own: &X25519KeyPair, peer_public: &[u8; X25519_LEN]) -> Result<Secret32, KlocError> {
    if !is_canonical_public(peer_public) {
        return Err(KlocError::NonCanonicalKey);
    }
    if peer_public == own.public_key() {
        return Err(KlocError::SelfKey);
    }
    let z = own.dh(peer_public)?;
    k_loc_from_z(&z, own.public_key(), peer_public)
}

/// `Z` 와 두 공개 키로 `K_loc` 을 계산한다(정렬은 여기서 한다 — 인자 순서는 상관없다). 시험이 사양 §3.2 벡터를 `Z` 부터 대조할 때도 쓴다.
pub fn k_loc_from_z(z: &Secret32, a: &[u8; X25519_LEN], b: &[u8; X25519_LEN]) -> Result<Secret32, KlocError> {
    if is_all_zero_ct(z.expose()) {
        return Err(KlocError::ZeroSecret);
    }
    let (lo, hi) = if a <= b { (a, b) } else { (b, a) };
    let prk = cng::hmac_sha256(LABEL_EXTRACT, &[z.expose(), lo, hi])?;
    Ok(cng::hmac_sha256(prk.expose(), &[LABEL_KEY, &[0x01]])?)
}
