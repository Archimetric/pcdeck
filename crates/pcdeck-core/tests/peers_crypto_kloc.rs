//! R5-T3 `K_loc` 바이트 대조 (PAIRING-SPEC §3.2 "K_loc 바이트 정의"·시험 벡터, S-03, MASTERPLAN-R5 T10 점검 6).
//!
//! 벡터 입력 = RFC 7748 §6.1 Alice·Bob 키(원문 값). 기대 `prk`·`K_loc`·음성 대조 값 = 사양서 §3.2 표(참조 구현 계산,
//! SECURITY-REVIEW-1b S-03 행이 독립 재현 일치). 이 시험은 그 값을 **CNG 경로**(클램핑 가져오기 → 합의 → 원시 비밀 뒤집기)로
//! 양쪽 방향 재현한다. 파일·폴더를 만들지 않는다.

use pcdeck_core::peers::crypto::cng::{self, X25519KeyPair};
use pcdeck_core::peers::crypto::kloc::{self, KlocError, LABEL_EXTRACT, LABEL_KEY};
use pcdeck_core::peers::crypto::{CryptoError, Secret32};

fn unhex(s: &str) -> Vec<u8> {
    (0..s.len()).step_by(2).map(|i| u8::from_str_radix(&s[i..i + 2], 16).unwrap()).collect()
}

fn h32(s: &str) -> [u8; 32] {
    unhex(s).try_into().unwrap()
}

fn hex(b: &[u8]) -> String {
    b.iter().map(|x| format!("{x:02x}")).collect()
}

const ALICE_SK: &str = "77076d0a7318a57d3c16c17251b26645df4c2f87ebc0992ab177fba51db92c2a";
const BOB_SK: &str = "5dab087e624a8a4b79e17f8b83800ee66f3bb1292618b6fd1c2f8b27ff88e0eb";
const S_A: &str = "8520f0098930a754748b7ddcb43ef75a0dbf3a0d26381af4eba4a98eaa9b4e6a";
const S_B: &str = "de9edb7d7b7dc1b4d35b61c2ece435373f8343c85b78674dadfc7e146f882b4f";
const Z: &str = "4a5d9d5ba4ce2de1728e3bf480350f25e07e21c947d19e3376f09b3c1e161742";
const PRK: &str = "acd0b702893a6ea01497043cd7ff19b615c05a254c2f7459fec33c2ff301a861";
const K_LOC: &str = "a9ecdec4ad88b2189051d6a8d012a2e7818b3a26c99b36fb98479b28b5a91ac9";
const K_LOC_UNSORTED: &str = "28ea7030e4c60bfbcf75e1978fc5b5a36b1c7142d795be2abc5a6b5764b0e870";

#[test]
fn labels_are_spec_bytes() {
    assert_eq!(LABEL_EXTRACT, b"pcdeck/1/locate/extract");
    assert_eq!(LABEL_KEY, b"pcdeck/1/locate/key");
}

#[test]
fn spec_vector_from_z_and_prk() {
    // 사양 §3.2 식을 손으로 한 번 더 — prk 중간값까지 대조.
    let prk = cng::hmac_sha256(LABEL_EXTRACT, &[&unhex(Z), &unhex(S_A), &unhex(S_B)]).unwrap();
    assert_eq!(hex(prk.expose()), PRK);
    let k = cng::hmac_sha256(prk.expose(), &[LABEL_KEY, &[0x01]]).unwrap();
    assert_eq!(hex(k.expose()), K_LOC);
    // 함수(정렬 포함)는 인자 순서와 관계없이 같은 값.
    let z = Secret32::new(h32(Z));
    assert_eq!(hex(kloc::k_loc_from_z(&z, &h32(S_A), &h32(S_B)).unwrap().expose()), K_LOC);
    assert_eq!(hex(kloc::k_loc_from_z(&z, &h32(S_B), &h32(S_A)).unwrap().expose()), K_LOC);
}

#[test]
fn unsorted_negative_control() {
    // 음성 대조: 정렬하지 않고 hi ‖ lo 로 넣으면 사양의 음성 값이 나오고, 그 값은 K_loc 과 다르다.
    let prk = cng::hmac_sha256(LABEL_EXTRACT, &[&unhex(Z), &unhex(S_B), &unhex(S_A)]).unwrap();
    let wrong = cng::hmac_sha256(prk.expose(), &[LABEL_KEY, &[0x01]]).unwrap();
    assert_eq!(hex(wrong.expose()), K_LOC_UNSORTED);
    assert_ne!(K_LOC_UNSORTED, K_LOC);
    assert!(S_A < S_B, "벡터에서 lo = S_A");
}

#[test]
fn cng_path_both_directions() {
    let alice = X25519KeyPair::test_vector_from_scalar(&h32(ALICE_SK)).unwrap();
    let bob = X25519KeyPair::test_vector_from_scalar(&h32(BOB_SK)).unwrap();
    assert_eq!(hex(alice.public_key()), S_A);
    assert_eq!(hex(bob.public_key()), S_B);
    let ka = kloc::k_loc(&alice, bob.public_key()).unwrap();
    let kb = kloc::k_loc(&bob, alice.public_key()).unwrap();
    assert_eq!(hex(ka.expose()), K_LOC, "Alice 쪽");
    assert_eq!(hex(kb.expose()), K_LOC, "Bob 쪽");
}

#[test]
fn generated_keys_agree_both_ways() {
    let a = X25519KeyPair::generate().unwrap();
    let b = X25519KeyPair::generate().unwrap();
    assert_eq!(kloc::k_loc(&a, b.public_key()).unwrap().expose(), kloc::k_loc(&b, a.public_key()).unwrap().expose());
    let c = X25519KeyPair::generate().unwrap();
    assert_ne!(kloc::k_loc(&a, b.public_key()).unwrap().expose(), kloc::k_loc(&a, c.public_key()).unwrap().expose());
}

#[test]
fn refusals() {
    let a = X25519KeyPair::generate().unwrap();
    // Z 전부 0 → 계산하지 않음(S-08).
    let zero = Secret32::new([0u8; 32]);
    assert_eq!(kloc::k_loc_from_z(&zero, &h32(S_A), &h32(S_B)).unwrap_err(), KlocError::ZeroSecret);
    // 비정규 표현(C-3).
    let mut msb = h32(S_B);
    msb[31] |= 0x80;
    assert_eq!(kloc::k_loc(&a, &msb).unwrap_err(), KlocError::NonCanonicalKey);
    // 자기 키.
    assert_eq!(kloc::k_loc(&a, a.public_key()).unwrap_err(), KlocError::SelfKey);
    // 낮은 차수(u=1) → CNG 가져오기 거부.
    let mut one = [0u8; 32];
    one[0] = 1;
    assert!(matches!(kloc::k_loc(&a, &one).unwrap_err(), KlocError::Crypto(CryptoError::PeerKeyRejected { .. })));
}
