//! R5-T3 CNG 래퍼 바이트 단위 시험 (PAIRING-SPEC §2.2, DOC-ORACLE §2.1, MASTERPLAN-R5 §0 "시험 벡터 우선").
//!
//! 벡터 출처(값은 원문에서 그대로 옮김):
//! - X25519: RFC 7748 §5.2 두 벡터, §6.1 Alice·Bob (rfc-editor.org/rfc/rfc7748.txt, 2026-11-17 받음)
//! - AES-256-GCM: NIST CAVP `gcmtestvectors.zip` — `gcmEncryptExtIV256.rsp` [Keylen=256][IVlen=96][PTlen=128][AADlen=128]
//!   [Taglen=128] Count 0, `gcmDecrypt256.rsp` 같은 묶음 Count 2(FAIL) — R5-T0 탐침(`tests/r5/probe_cng`)이 대조한 값
//! - HMAC-SHA-256: RFC 4231 §4.3 Test Case 2, §4.7 Test Case 6 — 같은 탐침 값
//! - SHA-256: "abc"·빈 입력 — R3 `storage/fsops/hash.rs` 시험과 같은 값(FIPS 180 예시)
//! - 낮은 차수·비정규 u: D. J. Bernstein, cr.yp.to/ecdh.html "How do I validate Curve25519 public keys?" 의 12값(원문은
//!   10진수 — 아래 표는 그 값을 리틀 엔디언 32바이트로 옮긴 것). 그중 7값은 libsodium
//!   `crypto_scalarmult/curve25519/ref10/x25519_ref10.c` `has_small_order` 의 `blocklist` 바이트와 글자 그대로 대조했다.
//!
//! 시험은 파일·폴더를 만들지 않는다(메모리만).

use pcdeck_core::peers::crypto::cng::{
    self, AesGcmKey, ECC_PRIVATE_BLOB_LEN, X25519_GENERATE_BITS, X25519KeyPair, measure_generate_bits,
    measure_raw_peer_import,
};
use pcdeck_core::peers::crypto::{CryptoError, SecretBytes};

fn unhex(s: &str) -> Vec<u8> {
    let s: String = s.chars().filter(|c| !c.is_whitespace()).collect();
    assert!(s.len() % 2 == 0);
    (0..s.len()).step_by(2).map(|i| u8::from_str_radix(&s[i..i + 2], 16).unwrap()).collect()
}

fn h32(s: &str) -> [u8; 32] {
    unhex(s).try_into().unwrap()
}

fn hex(b: &[u8]) -> String {
    b.iter().map(|x| format!("{x:02x}")).collect()
}

fn rev32(b: &[u8; 32]) -> [u8; 32] {
    let mut r = *b;
    r.reverse();
    r
}

// ---------- 실측 상수 ----------

#[test]
fn measure_generate_bits_constant() {
    // DOC-ORACLE O-#27 ⑨ — 탐침 출력에 기록이 없던 값. 상수(255)로 생성·확정이 성공해야 한다.
    let st = measure_generate_bits(X25519_GENERATE_BITS);
    assert_eq!(st, 0, "BCryptGenerateKeyPair({X25519_GENERATE_BITS}) → 0x{st:08X}");
    // 기록용(판정 아님): 다른 길이 인자에 대한 CNG 반응.
    for bits in [0u32, 256, 512] {
        println!("measure: BCryptGenerateKeyPair(dwLength={bits}) → 0x{:08X}", measure_generate_bits(bits));
    }
}

// ---------- X25519 — RFC 7748 ----------

const S52_1_SCALAR: &str = "a546e36bf0527c9d3b16154b82465edd62144c0ac1fc5a18506a2244ba449ac4";
const S52_1_U: &str = "e6db6867583030db3594c1a424b15f7c726624ec26b3353b10a903a6d0ab1c4c";
const S52_1_OUT: &str = "c3da55379de9c6908e94ea4df28d084f32eccf03491c71f754b4075577a28552";
const S52_2_SCALAR: &str = "4b66e9d4d1b4673c5ad22691957d6af5c11b6421e0ea01d42ca4169e7918ba0d";
const S52_2_U: &str = "e5210f12786811d3f4b7959d0538ae2c31dbe7106fc03c3efc4cd549c715a493";
const S52_2_OUT: &str = "95cbde9476e8907d7aade45cb4b873f88b595a68799fa152e6f8f7647aac7957";

const ALICE_SK: &str = "77076d0a7318a57d3c16c17251b26645df4c2f87ebc0992ab177fba51db92c2a";
const ALICE_PK: &str = "8520f0098930a754748b7ddcb43ef75a0dbf3a0d26381af4eba4a98eaa9b4e6a";
const BOB_SK: &str = "5dab087e624a8a4b79e17f8b83800ee66f3bb1292618b6fd1c2f8b27ff88e0eb";
const BOB_PK: &str = "de9edb7d7b7dc1b4d35b61c2ece435373f8343c85b78674dadfc7e146f882b4f";
const SHARED_K: &str = "4a5d9d5ba4ce2de1728e3bf480350f25e07e21c947d19e3376f09b3c1e161742";

#[test]
fn rfc7748_5_2_vector1() {
    let k = X25519KeyPair::test_vector_from_scalar(&h32(S52_1_SCALAR)).unwrap();
    let out = k.test_vector_dh_unvalidated(&h32(S52_1_U)).unwrap();
    assert_eq!(hex(out.expose()), S52_1_OUT);
    // 실측 고정: 제품 경로(CNG 기본 검증)는 이 u(곡선 밖)를 가져오기에서 거부한다 — RFC 7748 §7 허용 동작.
    assert_eq!(k.dh(&h32(S52_1_U)).unwrap_err(), CryptoError::PeerKeyRejected { status: 0xC000_000D });
}

#[test]
fn rfc7748_5_2_vector2_top_bit_set_passes_wrapper() {
    // C-3: 래퍼는 정규 표현 검사를 하지 않는다 — u 끝 바이트 0x93(최상위 비트 1)이어도 RFC 값 그대로(래퍼가 RFC 7748 §5
    // 대로 최상위 비트를 지운다).
    let u = h32(S52_2_U);
    assert_eq!(u[31] & 0x80, 0x80, "벡터 2 의 u 는 최상위 비트가 1 이다(SECURITY-REVIEW-1b N-03)");
    let k = X25519KeyPair::test_vector_from_scalar(&h32(S52_2_SCALAR)).unwrap();
    let out = k.test_vector_dh_unvalidated(&u).unwrap();
    assert_eq!(hex(out.expose()), S52_2_OUT);
    // 마스킹이 결정적이다: 마스킹 없이 넣으면 CNG 는 검증을 꺼도 거부한다(실측).
    assert_eq!(measure_raw_peer_import(&k, &u, true).unwrap_err(), 0xC000_000D);
    // 제품 경로(검증 켬)는 곡선 밖 u 라 거부.
    assert_eq!(k.dh(&u).unwrap_err(), CryptoError::PeerKeyRejected { status: 0xC000_000D });
}

#[test]
fn measure_rfc7748_5_2_vector2_raw_import() {
    // 기록용 실측: 마스킹 없이 그대로 넣으면 CNG 가 어떻게 하는가(N-03 "CNG 가 최상위 비트를 버리는지는 아직 모른다").
    let k2 = X25519KeyPair::test_vector_from_scalar(&h32(S52_2_SCALAR)).unwrap();
    let k1 = X25519KeyPair::test_vector_from_scalar(&h32(S52_1_SCALAR)).unwrap();
    let mut u2m = h32(S52_2_U);
    u2m[31] &= 0x7f;
    for nkv in [false, true] {
        let r = measure_raw_peer_import(&k2, &h32(S52_2_U), nkv);
        println!("measure: §5.2 벡터 2 u 그대로(NO_KEY_VALIDATION={nkv}) → {}", describe(&r, &h32(S52_2_OUT)));
        let r = measure_raw_peer_import(&k2, &u2m, nkv);
        println!("measure: §5.2 벡터 2 u 최상위 비트 지움(NO_KEY_VALIDATION={nkv}) → {}", describe(&r, &h32(S52_2_OUT)));
        let r = measure_raw_peer_import(&k1, &h32(S52_1_U), nkv);
        println!("measure: §5.2 벡터 1 u(NO_KEY_VALIDATION={nkv}) → {}", describe(&r, &h32(S52_1_OUT)));
    }
}

#[test]
fn rfc7748_6_1_alice_bob_both_directions() {
    let a = X25519KeyPair::test_vector_from_scalar(&h32(ALICE_SK)).unwrap();
    let b = X25519KeyPair::test_vector_from_scalar(&h32(BOB_SK)).unwrap();
    assert_eq!(hex(a.public_key()), ALICE_PK, "X25519(a, 9)");
    assert_eq!(hex(b.public_key()), BOB_PK, "X25519(b, 9)");
    let ab = a.dh(&h32(BOB_PK)).unwrap();
    let ba = b.dh(&h32(ALICE_PK)).unwrap();
    assert_eq!(hex(ab.expose()), SHARED_K);
    assert_eq!(hex(ba.expose()), SHARED_K);
}

// 원시 비밀 뒤집기 누락 음성 대조(검토서 T10-4)는 CNG 원시 출력을 직접 관측해야 하므로 `cng.rs` 단위 시험
// `raw_secret_comes_out_reversed_and_agree_reverses_it` 이 한다(원시 비밀 = RFC K 의 역순 ≠ K).
#[test]
fn rfc_values_are_not_palindromes() {
    // 위 단위 시험의 전제: K·공개 키가 뒤집어도 같은 값이면 뒤집기 누락을 잡지 못한다.
    assert_ne!(rev32(&h32(SHARED_K)), h32(SHARED_K));
    assert_ne!(rev32(&h32(ALICE_PK)), h32(ALICE_PK));
}

#[test]
fn honest_keys_always_pass_default_validation() {
    // 제품 경로(CNG 기본 검증)가 정직한 키를 거부하지 않는다 — 생성 키 1,000개가 모두 정규 표현이고 dh 가 성공한다.
    let fixed = X25519KeyPair::generate().unwrap();
    for _ in 0..1000 {
        let k = X25519KeyPair::generate().unwrap();
        assert_eq!(k.public_key()[31] & 0x80, 0);
        let s = fixed.dh(k.public_key()).unwrap();
        assert!(!s.is_all_zero());
    }
}

// ---------- X25519 — 제품 경로(생성 키) ----------

#[test]
fn generated_pairs_agree_both_ways_and_blob_shape() {
    let a = X25519KeyPair::generate().unwrap();
    let b = X25519KeyPair::generate().unwrap();
    assert_ne!(a.public_key(), b.public_key());
    let ab = a.dh(b.public_key()).unwrap();
    let ba = b.dh(a.public_key()).unwrap();
    assert_eq!(ab.expose(), ba.expose());
    assert!(!ab.is_all_zero());
    let blob = a.export_private_blob().unwrap();
    let blob = blob.expose();
    assert_eq!(blob.len(), ECC_PRIVATE_BLOB_LEN);
    assert_eq!(&blob[..4], b"ECKV");
    assert_eq!(u32::from_le_bytes(blob[4..8].try_into().unwrap()), 32);
    assert_eq!(&blob[8..40], a.public_key().as_slice(), "블롭 X = 공개 키(RFC 표기 그대로)");
    assert!(blob[40..72].iter().all(|x| *x == 0), "Y 칸 전부 0");
    // 생성 d 는 리틀 엔디언 해석으로 클램핑 모양(DOC-ORACLE §2.1).
    let d = &blob[72..104];
    assert_eq!(d[0] & 7, 0);
    assert_eq!(d[31] & 0x80, 0);
    assert_eq!(d[31] & 0x40, 0x40);
    // 생성된 공개 키는 정규 표현(최상위 비트 0).
    assert_eq!(a.public_key()[31] & 0x80, 0);
}

#[test]
fn private_blob_round_trip_and_tamper() {
    let a = X25519KeyPair::generate().unwrap();
    let peer = X25519KeyPair::generate().unwrap();
    let blob = a.export_private_blob().unwrap();
    let a2 = X25519KeyPair::from_private_blob(blob.expose()).unwrap();
    assert_eq!(a2.public_key(), a.public_key());
    assert_eq!(a2.dh(peer.public_key()).unwrap().expose(), a.dh(peer.public_key()).unwrap().expose());

    // X 칸을 바꾼 블롭(공개 값을 잘못 알리는 키) → 거부.
    let mut bad = blob.expose().to_vec();
    bad[8] ^= 1;
    assert_eq!(X25519KeyPair::from_private_blob(&bad).unwrap_err(), CryptoError::BadBlob);
    // d 칸을 바꾼 블롭 → X 와 맞지 않으므로 거부.
    let mut bad = blob.expose().to_vec();
    bad[80] ^= 0x10;
    assert_eq!(X25519KeyPair::from_private_blob(&bad).unwrap_err(), CryptoError::BadBlob);
    // magic·길이·Y 칸.
    let mut bad = blob.expose().to_vec();
    bad[0] = b'X';
    assert_eq!(X25519KeyPair::from_private_blob(&bad).unwrap_err(), CryptoError::BadBlob);
    assert_eq!(X25519KeyPair::from_private_blob(&blob.expose()[..103]).unwrap_err(), CryptoError::BadBlob);
    let mut bad = blob.expose().to_vec();
    bad[50] = 1;
    assert_eq!(X25519KeyPair::from_private_blob(&bad).unwrap_err(), CryptoError::BadBlob);
    // 비밀 형식의 Debug 에 값이 없다.
    let s = format!("{blob:?} {a:?} {:?}", a.dh(peer.public_key()).unwrap());
    assert!(!s.contains(&hex(&blob.expose()[72..80])) && s.contains("…"), "{s}");
}

// ---------- 낮은 차수·비정규 u ----------

/// cr.yp.to/ecdh.html 의 12값(리틀 엔디언 32바이트). 이름 = 원문 표기.
pub fn bernstein_blocklist() -> Vec<(&'static str, [u8; 32])> {
    // p = 2^255 - 19
    let p = h32("edffffffffffffffffffffffffffffffffffffffffffffffffffffffffffff7f");
    let o8a = h32("e0eb7a7c3b41b8ae1656e3faf19fc46ada098deb9c32b1fd866205165f49b800");
    let o8b = h32("5f9c95bca3508c24b1d0b1559c83ef5b04445cc4581c8e86d8224eddd09f1157");
    let add = |a: &[u8; 32], b: &[u8; 32]| -> [u8; 32] {
        let mut out = [0u8; 32];
        let mut carry = 0u16;
        for i in 0..32 {
            let s = a[i] as u16 + b[i] as u16 + carry;
            out[i] = s as u8;
            carry = s >> 8;
        }
        assert_eq!(carry, 0, "32바이트 안");
        out
    };
    let small = |v: u8| -> [u8; 32] {
        let mut x = [0u8; 32];
        x[0] = v;
        x
    };
    let mut p_minus_1 = p;
    p_minus_1[0] -= 1;
    let two_p = add(&p, &p);
    let mut two_p_minus_1 = two_p;
    two_p_minus_1[0] -= 1;
    vec![
        ("0", small(0)),
        ("1", small(1)),
        ("325606…233504 (order 8)", o8a),
        ("39382357…705823 (order 8)", o8b),
        ("2^255-19-1", p_minus_1),
        ("2^255-19", p),
        ("2^255-19+1", add(&p, &small(1))),
        ("2^255-19+325606…", add(&p, &o8a)),
        ("2^255-19+39382357…", add(&p, &o8b)),
        ("2(2^255-19)-1", two_p_minus_1),
        ("2(2^255-19)", two_p),
        ("2(2^255-19)+1", add(&two_p, &small(1))),
    ]
}

/// 비정규 표현 u = p … 2^255−1 (19값, RFC 7748 §5 "The non-canonical values are 2^255 - 19 through 2^255 - 1").
pub fn non_canonical_range() -> Vec<[u8; 32]> {
    (0u8..19)
        .map(|k| {
            let mut x = h32("edffffffffffffffffffffffffffffffffffffffffffffffffffffffffffff7f");
            x[0] += k;
            x
        })
        .collect()
}

#[test]
fn blocklist_matches_decimal_source_and_libsodium_bytes() {
    // 원문 10진수와 바이트 표기 대조(우리 표를 기억으로 채우지 않았다는 확인 — 사양 §3.3 4번).
    fn le_to_decimal(b: &[u8; 32]) -> String {
        // 32바이트 리틀 엔디언 → 10진 문자열(긴 나눗셈).
        let mut digits = b.to_vec();
        digits.reverse(); // 빅 엔디언
        let mut out = Vec::new();
        while digits.iter().any(|d| *d != 0) {
            let mut rem = 0u32;
            for d in digits.iter_mut() {
                let cur = (rem << 8) | *d as u32;
                *d = (cur / 10) as u8;
                rem = cur % 10;
            }
            out.push(b'0' + rem as u8);
        }
        if out.is_empty() {
            out.push(b'0');
        }
        out.reverse();
        String::from_utf8(out).unwrap()
    }
    let list = bernstein_blocklist();
    assert_eq!(list.len(), 12);
    assert_eq!(le_to_decimal(&list[2].1), "325606250916557431795983626356110631294008115727848805560023387167927233504");
    assert_eq!(
        le_to_decimal(&list[3].1),
        "39382357235489614581723060781553021112529911719440698176882885853963445705823"
    );
    // p = 2^255 - 19 (10진)
    assert_eq!(
        le_to_decimal(&list[5].1),
        "57896044618658097711785492504343953926634992332820282019728792003956564819949"
    );
    // libsodium blocklist 7값(0·1·order 8 두 값·p−1·p·p+1)과 바이트 대조.
    let sodium = [
        "0000000000000000000000000000000000000000000000000000000000000000",
        "0100000000000000000000000000000000000000000000000000000000000000",
        "e0eb7a7c3b41b8ae1656e3faf19fc46ada098deb9c32b1fd866205165f49b800",
        "5f9c95bca3508c24b1d0b1559c83ef5b04445cc4581c8e86d8224eddd09f1157",
        "ecffffffffffffffffffffffffffffffffffffffffffffffffffffffffffff7f",
        "edffffffffffffffffffffffffffffffffffffffffffffffffffffffffffff7f",
        "eeffffffffffffffffffffffffffffffffffffffffffffffffffffffffffff7f",
    ];
    for (i, s) in [0usize, 1, 2, 3, 4, 5, 6].iter().zip(sodium.iter()) {
        assert_eq!(hex(&list[*i].1), *s, "{}", list[*i].0);
    }
}

fn describe(r: &Result<Result<[u8; 32], CryptoError>, u32>, expect: &[u8; 32]) -> String {
    match r {
        Err(st) => format!("가져오기 거부 0x{st:08X}"),
        Ok(Err(e)) => format!("가져오기 허용·합의 실패 {e}"),
        Ok(Ok(v)) if v.iter().all(|b| *b == 0) => "가져오기 허용·결과 전부 0".to_string(),
        Ok(Ok(v)) if v == expect => "가져오기 허용·기대 값과 같음".to_string(),
        Ok(Ok(_)) => "가져오기 허용·0 이 아닌 결과".to_string(),
    }
}

#[test]
fn measure_blocklist_and_non_canonical_through_wrapper() {
    // 기록 + 판정: 래퍼(최상위 비트 마스킹 후 CNG)로 넣었을 때 각 값의 결과. 정규 표현인 낮은 차수 5값(0·1·order 8 두 값·
    // p−1)은 "가져오기 거부 또는 전부 0" 이어야 한다(Noise 계층의 전부 0 검사가 마지막 겹). 나머지는 기록만 —
    // Noise 계층이 정규 표현 검사(C-3)로 먼저 거른다(peers_crypto_noise.rs 가 12값 전부 핸드셰이크 실패를 확인).
    let k = X25519KeyPair::generate().unwrap();
    let canonical_low_order = ["0", "1", "325606…233504 (order 8)", "39382357…705823 (order 8)", "2^255-19-1"];
    for (name, u) in bernstein_blocklist() {
        let wrapped = k.dh(&u);
        let w = match &wrapped {
            Err(CryptoError::PeerKeyRejected { status }) => format!("가져오기 거부 0x{status:08X}"),
            Err(e) => format!("오류 {e}"),
            Ok(s) if s.is_all_zero() => "전부 0".to_string(),
            Ok(_) => "0 이 아닌 결과".to_string(),
        };
        let raw0 = describe(&measure_raw_peer_import(&k, &u, false), &[0; 32]);
        let raw8 = describe(&measure_raw_peer_import(&k, &u, true), &[0; 32]);
        println!("measure: 차단 목록 {name:<28} 래퍼={w} | 마스킹 없이 flags0={raw0} | flags NO_KEY_VALIDATION={raw8}");
        if canonical_low_order.contains(&name) {
            let ok = matches!(&wrapped, Err(CryptoError::PeerKeyRejected { .. })) || matches!(&wrapped, Ok(s) if s.is_all_zero());
            assert!(ok, "정규 표현 낮은 차수 {name} 가 0 이 아닌 DH 를 냈다 → 상수 시간 차단 목록 필요(MASTERPLAN §10)");
        }
    }
    for u in non_canonical_range() {
        let w = match k.dh(&u) {
            Err(CryptoError::PeerKeyRejected { status }) => format!("가져오기 거부 0x{status:08X}"),
            Err(e) => format!("오류 {e}"),
            Ok(s) if s.is_all_zero() => "전부 0".to_string(),
            Ok(_) => "0 이 아닌 결과".to_string(),
        };
        println!("measure: 비정규 u = p+{} → 래퍼 {w}", u[0] - 0xed);
    }
}

#[test]
fn top_bit_is_masked_by_wrapper() {
    // RFC 7748 §5 "MUST mask the most significant bit": 최상위 비트만 다른 두 u 는 래퍼에서 같은 DH 를 낸다(그래서 Noise
    // 계층의 정규 표현 검사가 필요하다 — 같은 키에 device_id 두 개, N-03).
    let a = X25519KeyPair::generate().unwrap();
    let b = X25519KeyPair::generate().unwrap();
    let mut flipped = *b.public_key();
    flipped[31] |= 0x80;
    assert_eq!(a.dh(&flipped).unwrap().expose(), a.dh(b.public_key()).unwrap().expose());
}

// ---------- AES-256-GCM — NIST CAVP ----------

const GCM_KEY: &str = "92e11dcdaa866f5ce790fd24501f92509aacf4cb8b1339d50c9c1240935dd08b";
const GCM_IV: &str = "ac93a1a6145299bde902f21a";
const GCM_PT: &str = "2d71bcfa914e4ac045b2aa60955fad24";
const GCM_AAD: &str = "1e0889016f67601c8ebea4943bc23ad6";
const GCM_CT: &str = "8995ae2e6df3dbf96fac7b7137bae67f";
const GCM_TAG: &str = "eca5aa77d51d4a0a14d9c51e1da474ab";

fn iv12(s: &str) -> [u8; 12] {
    unhex(s).try_into().unwrap()
}

#[test]
fn gcm_cavp_encrypt_decrypt() {
    let k = AesGcmKey::new(&h32(GCM_KEY)).unwrap();
    let sealed = k.seal(&iv12(GCM_IV), &unhex(GCM_AAD), &unhex(GCM_PT)).unwrap();
    assert_eq!(hex(&sealed), format!("{GCM_CT}{GCM_TAG}"));
    let pt = k.open(&iv12(GCM_IV), &unhex(GCM_AAD), &sealed).unwrap();
    assert_eq!(hex(&pt), GCM_PT);
}

#[test]
fn gcm_tamper_is_error() {
    let k = AesGcmKey::new(&h32(GCM_KEY)).unwrap();
    let sealed = unhex(&format!("{GCM_CT}{GCM_TAG}"));
    // 태그 1비트·암호문 1비트·AAD 1비트·논스 1비트 — 모두 AuthFailed.
    for pos in [sealed.len() - 1, 0] {
        let mut bad = sealed.clone();
        bad[pos] ^= 1;
        assert_eq!(k.open(&iv12(GCM_IV), &unhex(GCM_AAD), &bad).unwrap_err(), CryptoError::AuthFailed);
    }
    let mut aad = unhex(GCM_AAD);
    aad[3] ^= 0x80;
    assert_eq!(k.open(&iv12(GCM_IV), &aad, &sealed).unwrap_err(), CryptoError::AuthFailed);
    let mut iv = iv12(GCM_IV);
    iv[11] ^= 1;
    assert_eq!(k.open(&iv, &unhex(GCM_AAD), &sealed).unwrap_err(), CryptoError::AuthFailed);
    assert_eq!(k.open(&iv12(GCM_IV), &unhex(GCM_AAD), &sealed[..15]).unwrap_err(), CryptoError::BadLength);
}

#[test]
fn gcm_cavp_decrypt_fail_vector() {
    let k = AesGcmKey::new(&h32("9a0343f850a6427120f764789ffec6d237447b898fbf51d2182f065d3861497d")).unwrap();
    let sealed = unhex("e93165935ac18e3a2845d15fe31a9286f5fc50d18766bc3d9e16dd136d45816b");
    let r = k.open(&iv12("3deef6f453dd70d92143adcd"), &unhex("dbb8226a624520863db6897017b2a4f8"), &sealed);
    assert_eq!(r.unwrap_err(), CryptoError::AuthFailed);
}

#[test]
fn gcm_empty_plaintext_with_32_byte_ad() {
    // Noise 빈 페이로드 모양: 평문 0바이트 + AD = h(32바이트) → 태그 16바이트만.
    let k = AesGcmKey::new(&[7u8; 32]).unwrap();
    let ad = [0x5au8; 32];
    let sealed = k.seal(&[0u8; 12], &ad, &[]).unwrap();
    assert_eq!(sealed.len(), 16);
    assert!(k.open(&[0u8; 12], &ad, &sealed).unwrap().is_empty());
    let mut bad = sealed.clone();
    bad[0] ^= 1;
    assert_eq!(k.open(&[0u8; 12], &ad, &bad).unwrap_err(), CryptoError::AuthFailed);
    // AD 가 비어도(전송 메시지 — Noise §5 "zero-length associated data") 된다.
    let sealed = k.seal(&[1u8; 12], &[], b"x").unwrap();
    assert_eq!(k.open(&[1u8; 12], &[], &sealed).unwrap(), b"x");
}

// ---------- HMAC-SHA-256 — RFC 4231 / SHA-256 ----------

#[test]
fn hmac_rfc4231_tc2_tc6() {
    let tc2 = cng::hmac_sha256(&unhex("4a656665"), &[&unhex("7768617420646f2079612077616e7420666f72206e6f7468696e673f")])
        .unwrap();
    assert_eq!(hex(tc2.expose()), "5bdcc146bf60754e6a042426089575c75a003f089d2739839dec58b964ec3843");
    let data6 = unhex("54657374205573696e67204c6172676572205468616e20426c6f636b2d53697a65204b6579202d2048617368204b6579204669727374");
    let tc6 = cng::hmac_sha256(&[0xaa; 131], &[&data6]).unwrap();
    assert_eq!(hex(tc6.expose()), "60e431591ee0b67f0d8a26aacbf5b77f8e0bc6213728c5140546040f0ee37f54");
    // 조각으로 나눠 넣어도 같은 값(이어 붙임 규칙).
    let (x, y) = data6.split_at(17);
    assert_eq!(cng::hmac_sha256(&[0xaa; 131], &[x, &[], y]).unwrap().expose(), tc6.expose());
}

#[test]
fn sha256_known_answers() {
    assert_eq!(hex(&cng::sha256(&[b"abc"]).unwrap()), "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad");
    assert_eq!(hex(&cng::sha256(&[]).unwrap()), "e3b0c44298fc1c149afbf4c8996fb92427ae41e4649b934ca495991b7852b855");
    assert_eq!(cng::sha256(&[b"a", b"bc"]).unwrap(), cng::sha256(&[b"abc"]).unwrap());
}

#[test]
fn random_fills_and_differs() {
    let mut a = [0u8; 32];
    let mut b = [0u8; 32];
    cng::random(&mut a).unwrap();
    cng::random(&mut b).unwrap();
    assert_ne!(a, b);
    assert_ne!(a, [0u8; 32]);
}

#[test]
fn secret_bytes_growth_keeps_content() {
    let mut s = SecretBytes::with_capacity(2);
    s.extend_from_slice(b"ab");
    s.extend_from_slice(b"cdef");
    assert_eq!(s.expose(), b"abcdef");
    assert!(format!("{s:?}").contains("6 bytes"));
}
