//! Noise 프로토콜 프레임워크 rev 34 §5 상태 기계 — `Noise_XX_25519_AESGCM_SHA256`·`Noise_IK_25519_AESGCM_SHA256` 두 패턴만
//! (PAIRING-SPEC §2.2·§2.3·§3.3·§6.8·§7.1).
//!
//! 규격 원문 대조(noiseprotocol.org/noise.html Revision 34, 2018-07-11 — 2026-11-17 이 회차에 다시 받아 §4.3·§5.1~§5.3·§7.5·
//! §12.4 문구를 코드와 한 줄씩 맞춤. DOC-ORACLE N-1a~N-1j 와 같은 판):
//! - §5.1 CipherState: "n: An 8-byte (64-bit) unsigned integer nonce." / "The maximum n value (2^64-1) is reserved for
//!   other use. If incrementing n results in 2^64-1, then any further EncryptWithAd() or DecryptWithAd() calls will signal
//!   an error" / DecryptWithAd: "If an authentication failure occurs in DECRYPT() then n is not incremented".
//! - §12.4 AESGCM: "The 96-bit nonce is formed by encoding 32 bits of zeros followed by big-endian encoding of n."
//! - §5.2 SymmetricState: InitializeSymmetric "If protocol_name is less than or equal to HASHLEN bytes in length, sets h
//!   equal to protocol_name with zero bytes appended" — 두 이름은 각 28바이트라 **해시하지 않는다**(사양 §3.3 체크포인트 1).
//!   MixKey "Sets ck, temp_k = HKDF(ck, input_key_material, 2)", MixHash "h = HASH(h || data)", Split "temp_k1, temp_k2 =
//!   HKDF(ck, zerolen, 2)" — 첫째 = 개시자→응답자(체크포인트 2). GetHandshakeHash 는 Split 뒤에만(체크포인트 3 — 이 파일은
//!   [`Transport::handshake_hash`] 로만 내준다).
//! - §4.3 HKDF: temp_key = HMAC(ck, ikm), output1 = HMAC(temp_key, 0x01), output2 = HMAC(temp_key, output1 ‖ 0x02).
//! - §5.3 HandshakeState 토큰 처리(e·s·ee·es·se·ss)와 §7.5 패턴: XX = `-> e` / `<- e, ee, s, es` / `-> s, se`,
//!   IK = `<- s` / `...` / `-> e, es, s, ss` / `<- e, ee, se`. §5: "If any error is signaled by the DECRYPT() or DH()
//!   functions then the handshake has failed and the HandshakeState is deleted." → 오류가 한 번 나면 이 상태는 다시 쓸 수
//!   없다([`NoiseError::Poisoned`]).
//! - §3: "All Noise messages are less than or equal to 65535 bytes in length."
//!
//! **DH 결과 검사**(사양 §3.3 S-08 + §6.8 C-3 — 이 계층에서 한다, CNG 래퍼에는 없다):
//! 1. CNG 공개 키 가져오기 오류 = DH 오류 = 핸드셰이크 실패.
//! 2. 모든 DH 결과(`ee`·`es`·`se`·`ss`)가 32바이트 전부 0 이면 실패 — 상수 시간(OR 누적 후 한 번 비교).
//! 3. 상대 정적 키 = 자기 정적 키, 상대 임시 키 = 자기 임시 키 → 실패(자기 자신과의 페어링·반사).
//! 5. (C-3) 상대가 보낸 정적·임시 공개 키는 **정규 표현만**: 리틀 엔디언 정수로 최상위 비트 0 이고 u < 2^255−19.
//!    검사 시점 = `re` 를 받자마자(MixHash 전), `rs` 를 복호한 직후, IK 개시자가 미리 아는 `rs` 는 초기화 때.
//!    공개 값이라 상수 시간일 필요는 없다(SECURITY-REVIEW-1b S-03 행 "정렬 비교는 공개 값").
//!
//! 오류의 종류([`NoiseError`])는 시험·기록용이다. 연결을 닫는 쪽(T5·T6)은 종류와 관계없이 조용히 닫는다(사양 §7.1).

use super::cng::{AesGcmKey, GCM_NONCE_LEN, GCM_TAG_LEN, X25519_LEN, X25519KeyPair};
use super::{CryptoError, Secret32, cng, is_all_zero_ct};

/// 페어링 프로토콜 이름(28바이트).
pub const PROTOCOL_XX: &[u8] = b"Noise_XX_25519_AESGCM_SHA256";
/// 연결 프로토콜 이름(28바이트).
pub const PROTOCOL_IK: &[u8] = b"Noise_IK_25519_AESGCM_SHA256";
/// 페어링 프롤로그 = 머리말 `PCDK`·`0x01`·`0x50` ‖ `pcdeck/1/pair/passkey`(사양 §2.3, 합 27바이트).
pub const PROLOGUE_PAIR: &[u8; 27] = b"PCDK\x01Ppcdeck/1/pair/passkey";
/// 연결 프롤로그 = 머리말 `PCDK`·`0x01`·`0x4C` ‖ `pcdeck/1/link`(사양 §2.3, 합 19바이트).
pub const PROLOGUE_LINK: &[u8; 19] = b"PCDK\x01Lpcdeck/1/link";
/// Noise 메시지 최대 길이(규격 §3).
pub const MAX_MESSAGE_LEN: usize = 65535;
/// HASHLEN(SHA-256).
pub const HASH_LEN: usize = 32;

/// 핸드셰이크 패턴 — 이 두 개뿐이다.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Pattern {
    /// 페어링(`Noise_XX_25519_AESGCM_SHA256`).
    Xx,
    /// 연결(`Noise_IK_25519_AESGCM_SHA256`).
    Ik,
}

impl Pattern {
    pub fn protocol_name(self) -> &'static [u8] {
        match self {
            Pattern::Xx => PROTOCOL_XX,
            Pattern::Ik => PROTOCOL_IK,
        }
    }

    fn messages(self) -> &'static [&'static [Token]] {
        use Token::*;
        match self {
            Pattern::Xx => &[&[E], &[E, Ee, S, Es], &[S, Se]],
            Pattern::Ik => &[&[E, Es, S, Ss], &[E, Ee, Se]],
        }
    }
}

/// 역할.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Role {
    Initiator,
    Responder,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Token {
    E,
    S,
    Ee,
    Es,
    Se,
    Ss,
}

/// 핸드셰이크·전송 오류. 값(키·평문)을 담지 않는다.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum NoiseError {
    /// AEAD 복호 실패(변조·다른 키·프롤로그 불일치 등).
    Decrypt,
    /// CNG 가 상대 공개 키 가져오기를 거부(S-08 ①).
    PeerKeyRejected,
    /// DH 결과 32바이트 전부 0(S-08 ②).
    DhAllZero,
    /// 상대 키가 자기 키와 같다(S-08 ③).
    SelfKey,
    /// 상대 공개 키가 정규 표현이 아니다 — 최상위 비트 1 또는 u ≥ 2^255−19(C-3).
    NonCanonicalKey,
    /// 메시지 길이가 틀렸다(짧음·남음·65535 초과).
    BadLength,
    /// 순서 위반(내 차례가 아님·이미 끝남).
    OutOfOrder,
    /// 필요한 키가 없다(IK 개시자의 상대 정적 키 등 — 호출 설정 오류).
    MissingKey,
    /// 논스 고갈(2^64−1 예약 — 규격 §5.1).
    NonceExhausted,
    /// 앞서 오류가 나서 이 상태는 더 쓸 수 없다(규격 §5 "the HandshakeState is deleted").
    Poisoned,
    /// 그 밖의 CNG 오류.
    Crypto(CryptoError),
}

impl std::fmt::Display for NoiseError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "Noise error: {self:?}")
    }
}

impl std::error::Error for NoiseError {}

impl From<CryptoError> for NoiseError {
    fn from(e: CryptoError) -> NoiseError {
        match e {
            CryptoError::AuthFailed => NoiseError::Decrypt,
            CryptoError::PeerKeyRejected { .. } => NoiseError::PeerKeyRejected,
            other => NoiseError::Crypto(other),
        }
    }
}

// ---------- HKDF (규격 §4.3) ----------

/// Noise `HKDF(chaining_key, input_key_material, 2)` → (output1, output2). 정보 문자열 입력은 없다(길이 0 고정 — 사양 §3.3).
pub fn hkdf2(chaining_key: &[u8], ikm: &[u8]) -> Result<(Secret32, Secret32), CryptoError> {
    let temp = cng::hmac_sha256(chaining_key, &[ikm])?;
    let o1 = cng::hmac_sha256(temp.expose(), &[&[0x01]])?;
    let o2 = cng::hmac_sha256(temp.expose(), &[o1.expose(), &[0x02]])?;
    Ok((o1, o2))
}

// ---------- 정규 표현 (C-3) ----------

/// p = 2^255 − 19, 리틀 엔디언.
const FIELD_P: [u8; 32] = [
    0xed, 0xff, 0xff, 0xff, 0xff, 0xff, 0xff, 0xff, 0xff, 0xff, 0xff, 0xff, 0xff, 0xff, 0xff, 0xff, 0xff, 0xff, 0xff, 0xff,
    0xff, 0xff, 0xff, 0xff, 0xff, 0xff, 0xff, 0xff, 0xff, 0xff, 0xff, 0x7f,
];

/// 상대 공개 키가 정규 표현인가 — 32바이트를 리틀 엔디언 정수로 읽어 최상위 비트 0 이고 u < 2^255−19(사양 §6.8 C-3).
/// `devices` 저장 때(T4)도 같은 함수를 쓴다.
pub fn is_canonical_public(u: &[u8; X25519_LEN]) -> bool {
    if u[31] & 0x80 != 0 {
        return false;
    }
    // 위 바이트부터 비교: u < p ?
    for i in (0..32).rev() {
        if u[i] < FIELD_P[i] {
            return true;
        }
        if u[i] > FIELD_P[i] {
            return false;
        }
    }
    false // u == p
}

/// DH 한 번 + 전부 0 검사(S-08 ①②).
fn checked_dh(local: &X25519KeyPair, remote: &[u8; X25519_LEN]) -> Result<Secret32, NoiseError> {
    let out = local.dh(remote)?;
    check_not_all_zero(out)
}

fn check_not_all_zero(out: Secret32) -> Result<Secret32, NoiseError> {
    if is_all_zero_ct(out.expose()) { Err(NoiseError::DhAllZero) } else { Ok(out) }
}

// ---------- CipherState (§5.1) ----------

fn nonce_bytes(n: u64) -> [u8; GCM_NONCE_LEN] {
    let mut out = [0u8; GCM_NONCE_LEN];
    out[4..].copy_from_slice(&n.to_be_bytes());
    out
}

/// Noise CipherState — 키(없을 수 있음)와 논스 카운터.
pub struct CipherState {
    k: Option<AesGcmKey>,
    n: u64,
}

impl std::fmt::Debug for CipherState {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "CipherState {{ has_key: {}, n: {} }}", self.k.is_some(), self.n)
    }
}

impl CipherState {
    fn empty() -> CipherState {
        CipherState { k: None, n: 0 }
    }

    fn with_key(k: &Secret32) -> Result<CipherState, CryptoError> {
        Ok(CipherState { k: Some(AesGcmKey::new(k.expose())?), n: 0 })
    }

    pub fn has_key(&self) -> bool {
        self.k.is_some()
    }

    /// 다음에 쓸 논스 값.
    pub fn nonce(&self) -> u64 {
        self.n
    }

    pub fn encrypt_with_ad(&mut self, ad: &[u8], plaintext: &[u8]) -> Result<Vec<u8>, NoiseError> {
        let Some(k) = &self.k else { return Ok(plaintext.to_vec()) };
        if self.n == u64::MAX {
            return Err(NoiseError::NonceExhausted);
        }
        let out = k.seal(&nonce_bytes(self.n), ad, plaintext)?;
        self.n += 1;
        Ok(out)
    }

    pub fn decrypt_with_ad(&mut self, ad: &[u8], ciphertext: &[u8]) -> Result<Vec<u8>, NoiseError> {
        let Some(k) = &self.k else { return Ok(ciphertext.to_vec()) };
        if self.n == u64::MAX {
            return Err(NoiseError::NonceExhausted);
        }
        // 인증 실패면 n 을 올리지 않는다(규격 §5.1).
        let out = k.open(&nonce_bytes(self.n), ad, ciphertext)?;
        self.n += 1;
        Ok(out)
    }
}

// ---------- SymmetricState (§5.2) ----------

struct SymmetricState {
    ck: Secret32,
    h: [u8; HASH_LEN],
    cs: CipherState,
}

impl SymmetricState {
    fn initialize(protocol_name: &[u8]) -> Result<SymmetricState, CryptoError> {
        let h = if protocol_name.len() <= HASH_LEN {
            let mut h = [0u8; HASH_LEN];
            h[..protocol_name.len()].copy_from_slice(protocol_name);
            h
        } else {
            cng::sha256(&[protocol_name])?
        };
        Ok(SymmetricState { ck: Secret32::new(h), h, cs: CipherState::empty() })
    }

    fn mix_key(&mut self, ikm: &[u8]) -> Result<(), CryptoError> {
        let (ck, temp_k) = hkdf2(self.ck.expose(), ikm)?;
        self.ck = ck;
        self.cs = CipherState::with_key(&temp_k)?;
        Ok(())
    }

    fn mix_hash(&mut self, data: &[u8]) -> Result<(), CryptoError> {
        self.h = cng::sha256(&[&self.h, data])?;
        Ok(())
    }

    fn encrypt_and_hash(&mut self, plaintext: &[u8]) -> Result<Vec<u8>, NoiseError> {
        let h = self.h;
        let ct = self.cs.encrypt_with_ad(&h, plaintext)?;
        self.mix_hash(&ct)?;
        Ok(ct)
    }

    fn decrypt_and_hash(&mut self, ciphertext: &[u8]) -> Result<Vec<u8>, NoiseError> {
        let h = self.h;
        let pt = self.cs.decrypt_with_ad(&h, ciphertext)?;
        self.mix_hash(ciphertext)?;
        Ok(pt)
    }

    fn split(&self) -> Result<(CipherState, CipherState), CryptoError> {
        let (k1, k2) = hkdf2(self.ck.expose(), &[])?;
        Ok((CipherState::with_key(&k1)?, CipherState::with_key(&k2)?))
    }
}

// ---------- HandshakeState (§5.3) ----------

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Status {
    Active,
    Done,
    Failed,
}

/// Noise HandshakeState. 기기 정적 키는 빌려 쓴다(같은 키로 여러 연결). 임시 키는 이 상태가 만들고 끝나면 버린다.
pub struct HandshakeState<'s> {
    sym: SymmetricState,
    pattern: Pattern,
    role: Role,
    s: &'s X25519KeyPair,
    e: Option<X25519KeyPair>,
    /// 시험 벡터 재생 때만 미리 넣는 임시 키(`e` 토큰에서 생성 대신 쓴다).
    fixed_e: Option<X25519KeyPair>,
    rs: Option<[u8; X25519_LEN]>,
    re: Option<[u8; X25519_LEN]>,
    index: usize,
    status: Status,
}

impl std::fmt::Debug for HandshakeState<'_> {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "HandshakeState {{ {:?}, {:?}, message {}, {:?} }}", self.pattern, self.role, self.index, self.status)
    }
}

impl<'s> HandshakeState<'s> {
    /// 초기화(규격 §5.3 Initialize). `s` = 이 기기의 정적 키(두 패턴 모두 필요). `rs` = IK 개시자만 — 페어링 때 저장한 상대의
    /// 정적 공개 키(사전 메시지 `<- s`). 그 밖의 경우 `rs` 를 주면 [`NoiseError::OutOfOrder`].
    pub fn new(
        pattern: Pattern,
        role: Role,
        prologue: &[u8],
        s: &'s X25519KeyPair,
        rs: Option<[u8; X25519_LEN]>,
    ) -> Result<HandshakeState<'s>, NoiseError> {
        Self::build(pattern, role, prologue, s, rs, None)
    }

    /// **공개 시험 벡터 재생 전용** — 임시 키를 미리 정해 넣는다(규격 §5.3 Initialize 의 `e` 인자). 제품 코드는 부르지 않는다
    /// (임시 키는 핸드셰이크마다 새로 만들어야 한다 — 사양 §3.2 `e` 행).
    #[doc(hidden)]
    #[cfg(feature = "test-vectors")]
    pub fn test_vector_new(
        pattern: Pattern,
        role: Role,
        prologue: &[u8],
        s: &'s X25519KeyPair,
        e: X25519KeyPair,
        rs: Option<[u8; X25519_LEN]>,
    ) -> Result<HandshakeState<'s>, NoiseError> {
        Self::build(pattern, role, prologue, s, rs, Some(e))
    }

    fn build(
        pattern: Pattern,
        role: Role,
        prologue: &[u8],
        s: &'s X25519KeyPair,
        rs: Option<[u8; X25519_LEN]>,
        fixed_e: Option<X25519KeyPair>,
    ) -> Result<HandshakeState<'s>, NoiseError> {
        let mut sym = SymmetricState::initialize(pattern.protocol_name())?;
        sym.mix_hash(prologue)?;
        // 사전 메시지: IK 의 `<- s`(응답자 정적 키) — 개시자는 rs, 응답자는 자기 s 를 MixHash.
        match (pattern, role) {
            (Pattern::Ik, Role::Initiator) => {
                let Some(r) = rs else { return Err(NoiseError::MissingKey) };
                check_remote(&r, s.public_key())?;
                sym.mix_hash(&r)?;
            }
            (Pattern::Ik, Role::Responder) => {
                if rs.is_some() {
                    return Err(NoiseError::OutOfOrder);
                }
                sym.mix_hash(s.public_key())?;
            }
            (Pattern::Xx, _) => {
                if rs.is_some() {
                    return Err(NoiseError::OutOfOrder);
                }
            }
        }
        Ok(HandshakeState { sym, pattern, role, s, e: None, fixed_e, rs, re: None, index: 0, status: Status::Active })
    }

    /// 지금 내가 쓸 차례인가(메시지는 개시자부터 번갈아).
    pub fn is_my_turn(&self) -> bool {
        self.status == Status::Active && (self.index % 2 == 0) == (self.role == Role::Initiator)
    }

    pub fn is_finished(&self) -> bool {
        self.status == Status::Done
    }

    /// 상대 정적 공개 키(받았거나 미리 안 것) — IK 응답자는 1번째 메시지를 읽은 뒤 이 값으로 `devices` 를 찾는다(사양 §7.1 ②).
    /// 정규 표현 검사·자기 키 검사를 통과한 값만 있다.
    pub fn remote_static(&self) -> Option<&[u8; X25519_LEN]> {
        if self.status == Status::Failed {
            return None;
        }
        self.rs.as_ref()
    }

    /// 다음 핸드셰이크 메시지를 쓴다(규격 §5.3 WriteMessage). 오류가 나면 이 상태는 [`NoiseError::Poisoned`].
    pub fn write_message(&mut self, payload: &[u8]) -> Result<Vec<u8>, NoiseError> {
        self.guard(true)?;
        let r = self.write_inner(payload);
        self.settle(r)
    }

    /// 상대의 핸드셰이크 메시지를 읽고 페이로드를 돌려준다(규격 §5.3 ReadMessage). 오류가 나면 [`NoiseError::Poisoned`].
    pub fn read_message(&mut self, message: &[u8]) -> Result<Vec<u8>, NoiseError> {
        self.guard(false)?;
        let r = self.read_inner(message);
        self.settle(r)
    }

    /// 핸드셰이크가 끝난 뒤 `Split()` 해 전송 상태를 만든다. 첫 CipherState = 개시자→응답자(규격 §5, 사양 §3.3 체크포인트 2).
    pub fn into_transport(self) -> Result<Transport, NoiseError> {
        match self.status {
            Status::Done => {}
            Status::Failed => return Err(NoiseError::Poisoned),
            Status::Active => return Err(NoiseError::OutOfOrder),
        }
        let Some(rs) = self.rs else { return Err(NoiseError::MissingKey) };
        let (c1, c2) = self.sym.split()?;
        let (send, recv) = match self.role {
            Role::Initiator => (c1, c2),
            Role::Responder => (c2, c1),
        };
        Ok(Transport { send, recv, h: self.sym.h, remote_static: rs })
    }

    fn guard(&self, writing: bool) -> Result<(), NoiseError> {
        match self.status {
            Status::Failed => Err(NoiseError::Poisoned),
            Status::Done => Err(NoiseError::OutOfOrder),
            Status::Active if self.is_my_turn() != writing => Err(NoiseError::OutOfOrder),
            Status::Active => Ok(()),
        }
    }

    fn settle(&mut self, r: Result<Vec<u8>, NoiseError>) -> Result<Vec<u8>, NoiseError> {
        match r {
            Ok(v) => {
                self.index += 1;
                if self.index == self.pattern.messages().len() {
                    self.status = Status::Done;
                }
                Ok(v)
            }
            Err(e) => {
                self.status = Status::Failed;
                // 규격 §5 "the HandshakeState is deleted": 임시 키를 바로 버린다(핸들 파기).
                self.e = None;
                self.fixed_e = None;
                // 실패한 메시지에서 받은 상대 키를 남기지 않는다(`remote_static` 이 검사를 다 통과하지 못한 값을 내지 않게).
                self.re = None;
                if !(self.pattern == Pattern::Ik && self.role == Role::Initiator) {
                    self.rs = None;
                }
                Err(e)
            }
        }
    }

    fn tokens(&self) -> &'static [Token] {
        self.pattern.messages()[self.index]
    }

    fn write_inner(&mut self, payload: &[u8]) -> Result<Vec<u8>, NoiseError> {
        let mut out = Vec::new();
        for t in self.tokens() {
            match t {
                Token::E => {
                    if self.e.is_some() {
                        return Err(NoiseError::OutOfOrder);
                    }
                    let e = match self.fixed_e.take() {
                        Some(e) => e,
                        None => X25519KeyPair::generate()?,
                    };
                    if self.re.as_ref() == Some(e.public_key()) {
                        return Err(NoiseError::SelfKey);
                    }
                    out.extend_from_slice(e.public_key());
                    self.sym.mix_hash(e.public_key())?;
                    self.e = Some(e);
                }
                Token::S => {
                    let ct = self.sym.encrypt_and_hash(self.s.public_key())?;
                    out.extend_from_slice(&ct);
                }
                dh => self.mix_dh(*dh)?,
            }
        }
        let ct = self.sym.encrypt_and_hash(payload)?;
        out.extend_from_slice(&ct);
        if out.len() > MAX_MESSAGE_LEN {
            return Err(NoiseError::BadLength);
        }
        Ok(out)
    }

    fn read_inner(&mut self, message: &[u8]) -> Result<Vec<u8>, NoiseError> {
        if message.len() > MAX_MESSAGE_LEN {
            return Err(NoiseError::BadLength);
        }
        let mut rest = message;
        for t in self.tokens() {
            match t {
                Token::E => {
                    if self.re.is_some() {
                        return Err(NoiseError::OutOfOrder);
                    }
                    let re = take_32(&mut rest)?;
                    let own_e = self.e.as_ref().map(|k| *k.public_key());
                    check_remote_ephemeral(&re, own_e.as_ref())?;
                    self.sym.mix_hash(&re)?;
                    self.re = Some(re);
                }
                Token::S => {
                    if self.rs.is_some() {
                        return Err(NoiseError::OutOfOrder);
                    }
                    let n = if self.sym.cs.has_key() { X25519_LEN + GCM_TAG_LEN } else { X25519_LEN };
                    if rest.len() < n {
                        return Err(NoiseError::BadLength);
                    }
                    let (temp, tail) = rest.split_at(n);
                    rest = tail;
                    let pt = self.sym.decrypt_and_hash(temp)?;
                    let rs: [u8; X25519_LEN] = pt.as_slice().try_into().map_err(|_| NoiseError::BadLength)?;
                    check_remote(&rs, self.s.public_key())?;
                    self.rs = Some(rs);
                }
                dh => self.mix_dh(*dh)?,
            }
        }
        if self.sym.cs.has_key() && rest.len() < GCM_TAG_LEN {
            return Err(NoiseError::BadLength);
        }
        self.sym.decrypt_and_hash(rest)
    }

    /// `ee`·`es`·`se`·`ss` — 규격 §5.3 의 역할별 키 선택 그대로.
    fn mix_dh(&mut self, t: Token) -> Result<(), NoiseError> {
        let initiator = self.role == Role::Initiator;
        let (local_is_e, remote_is_e) = match t {
            Token::Ee => (true, true),
            Token::Es => (initiator, !initiator),
            Token::Se => (!initiator, initiator),
            Token::Ss => (false, false),
            Token::E | Token::S => return Err(NoiseError::OutOfOrder),
        };
        let remote = if remote_is_e { self.re } else { self.rs };
        let Some(remote) = remote else { return Err(NoiseError::MissingKey) };
        let out = if local_is_e {
            let Some(e) = &self.e else { return Err(NoiseError::MissingKey) };
            checked_dh(e, &remote)?
        } else {
            checked_dh(self.s, &remote)?
        };
        self.sym.mix_key(out.expose())?;
        Ok(())
    }
}

fn take_32(rest: &mut &[u8]) -> Result<[u8; X25519_LEN], NoiseError> {
    if rest.len() < X25519_LEN {
        return Err(NoiseError::BadLength);
    }
    let (head, tail) = rest.split_at(X25519_LEN);
    *rest = tail;
    head.try_into().map_err(|_| NoiseError::BadLength)
}

/// 상대 정적 키 검사: 정규 표현(C-3) + 자기 정적 키와 다름(S-08 ③).
fn check_remote(rs: &[u8; X25519_LEN], own_static: &[u8; X25519_LEN]) -> Result<(), NoiseError> {
    if !is_canonical_public(rs) {
        return Err(NoiseError::NonCanonicalKey);
    }
    if rs == own_static {
        return Err(NoiseError::SelfKey);
    }
    Ok(())
}

/// 상대 임시 키 검사: 정규 표현(C-3) + 자기 임시 키와 다름(S-08 ③ — 응답자는 아직 `e` 가 없으므로 `e` 를 만들 때 다시 본다).
fn check_remote_ephemeral(re: &[u8; X25519_LEN], own_e: Option<&[u8; X25519_LEN]>) -> Result<(), NoiseError> {
    if !is_canonical_public(re) {
        return Err(NoiseError::NonCanonicalKey);
    }
    if own_e == Some(re) {
        return Err(NoiseError::SelfKey);
    }
    Ok(())
}

// ---------- 전송 (§5 끝) ----------

/// 핸드셰이크 뒤 전송 상태 — 보내기·받기 CipherState 와 핸드셰이크 해시 `h`(Split 뒤 값 — 사양 §3.3 체크포인트 3).
pub struct Transport {
    send: CipherState,
    recv: CipherState,
    h: [u8; HASH_LEN],
    remote_static: [u8; X25519_LEN],
}

impl std::fmt::Debug for Transport {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "Transport {{ send_n: {}, recv_n: {} }}", self.send.n, self.recv.n)
    }
}

impl Transport {
    /// 전송 메시지 암호화(AD 길이 0 — 규격 §5). 결과가 65535 를 넘으면 [`NoiseError::BadLength`].
    pub fn encrypt(&mut self, plaintext: &[u8]) -> Result<Vec<u8>, NoiseError> {
        if plaintext.len() + GCM_TAG_LEN > MAX_MESSAGE_LEN {
            return Err(NoiseError::BadLength);
        }
        self.send.encrypt_with_ad(&[], plaintext)
    }

    /// 전송 메시지 복호화. 실패하면 받기 논스는 그대로다(규격 §5.1) — 이 사양은 실패 즉시 연결을 닫는다(체크포인트 4).
    pub fn decrypt(&mut self, ciphertext: &[u8]) -> Result<Vec<u8>, NoiseError> {
        if ciphertext.len() > MAX_MESSAGE_LEN {
            return Err(NoiseError::BadLength);
        }
        self.recv.decrypt_with_ad(&[], ciphertext)
    }

    /// `GetHandshakeHash()` — 코드 확인(사양 §6.3)의 채널 결합 값.
    pub fn handshake_hash(&self) -> &[u8; HASH_LEN] {
        &self.h
    }

    /// 상대 정적 공개 키(정규 표현·자기 키 아님 검사를 통과한 값).
    pub fn remote_static(&self) -> &[u8; X25519_LEN] {
        &self.remote_static
    }

    pub fn send_nonce(&self) -> u64 {
        self.send.n
    }

    pub fn recv_nonce(&self) -> u64 {
        self.recv.n
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn nonce_layout_is_four_zero_bytes_then_big_endian() {
        assert_eq!(nonce_bytes(0), [0; 12]);
        assert_eq!(nonce_bytes(1), [0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 1]);
        assert_eq!(nonce_bytes(0x0102_0304_0506_0708), [0, 0, 0, 0, 1, 2, 3, 4, 5, 6, 7, 8]);
    }

    #[test]
    fn cipher_state_uses_nonce_layout_and_stops_at_reserved_max() {
        let key = Secret32::new([3u8; 32]);
        let mut cs = CipherState::with_key(&key).unwrap();
        let direct = AesGcmKey::new(key.expose()).unwrap();
        cs.n = 0x0102_0304_0506_0708;
        let a = cs.encrypt_with_ad(b"ad", b"pt").unwrap();
        assert_eq!(a, direct.seal(&[0, 0, 0, 0, 1, 2, 3, 4, 5, 6, 7, 8], b"ad", b"pt").unwrap());
        assert_eq!(cs.nonce(), 0x0102_0304_0506_0709);
        // 2^64−2 는 마지막으로 쓸 수 있는 값, 그 뒤(2^64−1)는 오류(규격 §5.1).
        cs.n = u64::MAX - 1;
        assert!(cs.encrypt_with_ad(&[], b"x").is_ok());
        assert_eq!(cs.nonce(), u64::MAX);
        assert_eq!(cs.encrypt_with_ad(&[], b"x").unwrap_err(), NoiseError::NonceExhausted);
        let mut rx = CipherState::with_key(&key).unwrap();
        rx.n = u64::MAX;
        assert_eq!(rx.decrypt_with_ad(&[], &[0u8; 17]).unwrap_err(), NoiseError::NonceExhausted);
    }

    #[test]
    fn decrypt_failure_does_not_advance_nonce() {
        let key = Secret32::new([4u8; 32]);
        let mut tx = CipherState::with_key(&key).unwrap();
        let mut rx = CipherState::with_key(&key).unwrap();
        let mut c = tx.encrypt_with_ad(&[], b"hello").unwrap();
        c[0] ^= 1;
        assert_eq!(rx.decrypt_with_ad(&[], &c).unwrap_err(), NoiseError::Decrypt);
        assert_eq!(rx.nonce(), 0);
    }

    #[test]
    fn all_zero_dh_output_is_rejected() {
        // 이 PC 의 CNG 는 낮은 차수 값을 가져오기·합의 단계에서 거부해 전부 0 을 내지 않는다(실측 — cng::X25519KeyPair::dh).
        // 그래서 전부 0 분기는 여기서 직접 확인한다: 32바이트 전부 0 → 실패, 1비트라도 있으면 통과.
        assert_eq!(check_not_all_zero(Secret32::new([0u8; 32])).unwrap_err(), NoiseError::DhAllZero);
        for i in 0..32 {
            let mut v = [0u8; 32];
            v[i] = 0x80;
            assert!(check_not_all_zero(Secret32::new(v)).is_ok());
        }
    }

    /// 응답자가 XX 2번째 메시지의 `s` 자리에 임의의 32바이트를 암호화해 넣는 위조(정직한 구현은 못 하므로 내부 필드로 직접 만든다).
    /// 개시자 쪽의 "복호한 `rs` 검사" 경로를 시험한다.
    fn forge_xx_msg2(resp: &mut HandshakeState<'_>, fake_static: &[u8; 32]) -> Vec<u8> {
        let mut out = Vec::new();
        let e = X25519KeyPair::generate().unwrap();
        out.extend_from_slice(e.public_key());
        resp.sym.mix_hash(e.public_key()).unwrap();
        resp.e = Some(e);
        resp.mix_dh(Token::Ee).unwrap();
        out.extend_from_slice(&resp.sym.encrypt_and_hash(fake_static).unwrap());
        // es(응답자) = DH(s, re) — 정직한 정적 키로 섞는다(개시자는 rs 검사에서 먼저 멈춰야 한다).
        resp.mix_dh(Token::Es).unwrap();
        out.extend_from_slice(&resp.sym.encrypt_and_hash(b"").unwrap());
        out
    }

    fn blocklist_12() -> Vec<[u8; 32]> {
        // cr.yp.to/ecdh.html 12값(리틀 엔디언) — 통합 시험 peers_crypto_cng.rs 의 표와 같은 값(그쪽에서 10진·libsodium 대조).
        let p = FIELD_P;
        let o8a: [u8; 32] = [
            0xe0, 0xeb, 0x7a, 0x7c, 0x3b, 0x41, 0xb8, 0xae, 0x16, 0x56, 0xe3, 0xfa, 0xf1, 0x9f, 0xc4, 0x6a, 0xda, 0x09, 0x8d,
            0xeb, 0x9c, 0x32, 0xb1, 0xfd, 0x86, 0x62, 0x05, 0x16, 0x5f, 0x49, 0xb8, 0x00,
        ];
        let o8b: [u8; 32] = [
            0x5f, 0x9c, 0x95, 0xbc, 0xa3, 0x50, 0x8c, 0x24, 0xb1, 0xd0, 0xb1, 0x55, 0x9c, 0x83, 0xef, 0x5b, 0x04, 0x44, 0x5c,
            0xc4, 0x58, 0x1c, 0x8e, 0x86, 0xd8, 0x22, 0x4e, 0xdd, 0xd0, 0x9f, 0x11, 0x57,
        ];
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
        vec![
            small(0),
            small(1),
            o8a,
            o8b,
            pm1,
            p,
            add(&p, &small(1)),
            add(&p, &o8a),
            add(&p, &o8b),
            two_pm1,
            two_p,
            add(&two_p, &small(1)),
        ]
    }

    #[test]
    fn decrypted_remote_static_is_checked_blocklist_and_self() {
        // R-19(정적 키 자리, 복호 경로) — 12값 전부 핸드셰이크 실패, 그리고 자기 정적 키(R-27).
        let si = X25519KeyPair::generate().unwrap();
        let sr = X25519KeyPair::generate().unwrap();
        let mut cases: Vec<([u8; 32], &str)> = blocklist_12().into_iter().map(|u| (u, "blocklist")).collect();
        cases.push((*si.public_key(), "self"));
        let mut flipped = *sr.public_key();
        flipped[31] |= 0x80;
        cases.push((flipped, "msb"));
        for (fake, why) in cases {
            let mut init = HandshakeState::new(Pattern::Xx, Role::Initiator, PROLOGUE_PAIR, &si, None).unwrap();
            let mut resp = HandshakeState::new(Pattern::Xx, Role::Responder, PROLOGUE_PAIR, &sr, None).unwrap();
            let m1 = init.write_message(b"").unwrap();
            resp.read_message(&m1).unwrap();
            let m2 = forge_xx_msg2(&mut resp, &fake);
            let err = init.read_message(&m2).unwrap_err();
            let ok = match why {
                "self" => err == NoiseError::SelfKey,
                _ if !is_canonical_public(&fake) => err == NoiseError::NonCanonicalKey,
                _ => err == NoiseError::PeerKeyRejected || err == NoiseError::DhAllZero,
            };
            assert!(ok, "{why} {fake:02x?} → {err:?}");
            assert!(init.remote_static().is_none(), "실패한 rs 를 남기지 않는다");
            assert_eq!(init.write_message(b"").unwrap_err(), NoiseError::Poisoned);
        }
        // 대조: 정직한 정적 키를 같은 위조 경로로 넣으면 통과한다(위조 도구 자체가 맞다는 확인).
        let mut init = HandshakeState::new(Pattern::Xx, Role::Initiator, PROLOGUE_PAIR, &si, None).unwrap();
        let mut resp = HandshakeState::new(Pattern::Xx, Role::Responder, PROLOGUE_PAIR, &sr, None).unwrap();
        let m1 = init.write_message(b"").unwrap();
        resp.read_message(&m1).unwrap();
        let m2 = forge_xx_msg2(&mut resp, sr.public_key());
        init.read_message(&m2).unwrap();
        assert_eq!(init.remote_static(), Some(sr.public_key()));
    }

    #[test]
    fn canonical_check_boundaries() {
        let mut pm1 = FIELD_P;
        pm1[0] -= 1;
        assert!(is_canonical_public(&pm1));
        assert!(is_canonical_public(&[0u8; 32]));
        assert!(!is_canonical_public(&FIELD_P));
        let mut top = [0xffu8; 32];
        top[31] = 0x7f;
        assert!(!is_canonical_public(&top), "2^255-1");
        let mut msb = [0u8; 32];
        msb[31] = 0x80;
        assert!(!is_canonical_public(&msb));
        // p 와 같은 길이의 아래쪽 바이트만 작은 값(높은 바이트 같음) → 정규.
        let mut almost = FIELD_P;
        almost[1] = 0xfe;
        assert!(is_canonical_public(&almost));
    }

    #[test]
    fn protocol_names_are_padded_not_hashed() {
        assert_eq!(PROTOCOL_XX.len(), 28);
        assert_eq!(PROTOCOL_IK.len(), 28);
        let s = SymmetricState::initialize(PROTOCOL_XX).unwrap();
        let mut want = [0u8; 32];
        want[..28].copy_from_slice(PROTOCOL_XX);
        assert_eq!(s.h, want);
        assert_eq!(s.ck.expose(), &want);
        assert!(!s.cs.has_key());
    }
}
