//! R5-T3 Noise 상태 기계 바이트 단위 시험 (PAIRING-SPEC §2.3·§3.3·§6.8 C-3·§7.1, MASTERPLAN-R5 R-19·R-27, T10 점검 3·5).
//!
//! 공개 벡터: `tests/fixtures/noise/` — cacophony(Unlicense)·snow(Apache-2.0 OR MIT) 의 `Noise_XX_25519_AESGCM_SHA256`·
//! `Noise_IK_25519_AESGCM_SHA256` 항목(출처·커밋·라이선스는 그 폴더 README). 형식(noise_wiki Test-vectors): "The messages array
//! describes a conversation alternating between the initiator and responder, starting with the initiator. No distinction is
//! made between when the handshake begins and when it is complete."
//! RFC 5869 A.3 은 R5-T0 탐침이 대조한 값. 시험은 파일·폴더를 만들지 않는다(벡터는 `include_str!`).

use pcdeck_core::json::{self, Value};
use pcdeck_core::peers::crypto::cng::X25519KeyPair;
use pcdeck_core::peers::crypto::noise::{
    self, HandshakeState, NoiseError, PROLOGUE_LINK, PROLOGUE_PAIR, PROTOCOL_IK, PROTOCOL_XX, Pattern, Role,
};

const CACOPHONY: &str = include_str!("fixtures/noise/cacophony_xx_ik.json");
const SNOW: &str = include_str!("fixtures/noise/snow_xx_ik.json");

fn unhex(s: &str) -> Vec<u8> {
    assert!(s.len() % 2 == 0);
    (0..s.len()).step_by(2).map(|i| u8::from_str_radix(&s[i..i + 2], 16).unwrap()).collect()
}

fn h32(s: &str) -> [u8; 32] {
    unhex(s).try_into().unwrap()
}

fn hex(b: &[u8]) -> String {
    b.iter().map(|x| format!("{x:02x}")).collect()
}

fn field<'a>(v: &'a Value, k: &str) -> Option<&'a str> {
    v.get(k).and_then(|x| x.as_str())
}

/// 벡터 하나를 두 역할로 재생하고 모든 메시지 바이트·페이로드·(있으면) 핸드셰이크 해시를 대조한다. 반환 = 대조한 메시지 수.
fn replay(v: &Value) -> usize {
    let name = field(v, "protocol_name").unwrap();
    let pattern = match name.as_bytes() {
        n if n == PROTOCOL_XX => Pattern::Xx,
        n if n == PROTOCOL_IK => Pattern::Ik,
        _ => panic!("예상 밖 프로토콜 {name}"),
    };
    let init_s = X25519KeyPair::test_vector_from_scalar(&h32(field(v, "init_static").unwrap())).unwrap();
    let resp_s = X25519KeyPair::test_vector_from_scalar(&h32(field(v, "resp_static").unwrap())).unwrap();
    let init_e = X25519KeyPair::test_vector_from_scalar(&h32(field(v, "init_ephemeral").unwrap())).unwrap();
    let resp_e = X25519KeyPair::test_vector_from_scalar(&h32(field(v, "resp_ephemeral").unwrap())).unwrap();
    let init_rs = field(v, "init_remote_static").map(h32);
    if pattern == Pattern::Ik {
        assert_eq!(init_rs.as_ref(), Some(resp_s.public_key()), "{name}: init_remote_static = X25519(resp_static, 9)");
    }
    for k in ["init_psks", "resp_psks"] {
        if let Some(p) = v.get(k) {
            assert!(p.as_array().unwrap().is_empty(), "psk 없는 벡터만");
        }
    }
    let mut init = HandshakeState::test_vector_new(
        pattern,
        Role::Initiator,
        &unhex(field(v, "init_prologue").unwrap()),
        &init_s,
        init_e,
        init_rs,
    )
    .unwrap();
    let mut resp = HandshakeState::test_vector_new(
        pattern,
        Role::Responder,
        &unhex(field(v, "resp_prologue").unwrap()),
        &resp_s,
        resp_e,
        None,
    )
    .unwrap();
    let msgs = v.get("messages").unwrap().as_array().unwrap();
    let hs_len = match pattern {
        Pattern::Xx => 3,
        Pattern::Ik => 2,
    };
    assert!(msgs.len() > hs_len, "{name}: 전송 메시지가 있어야 한다");
    for (i, m) in msgs.iter().take(hs_len).enumerate() {
        let payload = unhex(field(m, "payload").unwrap());
        let expect = field(m, "ciphertext").unwrap();
        let (w, r) = if i % 2 == 0 { (&mut init, &mut resp) } else { (&mut resp, &mut init) };
        assert!(w.is_my_turn() && !r.is_my_turn());
        let ct = w.write_message(&payload).unwrap();
        assert_eq!(hex(&ct), expect, "{name}: 핸드셰이크 메시지 {i}");
        assert_eq!(r.read_message(&ct).unwrap(), payload, "{name}: 핸드셰이크 메시지 {i} 페이로드");
    }
    assert!(init.is_finished() && resp.is_finished());
    assert_eq!(init.remote_static(), Some(resp_s.public_key()));
    assert_eq!(resp.remote_static(), Some(init_s.public_key()));
    let mut ti = init.into_transport().unwrap();
    let mut tr = resp.into_transport().unwrap();
    assert_eq!(ti.handshake_hash(), tr.handshake_hash());
    if let Some(hh) = field(v, "handshake_hash") {
        // GetHandshakeHash 시점 = Split 뒤(사양 §3.3 체크포인트 3).
        assert_eq!(hex(ti.handshake_hash()), hh, "{name}: handshake_hash");
    }
    for (i, m) in msgs.iter().enumerate().skip(hs_len) {
        let payload = unhex(field(m, "payload").unwrap());
        let expect = field(m, "ciphertext").unwrap();
        let (w, r) = if i % 2 == 0 { (&mut ti, &mut tr) } else { (&mut tr, &mut ti) };
        let ct = w.encrypt(&payload).unwrap();
        assert_eq!(hex(&ct), expect, "{name}: 전송 메시지 {i}");
        assert_eq!(r.decrypt(&ct).unwrap(), payload, "{name}: 전송 메시지 {i} 페이로드");
    }
    msgs.len()
}

fn vectors(src: &str) -> Vec<Value> {
    let doc = json::parse(src).unwrap();
    doc.get("vectors").unwrap().as_array().unwrap().clone()
}

#[test]
fn cacophony_xx_and_ik_vectors() {
    let vs = vectors(CACOPHONY);
    assert_eq!(vs.len(), 2);
    let mut names = Vec::new();
    for v in &vs {
        assert!(field(v, "handshake_hash").is_some());
        let n = replay(v);
        names.push((field(v, "protocol_name").unwrap().to_string(), n));
    }
    assert_eq!(
        names,
        vec![("Noise_XX_25519_AESGCM_SHA256".to_string(), 6), ("Noise_IK_25519_AESGCM_SHA256".to_string(), 6)]
    );
}

#[test]
fn snow_xx_and_ik_vectors() {
    let vs = vectors(SNOW);
    assert_eq!(vs.len(), 2);
    let counts: Vec<usize> = vs.iter().map(replay).collect();
    assert_eq!(counts, vec![5, 4]);
}

#[test]
fn rfc5869_a3_matches_noise_hkdf() {
    // RFC 5869 A.3: Hash = SHA-256, IKM = 0x0b × 22, salt = 빈 값(= HashLen 개의 0), info = 빈 값, L = 42.
    // Noise HKDF = salt 자리에 chaining_key, info 길이 0 (규격 §4.3) → output1 ‖ output2 의 앞 42바이트 = OKM.
    let (o1, o2) = noise::hkdf2(&[0u8; 32], &[0x0b; 22]).unwrap();
    let mut okm = o1.expose().to_vec();
    okm.extend_from_slice(o2.expose());
    assert_eq!(
        hex(&okm[..42]),
        "8da4e775a563c18f715f802a063c5a31b8a11f5c5ee1879ec3454e5f3c738d2d9d201395faa4b61a96c8"
    );
}

#[test]
fn prologue_bytes_match_spec_2_3() {
    // 사양 §2.3 표의 16진(공백 그대로 옮김).
    let pair = "50 43 44 4b 01 50 70 63 64 65 63 6b 2f 31 2f 70 61 69 72 2f 70 61 73 73 6b 65 79";
    let link = "50 43 44 4b 01 4c 70 63 64 65 63 6b 2f 31 2f 6c 69 6e 6b";
    assert_eq!(hex(PROLOGUE_PAIR), pair.replace(' ', ""));
    assert_eq!(hex(PROLOGUE_LINK), link.replace(' ', ""));
    assert_eq!(PROLOGUE_PAIR.len(), 27);
    assert_eq!(PROLOGUE_LINK.len(), 19);
}

// ---------- 자기 상호 운용 ----------

fn run_xx(si: &X25519KeyPair, sr: &X25519KeyPair) -> (noise::Transport, noise::Transport) {
    let mut init = HandshakeState::new(Pattern::Xx, Role::Initiator, PROLOGUE_PAIR, si, None).unwrap();
    let mut resp = HandshakeState::new(Pattern::Xx, Role::Responder, PROLOGUE_PAIR, sr, None).unwrap();
    let m1 = init.write_message(b"").unwrap();
    assert_eq!(m1.len(), 32, "XX 1 = e + 빈 페이로드(키 없음 → 태그 없음)");
    resp.read_message(&m1).unwrap();
    let m2 = resp.write_message(b"{\"proto\":1}").unwrap();
    assert_eq!(m2.len(), 32 + 48 + 11 + 16);
    assert_eq!(init.read_message(&m2).unwrap(), b"{\"proto\":1}");
    let m3 = init.write_message(b"x").unwrap();
    assert_eq!(resp.read_message(&m3).unwrap(), b"x");
    (init.into_transport().unwrap(), resp.into_transport().unwrap())
}

#[test]
fn xx_self_interop_split_direction_and_hash() {
    let si = X25519KeyPair::generate().unwrap();
    let sr = X25519KeyPair::generate().unwrap();
    let (mut ti, mut tr) = run_xx(&si, &sr);
    assert_eq!(ti.handshake_hash(), tr.handshake_hash());
    assert_eq!(ti.remote_static(), sr.public_key());
    assert_eq!(tr.remote_static(), si.public_key());
    // 방향: 개시자의 보내기 = 응답자의 받기(첫 CipherState). 개시자 자신의 받기로는 풀리지 않는다(반사 방어).
    let c = ti.encrypt(b"i->r").unwrap();
    assert_eq!(tr.decrypt(&c).unwrap(), b"i->r");
    let c2 = ti.encrypt(b"i->r 2").unwrap();
    assert_eq!(ti.decrypt(&c2).unwrap_err(), NoiseError::Decrypt, "자기 메시지 반사");
    assert_eq!(tr.decrypt(&c2).unwrap(), b"i->r 2");
    let back = tr.encrypt(b"r->i").unwrap();
    assert_eq!(ti.decrypt(&back).unwrap(), b"r->i");
    // 재전송(같은 암호문 두 번) → 논스가 앞으로 가 있으므로 실패, 실패해도 받기 논스는 그대로.
    let n = ti.recv_nonce();
    assert_eq!(ti.decrypt(&back).unwrap_err(), NoiseError::Decrypt);
    assert_eq!(ti.recv_nonce(), n);
}

#[test]
fn ik_self_interop_and_remote_static_after_first_message() {
    let si = X25519KeyPair::generate().unwrap();
    let sr = X25519KeyPair::generate().unwrap();
    let mut init = HandshakeState::new(Pattern::Ik, Role::Initiator, PROLOGUE_LINK, &si, Some(*sr.public_key())).unwrap();
    let mut resp = HandshakeState::new(Pattern::Ik, Role::Responder, PROLOGUE_LINK, &sr, None).unwrap();
    let m1 = init.write_message(b"{\"proto\":1}").unwrap();
    assert!(resp.remote_static().is_none());
    assert_eq!(resp.read_message(&m1).unwrap(), b"{\"proto\":1}");
    // 사양 §7.1 ②: IK 1 을 읽은 뒤 상대 정적 키로 devices 를 찾는다.
    assert_eq!(resp.remote_static(), Some(si.public_key()));
    let m2 = resp.write_message(b"{\"proto\":1}").unwrap();
    init.read_message(&m2).unwrap();
    let mut ti = init.into_transport().unwrap();
    let mut tr = resp.into_transport().unwrap();
    assert_eq!(ti.handshake_hash(), tr.handshake_hash());
    let c = ti.encrypt(b"req").unwrap();
    assert_eq!(tr.decrypt(&c).unwrap(), b"req");
}

#[test]
fn ik_wrong_responder_key_fails() {
    // 개시자가 다른 응답자 키를 안다고 믿으면 1번째 메시지에서 실패(복호).
    let si = X25519KeyPair::generate().unwrap();
    let sr = X25519KeyPair::generate().unwrap();
    let other = X25519KeyPair::generate().unwrap();
    let mut init = HandshakeState::new(Pattern::Ik, Role::Initiator, PROLOGUE_LINK, &si, Some(*other.public_key())).unwrap();
    let mut resp = HandshakeState::new(Pattern::Ik, Role::Responder, PROLOGUE_LINK, &sr, None).unwrap();
    let m1 = init.write_message(b"").unwrap();
    assert_eq!(resp.read_message(&m1).unwrap_err(), NoiseError::Decrypt);
}

#[test]
fn prologue_mismatch_fails_and_cross_protocol_fails() {
    let si = X25519KeyPair::generate().unwrap();
    let sr = X25519KeyPair::generate().unwrap();
    let mut init = HandshakeState::new(Pattern::Xx, Role::Initiator, PROLOGUE_PAIR, &si, None).unwrap();
    let mut resp = HandshakeState::new(Pattern::Xx, Role::Responder, b"PCDK\x01Ppcdeck/1/pair/numeric", &sr, None).unwrap();
    let m1 = init.write_message(b"").unwrap();
    resp.read_message(&m1).unwrap();
    let m2 = resp.write_message(b"").unwrap();
    assert_eq!(init.read_message(&m2).unwrap_err(), NoiseError::Decrypt, "프롤로그가 다르면 2번째 메시지 복호 실패(규격 §6)");
    // 연결 프롤로그를 쓴 XX 도 페어링 XX 와 섞이지 않는다.
    let mut init = HandshakeState::new(Pattern::Xx, Role::Initiator, PROLOGUE_PAIR, &si, None).unwrap();
    let mut resp = HandshakeState::new(Pattern::Xx, Role::Responder, PROLOGUE_LINK, &sr, None).unwrap();
    let m1 = init.write_message(b"").unwrap();
    resp.read_message(&m1).unwrap();
    let m2 = resp.write_message(b"").unwrap();
    assert_eq!(init.read_message(&m2).unwrap_err(), NoiseError::Decrypt);
}

#[test]
fn tamper_any_byte_of_message2_fails() {
    let si = X25519KeyPair::generate().unwrap();
    let sr = X25519KeyPair::generate().unwrap();
    let mut probe_len = 0;
    for pos in [0usize, 31, 32, 60, 79, 80, 95] {
        let mut init = HandshakeState::new(Pattern::Xx, Role::Initiator, PROLOGUE_PAIR, &si, None).unwrap();
        let mut resp = HandshakeState::new(Pattern::Xx, Role::Responder, PROLOGUE_PAIR, &sr, None).unwrap();
        let m1 = init.write_message(b"").unwrap();
        resp.read_message(&m1).unwrap();
        let mut m2 = resp.write_message(b"").unwrap();
        probe_len = m2.len();
        m2[pos] ^= 0x01;
        let e = init.read_message(&m2).unwrap_err();
        // e 바이트를 바꾸면 DH 가 달라져 복호 실패, 또는 그 값이 곡선 밖이면 가져오기 거부. 어느 쪽이든 실패.
        assert!(matches!(e, NoiseError::Decrypt | NoiseError::PeerKeyRejected), "{pos} → {e:?}");
        assert_eq!(init.read_message(&m2).unwrap_err(), NoiseError::Poisoned);
    }
    assert_eq!(probe_len, 96);
}

#[test]
fn order_misuse_is_rejected() {
    let si = X25519KeyPair::generate().unwrap();
    let sr = X25519KeyPair::generate().unwrap();
    let mut init = HandshakeState::new(Pattern::Xx, Role::Initiator, PROLOGUE_PAIR, &si, None).unwrap();
    let mut resp = HandshakeState::new(Pattern::Xx, Role::Responder, PROLOGUE_PAIR, &sr, None).unwrap();
    assert_eq!(resp.write_message(b"").unwrap_err(), NoiseError::OutOfOrder, "응답자가 먼저 쓰기");
    // 차례 검사 오류는 호출 오류라 상태를 건드리지 않는다(아래에서 같은 상태로 계속 진행) — DH·복호 오류만 상태를 버린다.
    let m1 = init.write_message(b"").unwrap();
    assert_eq!(init.write_message(b"").unwrap_err(), NoiseError::OutOfOrder, "두 번 연달아 쓰기");
    resp.read_message(&m1).unwrap();
    assert_eq!(resp.read_message(&m1).unwrap_err(), NoiseError::OutOfOrder, "자기 차례가 아닌데 읽기");
    let m2 = resp.write_message(b"").unwrap();
    init.read_message(&m2).unwrap();
    // 끝나기 전 into_transport.
    let resp2 = HandshakeState::new(Pattern::Xx, Role::Responder, PROLOGUE_PAIR, &sr, None).unwrap();
    assert_eq!(resp2.into_transport().unwrap_err(), NoiseError::OutOfOrder);
    // 짧은 메시지.
    let mut r3 = HandshakeState::new(Pattern::Xx, Role::Responder, PROLOGUE_PAIR, &sr, None).unwrap();
    assert_eq!(r3.read_message(&[0u8; 31]).unwrap_err(), NoiseError::BadLength);
    // 65535 초과.
    let mut r4 = HandshakeState::new(Pattern::Xx, Role::Responder, PROLOGUE_PAIR, &sr, None).unwrap();
    assert_eq!(r4.read_message(&vec![9u8; 65536]).unwrap_err(), NoiseError::BadLength);
    // rs 를 줄 수 없는 자리.
    assert_eq!(
        HandshakeState::new(Pattern::Xx, Role::Initiator, PROLOGUE_PAIR, &si, Some(*sr.public_key())).unwrap_err(),
        NoiseError::OutOfOrder
    );
    assert_eq!(HandshakeState::new(Pattern::Ik, Role::Initiator, PROLOGUE_LINK, &si, None).unwrap_err(), NoiseError::MissingKey);
}

#[test]
fn transport_size_limit() {
    let si = X25519KeyPair::generate().unwrap();
    let sr = X25519KeyPair::generate().unwrap();
    let (mut ti, mut tr) = run_xx(&si, &sr);
    assert_eq!(ti.encrypt(&vec![0u8; 65520]).unwrap_err(), NoiseError::BadLength);
    let ok = ti.encrypt(&vec![0u8; 65519]).unwrap();
    assert_eq!(ok.len(), 65535);
    assert_eq!(tr.decrypt(&ok).unwrap().len(), 65519);
}

// ---------- DH 검사 (S-08) · 정규 표현 (C-3) — R-19 · R-27 ----------

fn blocklist() -> Vec<[u8; 32]> {
    // cr.yp.to/ecdh.html 12값 — peers_crypto_cng.rs 의 같은 표(그쪽에서 원문 10진·libsodium 바이트와 대조).
    let p = h32("edffffffffffffffffffffffffffffffffffffffffffffffffffffffffffff7f");
    let o8a = h32("e0eb7a7c3b41b8ae1656e3faf19fc46ada098deb9c32b1fd866205165f49b800");
    let o8b = h32("5f9c95bca3508c24b1d0b1559c83ef5b04445cc4581c8e86d8224eddd09f1157");
    let add = |a: &[u8; 32], b: &[u8; 32]| {
        let mut o = [0u8; 32];
        let mut c = 0u16;
        for i in 0..32 {
            let s = a[i] as u16 + b[i] as u16 + c;
            o[i] = s as u8;
            c = s >> 8;
        }
        o
    };
    let small = |v: u8| {
        let mut x = [0u8; 32];
        x[0] = v;
        x
    };
    let mut pm1 = p;
    pm1[0] -= 1;
    let two_p = add(&p, &p);
    let mut two_pm1 = two_p;
    two_pm1[0] -= 1;
    vec![small(0), small(1), o8a, o8b, pm1, p, add(&p, &small(1)), add(&p, &o8a), add(&p, &o8b), two_pm1, two_p, add(&two_p, &small(1))]
}

fn non_canonical() -> Vec<[u8; 32]> {
    let mut v: Vec<[u8; 32]> = (0u8..19)
        .map(|k| {
            let mut x = h32("edffffffffffffffffffffffffffffffffffffffffffffffffffffffffffff7f");
            x[0] += k;
            x
        })
        .collect();
    // 최상위 비트만 다른 정직한 키.
    let mut honest = *X25519KeyPair::generate().unwrap().public_key();
    honest[31] |= 0x80;
    v.push(honest);
    v
}

/// XX 1번째 메시지의 `e` 자리에 값을 넣고 응답자가 읽고(→ 2번째를 쓰며 DH) 실패하는지.
fn inject_xx_ephemeral(u: &[u8; 32]) -> NoiseError {
    let sr = X25519KeyPair::generate().unwrap();
    let mut resp = HandshakeState::new(Pattern::Xx, Role::Responder, PROLOGUE_PAIR, &sr, None).unwrap();
    match resp.read_message(u) {
        Err(e) => {
            assert_eq!(resp.write_message(b"").unwrap_err(), NoiseError::Poisoned);
            e
        }
        Ok(_) => {
            let e = resp.write_message(b"").unwrap_err();
            assert!(resp.into_transport().is_err());
            e
        }
    }
}

/// IK 1번째 메시지의 `e` 자리에 값을 넣는다 — 응답자는 읽는 중에 `es`(DH(s, re))를 계산한다.
fn inject_ik_ephemeral(u: &[u8; 32]) -> NoiseError {
    let si = X25519KeyPair::generate().unwrap();
    let sr = X25519KeyPair::generate().unwrap();
    let mut init = HandshakeState::new(Pattern::Ik, Role::Initiator, PROLOGUE_LINK, &si, Some(*sr.public_key())).unwrap();
    let mut m1 = init.write_message(b"").unwrap();
    m1[..32].copy_from_slice(u);
    let mut resp = HandshakeState::new(Pattern::Ik, Role::Responder, PROLOGUE_LINK, &sr, None).unwrap();
    let e = resp.read_message(&m1).unwrap_err();
    assert!(resp.remote_static().is_none(), "실패한 메시지의 정적 키를 남기지 않는다");
    e
}

/// IK 개시자가 미리 아는 응답자 정적 키(`rs`)로 값을 넣는다 — 초기화 또는 1번째 메시지(`es`)에서 실패해야 한다.
fn inject_ik_static(u: &[u8; 32]) -> NoiseError {
    let si = X25519KeyPair::generate().unwrap();
    match HandshakeState::new(Pattern::Ik, Role::Initiator, PROLOGUE_LINK, &si, Some(*u)) {
        Err(e) => e,
        Ok(mut init) => init.write_message(b"").unwrap_err(),
    }
}

#[test]
fn r19_blocklist_all_12_fail_in_every_slot() {
    for u in blocklist() {
        let canonical = noise::is_canonical_public(&u);
        for (slot, e) in [("XX e", inject_xx_ephemeral(&u)), ("IK e", inject_ik_ephemeral(&u)), ("IK rs", inject_ik_static(&u))] {
            if canonical {
                // 정규 표현 낮은 차수(0·1·order 8·p−1) → CNG 가져오기 거부(실측) 또는 전부 0.
                assert!(matches!(e, NoiseError::PeerKeyRejected | NoiseError::DhAllZero), "{slot} {} → {e:?}", hex(&u));
            } else {
                assert_eq!(e, NoiseError::NonCanonicalKey, "{slot} {}", hex(&u));
            }
        }
    }
    // (XX 의 복호한 정적 키 자리는 noise.rs 단위 시험 decrypted_remote_static_is_checked_blocklist_and_self 가 본다.)
}

#[test]
fn c3_non_canonical_keys_fail_in_noise_layer() {
    for u in non_canonical() {
        assert_eq!(inject_xx_ephemeral(&u), NoiseError::NonCanonicalKey, "{}", hex(&u));
        assert_eq!(inject_ik_ephemeral(&u), NoiseError::NonCanonicalKey);
        assert_eq!(inject_ik_static(&u), NoiseError::NonCanonicalKey);
    }
}

#[test]
fn r27_self_static_key_fails() {
    // 상대 정적 키 = 자기 정적 키(자기 자신과 페어링): 같은 키 쌍으로 양쪽을 돌리면 개시자가 2번째 메시지에서 거부.
    let s = X25519KeyPair::generate().unwrap();
    let mut init = HandshakeState::new(Pattern::Xx, Role::Initiator, PROLOGUE_PAIR, &s, None).unwrap();
    let mut resp = HandshakeState::new(Pattern::Xx, Role::Responder, PROLOGUE_PAIR, &s, None).unwrap();
    let m1 = init.write_message(b"").unwrap();
    resp.read_message(&m1).unwrap();
    let m2 = resp.write_message(b"").unwrap();
    assert_eq!(init.read_message(&m2).unwrap_err(), NoiseError::SelfKey);
    // IK: 자기 키를 상대로 두고 시작.
    assert_eq!(
        HandshakeState::new(Pattern::Ik, Role::Initiator, PROLOGUE_LINK, &s, Some(*s.public_key())).unwrap_err(),
        NoiseError::SelfKey
    );
    // (IK 응답자가 복호한 개시자 정적 키 = 자기 키 인 경우는 정직한 개시자로 만들 수 없다 — 개시자가 같은 키를 상대로 두면 위처럼
    // 초기화에서 멈춘다. 응답자 쪽 비교는 XX 와 같은 함수(check_remote)이고, 복호 경로 위조 시험은 noise.rs 단위 시험이 한다.)
}

#[test]
fn r27_reflected_ephemeral_fails() {
    // 상대 임시 키 = 자기 임시 키(반사): 개시자의 e 를 그대로 되돌려 보낸다.
    let si = X25519KeyPair::generate().unwrap();
    let mut init = HandshakeState::new(Pattern::Xx, Role::Initiator, PROLOGUE_PAIR, &si, None).unwrap();
    let m1 = init.write_message(b"").unwrap();
    let mut m2 = m1[..32].to_vec();
    m2.extend_from_slice(&[0u8; 64]);
    assert_eq!(init.read_message(&m2).unwrap_err(), NoiseError::SelfKey);
    assert_eq!(init.read_message(&m2).unwrap_err(), NoiseError::Poisoned);
}

#[test]
fn debug_output_has_no_key_material() {
    let si = X25519KeyPair::generate().unwrap();
    let sr = X25519KeyPair::generate().unwrap();
    let hs = HandshakeState::new(Pattern::Xx, Role::Initiator, PROLOGUE_PAIR, &si, None).unwrap();
    let (ti, _) = run_xx(&si, &sr);
    let s = format!("{hs:?} {ti:?} {si:?}");
    assert!(!s.contains(&hex(&si.public_key()[..6])), "{s}");
    assert!(!s.contains(&hex(&ti.handshake_hash()[..6])), "{s}");
}
