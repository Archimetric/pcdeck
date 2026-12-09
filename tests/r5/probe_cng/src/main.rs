//! R5-T0 CNG 벡터 탐침 — 이 PC 의 Windows CNG(bcrypt.dll)가 공개 시험 벡터를 통과하는지, 바이트 순서를 어디서 뒤집어야
//! 하는지 실측한다. 제품 코드가 아니다(원장 R-007, MASTERPLAN-R5 R5-T0). 파일을 만들지 않는다(표준 출력만).
//!
//! 벡터 출처(원문 그대로 옮김):
//! - X25519: RFC 7748 §5.2 첫 벡터(스칼라 a546e3…, u e6db68… → c3da55…), §6.1 Alice/Bob(K = 4a5d9d…)
//! - HMAC-SHA-256: RFC 4231 §4.3 Test Case 2("Jefe"), §4.7 Test Case 6(131바이트 키)
//! - HKDF: RFC 5869 A.3 Test Case 3(빈 salt·info) — Noise 규격 §4.3 HKDF(HMAC 두 번)를 같은 입력으로 계산해 대조
//! - AES-256-GCM: NIST CAVP gcmtestvectors.zip — gcmEncryptExtIV256.rsp [Keylen=256][IVlen=96][PTlen=128][AADlen=128]
//!   [Taglen=128] Count 0, gcmDecrypt256.rsp 같은 묶음 Count 2(FAIL 기대)
//!
//! 종료 코드: 필수 판정이 전부 통과면 0, 아니면 1.

use std::ffi::c_void;
use windows::Win32::Foundation::NTSTATUS;
use windows::Win32::Security::Cryptography::{
    BCRYPT_AES_ALGORITHM, BCRYPT_ALG_HANDLE, BCRYPT_ALG_HANDLE_HMAC_FLAG, BCRYPT_AUTH_TAG_LENGTH,
    BCRYPT_AUTHENTICATED_CIPHER_MODE_INFO, BCRYPT_AUTHENTICATED_CIPHER_MODE_INFO_VERSION, BCRYPT_CHAINING_MODE,
    BCRYPT_ECC_CURVE_NAME, BCRYPT_ECCPRIVATE_BLOB, BCRYPT_ECCPUBLIC_BLOB, BCRYPT_ECDH_ALGORITHM,
    BCRYPT_ECDH_P256_ALGORITHM, BCRYPT_ECDH_PRIVATE_GENERIC_MAGIC, BCRYPT_ECDH_PUBLIC_GENERIC_MAGIC, BCRYPT_FLAGS,
    BCRYPT_HANDLE, BCRYPT_HASH_HANDLE, BCRYPT_HMAC_SHA256_ALG_HANDLE, BCRYPT_KDF_RAW_SECRET, BCRYPT_KEY_HANDLE,
    BCRYPT_KEY_LENGTHS_STRUCT, BCRYPT_NO_KEY_VALIDATION, BCRYPT_OPEN_ALGORITHM_PROVIDER_FLAGS, BCRYPT_SECRET_HANDLE,
    BCRYPT_SHA256_ALGORITHM, BCryptCloseAlgorithmProvider, BCryptCreateHash, BCryptDecrypt, BCryptDeriveKey,
    BCryptDestroyHash, BCryptDestroyKey, BCryptDestroySecret, BCryptEncrypt, BCryptExportKey, BCryptFinalizeKeyPair,
    BCryptFinishHash, BCryptGenerateKeyPair, BCryptGenerateSymmetricKey, BCryptGetProperty, BCryptHash,
    BCryptHashData, BCryptImportKeyPair, BCryptOpenAlgorithmProvider, BCryptSecretAgreement, BCryptSetProperty,
};
use windows::core::PCWSTR;

const STATUS_AUTH_TAG_MISMATCH: i32 = 0xC000_A002_u32 as i32;

// ---------- 보조 ----------

fn unhex(s: &str) -> Vec<u8> {
    let s: String = s.chars().filter(|c| !c.is_whitespace()).collect();
    assert!(s.len() % 2 == 0, "hex 길이 홀수: {s}");
    (0..s.len()).step_by(2).map(|i| u8::from_str_radix(&s[i..i + 2], 16).expect("hex")).collect()
}

fn hex(b: &[u8]) -> String {
    b.iter().map(|x| format!("{x:02x}")).collect()
}

fn rev(b: &[u8]) -> Vec<u8> {
    b.iter().rev().copied().collect()
}

fn st_str(st: NTSTATUS) -> String {
    format!("0x{:08X}", st.0 as u32)
}

fn ok(api: &str, st: NTSTATUS) -> Result<(), String> {
    if st.0 >= 0 { Ok(()) } else { Err(format!("{api} -> {}", st_str(st))) }
}

/// 널 종료 UTF-16 문자열을 바이트 슬라이스로(BCryptSetProperty 의 문자열 속성 값).
fn wide_bytes(s: &str) -> Vec<u8> {
    let mut v = Vec::new();
    for u in s.encode_utf16().chain(std::iter::once(0u16)) {
        v.extend_from_slice(&u.to_le_bytes());
    }
    v
}

struct Tally {
    pass: u32,
    fail: u32,
}

impl Tally {
    fn check(&mut self, name: &str, cond: bool, detail: &str) {
        if cond {
            self.pass += 1;
            println!("[PASS] {name} {detail}");
        } else {
            self.fail += 1;
            println!("[FAIL] {name} {detail}");
        }
    }
}

// ---------- 핸들 정리(RAII) ----------

struct Alg(BCRYPT_ALG_HANDLE);
impl Drop for Alg {
    fn drop(&mut self) {
        // SAFETY: 이 구조체가 연 공급자를 한 번 닫는다.
        unsafe {
            let _ = BCryptCloseAlgorithmProvider(self.0, 0);
        }
    }
}
struct Key(BCRYPT_KEY_HANDLE);
impl Drop for Key {
    fn drop(&mut self) {
        // SAFETY: 이 구조체가 만든 키를 한 번 파기한다.
        unsafe {
            let _ = BCryptDestroyKey(self.0);
        }
    }
}
struct Secret(BCRYPT_SECRET_HANDLE);
impl Drop for Secret {
    fn drop(&mut self) {
        // SAFETY: 이 구조체가 만든 비밀 핸들을 한 번 파기한다.
        unsafe {
            let _ = BCryptDestroySecret(self.0);
        }
    }
}

fn open_alg(id: PCWSTR, flags: BCRYPT_OPEN_ALGORITHM_PROVIDER_FLAGS) -> Result<Alg, String> {
    let mut h = BCRYPT_ALG_HANDLE::default();
    // SAFETY: h 는 쓰기 가능한 자리, id 는 상수 PCWSTR, 구현 NULL = 기본 공급자.
    let st = unsafe { BCryptOpenAlgorithmProvider(&mut h, id, PCWSTR::null(), flags) };
    ok("BCryptOpenAlgorithmProvider", st)?;
    Ok(Alg(h))
}

// ---------- ECDH ----------

/// 일반 ECDH 공급자 + 곡선 이름 curve25519 (cng-algorithm-identifiers Remarks 의 절차).
fn open_x25519() -> Result<Alg, String> {
    let alg = open_alg(BCRYPT_ECDH_ALGORITHM, BCRYPT_OPEN_ALGORITHM_PROVIDER_FLAGS(0))?;
    let v = wide_bytes("curve25519");
    // SAFETY: alg 은 유효한 공급자, v 는 널 종료 UTF-16 바이트.
    let st = unsafe { BCryptSetProperty(BCRYPT_HANDLE::from(alg.0), BCRYPT_ECC_CURVE_NAME, &v, 0) };
    ok("BCryptSetProperty(ECCCurveName=curve25519)", st)?;
    Ok(alg)
}

fn ecc_blob(magic: u32, cb: usize, parts: &[&[u8]]) -> Vec<u8> {
    let mut b = Vec::new();
    b.extend_from_slice(&magic.to_le_bytes());
    b.extend_from_slice(&(cb as u32).to_le_bytes());
    for p in parts {
        assert_eq!(p.len(), cb);
        b.extend_from_slice(p);
    }
    b
}

fn import(alg: &Alg, blob_type: PCWSTR, blob: &[u8], flags: u32) -> Result<Key, NTSTATUS> {
    let mut k = BCRYPT_KEY_HANDLE::default();
    // SAFETY: alg 유효, k 는 쓰기 자리, blob 은 읽기 전용 바이트.
    let st = unsafe { BCryptImportKeyPair(alg.0, None, blob_type, &mut k, blob, flags) };
    if st.0 >= 0 { Ok(Key(k)) } else { Err(st) }
}

fn export(key: &Key, blob_type: PCWSTR) -> Result<Vec<u8>, String> {
    let mut cb = 0u32;
    // SAFETY: 크기만 묻는 호출(출력 버퍼 없음).
    let st = unsafe { BCryptExportKey(key.0, None, blob_type, None, &mut cb, 0) };
    ok("BCryptExportKey(size)", st)?;
    let mut out = vec![0u8; cb as usize];
    // SAFETY: out 은 cb 바이트 쓰기 가능.
    let st = unsafe { BCryptExportKey(key.0, None, blob_type, Some(&mut out), &mut cb, 0) };
    ok("BCryptExportKey", st)?;
    out.truncate(cb as usize);
    Ok(out)
}

/// 비밀 합의 + 원시 비밀(BCRYPT_KDF_RAW_SECRET) 꺼내기. 실패는 (단계, 상태) 로 돌려준다.
fn agree_raw(privk: &Key, pubk: &Key) -> Result<Vec<u8>, String> {
    let mut s = BCRYPT_SECRET_HANDLE::default();
    // SAFETY: 두 키 핸들 유효, s 는 쓰기 자리.
    let st = unsafe { BCryptSecretAgreement(privk.0, pubk.0, &mut s, 0) };
    ok("BCryptSecretAgreement", st)?;
    let s = Secret(s);
    let mut cb = 0u32;
    // SAFETY: 크기만 묻는 호출.
    let st = unsafe { BCryptDeriveKey(s.0, BCRYPT_KDF_RAW_SECRET, None, None, &mut cb, 0) };
    ok("BCryptDeriveKey(RAW_SECRET,size)", st)?;
    let mut out = vec![0u8; cb as usize];
    // SAFETY: out 은 cb 바이트 쓰기 가능.
    let st = unsafe { BCryptDeriveKey(s.0, BCRYPT_KDF_RAW_SECRET, None, Some(&mut out), &mut cb, 0) };
    ok("BCryptDeriveKey(RAW_SECRET)", st)?;
    out.truncate(cb as usize);
    Ok(out)
}

fn clamp(k: &[u8]) -> Vec<u8> {
    let mut v = k.to_vec();
    v[0] &= 248;
    v[31] &= 127;
    v[31] |= 64;
    v
}

/// 원시 스칼라 d 와 상대 u 로 X25519 를 CNG 에서 계산한다. order_be=true 면 블롭에 넣기 전에 뒤집는다(블롭 문서 = 빅 엔디언).
/// x_fill = 개인 키 블롭의 X 자리(None 이면 0). 결과: (원시 비밀 그대로, 설명 문자열).
fn x25519_cng(
    alg: &Alg,
    d_rfc: &[u8],
    u_rfc: &[u8],
    order_be: bool,
    x_fill: Option<&[u8]>,
    flags: u32,
) -> Result<Vec<u8>, String> {
    let conv = |b: &[u8]| if order_be { rev(b) } else { b.to_vec() };
    let zero = [0u8; 32];
    let x = x_fill.map(|x| conv(x)).unwrap_or(zero.to_vec());
    let priv_blob = ecc_blob(BCRYPT_ECDH_PRIVATE_GENERIC_MAGIC, 32, &[&x, &zero, &conv(d_rfc)]);
    let privk = import(alg, BCRYPT_ECCPRIVATE_BLOB, &priv_blob, flags)
        .map_err(|st| format!("ImportKeyPair(ECCPRIVATE) -> {}", st_str(st)))?;
    let pub_blob = ecc_blob(BCRYPT_ECDH_PUBLIC_GENERIC_MAGIC, 32, &[&conv(u_rfc), &zero]);
    let pubk = import(alg, BCRYPT_ECCPUBLIC_BLOB, &pub_blob, flags)
        .map_err(|st| format!("ImportKeyPair(ECCPUBLIC) -> {}", st_str(st)))?;
    agree_raw(&privk, &pubk)
}

fn describe_match(out: &[u8], expect_rfc: &[u8]) -> &'static str {
    if out == expect_rfc {
        "== RFC 그대로(리틀 엔디언)"
    } else if out == rev(expect_rfc).as_slice() {
        "== RFC 를 뒤집은 값(빅 엔디언)"
    } else {
        "불일치"
    }
}

fn x25519_section(t: &mut Tally) -> Result<(), String> {
    println!("\n=== X25519 (CNG ECDH + curve25519) ===");
    let alg = open_x25519()?;
    t.check("C-1 open ECDH + ECCCurveName=curve25519", true, "");

    // (1) 새 키 쌍 생성·블롭 모양
    let mut k = BCRYPT_KEY_HANDLE::default();
    // SAFETY: alg 유효, k 쓰기 자리. 곡선이 정해진 공급자이므로 길이 255(곡선 키 크기 — cng-named-elliptic-curves 표).
    let st = unsafe { BCryptGenerateKeyPair(alg.0, &mut k, 255, 0) };
    let st_gen = st;
    let k = if st.0 >= 0 {
        Key(k)
    } else {
        // 길이 0 재시도(곡선 지정 시 길이를 무시하는지)
        let mut k2 = BCRYPT_KEY_HANDLE::default();
        // SAFETY: 위와 같음.
        let st2 = unsafe { BCryptGenerateKeyPair(alg.0, &mut k2, 0, 0) };
        println!("  GenerateKeyPair(255) -> {}, GenerateKeyPair(0) -> {}", st_str(st_gen), st_str(st2));
        ok("BCryptGenerateKeyPair", st2)?;
        Key(k2)
    };
    println!("  GenerateKeyPair(dwLength=255) -> {}", st_str(st_gen));
    // SAFETY: k 유효.
    ok("BCryptFinalizeKeyPair", unsafe { BCryptFinalizeKeyPair(k.0, 0) })?;
    let pubb = export(&k, BCRYPT_ECCPUBLIC_BLOB)?;
    let privb = export(&k, BCRYPT_ECCPRIVATE_BLOB)?;
    let magic_pub = u32::from_le_bytes(pubb[0..4].try_into().unwrap());
    let cb_pub = u32::from_le_bytes(pubb[4..8].try_into().unwrap());
    let magic_prv = u32::from_le_bytes(privb[0..4].try_into().unwrap());
    let cb_prv = u32::from_le_bytes(privb[4..8].try_into().unwrap());
    println!(
        "  공개 블롭 {} 바이트: magic=0x{magic_pub:08X}({}) cbKey={cb_pub}",
        pubb.len(),
        String::from_utf8_lossy(&pubb[0..4])
    );
    println!(
        "  개인 블롭 {} 바이트: magic=0x{magic_prv:08X}({}) cbKey={cb_prv}",
        privb.len(),
        String::from_utf8_lossy(&privb[0..4])
    );
    let cb = cb_prv as usize;
    let gx = &pubb[8..8 + cb];
    let gy = &pubb[8 + cb..8 + 2 * cb];
    let gd = &privb[8 + 2 * cb..8 + 3 * cb];
    println!("  공개 Y 가 모두 0: {}", gy.iter().all(|b| *b == 0));
    // d 의 클램핑 흔적: 빅 엔디언 해석이면 d[31](최하위) 의 하위 3비트 0, d[0](최상위) 의 최상위 비트 0·차상위 1
    let be_clamped = (gd[cb - 1] & 7) == 0 && (gd[0] & 0x80) == 0 && (gd[0] & 0x40) != 0;
    let le_clamped = (gd[0] & 7) == 0 && (gd[cb - 1] & 0x80) == 0 && (gd[cb - 1] & 0x40) != 0;
    println!("  생성 d 클램핑 모양: 빅엔디언 해석={be_clamped}, 리틀엔디언 해석={le_clamped} (d 값은 출력하지 않음)");
    t.check("C-1 블롭 magic 은 GENERIC(ECKP/ECKV)", magic_pub == BCRYPT_ECDH_PUBLIC_GENERIC_MAGIC && magic_prv == BCRYPT_ECDH_PRIVATE_GENERIC_MAGIC, "");
    t.check("C-1 cbKey=32", cb_pub == 32 && cb_prv == 32, "");
    // 생성 키 자기 일관성: X25519(d, 9) == 공개 X ?  (기저점 u=9)
    let mut nine = [0u8; 32];
    nine[0] = 9;
    for be in [true, false] {
        let d_rfc = if be { rev(gd) } else { gd.to_vec() };
        match x25519_cng(&alg, &d_rfc, &nine, be, None, 0) {
            Ok(out) => {
                let x_rfc = if be { rev(gx) } else { gx.to_vec() };
                println!(
                    "  생성키: X25519(d,9) 블롭순서={} → 결과가 공개 X 와 {}",
                    if be { "BE" } else { "LE" },
                    describe_match(&out, &x_rfc)
                );
            }
            Err(e) => println!("  생성키: 블롭순서={} → {e}", if be { "BE" } else { "LE" }),
        }
    }

    // (2) RFC 7748 §6.1
    let a = unhex("77076d0a7318a57d3c16c17251b26645df4c2f87ebc0992ab177fba51db92c2a");
    let a_pub = unhex("8520f0098930a754748b7ddcb43ef75a0dbf3a0d26381af4eba4a98eaa9b4e6a");
    let b = unhex("5dab087e624a8a4b79e17f8b83800ee66f3bb1292618b6fd1c2f8b27ff88e0eb");
    let b_pub = unhex("de9edb7d7b7dc1b4d35b61c2ece435373f8343c85b78674dadfc7e146f882b4f");
    let kk = unhex("4a5d9d5ba4ce2de1728e3bf480350f25e07e21c947d19e3376f09b3c1e161742");
    println!("\n  -- RFC 7748 §6.1 (Alice a · Bob 공개 → K) --");
    let mut s61_pass_be = false;
    for (be, xf, flags, label) in [
        (true, None, 0, "블롭 BE(뒤집어 넣음), X=0"),
        (true, Some(a_pub.as_slice()), 0, "블롭 BE, X=Alice 공개"),
        (false, None, 0, "블롭 LE(RFC 그대로), X=0"),
        (false, Some(a_pub.as_slice()), 0, "블롭 LE, X=Alice 공개"),
        (true, None, BCRYPT_NO_KEY_VALIDATION, "블롭 BE, X=0, NO_KEY_VALIDATION"),
        (false, None, BCRYPT_NO_KEY_VALIDATION, "블롭 LE, X=0, NO_KEY_VALIDATION"),
    ] {
        match x25519_cng(&alg, &a, &b_pub, be, xf, flags) {
            Ok(out) => {
                let m = describe_match(&out, &kk);
                println!("  {label}: 원시 비밀 {} 바이트 {m}", out.len());
                if be && xf.is_none() && flags == 0 && out == rev(&kk) {
                    s61_pass_be = true;
                }
                if be && xf.is_none() && flags == 0 {
                    println!("    원시 비밀(그대로) = {}", hex(&out));
                }
            }
            Err(e) => println!("  {label}: {e}"),
        }
    }
    // Bob 쪽도
    let bob_side = x25519_cng(&alg, &b, &a_pub, true, None, 0);
    let bob_ok = matches!(&bob_side, Ok(o) if *o == rev(&kk));
    println!("  Bob b · Alice 공개(블롭 BE): {}", match &bob_side { Ok(o) => describe_match(o, &kk).to_string(), Err(e) => e.clone() });
    // Alice 공개 = X25519(a, 9)
    let apub_side = x25519_cng(&alg, &a, &nine, true, None, 0);
    let apub_ok = matches!(&apub_side, Ok(o) if *o == rev(&a_pub));
    println!("  X25519(a, 9)(블롭 BE): {}", match &apub_side { Ok(o) => describe_match(o, &a_pub).to_string(), Err(e) => e.clone() });
    // 개인 키를 X=0 으로 넣었을 때 CNG 가 공개 X 를 계산해 주는가
    {
        let zero = [0u8; 32];
        let blob = ecc_blob(BCRYPT_ECDH_PRIVATE_GENERIC_MAGIC, 32, &[&zero, &zero, &rev(&a)]);
        match import(&alg, BCRYPT_ECCPRIVATE_BLOB, &blob, 0) {
            Ok(k) => match export(&k, BCRYPT_ECCPUBLIC_BLOB) {
                Ok(pb) => println!("  개인 키(X=0) 가져온 뒤 공개 블롭 X: {}", describe_match(&pb[8..40], &a_pub)),
                Err(e) => println!("  개인 키(X=0) 공개 내보내기: {e}"),
            },
            Err(st) => println!("  개인 키(X=0) 가져오기: {}", st_str(st)),
        }
    }
    t.check(
        "C-2 RFC7748 §6.1 Alice·Bob 공유 비밀 K",
        s61_pass_be && bob_ok,
        "(입력 d·u 를 뒤집어 블롭에 넣고, 원시 비밀을 뒤집어 읽어야 RFC 값)",
    );
    t.check("C-1 RFC7748 §6.1 X25519(a,9) = Alice 공개", apub_ok, "");

    // (3) RFC 7748 §5.2 첫 벡터 — 스칼라 비클램핑·u 임의 값
    println!("\n  -- RFC 7748 §5.2 벡터 1 (스칼라 a546…, u e6db… → c3da…) --");
    let sc = unhex("a546e36bf0527c9d3b16154b82465edd62144c0ac1fc5a18506a2244ba449ac4");
    let u = unhex("e6db6867583030db3594c1a424b15f7c726624ec26b3353b10a903a6d0ab1c4c");
    let out52 = unhex("c3da55379de9c6908e94ea4df28d084f32eccf03491c71f754b4075577a28552");
    let mut s52 = false;
    for (scalar, slabel) in [(sc.clone(), "스칼라 원문(클램핑 전)"), (clamp(&sc), "스칼라 직접 클램핑")] {
        for flags in [0u32, BCRYPT_NO_KEY_VALIDATION] {
            let r = x25519_cng(&alg, &scalar, &u, true, None, flags);
            let d = match &r {
                Ok(o) => describe_match(o, &out52).to_string(),
                Err(e) => e.clone(),
            };
            println!("  {slabel}, flags=0x{flags:X}, 블롭 BE: {d}");
            if flags == 0 && matches!(&r, Ok(o) if *o == rev(&out52)) && slabel.starts_with("스칼라 원문") {
                s52 = true;
            }
        }
    }
    t.check("C-2 RFC7748 §5.2 벡터 1(원문 스칼라, 기본 검증)", s52, "");

    // (4) 낮은 차수 점(공개 u = 0, 1) — Noise §12.1: 잘못된 공개 키는 0 출력 또는 오류
    println!("\n  -- 낮은 차수 공개 값 --");
    for (name, uu) in [("u=0", [0u8; 32]), ("u=1", {
        let mut x = [0u8; 32];
        x[0] = 1;
        x
    })] {
        let zero = [0u8; 32];
        let pub_blob = ecc_blob(BCRYPT_ECDH_PUBLIC_GENERIC_MAGIC, 32, &[&rev(&uu), &zero]);
        match import(&alg, BCRYPT_ECCPUBLIC_BLOB, &pub_blob, 0) {
            Err(st) => println!("  {name}: 공개 키 가져오기 거부 {}", st_str(st)),
            Ok(pk) => match agree_raw(&k, &pk) {
                Ok(o) => println!("  {name}: 가져오기 허용, 원시 비밀 모두 0 = {}", o.iter().all(|b| *b == 0)),
                Err(e) => println!("  {name}: 가져오기 허용, 합의 실패 {e}"),
            },
        }
    }
    Ok(())
}

fn p256_probe() {
    println!("\n=== (참고) P-256 공급자 열기 ===");
    match open_alg(BCRYPT_ECDH_P256_ALGORITHM, BCRYPT_OPEN_ALGORITHM_PROVIDER_FLAGS(0)) {
        Ok(_) => println!("  BCRYPT_ECDH_P256_ALGORITHM 열림(대체안 가용)"),
        Err(e) => println!("  {e}"),
    }
}

// ---------- HMAC / HKDF ----------

fn hmac_pseudo(key: &[u8], data: &[u8]) -> Result<[u8; 32], String> {
    let mut out = [0u8; 32];
    // SAFETY: 의사 핸들(Win10+), key/data 읽기, out 32바이트.
    let st = unsafe { BCryptHash(BCRYPT_HMAC_SHA256_ALG_HANDLE, Some(key), data, &mut out) };
    ok("BCryptHash(HMAC_SHA256 pseudo)", st)?;
    Ok(out)
}

fn hmac_classic(key: &[u8], data: &[u8]) -> Result<[u8; 32], String> {
    let alg = open_alg(BCRYPT_SHA256_ALGORITHM, BCRYPT_ALG_HANDLE_HMAC_FLAG)?;
    let mut h = BCRYPT_HASH_HANDLE::default();
    // SAFETY: alg 유효, 해시 객체 NULL(함수가 잡음), 비밀 = HMAC 키.
    ok("BCryptCreateHash", unsafe { BCryptCreateHash(alg.0, &mut h, None, Some(key), 0) })?;
    let r = (|| {
        // SAFETY: h 유효.
        ok("BCryptHashData", unsafe { BCryptHashData(h, data, 0) })?;
        let mut out = [0u8; 32];
        // SAFETY: h 유효, out 32바이트(= 해시 길이).
        ok("BCryptFinishHash", unsafe { BCryptFinishHash(h, &mut out, 0) })?;
        Ok(out)
    })();
    // SAFETY: 위에서 만든 해시 핸들을 한 번 파기.
    unsafe {
        let _ = BCryptDestroyHash(h);
    }
    r
}

/// Noise 규격 §4.3 HKDF(chaining_key, input_key_material, 2).
fn noise_hkdf2(ck: &[u8], ikm: &[u8]) -> Result<([u8; 32], [u8; 32], [u8; 32]), String> {
    let temp = hmac_pseudo(ck, ikm)?;
    let o1 = hmac_pseudo(&temp, &[0x01])?;
    let mut m = o1.to_vec();
    m.push(0x02);
    let o2 = hmac_pseudo(&temp, &m)?;
    Ok((temp, o1, o2))
}

fn hmac_section(t: &mut Tally) -> Result<(), String> {
    println!("\n=== HMAC-SHA-256 (RFC 4231) ===");
    let tc2_key = unhex("4a656665");
    let tc2_data = unhex("7768617420646f2079612077616e7420666f72206e6f7468696e673f");
    let tc2 = unhex("5bdcc146bf60754e6a042426089575c75a003f089d2739839dec58b964ec3843");
    let tc6_key = vec![0xaa_u8; 131];
    let tc6_data = unhex("54657374205573696e67204c6172676572205468616e20426c6f636b2d53697a65204b6579202d2048617368204b6579204669727374");
    let tc6 = unhex("60e431591ee0b67f0d8a26aacbf5b77f8e0bc6213728c5140546040f0ee37f54");
    let p2 = hmac_pseudo(&tc2_key, &tc2_data)?;
    let c2 = hmac_classic(&tc2_key, &tc2_data)?;
    let p6 = hmac_pseudo(&tc6_key, &tc6_data)?;
    let c6 = hmac_classic(&tc6_key, &tc6_data)?;
    t.check("C-4 RFC4231 TC2 의사 핸들 BCRYPT_HMAC_SHA256_ALG_HANDLE", p2.as_slice() == tc2, &hex(&p2));
    t.check("C-4 RFC4231 TC2 HMAC 플래그 공급자", c2.as_slice() == tc2, "");
    t.check("C-4 RFC4231 TC6(131바이트 키) 의사 핸들", p6.as_slice() == tc6, &hex(&p6));
    t.check("C-4 RFC4231 TC6 HMAC 플래그 공급자", c6.as_slice() == tc6, "");

    println!("\n=== Noise HKDF vs RFC 5869 A.3 ===");
    let ikm = vec![0x0b_u8; 22];
    let prk = unhex("19ef24a32c717b167f33a91d6f648bdf96596776afdb6377ac434c1c293ccb04");
    let okm = unhex("8da4e775a563c18f715f802a063c5a31b8a11f5c5ee1879ec3454e5f3c738d2d9d201395faa4b61a96c8");
    let (temp, o1, o2) = noise_hkdf2(&[0u8; 32], &ikm)?;
    let mut cat = o1.to_vec();
    cat.extend_from_slice(&o2);
    t.check("N-1 Noise HKDF temp_key == RFC5869 PRK (ck=0^32)", temp.as_slice() == prk, "");
    t.check("N-1 Noise HKDF output1||output2 앞 42바이트 == RFC5869 OKM", &cat[..42] == okm.as_slice(), "");
    Ok(())
}

// ---------- AES-256-GCM ----------

fn gcm_section(t: &mut Tally) -> Result<(), String> {
    println!("\n=== AES-256-GCM (NIST CAVP gcmtestvectors) ===");
    let alg = open_alg(BCRYPT_AES_ALGORITHM, BCRYPT_OPEN_ALGORITHM_PROVIDER_FLAGS(0))?;
    let v = wide_bytes("ChainingModeGCM");
    // SAFETY: alg 유효, v 널 종료 UTF-16.
    ok("BCryptSetProperty(ChainingMode=GCM)", unsafe { BCryptSetProperty(BCRYPT_HANDLE::from(alg.0), BCRYPT_CHAINING_MODE, &v, 0) })?;
    let mut tl = [0u8; 12];
    let mut cb = 0u32;
    // SAFETY: tl 은 BCRYPT_KEY_LENGTHS_STRUCT 크기(12) 버퍼.
    ok("BCryptGetProperty(AuthTagLength)", unsafe {
        BCryptGetProperty(BCRYPT_HANDLE::from(alg.0), BCRYPT_AUTH_TAG_LENGTH, Some(&mut tl), &mut cb, 0)
    })?;
    let lens = BCRYPT_KEY_LENGTHS_STRUCT {
        dwMinLength: u32::from_le_bytes(tl[0..4].try_into().unwrap()),
        dwMaxLength: u32::from_le_bytes(tl[4..8].try_into().unwrap()),
        dwIncrement: u32::from_le_bytes(tl[8..12].try_into().unwrap()),
    };
    println!("  AuthTagLength: min={} max={} inc={}", lens.dwMinLength, lens.dwMaxLength, lens.dwIncrement);

    let run = |key: &[u8], iv: &[u8], aad: &[u8], input: &[u8], tag_in: Option<&[u8]>| -> (NTSTATUS, Vec<u8>, Vec<u8>) {
        let mut kh = BCRYPT_KEY_HANDLE::default();
        // SAFETY: alg 유효, 키 객체 NULL(함수가 잡음 — Win7+), key 읽기.
        let st = unsafe { BCryptGenerateSymmetricKey(alg.0, &mut kh, None, key, 0) };
        if st.0 < 0 {
            return (st, vec![], vec![]);
        }
        let kh = Key(kh);
        let mut nonce = iv.to_vec();
        let mut ad = aad.to_vec();
        let mut tag = tag_in.map(|t| t.to_vec()).unwrap_or(vec![0u8; 16]);
        let info = BCRYPT_AUTHENTICATED_CIPHER_MODE_INFO {
            cbSize: std::mem::size_of::<BCRYPT_AUTHENTICATED_CIPHER_MODE_INFO>() as u32,
            dwInfoVersion: BCRYPT_AUTHENTICATED_CIPHER_MODE_INFO_VERSION,
            pbNonce: nonce.as_mut_ptr(),
            cbNonce: nonce.len() as u32,
            pbAuthData: ad.as_mut_ptr(),
            cbAuthData: ad.len() as u32,
            pbTag: tag.as_mut_ptr(),
            cbTag: tag.len() as u32,
            pbMacContext: std::ptr::null_mut(),
            cbMacContext: 0,
            cbAAD: 0,
            cbData: 0,
            dwFlags: 0,
        };
        let mut out = vec![0u8; input.len()];
        let mut got = 0u32;
        let pinfo = &info as *const _ as *const c_void;
        // SAFETY: kh 유효, info 의 포인터들은 이 블록 동안 살아 있는 Vec, IV 인자 NULL(GCM 은 info 의 nonce 사용).
        let st = unsafe {
            if tag_in.is_none() {
                BCryptEncrypt(kh.0, Some(input), Some(pinfo), None, Some(&mut out), &mut got, BCRYPT_FLAGS(0))
            } else {
                BCryptDecrypt(kh.0, Some(input), Some(pinfo), None, Some(&mut out), &mut got, BCRYPT_FLAGS(0))
            }
        };
        out.truncate(got as usize);
        (st, out, tag)
    };

    // Encrypt Count 0
    let key = unhex("92e11dcdaa866f5ce790fd24501f92509aacf4cb8b1339d50c9c1240935dd08b");
    let iv = unhex("ac93a1a6145299bde902f21a");
    let pt = unhex("2d71bcfa914e4ac045b2aa60955fad24");
    let aad = unhex("1e0889016f67601c8ebea4943bc23ad6");
    let ct = unhex("8995ae2e6df3dbf96fac7b7137bae67f");
    let tag = unhex("eca5aa77d51d4a0a14d9c51e1da474ab");
    let (st, c, tg) = run(&key, &iv, &aad, &pt, None);
    t.check("C-3 GCM 암호화 CT", st.0 >= 0 && c == ct, &format!("st={} ct={}", st_str(st), hex(&c)));
    t.check("C-3 GCM 암호화 Tag(16)", st.0 >= 0 && tg == tag, &format!("tag={}", hex(&tg)));
    let (st, p, _) = run(&key, &iv, &aad, &ct, Some(&tag));
    t.check("C-3 GCM 복호 PT", st.0 >= 0 && p == pt, &format!("st={}", st_str(st)));
    // 태그 1비트 변조
    let mut bad = tag.clone();
    bad[0] ^= 1;
    let (st, _, _) = run(&key, &iv, &aad, &ct, Some(&bad));
    t.check("C-3 태그 변조 → STATUS_AUTH_TAG_MISMATCH", st.0 == STATUS_AUTH_TAG_MISMATCH, &format!("st={}", st_str(st)));
    // Decrypt Count 2 (FAIL 기대)
    let key = unhex("9a0343f850a6427120f764789ffec6d237447b898fbf51d2182f065d3861497d");
    let iv = unhex("3deef6f453dd70d92143adcd");
    let ct = unhex("e93165935ac18e3a2845d15fe31a9286");
    let aad = unhex("dbb8226a624520863db6897017b2a4f8");
    let tag = unhex("f5fc50d18766bc3d9e16dd136d45816b");
    let (st, _, _) = run(&key, &iv, &aad, &ct, Some(&tag));
    t.check("C-3 CAVP Decrypt Count2(FAIL 벡터) → STATUS_AUTH_TAG_MISMATCH", st.0 == STATUS_AUTH_TAG_MISMATCH, &format!("st={}", st_str(st)));
    // 빈 AAD·빈 평문(Noise 의 빈 페이로드 암호화 모양) — 포인터 NULL 이 아닌 빈 버퍼로도 되는지만 확인
    let (st, c, _) = run(&[7u8; 32], &[0u8; 12], &[], &[], None);
    println!("  빈 평문·빈 AAD 암호화: st={} ct_len={}", st_str(st), c.len());
    Ok(())
}

fn gen_pair(alg: &Alg) -> Result<Key, String> {
    let mut k = BCRYPT_KEY_HANDLE::default();
    // SAFETY: alg 유효(곡선 지정 공급자), k 쓰기 자리.
    ok("BCryptGenerateKeyPair", unsafe { BCryptGenerateKeyPair(alg.0, &mut k, 255, 0) })?;
    let k = Key(k);
    // SAFETY: k 유효.
    ok("BCryptFinalizeKeyPair", unsafe { BCryptFinalizeKeyPair(k.0, 0) })?;
    Ok(k)
}

/// 2026-11-17 보강(advisor): 제품 경로 — 자기 블롭 왕복, CNG 키 쌍 두 개의 양방향 합의, 클램핑한 RFC 스칼라 재시도.
fn product_path_section(t: &mut Tally) -> Result<(), String> {
    println!("\n=== X25519 제품 경로 (자기 블롭 왕복 · 양방향 합의 · 클램핑 RFC) ===");
    let alg = open_x25519()?;
    // (1) 자기 블롭 왕복 — 내보낸 바이트 그대로 flags=0 으로 다시 가져오기
    let a = gen_pair(&alg)?;
    let a_pub = export(&a, BCRYPT_ECCPUBLIC_BLOB)?;
    let a_prv = export(&a, BCRYPT_ECCPRIVATE_BLOB)?;
    let r_pub = import(&alg, BCRYPT_ECCPUBLIC_BLOB, &a_pub, 0);
    let r_prv = import(&alg, BCRYPT_ECCPRIVATE_BLOB, &a_prv, 0);
    println!("  왕복 공개 가져오기: {}", r_pub.as_ref().map(|_| "OK".to_string()).unwrap_or_else(|s| st_str(*s)));
    println!("  왕복 개인 가져오기: {}", r_prv.as_ref().map(|_| "OK".to_string()).unwrap_or_else(|s| st_str(*s)));
    t.check("P-1 자기 공개 블롭 왕복(flags=0)", r_pub.is_ok(), "");
    t.check("P-1 자기 개인 블롭 왕복(flags=0) — DPAPI 저장 후 재가져오기 경로", r_prv.is_ok(), "");

    // (2) 키 쌍 A·B: 서로의 내보낸 공개 블롭을 가져와 양방향 합의 → 같은 원시 비밀
    let b = gen_pair(&alg)?;
    let b_pub = export(&b, BCRYPT_ECCPUBLIC_BLOB)?;
    let a_pub_k = import(&alg, BCRYPT_ECCPUBLIC_BLOB, &a_pub, 0).map_err(|s| format!("A 공개 가져오기 {}", st_str(s)))?;
    let b_pub_k = import(&alg, BCRYPT_ECCPUBLIC_BLOB, &b_pub, 0).map_err(|s| format!("B 공개 가져오기 {}", st_str(s)))?;
    let ab = agree_raw(&a, &b_pub_k)?;
    let ba = agree_raw(&b, &a_pub_k)?;
    t.check("P-2 CNG 키 A·B 양방향 원시 비밀 일치", ab == ba && ab.len() == 32, "");
    // 왕복으로 다시 가져온 개인 키도 같은 비밀을 내는가(저장 후 재사용)
    if let Ok(a2) = r_prv {
        let ab2 = agree_raw(&a2, &b_pub_k)?;
        t.check("P-2 재가져온 개인 키로도 같은 비밀", ab2 == ab, "");
    }

    // (3) 블롭 칸 순서: 내보낸 공개 X 와 개인 d 로 RFC 표기 판정 — X25519(d,9)==X 가 LE 그대로인지
    let gx = &a_pub[8..40];
    let gd = &a_prv[8 + 64..8 + 96];
    let mut nine = [0u8; 32];
    nine[0] = 9;
    // d 를 블롭 그대로(LE) 넣고 X 칸에 내보낸 X 를 그대로 넣어 기저점과 합의
    let prv_blob = ecc_blob(BCRYPT_ECDH_PRIVATE_GENERIC_MAGIC, 32, &[gx, &[0u8; 32], gd]);
    let base_blob = ecc_blob(BCRYPT_ECDH_PUBLIC_GENERIC_MAGIC, 32, &[&nine, &[0u8; 32]]);
    match (import(&alg, BCRYPT_ECCPRIVATE_BLOB, &prv_blob, 0), import(&alg, BCRYPT_ECCPUBLIC_BLOB, &base_blob, 0)) {
        (Ok(p), Ok(base)) => {
            let out = agree_raw(&p, &base)?;
            println!("  X25519(d,9) 원시 비밀 vs 블롭 X: {}", describe_match(&out, gx));
        }
        (p, base) => println!(
            "  기저점 합의용 가져오기: 개인 {} / 기저점(u=9 LE) {}",
            p.map(|_| "OK".into()).unwrap_or_else(st_str),
            base.map(|_| "OK".into()).unwrap_or_else(st_str)
        ),
    }

    // (4) RFC 7748 §6.1 — 스칼라를 직접 클램핑, 블롭 LE, X 칸 = 그 스칼라의 공개 키(LE), 결과는 두 순서 모두와 비교
    let a_sk = unhex("77076d0a7318a57d3c16c17251b26645df4c2f87ebc0992ab177fba51db92c2a");
    let a_pk = unhex("8520f0098930a754748b7ddcb43ef75a0dbf3a0d26381af4eba4a98eaa9b4e6a");
    let b_pk = unhex("de9edb7d7b7dc1b4d35b61c2ece435373f8343c85b78674dadfc7e146f882b4f");
    let k_ok = unhex("4a5d9d5ba4ce2de1728e3bf480350f25e07e21c947d19e3376f09b3c1e161742");
    let mut any = false;
    for (label, xfill) in [("X=0", vec![0u8; 32]), ("X=Alice 공개", a_pk.clone())] {
        for flags in [0u32, 0x8] {
            let prv = ecc_blob(BCRYPT_ECDH_PRIVATE_GENERIC_MAGIC, 32, &[&xfill, &[0u8; 32], &clamp(&a_sk)]);
            let pubb = ecc_blob(BCRYPT_ECDH_PUBLIC_GENERIC_MAGIC, 32, &[&b_pk, &[0u8; 32]]);
            let r = import(&alg, BCRYPT_ECCPRIVATE_BLOB, &prv, flags)
                .map_err(|s| format!("개인 {}", st_str(s)))
                .and_then(|p| import(&alg, BCRYPT_ECCPUBLIC_BLOB, &pubb, flags).map(|q| (p, q)).map_err(|s| format!("공개 {}", st_str(s))))
                .and_then(|(p, q)| agree_raw(&p, &q));
            match r {
                Ok(out) => {
                    let m = describe_match(&out, &k_ok);
                    any |= m != "불일치";
                    println!("  RFC §6.1 클램핑 a, 블롭 LE, {label}, flags=0x{flags:x}: K {m}");
                }
                Err(e) => println!("  RFC §6.1 클램핑 a, 블롭 LE, {label}, flags=0x{flags:x}: {e}"),
            }
        }
    }
    t.check("P-3 RFC7748 §6.1 K 재현(클램핑 스칼라·LE 블롭, 어느 바이트 순서로든)", any, "");
    Ok(())
}

fn main() {
    let mut t = Tally { pass: 0, fail: 0 };
    for (name, r) in [
        ("x25519-product", product_path_section(&mut t)),
        ("x25519", x25519_section(&mut t)),
        ("hmac", hmac_section(&mut t)),
        ("gcm", gcm_section(&mut t)),
    ] {
        if let Err(e) = r {
            t.fail += 1;
            println!("[FAIL] {name} 단계 중단: {e}");
        }
    }
    p256_probe();
    println!("\n합계: PASS {} / FAIL {}", t.pass, t.fail);
    std::process::exit(if t.fail == 0 { 0 } else { 1 });
}
