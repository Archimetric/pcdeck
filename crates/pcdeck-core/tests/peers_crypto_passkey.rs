//! R5-T3 코드 확인 20라운드 순수 상태 기계 (PAIRING-SPEC §6.3·§6.2 P3·§6.4·§6.8 C-1·C-2, MASTERPLAN-R5 R-2·R-3·R-6·R-22,
//! T10 점검 1·8).
//!
//! 독립 기대값(커밋·비트 순서·`F`)은 **이 회차가 파이썬 표준 `hmac`·`hashlib` 로 따로 계산한 값**이다(자기 상호 운용으로는 양쪽이
//! 같은 실수를 하면 잡히지 않으므로 — 공개 출처가 있는 값이 아니다). 시험은 파일·폴더를 만들지 않는다(메모리만).

use pcdeck_core::peers::crypto::CryptoError;
use pcdeck_core::peers::pairing::passkey::{
    self, FailReason, FailedCodes, HostRun, JoinerRun, Outcome, PkError, PkMsg, ROUNDS, Rng, RunStatus, Settlement, Side,
    Stage, Warning, settle,
};
use std::time::{Duration, Instant};

fn hex(b: &[u8]) -> String {
    b.iter().map(|x| format!("{x:02x}")).collect()
}

/// 고정 바이트를 반복해 내는 난수원(시험용).
struct Fixed(u8);
impl Rng for Fixed {
    fn fill(&mut self, buf: &mut [u8]) -> Result<(), CryptoError> {
        buf.fill(self.0);
        Ok(())
    }
}

/// 미리 정한 바이트열을 차례로 내는 난수원.
struct Script(Vec<u8>, usize);
impl Rng for Script {
    fn fill(&mut self, buf: &mut [u8]) -> Result<(), CryptoError> {
        for b in buf.iter_mut() {
            *b = self.0[self.1 % self.0.len()];
            self.1 += 1;
        }
        Ok(())
    }
}

const H: [u8; 32] = [0x11; 32];
const FAIL_MSG: &[u8] = b"{\"type\":\"pk_fail\"}";

// ---------- 독립 기대값 ----------

#[test]
fn known_answer_commit_bits_and_failed_tag() {
    let n1: [u8; 16] = core::array::from_fn(|i| i as u8);
    let n2: [u8; 16] = core::array::from_fn(|i| 0xA0 + i as u8);
    assert_eq!(
        hex(&passkey::commit(&n1, Side::Joiner, 1, 1, &H).unwrap()),
        "a67a51ca35621f59596c0b294ffab60bce76f13b2624b2ab6f9ff053d30967d0"
    );
    assert_eq!(
        hex(&passkey::commit(&n2, Side::Host, 20, 0, &H).unwrap()),
        "23f9b4f931690e03b5c26b659e74c74e0fadf6f8c24b761ec6fdade4a38f57ca"
    );
    let bits: String = (1..=ROUNDS).map(|i| char::from(b'0' + passkey::code_bit(123_456, i))).collect();
    assert_eq!(bits, "00011110001001000000", "최상위 비트부터");
    let f = FailedCodes::with_rng(&mut Fixed(0x22)).unwrap();
    assert_eq!(hex(&f.test_tag(123_456).unwrap()), "254f207b62a35d2861de326170292b91a1616c779e7b106fe0f62cdc5f7ca800");
    assert_eq!(hex(&f.test_tag(0).unwrap()), "ae31e35ac3f16752d039fd1c117c1a06761809a9d7a062562c5a225c57172c51");
    // 커밋은 h·role·i·bit 모두에 묶인다.
    let base = passkey::commit(&n1, Side::Joiner, 1, 1, &H).unwrap();
    assert_ne!(base, passkey::commit(&n1, Side::Host, 1, 1, &H).unwrap());
    assert_ne!(base, passkey::commit(&n1, Side::Joiner, 2, 1, &H).unwrap());
    assert_ne!(base, passkey::commit(&n1, Side::Joiner, 1, 0, &H).unwrap());
    assert_ne!(base, passkey::commit(&n1, Side::Joiner, 1, 1, &[0x12; 32]).unwrap());
}

// ---------- 메시지 형식 ----------

#[test]
fn message_codec_round_trip_and_strictness() {
    let c = PkMsg::Commit { i: 7, c: [0xab; 32] };
    let o = PkMsg::Open { i: 20, n: [0x0f; 16] };
    for m in [c.clone(), o.clone(), PkMsg::Fail] {
        assert_eq!(PkMsg::decode(&m.encode()), Some(m));
    }
    let good_c = "abababababababababababababababababababababababababababababababab";
    let ok = format!("{{\"type\":\"pk_commit\",\"i\":7,\"c\":\"{good_c}\"}}");
    assert_eq!(PkMsg::decode(ok.as_bytes()), Some(c));
    let bad = [
        format!("{{\"type\":\"pk_commit\",\"i\":0,\"c\":\"{good_c}\"}}"),
        format!("{{\"type\":\"pk_commit\",\"i\":21,\"c\":\"{good_c}\"}}"),
        format!("{{\"type\":\"pk_commit\",\"i\":\"7\",\"c\":\"{good_c}\"}}"),
        format!("{{\"type\":\"pk_commit\",\"i\":7.0,\"c\":\"{good_c}\"}}"),
        format!("{{\"type\":\"pk_commit\",\"i\":7,\"c\":\"{}\"}}", &good_c[1..]),
        format!("{{\"type\":\"pk_commit\",\"i\":7,\"c\":\"{good_c}a\"}}"),
        format!("{{\"type\":\"pk_commit\",\"i\":7,\"c\":\"{}\"}}", good_c.to_uppercase()),
        format!("{{\"type\":\"pk_commit\",\"i\":7,\"c\":\"{good_c}\",\"x\":1}}"),
        format!("{{\"type\":\"pk_commit\",\"i\":7,\"i\":7,\"c\":\"{good_c}\"}}"),
        format!("{{\"type\":\"pk_commit\",\"c\":\"{good_c}\"}}"),
        "{\"type\":\"pk_open\",\"i\":1,\"n\":\"0f0f0f0f0f0f0f0f0f0f0f0f0f0f0f0\"}".to_string(),
        "{\"type\":\"pk_open\",\"i\":1,\"n\":\"0f0f0f0f0f0f0f0f0f0f0f0f0f0f0f0f0f\"}".to_string(),
        "{\"type\":\"pk_fail\",\"why\":1}".to_string(),
        "{\"type\":\"hello\"}".to_string(),
        "[\"pk_fail\"]".to_string(),
        "{\"type\":\"pk_open\",\"i\":9007199254740992,\"n\":\"0f0f0f0f0f0f0f0f0f0f0f0f0f0f0f0f\"}".to_string(),
        format!("{{\"type\":\"pk_fail\"}}{}", " ".repeat(300)),
    ];
    for b in bad {
        assert_eq!(PkMsg::decode(b.as_bytes()), None, "{b}");
    }
    assert_eq!(PkMsg::decode(&[0xff, 0xfe]), None);
}

// ---------- 실행 몰기 ----------

struct Pair {
    host: HostRun,
    joiner: JoinerRun,
    failed: FailedCodes,
    /// 호스트가 보낸 메시지 기록.
    host_sent: Vec<Vec<u8>>,
    joiner_sent: Vec<Vec<u8>>,
}

fn start(host_code: u32, joiner_code: u32, hh: [u8; 32], hj: [u8; 32], now: Instant) -> (Pair, Vec<u8>) {
    let mut failed = FailedCodes::new().unwrap();
    let host = HostRun::new(host_code, &hh).unwrap();
    let (joiner, first) = JoinerRun::start(joiner_code, &hj, &mut failed, now).unwrap();
    (Pair { host, joiner, failed, host_sent: vec![], joiner_sent: vec![first.clone()] }, first)
}

/// 두 실행 사이에 메시지를 끝까지 주고받는다. 반환: (호스트 상태, 조이너 상태).
fn shuttle(p: &mut Pair, first: Vec<u8>, now: Instant) -> (RunStatus, RunStatus) {
    let mut to_host = Some(first);
    let mut to_joiner: Option<Vec<u8>> = None;
    for _ in 0..200 {
        if let Some(m) = to_host.take() {
            let Outcome { send, .. } = p.host.on_message(&m);
            if let Some(s) = send {
                p.host_sent.push(s.clone());
                to_joiner = Some(s);
            }
        } else if let Some(m) = to_joiner.take() {
            let Outcome { send, .. } = p.joiner.on_message(&m, &mut p.failed, now);
            if let Some(s) = send {
                p.joiner_sent.push(s.clone());
                to_host = Some(s);
            }
        } else {
            break;
        }
    }
    (p.host.status(), p.joiner.status())
}

#[test]
fn normal_twenty_rounds_both_verified() {
    let now = Instant::now();
    for code in [0u32, 1, 123_456, 524_288, 999_999] {
        let (mut p, first) = start(code, code, H, H, now);
        let (hs, js) = shuttle(&mut p, first, now);
        assert_eq!((hs, js), (RunStatus::Verified, RunStatus::Verified), "코드 {code}");
        assert_eq!(p.joiner_sent.len(), 40, "조이너 20 커밋 + 20 공개");
        assert_eq!(p.host_sent.len(), 40);
        assert_eq!(p.host.stage(), Stage::CodeVerified);
        assert_eq!(p.joiner.stage(), Stage::CodeVerified);
        // 순서: 조이너 커밋 → 호스트 커밋 → 조이너 공개 → 호스트 공개(라운드 1).
        assert!(matches!(PkMsg::decode(&p.joiner_sent[0]), Some(PkMsg::Commit { i: 1, .. })));
        assert!(matches!(PkMsg::decode(&p.host_sent[0]), Some(PkMsg::Commit { i: 1, .. })));
        assert!(matches!(PkMsg::decode(&p.joiner_sent[1]), Some(PkMsg::Open { i: 1, .. })));
        assert!(matches!(PkMsg::decode(&p.host_sent[1]), Some(PkMsg::Open { i: 1, .. })));
        assert!(matches!(PkMsg::decode(&p.host_sent[39]), Some(PkMsg::Open { i: 20, .. })));
    }
}

#[test]
fn wrong_bit_at_round_k_stops_at_round_k_and_host_never_reveals() {
    let now = Instant::now();
    for k in 1..=ROUNDS {
        let host_code = 0u32;
        let joiner_code = 1u32 << (u32::from(ROUNDS) - u32::from(k)); // k 번째 비트만 다름
        assert!(joiner_code <= 524_288, "모든 k 에서 범위 안");
        let (mut p, first) = start(host_code, joiner_code, H, H, now);
        let (hs, js) = shuttle(&mut p, first, now);
        assert_eq!(hs, RunStatus::Failed(FailReason::Mismatch), "라운드 {k}");
        assert_eq!(js, RunStatus::Failed(FailReason::PeerFailed));
        // 호스트는 라운드 k 의 n 을 내지 않았다: 마지막으로 보낸 것은 pk_fail, 그 전까지 공개는 k−1 개.
        assert_eq!(p.host_sent.last().unwrap().as_slice(), FAIL_MSG);
        let opens = p.host_sent.iter().filter(|m| matches!(PkMsg::decode(m), Some(PkMsg::Open { .. }))).count();
        assert_eq!(opens, usize::from(k) - 1, "라운드 {k}");
        // 첫 공개 뒤 실패 → 양쪽 소모, 호스트 +1·경고.
        assert_eq!(p.host.stage(), Stage::Revealed);
        assert_eq!(p.joiner.stage(), Stage::Revealed);
        let hs = p.host.finish(false);
        assert_eq!(hs, Settlement { consume_code: true, count_wrong: true, warning: Some(Warning::WrongCode) });
    }
}

#[test]
fn joiner_detects_bad_host_open() {
    // 호스트(위조)가 틀린 n 을 공개 → 조이너가 중단하고 pk_fail.
    let now = Instant::now();
    let mut failed = FailedCodes::new().unwrap();
    let (mut j, _c1) = JoinerRun::start(42, &H, &mut failed, now).unwrap();
    // 위조 호스트: 아무 커밋 → 공개 받기 → 다른 n.
    let n_real = [1u8; 16];
    let c = passkey::commit(&n_real, Side::Host, 1, passkey::code_bit(42, 1), &H).unwrap();
    let out = j.on_message(&PkMsg::Commit { i: 1, c }.encode(), &mut failed, now);
    assert!(matches!(PkMsg::decode(out.send.as_ref().unwrap()), Some(PkMsg::Open { i: 1, .. })));
    let out = j.on_message(&PkMsg::Open { i: 1, n: [2u8; 16] }.encode(), &mut failed, now);
    assert_eq!(out, Outcome { send: Some(FAIL_MSG.to_vec()), status: RunStatus::Failed(FailReason::Mismatch) });
}

#[test]
fn mitm_with_different_h_fails_at_round_one() {
    // 중간자: 양쪽 h 가 다르다(R-6 의 바탕) — 같은 코드여도 라운드 1 에서 호스트가 중단.
    let now = Instant::now();
    let (mut p, first) = start(777_777, 777_777, H, [0x12; 32], now);
    let (hs, _) = shuttle(&mut p, first, now);
    assert_eq!(hs, RunStatus::Failed(FailReason::Mismatch));
    assert_eq!(p.host.stage(), Stage::Revealed);
}

#[test]
fn order_violations_abort() {
    let h = H;
    // 공개를 커밋보다 먼저.
    let mut host = HostRun::new(5, &h).unwrap();
    let out = host.on_message(&PkMsg::Open { i: 1, n: [0; 16] }.encode());
    assert_eq!(out, Outcome { send: Some(FAIL_MSG.to_vec()), status: RunStatus::Failed(FailReason::Protocol) });
    assert_eq!(host.stage(), Stage::BeforeReveal, "형식·순서 위반 공개는 '첫 공개' 가 아니다");
    // 라운드 건너뜀.
    let mut host = HostRun::new(5, &h).unwrap();
    assert_eq!(host.on_message(&PkMsg::Commit { i: 2, c: [0; 32] }.encode()).status, RunStatus::Failed(FailReason::Protocol));
    // 같은 라운드 커밋 두 번.
    let mut host = HostRun::new(5, &h).unwrap();
    assert_eq!(host.on_message(&PkMsg::Commit { i: 1, c: [0; 32] }.encode()).status, RunStatus::Continue);
    assert_eq!(host.on_message(&PkMsg::Commit { i: 1, c: [0; 32] }.encode()).status, RunStatus::Failed(FailReason::Protocol));
    // 끝난 뒤 메시지 → 상태 그대로, 보낼 것 없음.
    assert_eq!(host.on_message(&PkMsg::Commit { i: 1, c: [0; 32] }.encode()), Outcome { send: None, status: RunStatus::Failed(FailReason::Protocol) });
    // 형식 위반.
    let mut host = HostRun::new(5, &h).unwrap();
    assert_eq!(host.on_message(b"{\"type\":\"pk_commit\"}").status, RunStatus::Failed(FailReason::Protocol));
    // 조이너: 호스트 공개가 커밋보다 먼저.
    let now = Instant::now();
    let mut failed = FailedCodes::new().unwrap();
    let (mut j, _) = JoinerRun::start(5, &h, &mut failed, now).unwrap();
    assert_eq!(j.on_message(&PkMsg::Open { i: 1, n: [0; 16] }.encode(), &mut failed, now).status, RunStatus::Failed(FailReason::Protocol));
    assert_eq!(j.stage(), Stage::BeforeReveal);
    assert!(!failed.is_blocked(5, now).unwrap(), "공개 전 실패는 코드를 소모하지 않는다");
}

#[test]
fn commit_reuse_is_caught() {
    // 조이너 라운드 1 의 커밋·공개를 라운드 2 에 다시 쓰면(i 만 바꿔) 호스트 검사에 걸린다(커밋에 i 가 들어 있으므로).
    let now = Instant::now();
    let code = 0b1100_0000_0000_0000_0000; // 비트 1·2 = 1 — 같은 비트라도 i 가 달라 걸리는지
    let mut failed = FailedCodes::new().unwrap();
    let mut host = HostRun::new(code, &H).unwrap();
    let (mut j, c1) = JoinerRun::start(code, &H, &mut failed, now).unwrap();
    let Some(PkMsg::Commit { c: cj1, .. }) = PkMsg::decode(&c1) else { panic!() };
    let hc1 = host.on_message(&c1).send.unwrap();
    let o1 = j.on_message(&hc1, &mut failed, now).send.unwrap();
    let Some(PkMsg::Open { n: nj1, .. }) = PkMsg::decode(&o1) else { panic!() };
    let ho1 = host.on_message(&o1).send.unwrap();
    let _c2 = j.on_message(&ho1, &mut failed, now).send.unwrap();
    // 공격자가 라운드 2 에 라운드 1 값을 다시 보낸다.
    assert_eq!(host.on_message(&PkMsg::Commit { i: 2, c: cj1 }.encode()).status, RunStatus::Continue);
    let out = host.on_message(&PkMsg::Open { i: 2, n: nj1 }.encode());
    assert_eq!(out, Outcome { send: Some(FAIL_MSG.to_vec()), status: RunStatus::Failed(FailReason::Mismatch) });
}

// ---------- C-2 처리 표 ----------

#[test]
fn settle_matrix_is_the_c2_table() {
    use Stage::*;
    let s = |consume, count, warning| Settlement { consume_code: consume, count_wrong: count, warning };
    assert_eq!(settle(Side::Host, BeforeReveal), s(false, false, None));
    assert_eq!(settle(Side::Host, Revealed), s(true, true, Some(Warning::WrongCode)));
    assert_eq!(settle(Side::Host, CodeVerified), s(true, true, Some(Warning::CodeOkNotApproved)));
    assert_eq!(settle(Side::Host, Committed), s(true, false, None));
    assert_eq!(settle(Side::Joiner, BeforeReveal), s(false, false, None));
    assert_eq!(settle(Side::Joiner, Revealed), s(true, false, None));
    assert_eq!(settle(Side::Joiner, CodeVerified), s(true, false, None));
    assert_eq!(settle(Side::Joiner, Committed), s(true, false, None));
}

#[test]
fn abort_before_first_reveal_keeps_code() {
    // 첫 n 공개 전 끊김·[취소] → 계수 0·코드 유지(호스트), 표식 없음(조이너) — §6.2 P3.
    let now = Instant::now();
    let mut failed = FailedCodes::new().unwrap();
    let mut host = HostRun::new(31_337, &H).unwrap();
    let (mut j, c1) = JoinerRun::start(31_337, &H, &mut failed, now).unwrap();
    let _hc1 = host.on_message(&c1).send.unwrap();
    // 호스트 커밋이 조이너에 닿기 전에 끊김.
    assert_eq!(host.abort(), Some(FAIL_MSG.to_vec()));
    assert_eq!(host.finish(false), Settlement { consume_code: false, count_wrong: false, warning: None });
    assert_eq!(j.abort(), Some(FAIL_MSG.to_vec()));
    assert_eq!(j.abort(), None, "두 번째 중단은 보낼 것 없음");
    assert_eq!(j.finish(false, &mut failed, now).unwrap().consume_code, false);
    assert!(!failed.is_blocked(31_337, now).unwrap());
    // 같은 코드로 다시 시작 가능.
    assert!(JoinerRun::start(31_337, &H, &mut failed, now).is_ok());
}

#[test]
fn abort_after_first_reveal_consumes_and_counts() {
    let now = Instant::now();
    let mut failed = FailedCodes::new().unwrap();
    let mut host = HostRun::new(31_337, &H).unwrap();
    let (mut j, c1) = JoinerRun::start(31_337, &H, &mut failed, now).unwrap();
    let hc1 = host.on_message(&c1).send.unwrap();
    let o1 = j.on_message(&hc1, &mut failed, now).send.unwrap();
    // 조이너가 n_J1 을 내는 순간 표식이 기록된다(그 뒤 무엇이 오든).
    assert!(failed.is_blocked(31_337, now).unwrap());
    let _ = host.on_message(&o1);
    assert_eq!(host.stage(), Stage::Revealed);
    host.abort();
    assert_eq!(host.finish(false), Settlement { consume_code: true, count_wrong: true, warning: Some(Warning::WrongCode) });
    j.abort();
    assert!(j.finish(false, &mut failed, now).unwrap().consume_code);
}

fn verified_pair(code: u32, now: Instant) -> Pair {
    let (mut p, first) = start(code, code, H, H, now);
    assert_eq!(shuttle(&mut p, first, now), (RunStatus::Verified, RunStatus::Verified));
    p
}

#[test]
fn success_then_rejected_consumes_code_and_counts_with_separate_warning() {
    // C-2 반증 ①: 20라운드 성공 → 승인 단계에서 [거절] → 같은 코드로 새 실행 = 호스트 새 코드·조이너 시작 거부·+1·별도 문구.
    let now = Instant::now();
    let mut p = verified_pair(246_810, now);
    let hs = p.host.finish(false);
    assert_eq!(hs, Settlement { consume_code: true, count_wrong: true, warning: Some(Warning::CodeOkNotApproved) });
    let later = now + Duration::from_secs(5);
    let js = p.joiner.finish(false, &mut p.failed, later).unwrap();
    assert!(js.consume_code);
    assert_eq!(
        JoinerRun::start(246_810, &H, &mut p.failed, later).unwrap_err(),
        PkError::CodeRecentlyFailed,
        "조이너는 같은 값으로 시작하지 않는다(보낼 pk_commit 0)"
    );
}

#[test]
fn disconnect_after_commit_is_not_counted() {
    // C-2 반증 ②: commit(·ack) 뒤 끊김 = 계수 0·경고 0 — P5 규칙만.
    let now = Instant::now();
    let mut p = verified_pair(135_791, now);
    assert_eq!(p.host.finish(true), Settlement { consume_code: true, count_wrong: false, warning: None });
    let js = p.joiner.finish(true, &mut p.failed, now).unwrap();
    assert_eq!(js, Settlement { consume_code: true, count_wrong: false, warning: None });
}

#[test]
fn committed_flag_is_ignored_unless_verified() {
    // 실패한 실행에 committed=true 를 넘겨도 Committed 로 바뀌지 않는다(계수 회피 방지).
    let now = Instant::now();
    let (mut p, first) = start(0, 1, H, H, now);
    shuttle(&mut p, first, now);
    assert_eq!(p.host.finish(true).count_wrong, true);
}

#[test]
fn host_verified_then_joiner_fail_counts_as_not_approved() {
    let now = Instant::now();
    let mut p = verified_pair(97_531, now);
    let out = p.host.on_message(FAIL_MSG);
    assert_eq!(out, Outcome { send: None, status: RunStatus::Failed(FailReason::PeerFailed) });
    assert_eq!(p.host.stage(), Stage::CodeVerified);
    assert_eq!(p.host.finish(false).warning, Some(Warning::CodeOkNotApproved));
}

// ---------- C-1 실패 표식 집합 ----------

#[test]
fn c1_failed_set_c_then_d_then_c_is_refused() {
    let t0 = Instant::now();
    let mut failed = FailedCodes::new().unwrap();
    // C 실패(가짜 호스트와 첫 공개 뒤 실패).
    for (code, at) in [(111_111u32, t0), (222_222u32, t0 + Duration::from_secs(10))] {
        let (mut j, _) = JoinerRun::start(code, &H, &mut failed, at).unwrap();
        let c = passkey::commit(&[9u8; 16], Side::Host, 1, 0, &H).unwrap();
        let _ = j.on_message(&PkMsg::Commit { i: 1, c }.encode(), &mut failed, at);
        let out = j.on_message(&PkMsg::Open { i: 1, n: [8u8; 16] }.encode(), &mut failed, at);
        assert!(matches!(out.status, RunStatus::Failed(_)));
        j.finish(false, &mut failed, at).unwrap();
    }
    let t = t0 + Duration::from_secs(20);
    assert_eq!(failed.len(t), 2, "표식은 집합 — D 가 C 를 덮지 않는다");
    assert_eq!(JoinerRun::start(111_111, &H, &mut failed, t).unwrap_err(), PkError::CodeRecentlyFailed);
    assert_eq!(JoinerRun::start(222_222, &H, &mut failed, t).unwrap_err(), PkError::CodeRecentlyFailed);
    assert!(JoinerRun::start(333_333, &H, &mut failed, t).is_ok());
}

#[test]
fn c1_marks_expire_after_120s_monotonic() {
    let t0 = Instant::now();
    let mut failed = FailedCodes::new().unwrap();
    failed.record(424_242, t0).unwrap();
    assert!(failed.is_blocked(424_242, t0 + Duration::from_millis(119_999)).unwrap());
    assert!(!failed.is_blocked(424_242, t0 + Duration::from_secs(120)).unwrap(), "120초 뒤 만료");
    assert_eq!(failed.len(t0 + Duration::from_secs(120)), 0, "만료 항목은 지운다");
    // 다시 기록하면 만료가 늦춰진다(끝난 시각부터 120초).
    failed.record(1, t0).unwrap();
    failed.record(1, t0 + Duration::from_secs(100)).unwrap();
    assert_eq!(failed.len(t0 + Duration::from_secs(100)), 1, "같은 값은 한 항목");
    assert!(failed.is_blocked(1, t0 + Duration::from_secs(219)).unwrap());
    assert!(!failed.is_blocked(1, t0 + Duration::from_secs(220)).unwrap());
}

#[test]
fn c1_tags_differ_per_process_key() {
    let a = FailedCodes::with_rng(&mut Fixed(1)).unwrap();
    let b = FailedCodes::with_rng(&mut Fixed(2)).unwrap();
    assert_ne!(a.test_tag(5).unwrap(), b.test_tag(5).unwrap());
    assert_ne!(a.test_tag(5).unwrap(), a.test_tag(6).unwrap());
    assert!(!format!("{a:?}").contains(&hex(&a.test_tag(5).unwrap())[..8]));
}

// ---------- 코드 생성·입력 범위 ----------

#[test]
fn generate_code_rejection_sampling() {
    // 첫 3바이트 = 0x0F_FFFF(1,048,575 — 거절), 둘째 = 0x0F_423F(999,999 — 받음).
    let mut rng = Script(vec![0x0f, 0xff, 0xff, 0x0f, 0x42, 0x3f], 0);
    assert_eq!(passkey::generate_code(&mut rng).unwrap(), 999_999);
    // 위쪽 4비트는 버린다(20비트만): 0xF0_0000 → 0.
    let mut rng = Script(vec![0xf0, 0x00, 0x00], 0);
    assert_eq!(passkey::generate_code(&mut rng).unwrap(), 0);
    // 계속 거절이면 오류(패닉 없음).
    let mut rng = Script(vec![0xff], 0);
    assert!(passkey::generate_code(&mut rng).is_err());
    for _ in 0..200 {
        assert!(passkey::generate_code(&mut passkey::SystemRng).unwrap() <= 999_999);
    }
}

#[test]
fn code_range_is_enforced() {
    let now = Instant::now();
    let mut failed = FailedCodes::new().unwrap();
    assert_eq!(HostRun::new(1_000_000, &H).unwrap_err(), PkError::BadCode);
    assert_eq!(JoinerRun::start(1_000_000, &H, &mut failed, now).unwrap_err(), PkError::BadCode);
}

#[test]
fn debug_has_no_code_or_nonce() {
    let now = Instant::now();
    let mut failed = FailedCodes::new().unwrap();
    let host = HostRun::new(654_321, &H).unwrap();
    let (j, _) = JoinerRun::start(654_321, &H, &mut failed, now).unwrap();
    let s = format!("{host:?} {j:?} {failed:?}");
    assert!(!s.contains("654321"), "{s}");
}
