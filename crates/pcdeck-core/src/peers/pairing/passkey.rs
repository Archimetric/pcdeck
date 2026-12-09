//! 코드 확인 20라운드 — 블루투스 LE Secure Connections "Passkey Entry" 의 커밋·공개 구조를 HMAC-SHA-256 으로 옮긴 **순수 상태
//! 기계** (PAIRING-SPEC §6.3 · §6.2 P3 · §6.4 · §3.2 `F` 행 · **§6.8 C-1·C-2 — 이 절이 §3.2·§6.2·§6.3 보다 우선**).
//!
//! 입출력이 없다 — 소켓·화면·DB·시계를 부르지 않는다. 받은 메시지 바이트를 넣으면 보낼 메시지 바이트와 상태를 돌려준다.
//! 단조 시계 값(`Instant`)과 난수원([`Rng`])은 호출자가 넣는다(시험이 주입). Noise 전송 암호화·프레이밍은 T5·T6 몫이고, 이 파일이
//! 주고받는 바이트는 Noise 전송 메시지의 평문(JSON, §6.4)이다.
//!
//! 정의(§6.3):
//! - `C` = 0~999,999, `r_1 … r_20` = `C` 의 20비트(최상위 비트부터 — 블루투스 규격은 순서를 글로 정하지 않음, DOC-ORACLE B-1a).
//! - `commit(n, role, i, bit) = HMAC-SHA-256(key = n(16바이트), msg = "pcdeck/1/pk" ‖ h ‖ role ‖ i ‖ bit)` — role = `'J'`/`'H'`
//!   1바이트, i 1바이트, bit 1바이트, `h` = XX 가 끝난 뒤(Split 뒤) 핸드셰이크 해시 32바이트(채널 결합).
//! - 라운드 i: ① J→H `pk_commit{i, c_Ji}` ② H→J `pk_commit{i, c_Hi}` ③ J→H `pk_open{i, n_Ji}` → H 검사(다르면 중단 — 자기 `n`
//!   을 내지 않는다) ④ H→J `pk_open{i, n_Hi}` → J 검사. 순서는 블루투스 그림 2.4(조이너 = 개시 장치 A)와 같다.
//!
//! 끝난 실행의 처리(§6.8 C-2 — [`settle`] 이 표 하나로 정한다):
//!
//! | 끝난 단계 | 코드 소모(호스트 폐기 / 조이너 `F` 기록) | 틀린 횟수 +1 (호스트) | 호스트 경고 |
//! |---|---|---|---|
//! | 첫 `n` 공개(라운드 1 의 `pk_open{1}`) **전** | 아니오 | 아니오 | 없음 |
//! | 첫 공개 뒤 ~ 20라운드 끝 전(불일치·끊김·시간 초과·[취소]·형식 위반) | 예 | 예 | `WrongCode` |
//! | 20라운드 성공 뒤 ~ `commit` 전(거절·60초·끊김·`abort` — 승인 단계 P4) | 예 | 예 | `CodeOkNotApproved`(별도 문구) |
//! | `commit` 뒤(P5 — 끊김 포함) | 예(20라운드가 끝났으므로) | 아니오 | 없음 |
//!
//! 조이너 실패 표식 `F`(§3.2, **C-1 = 집합**): `F = HMAC-SHA-256(key = k_proc, msg = "pcdeck/1/failed-code" ‖ C'(4바이트 빅 엔디언))`,
//! `k_proc` = 프로세스마다 난수 32바이트. 소모된 코드 값마다 120초(단조 시계) 보관하고, 입력값이 그중 **하나라도** 같으면 실행을
//! 시작하지 않는다. 비교는 항목마다 상수 시간이고 조기 종료하지 않는다. 맨 해시(`SHA-256(C')`)는 쓰지 않는다(100만 번 대입).
//! 조이너는 첫 공개 순간에 `F` 를 기록하고(그 뒤 어떤 끝이든 코드가 소모되므로 — 기록을 빠뜨릴 길을 없앤다), 실행이 끝날 때
//! ([`JoinerRun::finish`]) 다시 기록해 120초를 끝난 시각부터 센다.
//!
//! 비밀 값: 코드·자기 `n`(공개 전)·`k_proc`·`F` 는 drop 에서 지운다(사양 §12.4). `Debug` 에 값이 없다.

use crate::json::{self, ParseOptions, Value};
use crate::peers::crypto::cng;
use crate::peers::crypto::{CryptoError, Secret32, constant_time_eq, wipe};
use std::time::{Duration, Instant};

/// 라운드 수(6자리 코드 = 20비트, 블루투스 규격 "Steps 3 to 8 are repeated 20 times").
pub const ROUNDS: u8 = 20;
/// 코드 최댓값.
pub const CODE_MAX: u32 = 999_999;
/// 커밋 라벨 `L`.
pub const COMMIT_LABEL: &[u8] = b"pcdeck/1/pk";
/// 실패 표식 라벨.
pub const FAILED_CODE_LABEL: &[u8] = b"pcdeck/1/failed-code";
/// 실패 표식 보관 시간 — 코드가 살아 있을 수 있는 최대 시간(§3.2 `F` 행).
pub const FAILED_CODE_TTL: Duration = Duration::from_secs(120);
/// 라운드 논스 길이(16바이트 — §3.2 `n_Ji`·`n_Hi`).
pub const NONCE_LEN: usize = 16;
/// 메시지 하나의 최대 바이트(가장 긴 `pk_commit` 이 약 100바이트 — 여유를 두되 작게).
pub const MAX_MSG_BYTES: usize = 256;

/// 이 실행에서 내 쪽.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Side {
    /// 코드를 띄운 쪽(블루투스 B).
    Host,
    /// 코드를 입력한 쪽(블루투스 A — 개시).
    Joiner,
}

impl Side {
    fn byte(self) -> u8 {
        match self {
            Side::Host => b'H',
            Side::Joiner => b'J',
        }
    }

    fn other(self) -> Side {
        match self {
            Side::Host => Side::Joiner,
            Side::Joiner => Side::Host,
        }
    }
}

/// 상태 기계 오류(실행을 시작하지 못함).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PkError {
    /// 코드가 0~999,999 밖.
    BadCode,
    /// 조이너: 최근 120초 안에 소모된 코드 값이다 — 실행을 시작하지 않는다(C-1). 화면 문구는 §6.2 P3 조이너 문구.
    CodeRecentlyFailed,
    /// 난수·HMAC 실패.
    Crypto(CryptoError),
}

impl From<CryptoError> for PkError {
    fn from(e: CryptoError) -> PkError {
        PkError::Crypto(e)
    }
}

/// 난수원(시험이 주입).
pub trait Rng {
    fn fill(&mut self, buf: &mut [u8]) -> Result<(), CryptoError>;
}

/// 시스템 난수(`BCryptGenRandom`).
pub struct SystemRng;

impl Rng for SystemRng {
    fn fill(&mut self, buf: &mut [u8]) -> Result<(), CryptoError> {
        cng::random(buf)
    }
}

// ---------- 순수 함수 ----------

/// 코드의 i 번째 비트(i = 1..=20, 최상위 비트부터).
pub fn code_bit(code: u32, i: u8) -> u8 {
    debug_assert!((1..=ROUNDS).contains(&i));
    ((code >> (u32::from(ROUNDS) - u32::from(i))) & 1) as u8
}

/// `commit(n, role, i, bit)` (§6.3).
pub fn commit(n: &[u8; NONCE_LEN], role: Side, i: u8, bit: u8, h: &[u8; 32]) -> Result<[u8; 32], CryptoError> {
    let mac = cng::hmac_sha256(n, &[COMMIT_LABEL, h, &[role.byte()], &[i], &[bit]])?;
    // 커밋 값은 보내는 공개 값이다.
    Ok(*mac.expose())
}

/// 호스트의 새 코드 — 20비트 난수를 거절 표집해 0~999,999 에 균등(§6.2 P0 "거절 표집으로 균등").
pub fn generate_code(rng: &mut dyn Rng) -> Result<u32, CryptoError> {
    for _ in 0..64 {
        let mut b = [0u8; 3];
        rng.fill(&mut b)?;
        let v = ((u32::from(b[0]) << 16) | (u32::from(b[1]) << 8) | u32::from(b[2])) & 0x000F_FFFF;
        wipe(&mut b);
        if v <= CODE_MAX {
            return Ok(v);
        }
    }
    // 64번 연속 거절(확률 약 10^-85) — 난수원 고장으로 본다.
    Err(CryptoError::Cng { api: "generate_code(64 rejection samples)", status: 0 })
}

// ---------- 메시지 (§6.4) ----------

/// 코드 확인 메시지. 바이트 형식: `{"type":"pk_commit","i":N,"c":"<64 소문자 16진>"}` ·
/// `{"type":"pk_open","i":N,"n":"<32 소문자 16진>"}` · `{"type":"pk_fail"}`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum PkMsg {
    Commit { i: u8, c: [u8; 32] },
    Open { i: u8, n: [u8; NONCE_LEN] },
    Fail,
}

fn hex_lower(b: &[u8]) -> String {
    const D: &[u8; 16] = b"0123456789abcdef";
    let mut s = String::with_capacity(b.len() * 2);
    for x in b {
        s.push(D[(x >> 4) as usize] as char);
        s.push(D[(x & 15) as usize] as char);
    }
    s
}

fn parse_hex_exact<const N: usize>(s: &str) -> Option<[u8; N]> {
    let bytes = s.as_bytes();
    if bytes.len() != N * 2 {
        return None;
    }
    let val = |c: u8| match c {
        b'0'..=b'9' => Some(c - b'0'),
        b'a'..=b'f' => Some(c - b'a' + 10),
        _ => None, // 대문자 거부 — "정확히 소문자 16진"(§6.4 S-21)
    };
    let mut out = [0u8; N];
    for (k, o) in out.iter_mut().enumerate() {
        *o = (val(bytes[2 * k])? << 4) | val(bytes[2 * k + 1])?;
    }
    Some(out)
}

impl PkMsg {
    pub fn encode(&self) -> Vec<u8> {
        match self {
            PkMsg::Commit { i, c } => format!("{{\"type\":\"pk_commit\",\"i\":{i},\"c\":\"{}\"}}", hex_lower(c)).into_bytes(),
            PkMsg::Open { i, n } => format!("{{\"type\":\"pk_open\",\"i\":{i},\"n\":\"{}\"}}", hex_lower(n)).into_bytes(),
            PkMsg::Fail => b"{\"type\":\"pk_fail\"}".to_vec(),
        }
    }

    /// 엄격한 해석(§6.4 끝): 모르는 `type`·필드, 중복 키(파서가 거부), 정수 아닌 `i`·범위 밖(1..20), 길이·대소문자 틀린 16진,
    /// 크기 초과 → `None`.
    pub fn decode(bytes: &[u8]) -> Option<PkMsg> {
        let opts = ParseOptions { max_depth: 2, max_bytes: MAX_MSG_BYTES, allow_bom: false };
        let v = json::parse_bytes(bytes, &opts).ok()?;
        let obj = v.as_object()?;
        let ty = obj.get("type")?.as_str()?;
        let int_i = |v: &Value| -> Option<u8> {
            let n = v.as_number()?;
            if !n.is_integer() {
                return None;
            }
            let i = n.as_i64()?;
            if (1..=i64::from(ROUNDS)).contains(&i) { Some(i as u8) } else { None }
        };
        match ty {
            "pk_commit" if obj.len() == 3 => {
                let i = int_i(obj.get("i")?)?;
                let c = parse_hex_exact::<32>(obj.get("c")?.as_str()?)?;
                Some(PkMsg::Commit { i, c })
            }
            "pk_open" if obj.len() == 3 => {
                let i = int_i(obj.get("i")?)?;
                let n = parse_hex_exact::<NONCE_LEN>(obj.get("n")?.as_str()?)?;
                Some(PkMsg::Open { i, n })
            }
            "pk_fail" if obj.len() == 1 => Some(PkMsg::Fail),
            _ => None,
        }
    }
}

// ---------- 단계·결과 ----------

/// 실행이 어디까지 갔는가 — 끝났을 때의 처리([`settle`])를 정한다.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Stage {
    /// 첫 `n` 공개(라운드 1 의 조이너 `pk_open{1}`) 전 — 코드 비트가 나가지 않았다.
    BeforeReveal,
    /// 첫 공개 뒤, 20라운드가 끝나기 전.
    Revealed,
    /// 20라운드 성공 — 승인 단계(P4). `commit` 전.
    CodeVerified,
    /// `commit` 을 보냄(호스트)·받음(조이너) — P5.
    Committed,
}

/// 호스트 경고 종류.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Warning {
    /// "누군가 잘못된 코드를 입력했습니다"(F-05.14).
    WrongCode,
    /// "코드는 맞았지만 연결이 승인되지 않았습니다 — 상대 화면을 확인하세요"(C-2, 별도 문구 코드).
    CodeOkNotApproved,
}

/// 끝난 실행의 처리(C-2).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Settlement {
    /// 코드 소모 — 호스트는 폐기(대기가 이어지면 새 코드), 조이너는 `F` 기록.
    pub consume_code: bool,
    /// 호스트 `wrong_code_count + 1`(조이너는 늘 false).
    pub count_wrong: bool,
    /// 호스트 경고(조이너는 늘 None — 조이너 문구는 §6.2 P3).
    pub warning: Option<Warning>,
}

/// C-2 표(모듈 머리 주석) 그대로.
pub fn settle(side: Side, stage: Stage) -> Settlement {
    let (consume, count, warning) = match stage {
        Stage::BeforeReveal => (false, false, None),
        Stage::Revealed => (true, true, Some(Warning::WrongCode)),
        Stage::CodeVerified => (true, true, Some(Warning::CodeOkNotApproved)),
        Stage::Committed => (true, false, None),
    };
    match side {
        Side::Host => Settlement { consume_code: consume, count_wrong: count, warning },
        Side::Joiner => Settlement { consume_code: consume, count_wrong: false, warning: None },
    }
}

/// 실패 이유(기록·시험용 — 화면 문구는 어느 쪽이 틀렸는지 구분하지 않는다).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum FailReason {
    /// 커밋 검사 불일치.
    Mismatch,
    /// 상대가 `pk_fail` 을 보냄.
    PeerFailed,
    /// 순서 위반·같은 라운드 두 번·건너뜀·형식 위반.
    Protocol,
    /// 이쪽에서 중단(시간 초과·[취소]·끊김).
    Aborted,
    /// 난수·HMAC 실패.
    Crypto,
}

/// 실행 상태.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum RunStatus {
    /// 다음 메시지를 기다린다.
    Continue,
    /// 20라운드 성공(코드 확인 성공 — 채널의 상대가 C 를 아는 기기).
    Verified,
    /// 실패로 끝남.
    Failed(FailReason),
}

/// 메시지 하나를 처리한 결과.
#[derive(Debug, PartialEq, Eq)]
pub struct Outcome {
    /// 보낼 메시지(있으면 먼저 보낸다 — 실패면 `pk_fail`).
    pub send: Option<Vec<u8>>,
    pub status: RunStatus,
}

// ---------- 비밀 보관 ----------

/// 16바이트 라운드 논스(공개 전에는 비밀) — drop 에서 지운다.
struct Nonce([u8; NONCE_LEN]);

impl Drop for Nonce {
    fn drop(&mut self) {
        wipe(&mut self.0);
    }
}

/// 코드(4바이트 빅 엔디언으로 보관) — drop 에서 지운다.
struct Code([u8; 4]);

impl Code {
    fn new(c: u32) -> Result<Code, PkError> {
        if c > CODE_MAX {
            return Err(PkError::BadCode);
        }
        Ok(Code(c.to_be_bytes()))
    }

    fn value(&self) -> u32 {
        u32::from_be_bytes(self.0)
    }
}

impl Drop for Code {
    fn drop(&mut self) {
        wipe(&mut self.0);
    }
}

// ---------- 공통 실행 ----------

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Expect {
    /// 상대 `pk_commit{round}`.
    PeerCommit,
    /// 상대 `pk_open{round}`.
    PeerOpen,
    /// 끝(Verified·Failed).
    Done,
}

struct Core {
    side: Side,
    code: Code,
    h: [u8; 32],
    round: u8,
    expect: Expect,
    my_nonce: Option<Nonce>,
    peer_commit: Option<[u8; 32]>,
    stage: Stage,
    status: RunStatus,
    rng: Box<dyn Rng>,
}

impl Core {
    fn new(side: Side, code: u32, h: &[u8; 32], rng: Box<dyn Rng>) -> Result<Core, PkError> {
        Ok(Core {
            side,
            code: Code::new(code)?,
            h: *h,
            round: 1,
            expect: Expect::PeerCommit,
            my_nonce: None,
            peer_commit: None,
            stage: Stage::BeforeReveal,
            status: RunStatus::Continue,
            rng,
        })
    }

    fn my_commit(&mut self) -> Result<Vec<u8>, CryptoError> {
        let mut n = Nonce([0u8; NONCE_LEN]);
        self.rng.fill(&mut n.0)?;
        let bit = code_bit(self.code.value(), self.round);
        let c = commit(&n.0, self.side, self.round, bit, &self.h)?;
        self.my_nonce = Some(n);
        Ok(PkMsg::Commit { i: self.round, c }.encode())
    }

    fn my_open(&mut self) -> Option<Vec<u8>> {
        let n = self.my_nonce.take()?;
        Some(PkMsg::Open { i: self.round, n: n.0 }.encode())
    }

    /// 상대 공개 검사 — 상수 시간 비교(§6.3 순서 3·4).
    fn verify_peer(&self, n: &[u8; NONCE_LEN]) -> Result<bool, CryptoError> {
        let Some(c) = self.peer_commit else { return Ok(false) };
        let bit = code_bit(self.code.value(), self.round);
        let want = commit(n, self.side.other(), self.round, bit, &self.h)?;
        Ok(constant_time_eq(&want, &c))
    }

    fn fail(&mut self, reason: FailReason, notify: bool) -> Outcome {
        self.expect = Expect::Done;
        self.my_nonce = None;
        self.status = RunStatus::Failed(reason);
        Outcome { send: notify.then(|| PkMsg::Fail.encode()), status: self.status }
    }

    fn ok(&self, send: Option<Vec<u8>>) -> Outcome {
        Outcome { send, status: self.status }
    }

    /// 이미 끝난 실행에 온 메시지. 성공(Verified) 뒤의 `pk_fail` 은 상대의 마지막 검사 실패 → 실패로 바꾼다(단계는 그대로 —
    /// 승인 단계 종료로 계수). 그 밖의 메시지도 순서 위반으로 실패.
    fn after_done(&mut self, msg: Option<&PkMsg>) -> Outcome {
        match self.status {
            RunStatus::Failed(_) => Outcome { send: None, status: self.status },
            RunStatus::Verified => match msg {
                Some(PkMsg::Fail) => self.fail(FailReason::PeerFailed, false),
                _ => self.fail(FailReason::Protocol, true),
            },
            RunStatus::Continue => self.fail(FailReason::Protocol, true),
        }
    }

    fn abort(&mut self) -> Option<Vec<u8>> {
        if self.expect == Expect::Done {
            return None;
        }
        self.fail(FailReason::Aborted, true).send
    }
}

impl Drop for Core {
    fn drop(&mut self) {
        wipe(&mut self.h);
    }
}

// ---------- 호스트 ----------

/// 호스트 쪽 실행(코드를 띄운 쪽). 조이너의 `pk_commit{1}` 을 기다리며 시작한다.
pub struct HostRun {
    core: Core,
}

impl std::fmt::Debug for HostRun {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "HostRun {{ round: {}, stage: {:?}, status: {:?} }}", self.core.round, self.core.stage, self.core.status)
    }
}

impl HostRun {
    pub fn new(code: u32, h: &[u8; 32]) -> Result<HostRun, PkError> {
        Self::with_rng(code, h, Box::new(SystemRng))
    }

    pub fn with_rng(code: u32, h: &[u8; 32], rng: Box<dyn Rng>) -> Result<HostRun, PkError> {
        Ok(HostRun { core: Core::new(Side::Host, code, h, rng)? })
    }

    pub fn stage(&self) -> Stage {
        self.core.stage
    }

    pub fn status(&self) -> RunStatus {
        self.core.status
    }

    /// 조이너 메시지 하나를 처리한다.
    pub fn on_message(&mut self, bytes: &[u8]) -> Outcome {
        let msg = PkMsg::decode(bytes);
        let c = &mut self.core;
        if c.expect == Expect::Done {
            return c.after_done(msg.as_ref());
        }
        let Some(msg) = msg else { return c.fail(FailReason::Protocol, true) };
        match (c.expect, msg) {
            (_, PkMsg::Fail) => c.fail(FailReason::PeerFailed, false),
            (Expect::PeerCommit, PkMsg::Commit { i, c: cj }) if i == c.round => {
                c.peer_commit = Some(cj);
                match c.my_commit() {
                    Ok(m) => {
                        c.expect = Expect::PeerOpen;
                        c.ok(Some(m))
                    }
                    Err(_) => c.fail(FailReason::Crypto, true),
                }
            }
            (Expect::PeerOpen, PkMsg::Open { i, n }) if i == c.round => {
                // 조이너가 이 라운드의 n 을 공개했다 — 라운드 1 이면 "첫 공개 뒤"(계수 시점, §6.2 P3).
                if c.round == 1 {
                    c.stage = Stage::Revealed;
                }
                match c.verify_peer(&n) {
                    Ok(true) => {}
                    // 불일치 → 자기 n 을 내지 않고 pk_fail 만(그 뒤 비트가 새지 않게 — 블루투스 "no more bits ... are revealed").
                    Ok(false) => return c.fail(FailReason::Mismatch, true),
                    Err(_) => return c.fail(FailReason::Crypto, true),
                }
                let Some(open) = c.my_open() else { return c.fail(FailReason::Protocol, true) };
                c.peer_commit = None;
                if c.round == ROUNDS {
                    c.expect = Expect::Done;
                    c.stage = Stage::CodeVerified;
                    c.status = RunStatus::Verified;
                } else {
                    c.round += 1;
                    c.expect = Expect::PeerCommit;
                }
                c.ok(Some(open))
            }
            _ => c.fail(FailReason::Protocol, true),
        }
    }

    /// 이쪽에서 중단(시간 초과·[취소]·[새 코드 만들기]·끊김). 보낼 `pk_fail`(끊김이면 버려도 된다).
    pub fn abort(&mut self) -> Option<Vec<u8>> {
        self.core.abort()
    }

    /// 실행을 끝내고 처리를 정한다(C-2). `committed` = 호스트가 `commit` 을 보냈는가(Verified 일 때만 의미가 있다).
    /// 코드 값은 이 호출로 지워진다.
    pub fn finish(self, committed: bool) -> Settlement {
        settle(Side::Host, final_stage(&self.core, committed))
    }
}

fn final_stage(core: &Core, committed: bool) -> Stage {
    if committed && core.status == RunStatus::Verified { Stage::Committed } else { core.stage }
}

// ---------- 조이너 ----------

/// 조이너 쪽 실행(코드를 입력한 쪽). 시작하면 `pk_commit{1}` 을 보낸다.
pub struct JoinerRun {
    core: Core,
}

impl std::fmt::Debug for JoinerRun {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "JoinerRun {{ round: {}, stage: {:?}, status: {:?} }}", self.core.round, self.core.stage, self.core.status)
    }
}

impl JoinerRun {
    /// 입력 코드로 실행을 시작한다. 그 값이 최근 120초 안에 소모된 코드면 시작하지 않는다(C-1 — 보낼 바이트 0).
    pub fn start(
        code: u32,
        h: &[u8; 32],
        failed: &mut FailedCodes,
        now: Instant,
    ) -> Result<(JoinerRun, Vec<u8>), PkError> {
        Self::start_with_rng(code, h, failed, now, Box::new(SystemRng))
    }

    pub fn start_with_rng(
        code: u32,
        h: &[u8; 32],
        failed: &mut FailedCodes,
        now: Instant,
        rng: Box<dyn Rng>,
    ) -> Result<(JoinerRun, Vec<u8>), PkError> {
        if code > CODE_MAX {
            return Err(PkError::BadCode);
        }
        if failed.is_blocked(code, now)? {
            return Err(PkError::CodeRecentlyFailed);
        }
        let mut core = Core::new(Side::Joiner, code, h, rng)?;
        let first = core.my_commit()?;
        Ok((JoinerRun { core }, first))
    }

    pub fn stage(&self) -> Stage {
        self.core.stage
    }

    pub fn status(&self) -> RunStatus {
        self.core.status
    }

    /// 호스트 메시지 하나를 처리한다. 첫 `n` 을 공개하는 순간 그 코드의 표식을 `failed` 에 기록한다.
    pub fn on_message(&mut self, bytes: &[u8], failed: &mut FailedCodes, now: Instant) -> Outcome {
        let msg = PkMsg::decode(bytes);
        let c = &mut self.core;
        if c.expect == Expect::Done {
            return c.after_done(msg.as_ref());
        }
        let Some(msg) = msg else { return c.fail(FailReason::Protocol, true) };
        match (c.expect, msg) {
            (_, PkMsg::Fail) => c.fail(FailReason::PeerFailed, false),
            (Expect::PeerCommit, PkMsg::Commit { i, c: ch }) if i == c.round => {
                c.peer_commit = Some(ch);
                if c.round == 1 {
                    // 첫 공개 — 이 뒤로는 어떤 끝이든 코드가 소모된다. 먼저 기록하고 공개한다(기록 실패 = 공개하지 않음).
                    if failed.record(c.code.value(), now).is_err() {
                        return c.fail(FailReason::Crypto, true);
                    }
                    c.stage = Stage::Revealed;
                }
                let Some(open) = c.my_open() else { return c.fail(FailReason::Protocol, true) };
                c.expect = Expect::PeerOpen;
                c.ok(Some(open))
            }
            (Expect::PeerOpen, PkMsg::Open { i, n }) if i == c.round => {
                match c.verify_peer(&n) {
                    Ok(true) => {}
                    Ok(false) => return c.fail(FailReason::Mismatch, true),
                    Err(_) => return c.fail(FailReason::Crypto, true),
                }
                c.peer_commit = None;
                if c.round == ROUNDS {
                    c.expect = Expect::Done;
                    c.stage = Stage::CodeVerified;
                    c.status = RunStatus::Verified;
                    // 20라운드 끝 = 성공이어도 코드 소모(C-2 ①) — 표식을 지금 시각으로 다시 기록.
                    if failed.record(c.code.value(), now).is_err() {
                        return c.fail(FailReason::Crypto, true);
                    }
                    return c.ok(None);
                }
                c.round += 1;
                match c.my_commit() {
                    Ok(m) => {
                        c.expect = Expect::PeerCommit;
                        c.ok(Some(m))
                    }
                    Err(_) => c.fail(FailReason::Crypto, true),
                }
            }
            _ => c.fail(FailReason::Protocol, true),
        }
    }

    /// 이쪽에서 중단. 보낼 `pk_fail`.
    pub fn abort(&mut self) -> Option<Vec<u8>> {
        self.core.abort()
    }

    /// 실행을 끝내고 처리를 정한다(C-2). `committed` = 조이너가 `commit` 을 받았는가. 코드가 소모되면 표식을 **끝난 시각**
    /// 기준으로 다시 기록한다(120초를 실패 시각부터 — §3.2). 코드 값은 이 호출로 지워진다.
    pub fn finish(self, committed: bool, failed: &mut FailedCodes, now: Instant) -> Result<Settlement, PkError> {
        let s = settle(Side::Joiner, final_stage(&self.core, committed));
        if s.consume_code {
            failed.record(self.core.code.value(), now)?;
        }
        Ok(s)
    }
}

// ---------- 조이너 실패 표식 집합 (C-1) ----------

struct Mark {
    tag: Secret32,
    expires: Instant,
}

/// 조이너의 소모된 코드 표식 집합 — 프로세스 수명 동안 하나(메모리만, DB·로그·IF-09 0).
pub struct FailedCodes {
    k_proc: Secret32,
    marks: Vec<Mark>,
}

impl std::fmt::Debug for FailedCodes {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "FailedCodes {{ {} entries }}", self.marks.len())
    }
}

impl FailedCodes {
    /// 시스템 난수로 `k_proc` 을 만든다.
    pub fn new() -> Result<FailedCodes, CryptoError> {
        Self::with_rng(&mut SystemRng)
    }

    pub fn with_rng(rng: &mut dyn Rng) -> Result<FailedCodes, CryptoError> {
        let mut buf = [0u8; 32];
        let r = rng.fill(&mut buf);
        let k = Secret32::new(buf);
        wipe(&mut buf);
        r?;
        Ok(FailedCodes { k_proc: k, marks: Vec::new() })
    }

    fn tag(&self, code: u32) -> Result<Secret32, CryptoError> {
        let mut c = code.to_be_bytes();
        let t = cng::hmac_sha256(self.k_proc.expose(), &[FAILED_CODE_LABEL, &c]);
        wipe(&mut c);
        t
    }

    fn prune(&mut self, now: Instant) {
        self.marks.retain(|m| now < m.expires);
    }

    /// 코드 값을 소모로 기록(이미 있으면 만료를 `now + 120초` 로 늦춘다).
    pub fn record(&mut self, code: u32, now: Instant) -> Result<(), CryptoError> {
        self.prune(now);
        let tag = self.tag(code)?;
        let expires = now + FAILED_CODE_TTL;
        for m in self.marks.iter_mut() {
            if constant_time_eq(m.tag.expose(), tag.expose()) {
                m.expires = expires;
                return Ok(());
            }
        }
        self.marks.push(Mark { tag, expires });
        Ok(())
    }

    /// 이 코드 값이 보관 중인가. 모든 항목을 끝까지 상수 시간으로 비교한다(조기 종료 없음).
    pub fn is_blocked(&mut self, code: u32, now: Instant) -> Result<bool, CryptoError> {
        self.prune(now);
        let tag = self.tag(code)?;
        let mut hit = 0u8;
        for m in &self.marks {
            hit |= u8::from(constant_time_eq(m.tag.expose(), tag.expose()));
        }
        Ok(std::hint::black_box(hit) != 0)
    }

    /// 보관 중인 항목 수(만료 정리 뒤).
    pub fn len(&mut self, now: Instant) -> usize {
        self.prune(now);
        self.marks.len()
    }

    /// `HMAC(k_proc, 라벨 ‖ 코드)` 값 — 시험이 독립 계산 값과 대조하는 데만 쓴다.
    #[doc(hidden)]
    #[cfg(feature = "test-vectors")]
    pub fn test_tag(&self, code: u32) -> Result<[u8; 32], CryptoError> {
        Ok(*self.tag(code)?.expose())
    }
}
